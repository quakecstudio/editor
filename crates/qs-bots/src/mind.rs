// SPDX-License-Identifier: GPL-3.0-or-later

//! A bot's mind (BOT-3 to BOT-7): each frame, from what it sees, the move a client in its place
//! sends: where it goes in the level, what it fights and aims at, which weapon it holds, and
//! fire pressed to respawn.

use qc_progs::Progs;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_nav::{Goal as To, Level, Navigator, Step, TrapPolicy, WeaponRange};
use qs_sim::collision::Collision;
use qs_sim::{
    Body, ClientId, EdictNumber, GameBody, PLAYER_FEET, STEP_HEIGHT, Skill, UserCmd, World,
    WorldError,
};
use qs_units::Vec3;

use crate::aim::{angle_between, angles_to};
use crate::fight::Fight;
use crate::goals::{HELD_WEAPON, choose, follow_need};
use crate::hunt::Hunt;
use crate::rng::BotRng;
use crate::weapons::{Keeps, Weapons};

/// The button of a move that fires (PHYS-9.6).
pub(crate) const ATTACK: u8 = 1;
/// How fast a bot asks to move, in units a second.
pub(crate) const RUN: f32 = 400.0;
/// How long a bot keeps a goal before choosing again, in seconds (BOT-4.25).
const RECHOOSE: f64 = 4.0;
/// How long a bot that has come to its goal, or found no way there, waits before it chooses again
/// (BOT-4.25), so that one with nowhere to go asks for ways twice a second, not each frame.
const RETRY: f64 = 0.5;
/// How long an item or a foe that a bot did not get is passed over the first time (BOT-4.26), in
/// seconds, and the most times that this doubles.
const PASSED_OVER: f64 = 10.0;
const DOUBLES: u8 = 6;
/// How long a bot goes for an item or a foe (BOT-4.26): this many seconds, and one more for each so
/// many units of its way there, half of what it runs in one, up to a minute. The length counts what
/// the moves that failed on the way cost too, which has no bound (NAV-4.9).
const GOES_FOR: f64 = 10.0;
const GOES_ALONG: f32 = 160.0;
const GOES_AT_MOST: f64 = 60.0;
/// How fast, in units a second, a bot that looks for a foe asks to swim up. It does not sink then, and
/// fights another with its view where it looks ([`Fight::on_the_way`]).
const STAYS_UP: f32 = 1.0;
/// How near a foe is, across, that a bot with a blade in hand runs straight at it, twice the
/// blade's reach of 64 (BOT-6.4).
const CLOSE_IN: f32 = 128.0;

/// Which kind of game a bot plays, from the `deathmatch` and `teamplay` settings (BOT-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `deathmatch` is not 0: every other player is a foe.
    Deathmatch,
    /// `deathmatch` and `teamplay` are not 0: every player not on the bot's own team is a foe.
    Teamplay,
    /// Coop or single player: monsters are foes and players friends.
    Coop,
}

impl Mode {
    /// The kind of game `world` plays, from its `deathmatch` and `teamplay` settings (BOT-3.1).
    #[must_use]
    pub fn of(world: &World) -> Self {
        let on = |name| world.setting(name).is_some_and(|value| value != 0.0);
        if !on("deathmatch") {
            Self::Coop
        } else if on("teamplay") {
            Self::Teamplay
        } else {
            Self::Deathmatch
        }
    }

    /// Whether `body` is a foe of `me` in this kind of game (BOT-3.1).
    #[must_use]
    pub fn is_foe(self, me: &Body, body: &Body) -> bool {
        if body.number == me.number || !alive(body) {
            return false;
        }
        let rival = is_client(body) && body.modelindex != 0.0;
        match self {
            Self::Deathmatch => rival,
            Self::Teamplay => rival && !me.team.is_with(&body.team),
            Self::Coop => has_flag(body, FL_MONSTER) && body.takedamage != 0.0,
        }
    }

    /// The foes among `bodies` that `me` sees in this kind of game (BOT-3.2): within its sight,
    /// and the line from its eye to the middle of the foe's box meets nothing before the foe.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a line of sight stops the engine.
    pub fn foes_seen(
        self,
        world: &mut World,
        progs: &Progs<'_>,
        me: &Body,
        bodies: &[Body],
    ) -> Result<Vec<usize>, WorldError> {
        let mut seen = Vec::new();
        for body in bodies.iter().filter(|b| self.is_foe(me, b)) {
            let Some((from, to)) = in_sight(me, body) else {
                continue;
            };
            let hit = world.trace_line_past(progs, from, to, me.number)?;
            let met = hit.edict.map(|e| e.index());
            if hit.point.is_none() || met == Some(body.number) {
                seen.push(body.number);
            }
        }
        Ok(seen)
    }
}

/// What a bot sees in a frame (BOT-1.6, BOT-3.2).
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// Its own edict.
    pub me: &'a Body,
    /// Every edict in use.
    pub bodies: &'a [Body],
    /// The shapes of the brush models among them.
    pub collision: &'a Collision,
    /// The foes it sees, by edict number.
    pub seen: &'a [usize],
    /// The kind of game.
    pub mode: Mode,
    /// The server's time, in seconds.
    pub time: f64,
    /// The frame's length, in seconds.
    pub frametime: f64,
}

