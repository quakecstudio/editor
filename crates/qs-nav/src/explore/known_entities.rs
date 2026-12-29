// SPDX-License-Identifier: GPL-3.0-or-later

//! The entities that a player has seen and may use, and the items that it carries (NAV-6.3 to
//! NAV-6.5, NAV-6.14).
//!
//! Implements NAV-6.3, NAV-6.5, NAV-6.14, NAV-6.27, NAV-6.28 and NAV-6.32.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::{Body, EdictNumber};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::Goal;
use crate::explore::explored::SightLine;
use crate::explore::known_entity::{Action, KnownEntity, UseState, WeaponRange};
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::ground::{Ground, TOUCH_MARGIN};
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::Reachability;

/// The player's box is inside an entity's box when its origin is within this distance to the side.
const TOUCH_DISTANCE: f32 = 15.0;
/// Half a player's width. An entity that stops a player is no further than this from its origin to the
/// side.
const HALF_WIDTH: f32 = 16.0;
/// How far under an entity's box the origin of a player may be that strikes the entity from beside
/// it. `W_FireAxe` reaches 64 units from 16 over the origin, and some of that goes to the side.
const MELEE_DEPTH: f32 = 60.0;
/// An entity that is further than this from its first position has moved.
const MOVED_DISTANCE: f32 = 1.0;

/// The entities that a player has seen and may use, by their edicts.
#[derive(Clone, Debug, Default)]
pub(crate) struct KnownEntities {
    pub(crate) by_edict: BTreeMap<EdictNumber, KnownEntity>,
    pub(crate) weapon_range: WeaponRange,
    /// The moving entities that have carried the player.
    ridden: BTreeSet<EdictNumber>,
    /// The bits of `items` when the player last looked. `None` until it has looked in this life.
    items: Option<u32>,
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
    /// The places from which the player may use the entities for which `is_wanted` is true.
    pub(crate) fn places_to_use(
        &self,
        is_wanted: impl Fn(&KnownEntity) -> bool,
    ) -> BTreeSet<PlaceId> {
        let entities = self.by_edict.values().filter(|entity| is_wanted(entity));
        entities
            .flat_map(|entity| entity.use_points(self.weapon_range).keys().copied())
            .collect()
    }

    /// Whether a player with the goal `goal` wants to use `entity` now. A door that has said which key
    /// it wants stays shut to a player without that key (NAV-6.27).
    pub(crate) fn is_wanted(&self, entity: &KnownEntity, goal: Goal) -> bool {
        let lacks_key =
            entity.action == Action::Push && entity.keys & !self.items.unwrap_or(0) != 0;
        entity.is_wanted(goal) && !lacks_key
    }

    /// Whether `entity` comes before everything else that the player looks for (NAV-6.14). It does
    /// when it is a door that the player has the key of, or the key of a door that is still locked.
    pub(crate) fn has_priority(&self, entity: &KnownEntity) -> bool {
        let items = self.items.unwrap_or(0);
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

    /// Whether the player's box is inside the box of the entity `edict`.
    pub(crate) fn is_touched(&self, edict: EdictNumber, me: &Player) -> bool {
        let entity = self.by_edict.get(&edict);
        entity.is_some_and(|entity| entity.is_within_reach(me.position, TOUCH_DISTANCE))
    }

    /// Whether the entity `edict` may be what stops the player where it is.
    pub(crate) fn is_against(&self, edict: EdictNumber, me: &Player) -> bool {
        let entity = self.by_edict.get(&edict);
        entity.is_some_and(|entity| entity.is_within_reach(me.position, HALF_WIDTH))
    }

    /// Notes that the player sets out to use the entity `edict`.
    pub(crate) fn note_use_started(&mut self, edict: EdictNumber) {
        if let Some(entity) = self.by_edict.get_mut(&edict) {
            entity.use_count = entity.use_count.saturating_add(1);
        }
    }

    /// Notes that the player goes into the entity at the end of the move `reach`, if there is one.
    pub(crate) fn note_entered(&mut self, reach: &Reachability) {
        let mut entities = self.by_edict.values_mut();
        if let Some(entity) = entities.find(|entity| {
            entity.action == Action::Enter && entity.is_within_reach(reach.end, TOUCH_DISTANCE)
        }) {
            entity.is_entered = true;
        }
    }

    /// Has the player use each of `openers` once more. It leaves those alone that it can use only
    /// from places it was `trapped_in`.
    pub(crate) fn use_again(
        &mut self,
        openers: &BTreeSet<EdictNumber>,
        trapped_in: &BTreeSet<PlaceId>,
    ) {
        for (edict, entity) in &mut self.by_edict {
            let mut points = entity.touch_points.keys();
            let is_in_trap =
                !entity.touch_points.is_empty() && points.all(|place| trapped_in.contains(place));
            if openers.contains(edict) && !is_in_trap {
                entity.use_state = UseState::Untried;
            }
        }
    }

    /// Notes that the player has died and has lost its items, so it wants them again where they
    /// still are. It leaves those alone that it can take only from places it was `trapped_in`,
    /// except for keys (NAV-6.12).
    pub(crate) fn note_death(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.items = None;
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
    }

    /// Notes that the player at `at` carries `items` now (NAV-6.5, NAV-6.14). False when none of
    /// them is new.
    pub(crate) fn note_items(&mut self, items: u32, at: Vec3) -> bool {
        // In a game with several players a key stays where it lay when one has taken it. So the
        // key's own edict does not show that the player has it.
        let had = self.items.replace(items);
        // The items that a player begins its life with were not found anywhere.
        let more = items & !had.unwrap_or(items);
        if more == 0 {
            return false;
        }
        for entity in self.by_edict.values_mut() {
            if entity.action == Action::PickUp && entity.is_within_reach(at, TOUCH_MARGIN) {
                entity.keys |= more;
            } else if entity.is_locked() && entity.keys & more != 0 {
                entity.use_state = UseState::Untried;
            }
        }
        true
    }

    /// Notes that `entity` carries the player.
    pub(crate) fn note_ridden(&mut self, entity: Option<EdictNumber>) {
        self.ridden.extend(entity);
    }

    /// Finds the places on moving entities from which the player may use the entities that it
    /// knows. Each moving entity that the player has `seen` a place on also becomes one to stand on
    /// (NAV-6.3). Says whether one that the player stood on has come to a second rest, and so has
    /// worked (NAV-6.32).
    pub(crate) fn note_points_on_rests(
        &mut self,
        level: &Level<'_>,
        entities: &MovingEntities,
        seen: &BTreeSet<PlaceId>,
    ) -> bool {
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
            // A lift that is its own button is known by the same edict already. It keeps that use.
            let entity = self.by_edict.entry(edict).or_insert_with(|| KnownEntity {
                use_state: if is_ridden {
                    UseState::Tried
                } else {
                    UseState::Untried
                },
                has_worked: is_ridden && entities.has_moved_to_rest(edict),
                ..KnownEntity::new(Action::StandOn, bounds)
            });
            if entity.action == Action::StandOn {
                entity.touch_points.insert(place, middle);
            }
        }
        let mut any_worked = false;
        for (&edict, entity) in &mut self.by_edict {
            let is_ride = entity.action == Action::StandOn && entity.use_state == UseState::Tried;
            if is_ride && !entity.has_worked && entities.has_moved_to_rest(edict) {
                entity.has_worked = true;
                any_worked = true;
            }
        }
        any_worked
    }

