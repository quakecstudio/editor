// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's play of the running game (`docs/spec/agent-play.md`, AGPLAY-1 to AGPLAY-3):
//! `input` holds and releases the player's buttons as their keys' `+` and `-` commands do and
//! turns the view, `advance` runs whole host frames on a stopped clock until its conditions
//! hold, `state` and each `advance` answer with the state digest, and `checkpoint` and
//! `restore` keep a copy of the game and put it back.
//!
//! Implements AGPLAY-1, AGPLAY-2 and AGPLAY-3.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::Game as GameKind;
use qs_bots::{Mind, Walk};
use qs_bridge::{
    ErrorCode, Id, Look, MOST_ADVANCE_FRAMES, PlayerButton, PlayerInput, RpcError, Until, ViewTurn,
};
use qs_sim::UserCmd;
use serde_json::{Value, json};

use super::{Game, GraphMaking, Reason, Server, State};
use checkpoint::{Checkpoint, LevelAsked};
pub(crate) use checkpoint::{PlayerCopy, PlayerSide};
use digest::{PlayerStatus, Stop};
use goto::{WalkEnd, Walking};

/// How an `advance` ended (AGPLAY-1.6, AGPLAY-3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdvanceEnd {
    /// Every frame asked for ran.
    Done,
    /// A frame stopped with a run error, which paused the game (BRIDGE-3.3).
    Error,
    /// A frame stopped at a breakpoint (WORLD-9.6).
    Breakpoint,
    /// The server stopped, so no level runs (PHYS-13.14).
    NoLevel,
    /// The condition at this place in `until` held (AGPLAY-3.2).
    Met(usize),
    /// A walk ended before its frames ran (AGPLAY-4.10).
    Walked(WalkEnd),
    /// The player stopped playing, dead or at a level's or the game's end, under an `advance`
    /// with no condition that held (AGPLAY-3.10).
    Stopped(Stop),
}

/// An `advance` running: its request, the frames it asked for, those run and those its
/// conditions were checked after, the conditions (AGPLAY-3.1), and what plays the player.
#[derive(Clone, Debug)]
pub(crate) struct Advance {
    id: Id,
    asked: u32,
    ran: u32,
    checked: u32,
    until: Vec<Until>,
    course: Course,
}

/// What plays the player while an `advance` runs.
#[derive(Clone, Debug)]
enum Course {
    /// The buttons that the agent holds (AGPLAY-1.5).
    Held,
    /// A `goto`'s walk (AGPLAY-4.16).
    Walk(Box<Walking>),
    /// A bot's mind that looks for the exit (AGPLAY-6.2).
    FindExit,
}

impl Course {
    /// The walk, if it is one.
    const fn walk_mut(&mut self) -> Option<&mut Walking> {
        match self {
            Self::Walk(walk) => Some(walk),
            Self::Held | Self::FindExit => None,
        }
    }
}

/// What the last check after a frame's read saw (AGPLAY-3.3, AGPLAY-3.10, AGPLAY-3.11): the
/// `svc_damage` messages the player's client had read, the sounds the player had heard, the
/// levels loaded and whether the player played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    damage: u32,
    sounds: u64,
    levels: u32,
    status: Option<PlayerStatus>,
}

/// A request answered once the client has read the frame's messages (AGPLAY-2.1, AGPLAY-2.2,
/// AGPLAY-3.7).
#[derive(Clone, Debug)]
enum Waiting {
    /// `state`, with what its digest lists.
    State { id: Id, listing: digest::Listing },
    /// An `advance` that ended, with its answer but the digest.
    Advance { id: Id, ended: Value },
    /// `checkpoint` of `name`.
    Checkpoint { id: Id, name: String },
    /// `restore` of `name`, and whether its copy's level was asked for.
    Restore {
        id: Id,
        name: String,
        asked: LevelAsked,
    },
}