impl<'a> View<'a> {
    /// The frame's length as an `f32`.
    pub(crate) fn seconds(&self) -> f32 {
        double_to_float(self.frametime)
    }

    /// The next step of `navigator`'s player to come to `to` in `level`, which may shoot at things
    /// from afar when the best of its `weapons` strikes there.
    fn steps(
        &self,
        weapons: &Weapons,
        navigator: &mut Navigator,
        to: To,
        level: Level<'_>,
    ) -> Step {
        let best = weapons.best(self.me);
        navigator.set_weapon_range(best.map_or(WeaponRange::Ranged, |weapon| weapon.reach));
        navigator.step(level, to)
    }

    /// The thing that `navigator`'s player is to shoot at now, if any (NAV-6.4).
    fn target(&self, navigator: &Navigator) -> Option<&'a Body> {
        let thing = navigator.target()?;
        self.bodies.iter().find(|body| body.number == thing.index())
    }

    /// The nearest other client that is alive (BOT-3.1).
    fn nearest_friend(&self) -> Option<&'a Body> {
        let me = self.me;
        self.bodies
            .iter()
            .filter(|b| b.number != me.number && is_client(b) && alive(b))
            .min_by(|a, b| distance(me.origin, a.origin).total_cmp(&distance(me.origin, b.origin)))
    }
}

/// Where a bot is going (BOT-4.25).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// The item of this edict.
    Item(usize),
    /// The friend of this edict.
    Friend(usize),
    /// The foe of this edict, which it chases with a blade in hand (BOT-6.4), or goes back to as it
    /// knows no way on (BOT-4.30).
    Foe(usize),
    /// What it has not seen of the level.
    LookAbout,
    /// A place that it knows, with nothing else to do.
    Wander(Vec3),
}

impl Goal {
    /// The edict of what it goes for to have done with it, an item or a foe.
    const fn sought(self) -> Option<usize> {
        match self {
            Self::Item(n) | Self::Foe(n) => Some(n),
            Self::Friend(_) | Self::LookAbout | Self::Wander(_) => None,
        }
    }
}

/// What a bot is in a level for (BOT-4.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// To play there, with or against the others.
    Play,
    /// To find the way out, taking only what it is short of.
    Leave,
    /// To see all that there is, taking only what it is short of.
    SeeAll,
}

impl Purpose {
    /// Where one goes that has nothing better to do.
    const fn looks_for(self) -> To {
        match self {
            Self::Play => To::Explore,
            Self::SeeAll => To::ExploreEverything,
            Self::Leave => To::Exit,
        }
    }

    /// What one keeps of its ammunition as it fights (BOT-6.5).
    const fn keeps(self) -> Keeps {
        match self {
            Self::Play => Keeps::Nothing,
            Self::Leave | Self::SeeAll => Keeps::LastShots,
        }
    }
}

/// An item or a foe that a bot has gone for (BOT-4.26).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sought {
    /// Its edict.
    edict: usize,
    /// How long the bot has gone for it since it last passed it over, and how long it does at most.
    spent: f64,
    most: f64,
    /// Until when the bot passes it over, and how many times it has.
    until: f64,
    times: u8,
}

/// Whether a player is alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Alive,
    Dead,
}

impl Life {
    /// As a player's `deadflag` says.
    #[must_use]
    pub const fn of(deadflag: f32) -> Self {
        if deadflag == 0.0 {
            Self::Alive
        } else {
            Self::Dead
        }
    }
}

/// A bot's mind (BOT-3 to BOT-8).
#[derive(Clone, Debug)]
pub struct Mind {
    id: ClientId,
    skill: Skill,
    purpose: Purpose,
    fight: Fight,
    rng: BotRng,
    /// What it knows of the level it is in, and the way that it goes there.
    navigator: Option<Navigator>,
    goal: Goal,
    /// When it chose.
    chosen_at: f64,
    /// Whether it pressed fire last frame while dead (BOT-3.3).
    pressed: bool,
    /// Whether it was alive when it last looked.
    life: Life,
    /// The items and the foes that it has gone for (BOT-4.26).
    sought: Vec<Sought>,
    /// Whether it has come to its goal, or found no way there.
    is_done: bool,
    /// Whether it has found no way on from where it is (BOT-4.28).
    has_no_way_on: bool,
    /// The foe it last chose its goal for, with or without a way to it (BOT-6.4).
    chased: Option<usize>,
    /// The foes that it has met, when it is to leave the level or to see all of it.
    hunt: Hunt,
}

/// How far apart `a` and `b` are across, and up or down.
pub(crate) fn apart(a: Vec3, b: Vec3) -> (f32, f32) {
    let [x, y, z] = (b - a).get();
    (x.hypot(y), z)
}

/// The middle of `body`'s box.
pub(crate) fn middle(body: &Body) -> Vec3 {
    body.abs.mins().midpoint(body.abs.maxs())
}

