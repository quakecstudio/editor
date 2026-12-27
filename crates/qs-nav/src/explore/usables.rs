// SPDX-License-Identifier: GPL-3.0-or-later

//! All the things that a player has seen to use, and what it has to use them with (NAV-6.3 to
//! NAV-6.5, NAV-6.14).
//!
//! Implements NAV-6.3, NAV-6.5 and NAV-6.14.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::{Body, EdictNumber};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::seen::Eye;
use crate::explore::usable::{Reach, Tried, Usable, Use};
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moves::Move;
use crate::moving::ground::{Ground, TOUCHES};
use crate::moving::rests::MovingThings;
use crate::moving::scene::Scene;

/// How far to the side of it a player's origin is with its box in it.
pub(crate) const TOUCHED: f32 = 15.0;
/// How far under a thing's box a player's origin is as it strikes it from beside it: the 64 units
/// that `W_FireAxe` reaches, less what the thing is off to the side, from 16 over the origin.
const STRIKES: f32 = 60.0;
/// How far a thing is from where it was seen first when it has moved from there.
const MOVED: f32 = 1.0;

/// The things that a player has seen to use.
#[derive(Clone, Debug, Default)]
pub(crate) struct Usables {
    pub(crate) by_edict: BTreeMap<EdictNumber, Usable>,
    pub(crate) reach: Reach,
    /// The things that have carried the player.
    ridden: BTreeSet<EdictNumber>,
    /// What it had when it last looked, the bits of `items`: `None` until it looks in this life.
    items: Option<u32>,
    /// What the player was on its way to over a floor when the level killed it, until it begins
    /// again.
    killed_by: Option<EdictNumber>,
}

#[cfg(test)]
impl Usables {
    /// A player that has seen `things`, and nothing else.
    pub(crate) fn seen<const N: usize>(things: [(EdictNumber, Usable); N]) -> Self {
        Self {
            by_edict: BTreeMap::from(things),
            ..Self::default()
        }
    }
}

impl Usables {
    /// The places that a player may use the things that `is_wanted` from.
    pub(crate) fn used_from(&self, is_wanted: impl Fn(&Usable) -> bool) -> BTreeSet<PlaceId> {
        let things = self.by_edict.values().filter(|thing| is_wanted(thing));
        things
            .flat_map(|thing| thing.from(self.reach).keys().copied())
            .collect()
    }

    /// Whether `thing` comes before all else that a player looks for: a door that it has the key
    /// of, or the key of a door that is still locked (NAV-6.14).
    pub(crate) fn comes_first(&self, thing: &Usable) -> bool {
        let items = self.items.unwrap_or(0);
        match thing.what {
            Use::Press => thing.is_locked() && thing.keys & items != 0,
            Use::Take => {
                let is_for = |door: &Usable| door.is_locked() && door.keys & thing.keys != 0;
                thing.keys & !items != 0 && self.by_edict.values().any(is_for)
            }
            Use::Exit | Use::Stand | Use::Enter | Use::Shoot | Use::Cover => false,
        }
    }

    /// Whether the player's box is in that of the thing `edict`.
    pub(crate) fn is_touched(&self, edict: EdictNumber, me: &Player) -> bool {
        let thing = self.by_edict.get(&edict);
        thing.is_some_and(|thing| thing.is_at(me.at, TOUCHED))
    }

    /// The player sets out to use the thing `edict`.
    pub(crate) fn note_set_out(&mut self, edict: EdictNumber) {
        if let Some(thing) = self.by_edict.get_mut(&edict) {
            thing.uses = thing.uses.saturating_add(1);
        }
    }

    /// Notes what the player goes into by the move `mv`.
    pub(crate) fn note_entered(&mut self, mv: &Move) {
        let mut things = self.by_edict.values_mut();
        if let Some(thing) =
            things.find(|thing| thing.what == Use::Enter && thing.is_at(mv.end, TOUCHED))
        {
            thing.is_entered = true;
        }
    }

