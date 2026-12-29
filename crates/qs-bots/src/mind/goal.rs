// SPDX-License-Identifier: GPL-3.0-or-later

//! Choosing where a bot goes (BOT-4). It lists what it could go for: each item, its nearest friend, and
//! the foe that it chases. It goes for the one that it needs most for how far away that is
//! ([`crate::need`]). With nothing to go for, it explores.
//!
//! A bot does not try for one thing for ever: see [`Attempt`].

use qs_nav::{Goal as Destination, Level, Navigator};
use qs_sim::{Body, EdictNumber, PLAYER_FEET};
use qs_units::Vec3;

use super::Mind;
use crate::need::{HELD_WEAPON, choose, follow_need};
use crate::rng::BotRng;
use crate::view::{Mode, View, alive, distance, middle, standing};
use crate::weapons::{AmmoReserve, Weapons};

/// How long a bot keeps a goal before choosing again, in seconds (BOT-4.25).
const KEEP_GOAL: f64 = 4.0;
/// How long a bot that explores, has come to its goal or found no way there waits before it chooses
/// again (BOT-4.25). So one with nowhere to go looks for routes twice a second, not each frame.
const KEEP_IDLE_GOAL: f64 = 0.5;
/// How long a bot avoids an item or a foe that it did not get the first time, in seconds, and how often
/// that doubles (BOT-4.26).
const AVOID_TIME: f64 = 10.0;
/// The same for a bot on its way through a level, Quake III's `AVOID_DEFAULT_TIME` (BOT-4.31).
const AVOID_TIME_ON_THE_WAY: f64 = 30.0;
/// The longest way that a bot on its way through a level goes for an item, in units (BOT-4.31): what a
/// player runs in a second and a half, the `range` of Quake III's `BotNearbyGoal`.
const LONGEST_DETOUR: f32 = 480.0;
const MOST_DOUBLINGS: u8 = 6;
/// How long a bot tries for an item or a foe (BOT-4.26): this many seconds, and one more for each
/// [`WALKED_IN_A_SECOND`] units of the route.
const SHORTEST_ATTEMPT: f64 = 10.0;
/// Half of what a bot runs in a second.
const WALKED_IN_A_SECOND: f32 = 160.0;
/// The longest that a bot tries, however long the route. A route's length counts what the moves that
/// failed on it cost too, which has no bound (NAV-4.9).
pub(super) const LONGEST_ATTEMPT: f64 = 60.0;

/// The time, in seconds, that a bot is given to walk a route of `length`.
pub(super) fn walking_time(length: f32) -> f64 {
    f64::from(length / WALKED_IN_A_SECOND)
}

/// What a bot is in a level for (BOT-4.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// To play there, with or against the others.
    Play,
    /// To find the way out, taking only what it is short of.
    Leave,
    /// To see all that there is, taking only what it is short of.
    SeeAll,
}

impl Purpose {
    /// Where a bot goes when it has nothing better to do.
    pub(super) const fn default_destination(self) -> Destination {
        match self {
            Self::Play => Destination::Explore,
            Self::SeeAll => Destination::ExploreEverything,
            Self::Leave => Destination::Exit,
        }
    }

    /// How long a bot avoids an item or a foe that it did not get the first time, in seconds.
    const fn avoid_time(self) -> f64 {
        match self {
            Self::Play => AVOID_TIME,
            Self::Leave | Self::SeeAll => AVOID_TIME_ON_THE_WAY,
        }
    }

    /// The longest way that a bot goes for an item, in units (BOT-4.31).
    const fn longest_detour(self) -> f32 {
        match self {
            Self::Play => f32::INFINITY,
            Self::Leave | Self::SeeAll => LONGEST_DETOUR,
        }
    }

    /// The ammunition that a bot does not spend on foes (BOT-6.5).
    pub(super) const fn ammo_reserve(self) -> AmmoReserve {
        match self {
            Self::Play => AmmoReserve::Nothing,
            Self::Leave | Self::SeeAll => AmmoReserve::LastShots,
        }
    }
}

/// Where a bot is going (BOT-4.25).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Goal {
    /// To pick this item up.
    Item(EdictNumber),
    /// To be near this friend.
    Friend(EdictNumber),
    /// To kill this foe, which the bot chases with a blade in hand (BOT-6.9).
    Foe(EdictNumber),
    /// To kill this foe, which the bot goes back to when it knows no way on (BOT-4.30).
    Hunted(EdictNumber),
    /// To what the bot has not seen of the level.
    Explore,
    /// To a place that the bot has seen, as it has nothing else to do.
    Wander(Vec3),
}