/// Where `body` stands as `qs-nav` has a player's place (NAV-3.1): its feet, `absmin` and the
/// margin `SV_LinkEdict` took off it, and [`PLAYER_FEET`] above them, a Quake player's origin.
#[must_use]
pub fn standing(body: &Body) -> Vec3 {
    body.origin
        .with_z(body.abs.mins().z() + Body::LINK_MARGIN + PLAYER_FEET)
}

/// `body`'s eye.
pub(crate) fn eye(body: &Body) -> Vec3 {
    body.origin + body.view_ofs
}

/// How far apart two points are.
pub(crate) fn distance(a: Vec3, b: Vec3) -> f32 {
    let (across, up) = apart(a, b);
    across.hypot(up)
}

impl Mind {
    /// The mind of the bot in slot `id`, at `skill`, its random numbers from `seed`
    /// (BOT-8.1).
    #[must_use]
    pub fn new(id: ClientId, skill: Skill, seed: u64) -> Self {
        Self {
            id,
            skill,
            purpose: Purpose::Play,
            fight: Fight::new(skill),
            rng: BotRng::new(seed, id),
            navigator: None,
            goal: Goal::LookAbout,
            chosen_at: f64::NEG_INFINITY,
            pressed: false,
            life: Life::Alive,
            sought: Vec::new(),
            is_done: false,
            has_no_way_on: false,
            chased: None,
            hunt: Hunt::default(),
        }
    }

    /// The mind with what it is in the level for, to play when none is given.
    #[must_use]
    pub const fn with_purpose(mut self, purpose: Purpose) -> Self {
        self.set_purpose(purpose);
        self
    }

    /// What it knows of the level it is in, `None` before its first move there.
    #[must_use]
    pub const fn navigator(&self) -> Option<&Navigator> {
        self.navigator.as_ref()
    }

    /// What it is in the level for.
    #[must_use]
    pub const fn purpose(&self) -> Purpose {
        self.purpose
    }

    /// It is in the level for something else from now on.
    pub const fn set_purpose(&mut self, purpose: Purpose) {
        self.purpose = purpose;
        self.fight.keeps = purpose.keeps();
        self.has_no_way_on = false;
    }

    /// The game has begun the level that it is in again, as id's does in single player when the
    /// player dies: what it knows of the level holds, each foe is alive again (BOT-4.30), and what it
    /// had and was doing is gone.
    pub fn level_begins_again(&mut self) {
        self.hunt.level_begins_again();
        self.begins_elsewhere();
    }

    /// The level itself has killed it, as with lava, and not a foe (BOT-12.11): it leaves that
    /// place for last (NAV-6.23). It is said before [`Mind::level_begins_again`].
    pub(crate) fn note_killed_by_level(&mut self, level: Level<'_>) {
        if let Some(navigator) = &mut self.navigator {
            navigator.note_killed_by_level(level);
        }
    }

    /// Whether it has found no way on from where it is: no way out of the level that it is to
    /// leave, or nothing more to see. The host of one that is to leave then has it send `kill`, as
    /// a person would that is trapped (BOT-4.28).
    #[must_use]
    pub const fn has_no_way_on(&self) -> bool {
        self.has_no_way_on
    }

    /// Its slot.
    #[must_use]
    pub const fn id(&self) -> ClientId {
        self.id
    }

    /// Its skill.
    #[must_use]
    pub const fn skill(&self) -> Skill {
        self.skill
    }

    /// Reads the `text` a `centerprint` shows it: of a menu it takes one choice at random, which
    /// its next move that may send an impulse sends (BOT-7.3).
    pub fn read(&mut self, text: &[u8]) {
        self.fight.read(text, &mut self.rng);
    }

    /// It is in another level, of which it knows nothing.
    pub(crate) fn enters_level(&mut self) {
        self.navigator = None;
        self.sought.clear();
        self.hunt = Hunt::default();
        self.begins_anew();
    }

    /// It has no goal, and chooses one at its next move.
    fn begins_anew(&mut self) {
        self.goal = Goal::LookAbout;
        self.is_done = false;
        self.chosen_at = f64::NEG_INFINITY;
    }

    /// The move it sends this frame in `level` (BOT-3 to BOT-7). With no level that it can go about
    /// in, it stands where it is and fights (BOT-7.2).
    pub fn decide(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        level: Option<Level<'_>>,
    ) -> UserCmd {
        let me = view.me;
        self.note_life(Life::of(me.deadflag), level);
        if me.deadflag != 0.0 {
            return self.respawn(me);
        }
        let still = UserCmd {
            angles: me.v_angle,
            ..UserCmd::default()
        };
        let known = level.and_then(|level| Some((level, self.takes_navigator(level)?)));
        let Some((level, mut navigator)) = known else {
            self.pressed = false;
            return self
                .fight
                .on_the_way(view, weapons, &mut self.rng, still, None);
        };
        self.fight.pick_foe(view);
        if self.purpose != Purpose::Play {
            let has_died = self.hunt.look(view);
            if let Goal::Foe(_) = self.goal {
                self.hunt.goes_on(view.frametime);
                if has_died {
                    self.hunt.slays();
                }
            }
        }
        let to = self.heads_for(view, weapons, &mut Ways::Known(level, &mut navigator));
        let foe = self.fight.chased(view, weapons);
        let foe = foe.filter(|foe| self.goal == Goal::Foe(foe.number) && is_close(me, foe));
        let cmd = if let Some(foe) = foe {
            // Straight at the foe it chases, once that is close and level (BOT-6.4).
            let [_, toward] = angles_to(me.origin, foe.origin);
            let going = UserCmd {
                angles: [0.0, toward, 0.0],
                forward: RUN,
                ..UserCmd::default()
            };
            self.fight
                .on_the_way(view, weapons, &mut self.rng, going, None)
        } else {
            self.explore(view, weapons, &mut navigator, to, level)
        };
        self.navigator = Some(navigator);
        cmd
    }

