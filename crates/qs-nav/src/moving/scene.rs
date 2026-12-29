// SPDX-License-Identifier: GPL-3.0-or-later

//! The game at one moment, with what a player knows of the moving entities in it (NAV-5.3).
//!
//! Implements NAV-4.19, NAV-4.25 and NAV-5.3 to NAV-5.8.

use qc_progs::Progs;
use qs_sim::{Body, EdictNumber, STEP_HEIGHT, World};
use qs_units::{Bounds, DVec3, Vec3};

use crate::areas::water::Harm;
use crate::areas::{Areas, BrushModel, EDGE_TOLERANCE, Location, PlaceId, goes_through};
use crate::moving::edicts::Edicts;
use crate::moving::ground::{Ground, TOUCH_ABOVE};
use crate::moving::rests::{Crusher, MovingEntities, Rest, RestHistory, time_to_leave};
use crate::moving::vitals::Vitals;

/// A player explores a level in squares with sides of this many units.
pub(crate) const EXPLORE_CELL_SIZE: f32 = 64.0;
/// An entity touches a player when it is within this distance of the player's origin across, below
/// and above. Across, this is half the player's box and a little more. Below, it leaves out a step,
/// which stops no one.
const CONTACT_DISTANCE: f32 = 18.0;
const CONTACT_BELOW: f32 = 6.0;
const CONTACT_ABOVE: f32 = 32.0;
/// The path of a moving entity is looked at in points this far apart, in units.
pub(crate) const PATH_POINT_SPACING: f32 = 16.0;
/// The most points of one path that are looked at.
const MAX_PATH_POINTS: usize = 256;
/// A moving entity nearer than this to a player may be about to let the player by, in units.
const NEARBY_DISTANCE: f32 = 64.0;
/// Someone within this distance across may be what has stopped a player. The player goes a little
/// to the side and back, so the distance is more than their two boxes.
const ACTOR_DISTANCE: f32 = 32.0;

/// How an entity stopped a player's move (NAV-6.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Obstruction {
    /// The entity was in the way.
    InTheWay,
    /// The move leads on to the entity, at this place, and the entity was not there.
    Away(PlaceId),
}

/// An entity that is at rest somewhere else than at first (NAV-4.21).
pub(crate) struct Displaced<'a> {
    entity: EdictNumber,
    pub(crate) bounds: Bounds,
    shape: &'a BrushModel,
    origin: Vec3,
}

/// The game as it is at one moment, with what a player knows of the level (NAV-5.3).
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The areas of the level.
    pub areas: &'a Areas,
    /// The moving entities that the player knows of.
    pub entities: &'a MovingEntities,
    /// The game.
    pub world: &'a World,
    /// The game's progs.
    pub progs: &'a Progs<'a>,
}

