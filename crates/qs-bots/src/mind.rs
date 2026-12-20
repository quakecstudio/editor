// SPDX-License-Identifier: GPL-3.0-or-later

//! A bot's mind (BOT-3 to BOT-7): each frame, from what it sees, the move a client in its place
//! sends: where it goes along the graph, what it fights and aims at, which weapon it holds, and
//! fire pressed to respawn.

use qc_progs::Progs;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_map_gen::playable::{Avoid, Graph, Mover, Place, Route, Wading};
use qs_sim::collision::Collision;
use qs_sim::{
    Body, BotSkill, ClientId, GameBody, PLAYER_FEET, PLAYER_HALF_WIDTH, STEP_HEIGHT, UserCmd,
    World, WorldError,
};
use qs_units::{Axis, Bounds, Vec3};

use crate::aim::{Aim, FIRE_CONE, angle_between, angles_to, turned};
use crate::goals::{choose, follow_need};
use crate::menu;
use crate::rng::BotRng;
use crate::walk::{Leap, Progress, REACHED_ACROSS, REACHED_HEIGHT, Stride, Swim, Walk};
use crate::weapons::{Reach, Weapons};

/// The buttons of a move (PHYS-9.6): attack, and jump.
const ATTACK: u8 = 1;
const JUMP: u8 = 2;
/// How fast a bot asks to move (BOT-7.1), in units a second, and to swim up.
pub(crate) const RUN: f32 = 400.0;
const SWIM_UP: f32 = 200.0;
/// How long a bot keeps a route before choosing again, in seconds (BOT-4.1).
const RECHOOSE: f64 = 4.0;
/// How long a bot whose route is done, or that found none, waits before it chooses again
/// (BOT-4.1), so that one with nowhere to go searches the graph twice a second, not each frame.
const RETRY: f64 = 0.5;
/// How long an item a bot reached is passed over (BOT-4.5), in seconds.
const VISITED: f64 = 10.0;
/// How near a foe is, across, that a bot with a blade in hand runs straight at it, twice the
/// blade's reach of 64 (BOT-6.4).
const CLOSE_IN: f32 = 128.0;
/// How long apart a bot draws a fresh aim error, and sends a weapon's impulse, in seconds
/// (BOT-5.1, BOT-6.2).
const ERROR_TIME: f64 = 0.5;
const IMPULSE_TIME: f64 = 0.5;
/// How far a route keeps the side of a walker's box from a thing that stands in its way (BOT-2.15): half a pace of the
/// graph, as a walker passes near the places of its route and not through them.
const THING_CLEAR: f32 = 8.0;
/// How many places a bot with nothing to go to tries at random (BOT-4.1).
const WANDER_TRIES: usize = 4;
/// No aim error.
const NO_ERROR: [f32; 2] = [0.0, 0.0];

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
/// door, train or plat is none of `bodies` where it bears a player there, or on its way back. It goes
/// round the places that a thing standing in the level takes up (BOT-2.15), a brush model as
/// `collision` has its shape.
#[must_use]
pub fn away(graph: &Graph, bodies: &[Body], collision: &Collision) -> Avoid {
    let things: Vec<&Body> = bodies.iter().filter(|body| body.is_thing()).collect();
    // A trigger's box in the game is its model's, grown by 1 each way (START-2.2).
    let standing = |bounds: Bounds| {
        bodies.iter().any(|body| {
            let [low, high] = [
                body.abs.mins() - bounds.mins(),
                body.abs.maxs() - bounds.maxs(),
            ];
            Axis::ALL.iter().all(|&axis| {
                (low[axis] + LINKED_GROWTH).abs() <= LINKED_SLACK
                    && (high[axis] - LINKED_GROWTH).abs() <= LINKED_SLACK
            })
        })
    };
    graph
        .away_where(|model| mover(bodies, model), standing)
        .and_taken(graph.places_where(|at| {
            let mut feet = at;
            feet[Axis::Z] -= PLAYER_FEET;
            things
                .iter()
                .any(|thing| thing.blocks_at(collision, feet, THING_CLEAR))
        }))
}

