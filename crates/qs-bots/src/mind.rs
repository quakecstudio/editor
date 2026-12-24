// SPDX-License-Identifier: GPL-3.0-or-later

//! A bot's mind (BOT-3 to BOT-7): each frame, from what it sees, the move a client in its place
//! sends: where it goes in the level, what it fights and aims at, which weapon it holds, and
//! fire pressed to respawn.

use qc_progs::Progs;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_map_gen::playable::{Avoid, Graph, Mover, Place, Touch};
use qs_nav::{Areas, Goal as To, Hits, Mover as NavMover, Navigator, Step};
use qs_sim::collision::Collision;
use qs_sim::{
    Body, BotSkill, ClientId, GameBody, PLAYER_FEET, PLAYER_HALF_WIDTH, STEP_HEIGHT, UserCmd,
    World, WorldError,
};
use qs_units::{Axis, Vec3};

use crate::aim::{angle_between, angles_to};
use crate::fight::Fight;
use crate::goals::{HELD_WEAPON, choose, follow_need};
use crate::rng::BotRng;
use crate::weapons::{Reach, Weapons};

/// The button of a move that fires (PHYS-9.6).
pub(crate) const ATTACK: u8 = 1;
/// How fast a bot asks to move, in units a second.
pub(crate) const RUN: f32 = 400.0;
/// How long a bot keeps a goal before choosing again, in seconds (BOT-4.25).
const RECHOOSE: f64 = 4.0;
/// How long a bot that has come to its goal, or found no way there, waits before it chooses again
/// (BOT-4.25), so that one with nowhere to go asks for ways twice a second, not each frame.
const RETRY: f64 = 0.5;
/// How long an item or a foe that a bot did not get is passed over the first time (BOT-4.26), in seconds, and
/// the most times that this doubles.
const PASSED_OVER: f64 = 10.0;
const DOUBLES: u8 = 6;
/// How long a bot goes for an item or a foe (BOT-4.26): this many seconds, and one more for each so many
/// units of its way there, half of what it runs in one.
const GOES_FOR: f64 = 10.0;
const GOES_ALONG: f32 = 160.0;
/// How near a foe is, across, that a bot with a blade in hand runs straight at it, twice the
/// blade's reach of 64 (BOT-6.4).
const CLOSE_IN: f32 = 128.0;
/// How far a route keeps the side of a walker's box from a thing that stands in its way (BOT-2.15): half a pace of the
/// graph, as a walker passes near the places of its route and not through them.
const THING_CLEAR: f32 = 8.0;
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

/// What a route of `graph` keeps out of as the game has the level now (BOT-2.7): the places whose
/// door, train or plat is none of `bodies` where it bears a player there, or on its way back, and
/// the doors shut to `me` (BOT-2.23, BOT-2.27). It goes round the places that a thing standing in
/// the level takes up (BOT-2.15), a brush model as `collision` has its shape.
#[must_use]
pub fn away(graph: &Graph, bodies: &[Body], me: &Body, collision: &Collision) -> Avoid {
    let things: Vec<&Body> = bodies.iter().filter(|body| body.is_thing()).collect();
    movers_away(graph, bodies, me).and_taken(graph.places_where(|at| {
        let mut feet = at;
        feet[Axis::Z] -= PLAYER_FEET;
        things
            .iter()
            .any(|thing| thing.blocks_at(collision, feet, THING_CLEAR))
    }))
}

/// What a route of `graph` keeps out of for the level's movers alone (BOT-2.7): the places whose
/// door, train or plat bears no player there now, and the doors shut to `me`.
#[must_use]
pub fn movers_away(graph: &Graph, bodies: &[Body], me: &Body) -> Avoid {
    graph.away(|model| mover(bodies, me, model))
}

/// Where `bodies` have the map's brush model `model` now, and whether a touch of `me`'s opens it
/// (BOT-2.27); `None` when there is none.
pub(crate) fn mover(bodies: &[Body], me: &Body, model: usize) -> Option<Mover> {
    bodies
        .iter()
        .find(|body| is_model(body, model))
        .map(|body| Mover {
            origin: body.origin,
            nextthink: body.nextthink,
            velocity: body.velocity,
            touch: if body.opens_to(me) {
                Touch::Opens
            } else {
                Touch::Shut
            },
        })
}

/// Whether a plat on its way back down will bear a walker that stands at `at` at the point
/// `place` of `graph`, and is not under it already (BOT-4.9). `me` is the walker.
pub(crate) fn lift_comes(graph: &Graph, bodies: &[Body], me: &Body, place: Vec3) -> bool {
    let at = standing(me);
    let ridden = |model| {
        bodies
            .iter()
            .any(|body| is_model(body, model) && is_under(body, at))
    };
    graph
        .coming(place, |model| mover(bodies, me, model))
        .is_some_and(|model| !ridden(model))
}

/// Whether `body` is the map's brush model `model`: the map's own is 1, and `*n` is n + 1.
fn is_model(body: &Body, model: usize) -> bool {
    u16::try_from(model)
        .ok()
        .and_then(|model| model.checked_add(1))
        .is_some_and(|index| body.modelindex.total_cmp(&f32::from(index)).is_eq())
}

