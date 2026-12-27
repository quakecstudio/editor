// SPDX-License-Identifier: GPL-3.0-or-later

//! What sets each thing that moves off, as far as a player has found out (NAV-6.13): it used
//! something, and then a door opened. So when a door that has shut again stops it, it knows what to
//! use again.
//!
//! Implements NAV-6.13 and NAV-6.17.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::usable::{Tried, Use};
use crate::explore::usables::Usables;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::scene::Hindrance;
use crate::route::journey::Journey;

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
/// How long after a thing set off a player waits for it to open a way, in seconds.
pub(crate) const COMES_BACK: f64 = 10.0;
/// How much further on than where a player was as a thing set off it goes to set that off again:
/// its width, as it had only come to the edge of what it touched.
const FURTHER_IN: f32 = 32.0;
/// How long, in seconds, a thing stays at most where another has moved it before it goes back by
/// itself.
const GOES_BACK: f64 = 30.0;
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
    fn note_moved(&mut self, used: LastUse, at: f64) -> Option<EdictNumber> {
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

/// What a player knows of what moves the things that move, by their edicts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Causes {
    /// What the player has used last.
    used: Option<LastUse>,
    /// What moved each of them.
    moved_by: BTreeMap<EdictNumber, Openers>,
    /// Those that moved when it last looked, and when each that has moved set off last.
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
}

impl Causes {
    /// Where the player goes back to, to set off again what has come back into its way.
    pub(crate) const fn back_to(&self) -> Option<(PlaceId, Vec3)> {
        self.back_to
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn note_been(&mut self, at: Vec3) {
        self.back_to.take_if(|&mut (_, back)| back == at);
    }

    /// The player uses a thing, or has.
    pub(crate) const fn note_use(&mut self, used: LastUse) {
        self.used = Some(used);
    }

    /// Whether `thing` stands where something that the player used has moved it, other than itself
    /// (NAV-6.14).
    pub(crate) fn is_moved_by_use(&self, thing: EdictNumber, now: f64) -> bool {
        let set_off = self.set_off.get(&thing).map(|set_off| set_off.last);
        self.moved_by.get(&thing).is_some_and(|by| {
            by.0.values()
                .any(|by| by.used.edict != thing && by.has_put_it_there(set_off, now))
        })
    }

    /// Whether one of the things that move has set off since `when`.
    pub(crate) fn has_set_off_since(&self, when: f64) -> bool {
        self.set_off.values().any(|at| at.last >= when)
    }

    /// Notes what the thing that the player used last sets off, and has it use a thing again when
    /// what that moves has stopped it since, as a door that has shut again (NAV-6.13).
    pub(crate) fn note(
        &mut self,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        usables: &mut Usables,
    ) {
        let now = level.world.time();
        let moving: BTreeSet<EdictNumber> = level.scene(journey.things()).moving().collect();
        let set_off_now: Vec<EdictNumber> = moving.difference(&self.moving).copied().collect();
        for thing in set_off_now {
            let set_off = self.set_off.get_mut(&thing);
            if !set_off.is_some_and(|at| at.goes_on(now)) {
                self.note_set_off(thing, level, journey, me, usables);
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
            self.note_moved_by(used, journey, usables);
        }
        self.open_again(level, journey, usables);
    }

    /// The thing `thing` sets off now.
    fn note_set_off(
        &mut self,
        thing: EdictNumber,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        usables: &mut Usables,
    ) {
        let now = level.world.time();
        // What it kept the player from may be open for a while now.
        journey.note_set_off(thing, now);
        let before = self.set_off.get(&thing).map(|set_off| set_off.last);
        let went_home = self.is_going_home(level, journey, thing).then_some(now);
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
        if let Some(pressed) = usables.by_edict.get_mut(&thing)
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

    /// What has set off since the player began to use what it has `used` last was moved by that.
    fn note_moved_by(&mut self, used: LastUse, journey: &mut Journey, usables: &mut Usables) {
        let set_off = self.set_off.iter();
        for (&thing, at) in set_off {
            let Some(at) = at.first_since(used.began) else {
                continue;
            };
            if !self.moved_by.contains_key(&thing) {
                journey.note_movable(thing);
            }
            let undone = self.moved_by.entry(thing).or_default().note_moved(used, at);
            if let Some(other) = undone.and_then(|other| usables.by_edict.get_mut(&other))
                && matches!(other.what, Use::Press | Use::Shoot)
                && other.tried == Tried::Yes
            {
                other.tried = Tried::Again;
            }
            journey.note_moved_by_use(thing, at);
        }
    }

    /// Has the player use again what moves each thing that stopped it since: for one that it moved
    /// itself the thing that it used then, and for another the place where it was then.
    fn open_again(&mut self, level: &Level<'_>, journey: &Journey, usables: &mut Usables) {
        let now = level.world.time();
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
                let Some(thing) = usables.by_edict.get_mut(&opener.edict) else {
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
    fn is_going_home(&mut self, level: &Level<'_>, journey: &Journey, thing: EdictNumber) -> bool {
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
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use super::*;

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
        assert_eq!(openers.note_moved(used(sets, 1.0), 1.5), None);
        assert_eq!(openers.note_moved(used(fires, 5.0), 6.0), Some(sets));
        assert_eq!(openers.note_moved(used(fires, 5.0), 6.0), None);
        assert_eq!(openers.note_moved(used(sets, 9.0), 9.5), Some(fires));
        assert_eq!(openers.note_moved(used(sets, 19.0), 19.5), None);
        let took = LastUse {
            what: Use::Take,
            ..used(EdictNumber::new(90), 29.0)
        };
        assert_eq!(openers.note_moved(took, 29.5), None);
        assert!(openers.0.keys().eq(&[sets, fires]));
        let mut unknown = Openers::default();
        unknown.note_moved(took, 29.5);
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
            openers.note_moved(used, began + 0.5).is_some()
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
        openers.note_moved(used(1.0), 1.5);
        assert!(openers.0[&button].has_put_it_there(Some(1.5), 11.0));
        assert!(
            !openers.0[&button].has_put_it_there(Some(11.5), 12.0),
            "it has sunk"
        );
        assert!(!openers.0[&button].has_put_it_there(Some(1.5), 31.6));

        openers.note_moved(used(40.0), 40.5);
        assert!(openers.0[&button].has_put_it_there(Some(40.5), 50.0));
        openers.note_moved(used(40.0), 43.0);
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
