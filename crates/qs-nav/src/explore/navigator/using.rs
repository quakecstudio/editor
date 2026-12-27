// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player uses a thing that it has come to, from when it sets out for it over the floor until
//! it has found out what came of it (NAV-6.4, NAV-6.10, NAV-6.16). It covers a part of a floor the
//! same way (NAV-6.6).
//!
//! Implements NAV-6.4, NAV-6.10 and NAV-6.16.

use qs_sim::{EdictNumber, UserCmd};
use qs_units::{Bounds, Vec3};

use crate::explore::causes::LastUse;
use crate::explore::navigator::{Frame, Goal, Navigator};
use crate::explore::usable::{Entry, Reach, Tried, Use};
use crate::motion::attempt::RUN;
use crate::moving::ground::TOUCHES;
use crate::route::floor_run::Step;
use crate::route::planner::Position;

/// How long, in seconds, it waits at most for a thing that it has set going to come to rest.
const GOES_IN: f64 = 1.0;
/// How far to the side of the point that it touches a thing from a player runs straight at the
/// thing: half its width.
const ASIDE: f32 = 16.0;
/// How long a player brakes at most by a thing before it finds out where that leads, in seconds, as
/// a wind may hold it against a wall for good (NAV-6.16).
const COMES_TO_REST: f64 = 1.0;
/// The longest frame that the game runs, in seconds. The player did something else in what is
/// longer.
const LONGEST_FRAME: f64 = 0.1;

/// What a player does where it is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Using {
    Thing(ThingUse),
    /// It runs to `to`, a point of the floor where it has not been, until `until` at most.
    Floor {
        to: Vec3,
        until: f64,
    },
}

/// How far a player is with the use of a thing.
#[derive(Clone, Copy, Debug)]
enum Phase {
    /// It is on its way to it over the floor.
    Approaches,
    /// It is there, and uses it until then at most.
    Uses { until: f64 },
}

impl Phase {
    /// Whether it has used the thing for as long as it does by `now`.
    fn is_over(self, now: f64) -> bool {
        match self {
            Self::Approaches => false,
            Self::Uses { until } => now > until,
        }
    }
}

/// What came of the use of a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// It moved.
    Moved,
    /// It did what the player used it for, and did not move.
    Done,
    Nothing,
}

/// The use of a thing.
#[derive(Clone, Copy, Debug)]
pub(super) struct ThingUse {
    edict: EdictNumber,
    /// Where the thing was as the player set out for it.
    bounds: Bounds,
    what: Use,
    /// Where the player uses it from.
    at: Vec3,
    began: f64,
    phase: Phase,
    /// When the thing began to move, once it has.
    set_off: Option<f64>,
}

impl ThingUse {
    pub(super) const fn edict(&self) -> EdictNumber {
        self.edict
    }
}

impl Navigator {
    /// The edict of what the player shoots at now, if anything (NAV-6.4).
    #[must_use]
    pub fn target(&self) -> Option<EdictNumber> {
        match self.using? {
            Using::Thing(ThingUse {
                edict,
                what: Use::Shoot,
                phase: Phase::Uses { .. },
                ..
            }) => Some(edict),
            Using::Thing(_) | Using::Floor { .. } => None,
        }
    }

    /// Begins to use what the player wants most of what it can use from `here`, `None` when there
    /// is nothing. One that sends it elsewhere it comes to rest by first (NAV-6.16).
    pub(super) fn begin_to_use(&mut self, frame: &Frame<'_>, here: Position) -> Option<Step> {
        let &Frame { level, me, .. } = frame;
        let (edict, thing) = self.memory.wanted_at(
            &self.journey.planner,
            here.place,
            me.at,
            (frame.goal, self.memory.retries.enters_traps(frame.goal)),
        )?;
        let now = level.world.time();
        let from = thing.from(self.memory.usables.reach);
        let at = from.get(&here.place).copied().unwrap_or(me.at);
        let mut phase = Phase::Approaches;
        if thing.what == Use::Enter {
            let entered = thing.entered(here.place, at);
            let slides = !me.is_at_rest() && !me.is_in_the_air();
            if slides && thing.braked < COMES_TO_REST {
                if let Some(thing) = self.memory.usables.by_edict.get_mut(&edict) {
                    thing.braked += frame.lasts.min(LONGEST_FRAME);
                }
                return Some(Step::Go(me.stops(&level.map.areas)));
            }
            if !(thing.has_worked && self.journey.try_known_way_in(level, &entered)) {
                self.journey.begin_to_find_out(level, entered);
            }
            phase = Phase::Uses {
                until: now + thing.what.lasts(),
            };
        }
        self.using = Some(Using::Thing(ThingUse {
            edict,
            bounds: thing.bounds,
            what: thing.what,
            at,
            began: now,
            phase,
            set_off: None,
        }));
        self.memory.usables.note_set_out(edict);
        Some(Step::Go(UserCmd::default()))
    }

