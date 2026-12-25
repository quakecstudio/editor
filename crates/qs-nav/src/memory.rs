// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player has seen of a level, and what it wants there next (NAV-6.1, NAV-6.2).
//!
//! Implements NAV-6.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::Progs;
use qs_sim::{Body, EdictNumber, Motion, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::attempt::RUN;
use crate::failures::Hindrance;
use crate::ground::{Ground, TOUCHES};
use crate::journey::{Choice, Journey, LOOKS, Position, Risk};
use crate::level::Level;
use crate::moves::Move;
use crate::navigator::Goal;
use crate::player::Player;
use crate::scene::Scene;
use crate::stops::{Comes, MovingThings};
use crate::things::{Reach, Tried, Usable, Use};

/// The most places a look is cast at.
const CASTS: usize = 256;
/// How far a player sees a place, in units.
const SIGHT: f32 = 2048.0;
/// How far to the side of it a player's origin is with its box in it.
const TOUCHED: f32 = 15.0;
/// How far under a thing's box a player's origin is as it strikes it from beside it: the 64 units
/// that `W_FireAxe` reaches, less what the thing is off to the side, from 16 over the origin.
const STRIKES: f32 = 60.0;
/// The side of the squares that a player goes over a level by.
pub(crate) const SQUARE: f32 = 64.0;
/// How long, in seconds, after a player has used a thing another that sets off is moved by it: a
/// button does what it does once it is in, and what it fires may have a `delay`, in id's levels
/// mostly of 1 to 3.
const SETS_OFF: f64 = 3.5;
/// How long a thing has to have stood to set off anew, in seconds: one that something in its way
/// turns back again and again goes on moving.
const STOOD: f64 = 0.5;
/// How often in a row a player uses a thing to no end before it is not what moves another: a button
/// may still be in the first time.
const IN_VAIN: u8 = 2;
/// How often a player uses a thing again because another has undone what it did: id's `e1m7` asks
/// for its buttons three times.
const REDONE: u8 = 3;
/// How long a player goes on trying what it has tried when it learns nothing by that, in seconds.
const AT_A_LOSS: f64 = 120.0;
/// How long it does so on a floor that is no more than the spot where it stays, in seconds.
const HEMMED_IN: f64 = 30.0;
/// How long after a thing set off a player waits for it to open a way, in seconds.
pub(crate) const COMES_BACK: f64 = 10.0;
/// How much further on than where a player was as a thing set off it goes to set that off again:
/// its width, as it had only come to the edge of what it touched.
const FURTHER_IN: f32 = 32.0;
/// How long, in seconds, a thing stays at most where another has moved it before it goes back by
/// itself.
const GOES_BACK: f64 = 30.0;
/// How far a thing is from where it was seen first when it has moved from there.
const MOVED: f32 = 1.0;
/// How far a thing is from where it was at rest first when it sets off for there: more than it goes
/// in a frame.
const AWAY: f32 = 16.0;

/// A thing that a player has used, from when until when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LastUse {
    pub(crate) edict: EdictNumber,
    pub(crate) what: Use,
    pub(crate) began: f64,
    pub(crate) ended: f64,
}

/// The last two times that a thing set off.
#[derive(Clone, Copy, Debug)]
struct SetOff {
    last: f64,
    before: Option<f64>,
    /// When it last began to move, though it had hardly stopped.
    stirred: f64,
    /// When it last went back by itself to where it was first.
    went_home: Option<f64>,
}

impl SetOff {
    /// Whether the thing, which begins to move at `now`, had hardly stopped and so has not set off
    /// again.
    fn goes_on(&mut self, now: f64) -> bool {
        now - std::mem::replace(&mut self.stirred, now) < STOOD
    }

    /// The first of them that is not before `began` and that something else may have set off.
    fn first_since(self, began: f64) -> Option<f64> {
        self.before
            .into_iter()
            .chain([self.last])
            .find(|&at| at >= began && self.went_home != Some(at))
    }
}

/// What is taken to move a thing, and how often in a row it has been used and has not (NAV-6.13).
#[derive(Clone, Copy, Debug)]
struct Opener {
    used: LastUse,
    /// When the thing set off last as the player used that.
    moved: f64,
    in_vain: u8,
    /// How often another has undone what it did.
    undone: u8,
}

impl Opener {
    /// Whether it is still taken to move the thing that set off last at `set_off`, now that the
    /// player has used `over`.
    fn still_moves(&mut self, over: &LastUse, set_off: Option<f64>) -> bool {
        if self.used.edict == over.edict {
            let has_moved_it = set_off.is_some_and(|at| at >= over.began);
            self.in_vain = if has_moved_it {
                0
            } else {
                self.in_vain.saturating_add(1)
            };
        }
        self.in_vain < IN_VAIN
    }

    /// Whether the thing that set off last at `set_off` stands where this has moved it, and may go
    /// back from there by itself.
    fn has_put_it_there(&self, set_off: Option<f64>, now: f64) -> bool {
        now - self.moved < GOES_BACK && set_off.is_some_and(|at| at <= self.moved)
    }
}

/// The things that a player has used that each move another, by their edicts (NAV-6.13).
#[derive(Clone, Debug, Default)]
struct Openers(BTreeMap<EdictNumber, Opener>);