    /// Looks at `body`, which may be an entity to use (NAV-6.3).
    pub(crate) fn note_seen(
        &mut self,
        body: &Body,
        scene: &Scene<'_>,
        me: Vec3,
        looking: &mut SightLine<'_>,
    ) {
        let edict = EdictNumber::new(body.number);
        let Some(what) = Action::of(body, scene) else {
            // An item that was taken is gone, and the game may give its edict to another entity
            // soon. A target that was shot has done its work, until it takes damage again.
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
        // Something may have moved the entity before the player first saw it.
        let has_moved = |entity: &KnownEntity| match scene.entities.initial_origin(edict) {
            Some(start) => (body.origin - start).length() > MOVED_DISTANCE,
            None => (body.abs.mins() - entity.bounds.mins()).length() > MOVED_DISTANCE,
        };
        // An item that has fallen elsewhere is found again there. The player keeps what it knows of
        // an item that it has had a key from.
        if self.is_known_as(edict, Action::PickUp) {
            self.by_edict
                .retain(|&n, entity| n != edict || entity.keys != 0 || !has_moved(entity));
        }
        // A player shoots at an entity from where it sees the entity, so each look may add a point.
        if let Some(entity) = self.by_edict.get_mut(&edict)
            && entity.action == what
        {
            entity.has_moved = has_moved(entity);
            // The player first saw the entity away from its first rest, and the entity is back there.
            // So the player must see it there before it knows where to use it from (NAV-6.28).
            let is_known_elsewhere = !entity.has_moved
                && (body.abs.mins() - entity.bounds.mins()).length() > MOVED_DISTANCE;
            if what != Action::Shoot {
                if !is_known_elsewhere {
                    return;
                }
                entity.touch_points.clear();
            }
        }
        let middle = body.abs.mins().midpoint(body.abs.maxs());
        // The middle of a box around an altar is inside the stone, so the nearest point is tried
        // too.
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
            // A secret door is touched while it moves, and shot at again once it is shut.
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

    use super::*;

    // spec NAV-6.36: a player whose level has begun again uses again what moved something, but not
    // from where it was trapped alone
    #[test]
    fn a_player_uses_its_buttons_again_when_the_level_begins_again() {
        let [pit, hall] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let edict = EdictNumber::new(7);
        let is_wanted_again = |from: &[PlaceId], openers: BTreeSet<EdictNumber>| {
            let mut button = KnownEntity::new(Action::Shoot, Bounds::at(Vec3::ZERO));
            (button.use_state, button.has_worked) = (UseState::Tried, true);
            button.touch_points = from.iter().map(|&place| (place, Vec3::ZERO)).collect();
            let mut known_entities = KnownEntities::seen([(edict, button)]);
            known_entities.use_again(&openers, &BTreeSet::from([pit]));
            known_entities.by_edict[&edict].use_state == UseState::Untried
        };
        let button = BTreeSet::from([edict]);
        assert!(is_wanted_again(&[hall], button.clone()));
        assert!(is_wanted_again(&[pit, hall], button.clone()));
        assert!(is_wanted_again(&[], button.clone()), "it was shot away");
        assert!(!is_wanted_again(&[pit], button));
        assert!(!is_wanted_again(&[hall], BTreeSet::new()));
    }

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
}