/// How far `SV_LinkEdict` grows the box of a linked entity that is not an item, each way
/// (START-2.2).
const LINKED_GROWTH: f32 = 1.0;
/// How far a trigger's box in the game may be from its model's grown by [`LINKED_GROWTH`], for
/// the rounding of the two.
const LINKED_SLACK: f32 = 0.5;

/// Where `bodies` have the map's brush model `model` now, `None` when there is none.
pub(crate) fn mover(bodies: &[Body], model: usize) -> Option<Mover> {
    bodies
        .iter()
        .find(|body| is_model(body, model))
        .map(|body| Mover {
            origin: body.origin,
            nextthink: body.nextthink,
            velocity: body.velocity,
        })
}

/// Whether a plat on its way back down will bear a walker that stands at `at` at the point
/// `place` of `graph`, and is not under it already (BOT-4.9).
pub(crate) fn lift_comes(graph: &Graph, bodies: &[Body], place: Vec3, at: Vec3) -> bool {
    let ridden = |model| {
        bodies
            .iter()
            .any(|body| is_model(body, model) && is_under(body, at))
    };
    graph
        .coming(place, |model| mover(bodies, model))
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
    fn seconds(&self) -> f32 {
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

/// Where a bot is going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    /// The item of this edict.
    Item(usize),
    /// The friend of this edict.
    Friend(usize),
    /// The foe of this edict, which it chases with a blade in hand (BOT-6.4).
    Foe(usize),
    /// A place of the graph.
    Wander,
}

/// A bot's mind (BOT-3 to BOT-8).
#[derive(Clone, Debug)]
pub struct Mind {
    id: ClientId,
    skill: BotSkill,
    aim: Aim,
    rng: BotRng,
    /// The route it walks, and the place of it it goes to next (BOT-4.8).
    walk: Walk,
    goal: Option<Goal>,
    /// When it chose.
    chosen_at: f64,
    /// The foe it fights, and since when it has seen it.
    foe: Option<(usize, f64)>,
    /// Its aim's error, and when it was drawn.
    error: ([f32; 2], f64),
    /// When it last sent a weapon's impulse.
    impulse_at: f64,
    /// The impulse of the menu's choice it took and has not yet sent (BOT-7.3).
    choice: Option<u8>,
    /// Whether it pressed fire last frame while dead (BOT-3.3).
    pressed: bool,
    /// The items it reached, each with when (BOT-4.5).
    visited: Vec<(usize, f64)>,
    /// Whether its route is done and it should choose again.
    stale: bool,
    /// The foe it last chose its goal for, with or without a route to it (BOT-6.4).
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
            aim: Aim::of(skill),
            rng: BotRng::new(seed, id),
            walk: Walk::default(),
            goal: None,
            chosen_at: f64::NEG_INFINITY,
            foe: None,
            error: (NO_ERROR, f64::NEG_INFINITY),
            impulse_at: f64::NEG_INFINITY,
            choice: None,
            pressed: false,
            visited: Vec::new(),
            stale: true,
            chased: None,
        }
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
        let choices = menu::choices(text);
        if !choices.is_empty() {
            self.choice = choices.get(self.rng.below(choices.len())).copied();
        }
    }

    /// The move it sends this frame (BOT-3 to BOT-7).
    pub fn decide(&mut self, view: &View<'_>, graph: Option<&Graph>, weapons: &Weapons) -> UserCmd {
        let me = view.me;
        if me.deadflag != 0.0 {
            return self.respawn(me);
        }
        self.pressed = false;
        let look = [me.v_angle[0], me.v_angle[1]];
        let step = self.aim.turn * view.seconds();
        let mut cmd = UserCmd::default();
        // What to fight (BOT-3.2): the foe it fights while it still sees it, else the nearest.
        self.foe = self.pick_foe(view);
        let aim = self.aim_at(view);
        // Where to go (BOT-4), after the foe it fights with a blade in hand (BOT-6.4).
        let chase = self.chased(view, weapons);
        if let Some(graph) = graph {
            self.walk(view, graph, weapons, chase, &mut cmd);
        }
        self.walk.advance(me);
        let want = aim.unwrap_or_else(|| {
            let toward = self.walk.next_place();
            toward.map_or(look, |point| {
                let [_, yaw] = angles_to(me.origin, point);
                [0.0, yaw]
            })
        });
        let [pitch, yaw] = turned(look, want, step);
        cmd.angles = [pitch, yaw, 0.0];
        // The move asked for is where it goes, from where it now looks (BOT-7.1): straight at
        // the foe it chases once it is close and level (BOT-6.4), else along its route.
        match chase.filter(|foe| graph.is_some() && is_close(me, foe)) {
            Some(foe) => {
                let [_, toward] = angles_to(me.origin, foe.origin);
                run_along(yaw, toward, &mut cmd);
            }
            None => self.steer(me, yaw, &mut cmd),
        }
        // Fire (BOT-5.3).
        if let (Some(aim), Some((_, since))) = (aim, self.foe) {
            let seen_long = view.time - since >= f64::from(self.aim.reaction);
            let on_target = angle_between(yaw, aim[1]).abs() <= FIRE_CONE
                && angle_between(pitch, aim[0]).abs() <= FIRE_CONE;
            if seen_long && on_target {
                cmd.buttons |= ATTACK;
            }
        }
        // A menu's choice (BOT-7.3), else a flask (BOT-10.5), else the weapon (BOT-6.2).
        if view.time - self.impulse_at >= IMPULSE_TIME {
            let impulse = if let Some(choice) = self.choice.take() {
                Some(choice)
            } else if drinks(me) {
                Some(IMPULSE_FLASK)
            } else {
                weapons
                    .best(me)
                    .filter(|best| !best.in_hand(me))
                    .map(|best| best.impulse)
            };
            if let Some(impulse) = impulse {
                cmd.impulse = impulse;
                self.impulse_at = view.time;
            }
        }
        cmd
    }

    /// Where it aims, pitch and yaw, at the foe it fights (BOT-5.1): the middle of the foe's box
    /// from its eye, off by its error, drawn afresh every half second.
    pub(crate) fn aim_at(&mut self, view: &View<'_>) -> Option<[f32; 2]> {
        let (foe, _) = self.foe?;
        let body = view.bodies.iter().find(|b| b.number == foe)?;
        let [pitch, yaw] = angles_to(eye(view.me), middle(body));
        if view.time - self.error.1 >= ERROR_TIME {
            self.error = (self.aim.draw_error(&mut self.rng), view.time);
        }
        let [ep, ey] = self.error.0;
        Some([pitch + ep, yaw + ey])
    }

    /// A dead bot's move (BOT-3.3): fire released, then pressed, in turn.
    fn respawn(&mut self, me: &Body) -> UserCmd {
        self.pressed = !self.pressed;
        self.walk = Walk::default();
        self.stale = true;
        self.foe = None;
        UserCmd {
            angles: me.v_angle,
            buttons: if self.pressed { ATTACK } else { 0 },
            ..UserCmd::default()
        }
    }

    /// The foe it fights (BOT-3.2): the one it fights when it still sees it, else the nearest
    /// it sees, with since when it has seen it.
    fn pick_foe(&self, view: &View<'_>) -> Option<(usize, f64)> {
        if let Some((foe, since)) = self.foe
            && view.seen.contains(&foe)
        {
            return Some((foe, since));
        }
        let me = view.me.origin;
        view.seen
            .iter()
            .filter_map(|&n| view.bodies.iter().find(|b| b.number == n))
            .map(|body| (body.number, distance(me, body.origin)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| (n, view.time))
    }

    /// Walks its route, choosing a goal and a route to it when it needs one (BOT-4.1,
    /// BOT-4.8).
    fn walk(
        &mut self,
        view: &View<'_>,
        graph: &Graph,
        weapons: &Weapons,
        chase: Option<&Body>,
        cmd: &mut UserCmd,
    ) {
        let me = view.me;
        self.visited.retain(|&(_, at)| view.time - at < VISITED);
        if let Some(Goal::Item(item)) = self.goal
            && let Some(body) = view.bodies.iter().find(|b| b.number == item)
        {
            let (across, up) = apart(me.origin, body.origin);
            if across <= REACHED_ACROSS * 2.0 && up.abs() <= REACHED_HEIGHT {
                self.visited.push((item, view.time));
                self.stale = true;
            }
        }
        if self.walk.progress(view.time, me) == Progress::Stuck {
            self.stale = true;
            cmd.buttons |= JUMP;
            // An item it is stuck short of is passed over as one reached is (BOT-4.6).
            if let Some(Goal::Item(item)) = self.goal {
                self.visited.push((item, view.time));
            }
        }
        let since = view.time - self.chosen_at;
        let done = self.walk.is_done() && since >= RETRY;
        // A foe it chases moves: its route to it is chosen afresh every half second, and when
        // it starts or stops chasing, or chases another; a foe with no route to it leaves the
        // goal it chose instead as BOT-4.1 says (BOT-6.4).
        let chased = chase.map(|foe| foe.number);
        let chasing = matches!(self.goal, Some(Goal::Foe(_)));
        let rechase = chased != self.chased || chasing && since >= RETRY;
        if self.stale || done || rechase || since >= RECHOOSE {
            self.choose(view, graph, weapons, chase);
        }
        self.walk.watch_lifts(graph, view.bodies, me);
    }

    /// Walks `route` from its start, as though it had chosen it.
    #[cfg(test)]
    pub(crate) fn follow(&mut self, route: Vec<Vec3>, time: f64) {
        self.walk.follow(route, time);
        self.stale = false;
        self.chosen_at = time;
    }

    /// The friend it goes to, if any.
    #[cfg(test)]
    pub(crate) const fn friend_goal(&self) -> Option<usize> {
        match self.goal {
            Some(Goal::Friend(n)) => Some(n),
            Some(Goal::Item(_) | Goal::Foe(_) | Goal::Wander) | None => None,
        }
    }

    /// The route it walks.
    #[cfg(test)]
    pub(crate) fn route(&self) -> &[Vec3] {
        self.walk.route()
    }

    /// The foe it chases, if any.
    #[cfg(test)]
    pub(crate) const fn foe_goal(&self) -> Option<usize> {
        match self.goal {
            Some(Goal::Foe(n)) => Some(n),
            Some(Goal::Item(_) | Goal::Friend(_) | Goal::Wander) | None => None,
        }
    }

    /// The item it goes for, if any.
    #[cfg(test)]
    pub(crate) const fn item_goal(&self) -> Option<usize> {
        match self.goal {
            Some(Goal::Item(n)) => Some(n),
            Some(Goal::Friend(_) | Goal::Foe(_) | Goal::Wander) | None => None,
        }
    }

    /// Chooses a goal and its route (BOT-4.1 to BOT-4.3, BOT-4.5): the foe it chases, when it
    /// has a route to it (BOT-6.4).
    fn choose(&mut self, view: &View<'_>, graph: &Graph, weapons: &Weapons, chase: Option<&Body>) {
        self.chosen_at = view.time;
        self.stale = false;
        self.chased = chase.map(|foe| foe.number);
        let (goal, route) = self.pick_goal(view, graph, weapons, chase).unzip();
        self.goal = goal;
        // Followed once, with the route it walks from now on, which a plat it called is kept for.
        let route = route.map_or_else(Vec::new, |route| route.points().to_vec());
        self.walk.follow(route, view.time);
        self.walk.start_clear(graph);
    }

    /// The goal it chooses and its route there, `None` when no place it tries has one.
    fn pick_goal(
        &mut self,
        view: &View<'_>,
        graph: &Graph,
        weapons: &Weapons,
        chase: Option<&Body>,
    ) -> Option<(Goal, Route)> {
        let me = view.me;
        // BOT-4.21: a bot's routes open no shut door; one blocked by a door chooses again.
        let away = away(graph, view.bodies, view.collision).opening_nothing();
        let from = route_start(graph, view.bodies, standing(me), &away)?;
        let way = |to: Place| graph.route_avoiding(from, to, &away, Wading::Through);
        if let Some(foe) = chase
            && let Some(route) = graph.nearest(standing(foe)).and_then(way)
        {
            return Some((Goal::Foe(foe.number), route));
        }
        let mut goals: Vec<(Goal, f32, Place)> = Vec::new();
        for body in view.bodies {
            if self.visited.iter().any(|&(n, _)| n == body.number) {
                continue;
            }
            let need = weapons.item_need(me, body);
            if need <= 0.0 {
                continue;
            }
            let [x, y, z] = body.origin.get();
            if let Some(place) = graph.nearest(Vec3::new(x, y, z + PLAYER_FEET)) {
                goals.push((Goal::Item(body.number), need, place));
            }
        }
        if view.mode == Mode::Coop
            && let Some(friend) = view.nearest_friend()
        {
            // A friend near enough weighs nothing, which `choose` passes over.
            let need = follow_need(distance(me.origin, friend.origin));
            if let Some(place) = graph.nearest(standing(friend)) {
                goals.push((Goal::Friend(friend.number), need, place));
            }
        }
        let places: Vec<Place> = goals.iter().map(|&(_, _, place)| place).collect();
        let routes = graph.routes(from, &places, &away);
        let weighed: Vec<(f32, Option<f32>)> = goals
            .iter()
            .zip(&routes)
            .map(|(&(_, need, _), route)| (need, route.as_ref().map(|r| r.length())))
            .collect();
        if let Some(best) = choose(&weighed)
            && let (Some(&(goal, _, _)), Some(Some(route))) = (goals.get(best), routes.get(best))
        {
            return Some((goal, route.clone()));
        }
        // Nothing to go to: a place at random.
        for _ in 0..WANDER_TRIES {
            let Some(place) = graph.place(self.rng.below(graph.len())) else {
                break;
            };
            if let Some(route) = way(place) {
                return Some((Goal::Wander, route));
            }
        }
        None
    }

    /// The foe it fights, when its weapon in hand strikes only within reach, so it chases it
    /// (BOT-6.4).
    fn chased<'a>(&self, view: &View<'a>, weapons: &Weapons) -> Option<&'a Body> {
        let (foe, _) = self.foe?;
        weapons
            .in_hand(view.me)
            .filter(|weapon| weapon.reach == Reach::Melee)?;
        view.bodies.iter().find(|body| body.number == foe)
    }

    /// Looks for floor behind it as it goes back to run up to a gap (BOT-4.8).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when the trace stops the engine.
    pub(crate) fn watch_floor(
        &mut self,
        world: &mut World,
        progs: &Progs<'_>,
        me: &Body,
    ) -> Result<(), WorldError> {
        self.walk.watch_floor(world, progs, me)
    }

    /// The speeds, jump and swim of its stride toward the next place of its route, along the
    /// stride's heading, from where it looks at `yaw` (BOT-4.8, BOT-7.1).
    fn steer(&mut self, me: &Body, yaw: f32, cmd: &mut UserCmd) {
        let Some(Stride::Run {
            toward: _,
            yaw: heading,
            leap,
            swim,
        }) = self.walk.stride(me)
        else {
            return;
        };
        run_along(yaw, heading, cmd);
        match leap {
            Leap::Jump => cmd.buttons |= JUMP,
            Leap::Run => {}
        }
        match swim {
            Swim::Up => cmd.up = SWIM_UP,
            Swim::Down => cmd.up = -SWIM_UP,
            Swim::Level => {}
        }
    }
}