impl Openers {
    /// Notes that `used` has moved the thing, which set off at `at`. Gives the one that had moved
    /// it last when that is another, as `used` has undone what that did, and has not done so too
    /// often. What is neither pressed nor shot moves the thing only when nothing else is known to.
    fn learn(&mut self, used: LastUse, at: f64) -> Option<EdictNumber> {
        let is_by_chance = !matches!(used.what, Use::Press | Use::Shoot);
        if is_by_chance && self.0.keys().any(|&known| known != used.edict) {
            return None;
        }
        let last = self.0.values().max_by(|a, b| a.moved.total_cmp(&b.moved));
        let last = last.map(|by| by.used.edict);
        let opener = self.0.entry(used.edict).or_insert(Opener {
            used,
            moved: f64::NEG_INFINITY,
            in_vain: 0,
            undone: 0,
        });
        if opener.moved >= used.began {
            return None;
        }
        opener.moved = at;
        let undone = last.filter(|&last| last != used.edict)?;
        let other = self.0.get_mut(&undone)?;
        other.undone = other.undone.saturating_add(1);
        (other.undone <= REDONE).then_some(undone)
    }

    /// Whether `used` has already moved the thing.
    fn have_moved_it(&self, used: &LastUse) -> bool {
        let by = self.0.get(&used.edict);
        by.is_some_and(|by| by.moved >= used.began)
    }

    /// Whether any is still taken to move the thing that set off last at `set_off`, now that the
    /// player has used `over`. Those that are not are left out.
    fn still_move(&mut self, over: &LastUse, set_off: Option<f64>) -> bool {
        self.0.retain(|_, by| by.still_moves(over, set_off));
        !self.0.is_empty()
    }
}

/// Where a player was as a thing set off by nothing that it used, and when it last meant to go back
/// there.
#[derive(Clone, Copy, Debug)]
struct SetOffFrom {
    at: Vec3,
    again: f64,
}

/// What a player that looks for something to do leaves out (NAV-6.22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// What it has set out for lately.
    WhatItAvoids,
    Nothing,
}

/// What a player has seen of a level (NAV-6.1).
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    pub(crate) seen: BTreeSet<PlaceId>,
    /// Those of them that it has stood or swum at.
    pub(crate) entered: BTreeSet<PlaceId>,
    /// The squares of the level that it has been in.
    pub(crate) been: BTreeSet<[i32; 3]>,
    /// The points to go to on each place that it has seen to have been all over it, those left.
    left: BTreeMap<PlaceId, Vec<Vec3>>,
    /// Those of the water that it has only swum by (NAV-6.6).
    swum_by: BTreeMap<PlaceId, Vec<Vec3>>,
    /// The places of the water that it goes over after all, or has.
    swum_last: BTreeSet<PlaceId>,
    pub(crate) things: BTreeMap<EdictNumber, Usable>,
    pub(crate) reach: Reach,
    /// The places that it could still go to where it had no way on (NAV-6.12).
    pub(crate) trapped_in: BTreeSet<PlaceId>,
    /// The things that have carried the player.
    ridden: BTreeSet<EdictNumber>,
    /// What it had when it last looked, the bits of `items`: `None` until it looks in this life.
    pub(crate) items: Option<u32>,
    /// What moved each of the things that move, by their edicts, and what the player has used last.
    moved_by: BTreeMap<EdictNumber, Openers>,
    pub(crate) used: Option<LastUse>,
    /// The things that moved when it last looked, and when each that has moved set off last.
    moving: BTreeSet<EdictNumber>,
    set_off: BTreeMap<EdictNumber, SetOff>,
    /// How long, in seconds, each of them is away that goes back by itself to where it was first,
    /// as a door does that shuts after a while.
    stand_for: BTreeMap<EdictNumber, f64>,
    /// Where the player was when each of them set off last by nothing that it used, as over a
    /// trigger that no one sees.
    set_off_from: BTreeMap<EdictNumber, SetOffFrom>,
    /// Where it goes back to so now, to set off again what has come back into its way.
    back_to: Option<(PlaceId, Vec3)>,
    /// Whether something has worked since the player last went back to what did not.
    has_changed: bool,
    /// Since when the player tries again what it has tried, having learnt nothing since (NAV-6.7).
    pub(crate) at_a_loss_since: Option<f64>,
    /// Where it has been since when, no further than its width from there.
    pub(crate) stays: Option<(Vec3, f64)>,
    /// The things that it tries again so, by their edicts.
    pub(crate) again: BTreeSet<EdictNumber>,
    /// Where among the level's places the next look begins, and when that is.
    next: usize,
    pub(crate) looks: f64,
}

impl Memory {
    /// The first move of the way to `goal`, or else to what may show the way there (NAV-6.2).
    pub(crate) fn choose(
        &self,
        journey: &Journey,
        scene: &Scene<'_>,
        here: Position,
        goal: Goal,
    ) -> Choice {
        let seen = |place| self.seen.contains(&place);
        let ends = match goal {
            Goal::Exit => {
                self.used_from(|thing| thing.what == Use::Exit && thing.tried != Tried::Yes)
            }
            Goal::Place(to) => scene.place_ever_at(to).into_iter().collect(),
            Goal::Anywhere | Goal::Everywhere => BTreeSet::new(),
        };
        let is_end = |there: Position| {
            let is_kept_off = match goal {
                Goal::Place(to) => journey.is_kept_from(scene, there, to),
                Goal::Exit | Goal::Anywhere | Goal::Everywhere => false,
            };
            ends.contains(&there.place) && !is_kept_off
        };
        if is_end(here) {
            return Choice::Here;
        }
        if !ends.is_empty()
            && let Some(route) = journey.route(scene, here, Risk::NoReturn, is_end, seen)
        {
            return Choice::Go(route.to_first());
        }
        // It looks for a way to a place only where it can come back from.
        let risk = match goal {
            Goal::Exit | Goal::Everywhere => Risk::NoReturn,
            Goal::Place(_) | Goal::Anywhere => Risk::Return,
        };
        let first = self.used_from(|thing| thing.is_wanted(goal) && self.comes_first(thing));
        if first.contains(&here.place) {
            return Choice::Here;
        }
        let raised = self.tops_raised(scene);
        if !(first.is_empty() && raised.is_empty())
            && let Some(route) = {
                let is_first =
                    |there: Position| first.contains(&there.place) || raised.contains(&there.place);
                journey.route(scene, here, risk, is_first, seen)
            }
        {
            return Choice::Go(route.to_first());
        }
        let anew = |leaves| self.seeks(journey, scene, here, (goal, risk), leaves);
        anew(Leaves::WhatItAvoids)
            .or_else(|| anew(Leaves::Nothing))
            .unwrap_or(Choice::Nowhere)
    }

