// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player with nothing new to do tries again, and when it has tried for long enough
//! (NAV-6.5, NAV-6.7).
//!
//! Implements NAV-6.5 and NAV-6.7.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::explore::navigator::{Goal, IntoTraps};
use crate::explore::usable::{Tried, Usable, Use};
use crate::explore::usables::Usables;
use crate::motion::level::Level;
use crate::moving::scene::SQUARE;
use crate::route::journey::Journey;
use crate::route::planner::Planner;

/// How long a player goes on trying what it has tried when it learns nothing by that, in seconds.
const AT_A_LOSS: f64 = 120.0;
/// How long it does so on a floor that is no more than the spot where it stays, in seconds.
const HEMMED_IN: f64 = 30.0;
/// How far a player goes from a spot, in units, before it stays there no more: its width.
const STAYS: f32 = 32.0;

/// What a player that has found nothing new for a while tries again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Retries {
    /// Whether something has worked since the player last went back to what did not.
    has_changed: bool,
    /// Since when the player tries again what it has tried, having learnt nothing since (NAV-6.7).
    at_a_loss_since: Option<f64>,
    /// Where it has been since when, no further than its width from there.
    stays: Option<(Vec3, f64)>,
    /// The things that it tries again so, by their edicts.
    again: BTreeSet<EdictNumber>,
    /// Whether its search goes into what trapped it before, as nothing else is left. Whatever it
    /// learns may leave it something else (NAV-6.23).
    in_search: IntoTraps,
    /// Whether it goes through that to a place that it is sent to. This holds until it begins again,
    /// so that what it learns on the way does not end the way.
    to_place: IntoTraps,
}

impl Retries {
    /// The player is at `at` at `now`.
    pub(crate) fn note_at(&mut self, at: Vec3, now: f64) {
        let is_there = |(was, _): &(Vec3, f64)| (at - *was).length() < STAYS;
        self.stays = self.stays.filter(is_there).or(Some((at, now)));
    }

    /// The player has found out that something works, or has something that it had not.
    pub(crate) const fn note_news(&mut self) {
        self.has_changed = true;
        self.note_new_place();
    }

    /// The player has seen a place that it had not.
    pub(crate) const fn note_new_place(&mut self) {
        self.at_a_loss_since = None;
        self.in_search = IntoTraps::No;
    }

    /// Whether the player goes into what trapped it before, as it goes to `goal` (NAV-6.23).
    pub(crate) const fn enters_traps(&self, goal: Goal) -> IntoTraps {
        match goal {
            Goal::Exit | Goal::Everywhere => self.in_search,
            Goal::Place(_) | Goal::Anywhere => self.to_place,
        }
    }

    /// The player goes into what trapped it before from now on, as it goes to `goal`. One whose
    /// search does so goes through it to a foe too.
    pub(crate) const fn note_into_traps(&mut self, goal: Goal) {
        // It has what lies there to try now.
        self.at_a_loss_since = None;
        self.to_place = IntoTraps::Yes;
        match goal {
            Goal::Exit | Goal::Everywhere => self.in_search = IntoTraps::Yes,
            Goal::Place(_) | Goal::Anywhere => {}
        }
    }

    /// The player has died: it is somewhere else, and does not go back to what it tried again where
    /// it was trapped, as it would be trapped once more.
    pub(crate) fn note_death(&mut self, usables: &mut Usables) {
        self.at_a_loss_since = None;
        self.in_search = IntoTraps::No;
        self.to_place = IntoTraps::No;
        self.stays = None;
        for edict in std::mem::take(&mut self.again) {
            if let Some(thing) = usables.by_edict.get_mut(&edict) {
                thing.tried = Tried::Yes;
            }
        }
    }

    /// Whether the player has something to try again that needs no route: what did nothing, now
    /// that something else has worked, or a teleporter that it has not gone into.
    pub(crate) fn has_any(
        &self,
        usables: &Usables,
        going: (Goal, IntoTraps),
        planner: &Planner,
    ) -> bool {
        self.has_changed || self.not_entered(usables, going, planner).is_some()
    }

