// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's walk to a place (`docs/spec/agent-play.md`, AGPLAY-4): the player walks the
//! bots' route there as a bot walks it, holding its own buttons, so its moves go through its
//! client.
//!
//! Implements AGPLAY-4.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qc_vm::convert::float_to_int;
use qs_bots::{
    Avoid, Doorway, Graph, Leap, Place, Progress, Route, Stride, Swim, Wading, Walk, standing,
};
use qs_bridge::{
    self as bridge, ErrorCode, Foes, Id, MOST_ADVANCE_FRAMES, PlayerButton, RpcError, ViewTurn,
};
use qs_client::Client;
use qs_sim::{Body, CLIENT_EDICT, PLAYER_HALF_WIDTH, QcValue, STEP_HEIGHT};
use qs_units::{Axis, Bounds, Vec3};
use serde_json::{Value, json};

use super::super::{Game, GraphMaking, Reason, Server, State, f64_to_f32};
use super::digest::float;
use super::until::box_distance;
use super::view;
use super::{Advance, AdvanceEnd, Waiting, refused};

/// `FL_JUMPRELEASED`, the bit of the player's `flags` the game sets once it has read a move
/// without jump and clears as the player jumps, in Quake's, QuakeWorld's and Hexen II's
/// `client.qc` (AGPLAY-4.7).
const FL_JUMPRELEASED: i32 = 4096;

/// How far below a player in the air a walk looks for where it lands (AGPLAY-4.15,
/// `AGPLAY_LANDING_DEPTH`): farther than any fall the graph's moves make.
const LANDING_DEPTH: f32 = 4096.0;

/// How far from the place gone to the graph's place nearest it may be, `AGPLAY_PLACE_REACH`
/// (AGPLAY-4.31).
const PLACE_REACH: f32 = 64.0;

/// How far from a brush entity that opens when shot a place it is shot from may be,
/// `AGPLAY_SHOT_REACH` (AGPLAY-4.32): as far as id's bullets go, "`traceline (src, src +
/// direction*2048, FALSE, self);`" (`FireBullets`, `weapons.qc`).
const SHOT_REACH: f32 = 2048.0;

/// How slow across a player is let go at a walk's end, and for how many seconds at most it
/// stops, `AGPLAY_STOPPED` and `AGPLAY_STOP_MOST` (AGPLAY-4.23).
const STOPPED: f32 = 100.0;
const STOP_MOST: f64 = 0.25;

/// How far each way from where a walk was stuck on the world a move of the graph passes to be
/// left out of later routes, `AGPLAY_STUCK_REACH` (AGPLAY-4.28): half a player's width.
const STUCK_REACH: f32 = PLAYER_HALF_WIDTH;

/// How near the player a foe a digest has listed comes, in sight, to end a walk again,
/// `AGPLAY_KNOWN_FOE_NEAR` (AGPLAY-4.10): from its origin to the nearest point of the foe's box.
pub(super) const KNOWN_FOE_NEAR: f32 = 256.0;

/// The world's edict, whose box is the whole map: what a walk is stuck on when no edict is.
const WORLD: usize = 0;

/// How long at least, so a move made toward it has run, and at most a walk come to an edict that
/// stops a player runs at it, `AGPLAY_PRESS_LEAST` and `AGPLAY_PRESS_MOST` (AGPLAY-4.10).
const PRESS_LEAST: f64 = 0.1;
const PRESS_MOST: f64 = 1.0;

/// The speed toward an edict below which a player running at it is stopped by it,
/// `AGPLAY_PRESS_STOPPED` (AGPLAY-4.10).
const PRESS_STOPPED: f32 = 10.0;

/// The unit `SV_LinkEdict` grows an edict's box by each way (WORLD-6.2).
const GROWN: f32 = 1.0;

/// How far ahead of a player running at an edict there has to be floor, within a step under its
/// feet (AGPLAY-4.10).
const FLOOR_AHEAD: f32 = 24.0;

/// How long a walk that has set off what opens its way waits for a route to open, in seconds
/// (AGPLAY-4.30).
const OPEN_WAIT: f64 = 5.0;

/// Whether a route may go first to what opens the way (AGPLAY-4.30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ByOpener {
    /// It may, when no route leads to the goal as the level stands.
    Allowed,
    /// It goes to the goal or nowhere.
    Not,
}

/// A route a walk takes (AGPLAY-4.30): to its goal, or to what opens the way there first, with the
/// goal it goes on to then.
struct Leg {
    route: Route,
    to: Goal,
    then: Option<Goal>,
}

/// How a walk ended before its frames ran (AGPLAY-4.31, AGPLAY-4.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WalkEnd {
    /// No route leads there.
    NoRoute,
    /// A level was loaded.
    LevelChange,
    /// The player's client read a `svc_damage`.
    Damage,
    /// A foe came into the player's sight.
    Foe,
    /// The player heard a foe it does not see (AGPLAY-4.20).
    Sound,
    /// Every place of the route was come to.
    Arrived,
    /// The player moved less than 32 units in two seconds.
    Stuck,
}

impl WalkEnd {
    /// Its `end`, as `goto` answers it (AGPLAY-4.18).
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::NoRoute => "no_route",
            Self::LevelChange => "level_change",
            Self::Damage => "damage",
            Self::Foe => "foe",
            Self::Sound => "sound",
            Self::Arrived => "arrived",
            Self::Stuck => "stuck",
        }
    }
}

/// A `goto` waiting for the bots' graph before its walk starts (AGPLAY-4.31): its request, the
/// place it goes to, the frames it asked for and the level it was asked on.
#[derive(Clone, Debug)]
pub(super) struct Routing {
    id: Id,
    to: Goal,
    /// Whether the route may go through slime and lava (AGPLAY-4.29).
    wading: Wading,
    /// Whether it goes on past the foes it meets (AGPLAY-4.24).
    foes: Foes,
    asked: u32,
    /// The levels loaded when it was asked for (AGPLAY-3.3).
    levels: u32,
}

/// How a walk reaches an edict (AGPLAY-4.31, AGPLAY-4.32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// From a place within reach of its box, as a player touches it.
    Touch,
    /// From a place the player's gun has a clear shot at it from: what a shot sets off.
    Shot,
}

/// What a walk goes to (AGPLAY-4.31): a point, or an edict's box, which a place of the graph
/// may be within reach of, so a wide door is reached from the floor before it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// A point.
    Point(Vec3),
    /// An edict: its number, where a player stands on it, its box, `absmin` to `absmax`, and how
    /// it is reached.
    Edict {
        number: usize,
        at: Vec3,
        abs: Bounds,
        reach: Reach,
    },
}

impl Goal {
    /// The goal of walking to `body`'s box: one shot from afar when a shot is what sets it off
    /// (AGPLAY-4.32).
    fn box_of(body: &Body) -> Self {
        let shot = body.opens_when_shot();
        Self::Edict {
            number: body.number,
            at: standing_on(body),
            abs: Bounds::new(body.abs.mins(), body.abs.maxs()),
            reach: if shot { Reach::Shot } else { Reach::Touch },
        }
    }