    /// What it knows of `level`, which is nothing before its first move there; `None` with no
    /// player in its slot. Its caller puts it back.
    fn takes_navigator(&mut self, level: Level<'_>) -> Option<Navigator> {
        let begins = || Some(Navigator::new(level.map, &level.player()?));
        self.navigator.take().or_else(begins)
    }

    /// The player that it plays looks about in `level`, as someone else moves it (AGPLAY-4.33).
    /// One that lies dead does not: what it had is not what it begins again with (NAV-6.12).
    pub fn looks(&mut self, level: Level<'_>) {
        if self.life == Life::Dead {
            return;
        }
        if let Some(mut navigator) = self.takes_navigator(level) {
            navigator.look(level);
            self.navigator = Some(navigator);
        }
    }

    /// The player that it plays is to try again in `level` what did nothing when it tried it: the
    /// game may have changed since (AGPLAY-4.33).
    pub fn tries_again(&mut self, level: Level<'_>) {
        if let Some(mut navigator) = self.takes_navigator(level) {
            navigator.retry_failed();
            self.navigator = Some(navigator);
        }
    }

    /// What the player that it plays does this frame to come to `to` in `level`, with no thought
    /// for the foes that it meets (AGPLAY-4.33).
    pub fn goes(&mut self, view: &View<'_>, weapons: &Weapons, level: Level<'_>, to: To) -> Step {
        let Some(mut navigator) = self.takes_navigator(level) else {
            return Step::NoRoute;
        };
        let step = view.steps(weapons, &mut navigator, to, level);
        // There is no foe to go back to first (NAV-6.23).
        let step = if step == Step::NoRoute && navigator.begin_entering_traps(level, to) {
            Step::Move(UserCmd {
                angles: view.me.v_angle,
                ..UserCmd::default()
            })
        } else {
            step
        };
        let target = view.target(&navigator);
        self.navigator = Some(navigator);
        match (step, target) {
            (Step::Move(going), Some(target)) => {
                Step::Move(self.fight.shoots_at(view, weapons, going, target))
            }
            (step, _) => step,
        }
    }

    /// With nothing else left, it goes into what trapped it before, and so may come to the foes that
    /// it could not (NAV-6.23, BOT-4.30). False when it does so already, or nothing did
    /// but where it is.
    fn goes_into_traps(&mut self, navigator: &mut Navigator, level: Level<'_>) -> bool {
        let goes = navigator.begin_entering_traps(level, self.purpose.looks_for());
        if goes {
            self.hunt.takes_up_unreached();
        }
        goes
    }

    /// Which of `points` the player that it plays comes to soonest in `level` by the ways that it
    /// knows, or the nearest to `me` when it knows a way to none; `None` of no points.
    pub fn nearest(&mut self, level: Level<'_>, me: Vec3, points: &[Vec3]) -> Option<Vec3> {
        let mut navigator = self.takes_navigator(level)?;
        // Through what trapped it before only to a point that it comes to no other way (NAV-6.23).
        let soonest = [TrapPolicy::Avoid, TrapPolicy::Enter]
            .into_iter()
            .find_map(|into| {
                let ways = navigator.route_lengths(level, points, into);
                let ways = points.iter().zip(ways);
                ways.filter_map(|(&point, way)| Some((way?, point)))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            });
        self.navigator = Some(navigator);
        soonest.map(|(_, point)| point).or_else(|| {
            let far = |point: &Vec3| (*point - me).length();
            let points = points.iter().copied();
            points.min_by(|a, b| far(a).total_cmp(&far(b)))
        })
    }

    /// It leaves off what it was doing, to begin again elsewhere.
    fn dies(&mut self) {
        self.begins_anew();
        self.fight.forget();
    }

    /// It has died, and begins again elsewhere, and so does what it knows of its level.
    fn begins_elsewhere(&mut self) {
        self.has_no_way_on = false;
        self.dies();
        if let Some(navigator) = &mut self.navigator {
            navigator.note_death();
        }
    }

    /// A `kill` had the player that it plays die or begin again elsewhere as it was at `at` in
    /// `level`, which no frame need show (BOT-4.28): it learns from where it was (NAV-6.23).
    pub fn is_killed(&mut self, level: Level<'_>, at: Vec3) {
        // One that plays against others goes for what lies past lava again.
        if self.purpose != Purpose::Play
            && let Some(navigator) = &mut self.navigator
        {
            navigator.note_dead(level, at);
        }
        // It may still lie dead, and learns nothing more from that.
        self.life = Life::Dead;
        self.begins_elsewhere();
    }

