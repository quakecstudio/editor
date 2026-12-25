// SPDX-License-Identifier: GPL-3.0-or-later

//! The game at one moment with what a player knows of the things that move in it (NAV-5.3).
//!
//! Implements NAV-5.3 to NAV-5.8.

use qc_progs::Progs;
use qs_sim::{Body, EdictNumber, Motion, STEP_HEIGHT, World};
use qs_units::{Bounds, DVec3, Vec3};

use crate::areas::{Areas, EDGE, PlaceId};
use crate::edicts::Edicts;
use crate::failures::Hindrance;
use crate::ground::{Ground, OVER_BOX};
use crate::memory::SQUARE;
use crate::moves::{Lands, Move, Proposed, Travel};
use crate::stops::{Comes, MovingThings, Stop};
use crate::water::Harm;

/// How far across from a player's origin what its box is against is, and a little more, and how far
/// that box goes under its origin, with a step that stops no one, and over it.
const AGAINST: f32 = 18.0;
const FEET: f32 = 6.0;
const HEAD: f32 = 32.0;
/// How far apart, in units, the points of a thing's way are where a player may get on it.
pub(crate) const ON_WAY: f32 = 16.0;
/// The most points of one way that are looked at.
const MOST_ON_WAY: usize = 256;
/// How near a player, in units, a thing that moves may be about to let it by.
const BESIDE: f32 = 64.0;
/// How far off, across, someone may be that has stopped a player: it goes a little to the side and
/// back.
const OFF_SOMEONE: f32 = 32.0;
/// How far a player at no place looks for one, and the most points that it tries in turn.
const BACK: f32 = 256.0;
const WAYS_BACK: usize = 64;

/// The game as it is at one moment, with what a player knows of the level (NAV-5.3).
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The level's areas.
    pub areas: &'a Areas,
    /// The things in it that move.
    pub things: &'a MovingThings,
    /// The game.
    pub world: &'a World,
    /// Its progs.
    pub progs: &'a Progs<'a>,
}