    /// Whether a sight line from `from` reaches it (AGPLAY-4.31): one to the point meets nothing
    /// or stops within `AGPLAY_SURFACE_REACH` of it, one to the middle of the edict's box meets
    /// nothing or that edict.
    /// An edict reached by a shot is in line when the player's gun, there, has a clear shot at the
    /// middle of its box (AGPLAY-4.32, AGPLAY-5.6).
    fn in_line(
        self,
        world: &mut qs_sim::World,
        progs: &Progs<'_>,
        from: Vec3,
    ) -> Result<bool, qs_sim::WorldError> {
        let (to, edict) = match self {
            Self::Point(at) => (at, None),
            Self::Edict {
                number,
                abs,
                reach: Reach::Shot,
                ..
            } => {
                let gun = from.with_z(from.z() + view::GUN_HEIGHT);
                let hit = world.trace_line_past(progs, gun, abs.centre(), CLIENT_EDICT)?;
                return Ok(view::Shot::of(&hit, number) == view::Shot::Clear);
            }
            Self::Edict { number, abs, .. } => (abs.centre(), Some(number)),
        };
        let hit = world.sight_line(progs, from, to)?;
        Ok(match (hit.point, edict) {
            (None, _) => true,
            (Some(_), Some(number)) => hit.edict.is_some_and(|hit| hit.index() == number),
            (Some(stop), None) => box_distance(stop, Bounds::at(to)) <= view::SURFACE_REACH,
        })
    }

    /// The places of `graph` within reach of it, nearest first, that a sight line from reaches it
    /// (AGPLAY-4.31), so a place behind a wall is not gone to. For an edict the nearest is the
    /// nearest its box, so a button is walked to from the floor before its face.
    fn places_in_line(
        self,
        graph: &Graph,
        world: &mut qs_sim::World,
        progs: &Progs<'_>,
    ) -> Vec<Place> {
        let reach = match self {
            Self::Edict {
                reach: Reach::Shot, ..
            } => SHOT_REACH,
            Self::Point(_) | Self::Edict { .. } => PLACE_REACH,
        };
        let mut places: Vec<(f32, Place)> = graph
            .nearest_kept(self.at(), |point| self.distance(point) <= reach)
            .into_iter()
            .filter_map(|place| {
                let point = graph.point(place)?;
                let in_line = self.in_line(world, progs, point).unwrap_or_else(|error| {
                    tracing::warn!(%error, "the walk's goal was not traced");
                    false
                });
                in_line.then(|| (self.distance(point), place))
            })
            .collect();
        if let Self::Edict { .. } = self {
            places.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        places.into_iter().map(|(_, place)| place).collect()
    }

    /// Where the walk aims: the point, or where a player stands on the edict.
    const fn at(self) -> Vec3 {
        match self {
            Self::Point(at) | Self::Edict { at, .. } => at,
        }
    }

    /// How far `point` is from it: from the point, or from the edict's box.
    fn distance(self, point: Vec3) -> f32 {
        match self {
            Self::Point(at) => box_distance(point, Bounds::at(at)),
            Self::Edict { abs, .. } => box_distance(point, abs),
        }
    }

    /// Whether `me`'s box touches the edict's (AGPLAY-4.10); a point is never touched.
    fn touched_by(self, me: &Body) -> bool {
        match self {
            Self::Point(_) => false,
            Self::Edict { abs, .. } => Bounds::new(me.abs.mins(), me.abs.maxs()).touches(abs),
        }
    }
}

/// A walk's route and what it goes to (AGPLAY-4.16, AGPLAY-4.10).
#[derive(Clone, Debug)]
pub(super) struct Walking {
    route: Walk,
    to: Goal,
    /// Whether it goes on past the foes it meets (AGPLAY-4.24).
    foes: Foes,
    /// Whether its route may go through slime and lava (AGPLAY-4.29), as it is planned again
    /// (AGPLAY-4.27).
    wading: Wading,
    /// The moves at a shut door it was stuck on and planned again from (AGPLAY-4.27).
    planned_again: Vec<(Vec3, Vec3)>,
    /// The foes in the player's sight after the last frame checked, `None` before the first
    /// check: a foe ends the walk only as it comes into sight (AGPLAY-4.10).
    in_sight: Option<Vec<usize>>,
    /// How long the route is and how far the goal was in a straight line as the walk started
    /// (AGPLAY-4.12).
    length: f32,
    straight: f32,
    /// The end that held while the player was in the air, which ends the walk once it lands
    /// (AGPLAY-4.14), and once it stands still (AGPLAY-4.23).
    held: Option<WalkEnd>,
    /// Since when the player has been stopping, its walk at an end (AGPLAY-4.23).
    stopping: Option<f64>,
    /// The run at the edict gone to, once the walk has come to it (AGPLAY-4.10).
    press: Option<Press>,
    /// The goals the walk goes on to in turn, the last first, each once it has set off what it
    /// goes to, which opens the way there, and since when it has waited for that way to open
    /// (AGPLAY-4.30).
    then: Vec<Goal>,
    waited: Option<f64>,
}

/// A run at an edict that stops a player (AGPLAY-4.10): since when, and the edict's `absmin` then.
#[derive(Clone, Copy, Debug)]
struct Press {
    since: f64,
    absmin: Vec3,
}

/// The nearest point of `body`'s box across from `me`, at `me`'s height, and how far it is; `None`
/// when `me` is over or under the box.
fn nearest_across(me: &Body, body: &Body) -> Option<(Vec3, f32)> {
    let [x, y, z] = me.origin.get();
    let ([low_x, low_y, _], [high_x, high_y, _]) = (body.abs.mins().get(), body.abs.maxs().get());
    let at = Vec3::new(
        x.clamp(low_x + GROWN, (high_x - GROWN).max(low_x + GROWN)),
        y.clamp(low_y + GROWN, (high_y - GROWN).max(low_y + GROWN)),
        z,
    );
    let away = box_distance(me.origin, Bounds::at(at));
    (away > 0.0).then_some((at, away))
}

impl Walking {
    /// A walk from `from` along the places `points` to `to`, as `route` walks them.
    pub(super) fn new(from: Vec3, points: &[Vec3], to: Goal, route: Walk) -> Self {
        let length = std::iter::once(from)
            .chain(points.iter().copied())
            .zip(points.iter().copied())
            .map(|(a, b)| box_distance(a, Bounds::new(b, b)))
            .sum();
        Self {
            route,
            to,
            foes: Foes::Stop,
            wading: Wading::Through,
            planned_again: Vec::new(),
            in_sight: None,
            length,
            straight: to.distance(from),
            held: None,
            stopping: None,
            press: None,
            then: Vec::new(),
            waited: None,
        }
    }

