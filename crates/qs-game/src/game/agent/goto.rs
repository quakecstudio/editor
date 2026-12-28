// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's walk to a place (`docs/spec/agent-play.md`, AGPLAY-4): the player goes there as a bot
//! goes to its goal, by the same navigator (`qs-nav`, ADR-0036), and its moves go through its client.
//!
//! Implements AGPLAY-4.

use qc_progs::Progs;
use qs_bots::{Mind, Mode, View};
use qs_bridge::{Foes, Id, RpcError, ViewTurn};
use qs_client::Client;
use qs_nav::{Areas, Goal as To, Level, Step};
use qs_sim::{Body, CLIENT_EDICT, PLAYER_FEET, STEP_HEIGHT, UserCmd, WorldError};
use qs_units::{Axis, Bounds, Vec3};
use serde_json::{Value, json};

use super::digest::float;
use super::until::box_distance;
use super::view;
use super::{Advance, AdvanceEnd, Course, Waiting, frames_asked, refused};
use crate::game::{Game, STEP_FRAME};
use crate::values::f64_to_f32;

/// How far from a brush entity that opens when shot a place it is shot from may be,
/// `AGPLAY_SHOT_REACH` (AGPLAY-4.36): as far as id's bullets go, "`traceline (src, src +
/// direction*2048, FALSE, self);`" (`FireBullets`, `weapons.qc`).
const SHOT_REACH: f32 = 2048.0;

/// How often, in seconds, a walk to an edict looks where that is now and from where it is come to,
/// `AGPLAY_LOOKS_AGAIN` (AGPLAY-4.34).
const LOOKS_AGAIN: f64 = 1.0;

/// How far over a point that a walk goes to a player there may stand: at it, with its feet on it, or on a
/// floor that the point is just under (AGPLAY-4.34).
const FEET_OVER: [f32; 3] = [0.0, PLAYER_FEET, PLAYER_FEET + STEP_HEIGHT];

/// How fast a client asks to run (`cl_forwardspeed`, doubled as `cl_movespeedkey` does).
const RUN: f32 = 400.0;

/// How slow across a player is let go at a walk's end, and for how many seconds at most it
/// stops, `AGPLAY_STOPPED` and `AGPLAY_STOP_MOST` (AGPLAY-4.23).
const STOPPED: f32 = 100.0;
const STOP_MOST: f64 = 0.25;

/// How near the player a foe a digest has listed comes, in sight, to end a walk again,
/// `AGPLAY_KNOWN_FOE_NEAR` (AGPLAY-4.10): from its origin to the nearest point of the foe's box.
pub(super) const KNOWN_FOE_NEAR: f32 = 256.0;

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

/// How a walk ended before its frames ran (AGPLAY-4.10, AGPLAY-4.35).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WalkEnd {
    /// The player has found no way there.
    NoRoute,
    /// A level was loaded.
    LevelChange,
    /// The player's client read a `svc_damage`.
    Damage,
    /// A foe came into the player's sight.
    Foe,
    /// The player heard a foe it does not see (AGPLAY-4.20).
    Sound,
    /// The player has come there.
    Arrived,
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
        }
    }
}

/// How a walk reaches an edict (AGPLAY-4.34, AGPLAY-4.36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// From where a player touches its box.
    Touch,
    /// From where the player's gun has a clear shot at it: what a shot sets off.
    Shot,
}

/// What a walk goes to (AGPLAY-4.34).
#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// A point.
    Point(Vec3),
    /// An edict: its number, its box, `absmin` to `absmax`, and how it is reached.
    Edict {
        number: usize,
        abs: Bounds,
        reach: Reach,
    },
}

impl Goal {
    /// The goal of walking to `body`'s box: one shot from afar when a shot is what sets it off
    /// (AGPLAY-4.36).
    fn box_of(body: &Body) -> Self {
        let shot = body.opens_when_shot();
        Self::Edict {
            number: body.number,
            abs: Bounds::new(body.abs.mins(), body.abs.maxs()),
            reach: if shot { Reach::Shot } else { Reach::Touch },
        }
    }