/// What the agent asked of the player: the buttons it holds, the turn the next move makes, the
/// `advance` running, the requests waiting for the client's read, the copies kept and the
/// levels loaded under them.
#[derive(Default)]
pub(crate) struct AgentPlay {
    held: BTreeSet<PlayerButton>,
    turn: Option<ViewTurn>,
    advance: Option<Advance>,
    waiting: Vec<Waiting>,
    checkpoints: BTreeMap<String, Checkpoint>,
    /// A `goto` waiting for the bots' graph (AGPLAY-4.31).
    routing: Option<goto::Routing>,
    /// Whether a walk that ended still owes letting go of its buttons (AGPLAY-4.10).
    let_go: LetGo,
    /// The levels loaded since the game started (AGPLAY-3.3).
    levels: u32,
    seen: Seen,
    /// The places and surfaces of the level's graph, made once the graph is (AGPLAY-5.2).
    sights: Option<view::Sights>,
    /// The cubes the player has been in on the level (AGPLAY-5.3).
    visited: view::Visited,
    /// The edicts a digest has listed on the level, which a walk may go to (AGPLAY-4.13).
    listed: BTreeSet<usize>,
    /// The edicts a digest has told a sound of on the level, each with how near the nearest of
    /// its sounds told was, which end no walk again (AGPLAY-4.20).
    heard: BTreeMap<usize, until::Heard>,
    /// Where walks were stuck since one last arrived at an edict, and the way each was going,
    /// which routes go round (AGPLAY-4.28).
    avoided: Vec<goto::Stuck>,
    /// The last walk on the level, whose call of a plat the next goes on with (BOT-4.8).
    walked: Walk,
    /// What touching each button and trigger of the level moves, measured from the level's
    /// QuakeC once a walk first needs it (AGPLAY-4.30).
    openings: Option<Openings>,
    told: Told,
    /// The mind that looks for the level's exit, with what it knows of the level (AGPLAY-6.2).
    finder: Option<Mind>,
    /// The move that it makes next in place of the one that the buttons make (AGPLAY-6.3).
    steers: Option<UserCmd>,
}

/// What touching each button and trigger of the level moves (AGPLAY-4.30).
#[derive(Clone, Debug, Default)]
struct Openings {
    known: Vec<qs_bots::Opening>,
    /// The server's time when they were measured last, in seconds.
    measured: f64,
}

impl Openings {
    /// How long after a measurement what opens nothing then is measured again, in seconds
    /// (`AGPLAY_MEASURE_AGAIN`): a button may have been pressed in as it was measured.
    const AGAIN: f64 = 5.0;

    /// Takes in what `found` moves, with what was known before: whether any of it is new.
    fn learn(&mut self, found: Vec<qs_bots::Opening>) -> bool {
        let mut is_new = false;
        for opening in found {
            match self.known.iter_mut().find(|known| known.by == opening.by) {
                Some(known) => {
                    for model in opening.moves {
                        if !known.moves.contains(&model) {
                            known.moves.push(model);
                            is_new = true;
                        }
                    }
                }
                None => {
                    self.known.push(opening);
                    is_new = true;
                }
            }
        }
        is_new
    }
}

/// How much of what the player's client had read when a digest last gave it: the next gives
/// only what came after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Told {
    /// The lines (AGPLAY-2.12).
    heard: u64,
    /// The `svc_damage` messages (AGPLAY-2.14).
    hurt: u32,
    /// The sounds (AGPLAY-2.16).
    sounds: u64,
}

/// Whether the buttons a walk held are let go yet (AGPLAY-4.10): a walk that ends in a frame
/// stopped at a statement, or under a load a spawn function holds, lets them go once the frame
/// has ended, as the console runs nothing in the middle of one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LetGo {
    /// Nothing is owed.
    #[default]
    Settled,
    /// The walk's buttons are let go between the next frames.
    Owed,
}

impl Waiting {
    /// Whether its answer is a digest that waits for its view (AGPLAY-5.1).
    const fn shows_view(&self) -> bool {
        match self {
            Self::State { .. } => true,
            Self::Advance { .. } | Self::Checkpoint { .. } | Self::Restore { .. } => false,
        }
    }
}

impl AgentPlay {
    /// What touching each button and trigger of the level moves, measured from its QuakeC in
    /// `world` the first time it is asked for on the level with the player in the game, whom the
    /// touches are by (AGPLAY-4.30); none before then.
    pub(crate) fn openings(
        &mut self,
        world: &qs_sim::World,
        progs: &qc_progs::Progs<'_>,
    ) -> &[qs_bots::Opening] {
        if self.openings.is_none() && world.is_spawned(qs_sim::ClientId::FIRST) {
            self.openings = Some(Openings {
                known: qs_bots::measured_openings(world, progs),
                measured: world.time(),
            });
        }
        self.openings
            .as_ref()
            .map_or(&[], |openings| openings.known.as_slice())
    }