    /// Whether the player that it plays is alive this frame. The first frame that it lies dead has it
    /// learn from that, where it lies in `level`, and begin again elsewhere (NAV-6.23).
    pub fn note_life(&mut self, life: Life, level: Option<Level<'_>>) {
        match (std::mem::replace(&mut self.life, life), life) {
            (Life::Alive, Life::Dead) => {
                let lies = level.and_then(|level| Some((level, level.player()?.position)));
                match lies {
                    Some((level, at)) => self.is_killed(level, at),
                    None => self.begins_elsewhere(),
                }
            }
            (Life::Alive | Life::Dead, Life::Alive) | (Life::Dead, Life::Dead) => {}
        }
    }

    /// A dead bot's move (BOT-3.3): fire released, then pressed, in turn.
    fn respawn(&mut self, me: &Body) -> UserCmd {
        self.pressed = !self.pressed;
        UserCmd {
            angles: me.v_angle,
            buttons: if self.pressed { ATTACK } else { 0 },
            ..UserCmd::default()
        }
    }

    /// The move it sends this frame as it goes where `navigator` takes it to come to `to` in
    /// `level`, fighting the foes it sees on the way.
    pub fn explore(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        navigator: &mut Navigator,
        to: To,
        level: Level<'_>,
    ) -> UserCmd {
        if view.me.deadflag != 0.0 {
            navigator.note_death();
            self.dies();
            return self.respawn(view.me);
        }
        self.pressed = false;
        let step = view.steps(weapons, navigator, to, level);
        let is_at_a_loss = self.purpose != Purpose::Play
            && to == self.purpose.looks_for()
            && step == Step::NoRoute;
        // From lava or slime it goes into a trap at once, and does not stay there to fight.
        let hurries =
            is_at_a_loss && level.is_player_in_harm() && self.goes_into_traps(navigator, level);
        let goes_back = is_at_a_loss && !hurries && self.goes_back(view, weapons, navigator, level);
        if goes_back {
            navigator.clear_dead_end();
        }
        let goes_on =
            hurries || goes_back || (is_at_a_loss && self.goes_into_traps(navigator, level));
        self.has_no_way_on = is_at_a_loss && !goes_on;
        let still = UserCmd {
            angles: view.me.v_angle,
            ..UserCmd::default()
        };
        if self.has_no_way_on {
            // The host that sends the `kill` that this asks for says that it begins again.
            self.dies();
            navigator.leaves_off();
            return still;
        }
        let going = match step {
            Step::Move(going) => {
                self.hunt.moves();
                going
            }
            Step::Arrived | Step::NoRoute => {
                if goes_on {
                    still
                } else {
                    let looks = self.goes_no_further(view, &step);
                    looks.map_or(still, |angles| UserCmd {
                        angles,
                        up: STAYS_UP,
                        ..still
                    })
                }
            }
        };
        let target = view.target(navigator);
        self.fight
            .on_the_way(view, weapons, &mut self.rng, going, target)
    }

    /// It has come to its goal, or found no way there, as `step` says; its view as it looks round
    /// for the foe that it came back to.
    fn goes_no_further(&mut self, view: &View<'_>, step: &Step) -> Option<[f32; 3]> {
        let hunted = match (self.purpose, self.goal) {
            (Purpose::Leave | Purpose::SeeAll, Goal::Foe(n)) => Some(n),
            (Purpose::Play, _)
            | (_, Goal::Item(_) | Goal::Friend(_) | Goal::LookAbout | Goal::Wander(_)) => None,
        };
        // It fights the foe from where it is, until it has gone for it too long.
        if hunted.is_some_and(|n| view.seen.contains(&n)) {
            return None;
        }
        if let Some(n) = hunted
            && *step == Step::Arrived
        {
            let edict = EdictNumber::new(n);
            let [_, yaw, _] = view.me.v_angle;
            if self.hunt.looks_round(edict, yaw) {
                return Some(self.fight.turns_round(view));
            }
            self.sought.retain(|sought| sought.edict != n);
            self.hunt.loses(edict);
        }
        self.is_done = true;
        if let Some(edict) = self.goal.sought() {
            self.passes_over(edict, view.time);
        }
        None
    }