    /// The walk going on to `then` once it has come to its goal (AGPLAY-4.30).
    fn then(mut self, then: Option<Goal>) -> Self {
        self.then.extend(then);
        self
    }

    /// The walk planned again to go to `to`, and then on to `then` before the goals it was to go
    /// on to already.
    fn goes_by(&mut self, to: Goal, then: Option<Goal>) {
        self.to = to;
        self.then.extend(then);
        self.press = None;
    }

    /// The walk going on to its next goal, a way there being open; `None` when it has none.
    fn goes_on(&mut self) -> Option<Goal> {
        let next = self.then.pop()?;
        self.to = next;
        self.waited = None;
        self.press = None;
        self.stopping = None;
        Some(next)
    }

    /// The walk doing as `foes` says about the foes it meets (AGPLAY-4.24).
    pub(super) fn meeting(mut self, foes: Foes) -> Self {
        self.foes = foes;
        self
    }

    /// The walk whose route wades as `wading` lets it (AGPLAY-4.29).
    pub(super) const fn wading(mut self, wading: Wading) -> Self {
        self.wading = wading;
        self
    }

    /// Whether the walk, come to an end, goes on while `me`, on the ground, stops at `time`
    /// (AGPLAY-4.23): until it is slower than [`STOPPED`], no longer than [`STOP_MOST`].
    fn stops(&mut self, time: f64, me: &Body) -> bool {
        let [x, y, _] = me.velocity.get();
        let since = *self.stopping.get_or_insert(time);
        x.hypot(y) >= STOPPED && time - since < STOP_MOST
    }

    /// The edict of `bodies` the walk goes to, when it stops a player and is not over or under
    /// `me`, with the point of its box nearest across and how far that is (AGPLAY-4.10).
    fn ahead<'a>(&self, me: &Body, bodies: &'a [Body]) -> Option<(&'a Body, Vec3, f32)> {
        let Goal::Edict {
            number,
            reach: Reach::Touch,
            ..
        } = self.to
        else {
            return None;
        };
        let body = bodies
            .iter()
            .find(|body| body.number == number && body.stops_walkers())?;
        let (at, away) = nearest_across(me, body)?;
        Some((body, at, away))
    }

    /// Whether the walk, come to its goal, goes on at `time` running at the edict there
    /// (AGPLAY-4.10): until the edict stops `me` or moves, for no longer than [`PRESS_MOST`].
    fn presses(&mut self, time: f64, me: &Body, bodies: &[Body]) -> bool {
        let Some((body, at, away)) = self.ahead(me, bodies) else {
            return false;
        };
        let Some(press) = self.press else {
            self.press = Some(Press {
                since: time,
                absmin: body.abs.mins(),
            });
            return true;
        };
        let ran = time - press.since;
        let toward: f32 = Axis::ALL
            .into_iter()
            .map(|axis| me.velocity[axis] * (at[axis] - me.origin[axis]) / away)
            .sum();
        let stopped = ran >= PRESS_LEAST && toward < PRESS_STOPPED;
        let moved = box_distance(body.abs.mins(), Bounds::at(press.absmin)) > 0.0;
        ran < PRESS_MOST && !stopped && !moved
    }

    /// The plat it called is of a level gone (BOT-4.8).
    pub(super) fn forget_call(&mut self) {
        self.route.forget_call();
    }

    /// The route as far as it was walked, for the walk asked for next (BOT-4.8).
    pub(super) fn walked(self) -> Walk {
        self.route
    }

    /// What the walk's answer says of its route, `me` where the player stands as it ends
    /// (AGPLAY-4.12).
    pub(super) fn answer(&self, me: Option<&Body>) -> Value {
        json!({
            "length": self.length,
            "straight": self.straight,
            "left": me.map(|me| self.to.distance(me.origin)),
        })
    }

    /// Whether a foe of `seen`, those in sight now, came into sight since the last check, which
    /// `seen` then replaces; the first check, before the walk's first frame, notes them.
    fn came_into_sight(&mut self, seen: Vec<usize>) -> bool {
        let came = self
            .in_sight
            .as_ref()
            .is_some_and(|before| seen.iter().any(|foe| !before.contains(foe)));
        self.in_sight = Some(seen);
        came
    }
}

/// The line down [`FLOOR_AHEAD`] toward `at`, `away` across from `me`, or just short of it when it
/// is nearer, in which there is floor to run on: from `me`'s origin's height to a step under its
/// feet (AGPLAY-4.10).
fn floor_ahead(me: &Body, at: Vec3, away: f32) -> [Vec3; 2] {
    let part = (FLOOR_AHEAD.min(away - GROWN) / away).max(0.0);
    let [x, y, z] = me.origin.get();
    let (x, y) = (x + (at.x() - x) * part, y + (at.y() - y) * part);
    [
        Vec3::new(x, y, z),
        Vec3::new(x, y, me.abs.mins().z() - STEP_HEIGHT),
    ]
}

/// Where a player stands on `body` (AGPLAY-4.31): the middle of its box across, at the height
/// a bot stands at on its feet (BOT-10.7), so a brush entity, whose origin is not where it is,
/// is walked to where it is.
fn standing_on(body: &Body) -> Vec3 {
    body.abs
        .mins()
        .midpoint(body.abs.maxs())
        .with_z(standing(body)[Axis::Z])
}

/// Where a walk was stuck (AGPLAY-4.28): a box of places a player's origin may be at, and the
/// way the move it was making goes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stuck {
    /// The places a player's origin may be at.
    places: Bounds,
    heading: Vec3,
    /// The edict it was stuck on, if any.
    on: Option<Blocker>,
}

/// An edict a walk was stuck on (AGPLAY-4.28): its number and the box it had then.
#[derive(Clone, Copy, Debug)]
struct Blocker {
    number: usize,
    abs: Bounds,
}

impl Stuck {
    /// Whether it still stands (AGPLAY-4.28): the edict it was stuck on, if any, is where it
    /// was and still stops a player.
    fn stands(&self, bodies: &[Body]) -> bool {
        self.on.is_none_or(|on| {
            bodies.iter().any(|body| {
                body.number == on.number
                    && body.stops_walkers()
                    && box_distance(body.abs.mins(), Bounds::at(on.abs.mins())) <= STUCK_REACH
                    && box_distance(body.abs.maxs(), Bounds::at(on.abs.maxs())) <= STUCK_REACH
            })
        })
    }
}