    /// Whether `other` is the same point or the same edict.
    fn is_same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Point(one), Self::Point(two)) => one == two,
            (Self::Edict { number: one, .. }, Self::Edict { number: two, .. }) => one == two,
            (Self::Point(_), Self::Edict { .. }) | (Self::Edict { .. }, Self::Point(_)) => false,
        }
    }

    /// The same goal where `bodies` have it now, or where it was when it is gone.
    fn now(self, bodies: &[Body]) -> Self {
        match self {
            Self::Point(_) => self,
            Self::Edict { number, .. } => {
                let body = bodies.iter().find(|body| body.number == number);
                body.map_or(self, Self::box_of)
            }
        }
    }

    /// The points that a player may stand at to be there, before anything in between is looked at
    /// (AGPLAY-4.34).
    fn points(self, mind: &Mind, level: Level<'_>, me: Vec3) -> Vec<Vec3> {
        let Some(navigator) = mind.navigator() else {
            return Vec::new();
        };
        match self {
            // One given on the floor is where the feet are.
            Self::Point(at) => FEET_OVER
                .into_iter()
                .map(|up| at.with_z(at.z() + up))
                .find(|&at| navigator.is_place(level, at))
                .map_or_else(
                    || {
                        navigator
                            .touch_points(level, Bounds::at(at))
                            .into_values()
                            .collect()
                    },
                    |at| vec![at],
                ),
            Self::Edict {
                abs,
                reach: Reach::Touch,
                ..
            } => navigator.touch_points(level, abs).into_values().collect(),
            Self::Edict {
                abs,
                reach: Reach::Shot,
                ..
            } => std::iter::once(me)
                .chain(navigator.places_seen(level))
                .filter(|&at| box_distance(at, abs) <= SHOT_REACH)
                .collect(),
        }
    }

    /// Whether nothing is in the way from `from` to it (AGPLAY-4.34): a sight line to the point stops no
    /// more than `AGPLAY_SURFACE_REACH` short of it, and one to the middle of an edict's box meets nothing
    /// or that edict. Of what a shot sets off, the line is the shot's, from the gun of a player there
    /// (AGPLAY-4.36, AGPLAY-5.6).
    fn is_in_line(
        self,
        world: &mut qs_sim::World,
        progs: &Progs<'_>,
        from: Vec3,
    ) -> Result<bool, WorldError> {
        match self {
            Self::Point(to) => {
                let hit = world.sight_line(progs, from, to)?;
                Ok(hit
                    .point
                    .is_none_or(|stop| box_distance(stop, Bounds::at(to)) <= view::SURFACE_REACH))
            }
            Self::Edict {
                number,
                abs,
                reach: Reach::Shot,
            } => {
                let gun = from.with_z(from.z() + view::GUN_HEIGHT);
                let hit = world.trace_line_past(progs, gun, abs.centre(), CLIENT_EDICT)?;
                Ok(view::Shot::of(&hit, number) == view::Shot::Clear)
            }
            Self::Edict { number, abs, .. } => {
                let hit = world.sight_line(progs, from, abs.centre())?;
                Ok(hit.point.is_none() || hit.edict.is_some_and(|hit| hit.index() == number))
            }
        }
    }

    /// The point, or the middle of the edict's box.
    fn middle(self) -> Vec3 {
        match self {
            Self::Point(at) => at,
            Self::Edict { abs, .. } => abs.centre(),
        }
    }

    /// Whether it is in the level that `areas` are of (AGPLAY-4.35): a player may be at the point, or the
    /// feet of one at it, or it is an edict.
    fn is_in(self, areas: Option<&Areas>) -> bool {
        match self {
            Self::Point(at) => areas.is_some_and(|areas| {
                FEET_OVER
                    .into_iter()
                    .any(|up| areas.at(at.with_z(at.z() + up)).is_some())
            }),
            Self::Edict { .. } => true,
        }
    }

    /// How far `point` is from it: from the point, or from the edict's box.
    fn distance(self, point: Vec3) -> f32 {
        match self {
            Self::Point(at) => box_distance(point, Bounds::at(at)),
            Self::Edict { abs, .. } => box_distance(point, abs),
        }
    }

    /// Whether `me` has come to it by touching it (AGPLAY-4.10): its box touches the edict's.
    fn is_touched_by(self, me: &Body) -> bool {
        match self {
            Self::Point(_)
            | Self::Edict {
                reach: Reach::Shot, ..
            } => false,
            Self::Edict { abs, .. } => Bounds::new(me.abs.mins(), me.abs.maxs()).touches(abs),
        }
    }
}