    /// Measures the level's openings again, for a walk that found no way (AGPLAY-4.30), and keeps
    /// what each was known to move before: whether it learned of any more. It measures once in
    /// [`Openings::AGAIN`] of the server's time.
    pub(crate) fn measure_again(
        &mut self,
        world: &qs_sim::World,
        progs: &qc_progs::Progs<'_>,
    ) -> bool {
        let now = world.time();
        let Some(openings) = self
            .openings
            .as_mut()
            .filter(|openings| now - openings.measured >= Openings::AGAIN)
        else {
            return false;
        };
        openings.measured = now;
        openings.learn(qs_bots::measured_openings(world, progs))
    }

    /// The level runs another compiled map, whose brush models and edicts are numbered anew: what
    /// opens its ways is measured again when it is next asked for.
    pub(crate) fn map_changed(&mut self) {
        self.openings = None;
    }

    /// Whether the level's openings are still to be measured, the player in the game now
    /// (AGPLAY-4.30): a graph made before it was has none of them.
    pub(crate) fn openings_owed(&self, world: &qs_sim::World) -> bool {
        self.openings.is_none() && world.is_spawned(qs_sim::ClientId::FIRST)
    }

    /// A level was loaded, and the copies and what was asked go on to it (AGPLAY-1.5,
    /// AGPLAY-3.3, AGPLAY-3.8).
    pub(crate) fn level_loaded(&mut self) {
        self.levels = self.levels.wrapping_add(1);
        self.visited.forget();
        self.listed.clear();
        self.heard.clear();
        self.avoided.clear();
        self.walked = Walk::default();
        self.openings = None;
        self.finder = None;
        self.steers = None;
        // BOT-4.8: the walk going on ends, and is kept as the last, with no plat of the level's.
        if let Some(walk) = self
            .advance
            .as_mut()
            .and_then(|advance| advance.course.walk_mut())
        {
            walk.forget_call();
        }
    }

    /// The bots' graph was made, of the map the level runs now: the sights are made of it
    /// again (AGPLAY-5.2).
    pub(crate) fn graph_made(&mut self) {
        self.sights = None;
    }

    /// The copies are dropped: the progs they ran were replaced (AGPLAY-3.8).
    pub(crate) fn drop_checkpoints(&mut self) {
        self.checkpoints.clear();
    }

    /// Whether a `checkpoint` or `restore` waits to be carried out (AGPLAY-3.8, AGPLAY-4.17).
    fn copying(&self) -> bool {
        self.waiting.iter().any(|waiting| match waiting {
            Waiting::Checkpoint { .. } | Waiting::Restore { .. } => true,
            Waiting::State { .. } | Waiting::Advance { .. } => false,
        })
    }
}

impl Game {
    /// Whether the game has `button`: crouch is Hexen II's alone (H2-17.7).
    fn has_button(&self, button: PlayerButton) -> bool {
        match (button, self.world.game()) {
            (PlayerButton::Crouch, GameKind::Quake | GameKind::QuakeWorld) => false,
            (PlayerButton::Crouch, GameKind::Hexen2)
            | (
                PlayerButton::Forward
                | PlayerButton::Back
                | PlayerButton::MoveLeft
                | PlayerButton::MoveRight
                | PlayerButton::MoveUp
                | PlayerButton::MoveDown
                | PlayerButton::Jump
                | PlayerButton::Attack
                | PlayerButton::Use
                | PlayerButton::Speed,
                _,
            ) => true,
        }
    }