/// The box a walk was stuck at as `me` made the move from `from` to `to` (AGPLAY-4.28), in places
/// a player's origin may be: the box of the nearest edict that stops a player, touching `me`, ahead
/// of it and neither under its feet nor over its head, widened by `me`'s own box; else `AGPLAY_STUCK_REACH` each way from where `me` is
/// and the point of the move nearest it, so it holds that move though `me` is in the air, at a jump
/// that cannot be made.
fn stuck_at(me: &Body, bodies: &[Body], (from, to): (Vec3, Vec3)) -> Stuck {
    let heading = to - from;
    let middle = |body: &Body| body.abs.mins().midpoint(body.abs.maxs());
    let here = middle(me);
    let ahead = |body: &Body| (middle(body) - here).dot(heading);
    let feet = me.origin.with_z(me.abs.mins().z() + Body::LINK_MARGIN);
    let blocker = bodies
        .iter()
        .filter(|body| body.number != CLIENT_EDICT && body.number != WORLD)
        .filter(|body| body.stops_walkers())
        .filter(|body| Goal::box_of(body).touched_by(me))
        .filter(|body| body.meets(feet, Body::LINK_MARGIN))
        .filter(|body| ahead(body) > 0.0)
        .min_by(|a, b| ahead(a).total_cmp(&ahead(b)));
    let on = blocker.map(|body| Blocker {
        number: body.number,
        abs: Bounds::new(body.abs.mins(), body.abs.maxs()),
    });
    let places = match blocker {
        // A player's origin is in the edict's box widened by the player's own box about it.
        Some(body) => Bounds::new(
            body.abs.mins() - (me.abs.maxs() - me.origin),
            body.abs.maxs() - (me.abs.mins() - me.origin),
        ),
        None => {
            let at = standing(me);
            let along = (at - from).dot(heading);
            let length = heading.dot(heading);
            // A move of no length is at its start.
            let share = (along / length.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
            let near = from + heading * share;
            let reach = Vec3::splat(STUCK_REACH);
            Bounds::new(at.min(near) - reach, at.max(near) + reach)
        }
    };
    Stuck {
        places,
        heading,
        on,
    }
}

impl Game {
    /// `goto` (AGPLAY-4.17): the walk asked for, started once the bots' graph is made.
    pub(in super::super) fn ask_goto(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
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
        let asked = match params.get("frames") {
            None | Some(Value::Null) => MOST_ADVANCE_FRAMES,
            Some(frames) => frames
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=MOST_ADVANCE_FRAMES).contains(n))
                .ok_or_else(|| {
                    refused(&format!(
                        "frames is a whole number from 1 to {MOST_ADVANCE_FRAMES}"
                    ))
                })?,
        };
        let to = self
            .with_progs(|game, progs| game.walk_target(progs, params))
            .and_then(|to| to)?;
        let wading = match params.get("wading") {
            None | Some(Value::Null) => Wading::Through,
            Some(wading) => match serde_json::from_value(wading.clone()) {
                Ok(bridge::Wading::Through) => Wading::Through,
                Ok(bridge::Wading::Dry) => Wading::Dry,
                Err(_) => return Err(refused("wading is through or dry")),
            },
        };
        let foes = match params.get("foes") {
            None | Some(Value::Null) => Foes::Stop,
            Some(foes) => {
                serde_json::from_value(foes.clone()).map_err(|_| refused("foes is stop or pass"))?
            }
        };
        // A graph made since the last frame is taken first, so it is not made twice.
        match (self.take_bot_graph(), self.bots.graph().is_some()) {
            (GraphMaking::Busy, _) | (GraphMaking::Idle | GraphMaking::Failed, true) => {}
            (GraphMaking::Idle | GraphMaking::Failed, false) if self.bot_graph_failed.is_some() => {
            }
            (GraphMaking::Idle | GraphMaking::Failed, false) => {
                if self.map_bsp.is_empty() {
                    return Err(RpcError::new(
                        ErrorCode::InternalError,
                        "the map is not kept",
                    ));
                }
                self.make_bot_graph();
            }
        }
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
        }
        // AGPLAY-1.10: the edits held while paused apply before the first frame.
        if let Err(error) = self.with_progs(Self::apply_held) {
            tracing::warn!(error = %error.message, "the held edits were not applied");
        }
        self.agent.routing = Some(Routing {
            id: id.clone(),
            to,
            wading,
            foes,
            asked,
            levels: self.agent.levels,
        });
        Ok(())
    }

    /// The place `params` names (AGPLAY-4.17, AGPLAY-4.31): a finite `point`, or the standing
    /// place of an `edict` in use.
    fn walk_target(&self, progs: &Progs<'_>, params: &Value) -> Result<Goal, RpcError> {
        match (params.get("point"), params.get("edict")) {
            (Some(point), None) => {
                let axes: Vec<f32> = point.as_array().map_or_else(Vec::new, |axes| {
                    axes.iter()
                        .filter_map(Value::as_f64)
                        .map(f64_to_f32)
                        .filter(|axis| axis.is_finite())
                        .collect()
                });
                let at = <[f32; 3]>::try_from(axes)
                    .map_err(|_| refused("point is three finite numbers"))?;
                Ok(Goal::Point(Vec3::from(at)))
            }
            (None, Some(edict)) => {
                let edict = edict
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| self.world.in_use(n))
                    .ok_or_else(|| refused("edict is the number of an edict in use"))?;
                // AGPLAY-4.13.
                if !self.agent.listed.contains(&edict) {
                    return Err(refused(
                        "edict has not been seen on this level: goto takes an edict game.state \
                         has listed in entities or view.foes",
                    ));
                }
                self.world
                    .bodies(progs)
                    .iter()
                    .find(|body| body.number == edict)
                    .map(Goal::box_of)
                    .ok_or_else(|| refused("edict is the number of an edict in use"))
            }
            (Some(_), Some(_)) | (None, None) => Err(refused("goto takes a point or an edict")),
        }
    }

    /// The walk waiting for the bots' graph started once it is made (AGPLAY-4.31): along the
    /// route to its place, or answered with `no_route` when none leads there, or with an
    /// error when the map gives no graph.
    pub(super) fn start_walk(&mut self, client: &Client) {
        if self.agent.routing.is_none() {
            return;
        }
        let making = self.take_bot_graph();
        let Some(routing) = self.agent.routing.clone() else {
            return;
        };
        // AGPLAY-4.10: a level loaded while the graph was made ends the walk before it starts;
        // the place was the level before's.
        if self.agent.levels != routing.levels {
            self.agent.routing = None;
            self.walk_ended_at_once(routing.id, WalkEnd::LevelChange);
            return;
        }
        // A graph being made is of the map the level now runs, so the walk waits for it even
        // when one of the map before is kept.
        match (making, self.bots.graph().is_some()) {
            (GraphMaking::Busy, _) => return,
            (GraphMaking::Idle | GraphMaking::Failed, false) => {
                self.agent.routing = None;
                self.responses.push((
                    routing.id,
                    Err(RpcError::new(
                        ErrorCode::InternalError,
                        "the map gives no graph to walk",
                    )),
                ));
                return;
            }
            (GraphMaking::Idle | GraphMaking::Failed, true) => {}
        }
        if self.graph_from_here() == GraphMaking::Busy {
            return;
        }
        // AGPLAY-4.30: a graph made before the player was in the game is made again with what the
        // level's buttons and triggers open.
        if self.agent.openings_owed(&self.world) {
            self.make_bot_graph_now();
            if self.take_bot_graph() == GraphMaking::Failed {
                tracing::warn!("the graph with the level's openings was not made");
            }
        }
        self.agent.routing = None;
        let player = self
            .with_progs(|game, progs| game.world.bodies(progs))
            .unwrap_or_default()
            .into_iter()
            .find(|body| body.number == CLIENT_EDICT);
        let route_to = |game: &mut Self| {
            game.with_progs(|game, progs| {
                game.route_to(progs, routing.to, routing.wading, ByOpener::Allowed)
            })
            .ok()
            .flatten()
        };
        let mut route = route_to(self);
        // AGPLAY-4.30: a button pressed in as the level's openings were measured was told to move
        // nothing, so neither the graph nor the walk had it.
        if route.is_none()
            && self
                .with_progs(|game, progs| game.agent.measure_again(&game.world, progs))
                .is_ok_and(|learned| learned)
        {
            self.make_bot_graph_now();
            if self.take_bot_graph() != GraphMaking::Failed {
                route = route_to(self);
            }
        }
        let Some(Leg { route, to, then }) = route else {
            self.walk_ended_at_once(routing.id, WalkEnd::NoRoute);
            return;
        };
        let before = std::mem::take(&mut self.agent.walked);
        let mut walk = Walk::after(before, route.points().to_vec(), self.world.time());
        if let Some(graph) = self.bots.graph() {
            walk.start_clear(graph);
        }
        self.agent.advance = Some(Advance {
            id: routing.id,
            asked: routing.asked,
            ran: 0,
            checked: 0,
            until: Vec::new(),
            walk: player.as_ref().map(|me| {
                Walking::new(me.origin, route.points(), to, walk)
                    .then(then)
                    .meeting(routing.foes)
                    .wading(routing.wading)
            }),
        });
        // AGPLAY-4.16: the first stride is made before the first frame; a walk that ends there,
        // as at the place already, ends after no frame.
        match self.with_progs(|game, progs| game.walk_frame(progs, client, 0, 1)) {
            Ok(Some(end)) => self.end_advance(end),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(error = %error.message, "the walk's first stride was not made");
            }
        }
    }

    /// The route of a walk to `goal` from where the player is now, wading as `wading` lets it
    /// (AGPLAY-4.31, AGPLAY-4.29); or, when none leads there and `by_opener` allows it, the route
    /// to what opens the way first (AGPLAY-4.30); `None` when neither leads anywhere.
    fn route_to(
        &mut self,
        progs: &Progs<'_>,
        goal: Goal,
        wading: Wading,
        by_opener: ByOpener,
    ) -> Option<Leg> {
        let bodies = self.world.bodies(progs);
        // AGPLAY-4.28: what opened or went away since a walk was stuck on it stops none now.
        self.agent.avoided.retain(|stuck| stuck.stands(&bodies));
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        // AGPLAY-4.15: a player in the air walks from where it lands.
        let start = self.landing(progs, me);
        let graph = self.bots.graph()?;
        let away = qs_bots::away(graph, &bodies, me, self.world.collision());
        let in_line = goal.places_in_line(graph, &mut self.world, progs);
        let from = qs_bots::route_start(graph, &bodies, start, &away)?;
        // Each search goes to the first place in line that has a route, in one search.
        let first =
            |avoid: &Avoid, places: &[Place]| graph.route_to_first(from, places, avoid, wading);
        // AGPLAY-4.28: around where walks were stuck, and through where one was stuck on no
        // edict only when no other way leads there.
        let around = |stuck: &[&Stuck]| {
            away.clone().and_moves(
                stuck
                    .iter()
                    .flat_map(|stuck| graph.moves_through(stuck.places, stuck.heading)),
            )
        };
        let every: Vec<&Stuck> = self.agent.avoided.iter().collect();
        let firm: Vec<&Stuck> = every
            .iter()
            .copied()
            .filter(|stuck| stuck.on.is_some())
            .collect();
        let route = first(&around(&every), &in_line).or_else(|| {
            (firm.len() < every.len())
                .then(|| first(&around(&firm), &in_line))
                .flatten()
        });
        if let Some(route) = route {
            return Some(Leg {
                route,
                to: goal,
                then: None,
            });
        }
        if tracing::enabled!(tracing::Level::DEBUG) {
            tracing::debug!(
                ?from,
                start = ?graph.point(from),
                in_line = in_line.len(),
                stuck = every.len(),
                firm = firm.len(),
                without_stuck = first(&away, &in_line).is_some(),
                "a walk found no route"
            );
        }
        if by_opener == ByOpener::Not {
            return None;
        }
        // AGPLAY-4.30: past the level's movers a route may lead there. The walk goes first to the
        // nearest button or trigger the level's QuakeC moves the first of those in its way with.
        let through = first(&away.clone().past_movers(), &in_line)?;
        let in_the_way = away.in_the_way(&through);
        let openings = self.agent.openings(&self.world, progs);
        for model in in_the_way {
            let mut openers: Vec<(f32, Goal, Bounds)> = openings
                .iter()
                .filter(|opening| opening.moves.contains(&model))
                .filter_map(|opening| {
                    let body = bodies.iter().find(|body| body.number == opening.by)?;
                    Some((Goal::box_of(body), body.abs))
                })
                .map(|(opener, abs)| (opener.distance(start), opener, abs))
                .collect();
            openers.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, opener, abs) in openers {
                let near = opener.places_in_line(graph, &mut self.world, progs);
                // A trigger no place is within reach of, as one in a lift's shaft, is come into
                // where the route past the movers first touches it.
                let (route, to) = match first(&away, &near) {
                    Some(route) => (route, opener),
                    None => {
                        let Some(touching) = graph.first_touching(&through, abs) else {
                            continue;
                        };
                        let Some(route) = first(&away, &[touching]) else {
                            continue;
                        };
                        let Some(point) = graph.point(touching) else {
                            continue;
                        };
                        (route, Goal::Point(point))
                    }
                };
                tracing::debug!(
                    model,
                    ?opener,
                    points = ?route.points(),
                    "a walk goes first to what opens its way"
                );
                return Some(Leg {
                    route,
                    to,
                    then: Some(goal),
                });
            }
        }
        None
    }

    /// The walk of request `id` answered after no frame, ended by `end` (AGPLAY-4.31,
    /// AGPLAY-4.10).
    fn walk_ended_at_once(&mut self, id: Id, end: WalkEnd) {
        let ended = json!({
            "frames": 0,
            "end": end.name(),
            "time": self.world.time(),
        });
        self.agent.waiting.push(Waiting::Advance { id, ended });
    }

    /// After a frame of the walk the client has read (AGPLAY-4.16, AGPLAY-4.10): how it ended,
    /// or `None` with the next stride made, its buttons held and the view turned; `ran` of
    /// `asked` frames have run.
    pub(super) fn walk_frame(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        ran: u32,
        asked: u32,
    ) -> Option<AdvanceEnd> {
        // AGPLAY-3.10: a stop of play ends a walk before any of AGPLAY-4.10's ends.
        if let Some(stop) = self.stopped_playing(client) {
            return Some(AdvanceEnd::Stopped(stop));
        }
        let ended = self.walk_ended(progs, client);
        let ended = self.landed_end(progs, ended);
        let ended = match ended {
            Some(end) => Some(AdvanceEnd::Walked(end)),
            // AGPLAY-4.14: the end kept in the air is the walk's when its frames run out.
            None if ran >= asked => Some(
                self.walking()
                    .and_then(|walking| walking.held.take())
                    .map_or(AdvanceEnd::Done, AdvanceEnd::Walked),
            ),
            None => None,
        };
        if ended.is_none() {
            let held = self.stride(progs);
            self.hold(progs, &held);
        }
        ended
    }

    /// Where `me` stands in the graph's heights once it lands (AGPLAY-4.15): where it stands, on
    /// the ground or in water; in the air, that height moved down to where a line straight down
    /// from its origin meets the world, a brush model or a body.
    fn landing(&mut self, progs: &Progs<'_>, me: &Body) -> Vec3 {
        let at = standing(me);
        if !self.in_air(progs, me.number) {
            return at;
        }
        let bottom = me.abs.mins().z();
        let below = me.origin.with_z(me.origin.z() - LANDING_DEPTH);
        match self
            .world
            .trace_line_past(progs, me.origin, below, me.number)
        {
            Ok(hit) => hit
                .point
                .map_or(at, |floor| at.with_z(at.z() - (bottom - floor.z()))),
            Err(error) => {
                tracing::warn!(%error, "the player's landing was not traced");
                at
            }
        }
    }

    /// The bots' graph made again from where the player stands too, when that is off the graph
    /// (AGPLAY-4.22): `Busy` once it is being made.
    pub(super) fn graph_from_here(&mut self) -> GraphMaking {
        let here = self
            .with_progs(|game, progs| game.off_graph(progs))
            .unwrap_or_default();
        let Some(here) = here else {
            return GraphMaking::Idle;
        };
        self.stood.push(here);
        self.make_bot_graph();
        GraphMaking::Busy
    }

    /// Where the player stands when no place of the graph, nor one the graph was made from, is
    /// within `AGPLAY_PLACE_REACH` (AGPLAY-4.22); `None` in the air, and on an
    /// entity, which may not stay where it is.
    fn off_graph(&self, progs: &Progs<'_>) -> Option<Vec3> {
        let graph = self.bots.graph().filter(|graph| !graph.is_empty())?;
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        if self.in_air(progs, me.number) {
            return None;
        }
        let under = match self.world.edict_field(progs, me.number, "groundentity") {
            // It keeps what the player last stood on once it is off the ground.
            Some(QcValue::Entity(under)) if self.world.on_ground(me.number) => under,
            Some(_) | None => WORLD,
        };
        let at = standing(me);
        let known = |point: Vec3| box_distance(at, Bounds::at(point)) <= PLACE_REACH;
        let off = under == WORLD
            && !self
                .stood
                .iter()
                .chain(&self.unwalkable)
                .any(|&stood| known(stood))
            && graph.nearest_kept(at, known).is_empty();
        off.then_some(at)
    }

    /// Whether edict `number` is in the air (AGPLAY-4.14): neither on the ground nor in water.
    fn in_air(&self, progs: &Progs<'_>, number: usize) -> bool {
        let waterlevel = float(self.world.edict_field(progs, number, "waterlevel").as_ref());
        !self.world.on_ground(number) && waterlevel.is_none_or(|level| level <= 0.0)
    }

    /// The end a walk ends with after a frame (AGPLAY-4.14): `ended`, the end that holds now,
    /// kept while the player is in the air, neither on the ground nor in water, and the first
    /// kept once it lands, and while the player stops (AGPLAY-4.23); a level loaded ends it at
    /// once.
    fn landed_end(&mut self, progs: &Progs<'_>, ended: Option<WalkEnd>) -> Option<WalkEnd> {
        if ended == Some(WalkEnd::LevelChange) {
            return ended;
        }
        let in_air = self.in_air(progs, CLIENT_EDICT);
        let on_ground = self.world.on_ground(CLIENT_EDICT);
        let bodies = self.world.bodies(progs);
        let time = self.world.time();
        let walking = self.agent.advance.as_mut()?.walk.as_mut()?;
        if in_air {
            if let Some(end) = ended {
                walking.held.get_or_insert(end);
            }
            return None;
        }
        let end = walking.held.take().or(ended);
        // AGPLAY-4.23.
        if end.is_some()
            && on_ground
            && bodies
                .iter()
                .find(|body| body.number == CLIENT_EDICT)
                .is_some_and(|me| walking.stops(time, me))
        {
            walking.held = end;
            return None;
        }
        end
    }

    /// The walk going on, if the advance is one.
    fn walking(&mut self) -> Option<&mut Walking> {
        self.agent.advance.as_mut()?.walk.as_mut()
    }

    /// The end a foe met makes (AGPLAY-4.10, AGPLAY-4.20): one come into `me`'s sight, or heard
    /// and not seen.
    fn walk_met(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        me: &Body,
        bodies: &[Body],
    ) -> Option<WalkEnd> {
        let seen = self.foes_in_sight(progs, client, me, bodies);
        let heard = self.foes_heard(progs, client);
        let (listed, told) = (&self.agent.listed, &self.agent.heard);
        let walking = self.agent.advance.as_mut()?.walk.as_mut()?;
        match seen {
            Ok(seen) => {
                // AGPLAY-4.20: a foe heard and not seen, whether a digest has listed it or not,
                // unless one told a sound it made as near.
                let unseen = heard
                    .iter()
                    .any(|(foe, at)| !seen.contains(foe) && told.get(foe) < Some(at));
                // AGPLAY-4.10: a foe a digest has listed is known, however often it comes back,
                // until it comes near.
                let near = |foe: &usize| {
                    bodies
                        .iter()
                        .find(|body| body.number == *foe)
                        .is_some_and(|body| {
                            box_distance(me.origin, Bounds::new(body.abs.mins(), body.abs.maxs()))
                                <= KNOWN_FOE_NEAR
                        })
                };
                let seen = seen
                    .into_iter()
                    .filter(|foe| !listed.contains(foe) || near(foe))
                    .collect();
                if walking.came_into_sight(seen) {
                    return Some(WalkEnd::Foe);
                }
                if unseen {
                    return Some(WalkEnd::Sound);
                }
            }
            Err(error) => tracing::warn!(%error, "the player's sight was not traced"),
        }
        None
    }

    /// Which of AGPLAY-4.10's ends holds now, in its order.
    fn walk_ended(&mut self, progs: &Progs<'_>, client: &Client) -> Option<WalkEnd> {
        let seen = self.agent.seen;
        if self.agent.levels != seen.levels {
            return Some(WalkEnd::LevelChange);
        }
        // AGPLAY-4.14: with an end kept, no other is looked for, nor what one changes made.
        if self.walking().is_some_and(|walking| walking.held.is_some()) {
            return None;
        }
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        match self.walking()?.foes {
            Foes::Stop => {
                if client.damage_read() != seen.damage {
                    return Some(WalkEnd::Damage);
                }
                if let Some(met) = self.walk_met(progs, client, me, &bodies) {
                    return Some(met);
                }
            }
            Foes::Pass => {}
        }
        let time = self.world.time();
        let walking = self.agent.advance.as_mut()?.walk.as_mut()?;
        walking.route.advance(me);
        if walking.press.is_some() || walking.route.is_done() || walking.to.touched_by(me) {
            if walking.presses(time, me, &bodies) {
                let floor = walking.ahead(me, &bodies).map(|(_, at, away)| {
                    let [above, below] = floor_ahead(me, at, away);
                    self.world.trace_line_past(progs, above, below, me.number)
                });
                match floor {
                    Some(Ok(floor)) if floor.point.is_some() => return None,
                    Some(Err(error)) => {
                        tracing::warn!(%error, "the floor before the edict was not traced");
                    }
                    Some(Ok(_)) | None => {}
                }
            }
            // AGPLAY-4.30: come to what opens its way, the walk goes on to its goal once a route
            // leads there, waiting no longer than `OPEN_WAIT`.
            if let Some(&then) = walking.then.last() {
                let since = *walking.waited.get_or_insert(time);
                let wading = walking.wading;
                self.agent.avoided.clear();
                match self.route_to(progs, then, wading, ByOpener::Not) {
                    Some(Leg { route, .. }) => {
                        let walking = self.agent.advance.as_mut()?.walk.as_mut()?;
                        walking.goes_on();
                        walking.route.follow(route.points().to_vec(), time);
                        if let Some(graph) = self.bots.graph() {
                            walking.route.start_clear(graph);
                        }
                        return None;
                    }
                    None if time - since < OPEN_WAIT => return None,
                    None => return Some(WalkEnd::NoRoute),
                }
            }
            // AGPLAY-4.28: an edict reached may have opened what a walk was stuck on.
            match walking.to {
                Goal::Edict { .. } => self.agent.avoided.clear(),
                // AGPLAY-5.3: the player may stop beside the place it walked to, in another cube.
                Goal::Point(_) => {
                    if let Some(&place) = walking.route.route().last() {
                        self.agent.visited.stood(place);
                    }
                }
            }
            return Some(WalkEnd::Arrived);
        }
        match walking.route.progress(time, me) {
            Progress::Stuck => {
                let made = walking.route.move_made();
                // AGPLAY-4.27: stuck at a door that has shut, the walk plans again from where
                // the player is, once for each move at a door, by what opens the door when no
                // other way leads there (AGPLAY-4.30).
                let again = made.filter(|made| {
                    walking.route.door_ahead() == Some(Doorway::Shut)
                        && !walking.planned_again.contains(made)
                });
                if let Some(made) = again {
                    walking.planned_again.push(made);
                    let (to, wading) = (walking.to, walking.wading);
                    if let Some(leg) = self.route_to(progs, to, wading, ByOpener::Allowed) {
                        let walking = self.agent.advance.as_mut()?.walk.as_mut()?;
                        walking.goes_by(leg.to, leg.then);
                        walking.route.follow(leg.route.points().to_vec(), time);
                        if let Some(graph) = self.bots.graph() {
                            walking.route.start_clear(graph);
                        }
                        return None;
                    }
                }
                let stuck_on = made.map(|made| stuck_at(me, &bodies, made));
                self.agent.avoided.extend(stuck_on);
                Some(WalkEnd::Stuck)
            }
            Progress::Moving => None,
        }
    }

    /// The buttons the walk holds for its next stride, the view turned to face its place
    /// (AGPLAY-4.16).
    fn stride(&mut self, progs: &Progs<'_>) -> BTreeSet<PlayerButton> {
        let mut held = BTreeSet::new();
        let bodies = self.world.bodies(progs);
        let Some(me) = bodies.iter().find(|body| body.number == CLIENT_EDICT) else {
            return held;
        };
        let Some(walking) = self.agent.advance.as_mut().and_then(|a| a.walk.as_mut()) else {
            return held;
        };
        // AGPLAY-4.23: at the walk's end the player runs back against its speed.
        if walking.stopping.is_some() {
            let [x, y, _] = me.velocity.get();
            self.agent.turn = Some(ViewTurn::To([0.0, y.atan2(x).to_degrees()]));
            held.insert(PlayerButton::Back);
            held.insert(PlayerButton::Speed);
            return held;
        }
        // AGPLAY-4.10: come to an edict that stops it, the player runs at it.
        if walking.press.is_some() {
            if let Some((_, at, _)) = walking.ahead(me, &bodies) {
                let yaw = (at.y() - me.origin.y()).atan2(at.x() - me.origin.x());
                self.agent.turn = Some(ViewTurn::To([0.0, yaw.to_degrees()]));
                held.insert(PlayerButton::Forward);
                held.insert(PlayerButton::Speed);
            }
            return held;
        }
        if let Err(error) = walking.route.watch_floor(&mut self.world, progs, me) {
            tracing::warn!(%error, "the floor behind the player was not traced");
        }
        if let Some(graph) = self.bots.graph() {
            walking.route.watch_lifts(graph, &bodies, me);
        }
        match walking.route.stride(me) {
            None | Some(Stride::Wait) => {}
            Some(Stride::Run {
                toward: _,
                yaw,
                leap,
                swim,
            }) => {
                self.agent.turn = Some(ViewTurn::To([0.0, yaw]));
                held.insert(PlayerButton::Forward);
                held.insert(PlayerButton::Speed);
                match leap {
                    Leap::Jump => {
                        // AGPLAY-4.7: jump is held while the game would let the player jump,
                        // and let go once it has jumped until the game has read it let go.
                        let flags = float(
                            self.world
                                .edict_field(progs, CLIENT_EDICT, "flags")
                                .as_ref(),
                        );
                        if flags.is_some_and(|flags| float_to_int(flags) & FL_JUMPRELEASED != 0) {
                            held.insert(PlayerButton::Jump);
                        }
                    }
                    Leap::Run => {}
                }
                match swim {
                    Swim::Up => {
                        held.insert(PlayerButton::MoveUp);
                    }
                    Swim::Down => {
                        held.insert(PlayerButton::MoveDown);
                    }
                    Swim::Level => {}
                }
            }
        }
        held
    }
}

