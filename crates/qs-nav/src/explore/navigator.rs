// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player knows of a level, and where it goes to find out more (NAV-6). It knows the places
//! and the things that it has had in sight. It goes to the nearest place that it has not seen, or
//! thing that it has not tried, until it sees a way out of the level, and then it goes there.
//!
//! Implements NAV-6.

use std::collections::BTreeMap;

use qs_sim::{EdictNumber, UserCmd};
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::explore::memory::{COMES_BACK, LastUse, Memory};
use crate::explore::usable::{Entry, Reach, Tried, Use};
use crate::motion::attempt::RUN;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moves::level_map::LevelMap;
use crate::moving::ground::{TOUCHES, UNDER};
use crate::moving::scene::Scene;
use crate::route::floor_run::Step;
use crate::route::journey::{Journey, LevelEnd};
use crate::route::planner::{Choice, Planner, Position, Risk};

/// How long, in seconds, it waits at most for a thing that it has set going to come to rest.
const GOES_IN: f64 = 1.0;
/// How far to the side of the point that it touches a thing from a player runs straight at the
/// thing: half its width.
const ASIDE: f32 = 16.0;
/// How long a player brakes at most by a thing before it finds out where that leads, in seconds, as
/// a wind may hold it against a wall for good (NAV-6.16).
const COMES_TO_REST: f64 = 1.0;
/// The longest frame that the game runs, in seconds. The player did something else in what is longer.
const LONGEST_FRAME: f64 = 0.1;

/// A thing that a player uses, or is on its way to over the floor.
#[derive(Clone, Copy, Debug)]
struct CurrentUse {
    /// The edict of the thing, `None` for a floor.
    edict: Option<EdictNumber>,
    /// Where the thing was as the player set out for it.
    bounds: Option<Bounds>,
    what: Use,
    at: Vec3,
    began: f64,
    /// Until when it uses the thing, once it is there.
    until: Option<f64>,
    /// When the thing began to move, once it has.
    set_off: Option<f64>,
}

/// Where a player goes (NAV-6.8). It looks for the way to a goal that it knows no way to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Out of the level.
    Exit,
    /// To this point on a floor.
    Place(Vec3),
    /// To what it has not seen or used yet, but not out of the level.
    Anywhere,
    /// As [`Goal::Anywhere`], and also where the player knows no way back from, as a pit.
    Everywhere,
}

/// A player that finds its way through a level it has not seen (NAV-6): each frame, what it does
/// next to come to its [`Goal`].
#[derive(Clone)]
pub struct Navigator {
    journey: Journey,
    memory: Memory,
    using: Option<CurrentUse>,
    /// When it was asked last what to do.
    last: f64,
}

impl core::fmt::Debug for Navigator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Navigator")
            .field("known", &self.known())
            .field("using", &self.using)
            .finish_non_exhaustive()
    }
}

impl Navigator {
    /// A player that has just come into the level of `map`, in a game that moves it as `me` has it.
    #[must_use]
    pub fn new(map: &LevelMap, me: &Player) -> Self {
        Self {
            journey: Journey::new(map.moves_for(&me.motion)),
            memory: Memory::default(),
            using: None,
            last: 0.0,
        }
    }

    /// The player's weapon has `reach` from now on.
    pub const fn set_reach(&mut self, reach: Reach) {
        self.memory.reach = reach;
    }

    /// The player has died, and with it what it was doing and the items that it had: it goes for
    /// them again where they still are, and knows the level as before (NAV-6.12).
    pub fn dies(&mut self) {
        self.journey.dies();
        self.using = None;
        for thing in self.memory.things.values_mut() {
            thing.braked = 0.0;
        }
        self.memory.at_a_loss_since = None;
        self.memory.stays = None;
        self.memory.loses_items();
        // It would go back to what it tried again where it was trapped, and be trapped once more.
        for edict in std::mem::take(&mut self.memory.again) {
            if let Some(thing) = self.memory.things.get_mut(&edict) {
                thing.tried = Tried::Yes;
            }
        }
    }

    /// The player looks about without going anywhere, as it does at each [`Navigator::step`]
    /// (NAV-6.1).
    pub fn look(&mut self, level: Level<'_>) {
        if let Some(me) = level.player() {
            self.looks(&level, &me);
        }
    }

    /// The player goes back, before it gives up, to what did nothing when it tried it, as it does
    /// when it has found out that something works (NAV-6.5).
    pub const fn tries_again(&mut self) {
        self.memory.learns();
        self.memory.looks = 0.0;
        self.journey.looks_now();
    }