impl Goal {
    /// The item or foe that the bot tries to get, `None` for a goal that it cannot fail to get.
    pub(super) const fn edict_to_get(self) -> Option<EdictNumber> {
        match self {
            Self::Item(n) | Self::Foe(n) | Self::Hunted(n) => Some(n),
            Self::Friend(_) | Self::Explore | Self::Wander(_) => None,
        }
    }

    /// The foe that the bot is to kill, if any.
    pub(super) const fn foe(self) -> Option<EdictNumber> {
        match self {
            Self::Foe(n) | Self::Hunted(n) => Some(n),
            Self::Item(_) | Self::Friend(_) | Self::Explore | Self::Wander(_) => None,
        }
    }
}

/// A bot's attempts to get one item or foe (BOT-4.26). When the time for one is over, the bot avoids the
/// thing for a while, twice as long after each failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Attempt {
    pub(super) edict: EdictNumber,
    /// How long the bot has tried since it last avoided it, and the most that it may, in seconds.
    spent: f64,
    limit: f64,
    /// The game time until which the bot avoids it, and how many times it has.
    avoid_until: f64,
    failures: u8,
}

/// Something that a bot could go for, as it chooses.
struct Candidate {
    goal: Goal,
    /// How much the bot needs it.
    need: f32,
    /// Where it is.
    at: Vec3,
}

impl Mind {
    /// Where the bot goes this frame (BOT-4.25). It chooses a new goal when it needs one.
    pub(super) fn destination(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        routes: &mut Routes<'_>,
    ) -> Destination {
        if let Some(edict) = self.goal.edict_to_get()
            && self.is_out_of_time(edict, view.frametime)
        {
            self.avoid(edict, view.time);
            self.clear_goal();
        }
        let chased = self.chased_foe(view, weapons);
        if let Some(edict) = self.goal.edict_to_get()
            && self.has_got_goal(view, weapons)
        {
            self.attempts.retain(|attempt| attempt.edict != edict);
        }
        // One that only explores may have seen something to go to.
        let is_idle = self.is_goal_done || matches!(self.goal, Goal::Explore | Goal::Wander(_));
        let keep = if is_idle { KEEP_IDLE_GOAL } else { KEEP_GOAL };
        if self.is_goal_over(view, weapons, chased)
            || chased != self.chased
            || view.time - self.chosen_at >= keep
        {
            let last = self.goal;
            self.goal = self.choose_goal(view, weapons, chased, routes);
            self.note_dropped_item(view, weapons, last);
            self.chosen_at = view.time;
            self.chased = chased;
            self.is_goal_done = false;
        }
        let place = match self.goal {
            Goal::Item(n) => view.body(n.index()).map(pickup_place),
            Goal::Friend(n) => view.body(n.index()).map(standing),
            Goal::Foe(_) | Goal::Hunted(_) => self.foe_place(view, self.goal),
            Goal::Explore => return self.purpose.default_destination(),
            Goal::Wander(at) => Some(at),
        };
        place.map_or(Destination::Explore, Destination::Place)
    }

    /// The goal of killing the foe that the bot should be after now, if any: the one that it went back
    /// to (BOT-4.30), else the one that it fights with a blade in hand (BOT-6.9).
    fn chased_foe(&self, view: &View<'_>, weapons: &Weapons) -> Option<Goal> {
        if let Goal::Hunted(n) = self.goal
            && self.hunt.destination(n).is_some()
        {
            return Some(self.goal);
        }
        let foe = self.fight.melee_foe(view, weapons)?;
        let foe = EdictNumber::new(foe.number);
        (!self.is_avoided(foe, view.time)).then_some(Goal::Foe(foe))
    }

    /// Whether the bot has what it was after: the item is taken, or the foe is dead.
    fn has_got_goal(&self, view: &View<'_>, weapons: &Weapons) -> bool {
        match self.goal {
            Goal::Item(n) => !view.needs_item(n, weapons),
            Goal::Foe(n) | Goal::Hunted(n) => view.body(n.index()).is_none_or(|foe| !alive(foe)),
            Goal::Friend(_) | Goal::Explore | Goal::Wander(_) => false,
        }
    }

    /// Whether there is no more reason to go on to the goal.
    fn is_goal_over(&self, view: &View<'_>, weapons: &Weapons, chased: Option<Goal>) -> bool {
        match self.goal {
            Goal::Item(n) => !view.needs_item(n, weapons),
            Goal::Friend(n) => view.body(n.index()).is_none_or(|friend| {
                !alive(friend) || follow_need(distance(view.me.origin, friend.origin)) <= 0.0
            }),
            Goal::Foe(_) | Goal::Hunted(_) => chased != Some(self.goal),
            Goal::Explore | Goal::Wander(_) => false,
        }
    }