#[cfg(test)]
mod tests {
    use qs_bots::Walk;
    use qs_sim::{Body, GameBody, Motion, Team};
    use qs_units::{Axis, Bounds, Vec3};

    use super::{Goal, Reach, Walking, stuck_at};

    // spec AGPLAY-4.27, AGPLAY-4.30: a walk on its way to a button that opens its way, planned
    // again by way of another that opens the way to the first, goes to both and then to its goal
    #[test]
    fn a_walk_planned_again_goes_by_each_opener_in_turn() {
        let at = |x: f32| Goal::Point(Vec3::new(x, 0.0, 24.0));
        let x = |goal: Goal| goal.at().x();
        let [goal, first, second] = [300.0, 200.0, 100.0].map(at);
        let mut walking =
            Walking::new(Vec3::ZERO, &[], first, Walk::new(Vec::new())).then(Some(goal));
        walking.goes_by(second, Some(first));
        assert_eq!(x(walking.to), 100.0);
        assert_eq!(walking.goes_on().map(x), Some(200.0));
        assert_eq!(x(walking.to), 200.0);
        // Planned again with a way straight there, it has no other to go to first.
        walking.goes_by(first, None);
        assert_eq!(walking.goes_on().map(x), Some(300.0));
        assert_eq!(walking.goes_on().map(x), None);
    }

