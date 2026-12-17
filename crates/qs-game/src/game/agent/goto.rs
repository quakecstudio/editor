// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's walk to a place (`docs/spec/agent-play.md`, AGPLAY-4): the player walks the
//! bots' route there as a bot walks it, holding its own buttons, so its moves go through its
//! client.
//!
//! Implements AGPLAY-4.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qc_vm::convert::float_to_int;
use qs_bots::{Avoid, Leap, Place, Progress, Stride, Swim, Wading, Walk, standing};
use qs_bridge::{
    self as bridge, ErrorCode, Foes, Id, MOST_ADVANCE_FRAMES, PlayerButton, RpcError, ViewTurn,
};
use qs_client::Client;
use qs_sim::{Body, CLIENT_EDICT, PLAYER_HALF_WIDTH, QcValue, STEP_HEIGHT};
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
/// (AGPLAY-4.9).
const PLACE_REACH: f32 = 64.0;

/// How slow across a player is let go at a walk's end, and for how many seconds at most it
/// stops, `AGPLAY_STOPPED` and `AGPLAY_STOP_MOST` (AGPLAY-4.23).
const STOPPED: f32 = 100.0;
const STOP_MOST: f64 = 0.25;

/// How far each way from where a walk was stuck on the world a move of the graph passes to be
/// left out of later routes, `AGPLAY_STUCK_REACH` (AGPLAY-4.21): half a player's width.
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

/// How a walk ended before its frames ran (AGPLAY-4.9, AGPLAY-4.10).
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

/// A `goto` waiting for the bots' graph before its walk starts (AGPLAY-4.9): its request, the
/// place it goes to, the frames it asked for and the level it was asked on.
#[derive(Clone, Debug)]
pub(super) struct Routing {
    id: Id,
    to: Goal,
    /// Whether the route may go through slime and lava (AGPLAY-4.11).
    wading: Wading,
    /// Whether it goes on past the foes it meets (AGPLAY-4.24).
    foes: Foes,
    asked: u32,
    /// The levels loaded when it was asked for (AGPLAY-3.3).
    levels: u32,
}

/// What a walk goes to (AGPLAY-4.9): a point, or an edict's box, which a place of the graph
/// may be within reach of, so a wide door is reached from the floor before it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// A point.
    Point([f32; 3]),
    /// An edict: its number, where a player stands on it, and its box, `absmin` to `absmax`.
    Edict {
        number: usize,
        at: [f32; 3],
        min: [f32; 3],
        max: [f32; 3],
    },
}

impl Goal {
    /// The goal of walking to `body`'s box.
    fn box_of(body: &Body) -> Self {
        Self::Edict {
            number: body.number,
            at: standing_on(body),
            min: body.absmin,
            max: body.absmax,
        }
    }

    /// Whether a sight line from `from` reaches it (AGPLAY-4.9): one to the point meets nothing
    /// or stops within `AGPLAY_SURFACE_REACH` of it, one to the middle of the edict's box meets
    /// nothing or that edict.
    fn in_line(
        self,
        world: &mut qs_sim::World,
        progs: &Progs<'_>,
        from: [f32; 3],
    ) -> Result<bool, qs_sim::WorldError> {
        let (to, edict) = match self {
            Self::Point(at) => (at, None),
            Self::Edict {
                number, min, max, ..
            } => (
                std::array::from_fn(|axis| {
                    let (low, high) = (min.get(axis).copied(), max.get(axis).copied());
                    low.zip(high).map_or(0.0, |(low, high)| (low + high) / 2.0)
                }),
                Some(number),
            ),
        };
        let hit = world.sight_line(progs, from, to)?;
        Ok(match (hit.point, edict) {
            (None, _) => true,
            (Some(_), Some(number)) => hit.edict.is_some_and(|hit| hit.index() == number),
            (Some(stop), None) => box_distance(stop, to, to) <= view::SURFACE_REACH,
        })
    }