    /// `input` (AGPLAY-1.1 to AGPLAY-1.4): the console lines a player's keys would run, each
    /// button newly held its `+` command and each let go its `-` command, the impulse and Hexen
    /// II's inventory keys, run now through the console so the client's commands meet them
    /// before the next move; the turn waits for the next move.
    pub(super) fn input(
        &mut self,
        progs: &qc_progs::Progs<'_>,
        params: &Value,
    ) -> Result<Value, RpcError> {
        self.require_between_frames()?;
        // AGPLAY-4.10: an ended walk's buttons are let go before these are held.
        match self.agent.let_go {
            LetGo::Owed if !self.loading.holds() => {
                self.agent.let_go = LetGo::Settled;
                self.hold(progs, &BTreeSet::new());
            }
            LetGo::Owed | LetGo::Settled => {}
        }
        let invalid = |message: String| RpcError::new(ErrorCode::InvalidParams, message);
        let input: PlayerInput = serde_json::from_value(params.clone())
            .map_err(|error| invalid(format!("input does not read: {error}")))?;
        let game = self.world.game();
        let held = match input.buttons {
            Some(buttons) => {
                let mut held = BTreeSet::new();
                for button in buttons {
                    if !self.has_button(button) {
                        return Err(invalid(format!(
                            "this game has no button {}",
                            button.word()
                        )));
                    }
                    held.insert(button);
                }
                Some(held)
            }
            None => None,
        };
        let inventory = match (input.inventory, game) {
            (Some(_), GameKind::Quake | GameKind::QuakeWorld) => {
                return Err(invalid("only Hexen II has an inventory".to_owned()));
            }
            (inventory, _) => inventory,
        };
        let mut lines = Vec::new();
        if let Some(held) = held {
            lines = self.hold_lines(&held);
        }
        if let Some(impulse) = input.impulse {
            lines.push(format!("impulse {impulse}"));
        }
        if let Some(inventory) = inventory {
            lines.push(inventory.command().to_owned());
        }
        if let Some(turn) = input.turn {
            self.agent.turn = Some(turn);
        }
        self.run_lines(progs, lines);
        Ok(self.time())
    }

    /// The console lines that hold `held` from now on and let go every other button: each
    /// button newly held its `+` command and each let go its `-` command (AGPLAY-1.2).
    fn hold_lines(&mut self, held: &BTreeSet<PlayerButton>) -> Vec<String> {
        let mut lines = Vec::new();
        for button in self.agent.held.difference(held) {
            lines.push(format!("-{}", button.word()));
        }
        for button in held.difference(&self.agent.held) {
            lines.push(format!("+{}", button.word()));
        }
        self.agent.held.clone_from(held);
        lines
    }

    /// `lines` run at the console now, as a key's bound line runs, so the client's commands
    /// meet them before the next move (AGPLAY-1.2).
    fn run_lines(&mut self, progs: &qc_progs::Progs<'_>, mut lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        lines.push(String::new());
        self.world.console(&lines.join("\n"));
        self.world.execute_console(progs);
        self.report_console();
    }

    /// `held` held from now on and every other button let go (AGPLAY-1.2, AGPLAY-4.16).
    fn hold(&mut self, progs: &qc_progs::Progs<'_>, held: &BTreeSet<PlayerButton>) {
        let lines = self.hold_lines(held);
        self.run_lines(progs, lines);
    }

    /// The buttons an ended walk held let go, once between frames with no load held
    /// (AGPLAY-4.10).
    pub(super) fn settle_let_go(&mut self) {
        match self.agent.let_go {
            LetGo::Settled => return,
            LetGo::Owed => {}
        }
        if self.require_between_frames().is_err() || self.loading.holds() {
            return;
        }
        self.agent.let_go = LetGo::Settled;
        if let Err(error) = self.with_progs(|game, progs| game.hold(progs, &BTreeSet::new())) {
            tracing::warn!(error = %error.message, "the walk's buttons were not let go");
        }
    }

    /// The move `cmd` of the player's buttons, or that of the mind that plays the player in its place
    /// (AGPLAY-6.3).
    pub(crate) fn steered(&mut self, cmd: UserCmd) -> UserCmd {
        self.agent.steers.take().unwrap_or(cmd)
    }

    /// The turn `input` asked for since the last call, for the next move (AGPLAY-1.3).
    pub(crate) const fn take_turn(&mut self) -> Option<ViewTurn> {
        self.agent.turn.take()
    }

