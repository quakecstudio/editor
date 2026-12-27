// SPDX-License-Identifier: GPL-3.0-or-later

//! All the entities that a player has seen to use, and what it has to use them with (NAV-6.3 to
//! NAV-6.5, NAV-6.14).
//!
//! Implements NAV-6.3, NAV-6.5 and NAV-6.14.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::{Body, EdictNumber};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::explored::SightLine;
use crate::explore::known_entity::{Action, KnownEntity, UseState, WeaponRange};
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::ground::{Ground, TOUCH_MARGIN};
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::Reachability;

/// How far to the side of it a player's origin is with its box in it.
pub(crate) const TOUCH_DISTANCE: f32 = 15.0;
/// How far under an entity's box a player's origin is as it strikes it from beside it: the 64 units
/// that `W_FireAxe` reaches, less what the entity is off to the side, from 16 over the origin.
const MELEE_DEPTH: f32 = 60.0;
/// How far an entity is from where it was seen first when it has moved from there.
const MOVED_DISTANCE: f32 = 1.0;

/// What a player has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    /// The bits of `items`.
    pub(crate) items: u32,
    /// The bit of the weapon in hand.
    pub(crate) weapon: u32,
}

/// The entities that a player has seen to use.
#[derive(Clone, Debug, Default)]
pub(crate) struct KnownEntities {
    pub(crate) by_edict: BTreeMap<EdictNumber, KnownEntity>,
    pub(crate) weapon_range: WeaponRange,
    /// The entities that have carried the player.
    ridden: BTreeSet<EdictNumber>,
    /// What it had when it last looked: `None` until it looks in this life.
    held: Option<Held>,
    /// What the player was on its way to over a floor when the level killed it, until it begins
    /// again.
    killed_by: Option<EdictNumber>,
}

#[cfg(test)]
impl KnownEntities {
    /// A player that has seen `entities`, and nothing else.
    pub(crate) fn seen<const N: usize>(entities: [(EdictNumber, KnownEntity); N]) -> Self {
        Self {
            by_edict: BTreeMap::from(entities),
            ..Self::default()
        }
    }
}

impl KnownEntities {
    /// The places that a player may use the entities that `is_wanted` from.
    pub(crate) fn places_to_use(
        &self,
        is_wanted: impl Fn(&KnownEntity) -> bool,
    ) -> BTreeSet<PlaceId> {
        let entities = self.by_edict.values().filter(|entity| is_wanted(entity));
        entities
            .flat_map(|entity| entity.use_points(self.weapon_range).keys().copied())
            .collect()
    }

    /// Whether `entity` comes before all else that a player looks for: a door that it has the key
    /// of, or the key of a door that is still locked (NAV-6.14).
    pub(crate) fn has_priority(&self, entity: &KnownEntity) -> bool {
        let items = self.held.unwrap_or_default().items;
        match entity.action {
            Action::Push => entity.is_locked() && entity.keys & items != 0,
            Action::PickUp => {
                let is_for = |door: &KnownEntity| door.is_locked() && door.keys & entity.keys != 0;
                entity.keys & !items != 0 && self.by_edict.values().any(is_for)
            }
            Action::Exit
            | Action::StandOn
            | Action::Enter
            | Action::Shoot
            | Action::ExploreFloor => false,
        }
    }

    /// Whether the player's box is in that of the entity `edict`.
    pub(crate) fn is_touched(&self, edict: EdictNumber, me: &Player) -> bool {
        let entity = self.by_edict.get(&edict);
        entity.is_some_and(|entity| entity.is_within_reach(me.position, TOUCH_DISTANCE))
    }

    /// The player sets out to use the entity `edict`.
    pub(crate) fn note_use_started(&mut self, edict: EdictNumber) {
        if let Some(entity) = self.by_edict.get_mut(&edict) {
            entity.use_count = entity.use_count.saturating_add(1);
        }
    }