    /// Has the player go back to what did nothing when it tried it, once something else has worked
    /// since: a door may need the key that it has now (NAV-6.5). False when there is nothing.
    pub(crate) fn take_up_vain(&mut self, usables: &mut Usables, journey: &mut Journey) -> bool {
        if !std::mem::take(&mut self.has_changed) {
            return false;
        }
        self.again.clear();
        let mut any = journey.take_up_failed();
        for thing in usables.by_edict.values_mut() {
            let is_vain = thing.tried == Tried::Yes && !thing.has_worked;
            if is_vain && !thing.has_moved && thing.what != Use::Take {
                thing.tried = Tried::Again;
                any = true;
            }
        }
        any
    }

    /// Has the player go into each such thing; false when there is none.
    pub(crate) fn take_up_unentered(
        &mut self,
        usables: &mut Usables,
        going: (Goal, IntoTraps),
        planner: &Planner,
    ) -> bool {
        let mut any = false;
        while let Some(edict) = self.not_entered(usables, going, planner) {
            any = true;
            self.again.insert(edict);
            if let Some(thing) = usables.by_edict.get_mut(&edict) {
                thing.tried = Tried::No;
            }
        }
        any
    }

    /// A thing that a player on its way to `goal` knows to send it to a place, and that it has not
    /// gone into yet (NAV-6.7). One that leads into what trapped it before it leaves for last
    /// (NAV-6.23).
    fn not_entered(
        &self,
        usables: &Usables,
        (goal, into): (Goal, IntoTraps),
        planner: &Planner,
    ) -> Option<EdictNumber> {
        let goes_in = matches!(goal, Goal::Exit | Goal::Everywhere);
        let is_left = |(edict, thing): &(&EdictNumber, &Usable)| {
            let is_known = thing.tried == Tried::Yes && thing.has_worked && !thing.is_entered;
            thing.what == Use::Enter
                && is_known
                && !self.again.contains(edict)
                && (into == IntoTraps::Yes || !thing.leads_into_a_trap(planner))
        };
        let mut things = usables.by_edict.iter().filter(|_| goes_in);
        things.find(is_left).map(|(&edict, _)| edict)
    }

    /// Has the player try once more what it has tried and can use now; false when there is nothing,
    /// or when it has done so for long and learnt nothing.
    pub(crate) fn take_up_all(
        &mut self,
        usables: &mut Usables,
        level: &Level<'_>,
        journey: &mut Journey,
    ) -> bool {
        let now = level.world.time();
        if self.gives_up(now) {
            // A move kept out of its routes for a time may yet lead on.
            return journey.waits_for_a_way(now);
        }
        let mut any = journey.take_up_failed();
        for (&edict, thing) in &mut usables.by_edict {
            let is_worth_it =
                !matches!(thing.what, Use::Take | Use::Stand) && !thing.from.is_empty();
            if thing.tried != Tried::Yes || !is_worth_it || thing.has_moved {
                continue;
            }
            if thing.what.is_done(level, edict) {
                // A secret door that stands open cannot be shot until it has shut.
                any |= level.edicts().goes_on(edict);
            } else {
                any = true;
                thing.tried = Tried::Again;
                self.again.insert(edict);
            }
        }
        any || journey.waits_for_a_way(now)
    }

    /// Whether the player has gone on for long with nothing left to do, and learnt nothing.
    pub(crate) fn gives_up(&mut self, now: f64) -> bool {
        now - *self.at_a_loss_since.get_or_insert(now) > AT_A_LOSS
    }