/// The place of `graph` a route starts from for a walker that stands at `at`, in the graph's
/// heights, as the game has the level now (BOT-2.7): the nearest of those `away` does not keep it
/// out of, as beside a bridge that is not in; but the nearest of all for one on a door or a train
/// that bears a player somewhere, as a boat between its stops, from which no other is walked to. One on
/// top of a thing starts from the nearest place the thing does not take up (BOT-2.15).
#[must_use]
pub fn route_start(graph: &Graph, bodies: &[Body], at: Vec3, away: &Avoid) -> Option<Place> {
    let borne = bodies
        .iter()
        .filter(|body| is_under(body, at))
        .any(|body| graph.bearers().any(|model| is_model(body, model)));
    let on_thing = bodies
        .iter()
        .any(|body| body.is_thing() && is_under(body, at));
    if borne {
        graph.nearest(at)
    } else if on_thing {
        graph.nearest_free(at, away)
    } else {
        graph.nearest_not_in(at, away)
    }
}

/// Whether a walker that stands at `at` has its feet at the top of the box of `body`, its own box
/// over it.
fn is_under(body: &Body, at: Vec3) -> bool {
    body.is_across(at, PLAYER_HALF_WIDTH)
        && (at.z() - PLAYER_FEET - body.top()).abs() <= Body::LINK_MARGIN
}

