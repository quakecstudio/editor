// SPDX-License-Identifier: GPL-3.0-or-later

//! The tops of things that move (NAV-5): lifts, trains, bridges and floors that a trigger raises. Each
//! is a brush model that the game moves about. Where one was seen at rest its floors are places, as the
//! world's are, and moves lead on to them, off them and, by riding, from one of its rests to another.
//! What sets it moving is the game's own business: a player finds out by standing on it.
//!
//! Implements NAV-5.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_sim::{EdictNumber, Motion, QcValue, STEP_HEIGHT, World};
use qs_units::{Bounds, DBounds, DVec3, Vec3};

use crate::areas::{Areas, EDGE, Floor, PlaceId, STANDS_OVER, Shape};
use crate::moves::{Landings, Lands, Move, Proposed, Travel};
use crate::water::Harm;

/// `SOLID_BSP`.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// How near a rest a thing's origin is for it to be there, in units.
pub(crate) const AT_REST: f32 = 1.0;
/// The most rests of one thing that are kept.
const MOST_RESTS: usize = 8;
/// How far across from a thing the floors lie that moves lead on to it from: a running jump's length.
const NEAR: f64 = 300.0;
/// How far across from a thing a floor has a corner that may have an edge as near as that.
const FAR: f64 = 1500.0;
/// How far across from a player's origin what its box is against is, and a little more, and how far that
/// box goes under its origin, with a step that stops no one, and over it.
const AGAINST: f32 = 18.0;
const FEET: f32 = 6.0;
const HEAD: f32 = 32.0;
/// How much larger than its model `SV_LinkEdict` makes a thing's `absmin` and `absmax` on each side.
const ABS_GROWN: Vec3 = Vec3::splat(1.0);
/// How far before its edge, in units, a player jumps off a thing that may be on its way out from under it: as
/// far as a running jump goes with a player's box still on the edge at each end.
const EARLY: f32 = 224.0;
/// How far apart, in units, the points of a thing's way are where a player may get on it.
const ON_WAY: f32 = 16.0;
/// The most points of one way that are looked at.
const MOST_ON_WAY: usize = 256;
/// How near a player, in units, a thing that moves may be about to let it by.
const BESIDE: f32 = 64.0;

/// The vector field `name` of edict `n`.
fn vector(world: &World, progs: &Progs<'_>, n: usize, name: &str) -> Option<Vec3> {
    match world.edict_field(progs, n, name) {
        Some(QcValue::Vector(value)) => Some(Vec3::from_array(value)),
        Some(_) | None => None,
    }
}

/// Whether edict `n` is a thing that is moving now.
pub(crate) fn is_moving(world: &World, progs: &Progs<'_>, n: usize) -> bool {
    vector(world, progs, n, "velocity").is_some_and(|velocity| !velocity.is_zero())
}

/// The middle of edict `n`'s box.
pub(crate) fn middle_of(world: &World, progs: &Progs<'_>, n: usize) -> Option<Vec3> {
    let low = vector(world, progs, n, "absmin")?;
    Some(low.midpoint(vector(world, progs, n, "absmax")?))
}

/// A thing that moves, at one of the places where it was seen at rest (NAV-5.2).
#[derive(Clone, Debug)]
pub(crate) struct Rest {
    /// The edict of the thing.
    edict: usize,
    model: usize,
    origin: Vec3,
    /// The number of the place that its first floor is.
    first: usize,
    /// Its floors that a player fits on at this rest, where they are in the level.
    floors: Vec<Floor>,
    /// A point of each where a player fits, near its middle.
    stands: Vec<Vec3>,
    /// The number of each among all that its model has.
    numbers: Vec<usize>,
    /// Where a player gets on those of its floors that it swims over, each with the place there.
    wet: Vec<(PlaceId, Vec3)>,
    bounds: DBounds,
    comes: Comes,
    /// Whether the thing was there, and did not move, when the player last looked.
    was_there: bool,
}

/// Whether a thing comes to one of its rests, as far as the player has seen (NAV-5.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    /// It has been there since the player first saw it.
    Starts,
    /// It has left, and not come back.
    Left,
    /// It was seen to come there from elsewhere.
    Back,
}

