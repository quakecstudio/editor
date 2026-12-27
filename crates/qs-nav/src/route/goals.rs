// SPDX-License-Identifier: GPL-3.0-or-later

//! The places that a player has set out for lately, and which of them it leaves alone for now
//! (NAV-6.22). Quake III's bots avoid a goal for a while once they have chosen it
//! (`BotAddToAvoidGoals`).
//!
//! Implements NAV-6.21 and NAV-6.22.

use std::collections::BTreeMap;

use crate::areas::PlaceId;

/// How long a player goes for a place before it leaves that alone, in seconds, doubled each time it
/// has set out for it. Quake III's bots choose anew after 20, in levels of its deathmatch.
const GOAL_TIMEOUT: f64 = 60.0;
/// How long a player leaves a place alone that it has set out for, in seconds, doubled each time.
/// Quake III's `AVOID_DEFAULT_TIME`.
const AVOID_GOAL_TIME: f64 = 30.0;

/// The place that the player goes for, and since when.
#[derive(Clone, Copy, Debug)]
struct CurrentGoal {
    place: PlaceId,
    start_time: f64,
}

/// How often the player has set out for a place, and until when it leaves it alone. Quake III has
/// `avoidgoals` and `avoidgoaltimes` for this in its `bot_goalstate_t` (`be_ai_goal.c`).
#[derive(Clone, Copy, Debug, Default)]
struct AvoidedGoal {
    tries: u32,
    avoid_until: f64,
}

/// Whether a player still goes for a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pursuit {
    Continue,
    /// It has gone for it for too long, and leaves it alone.
    GiveUp,
}

/// The places that a player has set out for.
#[derive(Clone, Debug, Default)]
pub(crate) struct GoalHistory {
    current: Option<CurrentGoal>,
    avoided: BTreeMap<PlaceId, AvoidedGoal>,
}

impl GoalHistory {
    /// The place that the player has set out for.
    pub(crate) fn place(&self) -> Option<PlaceId> {
        self.current.map(|set_out| set_out.place)
    }

    /// The player goes for `place` at `now`. It leaves alone what it went for before. `None` is
    /// what comes before all that it sets out for: it still goes for the same afterwards.
    pub(crate) fn pursue(&mut self, place: Option<PlaceId>, now: f64) -> Pursuit {
        let Some(place) = place else {
            return Pursuit::Continue;
        };
        match self.current {
            Some(set_out) if set_out.place == place => {
                let times = self.avoided.get(&place).map_or(0, |avoided| avoided.tries);
                if now - set_out.start_time <= GOAL_TIMEOUT * f64::from(times).exp2() {
                    return Pursuit::Continue;
                }
                self.avoid_current(now);
                Pursuit::GiveUp
            }
            Some(_) | None => {
                self.avoid_current(now);
                self.current = Some(CurrentGoal {
                    place,
                    start_time: now,
                });
                Pursuit::Continue
            }
        }
    }

    /// The player goes no more for the place that it had set out for, and leaves it alone from
    /// `now`.
    fn avoid_current(&mut self, now: f64) {
        let Some(set_out) = self.current.take() else {
            return;
        };
        let avoided = self.avoided.entry(set_out.place).or_default();
        avoided.avoid_until = now + AVOID_GOAL_TIME * f64::from(avoided.tries).exp2();
        avoided.tries = avoided.tries.saturating_add(1);
    }

    /// The player has seen something new to go to `places` for.
    pub(crate) fn note_new_at(&mut self, places: &[PlaceId]) {
        self.avoided.retain(|place, _| !places.contains(place));
    }

    /// The player has died, and has set out for nothing.
    pub(crate) const fn note_death(&mut self) {
        self.current = None;
    }

    /// Whether the player leaves `place` alone at `now`.
    pub(crate) fn avoids(&self, place: PlaceId, now: f64) -> bool {
        let avoided = self.avoided.get(&place);
        avoided.is_some_and(|avoided| avoided.avoid_until > now)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    // spec NAV-6.22: a player leaves a place alone for 30 seconds once it goes for another, and for
    // 60 the next time
    #[test]
    fn a_place_set_out_for_is_left_alone_for_longer_each_time() {
        let [here, there] = [1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let mut goals = GoalHistory::default();
        assert_eq!(goals.pursue(Some(there), 1.0), Pursuit::Continue);
        assert!(!goals.avoids(there, 1.0));
        goals.pursue(Some(here), 10.0);
        assert_eq!(goals.place(), Some(here));
        assert!(goals.avoids(there, 39.0) && !goals.avoids(there, 40.0));
        assert!(!goals.avoids(here, 10.0));
        goals.pursue(Some(there), 50.0);
        goals.pursue(Some(here), 60.0);
        assert!(goals.avoids(there, 119.0) && !goals.avoids(there, 120.0));
        goals.note_new_at(&[there]);
        assert!(!goals.avoids(there, 61.0), "something new is there");
    }

    // spec NAV-6.22: a player that goes to what comes first still goes for the same place
    // afterwards, and does not leave that alone
    #[test]
    fn what_comes_first_does_not_put_off_a_goal() {
        let there = PlaceId::numbered(2).unwrap();
        let mut goals = GoalHistory::default();
        goals.pursue(Some(there), 1.0);
        assert_eq!(goals.pursue(None, 5.0), Pursuit::Continue);
        assert_eq!(goals.place(), Some(there));
        assert!(!goals.avoids(there, 6.0));
    }

    // spec NAV-6.22: a player goes for one place for a minute, and for two the next time
    #[test]
    fn a_player_leaves_off_what_it_does_not_reach() {
        let there = PlaceId::numbered(2).unwrap();
        let mut goals = GoalHistory::default();
        goals.pursue(Some(there), 1.0);
        assert_eq!(goals.pursue(Some(there), 61.0), Pursuit::Continue);
        assert_eq!(goals.pursue(Some(there), 61.5), Pursuit::GiveUp);
        assert!(goals.place().is_none() && goals.avoids(there, 62.0));
        goals.pursue(Some(there), 100.0);
        assert_eq!(goals.pursue(Some(there), 220.0), Pursuit::Continue);
        assert_eq!(goals.pursue(Some(there), 220.5), Pursuit::GiveUp);
        goals.pursue(Some(there), 300.0);
        goals.note_death();
        assert!(goals.place().is_none());
    }
}