    /// The places that a player may use the things that `is_wanted` from.
    fn used_from(&self, is_wanted: impl Fn(&Usable) -> bool) -> BTreeSet<PlaceId> {
        let things = self.things.values().filter(|thing| is_wanted(thing));
        things
            .flat_map(|thing| thing.from(self.reach).keys().copied())
            .collect()
    }

    /// The tops of the things that the player has moved by what it used, where they stand now or
    /// come to but not where they were first, and not where it has stood already (NAV-6.14).
    fn tops_raised(&self, scene: &Scene<'_>) -> BTreeSet<PlaceId> {
        let now = scene.world.time();
        let is_raised = |thing: EdictNumber| {
            let set_off = self.set_off.get(&thing).map(|set_off| set_off.last);
            self.moved_by.get(&thing).is_some_and(|by| {
                by.0.values()
                    .any(|by| by.used.edict != thing && by.has_put_it_there(set_off, now))
            })
        };
        let stops = scene.things.stops.iter();
        stops
            .filter(|stop| {
                let is_first_rest = scene.things.starts_at(stop.edict) == Some(stop.origin);
                stop.comes == Comes::Back && !is_first_rest && is_raised(stop.edict)
            })
            .flat_map(|stop| stop.places().map(|(place, _)| place))
            .filter(|place| !self.entered.contains(place))
            .collect()
    }

    /// The first move of the way to what may show the way to `goal`, with what it `leaves` out of
    /// that (NAV-6.2, NAV-6.22). `None` when it knows nothing more of the kind.
    fn seeks(
        &self,
        journey: &Journey,
        scene: &Scene<'_>,
        here: Position,
        (goal, risk): (Goal, Risk),
        leaves: Leaves,
    ) -> Option<Choice> {
        let now = scene.world.time();
        let to = |is_goal: &dyn Fn(PlaceId) -> bool| {
            let is_goal = |there: Position| {
                is_goal(there.place)
                    && (leaves == Leaves::Nothing || !journey.goals.avoids(there.place, now))
            };
            let seen = |place| self.seen.contains(&place);
            journey
                .route(scene, here, risk, is_goal, seen)
                .map(Choice::Go)
        };
        let is_left_alone = |thing: &Usable| {
            leaves == Leaves::WhatItAvoids
                && thing.is_left_alone(self.reach, |place| journey.goals.avoids(place, now))
        };
        let is_new = |thing: &Usable| thing.is_wanted(goal) && thing.is_new();
        if self.used_from(is_new).contains(&here.place) {
            return Some(Choice::Here);
        }
        let new = self.used_from(|thing| is_new(thing) && !is_left_alone(thing));
        if let Some(choice) = to(&|place| !self.seen.contains(&place) || new.contains(&place)) {
            return Some(choice);
        }
        if matches!(goal, Goal::Exit | Goal::Everywhere) {
            let is_not_entered = |place| {
                self.left.contains_key(&place)
                    && !self.entered.contains(&place)
                    && scene.things.thing(place).is_none()
            };
            if let Some(choice) = to(&is_not_entered) {
                return Some(choice);
            }
        }
        let is_again = |thing: &Usable| thing.is_wanted(goal) && !is_left_alone(thing);
        let again = self.things.values().filter(|thing| is_again(thing));
        // Each has its turn, however near another is.
        let turns: BTreeSet<u32> = again.map(|thing| thing.uses).collect();
        for uses in turns {
            let turn = self.used_from(|thing| is_again(thing) && thing.uses == uses);
            if turn.contains(&here.place) {
                return Some(Choice::Here);
            }
            if let Some(choice) = to(&|place| turn.contains(&place)) {
                return Some(choice);
            }
        }
        if self.has_changed || self.not_entered(goal).is_some() {
            return Some(Choice::Nowhere);
        }
        if !self.covers_more(goal, now) {
            return None;
        }
        if let Some((back, _)) = self.back_to {
            if back == here.place {
                return Some(Choice::Here);
            }
            if let Some(choice) = to(&|place| place == back) {
                return Some(choice);
            }
        }
        // What is left of the floor it is on comes before another's.
        if self.left.contains_key(&here.place) {
            return Some(Choice::Here);
        }
        to(&|place| self.left.contains_key(&place))
    }

    /// The player goes for its items again where they still are, as it has lost them. It leaves
    /// alone those that it can only take where it was trapped, but for a key (NAV-6.12).
    pub(crate) fn loses_items(&mut self) {
        self.items = None;
        let trapped_in = &self.trapped_in;
        let is_away = |place| !trapped_in.contains(place);
        for item in self.things.values_mut() {
            if item.what == Use::Take && (item.keys != 0 || item.from.keys().any(is_away)) {
                item.tried = Tried::No;
            }
        }
    }

    /// Whether a player on its way to `goal` walks over the parts of the floors where it has not
    /// been, once nothing else is left (NAV-6.6). One that waits for what has set off does not.
    pub(crate) fn covers_more(&self, goal: Goal, now: f64) -> bool {
        match goal {
            _ if self.back_to.is_some() => true,
            Goal::Exit | Goal::Everywhere => true,
            Goal::Place(_) => !self.has_set_off_since(now - COMES_BACK),
            Goal::Anywhere => false,
        }
    }