/// A `goto` that sets out once the client has read a frame (AGPLAY-4.33): its request, where it goes,
/// the frames it asked for and the level it was asked on.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    id: Id,
    to: Goal,
    /// Whether it goes on past the foes it meets (AGPLAY-4.24).
    foes: Foes,
    frames: u32,
    /// The levels loaded when it was asked for (AGPLAY-3.3).
    levels: u32,
}

/// Where a walk stands to be at its goal, and when it looked for that (AGPLAY-4.34).
#[derive(Clone, Copy, Debug)]
struct Stand {
    at: Vec3,
    looked: f64,
}

/// A walk under way (AGPLAY-4.33).
#[derive(Clone, Debug)]
pub(super) struct Walking {
    to: Goal,
    stand: Option<Stand>,
    /// The move that the navigator gave this frame, until the player makes it.
    next: Option<UserCmd>,
    /// Whether it goes on past the foes it meets (AGPLAY-4.24).
    foes: Foes,
    /// The foes in the player's sight after the last frame checked, `None` before the first
    /// check: a foe ends the walk only as it comes into sight (AGPLAY-4.10).
    in_sight: Option<Vec<usize>>,
    /// Where the player was after the last frame, how far it has gone, and how far the goal was in a
    /// straight line as the walk started (AGPLAY-4.37).
    was: Vec3,
    gone: f32,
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
    /// A walk of `me` to `to`, doing as `foes` says about the foes it meets (AGPLAY-4.24).
    pub(super) fn new(me: &Body, to: Goal, foes: Foes) -> Self {
        Self {
            to,
            stand: None,
            next: None,
            foes,
            in_sight: None,
            was: me.origin,
            gone: 0.0,
            straight: to.distance(me.origin),
            held: None,
            stopping: None,
            press: None,
        }
    }