impl<'a> Scene<'a> {
    /// The fields of the game's edicts.
    pub(crate) const fn edicts(&self) -> Edicts<'a> {
        Edicts::of(self.world, self.progs)
    }

    /// The place that a player whose origin is at `point` is at now: on the top of a thing at one
    /// of its rests, or of the world (NAV-5.3).
    #[must_use]
    pub fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self
            .things
            .stops
            .iter()
            .filter(|stop| stop.is_by(at, EDGE) && stop.is_there(self.edicts()))
            .collect();
        let place = Ground::new(self.areas, near).place_at(point);
        place.or_else(|| self.place_just_left(point))
    }

    /// The place that a player at `point` is at on a thing that has only just set off from there,
    /// as a button does that sinks when it is stood on (NAV-5.14).
    fn place_just_left(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self.things.stops.iter().filter(|stop| stop.is_by(at, EDGE));
        near.filter_map(|stop| {
            let gone = self.edicts().vector(stop.edict, "origin")? - stop.origin;
            let velocity = self.edicts().vector(stop.edict, "velocity")?;
            let has_just_left = gone.length() <= STEP_HEIGHT && velocity.dot(gone) > 0.0;
            let ground = Ground::new(self.areas, vec![stop]);
            let place = ground.place_at(point - gone).filter(|_| has_just_left)?;
            stop.places().any(|(id, _)| id == place).then_some(place)
        })
        .next()
    }

    /// The place that a player whose origin is at `point` is at now, or would be at with one of the
    /// things at another of its rests, as over a lift that is away (NAV-6.19).
    pub(crate) fn place_ever_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        self.place_at(point).or_else(|| {
            let near = self.things.stops.iter().filter(|stop| stop.is_by(at, EDGE));
            near.map(|stop| Ground::new(self.areas, vec![stop]))
                .find_map(|ground| ground.place_at(point))
        })
    }

    /// Whether a thing goes through where a player at `at` stands, on its way from one of its rests
    /// to another; the thing that the player stands on does not (NAV-6.18).
    pub(crate) fn is_in_the_way_of_a_thing(&self, at: Vec3) -> bool {
        let under = self.place_at(at).and_then(|place| self.things.thing(place));
        let stops = self.things.stops.iter();
        let shaped = stops
            .filter(|stop| Some(stop.edict) != under)
            .filter_map(|stop| Some((stop, self.areas.model(stop.model)?)));
        shaped.into_iter().any(|(stop, shape)| {
            let others = self.things.stops.iter();
            let mut ways = others
                .filter(|other| other.edict == stop.edict)
                .map(|other| other.origin - stop.origin);
            ways.any(|way| {
                let step = way * (ON_WAY / way.length().max(ON_WAY));
                std::iter::successors(Some(Vec3::ZERO), |&gone| Some(gone + step))
                    .take_while(|gone| gone.length() <= way.length())
                    .take(MOST_ON_WAY)
                    .any(|gone| self.areas.is_in(shape, stop.origin + gone, at))
            })
        })
    }

    /// The level with the things in it that are at one of their rests now.
    pub(crate) fn ground(&self) -> Ground<'_> {
        let stops = self.things.stops.iter();
        let there = stops.filter(|stop| stop.is_there(self.edicts()));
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
        let stop = self.things.of(place)?;
        let (_, at) = stop.stands().find(|(id, _)| *id == place)?;
        stop.is_there(self.edicts()).then_some(at)
    }

    /// What a player that stands at the middle of `place` stands in, on a thing or on the world
    /// (NAV-4.7).
    pub(crate) fn harm(&self, place: PlaceId) -> Harm {
        let Some(stop) = self.things.of(place) else {
            return self.areas.harm(place);
        };
        let stand = stop.stands().find(|(id, _)| *id == place);
        stand.map_or(Harm::None, |(_, at)| self.areas.harm_at(at))
    }

    /// Whether `place` can be stood on now: it is the world's, or its thing is there.
    #[must_use]
    pub fn is_there(&self, place: PlaceId) -> bool {
        self.things
            .of(place)
            .is_none_or(|stop| stop.is_there(self.edicts()))
    }

    /// Whether `place` can be stood on, or its thing is no more than `most` from where that is.
    pub(crate) fn is_near(&self, place: PlaceId, most: f32) -> bool {
        self.things.of(place).is_none_or(|stop| {
            self.edicts()
                .vector(stop.edict, "origin")
                .is_some_and(|origin| (origin - stop.origin).length() <= most)
        })
    }

    /// Whether the thing of `place` moves now, or the game is to have it think, as a door that is
    /// to shut.
    pub(crate) fn sets_off_by_itself(&self, place: PlaceId) -> bool {
        self.things.thing(place).is_some_and(|thing| {
            let thinks = self.edicts().float(thing, "nextthink");
            self.edicts().is_moving(thing) || thinks.is_some_and(|due| due > 0.0)
        })
    }

    /// Whether the thing of `place` is on its way down to it now (NAV-5.13).
    pub(crate) fn goes_down_to(&self, place: PlaceId) -> bool {
        let vector = |stop: &Stop, name| self.edicts().vector(stop.edict, name);
        self.things.of(place).is_some_and(|stop| {
            vector(stop, "velocity").is_some_and(|velocity| velocity.z() < 0.0)
                && vector(stop, "origin").is_some_and(|origin| origin.z() > stop.origin.z())
        })
    }

    /// The moves off the thing `edict` from where it is now, though it moves, to the world, the
    /// shortest first (NAV-5.8). They start from a place that is no other's.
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
        let now = self.things.seen(self.areas, shape, edict, model, origin);
        let ground = Ground::new(self.areas, vec![&now]);
        let mut found = Proposed::default();
        ground.leaves(&now, motion, &mut found);
        let mut ways = found.into_moves();
        ways.sort_by(|a, b| a.across().total_cmp(&b.across()));
        ways
    }

    /// Whether `place` may be there again: its thing was seen to come to it (NAV-5.5).
    pub(crate) fn may_come(&self, place: PlaceId) -> bool {
        self.things
            .of(place)
            .is_none_or(|stop| stop.comes == Comes::Back)
    }

    /// The things that stop a player at `at`: those that its box is against, by their edicts
    /// (NAV-6.13).
    pub(crate) fn against(&self, at: Vec3) -> Vec<EdictNumber> {
        // What one stands on stops no one, but one that swims goes down too.
        let under = if self.areas.swims(at) { OVER_BOX } else { FEET };
        let is_against = |n| {
            let bounds = self.edicts().bounds(n)?;
            let (low, high) = (bounds.mins(), bounds.maxs());
            let [x, y, _] = (at.max(low).min(high) - at).get().map(f32::abs);
            let is_level = low.z() < at.z() + HEAD && high.z() > at.z() - under;
            Some(x < AGAINST && y < AGAINST && is_level)
        };
        let things = self.things.edicts.iter().copied();
        things.filter(|&n| is_against(n) == Some(true)).collect()
    }

    /// The box of the thing `edict` where it stands, `None` while it moves.
    pub(crate) fn bounds_at_rest(&self, edict: EdictNumber) -> Option<Bounds> {
        (!self.edicts().is_moving(edict))
            .then(|| self.bounds_of(edict))
            .flatten()
    }

    /// The box of the thing `edict` where it is now: that of its model, as Hexen II's
    /// `SV_LinkEdict` makes `absmin` and `absmax` a cube round a thing that has an angle.
    pub(crate) fn bounds_of(&self, edict: EdictNumber) -> Option<Bounds> {
        let vector = |name| self.edicts().vector(edict, name);
        let origin = vector("origin")?;
        Some(Bounds::new(
            origin + vector("mins")?,
            origin + vector("maxs")?,
        ))
    }

    /// The boxes of the things that stand elsewhere than they did first, as stairs that have risen
    /// (NAV-4.2).
    pub(crate) fn moved_away(&self) -> Vec<Bounds> {
        let stops = self.things.stops.iter();
        stops
            .filter(|stop| {
                let is_first_rest = self.things.starts_at(stop.edict) == Some(stop.origin);
                !is_first_rest && stop.is_there(self.edicts())
            })
            .filter_map(|stop| self.bounds_of(stop.edict))
            .collect()
    }

    /// The things of the level that move now, by their edicts.
    pub(crate) fn moving(&self) -> impl Iterator<Item = EdictNumber> {
        let things = self.things.edicts.iter().copied();
        things.filter(|&n| self.edicts().is_moving(n))
    }

    /// Whether what stops a player at `at` goes away by itself: a thing moves there, or someone
    /// else that is alive is by it (NAV-4.14).
    pub(crate) fn passes_by(&self, at: Vec3) -> bool {
        let is_someone = |body: &Body| {
            let nearest = at.max(body.abs.mins()).min(body.abs.maxs());
            let away = nearest - at;
            let [x, y, _] = away.get().map(f32::abs);
            body.is_alive_in_the_way()
                && body.origin != at
                && x < OFF_SOMEONE
                && y < OFF_SOMEONE
                && away.length() < BESIDE
        };
        self.moves_beside(at) || self.world.bodies(self.progs).iter().any(is_someone)
    }

    /// Whether a thing moves so near `at` that it may be about to let a player by (NAV-5.6).
    pub(crate) fn moves_beside(&self, at: Vec3) -> bool {
        let is_beside = |n| {
            let bounds = self.edicts().bounds(n)?;
            let (low, high) = (bounds.mins(), bounds.maxs());
            let nearest = at.max(low).min(high);
            Some((nearest - at).length() < BESIDE)
        };
        self.things
            .edicts
            .iter()
            .any(|&n| self.edicts().is_moving(n) && is_beside(n) == Some(true))
    }

    /// Whether there is no floor within a step under a player at `at`, which is in the open.
    pub(crate) fn is_over_an_edge(&self, at: Vec3) -> bool {
        self.areas.at(at).is_some() && self.ground().floor_under(at, 2.0 * STEP_HEIGHT).is_none()
    }

    /// What keeps a player at `at` from a move to `to`, by their edicts (NAV-6.13).
    pub(crate) fn hindrances(&self, at: Vec3, to: PlaceId) -> Vec<(EdictNumber, Hindrance)> {
        let away = self.things.thing(to).filter(|_| !self.is_there(to));
        let stops = self.against(at).into_iter().filter(|&n| Some(n) != away);
        stops
            .map(|n| (n, Hindrance::InTheWay))
            .chain(away.map(|n| (n, Hindrance::Away(to))))
            .collect()
    }

    /// The move from `at`, which is at no place or at `here` that no move leads from, to the
    /// nearest point of another that a player may land on, leaving out the first `failed` of those
    /// and beginning again after the last (NAV-4.6).
    pub(crate) fn way_back(&self, at: Vec3, here: Option<PlaceId>, failed: usize) -> Option<Move> {
        let floors = self.areas.named_floors().chain(self.things.places());
        let mut points: Vec<(PlaceId, Vec3)> = floors
            .filter(|&(place, _)| self.is_there(place))
            .flat_map(|(place, floor)| {
                let points = floor.landings();
                points.into_iter().map(move |point| (place, point.to_f32()))
            })
            .chain(self.areas.named_waters())
            .filter(|&(place, point)| Some(place) != here && (point - at).length() < BACK)
            .collect();
        points.sort_by(|a, b| (a.1 - at).length().total_cmp(&(b.1 - at).length()));
        points.truncate(WAYS_BACK);
        let (to, end) = *points.get(failed)?;
        Some(Move {
            from: to,
            to,
            travel: if end.z() - at.z() > STEP_HEIGHT {
                Travel::Jump
            } else {
                Travel::Walk
            },
            start: at,
            end,
            edge: 0.0,
            lands: Lands::AtEnd,
        })
    }

    /// Points of `place` in each of the squares that it lies in, its middle among them.
    pub(crate) fn points_over(&self, place: PlaceId) -> Vec<Vec3> {
        let middle = self.middle_of(place).into_iter();
        middle
            .chain(self.areas.points_over(place, SQUARE))
            .collect()
    }
}