    /// Notes what the player goes into by the move `reach`.
    pub(crate) fn note_entered(&mut self, reach: &Reachability) {
        let mut entities = self.by_edict.values_mut();
        if let Some(entity) = entities.find(|entity| {
            entity.action == Action::Enter && entity.is_within_reach(reach.end, TOUCH_DISTANCE)
        }) {
            entity.is_entered = true;
        }
    }

    /// The player goes for its items again where they still are, as it has lost them. It leaves
    /// alone those that it can only take from a place that it was `trapped_in`, but for a key
    /// (NAV-6.12).
    pub(crate) fn note_death(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.held = None;
        for entity in self.by_edict.values_mut() {
            entity.braking_time = 0.0;
        }
        let is_away = |place| !trapped_in.contains(place);
        for item in self.by_edict.values_mut() {
            if item.action == Action::PickUp
                && (item.keys != 0 || item.touch_points.keys().any(is_away))
            {
                item.use_state = UseState::Untried;
            }
        }
        if let Some(entity) = self
            .killed_by
            .take()
            .and_then(|it| self.by_edict.get_mut(&it))
        {
            entity.use_state = match entity.use_state {
                UseState::Untried | UseState::Tried | UseState::Retry => UseState::Retry,
                // It comes after what is new already, and is gone to though it has moved.
                UseState::MovedSince => UseState::MovedSince,
            };
        }
    }

    /// The level killed the player on its way to `edict` over the floor that it was on: it goes for
    /// that again, but after all that is new (NAV-6.23).
    pub(crate) const fn note_killed_by(&mut self, edict: EdictNumber) {
        self.killed_by = Some(edict);
    }

    /// The player at `at` has what is `held` now (NAV-6.5, NAV-6.14); false when no item is new, or
    /// is so only by a change of weapon.
    pub(crate) fn note_items(&mut self, held: Held, at: Vec3) -> bool {
        // A key that others may need too stays where it lay, so only what the player has shows it.
        // What it begins with is nothing that it found.
        let had = self.held.replace(held).unwrap_or(held);
        let more = held.items & !had.items;
        if more == 0 {
            return false;
        }
        // id's `W_SetCurrentAmmo` keeps the kind of ammunition of the weapon in hand in `items` too.
        let mut is_found = held.weapon == had.weapon;
        for entity in self.by_edict.values_mut() {
            if entity.action == Action::PickUp && entity.is_within_reach(at, TOUCH_MARGIN) {
                entity.keys |= more;
                is_found = true;
            } else if entity.is_locked() && entity.keys & more != 0 {
                entity.use_state = UseState::Untried;
            }
        }
        is_found
    }

    /// The player is carried by `entity`, if by any.
    pub(crate) fn note_ridden(&mut self, entity: Option<EdictNumber>) {
        self.ridden.extend(entity);
    }

    /// Finds where the entities are used from on the entities that move, and that the player has
    /// seen a place on one to stand on (NAV-6.3). `seen` has the places that it has seen.
    pub(crate) fn note_points_on_rests(
        &mut self,
        level: &Level<'_>,
        entities: &MovingEntities,
        seen: &BTreeSet<PlaceId>,
    ) {
        let scene = level.scene(entities);
        for (&edict, entity) in &mut self.by_edict {
            if matches!(
                entity.action,
                Action::Exit | Action::Push | Action::PickUp | Action::Enter
            ) {
                entity.find_rest_touch_points(&level.map.areas, entities, edict);
            }
        }
        let dry = entities.places().filter_map(|(place, _)| {
            Some((entities.entity_of(place)?, place, scene.middle_of(place)?))
        });
        for (edict, place, middle) in dry.chain(entities.water_places()) {
            if !seen.contains(&place) {
                continue;
            }
            let Some(bounds) = level.edicts().bounds(edict) else {
                continue;
            };
            let is_ridden = self.ridden.contains(&edict);
            // A lift's number is its button's too when it is both; standing on it is another use.
            let entity = self.by_edict.entry(edict).or_insert_with(|| KnownEntity {
                use_state: if is_ridden {
                    UseState::Tried
                } else {
                    UseState::Untried
                },
                has_worked: is_ridden,
                ..KnownEntity::new(Action::StandOn, bounds)
            });
            if entity.action == Action::StandOn {
                entity.touch_points.insert(place, middle);
            }
        }
    }