    /// Chooses a goal (BOT-4.25).
    fn choose_goal(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        chased: Option<Goal>,
        routes: &mut Routes<'_>,
    ) -> Goal {
        let candidates = self.candidates(view, weapons, chased);
        let places: Vec<Vec3> = candidates.iter().map(|candidate| candidate.at).collect();
        let mut lengths = routes.lengths(&places);
        // A bot with nothing to shoot with cannot do without what it finds.
        if weapons.can_shoot_foes(view.me, self.purpose.ammo_reserve()) {
            let longest = self.purpose.longest_detour();
            for (candidate, length) in candidates.iter().zip(&mut lengths) {
                let is_item = matches!(candidate.goal, Goal::Item(_));
                *length = length.filter(|&length| !is_item || length <= longest);
            }
        }
        let weighed: Vec<(f32, Option<f32>)> = candidates
            .iter()
            .zip(lengths)
            .map(|(candidate, length)| (candidate.need, length))
            .collect();
        if let Some(best) = choose(&weighed)
            && let Some(&Candidate { goal, .. }) = candidates.get(best)
        {
            let length = weighed.get(best).and_then(|&(_, length)| length);
            if let Some(edict) = goal.edict_to_get() {
                let walking = walking_time(length.unwrap_or(0.0));
                self.try_for(edict, (SHORTEST_ATTEMPT + walking).min(LONGEST_ATTEMPT));
            }
            return goal;
        }
        if matches!(self.goal, Goal::Wander(_)) && !self.is_goal_done {
            return self.goal;
        }
        // Once the bot has explored all that it can, it walks about among the places that it knows.
        if self.goal == Goal::Explore
            && self.is_goal_done
            && let Some(at) = routes.random_place(&mut self.rng)
        {
            return Goal::Wander(at);
        }
        Goal::Explore
    }

    /// The bot had the goal `last` and has chosen again. One on its way through a level avoids an item
    /// that it left lying, whatever made it turn away (BOT-4.31).
    fn note_dropped_item(&mut self, view: &View<'_>, weapons: &Weapons, last: Goal) {
        let is_on_its_way = match self.purpose {
            Purpose::Play => false,
            Purpose::Leave | Purpose::SeeAll => true,
        };
        if let Goal::Item(item) = last
            && is_on_its_way
            && self.goal != last
            && view.needs_item(item, weapons)
        {
            self.avoid(item, view.time);
        }
    }

    /// Everything that the bot could go for.
    fn candidates(
        &self,
        view: &View<'_>,
        weapons: &Weapons,
        chased: Option<Goal>,
    ) -> Vec<Candidate> {
        let mut candidates = Vec::new();
        if let Some(goal) = chased
            && let Some(at) = self.foe_place(view, goal)
        {
            candidates.push(Candidate {
                goal,
                // More than anything else.
                need: f32::INFINITY,
                at,
            });
        }
        let least_need = match self.purpose {
            Purpose::Play => 0.0,
            Purpose::Leave | Purpose::SeeAll => HELD_WEAPON,
        };
        for item in view.bodies {
            let need = weapons.item_need(view.me, item);
            let edict = EdictNumber::new(item.number);
            if need > least_need && !self.is_avoided(edict, view.time) {
                candidates.push(Candidate {
                    goal: Goal::Item(edict),
                    need,
                    at: pickup_place(item),
                });
            }
        }
        if view.mode == Mode::Coop
            && let Some(friend) = view.nearest_friend()
        {
            candidates.push(Candidate {
                goal: Goal::Friend(EdictNumber::new(friend.number)),
                // 0 for a friend that is near enough, which `choose` passes over.
                need: follow_need(distance(view.me.origin, friend.origin)),
                at: standing(friend),
            });
        }
        candidates
    }

    /// Where the bot goes for `goal`, a foe to kill: where that is, or where the bot remembers it when
    /// it went back to it (BOT-4.30).
    fn foe_place(&self, view: &View<'_>, goal: Goal) -> Option<Vec3> {
        match goal {
            Goal::Foe(n) => view.body(n.index()).map(standing),
            Goal::Hunted(n) => self.hunt.destination(n),
            Goal::Item(_) | Goal::Friend(_) | Goal::Explore | Goal::Wander(_) => None,
        }
    }

    /// Has the bot without a goal, so that it chooses one at its next move.
    pub(super) fn clear_goal(&mut self) {
        self.goal = Goal::Explore;
        self.is_goal_done = false;
        self.chosen_at = f64::NEG_INFINITY;
    }