    /// A brush model across the x axis from 8 to 24 that stops a player.
    fn button() -> Body {
        Body {
            number: 5,
            classname: b"func_button".to_vec(),
            origin: Vec3::ZERO,
            velocity: Vec3::ZERO,
            nextthink: 0.0,
            abs: Bounds::new(Vec3::new(7.0, -33.0, -1.0), Vec3::new(25.0, 33.0, 65.0)),
            view_ofs: Vec3::ZERO,
            v_angle: [0.0; 3],
            health: 0.0,
            armorvalue: 0.0,
            items: 0.0,
            weapon: 0.0,
            ammo: [0.0; 4],
            deadflag: 0.0,
            flags: 0.0,
            solid: 4.0,
            takedamage: 0.0,
            frags: 0.0,
            team: Team::None,
            modelindex: 1.0,
            waterlevel: 0.0,
            motion: Motion::DECLARED,
            game: GameBody::Quake,
            pieces: Vec::new(),
        }
    }

    /// Whether a walk come to the button at time 1 runs at it still `ran` seconds later, the
    /// player moving at `velocity` and the button moved by `moved`.
    fn presses(ran: f64, velocity: Vec3, moved: f32) -> bool {
        let (me, button) = (
            Body {
                number: 1,
                origin: Vec3::new(-32.0, 0.0, 24.0),
                velocity,
                ..button()
            },
            button(),
        );
        let goal = Goal::box_of(&button);
        let mut walking = Walking::new(me.origin, &[], goal, Walk::new(Vec::new()));
        assert!(walking.presses(1.0, &me, std::slice::from_ref(&button)));
        let mut later = button;
        later.abs = Bounds::new(
            later.abs.mins() + Vec3::along(Axis::X, moved),
            later.abs.maxs(),
        );
        walking.presses(1.0 + ran, &me, &[later])
    }