impl Rest {
    /// Takes in that the thing is at `origin` now, and says whether that is this rest.
    fn sees_at(&mut self, origin: Vec3) -> bool {
        let is_there = (self.origin - origin).length() < AT_REST;
        self.comes = match (self.comes, is_there) {
            (Comes::Starts, false) => Comes::Left,
            (Comes::Left, true) => Comes::Back,
            (comes, _) => comes,
        };
        is_there
    }

    /// The places its floors are.
    fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (self.first..)
            .map_while(PlaceId::numbered)
            .zip(&self.floors)
    }

    /// The places its floors are, each with the point that a player stands at on it.
    fn stands(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        (self.first..)
            .map_while(PlaceId::numbered)
            .zip(self.stands.iter().copied())
    }

    /// Where a player gets on it as it goes from this rest, at which no player stands on it, to `to`: the
    /// first point of the way of each floor where one is at a place, each with where it gets off (NAV-5.10).
    fn boards_on_way<'a>(
        &'a self,
        areas: &'a Areas,
        to: &'a Self,
    ) -> impl Iterator<Item = ((PlaceId, Vec3), (PlaceId, Vec3))> + 'a {
        let dry = to.numbers.iter().copied().zip(to.stands());
        dry.filter(|(n, _)| !self.numbers.contains(n))
            .filter_map(move |(_, (place, end))| {
                let way = to.origin - self.origin;
                let step = way * (ON_WAY / way.length());
                let ways = std::iter::successors(Some(end - way), |&at| Some(at + step));
                let on_way = ways
                    .take_while(|&at| (end - at).dot(way) > 0.0)
                    .find_map(|at| {
                        areas.at(at)?;
                        Some((areas.place_at(at)?, at))
                    });
                Some((on_way?, (place, end)))
            })
    }

    /// Whether the thing is at this rest now, and does not move.
    fn is_there(&self, world: &World, progs: &Progs<'_>) -> bool {
        vector(world, progs, self.edict, "origin")
            .is_some_and(|origin| (origin - self.origin).length() < AT_REST)
            && !is_moving(world, progs, self.edict)
    }

    /// Whether `at` is no more than `near` across from its floors.
    fn is_by(&self, at: DVec3, near: f64) -> bool {
        let (low, high) = (self.bounds.mins(), self.bounds.maxs());
        at.x() > low.x() - near
            && at.x() < high.x() + near
            && at.y() > low.y() - near
            && at.y() < high.y() + near
    }
}

/// The things of a level that move, as a player has seen them at rest (NAV-5.2).
#[derive(Clone, Debug, Default)]
pub struct Rests {
    all: Vec<Rest>,
    /// The edicts of the level's brush models that stop a player.
    things: Vec<usize>,
    /// The rests, by their first places, that two things were seen at together, the lower first
    /// (NAV-5.4).
    met: BTreeSet<(usize, usize)>,
}

impl Rests {
    /// The rest that has `place`, `None` for a place of the world.
    fn of(&self, place: PlaceId) -> Option<&Rest> {
        // Most places are the world's, and they are numbered before any of these.
        if self.all.first()?.first > place.index() {
            return None;
        }
        self.all.iter().find(|rest| {
            place
                .index()
                .checked_sub(rest.first)
                .is_some_and(|n| n < rest.floors.len())
        })
    }

    /// How many rests of the thing `edict` are known.
    fn known(&self, edict: usize) -> usize {
        self.all.iter().filter(|rest| rest.edict == edict).count()
    }

    /// The thing that `place` is on, by its edict; `None` for a place of the world.
    pub(crate) fn thing(&self, place: PlaceId) -> Option<usize> {
        self.of(place).map(|rest| rest.edict)
    }