    /// Looks at `body`, which may be something to use (NAV-6.3).
    pub(crate) fn note_seen(
        &mut self,
        body: &Body,
        scene: &Scene<'_>,
        me: Vec3,
        looking: &mut SightLine<'_>,
    ) {
        let edict = EdictNumber::new(body.number);
        let Some(what) = Action::of(body, scene) else {
            // What was taken is there no more, and its edict may be another entity's soon. What was
            // shot has done its work, until it takes damage again.
            if self.is_known_as(edict, Action::PickUp) {
                self.by_edict.remove(&edict);
            } else if self.is_known_as(edict, Action::Shoot)
                && let Some(entity) = self.by_edict.get_mut(&edict)
            {
                entity.touch_points.clear();
                entity.strike_points.clear();
                entity.use_state = UseState::Tried;
            }
            return;
        };
        // It may have been seen first where something else had moved it.
        let has_moved = |entity: &KnownEntity| match scene.entities.initial_origin(edict) {
            Some(start) => (body.origin - start).length() > MOVED_DISTANCE,
            None => (body.abs.mins() - entity.bounds.mins()).length() > MOVED_DISTANCE,
        };
        // An item that has fallen elsewhere is to be found again, unless the player has had a key
        // from it.
        if self.is_known_as(edict, Action::PickUp) {
            self.by_edict
                .retain(|&n, entity| n != edict || entity.keys != 0 || !has_moved(entity));
        }
        // What is shot at is shot from where it was seen.
        if let Some(entity) = self.by_edict.get_mut(&edict)
            && entity.action == what
        {
            entity.has_moved = has_moved(entity);
            if what != Action::Shoot {
                return;
            }
        }
        let middle = body.abs.mins().midpoint(body.abs.maxs());
        // The middle of a box around an altar is in the stone.
        let nearest = looking.origin.max(body.abs.mins()).min(body.abs.maxs());
        let sees = |at| looking.sees(at, Some(edict));
        if ![middle, nearest].into_iter().any(sees) {
            return;
        }
        if what == Action::Shoot {
            let Some(here) = scene.place_at(me) else {
                return;
            };
            let entity = self
                .by_edict
                .entry(edict)
                .or_insert_with(|| KnownEntity::new(what, body.abs));
            // A secret door is touched as it moves, and shot again once it is shut.
            if entity.action != what {
                entity.action = what;
                entity.touch_points.clear();
                entity.strike_points.clear();
            }
            if entity.strike_points.is_empty() {
                let ground = Ground::new(scene.areas, Vec::new());
                entity.strike_points = ground.touch_points(body.abs, MELEE_DEPTH);
            }
            entity.add_strike_point(here, me);
            return;
        }
        let mut entity = KnownEntity::new(what, body.abs);
        if let Some(before) = self.by_edict.get(&edict) {
            entity.use_state = before.use_state;
            entity.has_worked = before.has_worked;
            entity.keys = before.keys;
            entity.use_count = before.use_count;
            entity.last_used_time = before.last_used_time;
        }
        entity.has_moved = has_moved(&entity);
        entity.find_world_touch_points(scene.areas);
        self.by_edict.insert(edict, entity);
    }