    /// What the player at `at` wants on its way to `goal` that it can use from `here`: an exit
    /// before anything else, then what comes first, then what is new, then what it has used least,
    /// then the nearest.
    pub(crate) fn wanted_at(
        &self,
        here: PlaceId,
        at: Vec3,
        goal: Goal,
    ) -> Option<(EdictNumber, &Usable)> {
        let far = |thing: &Usable| {
            let from = thing.from(self.reach).get(&here);
            from.map_or(f32::INFINITY, |&from| (from - at).length())
        };
        self.things
            .iter()
            .filter(|(_, thing)| {
                thing.is_wanted(goal) && thing.from(self.reach).contains_key(&here)
            })
            .min_by(|(_, a), (_, b)| {
                let rank = |thing: &Usable| {
                    let turn = if thing.is_new() { 0 } else { thing.uses };
                    (
                        thing.what != Use::Exit,
                        !self.comes_first(thing),
                        !thing.is_new(),
                        turn,
                    )
                };
                rank(a).cmp(&rank(b)).then(far(a).total_cmp(&far(b)))
            })
            .map(|(&edict, thing)| (edict, thing))
    }

    /// The player sets out to use the thing `edict`.
    pub(crate) fn sets_out_to_use(&mut self, edict: EdictNumber) {
        if let Some(thing) = self.things.get_mut(&edict) {
            thing.uses = thing.uses.saturating_add(1);
        }
    }

    /// The player has seen `place`.
    fn sees(&mut self, scene: &Scene<'_>, place: PlaceId) {
        if self.seen.insert(place) {
            self.at_a_loss_since = None;
            let mut points = scene.points_over(place);
            points.retain(|&point| !self.been.contains(&square(point)));
            if !points.is_empty() {
                self.left.insert(place, points);
            }
        }
    }