    /// The level with each of the rests in it alone, `None` for those of `edict` itself.
    pub(crate) fn grounds<'a>(
        &'a self,
        areas: &'a Areas,
        edict: EdictNumber,
    ) -> impl Iterator<Item = Option<Ground<'a>>> {
        self.all
            .iter()
            .map(move |rest| (rest.edict != edict.index()).then(|| Ground::new(areas, vec![rest])))
    }

    /// The places on things, each with its floor.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        self.all.iter().flat_map(Rest::places)
    }

    /// The places of the water over things, each with the thing's edict and where a player is on it
    /// (NAV-6.3).
    pub(crate) fn wet(&self) -> impl Iterator<Item = (usize, PlaceId, Vec3)> {
        self.all.iter().flat_map(|rest| {
            let wet = rest.wet.iter();
            wet.map(|&(place, at)| (rest.edict, place, at))
        })
    }

    /// The number after the last place's.
    pub(crate) fn end(&self, areas: &Areas) -> usize {
        self.all.last().map_or_else(
            || areas.floors().len().saturating_add(areas.waters().len()),
            |last| last.first.saturating_add(last.floors.len()),
        )
    }

    /// Looks where the things of `world` are, and gives the moves that come of each that is at a rest
    /// for the first time (NAV-5.2 to NAV-5.4), `None` when there is none.
    pub(crate) fn look(
        &mut self,
        areas: &Areas,
        world: &World,
        progs: &Progs<'_>,
        motion: &Motion,
    ) -> Option<Vec<Move>> {
        let mut found = Proposed::default();
        self.things.clear();
        // One new rest at a time, as finding the moves of each takes a while.
        let mut is_new = true;
        // Those that have come to rest since the last look.
        let mut come = Vec::new();
        for entity in world.entities() {
            let n = entity.number.index();
            let Some(model) = entity
                .model
                .strip_prefix('*')
                .and_then(|model| model.parse::<usize>().ok())
            else {
                continue;
            };
            if world.edict_field(progs, n, "solid") != Some(QcValue::Float(SOLID_BSP)) {
                continue;
            }
            self.things.push(n);
            let Some(shape) = areas.model(model).filter(|shape| !shape.floors.is_empty()) else {
                continue;
            };
            let moves = is_moving(world, progs, n);
            let mut is_known = false;
            for rest in self.all.iter_mut().filter(|rest| rest.edict == n) {
                let is_there = rest.sees_at(entity.origin);
                is_known |= is_there;
                let is_at_rest = is_there && !moves;
                if is_at_rest && !rest.was_there {
                    come.push(rest.first);
                }
                rest.was_there = is_at_rest;
            }
            if !is_new || is_known || self.known(n) >= MOST_RESTS || moves {
                continue;
            }
            is_new = false;
            let rest = self.seen(areas, shape, n, model, entity.origin);
            self.propose(areas, motion, &rest, &mut found);
            come.push(rest.first);
            self.all.push(rest);
        }
        let has_met = self.meet(areas, motion, &come, &mut found);
        (!is_new || has_met).then(|| found.into_moves())
    }

    /// Proposes the moves between each of the rests `come`, by their first places, which a thing has just
    /// come to, and those of other things near it that are at rest now, once for each two (NAV-5.4). Says
    /// whether there were any two.
    fn meet(
        &mut self,
        areas: &Areas,
        motion: &Motion,
        come: &[usize],
        found: &mut Proposed,
    ) -> bool {
        let mut has_met = false;
        // One thing may lead to another, as the parts of a stair that rises do.
        let has_come = |rest: &&Rest| !rest.floors.is_empty() && come.contains(&rest.first);
        for rest in self.all.iter().filter(has_come) {
            for other in self.all.iter().filter(|other| other.was_there) {
                let mut near = other.floors.iter().flat_map(|floor| &floor.corners);
                let two = (rest.first.min(other.first), rest.first.max(other.first));
                if other.edict != rest.edict
                    && near.any(|&corner| rest.is_by(corner, NEAR))
                    && self.met.insert(two)
                {
                    has_met = true;
                    Ground::new(areas, vec![rest, other]).moves_between(rest, other, motion, found);
                }
            }
        }
        has_met
    }

    /// The thing `edict` at a rest of its own, whose floors are the next places.
    fn seen(&self, areas: &Areas, shape: &Shape, edict: usize, model: usize, origin: Vec3) -> Rest {
        let tops = shape.floors.iter().map(|floor| Floor {
            area: floor.area,
            corners: floor
                .corners
                .iter()
                .map(|&corner| corner + DVec3::from(origin))
                .collect(),
        });
        let (mut numbers, mut floors, mut stands) = (Vec::new(), Vec::new(), Vec::new());
        let mut wet = Vec::new();
        for (number, floor) in tops.enumerate() {
            // The top of a shut door is mostly in the wall over it, and over one in water a player swims.
            let Some(at) = areas.stands_on(&floor).map(DVec3::to_f32) else {
                continue;
            };
            if !areas.swims(at) {
                numbers.push(number);
                stands.push(at);
                floors.push(floor);
            } else if let Some(place) = areas.place_at(at) {
                wet.push((place, at));
            }
        }
        let corners: Vec<DVec3> = floors
            .iter()
            .flat_map(|floor| floor.corners.iter().copied())
            .collect();
        Rest {
            edict,
            model,
            origin,
            comes: if self.known(edict) > 0 {
                Comes::Back
            } else {
                Comes::Starts
            },
            first: self.end(areas),
            bounds: DBounds::around(&corners).unwrap_or_else(|| DBounds::at(DVec3::from(origin))),
            floors,
            stands,
            numbers,
            wet,
            was_there: true,
        }
    }

    /// Proposes the moves on to `rest` and off it, as the world's are proposed, and the rides from it and
    /// to it.
    fn propose(&self, areas: &Areas, motion: &Motion, rest: &Rest, found: &mut Proposed) {
        let alone = Ground::new(areas, vec![rest]);
        let mut by = Proposed::default();
        alone.moves_by(rest, motion, &mut by);
        let by = by.into_moves();
        alone.jumps_off(rest, &by, found);
        for made in by {
            found.add(made);
        }
        for other in self.all.iter().filter(|other| other.edict == rest.edict) {
            let mut rides = |(from, start), (to, end)| {
                found.add(Move {
                    from,
                    to,
                    travel: Travel::Ride,
                    start,
                    end,
                    edge: 0.0,
                    lands: Lands::AtEnd,
                });
            };
            for (here, n) in rest.stands().zip(&rest.numbers) {
                let at = other.numbers.iter().position(|number| number == n);
                if let Some(there) = at.and_then(|at| other.stands().nth(at)) {
                    rides(here, there);
                    rides(there, here);
                }
            }
            for (from, to) in [(rest, other), (other, rest)] {
                for (on_way, there) in from.boards_on_way(areas, to) {
                    rides(on_way, there);
                }
            }
        }
    }
}