    /// It has no way on. It goes back to the foe that it met and left alive that it comes to the
    /// soonest, or, when it has killed one so, looks once more for what that opened (BOT-4.30).
    /// `false` when there is neither.
    fn goes_back(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        navigator: &mut Navigator,
        level: Level<'_>,
    ) -> bool {
        let quarries = self.hunt.quarries();
        let there: Vec<Vec3> = quarries.iter().map(|foe| foe.at).collect();
        // A foe that it saw only from the air has the one way.
        let in_sight = quarries.iter().map(|foe| foe.seen_from.unwrap_or(foe.at));
        let in_sight: Vec<Vec3> = in_sight.collect();
        // From where it saw the foe it can only shoot at it.
        let weapon = weapons.against_foes(view.me, self.purpose.keeps());
        let shoots = weapon.map_or_else(
            // One that the table does not have may strike from afar; with none it cannot.
            || float_to_int(view.me.weapon) != 0 && weapons.in_hand(view.me).is_none(),
            |weapon| weapon.reach == WeaponRange::Ranged,
        );
        let into = navigator.trap_policy(self.purpose.looks_for());
        let ways = navigator.route_lengths(level, &there, into).into_iter();
        let ways = ways.zip(navigator.route_lengths(level, &in_sight, into));
        let quarries = quarries.into_iter().zip(ways);
        let quarries =
            quarries.map(|(foe, (there, in_sight))| (foe, there, in_sight.filter(|_| shoots)));
        let soonest = self.hunt.goes_back(quarries);
        self.is_done = false;
        if let Some((foe, length)) = soonest {
            let foe = foe.index();
            self.goal = Goal::Foe(foe);
            self.chased = Some(foe);
            self.chosen_at = view.time;
            // The way there, and then as long as it takes to kill it.
            let along = f64::from(length / GOES_ALONG).min(GOES_AT_MOST);
            self.goes_for(foe, GOES_AT_MOST + along);
            return true;
        }
        let has_slain = self.hunt.has_slain();
        if has_slain {
            navigator.retry_failed();
        }
        has_slain
    }

    /// Where it goes for `foe`: by what it knows of it, when it goes back to it (BOT-4.30).
    fn place_of(&self, foe: &Body) -> Vec3 {
        let way = self.hunt.way_to(EdictNumber::new(foe.number));
        way.unwrap_or_else(|| standing(foe))
    }

    /// Where it goes this frame, with a way to each point as long as `long` says.
    #[cfg(test)]
    pub(crate) fn picks(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        long: &dyn Fn(Vec3) -> Option<f32>,
    ) -> To {
        self.fight.pick_foe(view);
        self.heads_for(view, weapons, &mut Ways::Long(long))
    }

    /// Where it aims at the foe it fights.
    #[cfg(test)]
    pub(crate) fn aim_at(&mut self, view: &View<'_>) -> Option<[f32; 2]> {
        self.fight.aim_at(view, &mut self.rng)
    }

    /// The friend it goes to, if any.
    #[cfg(test)]
    pub(crate) const fn friend_goal(&self) -> Option<usize> {
        match self.goal {
            Goal::Friend(n) => Some(n),
            Goal::Item(_) | Goal::Foe(_) | Goal::LookAbout | Goal::Wander(_) => None,
        }
    }

    /// The foe it chases, if any.
    #[cfg(test)]
    pub(crate) const fn foe_goal(&self) -> Option<usize> {
        match self.goal {
            Goal::Foe(n) => Some(n),
            Goal::Item(_) | Goal::Friend(_) | Goal::LookAbout | Goal::Wander(_) => None,
        }
    }

    /// The item it goes for, if any.
    #[cfg(test)]
    pub(crate) const fn item_goal(&self) -> Option<usize> {
        match self.goal {
            Goal::Item(n) => Some(n),
            Goal::Friend(_) | Goal::Foe(_) | Goal::LookAbout | Goal::Wander(_) => None,
        }
    }

    /// It passes over what `edict` is from now on, twice as long as the last time (BOT-4.26).
    fn passes_over(&mut self, edict: usize, now: f64) {
        self.hunt.gives_up(EdictNumber::new(edict));
        if let Some(sought) = self.sought.iter_mut().find(|sought| sought.edict == edict) {
            sought.spent = 0.0;
            sought.most = 0.0;
            sought.until = now + PASSED_OVER * f64::from(sought.times).exp2();
            sought.times = sought.times.saturating_add(1).min(DOUBLES);
        }
    }

    fn is_passed_over(&self, edict: usize, now: f64) -> bool {
        let mut sought = self.sought.iter();
        sought.any(|sought| sought.edict == edict && now < sought.until)
    }

    /// It goes for `edict`, for `most` seconds at most.
    fn goes_for(&mut self, edict: usize, most: f64) {
        if let Some(sought) = self.sought.iter_mut().find(|sought| sought.edict == edict) {
            sought.most = sought.most.max(most);
        } else {
            self.sought.push(Sought {
                edict,
                spent: 0.0,
                most,
                until: f64::NEG_INFINITY,
                times: 0,
            });
        }
    }

    /// Whether it has gone for its goal too long by now, `seconds` after the last frame.
    fn is_too_long(&mut self, seconds: f64) -> bool {
        let edict = self.goal.sought();
        let sought = self.sought.iter_mut();
        sought
            .filter(|sought| Some(sought.edict) == edict)
            .any(|sought| {
                sought.spent += seconds;
                sought.spent > sought.most
            })
    }