    /// Where the walk aims: the point, or where a player stands on the edict.
    const fn at(self) -> [f32; 3] {
        match self {
            Self::Point(at) | Self::Edict { at, .. } => at,
        }
    }

    /// How far `point` is from it: from the point, or from the edict's box.
    fn distance(self, point: [f32; 3]) -> f32 {
        match self {
            Self::Point(at) => box_distance(point, at, at),
            Self::Edict { min, max, .. } => box_distance(point, min, max),
        }
    }

    /// Whether `me`'s box touches the edict's (AGPLAY-4.10); a point is never touched.
    fn touched_by(self, me: &Body) -> bool {
        match self {
            Self::Point(_) => false,
            Self::Edict { min, max, .. } => me
                .absmin
                .iter()
                .zip(&me.absmax)
                .zip(min.iter().zip(&max))
                .all(|((low, high), (their_low, their_high))| {
                    low <= their_high && their_low <= high
                }),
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
}

/// A run at an edict that stops a player (AGPLAY-4.10): since when, and the edict's `absmin` then.
#[derive(Clone, Copy, Debug)]
struct Press {
    since: f64,
    absmin: [f32; 3],
}

/// The nearest point of `body`'s box across from `me`, at `me`'s height, and how far it is; `None`
/// when `me` is over or under the box.
fn nearest_across(me: &Body, body: &Body) -> Option<([f32; 3], f32)> {
    let [x, y, z] = me.origin;
    let ([low_x, low_y, _], [high_x, high_y, _]) = (body.absmin, body.absmax);
    let at = [
        x.clamp(low_x + GROWN, (high_x - GROWN).max(low_x + GROWN)),
        y.clamp(low_y + GROWN, (high_y - GROWN).max(low_y + GROWN)),
        z,
    ];
    let away = box_distance(me.origin, at, at);
    (away > 0.0).then_some((at, away))
}

impl Walking {
    /// A walk from `from` along the places `points` to `to`, as `route` walks them.
    pub(super) fn new(from: [f32; 3], points: &[[f32; 3]], to: Goal, route: Walk) -> Self {
        let length = std::iter::once(from)
            .chain(points.iter().copied())
            .zip(points.iter().copied())
            .map(|(a, b)| box_distance(a, b, b))
            .sum();
        Self {
            route,
            to,
            foes: Foes::Stop,
            in_sight: None,
            length,
            straight: to.distance(from),
            held: None,
            stopping: None,
            press: None,
        }
    }

    /// The walk doing as `foes` says about the foes it meets (AGPLAY-4.24).
    pub(super) fn meeting(mut self, foes: Foes) -> Self {
        self.foes = foes;
        self
    }

    /// Whether the walk, come to an end, goes on while `me`, on the ground, stops at `time`
    /// (AGPLAY-4.23): until it is slower than [`STOPPED`], no longer than [`STOP_MOST`].
    fn stops(&mut self, time: f64, me: &Body) -> bool {
        let [x, y, _] = me.velocity;
        let since = *self.stopping.get_or_insert(time);
        x.hypot(y) >= STOPPED && time - since < STOP_MOST
    }

    /// The edict of `bodies` the walk goes to, when it stops a player and is not over or under
    /// `me`, with the point of its box nearest across and how far that is (AGPLAY-4.10).
    fn ahead<'a>(&self, me: &Body, bodies: &'a [Body]) -> Option<(&'a Body, [f32; 3], f32)> {
        let Goal::Edict { number, .. } = self.to else {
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
                absmin: body.absmin,
            });
            return true;
        };
        let ran = time - press.since;
        let toward: f32 = me
            .velocity
            .iter()
            .zip(at.iter().zip(&me.origin))
            .map(|(speed, (to, from))| speed * (to - from) / away)
            .sum();
        let stopped = ran >= PRESS_LEAST && toward < PRESS_STOPPED;
        let moved = box_distance(body.absmin, press.absmin, press.absmin) > 0.0;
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
fn floor_ahead(me: &Body, at: [f32; 3], away: f32) -> [[f32; 3]; 2] {
    let part = (FLOOR_AHEAD.min(away - GROWN) / away).max(0.0);
    let [x, y, z] = me.origin;
    let (x, y) = (x + (at[0] - x) * part, y + (at[1] - y) * part);
    [[x, y, z], [x, y, me.absmin[2] - STEP_HEIGHT]]
}

/// Where a player stands on `body` (AGPLAY-4.9): the middle of its box across, at the height
/// a bot stands at on its feet (BOT-10.7), so a brush entity, whose origin is not where it is,
/// is walked to where it is.
fn standing_on(body: &Body) -> [f32; 3] {
    let middle = |axis: usize| {
        let low = body.absmin.get(axis).copied().unwrap_or_default();
        let high = body.absmax.get(axis).copied().unwrap_or_default();
        (low + high) / 2.0
    };
    let [_, _, height] = standing(body);
    [middle(0), middle(1), height]
}

/// Where a walk was stuck (AGPLAY-4.21): a box of places a player's origin may be at, and the
/// way the move it was making goes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stuck {
    min: [f32; 3],
    max: [f32; 3],
    heading: [f32; 3],
    /// The edict it was stuck on, if any.
    on: Option<Blocker>,
}