    /// The player goes for its items again where they still are, as it has lost them. It leaves
    /// alone those that it can only take from a place that it was `trapped_in`, but for a key
    /// (NAV-6.12).
    pub(crate) fn note_death(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.items = None;
        for thing in self.by_edict.values_mut() {
            thing.braked = 0.0;
        }
        let is_away = |place| !trapped_in.contains(place);
        for item in self.by_edict.values_mut() {
            if item.what == Use::Take && (item.keys != 0 || item.from.keys().any(is_away)) {
                item.tried = Tried::No;
            }
        }
        if let Some(thing) = self
            .killed_by
            .take()
            .and_then(|it| self.by_edict.get_mut(&it))
        {
            thing.tried = Tried::Again;
        }
    }

    /// The level killed the player on its way to `edict` over the floor that it was on: it goes for
    /// that again, but after all that is new (NAV-6.23).
    pub(crate) const fn note_killed_by(&mut self, edict: EdictNumber) {
        self.killed_by = Some(edict);
    }

    /// The player at `at` has `items` now (NAV-6.5, NAV-6.14); false when none of them is new.
    pub(crate) fn note_items(&mut self, items: u32, at: Vec3) -> bool {
        // A key that others may need too stays where it lay, so only what the player has shows it.
        let had = self.items.replace(items);
        // What it begins with is nothing that it found.
        let more = items & !had.unwrap_or(items);
        if more == 0 {
            return false;
        }
        for thing in self.by_edict.values_mut() {
            if thing.what == Use::Take && thing.is_at(at, TOUCHES) {
                thing.keys |= more;
            } else if thing.is_locked() && thing.keys & more != 0 {
                thing.tried = Tried::No;
            }
        }
        true
    }

    /// The player is carried by `thing`, if by any.
    pub(crate) fn note_ridden(&mut self, thing: Option<EdictNumber>) {
        self.ridden.extend(thing);
    }

    /// Finds where the things are used from on the things that move, and that the player has seen a
    /// place on one to stand on (NAV-6.3). `seen` has the places that it has seen.
    pub(crate) fn note_places_on(
        &mut self,
        level: &Level<'_>,
        things: &MovingThings,
        seen: &BTreeSet<PlaceId>,
    ) {
        let scene = level.scene(things);
        for (&edict, thing) in &mut self.by_edict {
            if matches!(thing.what, Use::Exit | Use::Press | Use::Take | Use::Enter) {
                thing.touched_on(&level.map.areas, things, edict);
            }
        }
        let dry = things
            .places()
            .filter_map(|(place, _)| Some((things.thing(place)?, place, scene.middle_of(place)?)));
        for (edict, place, middle) in dry.chain(things.wet()) {
            if !seen.contains(&place) {
                continue;
            }
            let Some(bounds) = level.edicts().bounds(edict) else {
                continue;
            };
            let is_ridden = self.ridden.contains(&edict);
            // A lift's number is its button's too when it is both; standing on it is another use.
            let thing = self.by_edict.entry(edict).or_insert_with(|| Usable {
                tried: if is_ridden { Tried::Yes } else { Tried::No },
                has_worked: is_ridden,
                ..Usable::new(Use::Stand, bounds)
            });
            if thing.what == Use::Stand {
                thing.from.insert(place, middle);
            }
        }
    }