    /// `advance` (AGPLAY-1.5, AGPLAY-3.1): the game paused if it ran, then `frames` host frames
    /// run as if it ran, until one of the conditions `until` lists holds, the answer coming
    /// once they have.
    pub(super) fn ask_advance(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        self.require_playable()?;
        let asked = params
            .get("frames")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=MOST_ADVANCE_FRAMES).contains(n))
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::InvalidParams,
                    format!("frames is a whole number from 1 to {MOST_ADVANCE_FRAMES}"),
                )
            })?;
        let until = match params.get("until") {
            None | Some(Value::Null) => Vec::new(),
            Some(until) => Until::list(until)
                .map_err(|why| RpcError::new(ErrorCode::InvalidParams, why.to_string()))?,
        };
        self.pause_to_play();
        self.agent.advance = Some(Advance {
            id: id.clone(),
            asked,
            ran: 0,
            checked: 0,
            until,
            course: Course::Held,
        });
        Ok(())
    }

    /// Refuses a request that runs frames when none may run now (AGPLAY-1.5): with no level running, an
    /// `advance` or a walk under way, or a copy still to be made or put back (AGPLAY-3.8).
    pub(super) fn require_playable(&mut self) -> Result<(), RpcError> {
        self.require_between_frames()?;
        self.settle_let_go();
        if self.server == Server::Inactive || self.loading.holds() {
            return Err(refused("no level runs"));
        }
        if self.agent.advance.is_some() || self.agent.routing.is_some() {
            return Err(refused("an advance or a walk is running"));
        }
        if self.agent.copying() {
            return Err(refused("a checkpoint or restore is waiting"));
        }
        Ok(())
    }

    /// Pauses the game if it runs, for the frames that a request runs on the stopped clock.
    pub(super) fn pause_to_play(&mut self) {
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
        }
        // AGPLAY-1.10: the edits held while paused apply before the first frame, as `resume`
        // applies them (BRIDGE-4.4), so the frames play with them.
        if let Err(error) = self.with_progs(Self::apply_held) {
            tracing::warn!(error = %error.message, "the held edits were not applied");
        }
    }

    /// Whether an `advance` runs frames on the stopped clock (AGPLAY-1.5).
    pub(crate) const fn advancing(&self) -> bool {
        self.agent.advance.is_some()
    }

    /// Whether a request waits on a host frame for its answer (AGPLAY-1.11): an `advance`
    /// running, a request answered once the client has read a frame, or a walk waiting for the
    /// bots' graph.
    pub(crate) const fn answer_pending(&self) -> bool {
        self.advancing() || !self.agent.waiting.is_empty() || self.agent.routing.is_some()
    }

    /// Counts a host frame of the running `advance` that ended as `end`, answering it at once
    /// when the frame stopped (AGPLAY-1.6); a frame that ran is checked once the client has
    /// read it (AGPLAY-3.2).
    pub(crate) fn advanced(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.as_mut() else {
            return;
        };
        advance.ran = advance.ran.saturating_add(1);
        match end {
            AdvanceEnd::Done => {}
            AdvanceEnd::Error
            | AdvanceEnd::Breakpoint
            | AdvanceEnd::NoLevel
            | AdvanceEnd::Met(_)
            | AdvanceEnd::Walked(_)
            | AdvanceEnd::Stopped(_) => {
                self.end_advance(end);
            }
        }
    }

    /// Ends the running `advance` as `end`, with the frames it ran; it is answered with the
    /// digest once the client has read the frame's messages (AGPLAY-2.2).
    pub(super) fn end_advance(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.take() else {
            return;
        };
        let name = match end {
            AdvanceEnd::Done => "done",
            AdvanceEnd::Error => "error",
            AdvanceEnd::Breakpoint => "breakpoint",
            AdvanceEnd::NoLevel => "no_level",
            AdvanceEnd::Met(at) => advance.until.get(at).map_or("done", Until::name),
            AdvanceEnd::Walked(end) => end.name(),
            AdvanceEnd::Stopped(stop) => stop.name(),
        };
        // AGPLAY-4.10: a walk lets go every button as it ends; AGPLAY-3.10: so does a stop.
        if matches!(advance.course, Course::Walk(_)) || matches!(end, AdvanceEnd::Stopped(_)) {
            self.agent.let_go = LetGo::Owed;
            self.settle_let_go();
        }
        let mut ended = json!({
            "frames": advance.ran,
            "end": name,
            "time": self.world.time(),
        });
        if let (AdvanceEnd::Met(at), Some(ended)) = (end, ended.as_object_mut()) {
            ended.insert("met".to_owned(), json!(at));
        }
        // AGPLAY-4.12.
        if let (Course::Walk(walk), Some(ended)) = (&advance.course, ended.as_object_mut()) {
            let me = self
                .with_progs(|game, progs| game.world.bodies(progs))
                .unwrap_or_default()
                .into_iter()
                .find(|body| body.number == qs_sim::CLIENT_EDICT);
            ended.insert("route".to_owned(), walk.answer(me.as_ref()));
        }
        self.agent.waiting.push(Waiting::Advance {
            id: advance.id,
            ended,
        });
        if let Course::Walk(walk) = advance.course {
            self.agent.walked = walk.walked();
        }
    }

    /// The level after this one is played by a client of its own, which counts what it reads from
    /// the start: the next digest gives all of it (AGPLAY-2.12, AGPLAY-2.14, AGPLAY-2.16).
    pub(crate) fn client_made(&mut self) {
        self.agent.told = Told::default();
    }

    /// `state` (AGPLAY-2.1): answered with the digest once the client has read the frame's
    /// messages, listing the entities within `radius`, [`digest::DEFAULT_RADIUS`] when absent,
    /// and the places in sight as `look` says (AGPLAY-5.9).
    pub(super) fn ask_state(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        let radius = match params.get("radius") {
            None | Some(Value::Null) => digest::DEFAULT_RADIUS,
            Some(radius) => radius
                .as_f64()
                .filter(|r| r.is_finite() && *r > 0.0)
                .ok_or_else(|| {
                    RpcError::new(ErrorCode::InvalidParams, "radius is a number above 0")
                })?,
        };
        let look = match params.get("look") {
            None | Some(Value::Null) => Look::Wide,
            Some(look) => serde_json::from_value(look.clone())
                .map_err(|_| RpcError::new(ErrorCode::InvalidParams, "look is wide or close"))?,
        };
        self.agent.waiting.push(Waiting::State {
            id: id.clone(),
            listing: digest::Listing { radius, look },
        });
        Ok(())
    }

    /// What the hosts do once the player's client has read the frame (AGPLAY-2.1, AGPLAY-3.2,
    /// AGPLAY-3.7): the running `advance`'s conditions checked, then the copies made and put
    /// back and the digests answered, in the order they were asked, with `side` the host's
    /// half of the game.
    pub(crate) fn answer_play(&mut self, side: &mut impl PlayerSide) {
        self.settle_let_go();
        self.check_advance(side);
        self.start_walk(side.client());
        let mut making = self.take_bot_graph();
        // AGPLAY-5.1: a view waited for needs the bots' graph, made as a walk has it made.
        if making != GraphMaking::Busy && self.agent.waiting.iter().any(Waiting::shows_view) {
            if self.bots.graph().is_none()
                && self.bot_graph_failed.is_none()
                && !self.map_bsp.is_empty()
            {
                self.make_bot_graph();
                making = GraphMaking::Busy;
            } else {
                making = self.graph_from_here();
            }
        }
        self.mark_visited();
        let waiting = core::mem::take(&mut self.agent.waiting);
        let mut left = waiting.into_iter();
        while let Some(waiting) = left.next() {
            let answered = match waiting {
                // AGPLAY-5.1: `state` waits for the graph its view is made of, and what was
                // asked after it waits behind it.
                Waiting::State { id, listing } if making == GraphMaking::Busy => {
                    self.agent.waiting.push(Waiting::State { id, listing });
                    self.agent.waiting.extend(left);
                    break;
                }
                Waiting::State { id, listing } => {
                    let digest =
                        self.with_progs(|game, progs| game.digest(progs, side.client(), listing));
                    (id, digest)
                }
                Waiting::Advance { id, mut ended } => {
                    // AGPLAY-2.2: progs that do not read leave the frames and the end.
                    let digest = self.with_progs(|game, progs| {
                        game.digest(progs, side.client(), digest::Listing::default())
                    });
                    if let (Ok(state), Some(fields)) = (digest, ended.as_object_mut()) {
                        fields.insert("state".to_owned(), state);
                    }
                    (id, Ok(ended))
                }
                Waiting::Checkpoint { id, name } => {
                    let kept = self.keep_checkpoint(name, side);
                    (id, kept)
                }
                Waiting::Restore { id, name, asked } => {
                    match self.restore_checkpoint(&name, asked, side) {
                        // AGPLAY-5.1: a copy put back answers its digest once the graph of its
                        // level is made, as `state` does; the rest waits behind it.
                        checkpoint::Restored::Done(Ok(_))
                            if self.bot_graph.is_some()
                                || (self.bots.graph().is_none() && !self.map_bsp.is_empty()) =>
                        {
                            self.agent.waiting.push(Waiting::State {
                                id,
                                listing: digest::Listing::default(),
                            });
                            self.agent.waiting.extend(left);
                            break;
                        }
                        checkpoint::Restored::Done(outcome) => (id, outcome),
                        // AGPLAY-3.6: the copy's level loads first; the rest waits behind it.
                        checkpoint::Restored::Loading => {
                            self.agent.waiting.push(Waiting::Restore {
                                id,
                                name,
                                asked: LevelAsked::Yes,
                            });
                            self.agent.waiting.extend(left);
                            break;
                        }
                    }
                }
            };
            self.responses.push(answered);
        }
        self.agent.seen = Seen {
            damage: side.client().damage_read(),
            sounds: side.client().sounds_since(u64::MAX).1,
            levels: self.agent.levels,
            status: Some(self.player_status(side.client())),
        };
    }

    /// AGPLAY-3.2: the running `advance` after a frame its conditions were not checked after,
    /// ended as the first condition that holds, or as done once its frames have run.
    fn check_advance(&mut self, side: &impl PlayerSide) {
        let Some(advance) = &self.agent.advance else {
            return;
        };
        if advance.ran <= advance.checked {
            return;
        }
        let (ran, asked) = (advance.ran, advance.asked);
        let until = advance.until.clone();
        let ended = self
            .with_progs(|game, progs| {
                let course = game.agent.advance.as_ref().map(|advance| &advance.course);
                match course {
                    // AGPLAY-4.16, AGPLAY-4.10.
                    Some(Course::Walk(_)) => game.walk_frame(progs, side.client(), ran, asked),
                    Some(Course::FindExit) => {
                        game.find_exit_frame(progs, side.client(), ran, asked)
                    }
                    Some(Course::Held) | None => {
                        let stopped = game.stopped_playing(side.client());
                        match (game.met(progs, side.client(), &until), stopped) {
                            (Some(at), _) => Some(AdvanceEnd::Met(at)),
                            // AGPLAY-3.10.
                            (None, Some(stop)) => Some(AdvanceEnd::Stopped(stop)),
                            (None, None) if ran >= asked => Some(AdvanceEnd::Done),
                            (None, None) => None,
                        }
                    }
                }
            })
            .unwrap_or_else(|error| {
                tracing::warn!(error = %error.message, "the conditions were not checked");
                (ran >= asked).then_some(AdvanceEnd::Done)
            });
        let Some(advance) = self.agent.advance.as_mut() else {
            return;
        };
        advance.checked = advance.ran;
        if let Some(end) = ended {
            self.end_advance(end);
        }
    }
}

/// The most frames that a request may run (AGPLAY-4.17, AGPLAY-6.1): its `frames`, all that one may when
/// absent.
fn frames_asked(params: &Value) -> Result<u32, RpcError> {
    match params.get("frames") {
        None | Some(Value::Null) => Ok(MOST_ADVANCE_FRAMES),
        Some(frames) => frames
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=MOST_ADVANCE_FRAMES).contains(n))
            .ok_or_else(|| {
                refused(&format!(
                    "frames is a whole number from 1 to {MOST_ADVANCE_FRAMES}"
                ))
            }),
    }
}

/// `-32602` (invalid params) saying `why`.
fn refused(why: &str) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, why)
}

mod checkpoint;
mod digest;
mod find_exit;
mod goto;
#[cfg(test)]
mod tests;
mod until;
mod view;