impl<'a> Scene<'a> {
    /// The fields of the game's edicts.
    pub(crate) const fn edicts(&self) -> Edicts<'a> {
        Edicts::of(self.world, self.progs)
    }

    /// The place of a player whose origin is at `point` now: on an entity that is at one of its
    /// rests, or on the world (NAV-5.3).
    #[must_use]
    pub fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self
            .entities
            .rests
            .iter()
            .filter(|rest| rest.is_near(at, EDGE_TOLERANCE) && rest.is_occupied(self.edicts()))
            .collect();
        let place = Ground::new(self.areas, near).place_at(point);
        place.or_else(|| self.departing_place_at(point))
    }

    /// The place of a player on an entity that has only just left its rest, as a button does that
    /// sinks when a player stands on it (NAV-5.14).
    fn departing_place_at(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        let near = self
            .entities
            .rests
            .iter()
            .filter(|rest| rest.is_near(at, EDGE_TOLERANCE));
        near.filter_map(|rest| {
            let gone = self.edicts().vector(rest.entity, "origin")? - rest.origin;
            let velocity = self.edicts().vector(rest.entity, "velocity")?;
            let has_just_left = gone.length() <= STEP_HEIGHT && velocity.dot(gone) > 0.0;
            let ground = Ground::new(self.areas, vec![rest]);
            let place = ground.place_at(point - gone).filter(|_| has_just_left)?;
            rest.places().any(|(id, _)| id == place).then_some(place)
        })
        .next()
    }

    /// The place of a player whose origin is at `point`. When there is none, the place the player
    /// would be at if one of the entities were at one of its rests, as over a lift that is away
    /// (NAV-6.19).
    pub(crate) fn place_at_any_rest(&self, point: Vec3) -> Option<PlaceId> {
        let at = DVec3::from(point);
        self.place_at(point).or_else(|| {
            let near = self
                .entities
                .rests
                .iter()
                .filter(|rest| rest.is_near(at, EDGE_TOLERANCE));
            near.map(|rest| Ground::new(self.areas, vec![rest]))
                .find_map(|ground| ground.place_at(point))
        })
    }

    /// Whether a moving entity passes through a player at `at` on its way from one rest to another
    /// (NAV-6.18). The entity that the player stands on does not count.
    pub(crate) fn is_in_entity_path(&self, at: Vec3) -> bool {
        self.is_in_path_of(at, |_| true, |_, _, _| true)
    }

    /// Whether a moving entity that passes through a player at `at` would kill one with `vitals`
    /// before the player can get out of its way (NAV-4.16). id's doors hurt what is in their way by
    /// their `dmg`.
    pub(crate) fn is_in_deadly_path(&self, at: Vec3, vitals: Vitals) -> bool {
        self.is_in_path_of(
            at,
            |rest| rest.is_deadly(vitals),
            // Where the entity is at its rest no player is in its way. One that rises lifts the
            // player.
            |rest, shape, gone| {
                let out = shape.distance_out(at - rest.origin - gone);
                gone.z() <= 0.0 && !gone.is_zero() && !rest.leaves_time(out, gone.length())
            },
        ) || self.is_about_to_be_crushed(at, vitals)
    }

    /// Whether an entity that moves now is about to crush a player with `vitals` at `at`
    /// (NAV-4.19). One that rises lifts the player, and does not count.
    pub(crate) fn is_about_to_be_crushed(&self, at: Vec3, vitals: Vitals) -> bool {
        self.is_in_way_of_crusher(at, vitals, |_, _| true)
    }

    /// Whether a player with `vitals` at `at` has to get out of the way of an entity that moves now, or
    /// be crushed. Under one that comes straight down it may stay while there is time to leave
    /// (NAV-4.30).
    pub(crate) fn has_to_leave(&self, at: Vec3, vitals: Vitals) -> bool {
        self.is_in_way_of_crusher(at, vitals, |crusher, gone| {
            let edicts = self.edicts();
            let origin = edicts.vector(crusher.entity, "origin");
            let velocity = edicts.vector(crusher.entity, "velocity");
            let (Some(origin), Some(velocity)) = (origin, velocity) else {
                return true;
            };
            let comes_down = velocity.with_z(0.0).is_zero();
            let shape = self.areas.model(crusher.model).filter(|_| comes_down);
            shape.is_none_or(|shape| {
                let out = shape.distance_out(at - origin - gone);
                // It comes to the player somewhere between the point before and this one.
                let clear = (gone.length() - PATH_POINT_SPACING).max(0.0);
                clear / velocity.length() <= time_to_leave(out)
            })
        })
    }

    /// Whether an entity that moves now comes to a player with `vitals` at `at`, and would kill it.
    /// `counts` is asked with the entity and how far it goes before that.
    fn is_in_way_of_crusher(
        &self,
        at: Vec3,
        vitals: Vitals,
        counts: impl Fn(&Crusher, Vec3) -> bool,
    ) -> bool {
        let gone_before = |crusher: &Crusher| {
            let way = self.edicts().remaining_way(crusher.entity)?;
            let origin = self.edicts().vector(crusher.entity, "origin")?;
            let shape = self.areas.model(crusher.model).filter(|_| way.z() <= 0.0)?;
            points_along(way).find(|&gone| self.areas.is_in(shape, origin + gone, at))
        };
        let crushers = self.entities.crushers.iter();
        let mut deadly = crushers.filter(|crusher| crusher.kills(vitals));
        deadly.any(|crusher| {
            gone_before(crusher).is_some_and(|gone| counts(crusher, gone))
                && self
                    .place_at(at)
                    .and_then(|place| self.entities.entity_of(place))
                    != Some(crusher.entity)
        })
    }

    /// Whether an entity that moves now, and would kill a player with `vitals`, stands between `from`
    /// and `at` (NAV-4.19).
    pub(crate) fn is_behind_crusher(&self, from: Vec3, at: Vec3, vitals: Vitals) -> bool {
        let crushers = self.entities.crushers.iter();
        let mut deadly = crushers.filter(|crusher| crusher.kills(vitals));
        // The bounds of an arch hold what is under it too, so the shape itself counts.
        let is_struck_by = |crusher: &Crusher| {
            let bounds = self.bounds_of(crusher.entity)?;
            let origin = self.edicts().vector(crusher.entity, "origin")?;
            let shape = self.areas.model(crusher.model)?;
            let is_struck = |point| self.areas.is_in(shape, origin, point);
            Some(goes_through(from, at, bounds) && runs_into(from, at, is_struck))
        };
        deadly.any(|crusher| is_struck_by(crusher) == Some(true))
    }

    /// Whether a player with `vitals` that runs straight from `from` to `to` comes into the way of a
    /// moving entity that would kill it (NAV-4.16). One that is in such a way already may go on.
    pub(crate) fn runs_into_deadly_path(&self, from: Vec3, to: Vec3, vitals: Vitals) -> bool {
        let run = Bounds::between(from, to);
        let mut rests = self.entities.rests.iter();
        if self.entities.crushers.is_empty()
            && !rests.any(|rest| rest.sweep.touches(run) && rest.is_deadly(vitals))
        {
            return false;
        }
        runs_into(from, to, |at| self.is_in_deadly_path(at, vitals))
    }

    /// Whether a player with `vitals` that runs straight from `from` to `to` comes before an entity
    /// that moves now and would crush it (NAV-4.19). The entity is past in a while.
    pub(crate) fn runs_before_crusher(&self, from: Vec3, to: Vec3, vitals: Vitals) -> bool {
        !self.entities.crushers.is_empty()
            && runs_into(from, to, |at| self.is_about_to_be_crushed(at, vitals))
    }

    /// Whether a moving entity for which `counts` is true comes to a player at `at`, on its way from
    /// one rest to another. `is_hit` is asked with the rest that it comes from, its model and how far
    /// it has gone from there.
    fn is_in_path_of(
        &self,
        at: Vec3,
        counts: impl Fn(&Rest) -> bool,
        is_hit: impl Fn(&Rest, &BrushModel, Vec3) -> bool,
    ) -> bool {
        let rests = self.entities.rests.iter();
        let counted = rests.filter(|rest| rest.sweep.holds(at) && counts(rest));
        if counted.clone().next().is_none() {
            return false;
        }
        let under = self
            .place_at(at)
            .and_then(|place| self.entities.entity_of(place));
        let shaped = counted
            .filter(|rest| Some(rest.entity) != under)
            .filter_map(|rest| Some((rest, self.areas.model(rest.model)?)));
        shaped.into_iter().any(|(rest, shape)| {
            let others = self.entities.rests.iter();
            let mut ways = others
                .filter(|other| other.entity == rest.entity)
                .map(|other| other.origin - rest.origin);
            ways.any(|way| {
                points_along(way)
                    .find(|&gone| self.areas.is_in(shape, rest.origin + gone, at))
                    .is_some_and(|gone| is_hit(rest, shape, gone))
            })
        })
    }

    /// The world with the entities added that are at one of their rests now.
    pub(crate) fn ground(&self) -> Ground<'_> {
        let rests = self.entities.rests.iter();
        let there = rests.filter(|rest| rest.is_occupied(self.edicts()));
        Ground::new(self.areas, there.collect())
    }

    /// The point in the middle of `place`. `None` for a place on an entity that is not there now.
    pub(crate) fn middle_of(&self, place: PlaceId) -> Option<Vec3> {
        if let Some(floor) = self.areas.floor(place) {
            return Some(floor.middle().to_f32());
        }
        let water = place.index().checked_sub(self.areas.floors().len())?;
        if let Some(&point) = self.areas.waters().get(water) {
            return Some(point);
        }
        let rest = self.entities.of(place)?;
        let stand = rest.stand_points().find(|stand| stand.place == place)?;
        rest.is_occupied(self.edicts()).then_some(stand.point)
    }

    /// What a liquid does to a player in the middle of `place` (NAV-4.7).
    pub(crate) fn harm(&self, place: PlaceId) -> Harm {
        let Some(rest) = self.entities.of(place) else {
            return self.areas.harm(place);
        };
        let stand = rest.stand_points().find(|stand| stand.place == place);
        stand.map_or(Harm::None, |stand| self.areas.harm_at(stand.point))
    }

    /// Whether `place` is there now. A place of the world always is. A place on an entity is there
    /// while the entity is at that rest.
    #[must_use]
    pub fn is_there(&self, place: PlaceId) -> bool {
        self.entities
            .of(place)
            .is_none_or(|rest| rest.is_occupied(self.edicts()))
    }

    /// Whether `place` is the world's, or its entity is at most `most` from that rest.
    pub(crate) fn is_near(&self, place: PlaceId, most: f32) -> bool {
        self.entities.of(place).is_none_or(|rest| {
            self.edicts()
                .vector(rest.entity, "origin")
                .is_some_and(|origin| (origin - rest.origin).length() <= most)
        })
    }

    /// Whether the entity of `place` moves now or will without help, as a door that is about to
    /// shut.
    pub(crate) fn starts_by_itself(&self, place: PlaceId) -> bool {
        self.entities
            .entity_of(place)
            .is_some_and(|entity| self.edicts().is_active(entity))
    }

    /// Whether the entity of `place` is above that rest and on its way down (NAV-5.13).
    pub(crate) fn is_descending_to(&self, place: PlaceId) -> bool {
        let vector = |rest: &Rest, name| self.edicts().vector(rest.entity, name);
        self.entities.of(place).is_some_and(|rest| {
            vector(rest, "velocity").is_some_and(|velocity| velocity.z() < 0.0)
                && vector(rest, "origin").is_some_and(|origin| origin.z() > rest.origin.z())
        })
    }

    /// Whether `place` may be there again, because its entity was seen to come back to it
    /// (NAV-5.5). A place of the world always may.
    pub(crate) fn may_return(&self, place: PlaceId) -> bool {
        self.entities
            .of(place)
            .is_none_or(|rest| rest.history == RestHistory::Returned)
    }

    /// The entities that touch the box of a player at `at` (NAV-6.13).
    pub(crate) fn entities_touching(&self, at: Vec3) -> Vec<EdictNumber> {
        // The entity under a player that stands does not stop the player. A player that swims may
        // be stopped by an entity below too.
        let under = if self.areas.swims(at) {
            TOUCH_ABOVE
        } else {
            CONTACT_BELOW
        };
        let is_against = |n| {
            let bounds = self.edicts().bounds(n)?;
            let (low, high) = (bounds.mins(), bounds.maxs());
            let [x, y, _] = (at.max(low).min(high) - at).get().map(f32::abs);
            let is_level = low.z() < at.z() + CONTACT_ABOVE && high.z() > at.z() - under;
            Some(x < CONTACT_DISTANCE && y < CONTACT_DISTANCE && is_level)
        };
        let entities = self.entities.edicts.iter().copied();
        entities.filter(|&n| is_against(n) == Some(true)).collect()
    }

    /// The box of the entity `edict`, `None` while the entity moves.
    pub(crate) fn bounds_at_rest(&self, edict: EdictNumber) -> Option<Bounds> {
        (!self.edicts().is_moving(edict))
            .then(|| self.bounds_of(edict))
            .flatten()
    }

    /// The box of the entity `edict` now, from its `mins` and `maxs`. `absmin` and `absmax` would
    /// not do: Hexen II's `SV_LinkEdict` makes those a cube round an entity that has an angle.
    pub(crate) fn bounds_of(&self, edict: EdictNumber) -> Option<Bounds> {
        let vector = |name| self.edicts().vector(edict, name);
        let origin = vector("origin")?;
        Some(Bounds::new(
            origin + vector("mins")?,
            origin + vector("maxs")?,
        ))
    }

    /// The entities that are at rest somewhere else than at first, as stairs that have risen
    /// (NAV-4.21, NAV-4.25).
    pub(crate) fn displaced_entities(&self) -> Vec<Displaced<'a>> {
        let rests = self.entities.rests.iter();
        rests
            .filter(|rest| {
                let is_first_rest = self.entities.initial_origin(rest.entity) == Some(rest.origin);
                !is_first_rest && rest.is_occupied(self.edicts())
            })
            .filter_map(|rest| {
                Some(Displaced {
                    entity: rest.entity,
                    bounds: self.bounds_of(rest.entity)?,
                    shape: self.areas.model(rest.model)?,
                    origin: rest.origin,
                })
            })
            .collect()
    }

    /// Whether a player that ends a move at `end` would be inside one of the entities `displaced`
    /// (NAV-4.25). One that is about to move by itself does not count, as a gate that
    /// opens again.
    pub(crate) fn ends_inside(&self, end: Location, displaced: &[Displaced<'_>]) -> bool {
        // A player's origin is at most this far from what its box is in.
        let most = Vec3::splat(CONTACT_ABOVE);
        displaced.iter().any(|there| {
            there.bounds.grown(most).holds(end.point)
                && self.areas.is_in(there.shape, there.origin, end.point)
                && self.entities.entity_of(end.place) != Some(there.entity)
                && !self.edicts().is_active(there.entity)
        })
    }

    /// The entities that move now.
    pub(crate) fn moving_entities(&self) -> impl Iterator<Item = EdictNumber> {
        let entities = self.entities.edicts.iter().copied();
        entities.filter(|&n| self.edicts().is_moving(n))
    }

    /// Where each entity is now.
    pub(crate) fn origins(&self) -> impl Iterator<Item = (EdictNumber, Vec3)> {
        let entities = self.entities.edicts.iter().copied();
        entities.filter_map(|n| Some((n, self.edicts().vector(n, "origin")?)))
    }

    /// Whether what stops a player at `at` will go away without help (NAV-4.14). It will when an
    /// entity moves near there, or when someone else who is alive is close by.
    pub(crate) fn is_temporary_obstruction(&self, at: Vec3) -> bool {
        self.has_motion_near(at) || self.has_someone_near(at, None)
    }

    /// Whether someone who is alive stands in the way close by `at`, other than the edict `except` and
    /// one that is right there (NAV-4.14, NAV-4.22).
    pub(crate) fn has_someone_near(&self, at: Vec3, except: Option<EdictNumber>) -> bool {
        let is_someone = |body: &Body| {
            let nearest = at.max(body.abs.mins()).min(body.abs.maxs());
            let away = nearest - at;
            let [x, y, _] = away.get().map(f32::abs);
            body.is_alive_in_the_way()
                && except.is_none_or(|edict| body.number != edict.index())
                && body.origin != at
                && x < ACTOR_DISTANCE
                && y < ACTOR_DISTANCE
                && away.length() < NEARBY_DISTANCE
        };
        self.world.bodies(self.progs).iter().any(is_someone)
    }

    /// Whether an entity moves so near to `at` that it may be about to let a player by (NAV-5.6).
    pub(crate) fn has_motion_near(&self, at: Vec3) -> bool {
        let is_beside = |n| {
            let bounds = self.edicts().bounds(n)?;
            let (low, high) = (bounds.mins(), bounds.maxs());
            let nearest = at.max(low).min(high);
            Some((nearest - at).length() < NEARBY_DISTANCE)
        };
        self.entities
            .edicts
            .iter()
            .any(|&n| self.edicts().is_moving(n) && is_beside(n) == Some(true))
    }

    /// Whether a player that goes from `from` to `at` comes over lava, or over a drop of more than
    /// `most` (NAV-2.7).
    pub(crate) fn is_over_a_drop(&self, from: Vec3, at: Vec3, most: f32) -> bool {
        self.ground().is_over_a_drop(from, at, most)
    }

    /// The entities that keep a player at `at` from a move to `to`, each with how it does so
    /// (NAV-6.13).
    pub(crate) fn obstructions(&self, at: Vec3, to: PlaceId) -> Vec<(EdictNumber, Obstruction)> {
        let away = self.entities.entity_of(to).filter(|_| !self.is_there(to));
        let rests = self
            .entities_touching(at)
            .into_iter()
            .filter(|&n| Some(n) != away);
        rests
            .map(|n| (n, Obstruction::InTheWay))
            .chain(away.map(|n| (n, Obstruction::Away(to))))
            .collect()
    }

    /// A point of `place` in each square that the place lies in, and its middle.
    pub(crate) fn points_over(&self, place: PlaceId) -> Vec<Vec3> {
        let middle = self.middle_of(place).into_iter();
        middle
            .chain(self.areas.points_over(place, EXPLORE_CELL_SIZE))
            .collect()
    }
}

/// Points along `way` from its start, [`PATH_POINT_SPACING`] apart. A `way` of 0 has one point.
pub(crate) fn points_along(way: Vec3) -> impl Iterator<Item = Vec3> {
    let step = way * (PATH_POINT_SPACING / way.length().max(PATH_POINT_SPACING));
    std::iter::successors(Some(Vec3::ZERO), move |&gone| {
        (!step.is_zero()).then(|| gone + step)
    })
    .take_while(move |gone| gone.length() <= way.length())
    .take(MAX_PATH_POINTS)
}

/// Whether a player that runs straight from `from` to `to` comes to a point for which `is_deadly` is
/// true. One that is at such a point already may go on.
fn runs_into(from: Vec3, to: Vec3, is_deadly: impl Fn(Vec3) -> bool) -> bool {
    let mut points = points_along(to - from).map(|gone| from + gone).chain([to]);
    !is_deadly(from) && points.any(is_deadly)
}