    /// Whether the player knows the entity `edict` as one to use by `what`.
    fn is_known_as(&self, edict: EdictNumber, what: Action) -> bool {
        self.by_edict
            .get(&edict)
            .is_some_and(|entity| entity.action == what)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use qs_units::Bounds;

    use crate::explore::navigator::Goal;

    use super::*;

    // spec NAV-6.12: a player that has died goes for its items again, but not for one where it was
    // trapped unless that gave it a key
    #[test]
    fn a_player_leaves_alone_the_items_of_a_pit_it_was_trapped_in() {
        let [pit, hall] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let is_wanted_again = |from: &[PlaceId], keys| {
            let mut item = KnownEntity::new(Action::PickUp, Bounds::at(Vec3::ZERO));
            (item.use_state, item.has_worked) = (UseState::Tried, true);
            item.touch_points = from.iter().map(|&place| (place, Vec3::ZERO)).collect();
            item.keys = keys;
            let edict = EdictNumber::new(7);
            let mut known_entities = KnownEntities::seen([(edict, item)]);
            known_entities.note_death(&BTreeSet::from([pit]));
            known_entities.by_edict[&edict].use_state == UseState::Untried
        };
        assert!(is_wanted_again(&[hall], 0));
        assert!(is_wanted_again(&[pit, hall], 0));
        assert!(!is_wanted_again(&[pit], 0));
        assert!(is_wanted_again(&[pit], 1));
    }

    // spec NAV-6.5: a player that changes its weapon has no item more, though its `items` have the
    // bit of other ammunition; it has one when it takes a weapon, or is given something
    #[test]
    fn a_change_of_weapon_is_no_new_item() {
        // `IT_SHELLS`, `IT_NAILS` and `IT_KEY1`.
        let [shells, nails, key] = [256, 512, 131_072];
        let shotgun = Held {
            items: shells,
            weapon: 1,
        };
        let nailgun = Held {
            items: nails,
            weapon: 4,
        };
        let key = Held {
            items: shells | key,
            weapon: 1,
        };
        let far = Vec3::new(500.0, 0.0, 0.0);
        for (now, at, is_new) in [
            (shotgun, far, false),
            (nailgun, far, false),
            (nailgun, Vec3::ZERO, true),
            (key, far, true),
        ] {
            let item = KnownEntity::new(Action::PickUp, Bounds::at(Vec3::ZERO));
            let mut known_entities = KnownEntities::seen([(EdictNumber::new(7), item)]);
            assert!(!known_entities.note_items(shotgun, far));
            assert_eq!(known_entities.note_items(now, at), is_new, "{now:?} {at:?}");
        }
    }

    // spec NAV-6.23: the item that a player was on its way to when the level killed it comes after
    // what is new, until it has died of something else
    #[test]
    fn an_item_that_a_player_died_for_is_not_new() {
        let edict = EdictNumber::new(7);
        let mut item = KnownEntity::new(Action::PickUp, Bounds::at(Vec3::ZERO));
        item.touch_points = BTreeMap::from([(PlaceId::numbered(0).unwrap(), Vec3::ZERO)]);
        let mut known_entities = KnownEntities::seen([(edict, item)]);
        known_entities.note_killed_by(edict);
        for tried in [UseState::Retry, UseState::Untried] {
            known_entities.note_death(&BTreeSet::new());
            assert_eq!(known_entities.by_edict[&edict].use_state, tried);
        }
    }

    // spec NAV-6.17, NAV-6.23: a player that dies on its way to a door that it had pushed in vain,
    // and that has opened since, still goes to it
    #[test]
    fn a_door_that_a_player_died_for_and_that_has_opened_is_gone_to() {
        let edict = EdictNumber::new(7);
        let mut door = KnownEntity::new(Action::Push, Bounds::at(Vec3::ZERO));
        (door.use_state, door.has_moved) = (UseState::MovedSince, true);
        let mut known_entities = KnownEntities::seen([(edict, door)]);
        known_entities.note_killed_by(edict);
        known_entities.note_death(&BTreeSet::new());
        let door = &known_entities.by_edict[&edict];
        assert!(door.is_wanted(Goal::Exit) && !door.is_new());
    }
}
