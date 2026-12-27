// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player goes to next (NAV-6.2). It is the first of these that the player knows a way to:
//!
//! 1. its goal: the exit, or the place that it was sent to;
//! 2. what comes first: a key that a door wants, a door that it has the key of, and the top of a
//!    thing that it has raised (NAV-6.14);
//! 3. what is new: a place that it has not seen, or a thing that it has not tried;
//! 4. a place that it has seen and not been to;
//! 5. a thing that it means to try again, those that it has used least first (NAV-6.15);
//! 6. where it was when something opened that has shut since (NAV-6.13);
//! 7. a part of a floor where it has not been (NAV-6.6).
//!
//! It goes through 3 to 7 without what it has set out for lately, and then with that (NAV-6.22).
//! Before 6 it takes up what did nothing when it tried it, which needs no way anywhere (NAV-6.5).
//! When all that leads nowhere, a player that looks for the way out goes back to the foes that it left
//! (BOT-4.30), and then through the list once more with the places that trapped it before. One that
//! was sent to a place goes there through them (NAV-6.23).
//!
//! A new kind of thing to go for is a method of [`Search`], at its place in this list.
//!
//! Implements NAV-6.2, NAV-6.14, NAV-6.15, NAV-6.22 and NAV-6.23.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::causes::COMES_BACK;
use crate::explore::memory::Memory;
use crate::explore::navigator::{Goal, IntoTraps};
use crate::explore::usable::{Tried, Usable, Use};
use crate::moving::rests::Comes;
use crate::moving::scene::Scene;
use crate::route::planner::{Choice, Planner, Position, Risk};

/// What a player that looks for something to do leaves out (NAV-6.22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// What it has set out for lately.
    WhatItAvoids,
    Nothing,
}

/// A player's search for what to go to next from where it is.
#[derive(Clone, Copy)]
struct Search<'a> {
    memory: &'a Memory,
    planner: &'a Planner,
    scene: &'a Scene<'a>,
    here: Position,
    goal: Goal,
    into: IntoTraps,
    /// What it goes into on the way to what it looks for.
    risk: Risk,
    leaves: Leaves,
}

impl Memory {
    /// The first move of the way to `goal`, or else to what may show the way there (NAV-6.2).
    pub(crate) fn choose(
        &self,
        planner: &Planner,
        scene: &Scene<'_>,
        here: Position,
        (goal, into): (Goal, IntoTraps),
    ) -> Choice {
        let search = Search {
            memory: self,
            planner,
            scene,
            here,
            goal,
            into: IntoTraps::No,
            // It looks for a way to a place only where it can come back from.
            risk: match goal {
                Goal::Exit | Goal::Everywhere => Risk::NoReturn,
                Goal::Place(_) | Goal::Anywhere => Risk::Return,
            },
            leaves: Leaves::Nothing,
        };
        let but_what_it_avoids = Search {
            leaves: Leaves::WhatItAvoids,
            ..search
        };
        let into_traps = Search {
            into: IntoTraps::Yes,
            risk: Risk::Trap,
            ..search
        };
        let into_traps_but_what_it_avoids = Search {
            leaves: Leaves::WhatItAvoids,
            ..into_traps
        };
        search
            .goal_itself()
            .or_else(|| search.what_comes_first())
            .or_else(|| but_what_it_avoids.what_may_show_the_way())
            .or_else(|| search.what_may_show_the_way())
            .or_else(|| match goal {
                _ if into == IntoTraps::No => None,
                Goal::Exit | Goal::Everywhere => into_traps
                    .goal_itself()
                    .or_else(|| into_traps.what_comes_first())
                    .or_else(|| into_traps_but_what_it_avoids.what_may_show_the_way())
                    .or_else(|| into_traps.what_may_show_the_way()),
                Goal::Place(_) => into_traps.goal_itself(),
                Goal::Anywhere => None,
            })
            .unwrap_or(Choice::Nowhere)
    }

    /// What the player at `at` wants on its way to `goal` that it can use from `here`: an exit
    /// before anything else, then what comes first, then what is new, then what it has used least,
    /// then the nearest. What leads into a trap it wants after the rest (NAV-6.23).
    pub(crate) fn wanted_at(
        &self,
        planner: &Planner,
        here: PlaceId,
        at: Vec3,
        (goal, into): (Goal, IntoTraps),
    ) -> Option<(EdictNumber, &Usable)> {
        let usables = &self.usables;
        let far = |thing: &Usable| {
            let from = thing.from(usables.reach).get(&here);
            from.map_or(f32::INFINITY, |&from| (from - at).length())
        };
        usables
            .by_edict
            .iter()
            .filter(|(_, thing)| {
                thing.is_wanted(goal)
                    && thing.from(usables.reach).contains_key(&here)
                    && (into == IntoTraps::Yes || !thing.leads_into_a_trap(planner))
            })
            .min_by(|(_, a), (_, b)| {
                let rank = |thing: &Usable| {
                    let turn = if thing.is_new() { 0 } else { thing.uses };
                    (
                        thing.what != Use::Exit,
                        thing.leads_into_a_trap(planner),
                        !usables.comes_first(thing),
                        !thing.is_new(),
                        turn,
                    )
                };
                rank(a).cmp(&rank(b)).then(far(a).total_cmp(&far(b)))
            })
            .map(|(&edict, thing)| (edict, thing))
    }