    /// Where it goes this frame (BOT-4.25), a goal chosen when it needs one, by the ways that it
    /// knows.
    fn heads_for(&mut self, view: &View<'_>, weapons: &Weapons, ways: &mut Ways<'_>) -> To {
        if self.is_too_long(view.frametime)
            && let Some(edict) = self.goal.sought()
        {
            self.passes_over(edict, view.time);
            self.begins_anew();
        }
        let chased = match self.purpose {
            Purpose::Play => {
                let foe = self.fight.chased(view, weapons).map(|foe| foe.number);
                foe.filter(|&foe| !self.is_passed_over(foe, view.time))
            }
            Purpose::Leave | Purpose::SeeAll => match self.goal {
                Goal::Foe(n) => self.hunt.way_to(EdictNumber::new(n)).map(|_| n),
                Goal::Item(_) | Goal::Friend(_) | Goal::LookAbout | Goal::Wander(_) => None,
            },
        };
        let find = |n: usize| view.bodies.iter().find(|body| body.number == n);
        let is_over = match self.goal {
            // It is taken, or needed no more.
            Goal::Item(n) => find(n).is_none_or(|item| weapons.item_need(view.me, item) <= 0.0),
            Goal::Friend(n) => find(n).is_none_or(|friend| {
                !alive(friend) || follow_need(distance(view.me.origin, friend.origin)) <= 0.0
            }),
            Goal::Foe(n) => chased != Some(n),
            Goal::LookAbout | Goal::Wander(_) => false,
        };
        let is_got = match self.goal {
            Goal::Foe(n) => find(n).is_none_or(|foe| !alive(foe)),
            Goal::Item(_) | Goal::Friend(_) | Goal::LookAbout | Goal::Wander(_) => is_over,
        };
        if let Some(edict) = self.goal.sought().filter(|_| is_got) {
            self.sought.retain(|sought| sought.edict != edict);
        }
        // One that only looks about may have seen something to go to.
        let is_idle = self.is_done || matches!(self.goal, Goal::LookAbout | Goal::Wander(_));
        let keeps = if is_idle { RETRY } else { RECHOOSE };
        if is_over || chased != self.chased || view.time - self.chosen_at >= keeps {
            self.goal = self.pick_goal(view, weapons, chased, ways);
            self.chosen_at = view.time;
            self.chased = chased;
            self.is_done = false;
        }
        match self.goal {
            Goal::Item(n) => find(n).map_or(To::Explore, |item| To::Place(taken_from(item))),
            Goal::Friend(n) => find(n).map_or(To::Explore, |body| To::Place(standing(body))),
            Goal::Foe(n) => find(n).map_or(To::Explore, |foe| To::Place(self.place_of(foe))),
            Goal::LookAbout => self.purpose.looks_for(),
            Goal::Wander(at) => To::Place(at),
        }
    }

    /// The goal it chooses (BOT-4.25).
    fn pick_goal(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        chased: Option<usize>,
        ways: &mut Ways<'_>,
    ) -> Goal {
        let me = view.me;
        // Each goal with its need, a foe's over all others, and where it is.
        let mut goals: Vec<(Goal, f32, Vec3)> = Vec::new();
        let foe = view.bodies.iter().find(|body| Some(body.number) == chased);
        goals.extend(foe.map(|foe| (Goal::Foe(foe.number), f32::INFINITY, self.place_of(foe))));
        let least = match self.purpose {
            Purpose::Play => 0.0,
            Purpose::Leave | Purpose::SeeAll => HELD_WEAPON,
        };
        for item in view.bodies {
            let need = weapons.item_need(me, item);
            if need > least && !self.is_passed_over(item.number, view.time) {
                goals.push((Goal::Item(item.number), need, taken_from(item)));
            }
        }
        if view.mode == Mode::Coop
            && let Some(friend) = view.nearest_friend()
        {
            // A friend near enough weighs nothing, which `choose` passes over.
            let need = follow_need(distance(me.origin, friend.origin));
            goals.push((Goal::Friend(friend.number), need, standing(friend)));
        }
        let points: Vec<Vec3> = goals.iter().map(|&(_, _, at)| at).collect();
        let mut lengths = ways.to(&points, self.purpose.looks_for());
        // It goes on to a foe through what trapped it, whatever it learns on the way (NAV-6.23).
        if let (Some(&(Goal::Foe(_), _, at)), Some(length @ None)) =
            (goals.first(), lengths.first_mut())
        {
            *length = ways.to(&[at], To::Place(at)).into_iter().flatten().next();
        }
        let weighed: Vec<(f32, Option<f32>)> = goals
            .iter()
            .zip(lengths)
            .map(|(&(_, need, _), length)| (need, length))
            .collect();
        if let Some(best) = choose(&weighed)
            && let Some(&(goal, _, _)) = goals.get(best)
        {
            let length = weighed.get(best).and_then(|&(_, length)| length);
            if let Some(edict) = goal.sought() {
                let along = f64::from(length.unwrap_or(0.0) / GOES_ALONG);
                self.goes_for(edict, (GOES_FOR + along).min(GOES_AT_MOST));
            }
            return goal;
        }
        if matches!(self.goal, Goal::Wander(_)) && !self.is_done {
            return self.goal;
        }
        // Once it has seen what there is, it goes where it has been.
        if self.goal == Goal::LookAbout
            && self.is_done
            && let Some(at) = ways.anywhere(&mut self.rng)
        {
            return Goal::Wander(at);
        }
        Goal::LookAbout
    }
}