    /// Looks at `body`, which may be something to use (NAV-6.3).
    pub(crate) fn look_at(
        &mut self,
        body: &Body,
        scene: &Scene<'_>,
        me: Vec3,
        looking: &mut Eye<'_>,
    ) {
        let edict = EdictNumber::new(body.number);
        let Some(what) = Use::of(body, scene) else {
            // What was taken is there no more, and its edict may be another thing's soon. What was
            // shot has done its work, until it takes damage again.
            if self.is(edict, Use::Take) {
                self.by_edict.remove(&edict);
            } else if self.is(edict, Use::Shoot)
                && let Some(thing) = self.by_edict.get_mut(&edict)
            {
                thing.from.clear();
                thing.beside.clear();
                thing.tried = Tried::Yes;
            }
            return;
        };
        // It may have been seen first where something else had moved it.
        let has_moved = |thing: &Usable| match scene.things.starts_at(edict) {
            Some(start) => (body.origin - start).length() > MOVED,
            None => (body.abs.mins() - thing.bounds.mins()).length() > MOVED,
        };
        // An item that has fallen elsewhere is to be found again, unless the player has had a key
        // from it.
        if self.is(edict, Use::Take) {
            self.by_edict
                .retain(|&n, thing| n != edict || thing.keys != 0 || !has_moved(thing));
        }
        // What is shot at is shot from where it was seen.
        if let Some(thing) = self.by_edict.get_mut(&edict)
            && thing.what == what
        {
            thing.has_moved = has_moved(thing);
            if what != Use::Shoot {
                return;
            }
        }
        let middle = body.abs.mins().midpoint(body.abs.maxs());
        // The middle of a box around an altar is in the stone.
        let nearest = looking.eye.max(body.abs.mins()).min(body.abs.maxs());
        let sees = |at| looking.sees(at, Some(edict));
        if ![middle, nearest].into_iter().any(sees) {
            return;
        }
        if what == Use::Shoot {
            let Some(here) = scene.place_at(me) else {
                return;
            };
            let thing = self
                .by_edict
                .entry(edict)
                .or_insert_with(|| Usable::new(what, body.abs));
            // A secret door is touched as it moves, and shot again once it is shut.
            if thing.what != what {
                thing.what = what;
                thing.from.clear();
                thing.beside.clear();
            }
            if thing.beside.is_empty() {
                let ground = Ground::new(scene.areas, Vec::new());
                thing.beside = ground.touched_from(body.abs, STRIKES);
            }
            thing.see_from(here, me);
            return;
        }
        let mut thing = Usable::new(what, body.abs);
        if let Some(before) = self.by_edict.get(&edict) {
            thing.tried = before.tried;
            thing.has_worked = before.has_worked;
            thing.keys = before.keys;
            thing.uses = before.uses;
            thing.used = before.used;
        }
        thing.has_moved = has_moved(&thing);
        thing.touched_on_world(scene.areas);
        self.by_edict.insert(edict, thing);
    }

    /// Whether the player knows the thing `edict` as one to use by `what`.
    fn is(&self, edict: EdictNumber, what: Use) -> bool {
        self.by_edict
            .get(&edict)
            .is_some_and(|thing| thing.what == what)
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

    // spec NAV-6.12: a player that has died goes for its items again, but not for one where it was
    // trapped unless that gave it a key
    #[test]
    fn a_player_leaves_alone_the_items_of_a_pit_it_was_trapped_in() {
        let [pit, hall] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let is_wanted_again = |from: &[PlaceId], keys| {
            let mut item = Usable::new(Use::Take, Bounds::at(Vec3::ZERO));
            (item.tried, item.has_worked) = (Tried::Yes, true);
            item.from = from.iter().map(|&place| (place, Vec3::ZERO)).collect();
            item.keys = keys;
            let edict = EdictNumber::new(7);
            let mut usables = Usables::seen([(edict, item)]);
            usables.note_death(&BTreeSet::from([pit]));
            usables.by_edict[&edict].tried == Tried::No
        };
        assert!(is_wanted_again(&[hall], 0));
        assert!(is_wanted_again(&[pit, hall], 0));
        assert!(!is_wanted_again(&[pit], 0));
        assert!(is_wanted_again(&[pit], 1));
    }

    // spec NAV-6.23: the item that a player was on its way to when the level killed it comes after what
    // is new, until it has died of something else
    #[test]
    fn an_item_that_a_player_died_for_is_not_new() {
        let edict = EdictNumber::new(7);
        let mut item = Usable::new(Use::Take, Bounds::at(Vec3::ZERO));
        item.from = BTreeMap::from([(PlaceId::numbered(0).unwrap(), Vec3::ZERO)]);
        let mut usables = Usables::seen([(edict, item)]);
        usables.note_killed_by(edict);
        for tried in [Tried::Again, Tried::No] {
            usables.note_death(&BTreeSet::new());
            assert_eq!(usables.by_edict[&edict].tried, tried);
        }
    }
}