/// The level with some things in it that move, each at a rest (NAV-5.3): where a player fits and what it
/// comes down on.
#[derive(Clone, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) areas: &'a Areas,
    rests: Vec<(&'a Rest, &'a Shape)>,
}

impl<'a> Ground<'a> {
    /// The level `areas` with `rests` in it.
    pub(crate) fn new(areas: &'a Areas, rests: Vec<&'a Rest>) -> Self {
        let rests = rests
            .into_iter()
            .filter_map(|rest| Some((rest, areas.model(rest.model)?)))
            .collect();
        Self { areas, rests }
    }

    /// Whether a player whose origin is at `point` fits there.
    pub(crate) fn fits(&self, point: Vec3) -> bool {
        self.areas.at(point).is_some()
            && !self
                .rests
                .iter()
                .any(|(rest, shape)| self.areas.is_in(shape, rest.origin, point))
    }

    /// The highest thing at most `most` under `point` that a player falling from there stops on.
    fn thing_under(&self, point: Vec3, most: f32) -> Option<(f32, &'a Rest)> {
        self.rests
            .iter()
            .filter_map(|(rest, shape)| {
                let top = self.areas.top_under(shape, rest.origin, point, most)?;
                Some((top, *rest))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The height at which a player falling from `point` stops, `None` when that is more than `most`
    /// below or it does not fit there.
    pub(crate) fn floor_under(&self, point: Vec3, most: f32) -> Option<f32> {
        if !self.fits(point) {
            return None;
        }
        let world = self.areas.floor_under(point, most);
        let thing = self.thing_under(point, most).map(|(top, _)| top);
        match (world, thing) {
            (Some(world), Some(thing)) => Some(world.max(thing)),
            (world, thing) => world.or(thing),
        }
    }

    /// The place that a player whose origin is at `point` is at, as [`Areas::place_at`] has it for the
    /// world alone.
    pub(crate) fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let world = || self.areas.place_at(point);
        let under = self.thing_under(point, STANDS_OVER);
        let Some((top, rest)) = under.filter(|_| !self.areas.swims(point)) else {
            return world();
        };
        let lower = self.areas.floor_under(point, STANDS_OVER);
        if lower.is_some_and(|floor| floor > top) {
            return world();
        }
        let at = DVec3::from(point.with_z(top));
        rest.places()
            .map(|(id, floor)| (floor.off(at), id))
            .filter(|&(off, _)| off <= EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// Proposes the moves from `rest` to the world, out over the edges of its floors.
    fn leaves(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        for (id, floor) in rest.places() {
            for edge in self.areas.edges_of(floor) {
                self.step_out(id, &edge, found);
                self.areas.landings().leaps(self, id, &edge, motion, found);
            }
        }
    }

    /// Proposes the moves between the world and `rest`, out over the edges of its floors and of the
    /// world's floors near it.
    fn moves_by(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        self.leaves(rest, motion, found);
        let tops = Landings::of(self.areas, rest.places());
        let mut near = Proposed::default();
        for (id, floor) in self.areas.named_floors() {
            if !floor.corners.iter().any(|&corner| rest.is_by(corner, FAR)) {
                continue;
            }
            for edge in floor.edges() {
                if rest.is_by(edge.at, NEAR) {
                    self.step_out(id, &edge, &mut near);
                    tops.leaps(self, id, &edge, motion, &mut near);
                }
            }
        }
        let is_onto = |made: &Move| {
            rest.places()
                .any(|(id, _)| id == made.to || id == made.from)
        };
        for made in near.into_moves().into_iter().filter(is_onto) {
            found.add(made);
        }
    }

    /// Proposes, for each walk off `rest` straight on to another floor, a jump that begins well before the
    /// edge, as the thing may be on its way out from under the player by then (NAV-5.11).
    fn jumps_off(&self, rest: &Rest, walks: &[Move], found: &mut Proposed) {
        for walk in walks.iter().filter(|made| made.travel == Travel::Walk) {
            let (way, _) = (walk.end - walk.start).with_z(0.0).normalize();
            let start = walk.start - way * EARLY;
            let is_on = |at: PlaceId| rest.places().any(|(place, _)| place == at);
            if is_on(walk.from) && !is_on(walk.to) && self.place_at(start) == Some(walk.from) {
                found.add(Move {
                    travel: Travel::Leap,
                    start,
                    ..*walk
                });
            }
        }
    }

    /// Proposes the moves from each of `one` and `two` to the other.
    fn moves_between(&self, one: &Rest, two: &Rest, motion: &Motion, found: &mut Proposed) {
        let mut near = Proposed::default();
        for (from, to) in [(one, two), (two, one)] {
            let tops = Landings::of(self.areas, to.places());
            for (id, floor) in from.places() {
                for edge in self
                    .areas
                    .edges_of(floor)
                    .iter()
                    .filter(|edge| to.is_by(edge.at, NEAR))
                {
                    self.step_out(id, edge, &mut near);
                    tops.leaps(self, id, edge, motion, &mut near);
                }
            }
        }
        let is_thing = |id: PlaceId| {
            let mut places = one.places().chain(two.places());
            places.any(|(place, _)| place == id)
        };
        for made in near.into_moves() {
            if is_thing(made.from) && is_thing(made.to) {
                found.add(made);
            }
        }
    }
}

/// The game as it is at one moment, with what a player knows of the level (NAV-5.3).
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The level's areas.
    pub areas: &'a Areas,
    /// The things in it that move.
    pub rests: &'a Rests,
    /// The game.
    pub world: &'a World,
    /// Its progs.
    pub progs: &'a Progs<'a>,
}

impl Scene<'_> {
    /// The place that a player whose origin is at `point` is at now: on the top of a thing at one of its
    /// rests, or of the world (NAV-5.3).
    #[must_use]
    pub fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self
            .rests
            .all
            .iter()
            .filter(|rest| rest.is_by(at, EDGE) && rest.is_there(self.world, self.progs))
            .collect();
        let place = Ground::new(self.areas, near).place_at(point);
        place.or_else(|| self.place_just_left(point))
    }

    /// The place that a player at `point` is at on a thing that has only just set off from there, as a
    /// button does that sinks when it is stood on (NAV-5.14).
    fn place_just_left(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self.rests.all.iter().filter(|rest| rest.is_by(at, EDGE));
        near.filter_map(|rest| {
            let vector = |name| vector(self.world, self.progs, rest.edict, name);
            let gone = vector("origin")? - rest.origin;
            let has_just_left = gone.length() <= STEP_HEIGHT && vector("velocity")?.dot(gone) > 0.0;
            let ground = Ground::new(self.areas, vec![rest]);
            let place = ground.place_at(point - gone).filter(|_| has_just_left)?;
            rest.places().any(|(id, _)| id == place).then_some(place)
        })
        .next()
    }

    /// The place that a player whose origin is at `point` is at now, or would be at with one of the things
    /// at another of its rests, as over a lift that is away (NAV-6.19).
    pub(crate) fn place_ever_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        self.place_at(point).or_else(|| {
            let near = self.rests.all.iter().filter(|rest| rest.is_by(at, EDGE));
            near.map(|rest| Ground::new(self.areas, vec![rest]))
                .find_map(|ground| ground.place_at(point))
        })
    }