/// An edict a walk was stuck on (AGPLAY-4.21): its number and the box it had then.
#[derive(Clone, Copy, Debug)]
struct Blocker {
    number: usize,
    absmin: [f32; 3],
    absmax: [f32; 3],
}

impl Stuck {
    /// Whether it still stands (AGPLAY-4.21): the edict it was stuck on, if any, is where it
    /// was and still stops a player.
    fn stands(&self, bodies: &[Body]) -> bool {
        self.on.is_none_or(|on| {
            bodies.iter().any(|body| {
                body.number == on.number
                    && body.stops_walkers()
                    && box_distance(body.absmin, on.absmin, on.absmin) <= STUCK_REACH
                    && box_distance(body.absmax, on.absmax, on.absmax) <= STUCK_REACH
            })
        })
    }
}

/// The box a walk was stuck at as `me` made the move from `from` to `to` (AGPLAY-4.21), in places
/// a player's origin may be: the box of the nearest edict that stops a player, touching `me` and
/// ahead of it, widened by `me`'s own box; else `AGPLAY_STUCK_REACH` each way from where `me` is
/// and the point of the move nearest it, so it holds that move though `me` is in the air, at a jump
/// that cannot be made.
fn stuck_at(me: &Body, bodies: &[Body], (from, to): ([f32; 3], [f32; 3])) -> Stuck {
    let heading = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let middle = |body: &Body| {
        [0, 1, 2].map(|axis| {
            let low = body.absmin.get(axis).copied().unwrap_or_default();
            let high = body.absmax.get(axis).copied().unwrap_or_default();
            (low + high) / 2.0
        })
    };
    let here = middle(me);
    let ahead = |body: &Body| {
        let there = middle(body);
        let way = [0, 1, 2].map(|axis| {
            there.get(axis).copied().unwrap_or_default()
                - here.get(axis).copied().unwrap_or_default()
        });
        way.iter().zip(heading).map(|(w, h)| w * h).sum::<f32>()
    };
    let blocker = bodies
        .iter()
        .filter(|body| body.number != CLIENT_EDICT && body.number != WORLD)
        .filter(|body| body.stops_walkers())
        .filter(|body| Goal::box_of(body).touched_by(me))
        .filter(|body| ahead(body) > 0.0)
        .min_by(|a, b| ahead(a).total_cmp(&ahead(b)));
    let on = blocker.map(|body| Blocker {
        number: body.number,
        absmin: body.absmin,
        absmax: body.absmax,
    });
    let (min, max) = match blocker {
        // A player's origin is in the edict's box widened by the player's own box about it.
        Some(body) => (
            [0, 1, 2].map(|axis| {
                let at = |v: [f32; 3]| v.get(axis).copied().unwrap_or_default();
                at(body.absmin) - (at(me.absmax) - at(me.origin))
            }),
            [0, 1, 2].map(|axis| {
                let at = |v: [f32; 3]| v.get(axis).copied().unwrap_or_default();
                at(body.absmax) - (at(me.absmin) - at(me.origin))
            }),
        ),
        None => {
            let [x, y, z] = standing(me);
            let [way_x, way_y, way_z] = heading;
            let along = (x - from[0]) * way_x + (y - from[1]) * way_y + (z - from[2]) * way_z;
            let length = way_x * way_x + way_y * way_y + way_z * way_z;
            // A move of no length is at its start.
            let share = (along / length.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
            let near = [
                from[0] + way_x * share,
                from[1] + way_y * share,
                from[2] + way_z * share,
            ];
            let low = [x.min(near[0]), y.min(near[1]), z.min(near[2])];
            let high = [x.max(near[0]), y.max(near[1]), z.max(near[2])];
            (low.map(|c| c - STUCK_REACH), high.map(|c| c + STUCK_REACH))
        }
    };
    Stuck {
        min,
        max,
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

    /// The place `params` names (AGPLAY-4.17, AGPLAY-4.9): a finite `point`, or the standing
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
                Ok(Goal::Point(at))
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

    /// The walk waiting for the bots' graph started once it is made (AGPLAY-4.9): along the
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
        self.agent.routing = None;
        let bodies = self
            .with_progs(|game, progs| game.world.bodies(progs))
            .unwrap_or_default();
        // AGPLAY-4.21: what opened or went away since a walk was stuck on it stops none now.
        self.agent.avoided.retain(|stuck| stuck.stands(&bodies));
        let away = self.bots.graph().map_or_else(Avoid::default, |graph| {
            qs_bots::away(graph, &bodies, self.world.collision())
        });
        let player = bodies
            .iter()
            .find(|body| body.number == CLIENT_EDICT)
            .cloned();
        let goal = routing.to;
        // AGPLAY-4.9: the places within reach of the goal, nearest first, and of those the ones
        // in line with it, so a place behind a wall is not gone to.
        let near: Vec<(Place, [f32; 3])> = self.bots.graph().map_or_else(Vec::new, |graph| {
            graph
                .nearest_kept(goal.at(), |point| goal.distance(point) <= PLACE_REACH)
                .into_iter()
                .filter_map(|place| Some((place, graph.point(place)?)))
                .collect()
        });
        let in_line: Vec<Place> = self
            .with_progs(|game, progs| {
                near.iter()
                    .filter(|(_, point)| {
                        goal.in_line(&mut game.world, progs, *point)
                            .unwrap_or_else(|error| {
                                tracing::warn!(%error, "the walk's goal was not traced");
                                false
                            })
                    })
                    .map(|(place, _)| *place)
                    .collect()
            })
            .unwrap_or_default();
        // AGPLAY-4.15: a player in the air walks from where it lands.
        let start = player.as_ref().map(|me| {
            self.with_progs(|game, progs| game.landing(progs, me))
                .unwrap_or_else(|_| standing(me))
        });
        let route = start.zip(self.bots.graph()).and_then(|(start, graph)| {
            let from = qs_bots::route_start(graph, &bodies, start, &away)?;
            // AGPLAY-4.21: around where walks were stuck.
            let stuck_on = self
                .agent
                .avoided
                .iter()
                .flat_map(|stuck| graph.moves_through(stuck.min, stuck.max, stuck.heading));
            let avoid = away.and_moves(stuck_on);
            in_line
                .iter()
                .find_map(|&to| graph.route_avoiding(from, to, &avoid, routing.wading))
        });
        let Some(route) = route else {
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
                Walking::new(me.origin, route.points(), routing.to, walk).meeting(routing.foes)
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

    /// The walk of request `id` answered after no frame, ended by `end` (AGPLAY-4.9,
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
    fn landing(&mut self, progs: &Progs<'_>, me: &Body) -> [f32; 3] {
        let [x, y, z] = standing(me);
        if !self.in_air(progs, me.number) {
            return [x, y, z];
        }
        let [ox, oy, oz] = me.origin;
        let [_, _, bottom] = me.absmin;
        let below = [ox, oy, oz - LANDING_DEPTH];
        match self
            .world
            .trace_line_past(progs, me.origin, below, me.number)
        {
            Ok(hit) => hit
                .point
                .map_or([x, y, z], |[_, _, floor]| [x, y, z - (bottom - floor)]),
            Err(error) => {
                tracing::warn!(%error, "the player's landing was not traced");
                [x, y, z]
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
    fn off_graph(&self, progs: &Progs<'_>) -> Option<[f32; 3]> {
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
        let known = |point: [f32; 3]| box_distance(at, point, point) <= PLACE_REACH;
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
                            box_distance(me.origin, body.absmin, body.absmax) <= KNOWN_FOE_NEAR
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
            // AGPLAY-4.21: an edict reached may have opened what a walk was stuck on.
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
                let stuck_on = walking
                    .route
                    .move_made()
                    .map(|made| stuck_at(me, &bodies, made));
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
            let [x, y, _] = me.velocity;
            self.agent.turn = Some(ViewTurn::To([0.0, y.atan2(x).to_degrees()]));
            held.insert(PlayerButton::Back);
            held.insert(PlayerButton::Speed);
            return held;
        }
        // AGPLAY-4.10: come to an edict that stops it, the player runs at it.
        if walking.press.is_some() {
            if let Some((_, at, _)) = walking.ahead(me, &bodies) {
                let yaw = (at[1] - me.origin[1]).atan2(at[0] - me.origin[0]);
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

    use super::{Goal, Walking};

    /// A brush model across the x axis from 8 to 24 that stops a player.
    fn button() -> Body {
        Body {
            number: 5,
            classname: b"func_button".to_vec(),
            origin: [0.0; 3],
            velocity: [0.0; 3],
            nextthink: 0.0,
            absmin: [7.0, -33.0, -1.0],
            absmax: [25.0, 33.0, 65.0],
            view_ofs: [0.0; 3],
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
        }
    }

    /// Whether a walk come to the button at time 1 runs at it still `ran` seconds later, the
    /// player moving at `velocity` and the button moved by `moved`.
    fn presses(ran: f64, velocity: [f32; 3], moved: f32) -> bool {
        let (me, button) = (
            Body {
                number: 1,
                origin: [-32.0, 0.0, 24.0],
                velocity,
                ..button()
            },
            button(),
        );
        let goal = Goal::box_of(&button);
        let mut walking = Walking::new(me.origin, &[], goal, Walk::new(Vec::new()));
        assert!(walking.presses(1.0, &me, std::slice::from_ref(&button)));
        let mut later = button;
        later.absmin[0] += moved;
        walking.presses(1.0 + ran, &me, &[later])
    }

    // spec AGPLAY-4.10: a walk come to an edict that stops the player runs at it for at least
    // AGPLAY_PRESS_LEAST, until it runs slower than AGPLAY_PRESS_STOPPED toward it, the edict
    // moves or AGPLAY_PRESS_MOST went by
    #[test]
    fn an_edict_is_run_at_until_it_stops_the_player() {
        let runs = [320.0, 0.0, 0.0];
        assert!(presses(0.5, runs, 0.0));
        assert!(!presses(0.5, runs, 1.0), "it moved");
        assert!(presses(0.0625, [0.0; 3], 0.0), "not begun to run");
        assert!(!presses(0.125, [0.0; 3], 0.0), "stopped");
        assert!(!presses(0.125, [9.0, 300.0, 0.0], 0.0), "slides along it");
        assert!(presses(0.125, [10.0, 0.0, 0.0], 0.0));
        assert!(presses(0.9375, runs, 0.0));
        assert!(!presses(1.0, runs, 0.0), "held off");
    }
}