    /// Whether the player has been in one spot for long, on a floor with these `points` that is no
    /// more than that spot: all that it can try is there (NAV-6.7).
    pub(crate) fn is_hemmed_in(&self, points: &[Vec3], now: f64) -> bool {
        self.stays.is_some_and(|(at, since)| {
            let is_by = |&point: &Vec3| (point - at).length() < SQUARE;
            now - since > HEMMED_IN && points.iter().all(is_by)
        })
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

    use crate::areas::PlaceId;
    use crate::moves::{Lands, Move, Travel};

    use super::*;

    /// A player that has tried a teleporter, the thing 7, which led somewhere when it `has_worked`.
    fn teleporter(has_worked: bool) -> (Retries, Usables) {
        let mut thing = Usable::new(Use::Enter, Bounds::at(Vec3::ZERO));
        (thing.tried, thing.has_worked) = (Tried::Yes, has_worked);
        let usables = Usables::seen([(EdictNumber::new(7), thing)]);
        (Retries::default(), usables)
    }

    // spec NAV-6.23: what a player learns ends its search in traps, and not its way through one to a
    // place, which only a new beginning does
    #[test]
    fn what_is_learnt_ends_only_the_search_in_traps() {
        let mut retries = Retries::default();
        let into = |retries: &Retries| {
            [Goal::Exit, Goal::Place(Vec3::ZERO)].map(|goal| retries.enters_traps(goal))
        };
        retries.note_into_traps(Goal::Place(Vec3::ZERO));
        assert_eq!(into(&retries), [IntoTraps::No, IntoTraps::Yes]);
        assert!(!retries.gives_up(0.0) && retries.gives_up(AT_A_LOSS + 1.0));
        retries.note_into_traps(Goal::Exit);
        assert!(!retries.gives_up(AT_A_LOSS + 1.0), "it has that to try now");
        assert_eq!(into(&retries), [IntoTraps::Yes; 2]);
        for learns in [Retries::note_news, Retries::note_new_place] {
            retries.note_into_traps(Goal::Exit);
            learns(&mut retries);
            assert_eq!(into(&retries), [IntoTraps::No, IntoTraps::Yes]);
        }
        retries.note_death(&mut Usables::default());
        assert_eq!(into(&retries), [IntoTraps::No; 2]);
    }

    // spec NAV-6.7: a player that has been in one spot for 30 seconds gives up on a floor that is
    // no more than that spot, and not in a room that it may go about in
    #[test]
    fn a_player_in_a_pocket_gives_up_sooner() {
        let mut retries = Retries {
            stays: Some((Vec3::ZERO, 10.0)),
            ..Retries::default()
        };
        let pocket = [Vec3::new(40.0, 0.0, 0.0)];
        assert!(!retries.is_hemmed_in(&pocket, 40.0));
        assert!(retries.is_hemmed_in(&pocket, 40.5));
        assert!(!retries.is_hemmed_in(&[pocket[0], Vec3::new(100.0, 0.0, 0.0)], 40.5));
        retries.stays = Some((Vec3::ZERO, 20.0));
        assert!(!retries.is_hemmed_in(&pocket, 40.5), "it has moved since");
    }

    // spec NAV-6.7: a player goes once into a teleporter that it knows to lead somewhere, and only
    // when it looks for the way out or for all there is
    #[test]
    fn a_player_goes_once_into_a_teleporter_it_knows() {
        let planner = Planner::new([].into());
        let (mut retries, mut usables) = teleporter(true);
        assert!(!retries.take_up_unentered(
            &mut usables,
            (Goal::Anywhere, IntoTraps::No),
            &planner
        ));
        assert!(retries.take_up_unentered(&mut usables, (Goal::Exit, IntoTraps::No), &planner));
        let thing = EdictNumber::new(7);
        assert_ne!(usables.by_edict[&thing].tried, Tried::Yes);
        usables.by_edict.get_mut(&thing).unwrap().tried = Tried::Yes;
        assert!(
            !retries.take_up_unentered(&mut usables, (Goal::Exit, IntoTraps::No), &planner),
            "once"
        );
        let (mut retries, mut usables) = teleporter(false);
        assert!(
            !retries.take_up_unentered(&mut usables, (Goal::Exit, IntoTraps::No), &planner),
            "leads nowhere"
        );
    }

    // spec NAV-6.7, NAV-6.23: a player leaves a teleporter for last that sends it to what trapped it
    #[test]
    fn a_player_leaves_a_teleporter_into_a_trap_for_last() {
        let [hall, pit] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new([].into());
        let sent = |to| Move {
            from: hall,
            to,
            start: Vec3::ZERO,
            end: Vec3::ZERO,
            travel: Travel::Walk,
            edge: 0.0,
            lands: Lands::Elsewhere,
        };
        // It has tried it once in vain, and then come to the pit.
        planner.moves.add(sent(hall));
        planner.moves.add(sent(pit));
        let (retries, usables) = teleporter(true);
        let has_any =
            |into, planner: &Planner| retries.has_any(&usables, (Goal::Exit, into), planner);
        assert!(has_any(IntoTraps::No, &planner));
        planner.note_killed_at(hall);
        assert!(has_any(IntoTraps::No, &planner), "it only stands in a trap");
        planner.note_killed_at(pit);
        assert!(!has_any(IntoTraps::No, &planner));
        assert!(has_any(IntoTraps::Yes, &planner));
    }
}
