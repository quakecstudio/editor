// SPDX-License-Identifier: GPL-3.0-or-later

//! The places that a player has set out for lately, and those that it leaves alone for now
//! (NAV-6.22). Quake III's bots avoid a goal for a while once they have chosen it
//! (`BotAddToAvoidGoals`).
//!
//! Implements NAV-6.21, NAV-6.22 and NAV-6.33.

use std::collections::BTreeMap;

use crate::areas::PlaceId;

/// How long a player tries to get to a place before it gives up for now, in seconds. The time
/// doubles each time the player sets out for the place again. Quake III's bots choose anew after
/// 20, in levels of its deathmatch.
const GOAL_TIMEOUT: f64 = 60.0;
/// How long a player then leaves the place alone, in seconds. This doubles each time too. It is
/// Quake III's `AVOID_DEFAULT_TIME`.
const AVOID_GOAL_TIME: f64 = 30.0;
/// How long a player that goes to what comes first still has the place that it had set out for, in
/// seconds (NAV-6.33). Quake III's bots choose a new long-term goal after as long (`ltg_time`).
const LONG_TERM_GOAL_TIME: f64 = 20.0;

/// The place that the player is on its way to, and since when.
#[derive(Clone, Copy, Debug)]
struct CurrentGoal {
    place: PlaceId,
    start_time: f64,
}

/// How often the player has set out for a place, and until when it leaves the place alone. Quake
/// III has `avoidgoals` and `avoidgoaltimes` for this in its `bot_goalstate_t` (`be_ai_goal.c`).
#[derive(Clone, Copy, Debug, Default)]
struct AvoidedGoal {
    tries: u32,
    avoid_until: f64,
}

/// Whether a player goes on trying to get to a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pursuit {
    Continue,
    /// The player has tried for too long, and leaves the place alone for now.
    GiveUp,
}

/// The places that a player has set out for.
#[derive(Clone, Debug, Default)]
pub(crate) struct GoalHistory {
    current: Option<CurrentGoal>,
    avoided: BTreeMap<PlaceId, AvoidedGoal>,
}

impl GoalHistory {
    /// The place that the player is on its way to.
    pub(crate) fn place(&self) -> Option<PlaceId> {
        self.current.map(|set_out| set_out.place)
    }

    /// Notes that the player goes for `place` at `now`, and says whether it should. The place that
    /// it went for before is left alone from now on.
    ///
    /// `None` is something that comes before every goal, such as a key. The player goes for the
    /// same place as before afterwards, unless it set out for that a while ago (NAV-6.33).
    pub(crate) fn pursue(&mut self, place: Option<PlaceId>, now: f64) -> Pursuit {
        let Some(place) = place else {
            self.current
                .take_if(|set_out| now - set_out.start_time > LONG_TERM_GOAL_TIME);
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

    /// Leaves the place that the player is on its way to alone from `now` on.
    fn avoid_current(&mut self, now: f64) {
        let Some(set_out) = self.current.take() else {
            return;
        };
        let avoided = self.avoided.entry(set_out.place).or_default();
        avoided.avoid_until = now + AVOID_GOAL_TIME * f64::from(avoided.tries).exp2();
        avoided.tries = avoided.tries.saturating_add(1);
    }

    /// Forgets that the player left `places` alone, because there is something new at them.
    pub(crate) fn note_new_at(&mut self, places: &[PlaceId]) {
        self.avoided.retain(|place, _| !places.contains(place));
    }

    /// Notes that the player has died, so it is not on its way to anything.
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

    // spec NAV-6.33: a player that goes to what comes first, 20 seconds after it set out for a place,
    // chooses anew afterwards and may choose that place again
    #[test]
    fn a_long_errand_ends_a_goal() {
        let there = PlaceId::numbered(2).unwrap();
        let mut goals = GoalHistory::default();
        goals.pursue(Some(there), 1.0);
        goals.pursue(None, 21.0);
        assert_eq!(goals.place(), Some(there));
        goals.pursue(None, 21.5);
        assert!(goals.place().is_none() && !goals.avoids(there, 21.5));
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