    /// The bot tries for `edict`, for `limit` seconds at most.
    pub(super) fn try_for(&mut self, edict: EdictNumber, limit: f64) {
        let known = self.attempts.iter_mut().find(|known| known.edict == edict);
        if let Some(attempt) = known {
            attempt.limit = attempt.limit.max(limit);
        } else {
            self.attempts.push(Attempt {
                edict,
                spent: 0.0,
                limit,
                avoid_until: f64::NEG_INFINITY,
                failures: 0,
            });
        }
    }

    /// Whether the bot has tried for `edict` too long, now that `seconds` more have gone by.
    fn is_out_of_time(&mut self, edict: EdictNumber, seconds: f64) -> bool {
        let known = self.attempts.iter_mut().find(|known| known.edict == edict);
        known.is_some_and(|attempt| {
            attempt.spent += seconds;
            attempt.spent > attempt.limit
        })
    }

    /// The bot did not get `edict`, and avoids it from now on, for twice as long as the last time
    /// (BOT-4.26).
    pub(super) fn avoid(&mut self, edict: EdictNumber, now: f64) {
        if self.goal == Goal::Hunted(edict) {
            self.hunt.give_up(edict);
        }
        let known = self.attempts.iter_mut().find(|known| known.edict == edict);
        if let Some(attempt) = known {
            attempt.spent = 0.0;
            attempt.limit = 0.0;
            attempt.avoid_until =
                now + self.purpose.avoid_time() * f64::from(attempt.failures).exp2();
            attempt.failures = attempt.failures.saturating_add(1).min(MOST_DOUBLINGS);
        }
    }

    /// Whether the bot avoids `edict` at the time `now`.
    fn is_avoided(&self, edict: EdictNumber, now: f64) -> bool {
        let mut attempts = self.attempts.iter();
        attempts.any(|attempt| attempt.edict == edict && now < attempt.avoid_until)
    }

    /// Where the bot goes this frame, with a route to each place as long as `length` says.
    #[cfg(test)]
    pub(crate) fn test_destination(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        length: &dyn Fn(Vec3) -> Option<f32>,
    ) -> Destination {
        self.fight.pick_foe(view);
        self.destination(view, weapons, &mut Routes::Given(length))
    }

    /// Where the bot aims at the foe it fights.
    #[cfg(test)]
    pub(crate) fn aim_at(&mut self, view: &View<'_>) -> Option<[f32; 2]> {
        self.fight.aim_at(view, &mut self.rng)
    }

    /// The friend it goes to, if any.
    #[cfg(test)]
    pub(crate) const fn friend_goal(&self) -> Option<usize> {
        match self.goal {
            Goal::Friend(n) => Some(n.index()),
            Goal::Item(_) | Goal::Foe(_) | Goal::Hunted(_) | Goal::Explore | Goal::Wander(_) => {
                None
            }
        }
    }

    /// The foe it chases, if any.
    #[cfg(test)]
    pub(crate) fn foe_goal(&self) -> Option<usize> {
        self.goal.foe().map(EdictNumber::index)
    }

    /// The item it goes for, if any.
    #[cfg(test)]
    pub(crate) const fn item_goal(&self) -> Option<usize> {
        match self.goal {
            Goal::Item(n) => Some(n.index()),
            Goal::Friend(_) | Goal::Foe(_) | Goal::Hunted(_) | Goal::Explore | Goal::Wander(_) => {
                None
            }
        }
    }
}

/// The routes that a bot knows as it chooses where to go.
pub(super) enum Routes<'a> {
    /// Those that its navigator has found in the level.
    Known(Level<'a>, &'a mut Navigator),
    /// One to each place, as long as this says.
    #[cfg(test)]
    Given(&'a dyn Fn(Vec3) -> Option<f32>),
}

impl Routes<'_> {
    /// How long the route to each of `places` is, `None` for one that the bot knows no route to.
    fn lengths(&mut self, places: &[Vec3]) -> Vec<Option<f32>> {
        match self {
            Self::Known(level, navigator) => navigator.route_lengths(*level, places),
            #[cfg(test)]
            Self::Given(length) => places.iter().map(|&place| length(place)).collect(),
        }
    }

    /// One of the places that the bot has seen, chosen by `rng`.
    fn random_place(&self, rng: &mut BotRng) -> Option<Vec3> {
        match self {
            Self::Known(level, navigator) => {
                let n = rng.below(navigator.known().0);
                navigator.place_seen(*level, n)
            }
            #[cfg(test)]
            Self::Given(_) => Some(Vec3::from_array([rng.signed(), 0.0, 0.0])),
        }
    }
}

/// Where a player stands as it picks `item` up: over its middle, with its feet where the item lies.
fn pickup_place(item: &Body) -> Vec3 {
    middle(item).with_z(item.origin.z() + PLAYER_FEET)
}