    /// Whether a player on its way to `goal` walks over the parts of the floors where it has not
    /// been, once nothing else is left (NAV-6.6). One that waits for what has set off does not.
    pub(crate) fn covers_floors(&self, goal: Goal, now: f64) -> bool {
        match goal {
            _ if self.causes.back_to().is_some() => true,
            Goal::Exit | Goal::Everywhere => true,
            Goal::Place(_) => !self.causes.has_set_off_since(now - COMES_BACK),
            Goal::Anywhere => false,
        }
    }

    /// The tops of the things that the player has moved by what it used, where they stand now or
    /// come to but not where they were first, and not where it has stood already (NAV-6.14).
    fn tops_raised(&self, scene: &Scene<'_>) -> BTreeSet<PlaceId> {
        let now = scene.world.time();
        let rests = scene.things.rests.iter();
        rests
            .filter(|rest| {
                let is_first_rest = scene.things.starts_at(rest.edict) == Some(rest.origin);
                rest.comes == Comes::Back
                    && !is_first_rest
                    && self.causes.is_moved_by_use(rest.edict, now)
            })
            .flat_map(|rest| rest.places().map(|(place, _)| place))
            .filter(|&place| !self.seen.has_entered(place))
            .collect()
    }
}

impl Search<'_> {
    /// 1. The goal itself.
    fn goal_itself(&self) -> Option<Choice> {
        let ends = match self.goal {
            Goal::Exit => self
                .memory
                .usables
                .used_from(|thing| thing.what == Use::Exit && thing.tried != Tried::Yes),
            Goal::Place(to) => self.scene.place_ever_at(to).into_iter().collect(),
            Goal::Anywhere | Goal::Everywhere => BTreeSet::new(),
        };
        let is_end = |there: Position| {
            let is_kept_off = match self.goal {
                Goal::Place(to) => self.planner.is_kept_from(self.scene, there, to),
                Goal::Exit | Goal::Anywhere | Goal::Everywhere => false,
            };
            ends.contains(&there.place) && !is_kept_off
        };
        if is_end(self.here) {
            return Some(Choice::Here);
        }
        if ends.is_empty() {
            return None;
        }
        self.way_first(self.risk.max(Risk::NoReturn), is_end)
    }

    /// 2. What comes before all else that it looks for (NAV-6.14).
    fn what_comes_first(&self) -> Option<Choice> {
        let usables = &self.memory.usables;
        let first = usables.used_from(|thing| self.wants(thing) && usables.comes_first(thing));
        if first.contains(&self.here.place) {
            return Some(Choice::Here);
        }
        let raised = self.memory.tops_raised(self.scene);
        if first.is_empty() && raised.is_empty() {
            return None;
        }
        self.way_first(self.risk, |there| {
            first.contains(&there.place) || raised.contains(&there.place)
        })
    }

    /// 3 to 7. What may show the way to the goal, but what it leaves out. `None` when it knows
    /// nothing more of the kind, and [`Choice::Nowhere`] when it is to take up what did nothing.
    fn what_may_show_the_way(&self) -> Option<Choice> {
        let choice = self
            .what_is_new()
            .or_else(|| self.place_not_entered())
            .or_else(|| self.thing_to_try_again());
        if choice.is_some() {
            return choice;
        }
        let memory = self.memory;
        if memory
            .retries
            .has_any(&memory.usables, (self.goal, self.into), self.planner)
        {
            return Some(Choice::Nowhere);
        }
        if !memory.covers_floors(self.goal, self.now()) {
            return None;
        }
        self.where_it_opened().or_else(|| self.floor_not_covered())
    }

    /// 3. The nearest of the places that it has not seen and the things that it has not tried.
    fn what_is_new(&self) -> Option<Choice> {
        let usables = &self.memory.usables;
        let is_new = |thing: &Usable| self.wants(thing) && thing.is_new();
        if usables.used_from(is_new).contains(&self.here.place) {
            return Some(Choice::Here);
        }
        let new = usables.used_from(|thing| is_new(thing) && !self.leaves_out(thing));
        self.way_to(|place| !self.memory.seen.has(place) || new.contains(&place))
    }

    /// 4. A place of the world that it has seen and not been to.
    fn place_not_entered(&self) -> Option<Choice> {
        if !matches!(self.goal, Goal::Exit | Goal::Everywhere) {
            return None;
        }
        let seen = &self.memory.seen;
        self.way_to(|place| {
            seen.is_left(place)
                && !seen.has_entered(place)
                && self.scene.things.thing(place).is_none()
        })
    }

    /// 5. A thing that it means to try again. Each has its turn, however near another is
    ///    (NAV-6.15).
    fn thing_to_try_again(&self) -> Option<Choice> {
        let usables = &self.memory.usables;
        let is_again = |thing: &Usable| self.wants(thing) && !self.leaves_out(thing);
        let again = usables.by_edict.values().filter(|thing| is_again(thing));
        let turns: BTreeSet<u32> = again.map(|thing| thing.uses).collect();
        turns.into_iter().find_map(|uses| {
            let turn = usables.used_from(|thing| is_again(thing) && thing.uses == uses);
            if turn.contains(&self.here.place) {
                return Some(Choice::Here);
            }
            self.way_to(|place| turn.contains(&place))
        })
    }

    /// 6. Where it was when something opened that has shut in its way since (NAV-6.13).
    fn where_it_opened(&self) -> Option<Choice> {
        let (back, _) = self.memory.causes.back_to()?;
        if back == self.here.place {
            return Some(Choice::Here);
        }
        self.way_to(|place| place == back)
    }

    /// 7. A part of a floor where it has not been, of the one that it is on before another's
    ///    (NAV-6.6).
    fn floor_not_covered(&self) -> Option<Choice> {
        let seen = &self.memory.seen;
        if seen.is_left(self.here.place) {
            return Some(Choice::Here);
        }
        self.way_to(|place| seen.is_left(place))
    }

    fn now(&self) -> f64 {
        self.scene.world.time()
    }

    /// Whether it goes to `thing` on its way to its goal, and not into a trap by it (NAV-6.23).
    fn wants(&self, thing: &Usable) -> bool {
        thing.is_wanted(self.goal)
            && (self.into == IntoTraps::Yes || !thing.leads_into_a_trap(self.planner))
    }

    /// Whether it leaves `thing` alone, as it does with what it has set out for lately.
    fn leaves_out(&self, thing: &Usable) -> bool {
        let avoids = |place| self.planner.goals.avoids(place, self.now());
        self.leaves == Leaves::WhatItAvoids
            && thing.is_left_alone(self.memory.usables.reach, avoids)
    }

    /// The way to a place that `is_wanted` and that it does not leave out.
    fn way_to(&self, is_wanted: impl Fn(PlaceId) -> bool) -> Option<Choice> {
        let is_goal = |there: Position| {
            is_wanted(there.place)
                && (self.leaves == Leaves::Nothing
                    || !self.planner.goals.avoids(there.place, self.now()))
        };
        self.planner
            .route(self.scene, self.here, self.risk, is_goal, |place| {
                self.memory.seen.has(place)
            })
            .map(Choice::Go)
    }

    /// The way to a place that `is_wanted` before all that it has set out for.
    fn way_first(&self, risk: Risk, is_wanted: impl Fn(Position) -> bool) -> Option<Choice> {
        self.planner
            .route(self.scene, self.here, risk, is_wanted, |place| {
                self.memory.seen.has(place)
            })
            .map(|route| Choice::Go(route.to_first()))
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use std::collections::BTreeMap;

    use qs_units::Bounds;

    use super::*;
    use crate::explore::usables::Usables;

    // spec NAV-6.15: of the things to use from one place the player takes what is new first, then
    // what it has used least, though what it has used more often is nearer
    #[test]
    fn things_to_use_again_take_turns() {
        let here = PlaceId::numbered(0).unwrap();
        let used = |tried, uses, far| {
            let mut thing = Usable::new(Use::Press, Bounds::at(Vec3::ZERO));
            (thing.tried, thing.uses) = (tried, uses);
            thing.from = BTreeMap::from([(here, Vec3::new(far, 0.0, 0.0))]);
            thing
        };
        let [near, further, new] = [1, 2, 3].map(EdictNumber::new);
        let mut memory = Memory::default();
        memory.usables = Usables::seen([
            (near, used(Tried::Again, 2, 10.0)),
            (further, used(Tried::Again, 1, 20.0)),
            (new, used(Tried::No, 3, 30.0)),
        ]);
        let planner = Planner::new(std::sync::Arc::from([]));
        let mut next = || {
            let going = (Goal::Exit, IntoTraps::No);
            let (edict, _) = memory.wanted_at(&planner, here, Vec3::ZERO, going).unwrap();
            memory.usables.note_set_out(edict);
            memory.usables.by_edict.get_mut(&edict).unwrap().tried = Tried::Again;
            edict
        };
        assert_eq!([next(), next(), next()], [new, further, near]);
    }
}