/// The ways that a bot knows as it chooses where to go.
enum Ways<'a> {
    /// Those that it has found in the level.
    Known(Level<'a>, &'a mut Navigator),
    /// One to each point, so long.
    #[cfg(test)]
    Long(&'a dyn Fn(Vec3) -> Option<f32>),
}

impl Ways<'_> {
    /// How long the bot's way to each of `points` is, `None` for one it knows no way to. A way goes
    /// into what trapped it before as one to `goal` does.
    fn to(&mut self, points: &[Vec3], goal: To) -> Vec<Option<f32>> {
        match self {
            Self::Known(level, navigator) => {
                navigator.route_lengths(*level, points, navigator.trap_policy(goal))
            }
            #[cfg(test)]
            Self::Long(long) => points.iter().map(|&point| long(point)).collect(),
        }
    }

    /// A place that the bot has seen, by `rng`.
    fn anywhere(&self, rng: &mut BotRng) -> Option<Vec3> {
        match self {
            Self::Known(level, navigator) => {
                let n = rng.below(navigator.known().0);
                navigator.place_seen(*level, n)
            }
            #[cfg(test)]
            Self::Long(_) => Some(Vec3::from_array([rng.signed(), 0.0, 0.0])),
        }
    }
}

/// Where a player stands as it takes `item`: over its middle, its feet at the item's.
fn taken_from(item: &Body) -> Vec3 {
    middle(item).with_z(item.origin.z() + PLAYER_FEET)
}

/// Whether `foe` is close enough to `me`, across, and level enough, within a step, that a bot
/// runs straight at it (BOT-6.4).
fn is_close(me: &Body, foe: &Body) -> bool {
    let (across, up) = apart(me.origin, foe.origin);
    across <= CLOSE_IN && up.abs() <= STEP_HEIGHT
}

/// `FL_CLIENT` and `FL_MONSTER` (`defs.qc`).
const FL_CLIENT: u32 = 8;
pub(crate) const FL_MONSTER: u32 = 32;

/// Whether `body`'s `flags` hold `flag`.
pub(crate) fn has_flag(body: &Body, flag: u32) -> bool {
    u32::try_from(float_to_int(body.flags)).is_ok_and(|flags| flags & flag != 0)
}

/// Whether `body` is a client.
#[must_use]
pub(crate) fn is_client(body: &Body) -> bool {
    has_flag(body, FL_CLIENT)
}

/// Whether `body` is alive (BOT-3.1).
#[must_use]
pub(crate) fn alive(body: &Body) -> bool {
    body.deadflag == 0.0 && body.health > 0.0
}

/// `FL_CHAINED` of `flags2` (`constant.hc`), held by chains: `UseInventoryItem` refuses the
/// flask then.
const FL_CHAINED: u32 = 2048;

/// Whether a Hexen II player `me` drinks a flask (BOT-10.5): it carries one, its health is
/// below half its `max_health`, and it is not held by chains.
pub(crate) fn drinks(me: &Body) -> bool {
    match &me.game {
        GameBody::Hexen2(h2) => h2.as_ref(),
        GameBody::Quake | GameBody::QuakeWorld => None,
    }
    .is_some_and(|h2| {
        let chained = u32::try_from(float_to_int(h2.flags2)).is_ok_and(|f| f & FL_CHAINED != 0);
        h2.cnt_h_boost > 0.0 && me.health < h2.max_health / 2.0 && !chained
    })
}

/// How far a bot sees, and how far to either side of where it looks (BOT-3.2).
pub(crate) const SIGHT_RANGE: f32 = 2048.0;
pub(crate) const SIGHT_CONE: f32 = 90.0;

/// Whether `body` is where `me` could see it (BOT-3.2), before the line to it is traced: in
/// range and within the cone of where it looks; and the two ends of that line.
#[must_use]
pub(crate) fn in_sight(me: &Body, body: &Body) -> Option<(Vec3, Vec3)> {
    let from = eye(me);
    let to = middle(body);
    if distance(from, to) > SIGHT_RANGE {
        return None;
    }
    let [_, yaw] = angles_to(from, to);
    (angle_between(me.v_angle[1], yaw).abs() <= SIGHT_CONE).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use qs_sim::ClientId;

    use super::{Goal, Mind, Skill};

    // spec NAV-6.12, BOT-12.6: a player whose level begins again has left off what it was doing, and is
    // no longer without a way on
    #[test]
    fn a_player_begins_its_level_again_with_nothing_in_hand() {
        let mut mind = Mind::new(ClientId::FIRST, Skill::Normal, 1);
        (mind.has_no_way_on, mind.is_done, mind.chosen_at) = (true, true, 3.0);
        mind.level_begins_again();
        assert!(!mind.has_no_way_on() && !mind.is_done);
        assert_eq!(
            (mind.goal, mind.chosen_at),
            (Goal::LookAbout, f64::NEG_INFINITY)
        );
    }
}