    /// Leaves out the points where the player would touch an exit that it knows, or slide on into
    /// one, as it goes there only to leave (NAV-6.6).
    fn keeps_off_exits(&mut self, motion: &Motion) {
        let across = TOUCHES + motion.slide(motion.run_speed(RUN));
        let things = self.things.values();
        for exit in things.filter(|thing| thing.what == Use::Exit) {
            self.left.retain(|_, points| {
                points.retain(|&point| !exit.is_at(point, across));
                !points.is_empty()
            });
        }
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn covers(&mut self, at: Vec3) {
        self.back_to.take_if(|&mut (_, back)| back == at);
        let here = square(at);
        if self.been.insert(here) {
            self.left.retain(|_, points| {
                points.retain(|&point| square(point) != here);
                !points.is_empty()
            });
        }
    }

    /// Has the player go over the water that it has only swum by; false when it has none left.
    pub(crate) fn goes_over_water(&mut self) -> bool {
        self.swum_by.retain(|_, points| {
            points.retain(|&point| !self.been.contains(&square(point)));
            !points.is_empty()
        });
        if self.swum_by.is_empty() {
            return false;
        }
        self.swum_last.extend(self.swum_by.keys());
        self.left.append(&mut self.swum_by);
        self.at_a_loss_since = None;
        true
    }

    /// The point of `here` that the player at `at` goes back to, or the nearest in a square where
    /// it has not been.
    pub(crate) fn left_on(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        if let Some((_, back)) = self.back_to.filter(|&(place, _)| place == here) {
            return Some(back);
        }
        let far = |point: &Vec3| (*point - at).length();
        let points = self.left.get(&here)?.iter().copied();
        points.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Whether the player's box is in that of the thing `edict`.
    pub(crate) fn is_touched(&self, edict: EdictNumber, me: &Player) -> bool {
        let thing = self.things.get(&edict);
        thing.is_some_and(|thing| thing.is_at(me.at, TOUCHED))
    }

    /// Has the player go back to what did nothing when it tried it, once something else has worked
    /// since: a door may need the key that it has now (NAV-6.5). False when there is nothing.
    pub(crate) fn goes_back(&mut self, journey: &mut Journey) -> bool {
        if !std::mem::take(&mut self.has_changed) {
            return false;
        }
        self.again.clear();
        let mut any = journey.takes_up();
        for thing in self.things.values_mut() {
            let is_vain = thing.tried == Tried::Yes && !thing.has_worked;
            if is_vain && !thing.has_moved && thing.what != Use::Take {
                thing.tried = Tried::Again;
                any = true;
            }
        }
        any
    }

    /// Notes what the thing that the player used last sets off, and has it use a thing again when
    /// what that moves has stopped it since, as a door that has shut again (NAV-6.13).
    pub(crate) fn opens(&mut self, level: &Level<'_>, journey: &mut Journey, me: &Player) {
        let now = level.world.time();
        let moving: BTreeSet<EdictNumber> = level.scene(journey.things()).moving().collect();
        let set_off_now: Vec<EdictNumber> = moving.difference(&self.moving).copied().collect();
        for thing in set_off_now {
            let set_off = self.set_off.get_mut(&thing);
            if set_off.is_some_and(|at| at.goes_on(now)) {
                continue;
            }
            // What it kept the player from may be open for a while now.
            journey.lets_by(thing, now);
            let before = self.set_off.get(&thing).map(|set_off| set_off.last);
            let went_home = self.goes_home(level, journey, thing).then_some(now);
            let set_off = SetOff {
                last: now,
                before,
                stirred: now,
                went_home: went_home.or_else(|| self.set_off.get(&thing)?.went_home),
            };
            self.set_off.insert(thing, set_off);
            // One that goes back by itself says nothing of what set it off.
            let goes_back = before.is_some_and(|before| now - before < COMES_BACK);
            if self.used.is_none() && !goes_back {
                let (way, _) = me.velocity.with_z(0.0).normalize();
                let scene = level.scene(journey.things());
                let at = [FURTHER_IN, FURTHER_IN / 2.0]
                    .map(|far| me.at + way * far)
                    .into_iter()
                    .find(|&on| scene.place_at(on).is_some())
                    .unwrap_or(me.at);
                self.set_off_from
                    .insert(thing, SetOffFrom { at, again: now });
            }
            if let Some(pressed) = self.things.get_mut(&thing)
                && pressed.what == Use::Press
            {
                let is_first = before.is_none() && !pressed.has_worked;
                match pressed.tried {
                    // What the player tried in vain has opened for the first time: it goes to see
                    // (NAV-6.17).
                    Tried::Yes | Tried::Again if is_first => pressed.tried = Tried::Opened,
                    // It opens without being pressed (NAV-6.3).
                    Tried::No | Tried::Again => pressed.tried = Tried::Yes,
                    Tried::Yes | Tried::Opened => {}
                }
            }
        }
        self.moving = moving;
        if let Some(over) = self.used.take_if(|used| now - used.ended > SETS_OFF) {
            // What it did not set off this time was set off by something else before.
            let set_off = &self.set_off;
            self.moved_by
                .retain(|thing, by| by.still_move(&over, set_off.get(thing).map(|at| at.last)));
        }
        if let Some(used) = self.used {
            let set_off = self.set_off.iter();
            for (&thing, at) in set_off {
                let Some(at) = at.first_since(used.began) else {
                    continue;
                };
                if !self.moved_by.contains_key(&thing) {
                    journey.may_pass(thing);
                }
                let undone = self.moved_by.entry(thing).or_default().learn(used, at);
                if let Some(other) = undone.and_then(|other| self.things.get_mut(&other))
                    && matches!(other.what, Use::Press | Use::Shoot)
                    && other.tried == Tried::Yes
                {
                    other.tried = Tried::Again;
                }
                journey.moved_by_use(thing, at);
            }
        }
        let scene = level.scene(journey.things());
        for (stopper, stop) in journey.stopped_by(now) {
            let still_blocks = match stop.how {
                Hindrance::InTheWay => scene.against(stop.at).contains(&stopper),
                Hindrance::Away(place) => !scene.is_there(place),
            };
            if !still_blocks || self.moving.contains(&stopper) {
                continue;
            }
            let Some(moves_it) = self.moved_by.get(&stopper) else {
                // It goes back to where it was when that opened.
                if let Some(from) = self.set_off_from.get_mut(&stopper)
                    && from.again < stop.when
                    && let Some(place) = scene.place_at(from.at)
                {
                    from.again = now;
                    self.back_to = Some((place, from.at));
                }
                continue;
            };
            let set_off = self.set_off.get(&stopper).map(|at| at.last);
            // To use that again would only have it stand in the way again.
            let others = moves_it.0.values();
            for by in others.filter(|by| !by.has_put_it_there(set_off, now)) {
                let opener = by.used;
                let Some(thing) = self.things.get_mut(&opener.edict) else {
                    continue;
                };
                if thing.used > stop.when {
                    continue;
                }
                // The game makes one door of those that touch (`LinkDoors`, `doors.qc`).
                let bounds = scene.bounds_of(stopper);
                let is_the_same = opener.edict == stopper
                    || bounds.is_some_and(|bounds| bounds.touches(thing.bounds));
                let stopped = scene.place_at(stop.at).map(|place| (place, stop.at));
                if opener.what == Use::Shoot
                    && is_the_same
                    && thing.is_shot_from(stop.from, stopped)
                {
                    continue;
                }
                if opener.edict != stopper {
                    thing.tried = Tried::No;
                }
            }
        }
    }

    /// Whether `thing`, which sets off now, goes back by itself to where it was at rest first:
    /// nothing else has moved it, or it has stood as long as it did when nothing else had
    /// (NAV-6.13).
    fn goes_home(&mut self, level: &Level<'_>, journey: &Journey, thing: EdictNumber) -> bool {
        let at = level.edicts().vector(thing, "origin");
        let home = journey.things().starts_at(thing);
        let is_away = at
            .zip(home)
            .is_some_and(|(at, home)| (at - home).length() > AWAY);
        let Some(set_off) = self.set_off.get(&thing).filter(|_| is_away) else {
            return false;
        };
        let stood = level.world.time() - set_off.last;
        let is_by_itself = self.used.is_none_or(|used| {
            let openers = self.moved_by.get(&thing);
            openers.is_some_and(|openers| openers.have_moved_it(&used))
        });
        let known = self.stand_for.get(&thing).copied();
        if is_by_itself {
            self.stand_for
                .insert(thing, known.map_or(stood, |known| known.min(stood)));
        }
        is_by_itself || known.is_some_and(|known| stood > known - STOOD)
    }

    /// Whether one of the things that move has set off since `when`.
    pub(crate) fn has_set_off_since(&self, when: f64) -> bool {
        self.set_off.values().any(|at| at.last >= when)
    }

    /// The player has found out that something works.
    pub(crate) const fn learns(&mut self) {
        self.has_changed = true;
        self.at_a_loss_since = None;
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

    /// Has the player try once more what it has tried and can use now; false when there is nothing,
    /// or when it has done so for long and learnt nothing.
    pub(crate) fn try_again(&mut self, level: &Level<'_>, journey: &mut Journey) -> bool {
        let now = level.world.time();
        if self.gives_up(now) {
            // A move kept out of its routes for a time may yet lead on.
            return journey.waits_for_a_way(now);
        }
        let mut any = journey.takes_up();
        for (&edict, thing) in &mut self.things {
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

    /// A thing that a player on its way to `goal` knows to send it to a place, and that it has not
    /// gone into yet (NAV-6.7).
    fn not_entered(&self, goal: Goal) -> Option<EdictNumber> {
        let goes_in = matches!(goal, Goal::Exit | Goal::Everywhere);
        let is_left = |(edict, thing): &(&EdictNumber, &Usable)| {
            let is_known = thing.tried == Tried::Yes && thing.has_worked && !thing.is_entered;
            thing.what == Use::Enter && is_known && !self.again.contains(edict)
        };
        let mut things = self.things.iter().filter(|_| goes_in);
        things.find(is_left).map(|(&edict, _)| edict)
    }

    /// Notes what the player goes into by the move `mv`.
    pub(crate) fn enters(&mut self, mv: &Move) {
        let mut things = self.things.values_mut();
        if let Some(thing) =
            things.find(|thing| thing.what == Use::Enter && thing.is_at(mv.end, TOUCHED))
        {
            thing.is_entered = true;
        }
    }

    /// Has the player go into each such thing; false when there is none.
    pub(crate) fn goes_in(&mut self, goal: Goal) -> bool {
        let mut any = false;
        while let Some(edict) = self.not_entered(goal) {
            any = true;
            self.again.insert(edict);
            if let Some(thing) = self.things.get_mut(&edict) {
                thing.tried = Tried::No;
            }
        }
        any
    }

    /// Looks about from where the player is (NAV-6.1). It has the places that it may use what it
    /// sees for the first time from.
    pub(crate) fn look(
        &mut self,
        level: &Level<'_>,
        things: &MovingThings,
        me: &Player,
    ) -> Vec<PlaceId> {
        let scene = level.scene(things);
        self.ridden.extend(me.carried_by);
        let is_there = |(at, _): &(Vec3, f64)| (me.at - *at).length() < FURTHER_IN;
        self.stays = self
            .stays
            .filter(is_there)
            .or_else(|| Some((me.at, level.world.time())));
        if let Some(here) = scene.place_at(me.at).filter(|_| me.on_ground || me.swims) {
            self.sees(&scene, here);
            self.entered.insert(here);
            self.covers(me.at);
        }
        if level.world.time() < self.looks {
            return Vec::new();
        }
        self.looks = level.world.time() + LOOKS;
        if me.swims {
            for place in level.areas.waters_round(me.at) {
                if self.seen.contains(&place) && !self.swum_last.contains(&place) {
                    self.entered.insert(place);
                    self.swum_by.extend(self.left.remove_entry(&place));
                }
            }
        }
        let items = level.edicts().items(EdictNumber::new(level.id.edict()));
        self.has(items, me.at);
        let Some((eye, _)) = level.world.player_view(level.id) else {
            return Vec::new();
        };
        let known: BTreeSet<EdictNumber> = self.things.keys().copied().collect();
        let mut looking = Eye {
            // A line is cast through a game that may change, though this does not.
            world: level.world.copy_to_try(),
            progs: level.progs,
            eye,
        };
        self.look_at_places(level, things, &mut looking);
        for body in level.world.bodies(level.progs) {
            self.look_at(&body, &scene, me.at, &mut looking);
        }
        self.keeps_off_exits(&me.motion);
        for (&edict, thing) in &mut self.things {
            if matches!(thing.what, Use::Exit | Use::Press | Use::Take | Use::Enter) {
                thing.touched_on(level.areas, things, edict);
            }
        }
        let dry = things
            .places()
            .filter_map(|(place, _)| Some((things.thing(place)?, place, scene.middle_of(place)?)));
        for (edict, place, middle) in dry.chain(things.wet()) {
            if !self.seen.contains(&place) {
                continue;
            }
            let Some(bounds) = level.edicts().bounds(edict) else {
                continue;
            };
            let is_ridden = self.ridden.contains(&edict);
            // A lift's number is its button's too when it is both; standing on it is another use.
            let thing = self.things.entry(edict).or_insert_with(|| Usable {
                tried: if is_ridden { Tried::Yes } else { Tried::No },
                has_worked: is_ridden,
                ..Usable::new(Use::Stand, bounds)
            });
            if thing.what == Use::Stand {
                thing.from.insert(place, middle);
            }
        }
        let things = self.things.iter();
        let new = things.filter(|(edict, _)| !known.contains(edict));
        new.flat_map(|(_, thing)| thing.from(self.reach).keys().copied())
            .collect()
    }

    /// The player at `at` has `items` now (NAV-6.5, NAV-6.14).
    fn has(&mut self, items: u32, at: Vec3) {
        // A key that others may need too stays where it lay, so only what the player has shows it.
        let had = self.items.replace(items);
        // What it begins with is nothing that it found.
        let more = items & !had.unwrap_or(items);
        if more == 0 {
            return;
        }
        self.learns();
        for thing in self.things.values_mut() {
            if thing.what == Use::Take && thing.is_at(at, TOUCHES) {
                thing.keys |= more;
            } else if thing.is_locked() && thing.keys & more != 0 {
                thing.tried = Tried::No;
            }
        }
    }

    /// Whether `thing` comes before all else that a player looks for: a door that it has the key
    /// of, or the key of a door that is still locked (NAV-6.14).
    fn comes_first(&self, thing: &Usable) -> bool {
        let items = self.items.unwrap_or(0);
        match thing.what {
            Use::Press => thing.is_locked() && thing.keys & items != 0,
            Use::Take => {
                let is_for = |door: &Usable| door.is_locked() && door.keys & thing.keys != 0;
                thing.keys & !items != 0 && self.things.values().any(is_for)
            }
            Use::Exit | Use::Stand | Use::Enter | Use::Shoot | Use::Cover => false,
        }
    }

    /// Looks at the next of the places that the player has not seen.
    fn look_at_places(&mut self, level: &Level<'_>, things: &MovingThings, looking: &mut Eye<'_>) {
        let scene = level.scene(things);
        let count = things.end(level.areas);
        let mut casts = 0..CASTS;
        for _ in 0..count {
            let n = self.next;
            self.next = n.saturating_add(1);
            if self.next >= count {
                self.next = 0;
            }
            let Some(place) = PlaceId::numbered(n).filter(|place| !self.seen.contains(place))
            else {
                continue;
            };
            let Some(at) = scene
                .middle_of(place)
                .filter(|&at| (at - looking.eye).length() < SIGHT)
            else {
                continue;
            };
            if looking.sees(at, None) {
                self.sees(&scene, place);
            }
            if casts.next().is_none() {
                break;
            }
        }
    }

    /// Whether the player knows the thing `edict` as one to use by `what`.
    fn is(&self, edict: EdictNumber, what: Use) -> bool {
        self.things
            .get(&edict)
            .is_some_and(|thing| thing.what == what)
    }

    /// Looks at `body`, which may be something to use (NAV-6.3).
    fn look_at(&mut self, body: &Body, scene: &Scene<'_>, me: Vec3, looking: &mut Eye<'_>) {
        let edict = EdictNumber::new(body.number);
        let Some(what) = Use::of(body, scene) else {
            // What was taken is there no more, and its edict may be another thing's soon. What was
            // shot has done its work, until it takes damage again.
            if self.is(edict, Use::Take) {
                self.things.remove(&edict);
            } else if self.is(edict, Use::Shoot)
                && let Some(thing) = self.things.get_mut(&edict)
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
            self.things
                .retain(|&n, thing| n != edict || thing.keys != 0 || !has_moved(thing));
        }
        // What is shot at is shot from where it was seen.
        if let Some(thing) = self.things.get_mut(&edict)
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
                .things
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
        if let Some(before) = self.things.get(&edict) {
            thing.tried = before.tried;
            thing.has_worked = before.has_worked;
            thing.keys = before.keys;
            thing.uses = before.uses;
            thing.used = before.used;
        }
        thing.has_moved = has_moved(&thing);
        thing.from = Ground::new(scene.areas, Vec::new()).touched_from(body.abs, thing.under());
        self.things.insert(edict, thing);
    }
}

/// The square of the level that `point` is in.
fn square(point: Vec3) -> [i32; 3] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    point.get().map(|part| (part / SQUARE).floor() as i32)
}

/// A look about from a player's eye.
struct Eye<'a> {
    world: World,
    progs: &'a Progs<'a>,
    eye: Vec3,
}

impl Eye<'_> {
    /// Whether nothing but `edict` is between the eye and `at`.
    fn sees(&mut self, at: Vec3, edict: Option<EdictNumber>) -> bool {
        self.world
            .sight_line(self.progs, self.eye, at)
            .is_ok_and(|hit| hit.point.is_none() || (edict.is_some() && hit.edict == edict))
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

    /// A player's memory of a thing for `what` that it has tried.
    fn of_tried(what: Use, has_worked: bool) -> Memory {
        let mut thing = Usable::new(what, Bounds::at(Vec3::ZERO));
        thing.tried = Tried::Yes;
        thing.has_worked = has_worked;
        let mut memory = Memory::default();
        memory.things.insert(EdictNumber::new(7), thing);
        memory
    }

    // spec NAV-6.7: a player that has been in one spot for 30 seconds gives up on a floor that is
    // no more than that spot, and not in a room that it may go about in
    #[test]
    fn a_player_in_a_pocket_gives_up_sooner() {
        let mut memory = Memory {
            stays: Some((Vec3::ZERO, 10.0)),
            ..Memory::default()
        };
        let pocket = [Vec3::new(40.0, 0.0, 0.0)];
        assert!(!memory.is_hemmed_in(&pocket, 40.0));
        assert!(memory.is_hemmed_in(&pocket, 40.5));
        assert!(!memory.is_hemmed_in(&[pocket[0], Vec3::new(100.0, 0.0, 0.0)], 40.5));
        memory.stays = Some((Vec3::ZERO, 20.0));
        assert!(!memory.is_hemmed_in(&pocket, 40.5), "it has moved since");
    }

    // spec NAV-6.7: a player goes once into a teleporter that it knows to lead somewhere, and only
    // when it looks for the way out or for all there is
    #[test]
    fn a_player_goes_once_into_a_teleporter_it_knows() {
        let mut memory = of_tried(Use::Enter, true);
        assert!(!memory.goes_in(Goal::Anywhere));
        assert!(memory.goes_in(Goal::Exit));
        let thing = EdictNumber::new(7);
        assert_ne!(memory.things[&thing].tried, Tried::Yes);
        memory.things.get_mut(&thing).unwrap().tried = Tried::Yes;
        assert!(!memory.goes_in(Goal::Exit), "once");
        assert!(
            !of_tried(Use::Enter, false).goes_in(Goal::Exit),
            "leads nowhere"
        );
    }

    // spec NAV-6.12: a player that has died goes for its items again, but not for one where it was
    // trapped unless that gave it a key
    #[test]
    fn a_player_leaves_alone_the_items_of_a_pit_it_was_trapped_in() {
        let [pit, hall] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let is_wanted_again = |from: &[PlaceId], keys| {
            let mut memory = of_tried(Use::Take, true);
            memory.trapped_in.insert(pit);
            let item = memory.things.get_mut(&EdictNumber::new(7)).unwrap();
            item.from = from.iter().map(|&place| (place, Vec3::ZERO)).collect();
            item.keys = keys;
            memory.loses_items();
            memory.things[&EdictNumber::new(7)].tried == Tried::No
        };
        assert!(is_wanted_again(&[hall], 0));
        assert!(is_wanted_again(&[pit, hall], 0));
        assert!(!is_wanted_again(&[pit], 0));
        assert!(is_wanted_again(&[pit], 1));
    }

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
        let mut memory = Memory {
            things: BTreeMap::from([
                (near, used(Tried::Again, 2, 10.0)),
                (further, used(Tried::Again, 1, 20.0)),
                (new, used(Tried::No, 3, 30.0)),
            ]),
            ..Memory::default()
        };
        let mut next = || {
            let (edict, _) = memory.wanted_at(here, Vec3::ZERO, Goal::Exit).unwrap();
            memory.sets_out_to_use(edict);
            memory.things.get_mut(&edict).unwrap().tried = Tried::Again;
            edict
        };
        assert_eq!([next(), next(), next()], [new, further, near]);
    }

    // spec NAV-6.13: a lift that a player turns back ten times a second sets off once, and again
    // when it has stood for half a second
    #[test]
    fn what_is_turned_back_again_and_again_goes_on() {
        let mut lift = SetOff {
            last: 1.0,
            before: None,
            stirred: 1.0,
            went_home: None,
        };
        assert!(
            [1.1, 1.2, 1.4, 1.8]
                .into_iter()
                .all(|now| lift.goes_on(now))
        );
        assert!(!lift.goes_on(2.4));
    }

    // spec NAV-6.13: a hatch that shuts by itself while the player uses something else was not
    // moved by that
    #[test]
    fn a_thing_that_goes_home_by_itself_was_moved_by_nothing() {
        let hatch = SetOff {
            last: 13.0,
            before: Some(10.0),
            stirred: 13.0,
            went_home: Some(13.0),
        };
        assert_eq!(hatch.first_since(9.0), Some(10.0));
        assert_eq!(hatch.first_since(12.0), None);
        let sent_home = SetOff {
            went_home: None,
            ..hatch
        };
        assert_eq!(sent_home.first_since(12.0), Some(13.0));
    }

    // spec NAV-6.13: a player knows all that moves a thing, and finds out once each time that one
    // of them has undone what another did
    #[test]
    fn all_that_moves_a_thing_is_known() {
        let [sets, fires] = [33, 83].map(EdictNumber::new);
        let used = |edict, began| LastUse {
            edict,
            what: Use::Press,
            began,
            ended: began,
        };
        let mut openers = Openers::default();
        assert_eq!(openers.learn(used(sets, 1.0), 1.5), None);
        assert_eq!(openers.learn(used(fires, 5.0), 6.0), Some(sets));
        assert_eq!(openers.learn(used(fires, 5.0), 6.0), None);
        assert_eq!(openers.learn(used(sets, 9.0), 9.5), Some(fires));
        assert_eq!(openers.learn(used(sets, 19.0), 19.5), None);
        let took = LastUse {
            what: Use::Take,
            ..used(EdictNumber::new(90), 29.0)
        };
        assert_eq!(openers.learn(took, 29.5), None);
        assert!(openers.0.keys().eq(&[sets, fires]));
        let mut unknown = Openers::default();
        unknown.learn(took, 29.5);
        assert!(unknown.0.contains_key(&took.edict));
    }

    // spec NAV-6.13: two buttons that each move the same door do not send a player to and fro for
    // ever
    #[test]
    fn what_undoes_each_other_is_used_again_three_times() {
        let mut openers = Openers::default();
        let mut presses = (0_u16..20).map(|n| {
            let began = f64::from(n) * 10.0;
            let used = LastUse {
                edict: EdictNumber::new(33 + usize::from(n % 2)),
                what: Use::Press,
                began,
                ended: began,
            };
            openers.learn(used, began + 0.5).is_some()
        });
        assert!(!presses.next().unwrap(), "nothing had moved it before");
        let sent_back = usize::from(REDONE) * 2;
        assert!(presses.by_ref().take(sent_back).all(|is_undone| is_undone));
        assert!(presses.all(|is_undone| !is_undone));
    }

    // spec NAV-6.13: a stair that a button has raised into the way is not raised again before it
    // has sunk, or has stood there for 30 seconds
    #[test]
    fn what_a_button_has_put_in_the_way_is_left_there() {
        let button = EdictNumber::new(38);
        let used = |began| LastUse {
            edict: button,
            what: Use::Press,
            began,
            ended: began + 0.5,
        };
        let mut openers = Openers::default();
        openers.learn(used(1.0), 1.5);
        assert!(openers.0[&button].has_put_it_there(Some(1.5), 11.0));
        assert!(
            !openers.0[&button].has_put_it_there(Some(11.5), 12.0),
            "it has sunk"
        );
        assert!(!openers.0[&button].has_put_it_there(Some(1.5), 31.6));

        openers.learn(used(40.0), 40.5);
        assert!(openers.0[&button].has_put_it_there(Some(40.5), 50.0));
        openers.learn(used(40.0), 43.0);
        assert!(
            !openers.0[&button].has_put_it_there(Some(43.0), 44.0),
            "it has gone back at once"
        );
    }

    // spec NAV-6.13: what a player has used twice in a row, and that moved nothing by it, does not
    // move the thing
    #[test]
    fn what_is_used_in_vain_twice_moves_nothing() {
        let used = |edict, began| LastUse {
            edict: EdictNumber::new(edict),
            what: Use::Press,
            began,
            ended: began + 0.5,
        };
        let mut opener = Opener {
            used: used(7, 10.0),
            moved: 10.2,
            in_vain: 0,
            undone: 0,
        };
        assert!(opener.still_moves(&used(7, 10.0), Some(10.2)));
        // Once may be too soon, and it counts anew when it works again.
        assert!(opener.still_moves(&used(7, 20.0), Some(10.2)));
        assert!(opener.still_moves(&used(7, 30.0), Some(30.0)));
        assert!(opener.still_moves(&used(7, 40.0), Some(30.0)));
        // The use of another thing says nothing about it.
        assert!(opener.still_moves(&used(8, 50.0), Some(30.0)));
        assert!(!opener.still_moves(&used(7, 60.0), Some(30.0)));
    }
}