    /// The places that a player touches what is in `bounds` from, with a point in each, on the
    /// world's floors and on the things that are there now (NAV-6.3).
    #[must_use]
    pub fn touches(&self, level: Level<'_>, bounds: Bounds) -> BTreeMap<PlaceId, Vec3> {
        let scene = level.scene(self.journey.things());
        scene.ground().touched_from(bounds, UNDER)
    }

    /// Whether a player may stand or swim at `point`, now or once a thing that it has seen there is
    /// back (NAV-6.19).
    #[must_use]
    pub fn is_place(&self, level: Level<'_>, point: Vec3) -> bool {
        level
            .scene(self.journey.things())
            .place_ever_at(point)
            .is_some()
    }

    /// The middles of the places that the player has seen and that are there now.
    pub fn places_seen<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.things());
        let seen = self.memory.seen.iter();
        seen.filter_map(move |&place| scene.middle_of(place))
    }

    /// The middles of the places on things that move, those that are there now (NAV-5.3).
    pub fn places_on_things<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.things());
        let places = self.journey.things().places();
        places.filter_map(move |(place, _)| scene.middle_of(place))
    }

    /// How many places the player has seen, and how many squares of the level it has been in.
    #[must_use]
    pub fn known(&self) -> (usize, usize) {
        (self.memory.seen.len(), self.memory.been.len())
    }

    /// The middle of one of the places that the player has seen, the one numbered `n` of them,
    /// `None` when it has seen fewer or that one is not there now (NAV-6.11).
    #[must_use]
    pub fn place_seen(&self, level: Level<'_>, n: usize) -> Option<Vec3> {
        let &place = self.memory.seen.iter().nth(n)?;
        level.scene(self.journey.things()).middle_of(place)
    }

    /// How long the way to each of `points` is that the player of `level` knows, in the units that
    /// it runs in as long, `None` for one that it knows no way to (NAV-6.9). It looks about first.
    pub fn ways_to(&mut self, level: Level<'_>, points: &[Vec3]) -> Vec<Option<f32>> {
        let Some(me) = level.player() else {
            return vec![None; points.len()];
        };
        self.looks(&level, &me);
        let scene = level.scene(self.journey.things());
        let Some(place) = scene.place_at(me.at) else {
            return vec![None; points.len()];
        };
        let here = Position { place, at: me.at };
        let lengths = self
            .journey
            .planner
            .lengths(&scene, here, |place| self.memory.seen.contains(&place));
        let to = |&point: &Vec3| {
            let &(length, at) = lengths.get(&scene.place_ever_at(point)?)?;
            Some(length + (point - at).with_z(0.0).length())
        };
        points.iter().map(to).collect()
    }

    /// What the player of `level` does this frame to come to `goal` (NAV-6.2). It has no way when
    /// it has been everywhere that it can and tried all it has seen.
    pub fn step(&mut self, level: Level<'_>, goal: Goal) -> Step {
        let Some(me) = level.player() else {
            return Step::NoWay;
        };
        let last = std::mem::replace(&mut self.last, level.world.time());
        self.journey.on_level_end(match goal {
            Goal::Exit => LevelEnd::Taken,
            Goal::Place(_) | Goal::Anywhere | Goal::Everywhere => LevelEnd::KeptOut,
        });
        self.looks(&level, &me);
        let stands = match goal {
            Goal::Place(at) => {
                let place = level.scene(self.journey.things()).place_ever_at(at);
                place.map(|place| (place, at))
            }
            Goal::Exit | Goal::Anywhere | Goal::Everywhere => None,
        };
        self.journey.goes_to(stands);
        let command = self.uses(&level, &me, goal);
        // What that set off counts before the player chooses where to go (NAV-6.13).
        self.memory.opens(&level, &mut self.journey, &me);
        if let Some(command) = command {
            return Step::Go(command);
        }
        let memory = &self.memory;
        let choose =
            |planner: &Planner, scene: &Scene<'_>, here| memory.choose(planner, scene, here, goal);
        if let Some(command) = self.journey.advance(&level, &me, &choose) {
            if let Some(mv) = self.journey.is_sent_by() {
                self.memory.enters(mv);
            }
            return Step::Go(command);
        }
        // Where it is may be where it wants to be.
        let scene = level.scene(self.journey.things());
        let Some(here) = scene.place_at(me.at) else {
            return if self.memory.gives_up(level.world.time()) {
                Step::NoWay
            } else {
                Step::Go(UserCmd::default())
            };
        };
        if let Goal::Place(to) = goal
            && scene.place_ever_at(to) == Some(here)
            && !self.journey.planner.is_kept_from(
                &scene,
                Position {
                    place: here,
                    at: me.at,
                },
                to,
            )
        {
            return match self.journey.over_floor(&level, &me, to) {
                // It looks for what lets it by next.
                Step::NoWay => Step::Go(me.stops(&level.map.areas)),
                step => step,
            };
        }
        if let Some((edict, thing)) = self.memory.wanted_at(here, me.at, goal) {
            let now = level.world.time();
            let from = thing.from(self.memory.reach);
            let at = from.get(&here).copied().unwrap_or(me.at);
            let mut until = None;
            if thing.what == Use::Enter {
                let entered = thing.entered(here, at);
                let slides = !me.is_at_rest() && !me.is_in_the_air();
                if slides && thing.braked < COMES_TO_REST {
                    if let Some(thing) = self.memory.things.get_mut(&edict) {
                        thing.braked += (now - last).min(LONGEST_FRAME);
                    }
                    return Step::Go(me.stops(&level.map.areas));
                }
                if !(thing.has_worked && self.journey.enters(&level, &entered)) {
                    self.journey.finds_out(&level, entered);
                }
                until = Some(now + thing.what.lasts());
            }
            self.using = Some(CurrentUse {
                edict: Some(edict),
                bounds: Some(thing.bounds),
                what: thing.what,
                at,
                began: now,
                until,
                set_off: None,
            });
            self.memory.sets_out_to_use(edict);
            return Step::Go(UserCmd::default());
        }
        if self.memory.goes_back(&mut self.journey) || self.memory.goes_in(goal) {
            return Step::Go(UserCmd::default());
        }
        let now = level.world.time();
        if self.memory.covers_more(goal, now)
            && let Some(at) = self.memory.left_on(here, me.at)
        {
            self.using = Some(CurrentUse {
                edict: None,
                bounds: None,
                what: Use::Cover,
                at,
                began: now,
                until: Some(now + me.runs_to(at) + Use::Cover.lasts()),
                set_off: None,
            });
            return Step::Go(UserCmd::default());
        }
        // It may itself hold up the lift that it is to go by.
        if let Some(command) = self.stands_clear(&level, &me) {
            return Step::Go(command);
        }
        match goal {
            Goal::Exit | Goal::Everywhere => {}
            // It has seen what there is, and may only have to wait for a door or a lift.
            Goal::Place(_) if self.waits(now) => return Step::Go(me.stops(&level.map.areas)),
            Goal::Place(_) | Goal::Anywhere => return Step::NoWay,
        }
        let scene = level.scene(self.journey.things());
        let is_hemmed_in = !me.swims && self.memory.is_hemmed_in(&scene.points_over(here), now);
        if let Some(command) = self.journey.breaks_out(&level, &me) {
            return Step::Go(command);
        }
        if !is_hemmed_in
            && (self.memory.try_again(&level, &mut self.journey) || self.memory.goes_over_water())
        {
            return Step::Go(UserCmd::default());
        }
        let scene = level.scene(self.journey.things());
        let here = Position {
            place: here,
            at: me.at,
        };
        let seen = |place| self.memory.seen.contains(&place);
        let left = self.journey.planner.lengths(&scene, here, seen);
        self.memory.trapped_in.extend(left.into_keys());
        Step::NoWay
    }

    /// The command of a player with no way on that is where a thing that moves comes to: it goes
    /// where none does, as from under a lift that would not come down on it, on the floor that it
    /// is on or else on another (NAV-6.18). `None` when it is there, or has no way there.
    fn stands_clear(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let scene = level.scene(self.journey.things());
        let is_clear = |at: Vec3| !scene.is_in_the_way_of_a_thing(at);
        let far = |at: &Vec3| (*at - me.at).length();
        let here = scene.place_at(me.at).filter(|_| !is_clear(me.at));
        let clear = here.and_then(|here| {
            let points = scene.points_over(here).into_iter();
            points
                .filter(|&at| is_clear(at))
                .min_by(|a, b| far(a).total_cmp(&far(b)))
        });
        if let Some(Step::Go(command)) = clear.map(|at| self.journey.over_floor(level, me, at)) {
            return Some(command);
        }
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Position| {
            if !scene.is_in_the_way_of_a_thing(here.at) {
                return Choice::Here;
            }
            let is_clear = |there: Position| {
                let middle = scene.middle_of(there.place);
                there.place != here.place
                    && middle.is_some_and(|at| !scene.is_in_the_way_of_a_thing(at))
            };
            Choice::of(planner.route(scene, here, Risk::Return, is_clear, |_| true))
        };
        self.journey.advance(level, me, &choose)
    }

    /// Whether a way may open by itself soon: a move is kept out for a time only, or something that
    /// moves set off a short time ago, as a lift that comes back (NAV-6.18).
    fn waits(&mut self, now: f64) -> bool {
        self.journey.waits_for_a_way(now)
            || (self.memory.has_set_off_since(now - COMES_BACK) && !self.memory.gives_up(now))
    }

    /// The player looks about, when it is time to (NAV-5.2, NAV-6.1).
    fn looks(&mut self, level: &Level<'_>, me: &Player) {
        self.journey.look(level, me);
        let new = self.memory.look(level, self.journey.things(), me);
        self.journey.planner.goals.has_more_at(&new);
    }

    /// The edict of what the player shoots at now, if anything (NAV-6.4).
    #[must_use]
    pub fn target(&self) -> Option<EdictNumber> {
        self.using
            .filter(|using| using.what == Use::Shoot && using.until.is_some())
            .and_then(|using| using.edict)
    }

    /// The command that goes on with using a thing, `None` when none is used or that is over
    /// (NAV-6.4).
    fn uses(&mut self, level: &Level<'_>, me: &Player, goal: Goal) -> Option<UserCmd> {
        let using = self.using?;
        let is_done = using.edict.is_some_and(|n| using.what.is_done(level, n));
        let now = level.world.time();
        let is_over = is_done || using.until.is_some_and(|until| now > until);
        let Some(edict) = using.edict else {
            let Step::Go(command) = self.journey.over_floor(level, me, using.at) else {
                self.using = None;
                self.memory.covers(using.at);
                return None;
            };
            if is_over || me.is_in_the_air() {
                self.using = None;
                self.memory.covers(using.at);
                return None;
            }
            return Some(command);
        };
        let bounds = self.memory.things.get(&edict).map(|thing| thing.bounds);
        if using.what == Use::Take && bounds != using.bounds {
            self.using = None;
            return None;
        }
        if using.what == Use::Enter {
            // It goes in at once where it has not been yet.
            let goes_on = matches!(goal, Goal::Exit | Goal::Everywhere);
            let entered = &self.memory.entered;
            let is_wanted = |to| goes_on && !entered.contains(&to);
            let Some(finding) = self.journey.found_out(level, is_wanted) else {
                return Some(me.stops(&level.map.areas));
            };
            let here = level.scene(self.journey.things()).place_at(me.at);
            let thing = self.memory.things.get_mut(&edict);
            if let Some((thing, here)) = thing.zip(here) {
                let entry = thing.entry(finding);
                if entry == Entry::Waits && !is_over {
                    self.journey.finds_out(level, thing.entered(here, using.at));
                    return Some(me.stops(&level.map.areas));
                }
                if entry != Entry::GoesIn {
                    self.journey.stays();
                }
                thing.has_been_tried(finding);
            }
            self.using = None;
            return None;
        }
        let is_moving = level.edicts().is_moving(edict);
        if is_moving && matches!(using.what, Use::Press | Use::Shoot) {
            // A button sets off what it opens only once it is all the way in (NAV-6.4).
            let set_off = using.set_off.unwrap_or(now);
            if now - set_off < GOES_IN {
                self.using = Some(CurrentUse {
                    set_off: Some(set_off),
                    ..using
                });
                return Some(me.stops(&level.map.areas));
            }
        }
        let moves = is_moving || using.set_off.is_some();
        let is_touched = using.what == Use::Take && self.memory.is_touched(edict, me);
        if using.until.is_some() || is_touched || moves {
            self.memory.used = Some(LastUse {
                edict,
                what: using.what,
                began: using.began,
                ended: now,
            });
        }
        if is_over || is_touched || (moves && using.what != Use::Exit) {
            if let Some(thing) = self.memory.things.get_mut(&edict) {
                thing.tried = Tried::Yes;
                thing.used = now;
                // A door that opens each time is news once.
                let works = !thing.has_worked && (moves || is_done);
                thing.has_worked |= works;
                if thing.what == Use::Press && !moves {
                    thing.keys = level.edicts().items(edict);
                }
                if thing.what == Use::Shoot && self.memory.reach != Reach::Melee && !works {
                    thing.miss_from(me.at);
                }
                if works {
                    self.memory.learns();
                }
            }
            self.using = None;
            if is_touched {
                // What it has now it sees before it chooses what is next.
                self.memory.looks = 0.0;
                return Some(UserCmd::default());
            }
            return None;
        }
        // One that it runs against or over it may come to before it is where it meant to touch it.
        let thing = self.memory.things.get(&edict)?;
        let nearest = me.at.max(thing.bounds.mins()).min(thing.bounds.maxs());
        let is_beside = (nearest - me.at).with_z(0.0).length() <= TOUCHES + 1.0
            && matches!(using.what, Use::Press | Use::Exit | Use::Take);
        if using.until.is_none() {
            if !is_beside && let Step::Go(command) = self.journey.over_floor(level, me, using.at) {
                return Some(command);
            }
            self.using = Some(CurrentUse {
                until: Some(now + using.what.lasts()),
                ..using
            });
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