    /// Begins to run to a part of the floor where the player has not been, `None` when it does not
    /// or none is left (NAV-6.6).
    pub(super) fn begin_to_cover(&mut self, frame: &Frame<'_>, here: Position) -> Option<Step> {
        let now = frame.level.world.time();
        if !self.memory.covers_floors(frame.goal, now) {
            return None;
        }
        let to = self.memory.left_on(here.place, here.at)?;
        self.using = Some(Using::Floor {
            to,
            until: now + frame.me.runs_to(to) + Use::Cover.lasts(),
        });
        Some(Step::Go(UserCmd::default()))
    }

    /// The command that goes on with what the player uses, `None` when that is nothing or is over
    /// (NAV-6.4).
    pub(super) fn go_on_using(&mut self, frame: &Frame<'_>) -> Option<UserCmd> {
        // What goes on puts itself back.
        match self.using.take()? {
            Using::Floor { to, until } => self.go_on_covering(frame, to, until),
            Using::Thing(using) => {
                let bounds = self.memory.usables.by_edict.get(&using.edict);
                let is_elsewhere = bounds.map(|thing| thing.bounds) != Some(using.bounds);
                match using.what {
                    Use::Take if is_elsewhere => None,
                    Use::Enter => self.go_on_entering(frame, using),
                    Use::Exit | Use::Press | Use::Stand | Use::Take | Use::Shoot | Use::Cover => {
                        self.go_on_with_thing(frame, using)
                    }
                }
            }
        }
    }

    /// Runs on to `to`. The player has been there once it is, or cannot come there.
    fn go_on_covering(&mut self, frame: &Frame<'_>, to: Vec3, until: f64) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let step = self.journey.over_floor(level, me, to);
        let is_over = level.world.time() > until || me.is_in_the_air();
        match step {
            Step::Go(command) if !is_over => {
                self.using = Some(Using::Floor { to, until });
                Some(command)
            }
            Step::Go(_) | Step::Arrived | Step::NoWay => {
                self.memory.note_been(to);
                None
            }
        }
    }

    /// Goes on finding out where a thing leads, and goes in or not (NAV-6.10, NAV-6.16).
    fn go_on_entering(&mut self, frame: &Frame<'_>, using: ThingUse) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        // It goes in at once where it has not been yet.
        let goes_on = matches!(frame.goal, Goal::Exit | Goal::Everywhere);
        let seen = &self.memory.seen;
        let is_wanted = |to| goes_on && !seen.has_entered(to);
        let Some(finding) = self.journey.find_out(level, is_wanted) else {
            self.using = Some(Using::Thing(using));
            return Some(me.stops(&level.map.areas));
        };
        let here = level.scene(self.journey.things()).place_at(me.at)?;
        let thing = self.memory.usables.by_edict.get_mut(&using.edict)?;
        let entry = thing.entry(finding);
        if entry == Entry::Waits && !using.phase.is_over(level.world.time()) {
            self.journey
                .begin_to_find_out(level, thing.entered(here, using.at));
            self.using = Some(Using::Thing(using));
            return Some(me.stops(&level.map.areas));
        }
        if entry != Entry::GoesIn {
            self.journey.drop_trial();
        }
        thing.has_been_tried(finding);
        None
    }