    /// Notes that the player is at `at` after a frame (AGPLAY-4.37).
    fn goes_on(&mut self, at: Vec3) {
        self.gone += (at - self.was).length();
        self.was = at;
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

    /// What the walk's answer says of its route, `me` where the player stands as it ends
    /// (AGPLAY-4.37).
    pub(super) fn answer(&self, me: Option<&Body>) -> Value {
        json!({
            "length": self.gone,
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

impl Game {
    /// `goto` (AGPLAY-4.17): the walk asked for, which sets out once the client has read a frame.
    pub(in crate::game) fn ask_goto(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        self.require_playable()?;
        let frames = frames_asked(params)?;
        let to = self
            .with_progs(|game, progs| game.walk_target(progs, params))
            .and_then(|to| to)?;
        let foes = match params.get("foes") {
            None | Some(Value::Null) => Foes::Stop,
            Some(foes) => {
                serde_json::from_value(foes.clone()).map_err(|_| refused("foes is stop or pass"))?
            }
        };
        self.require_areas()?;
        self.pause_to_play();
        self.agent.asked_walk = Some(Asked {
            id: id.clone(),
            to,
            foes,
            frames,
            levels: self.agent.levels,
        });
        Ok(())
    }

    /// The place `params` names (AGPLAY-4.17, AGPLAY-4.34): a finite `point`, or an
    /// `edict` in use.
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

    /// The walk asked for sets out (AGPLAY-4.33), or is answered after no frame when a level was loaded
    /// since or the player is there already.
    pub(super) fn start_walk(&mut self, client: &Client) {
        let Some(asked) = self.agent.asked_walk.take() else {
            return;
        };
        if self.agent.levels != asked.levels {
            self.walk_ended_at_once(asked.id, WalkEnd::LevelChange);
            return;
        }
        let player = self
            .with_progs(|game, progs| game.world.bodies(progs))
            .unwrap_or_default()
            .into_iter()
            .find(|body| body.number == CLIENT_EDICT);
        self.agent.advance = Some(Advance {
            id: asked.id,
            asked: asked.frames,
            ran: 0,
            checked: 0,
            until: Vec::new(),
            course: player.map_or(Course::Held, |me| {
                Course::Walk(Box::new(Walking::new(&me, asked.to, asked.foes)))
            }),
        });
        // One asked for again since its frames ran out goes on, and does not begin anew (AGPLAY-4.33).
        let left_off = self.agent.left_off.take();
        let goes_on = left_off.is_some_and(|before| before.is_same(asked.to));
        let begun = self.with_progs(|game, progs| {
            if !goes_on {
                game.with_mind(progs, |mind, _, level| mind.retry_failed(level));
            }
            game.walk_frame(progs, client, 0, 1)
        });
        match begun {
            Ok(Some(end)) => self.end_advance(end),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(error = %error.message, "the walk's first move was not made");
            }
        }
    }

    /// The walk of request `id` answered after no frame, ended by `end` (AGPLAY-4.10).
    fn walk_ended_at_once(&mut self, id: Id, end: WalkEnd) {
        let ended = json!({
            "frames": 0,
            "end": end.name(),
            "time": self.world.time(),
        });
        self.agent.waiting.push(Waiting::Advance { id, ended });
    }

    /// After a frame of the walk the client has read (AGPLAY-4.33, AGPLAY-4.10): how it ended, or `None`
    /// with the player's next move made; `ran` of `asked` frames have run.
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
        let ended = match self.landed_end(progs, ended) {
            Some(end) => Some(AdvanceEnd::Walked(end)),
            // AGPLAY-4.14: the end kept in the air is the walk's when its frames run out.
            None if ran >= asked => {
                self.agent.left_off = self.walking().map(|walking| walking.to);
                Some(
                    self.walking()
                        .and_then(|walking| walking.held.take())
                        .map_or(AdvanceEnd::Done, AdvanceEnd::Walked),
                )
            }
            None => None,
        };
        if ended.is_none()
            && let Some(command) = self.walk_command(progs)
        {
            let [pitch, yaw, _] = command.angles;
            self.agent.turn = Some(ViewTurn::To([pitch, yaw]));
            self.agent.steers = Some(command);
        }
        ended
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
        let walking = self.agent.advance.as_mut()?.course.walk_mut()?;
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
        self.agent.advance.as_mut()?.course.walk_mut()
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
        let walking = self.agent.advance.as_mut()?.course.walk_mut()?;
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
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        let walking = self.walking()?;
        walking.goes_on(me.origin);
        // AGPLAY-4.14: with an end kept, no other is looked for.
        if walking.held.is_some() {
            return None;
        }
        match walking.foes {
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
        let walking = self.walking()?;
        if walking.press.is_none() && !walking.to.is_touched_by(me) {
            match self.goes(progs, me, &bodies) {
                Step::Move(command) => {
                    self.walking()?.next = Some(command);
                    return None;
                }
                Step::NoRoute => return Some(WalkEnd::NoRoute),
                Step::Arrived => {}
            }
        }
        let walking = self.agent.advance.as_mut()?.course.walk_mut()?;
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
        // AGPLAY-5.13: the player may stop beside the point it walked to, in another cube.
        if let (Goal::Point(_), Some(stand)) = (walking.to, walking.stand) {
            self.agent.visited.stood(stand.at);
        }
        Some(WalkEnd::Arrived)
    }

    /// The player's next step to where the walk goes (AGPLAY-4.33).
    fn goes(&mut self, progs: &Progs<'_>, me: &Body, bodies: &[Body]) -> Step {
        let time = self.world.time();
        let Some(walking) = self.walking() else {
            return Step::NoRoute;
        };
        walking.to = walking.to.now(bodies);
        let (to, stand) = (walking.to, walking.stand);
        if !to.is_in(self.bots.areas()) {
            return Step::NoRoute;
        }
        let stand = stand.filter(|stand| time - stand.looked < LOOKS_AGAIN);
        let stand = stand.unwrap_or_else(|| {
            // One where nothing stands now, as over a lift that is away, the player goes to look for.
            let at = self
                .stands_for(progs, to, me)
                .unwrap_or_else(|| to.middle());
            Stand { at, looked: time }
        });
        if let Some(walking) = self.walking() {
            walking.stand = Some(stand);
        }
        let step = self.with_mind(progs, |mind, weapons, level| {
            let view = View {
                me,
                bodies,
                collision: level.world.collision(),
                seen: &[],
                mode: Mode::of(level.world),
                time,
                frametime: STEP_FRAME,
            };
            mind.step_to(&view, weapons, level, To::Place(stand.at))
        });
        step.unwrap_or(Step::NoRoute)
    }

    /// Where the player stands to be at `to`: of the points that nothing is in the way from, the one that
    /// it comes to soonest (AGPLAY-4.34). `None` when there is none.
    fn stands_for(&mut self, progs: &Progs<'_>, to: Goal, me: &Body) -> Option<Vec3> {
        let here = qs_bots::standing(me);
        let mut points = self.with_mind(progs, |mind, _, level| {
            mind.look(level);
            to.points(mind, level, here)
        })?;
        points.retain(|&from| {
            to.is_in_line(&mut self.world, progs, from)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "the walk's goal was not traced");
                    false
                })
        });
        self.with_mind(progs, |mind, _, level| mind.nearest(level, here, &points))?
    }

    /// The move of the player's mind that the walk is made by, or `None` when it makes none.
    fn walk_command(&mut self, progs: &Progs<'_>) -> Option<UserCmd> {
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        let toward = |yaw: f32, forward: f32| UserCmd {
            angles: [0.0, yaw, 0.0],
            forward,
            ..UserCmd::default()
        };
        let walking = self.walking()?;
        // AGPLAY-4.23: at the walk's end the player runs back against its speed.
        if walking.stopping.is_some() {
            let [x, y, _] = me.velocity.get();
            return Some(toward(y.atan2(x).to_degrees(), -RUN));
        }
        // AGPLAY-4.10: come to an edict that stops it, the player runs at it.
        if walking.press.is_some() {
            let (_, at, _) = walking.ahead(me, &bodies)?;
            let yaw = (at.y() - me.origin.y()).atan2(at.x() - me.origin.x());
            return Some(toward(yaw.to_degrees(), RUN));
        }
        if let Some(command) = walking.next.take() {
            return Some(command);
        }
        // AGPLAY-4.14: with an end kept in the air the player still goes on to land.
        match self.goes(progs, me, &bodies) {
            Step::Move(command) => Some(command),
            Step::Arrived | Step::NoRoute => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use qs_bridge::Foes;
    use qs_sim::{Body, GameBody, Motion, Team};
    use qs_units::{Axis, Bounds, Vec3};

    use super::{Goal, Reach, Walking};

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
        let mut walking = Walking::new(&me, goal, Foes::Stop);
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

    // spec AGPLAY-4.36: a walk reaches by a shot only what a shot sets off: a solid thing that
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