impl<'a> View<'a> {
    /// The frame's length as an `f32`.
    pub(crate) fn seconds(&self) -> f32 {
        double_to_float(self.frametime)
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
    /// The foe of this edict, which it chases with a blade in hand (BOT-6.4).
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

/// A level that a bot goes about in: its areas and the game that runs it.
pub type Level<'a> = (&'a Areas, &'a World, &'a Progs<'a>);

/// A bot's mind (BOT-3 to BOT-8).
#[derive(Clone, Debug)]
pub struct Mind {
    id: ClientId,
    skill: BotSkill,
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
    /// The items and the foes that it has gone for (BOT-4.26).
    sought: Vec<Sought>,
    /// Whether it has come to its goal, or found no way there.
    is_done: bool,
    /// Whether it has found no way out of the level from where it is (BOT-4.28).
    is_trapped: bool,
    /// The foe it last chose its goal for, with or without a way to it (BOT-6.4).
    chased: Option<usize>,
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

/// Where `body` stands in its graph's heights (BOT-10.7): its feet, `absmin` and the margin
/// `SV_LinkEdict` took off it, and [`PLAYER_FEET`] above them, a Quake player's origin.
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
    pub fn new(id: ClientId, skill: BotSkill, seed: u64) -> Self {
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
            sought: Vec::new(),
            is_done: false,
            is_trapped: false,
            chased: None,
        }
    }

    /// The mind with what it is in the level for, to play when none is given.
    #[must_use]
    pub const fn with_purpose(mut self, purpose: Purpose) -> Self {
        self.purpose = purpose;
        self
    }

    /// What it knows of the level it is in, `None` before its first move there.
    #[must_use]
    pub const fn navigator(&self) -> Option<&Navigator> {
        self.navigator.as_ref()
    }

    /// Whether it is to leave the level and has found no way out from where it is. Its host then has it send
    /// `kill`, as a person would that is trapped (BOT-4.28).
    #[must_use]
    pub const fn is_trapped(&self) -> bool {
        self.is_trapped
    }

    /// Its slot.
    #[must_use]
    pub const fn id(&self) -> ClientId {
        self.id
    }

    /// Its skill.
    #[must_use]
    pub const fn skill(&self) -> BotSkill {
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
        self.begins_anew();
    }

    /// It has no goal, and chooses one at its next move.
    fn begins_anew(&mut self) {
        self.goal = Goal::LookAbout;
        self.is_done = false;
        self.chosen_at = f64::NEG_INFINITY;
    }

    /// The move it sends this frame in `level` (BOT-3 to BOT-7). With no level that it can go about in, it
    /// stands where it is and fights (BOT-7.2).
    pub fn decide(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        level: Option<Level<'_>>,
    ) -> UserCmd {
        let me = view.me;
        if me.deadflag != 0.0 {
            return self.respawn(me);
        }
        let still = UserCmd {
            angles: me.v_angle,
            ..UserCmd::default()
        };
        let known = level.and_then(|level| {
            let (areas, world, progs) = level;
            let navigator = self.navigator.take();
            let begins = || Some(Navigator::new(areas, &NavMover::of(world, progs, self.id)?));
            Some((level, navigator.or_else(begins)?))
        });
        let Some((level, mut navigator)) = known else {
            self.pressed = false;
            return self
                .fight
                .on_the_way(view, weapons, &mut self.rng, still, None);
        };
        self.fight.pick_foe(view);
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

    /// It leaves off what it was doing, to begin again elsewhere.
    fn dies(&mut self) {
        self.begins_anew();
        self.fight.forget();
    }

    /// A dead bot's move (BOT-3.3): fire released, then pressed, in turn.
    fn respawn(&mut self, me: &Body) -> UserCmd {
        self.pressed = !self.pressed;
        self.is_trapped = false;
        self.dies();
        if let Some(navigator) = &mut self.navigator {
            navigator.dies();
        }
        UserCmd {
            angles: me.v_angle,
            buttons: if self.pressed { ATTACK } else { 0 },
            ..UserCmd::default()
        }
    }

    /// The move it sends this frame as it goes where `navigator` takes it to come to `to` in the level
    /// `areas` of `world`, fighting the foes it sees on the way.
    pub fn explore(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        navigator: &mut Navigator,
        to: To,
        (areas, world, progs): (&Areas, &World, &Progs<'_>),
    ) -> UserCmd {
        if view.me.deadflag != 0.0 {
            navigator.dies();
            return self.respawn(view.me);
        }
        self.pressed = false;
        let reach = weapons.best(view.me).map(|weapon| weapon.reach);
        navigator.hits(match reach {
            Some(Reach::Melee) => Hits::Beside,
            Some(Reach::Ranged) | None => Hits::Afar,
        });
        let step = navigator.step(areas, world, progs, self.id, to);
        self.is_trapped = to == To::Exit && step == Step::NoWay;
        if self.is_trapped {
            // The `kill` that this asks for has it begin again at once, with no death that it sees.
            self.dies();
            navigator.dies();
            return UserCmd {
                angles: view.me.v_angle,
                ..UserCmd::default()
            };
        }
        let going = match step {
            Step::Go(going) => going,
            Step::Arrived | Step::NoWay => {
                self.is_done = true;
                if let Some(edict) = self.goal.sought() {
                    self.passes_over(edict, view.time);
                }
                UserCmd {
                    angles: view.me.v_angle,
                    ..UserCmd::default()
                }
            }
        };
        let target = navigator.target();
        let target = target.and_then(|n| view.bodies.iter().find(|body| body.number == n));
        self.fight
            .on_the_way(view, weapons, &mut self.rng, going, target)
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

    /// It goes for `edict`, whose way is so long.
    fn goes_for(&mut self, edict: usize, length: f32) {
        let most = GOES_FOR + f64::from(length / GOES_ALONG);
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

    /// Where it goes this frame (BOT-4.25), a goal chosen when it needs one, by the ways that it knows.
    fn heads_for(&mut self, view: &View<'_>, weapons: &Weapons, ways: &mut Ways<'_>) -> To {
        if self.is_too_long(view.frametime)
            && let Some(edict) = self.goal.sought()
        {
            self.passes_over(edict, view.time);
            self.begins_anew();
        }
        let chased = self.fight.chased(view, weapons).map(|foe| foe.number);
        let chased = chased.filter(|&foe| !self.is_passed_over(foe, view.time));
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
            Goal::Item(n) => find(n).map_or(To::Anywhere, |item| To::Place(taken_from(item))),
            Goal::Friend(n) | Goal::Foe(n) => {
                find(n).map_or(To::Anywhere, |body| To::Place(standing(body)))
            }
            Goal::LookAbout => match self.purpose {
                Purpose::Play => To::Anywhere,
                Purpose::Leave => To::Exit,
            },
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
        goals.extend(foe.map(|foe| (Goal::Foe(foe.number), f32::INFINITY, standing(foe))));
        let least = match self.purpose {
            Purpose::Play => 0.0,
            Purpose::Leave => HELD_WEAPON,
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
        let lengths = ways.to(self.id, &points);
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
                self.goes_for(edict, length.unwrap_or(0.0));
            }
            return goal;
        }
        if matches!(self.goal, Goal::Wander(_)) && !self.is_done {
            return self.goal;
        }
        // Once it has seen what there is, it goes where it has been.
        if self.goal == Goal::LookAbout
            && self.is_done
            && let Some(at) = ways.anywhere(self.id, &mut self.rng)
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
    /// How long the way of client `id` to each of `points` is, `None` for one it knows no way to.
    fn to(&mut self, id: ClientId, points: &[Vec3]) -> Vec<Option<f32>> {
        match self {
            Self::Known((areas, world, progs), navigator) => {
                navigator.ways_to(areas, world, progs, id, points)
            }
            #[cfg(test)]
            Self::Long(long) => points.iter().map(|&point| long(point)).collect(),
        }
    }

    /// A place that client `id` has seen, by `rng`.
    fn anywhere(&self, id: ClientId, rng: &mut BotRng) -> Option<Vec3> {
        match self {
            Self::Known((areas, world, progs), navigator) => {
                let n = rng.below(navigator.known().0);
                navigator.place_seen(areas, world, progs, id, n)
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

/// `FL_CLIENT`, `FL_MONSTER` and `FL_ONGROUND` (`defs.qc`).
const FL_CLIENT: u32 = 8;
const FL_MONSTER: u32 = 32;
pub(crate) const FL_ONGROUND: u32 = 512;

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