    /// Whether a thing goes through where a player at `at` stands, on its way from one of its rests to
    /// another; the thing that the player stands on does not (NAV-6.18).
    pub(crate) fn is_in_the_way_of_a_thing(&self, at: Vec3) -> bool {
        let under = self.place_at(at).and_then(|place| self.rests.thing(place));
        let rests = self.rests.all.iter();
        let shaped = rests
            .filter(|rest| Some(rest.edict) != under)
            .filter_map(|rest| Some((rest, self.areas.model(rest.model)?)));
        shaped.into_iter().any(|(rest, shape)| {
            let others = self.rests.all.iter();
            let mut ways = others
                .filter(|other| other.edict == rest.edict)
                .map(|other| other.origin - rest.origin);
            ways.any(|way| {
                let step = way * (ON_WAY / way.length().max(ON_WAY));
                std::iter::successors(Some(Vec3::ZERO), |&gone| Some(gone + step))
                    .take_while(|gone| gone.length() <= way.length())
                    .take(MOST_ON_WAY)
                    .any(|gone| self.areas.is_in(shape, rest.origin + gone, at))
            })
        })
    }

    /// The level with the things in it that are at one of their rests now.
    pub(crate) fn ground(&self) -> Ground<'_> {
        let rests = self.rests.all.iter();
        let there = rests.filter(|rest| rest.is_there(self.world, self.progs));
        Ground::new(self.areas, there.collect())
    }

    /// The middle of `place`, `None` when its thing is not there.
    pub(crate) fn middle_of(&self, place: PlaceId) -> Option<Vec3> {
        if let Some(floor) = self.areas.floor(place) {
            return Some(floor.middle().to_f32());
        }
        let water = place.index().checked_sub(self.areas.floors().len())?;
        if let Some(&point) = self.areas.waters().get(water) {
            return Some(point);
        }
        let rest = self.rests.of(place)?;
        let (_, at) = rest.stands().find(|(id, _)| *id == place)?;
        rest.is_there(self.world, self.progs).then_some(at)
    }

    /// What a player that stands at the middle of `place` stands in, on a thing or on the world (NAV-4.7).
    pub(crate) fn harm(&self, place: PlaceId) -> Harm {
        let Some(rest) = self.rests.of(place) else {
            return self.areas.harm(place);
        };
        let stand = rest.stands().find(|(id, _)| *id == place);
        stand.map_or(Harm::None, |(_, at)| self.areas.harm_at(at))
    }

    /// Whether `place` can be stood on now: it is the world's, or its thing is there.
    #[must_use]
    pub fn is_there(&self, place: PlaceId) -> bool {
        self.rests
            .of(place)
            .is_none_or(|rest| rest.is_there(self.world, self.progs))
    }

    /// Whether `place` can be stood on, or its thing is no more than `most` from where that is.
    pub(crate) fn is_near(&self, place: PlaceId, most: f32) -> bool {
        self.rests.of(place).is_none_or(|rest| {
            vector(self.world, self.progs, rest.edict, "origin")
                .is_some_and(|origin| (origin - rest.origin).length() <= most)
        })
    }

    /// Whether the thing of `place` is on its way down to it now (NAV-5.13).
    pub(crate) fn goes_down_to(&self, place: PlaceId) -> bool {
        let vector = |rest: &Rest, name| vector(self.world, self.progs, rest.edict, name);
        self.rests.of(place).is_some_and(|rest| {
            vector(rest, "velocity").is_some_and(|velocity| velocity.z() < 0.0)
                && vector(rest, "origin").is_some_and(|origin| origin.z() > rest.origin.z())
        })
    }

    /// The moves off the thing `edict` from where it is now, though it moves, to the world, the shortest
    /// first (NAV-5.8). They start from a place that is no other's.
    pub(crate) fn ways_off(&self, edict: EdictNumber, motion: &Motion) -> Vec<Move> {
        let entities = self.world.entities();
        let thing = entities.iter().find(|entity| entity.number == edict);
        let shape = thing.and_then(|thing| {
            let model = thing.model.strip_prefix('*')?.parse::<usize>().ok()?;
            Some((model, thing.origin, self.areas.model(model)?))
        });
        let Some((model, origin, shape)) = shape else {
            return Vec::new();
        };
        let now = self
            .rests
            .seen(self.areas, shape, edict.index(), model, origin);
        let ground = Ground::new(self.areas, vec![&now]);
        let mut found = Proposed::default();
        ground.leaves(&now, motion, &mut found);
        let mut ways = found.into_moves();
        ways.sort_by(|a, b| a.across().total_cmp(&b.across()));
        ways
    }

    /// Whether `place` may be there again: its thing was seen to come to it (NAV-5.5).
    pub(crate) fn may_come(&self, place: PlaceId) -> bool {
        self.rests
            .of(place)
            .is_none_or(|rest| rest.comes == Comes::Back)
    }

    /// The things that stop a player at `at`: those that its box is against, by their edicts (NAV-6.13).
    pub(crate) fn stop(&self, at: Vec3) -> Vec<usize> {
        let is_against = |n| {
            let low = vector(self.world, self.progs, n, "absmin")?;
            let high = vector(self.world, self.progs, n, "absmax")?;
            let [x, y, _] = (at.max(low).min(high) - at).get().map(f32::abs);
            let is_level = low.z() < at.z() + HEAD && high.z() > at.z() - FEET;
            Some(x < AGAINST && y < AGAINST && is_level)
        };
        let things = self.rests.things.iter().copied();
        things.filter(|&n| is_against(n) == Some(true)).collect()
    }

    /// The box of the thing `edict` where it stands, `None` while it moves.
    pub(crate) fn stands(&self, edict: EdictNumber) -> Option<Bounds> {
        let moves = is_moving(self.world, self.progs, edict.index());
        (!moves).then(|| self.bounds_of(edict)).flatten()
    }

    /// The box of the thing `edict` where it is now.
    pub(crate) fn bounds_of(&self, edict: EdictNumber) -> Option<Bounds> {
        let edict = edict.index();
        let low = vector(self.world, self.progs, edict, "absmin")?;
        let high = vector(self.world, self.progs, edict, "absmax")?;
        Some(Bounds::new(low + ABS_GROWN, high - ABS_GROWN))
    }

    /// The things of the level that move now, by their edicts.
    pub(crate) fn moving(&self) -> impl Iterator<Item = usize> {
        let things = self.rests.things.iter().copied();
        things.filter(|&n| is_moving(self.world, self.progs, n))
    }

    /// Whether a thing moves so near `at` that it may be about to let a player by (NAV-5.6).
    pub(crate) fn moves_beside(&self, at: Vec3) -> bool {
        let is_beside = |n| {
            let low = vector(self.world, self.progs, n, "absmin")?;
            let high = vector(self.world, self.progs, n, "absmax")?;
            let nearest = at.max(low).min(high);
            Some((nearest - at).length() < BESIDE)
        };
        self.rests
            .things
            .iter()
            .any(|&n| is_moving(self.world, self.progs, n) && is_beside(n) == Some(true))
    }
}