/// Whether `foe` is close enough to `me`, across, and level enough, within a step, that a bot
/// runs straight at it (BOT-6.4).
fn is_close(me: &Body, foe: &Body) -> bool {
    let (across, up) = apart(me.origin, foe.origin);
    across <= CLOSE_IN && up.abs() <= STEP_HEIGHT
}

/// The forward and side speeds of a run along `heading`, from where it looks at `yaw`
/// (BOT-7.1): its stride's heading along its route (BOT-4.8), or straight at a foe it chases.
fn run_along(yaw: f32, heading: f32, cmd: &mut UserCmd) {
    let off = angle_between(yaw, heading).to_radians();
    cmd.forward = RUN * off.cos();
    // `side` is to the right, a negative angle from the view.
    cmd.side = -RUN * off.sin();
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

/// Hexen II's impulse that uses the health flask, `Inventory_Quick(self.impulse - 99)` of
/// `INV_HP_BOOST` 2 (`impulse.hc`, BOT-10.5).
const IMPULSE_FLASK: u8 = 101;

/// `FL_CHAINED` of `flags2` (`constant.hc`), held by chains: `UseInventoryItem` refuses the
/// flask then.
const FL_CHAINED: u32 = 2048;

/// Whether a Hexen II player `me` drinks a flask (BOT-10.5): it carries one, its health is
/// below half its `max_health`, and it is not held by chains.
fn drinks(me: &Body) -> bool {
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