    /// Goes on with a thing that the player runs at, over or on to, or shoots at (NAV-6.4).
    fn go_on_with_thing(&mut self, frame: &Frame<'_>, mut using: ThingUse) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let ThingUse { edict, what, .. } = using;
        let now = level.world.time();
        let is_moving = level.edicts().is_moving(edict);
        if is_moving && matches!(what, Use::Press | Use::Shoot) {
            // A button sets off what it opens only once it is all the way in (NAV-6.4).
            let set_off = *using.set_off.get_or_insert(now);
            if now - set_off < GOES_IN {
                self.using = Some(Using::Thing(using));
                return Some(me.stops(&level.map.areas));
            }
        }
        let is_done = what.is_done(level, edict);
        let moves = is_moving || using.set_off.is_some();
        let is_touched = what == Use::Take && self.memory.usables.is_touched(edict, me);
        if matches!(using.phase, Phase::Uses { .. }) || is_touched || moves {
            self.memory.causes.note_use(LastUse {
                edict,
                what,
                began: using.began,
                ended: now,
            });
        }
        let is_over = is_done || using.phase.is_over(now);
        if is_over || is_touched || (moves && what != Use::Exit) {
            let outcome = if moves {
                Outcome::Moved
            } else if is_done {
                Outcome::Done
            } else {
                Outcome::Nothing
            };
            self.note_tried(frame, edict, outcome);
            if is_touched {
                // What it has now it sees before it chooses what is next.
                self.memory.look_now();
                return Some(UserCmd::default());
            }
            return None;
        }
        let command = self.run_at(frame, &mut using);
        self.using = Some(Using::Thing(using));
        command
    }

    /// The player is done with the thing `edict`, and that was the `outcome`.
    fn note_tried(&mut self, frame: &Frame<'_>, edict: EdictNumber, outcome: Outcome) {
        let &Frame { level, me, .. } = frame;
        let reach = self.memory.usables.reach;
        let Some(thing) = self.memory.usables.by_edict.get_mut(&edict) else {
            return;
        };
        thing.tried = Tried::Yes;
        thing.used = level.world.time();
        // A door that opens each time is news once.
        let works = !thing.has_worked && outcome != Outcome::Nothing;
        thing.has_worked |= works;
        if thing.what == Use::Press && outcome != Outcome::Moved {
            thing.keys = level.edicts().items(edict);
        }
        if thing.what == Use::Shoot && reach != Reach::Melee && !works {
            thing.miss_from(me.at);
        }
        if works {
            self.memory.retries.note_news();
        }
    }

    /// The command that takes the player over the floor to where it uses the thing, and then
    /// straight at it.
    fn run_at(&mut self, frame: &Frame<'_>, using: &mut ThingUse) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let thing = self.memory.usables.by_edict.get(&using.edict)?;
        // One that it runs against or over it may come to before it is where it meant to touch it.
        let nearest = me.at.max(thing.bounds.mins()).min(thing.bounds.maxs());
        let is_beside = (nearest - me.at).with_z(0.0).length() <= TOUCHES + 1.0
            && matches!(using.what, Use::Press | Use::Exit | Use::Take);
        if matches!(using.phase, Phase::Approaches) {
            if !is_beside && let Step::Go(command) = self.journey.over_floor(level, me, using.at) {
                return Some(command);
            }
            using.phase = Phase::Uses {
                until: level.world.time() + using.what.lasts(),
            };
        }
        if using.what == Use::Stand {
            return Some(me.keeps_to(using.at));
        }
        // First to where it is touched from, then straight at it: its middle may be far along it.
        if using.what == Use::Shoot {
            return Some(me.stops(&level.map.areas));
        }
        let middle = thing.bounds.mins().midpoint(thing.bounds.maxs());
        let there = (using.at - me.at).with_z(0.0);
        let at_it = (nearest - me.at).with_z(0.0);
        let (toward, far) = at_it.normalize();
        let aside = (there - toward * there.dot(toward)).length();
        // Against the wall beside a thing that is flush with it, the wall stops the player.
        let is_before = |at: Vec3| level.map.areas.is_open_into(thing.bounds, at);
        let is_blocked = using.what == Use::Press && !is_before(me.at) && is_before(using.at);
        let way = if !is_beside || aside >= ASIDE || is_blocked {
            there
        } else if far > 0.0 {
            at_it
        } else {
            (middle - me.at).with_z(0.0)
        };
        Some(UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUN,
            ..UserCmd::default()
        })
    }
}