    // spec AGPLAY-4.10: a walk come to an edict that stops the player runs at it for at least
    // AGPLAY_PRESS_LEAST, until it runs slower than AGPLAY_PRESS_STOPPED toward it, the edict
    // moves or AGPLAY_PRESS_MOST went by
    #[test]
    fn an_edict_is_run_at_until_it_stops_the_player() {
        let runs = [320.0, 0.0, 0.0];
        assert!(presses(0.5, Vec3::from(runs), 0.0));
        assert!(!presses(0.5, Vec3::from(runs), 1.0), "it moved");
        assert!(presses(0.0625, Vec3::ZERO, 0.0), "not begun to run");
        assert!(!presses(0.125, Vec3::ZERO, 0.0), "stopped");
        assert!(
            !presses(0.125, Vec3::new(9.0, 300.0, 0.0), 0.0),
            "slides along it"
        );
        assert!(presses(0.125, Vec3::new(10.0, 0.0, 0.0), 0.0));
        assert!(presses(0.9375, Vec3::from(runs), 0.0));
        assert!(!presses(1.0, Vec3::from(runs), 0.0), "held off");
    }

    // spec AGPLAY-4.28: a walk is stuck on the edict beside the player that stops it, and on none
    // that the player stands on or under, as e1m5's door sunk level with its floor, on which an
    // ogre stood in the way
    #[test]
    fn a_walk_is_stuck_on_nothing_under_the_feet_or_over_the_head() {
        let me = Body {
            number: 1,
            origin: Vec3::new(-8.0, 0.0, 24.0),
            abs: Bounds::new(Vec3::new(-25.0, -17.0, -1.0), Vec3::new(9.0, 17.0, 57.0)),
            ..button()
        };
        let made = (me.origin, me.origin + Vec3::along(Axis::X, 16.0));
        let stuck_on = |low: f32, high: f32| {
            let door = Body {
                abs: Bounds::new(Vec3::new(7.0, -33.0, low), Vec3::new(25.0, 33.0, high)),
                ..button()
            };
            stuck_at(&me, &[door], made).on.map(|on| on.number)
        };
        assert_eq!(stuck_on(-1.0, 65.0), Some(5), "beside the player");
        assert_eq!(stuck_on(-160.0, 1.0), None, "level with its feet");
        assert_eq!(stuck_on(-160.0, 9.0), Some(5), "a step over its feet");
        assert_eq!(stuck_on(55.0, 200.0), None, "level with its head");
    }

    // spec AGPLAY-4.32: a walk reaches by a shot only what a shot sets off: a solid thing that
    // takes damage and is neither a monster nor a client; a trigger a touch sets off, or a button
    // that takes no damage, is reached by touch
    #[test]
    fn a_walk_reaches_by_a_shot_only_what_a_shot_sets_off() {
        let reach = |body: Body| match Goal::box_of(&body) {
            Goal::Edict { reach, .. } => Some(reach),
            Goal::Point(_) => None,
        };
        let hurt = |solid: f32, flags: f32| Body {
            solid,
            flags,
            takedamage: 1.0,
            ..button()
        };
        assert_eq!(reach(button()), Some(Reach::Touch));
        assert_eq!(reach(hurt(4.0, 0.0)), Some(Reach::Shot));
        assert_eq!(reach(hurt(2.0, 0.0)), Some(Reach::Shot));
        assert_eq!(reach(hurt(1.0, 0.0)), Some(Reach::Touch));
        assert_eq!(reach(hurt(0.0, 0.0)), Some(Reach::Touch));
        assert_eq!(reach(hurt(2.0, 32.0)), Some(Reach::Touch));
        assert_eq!(reach(hurt(3.0, 8.0)), Some(Reach::Touch));
    }
}
