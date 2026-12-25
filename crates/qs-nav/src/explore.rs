// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player knows of a level, and where it goes to find out more (NAV-6). It knows the places and the
//! things that it has had in sight. It goes to the nearest place that it has not seen, or thing that it
//! has not tried, until it sees a way out of the level, and then it goes there.
//!
//! Implements NAV-6.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::Progs;
use qs_sim::{Body, EdictNumber, Motion, QcValue, UserCmd, World};
use qs_units::{Bounds, Vec3};

use crate::areas::{Areas, PlaceId};
use crate::journey::{Bar, Choice, Dares, Finding, Journey, LOOKS, Level, LevelEnd, Stand, Step};
use crate::making::{Mover, RUN};
use crate::movers::{Ground, Rests, SOLID_BSP, is_moving};
use crate::moves::{Lands, Move, Travel};

/// The most places a look is cast at.
const CASTS: usize = 256;
/// How far a player sees a place, in units.
const SIGHT: f32 = 2048.0;
/// `SOLID_TRIGGER`.
const SOLID_TRIGGER: f32 = 1.0;
/// The class of what ends a level, in each of the games.
const EXIT: &[u8] = b"trigger_changelevel";
/// The classes of what sends a player elsewhere, in each of the games.
const SENDS: [&[u8]; 2] = [b"trigger_teleport", b"trigger_push"];
/// How much higher than it stands a player's box is at the top of a jump, and a little less.
const JUMPS: f32 = 40.0;
/// How far to the side of a thing's box a player's origin is as it touches it, and a little more.
const TOUCHES: f32 = 20.0;
/// How far to the side of it a player's origin is with its box in it.
const TOUCHED: f32 = 15.0;
/// How far under and over a thing's box a player's origin is as it touches it.
const UNDER: f32 = 32.0;
const OVER: f32 = 24.0;
/// How far under a thing's box a player's origin is as it strikes it from beside it: the 64 units that
/// `W_FireAxe` reaches, less what the thing is off to the side, from 16 over the origin.
const STRIKES: f32 = 60.0;
/// How far apart the points round a thing that a player may touch it from are.
const APART: f32 = 12.0;
/// The most of those points along one side.
const POINTS: u16 = 24;
/// The side of the squares that a player goes over a level by.
const SQUARE: f32 = 64.0;
/// How long, in seconds, a player runs at a thing to touch it, and stands on one to be taken along.
const PRESSES: f64 = 1.5;
const STANDS: f64 = 3.0;
/// How long, in seconds, a player tries again and again where a teleporter leads that leads elsewhere each
/// time.
const WATCHES: f64 = 30.0;
/// How long, in seconds, after a player has used a thing another that sets off is moved by it: a button
/// does what it does once it is in.
const SETS_OFF: f64 = 1.5;
/// How often in a row a player uses a thing to no end before it is not what moves another: a button may
/// still be in the first time.
const IN_VAIN: u8 = 2;
/// How long, in seconds, it shoots at a thing.
const SHOOTS: f64 = 6.0;
/// `FL_CLIENT` and `FL_MONSTER`.
const FL_CLIENT: f32 = 8.0;
const FL_MONSTER: f32 = 32.0;
/// How long a player goes on trying what it has tried when it learns nothing by that, in seconds.
const AT_A_LOSS: f64 = 120.0;
/// How long after a thing set off a player waits for it to open a way, in seconds.
const COMES_BACK: f64 = 10.0;
/// How much further on than where a player was as a thing set off it goes to set that off again: its width,
/// as it had only come to the edge of what it touched.
const FURTHER_IN: f32 = 32.0;
/// How far a thing is from where it was seen first when it has moved from there.
const MOVED: f32 = 1.0;
/// How near the point that it touches a thing from a player turns to the thing.
const THERE: f32 = 6.0;

/// How a player hits what it shoots at (NAV-6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hits {
    /// From where it saw it.
    #[default]
    Afar,
    /// From beside it, as with an axe.
    Beside,
}

/// Something that a player goes to for what it does (NAV-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// It leaves the level by it.
    Exit,
    /// It runs against it, as a button or a door.
    Press,
    /// It stands on it, as a lift.
    Stand,
    /// It runs over it to have it, as a key.
    Take,
    /// It goes or jumps into it to be sent elsewhere, as a teleporter or a wind that blows it up a shaft.
    Enter,
    /// It shoots at it, as a button that no one reaches.
    Shoot,
    /// It walks over a part of a floor where it has not been.
    Cover,
}

impl Use {
    /// What a player uses `body` by, `None` when it is nothing to use (NAV-6.3).
    fn of(body: &Body, scene: &crate::Scene<'_>) -> Option<Self> {
        let has = |flag: f32| (body.flags / flag).rem_euclid(2.0) >= 1.0;
        if has(FL_CLIENT) || has(FL_MONSTER) {
            return None;
        }
        let is_model = body.modelindex > 1.0;
        let is_brush = is_model && body.solid.total_cmp(&SOLID_BSP).is_eq();
        if body.solid.total_cmp(&SOLID_TRIGGER).is_eq() {
            return if body.classname == EXIT {
                Some(Self::Exit)
            } else if SENDS.contains(&body.classname.as_slice()) {
                Some(Self::Enter)
            } else {
                // One that flies, as a ball of lava does, is there to be kept out of the way of.
                let is_still = !is_moving(scene.world, scene.progs, body.number);
                (is_model && is_still).then_some(Self::Take)
            };
        }
        // A box that bursts is shot by no one who only looks for a way.
        if body.takedamage > 0.0 && (is_brush || !is_model) {
            return Some(Self::Shoot);
        }
        let is_touched = matches!(
            scene.world.edict_field(scene.progs, body.number, "touch"),
            Some(QcValue::Function(name)) if !name.is_empty()
        );
        (is_brush && is_touched).then_some(Self::Press)
    }

    /// Whether the thing `edict` has done what the player uses it for.
    fn is_done(self, level: &Level<'_>, edict: usize) -> bool {
        let is_zero = |name| {
            matches!(
                level.world.edict_field(level.progs, edict, name),
                Some(QcValue::Float(value)) if value.abs() < 1.0
            )
        };
        match self {
            Self::Take => is_zero("solid"),
            Self::Shoot => is_zero("takedamage"),
            Self::Exit | Self::Press | Self::Stand | Self::Enter | Self::Cover => false,
        }
    }
}

/// A thing that a player has seen.
#[derive(Clone, Debug)]
struct Thing {
    what: Use,
    bounds: Bounds,
    /// Where the player goes to touch it, one point in each place that it is touched from.
    from: BTreeMap<PlaceId, Vec3>,
    /// Where it goes to strike it, when it is shot at.
    beside: BTreeMap<PlaceId, Vec3>,
    /// How many of the rests of things that move have been looked at for such a point.
    rests: usize,
    is_tried: bool,
    /// Whether it did something when it was tried.
    has_worked: bool,
    /// The bits of `items` that a door said it wants when the player ran at it, or that the player had
    /// from an item (NAV-6.14).
    keys: u32,
    /// When the player used it last.
    used: f64,
    /// Whether it is elsewhere than where the player saw it first, as a door that stands open.
    has_moved: bool,
    /// Whether the player has gone into it for what it touches on the way, though it knew where it leads.
    is_entered: bool,
}

impl Thing {
    /// Where a player that `hits` so goes to use it.
    const fn from(&self, hits: Hits) -> &BTreeMap<PlaceId, Vec3> {
        match (self.what, hits) {
            (Use::Shoot, Hits::Beside) => &self.beside,
            _ => &self.from,
        }
    }

    /// Whether a player at `at` touches it, or is less than `across` from it to the side.
    fn is_at(&self, at: Vec3, across: f32) -> bool {
        let nearest = at.max(self.bounds.mins()).min(self.bounds.maxs());
        let [x, y, z] = (nearest - at).get().map(f32::abs);
        x < across && y < across && z < OVER
    }

    /// Whether a player on its way to `goal` tries it: an exit only to leave by it.
    fn is_wanted(&self, goal: Goal) -> bool {
        !self.is_tried && (self.what != Use::Exit || goal == Goal::Exit)
    }

    /// Whether it is a door that has not opened to the player yet, and wants a key.
    fn is_locked(&self) -> bool {
        self.what == Use::Press && !self.has_worked && self.keys != 0
    }

    /// How far under its box a player's origin may be as it touches it, or as it jumps up into it.
    const fn under(&self) -> f32 {
        match self.what {
            Use::Enter => UNDER + JUMPS,
            Use::Exit | Use::Press | Use::Stand | Use::Take | Use::Shoot | Use::Cover => UNDER,
        }
    }

    /// The move into it of a player that goes to `at` on `place` first, which leads where it sends the
    /// player (NAV-6.10).
    fn entered(&self, place: PlaceId, at: Vec3) -> Move {
        let middle = self.bounds.mins().midpoint(self.bounds.maxs());
        let jumps = self.bounds.mins().z() > at.z() + UNDER;
        Move {
            from: place,
            to: place,
            travel: if jumps { Travel::Jump } else { Travel::Walk },
            start: at,
            end: middle.with_z(if jumps {
                self.bounds.maxs().z()
            } else {
                at.z()
            }),
            edge: 0.0,
            lands: Lands::Elsewhere,
        }
    }

    /// Finds where it is touched from on the tops of the things that move, those of `rests` not looked at
    /// yet; `edict` is its own.
    fn touched_on(&mut self, areas: &Areas, rests: &Rests, edict: EdictNumber) {
        let under = self.under();
        for ground in rests.grounds(areas, edict).skip(self.rests) {
            self.rests = self.rests.saturating_add(1);
            for (place, at) in ground
                .into_iter()
                .flat_map(|g| g.touched_from(self.bounds, under))
            {
                self.from.entry(place).or_insert(at);
            }
        }
    }
}

/// A thing being used, and until when.
#[derive(Clone, Copy, Debug)]
struct Using {
    /// The edict of the thing, `None` for a floor.
    edict: Option<usize>,
    what: Use,
    at: Vec3,
    /// Whether the player has come to there.
    is_there: bool,
    began: f64,
    until: f64,
}

/// A thing that a player has used, from when until when.
#[derive(Clone, Copy, Debug)]
struct Used {
    edict: usize,
    what: Use,
    began: f64,
    ended: f64,
}

/// What is taken to move a thing, and how often in a row it has been used and has not (NAV-6.13).
#[derive(Clone, Copy, Debug)]
struct Opener {
    used: Used,
    in_vain: u8,
}

impl Opener {
    /// Whether it is still taken to move the thing that set off last at `set_off`, now that the player has
    /// used `over`.
    fn still_moves(&mut self, over: &Used, set_off: Option<f64>) -> bool {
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
}

/// Where a player was as a thing set off by nothing that it used, and when it last meant to go back there.
#[derive(Clone, Copy, Debug)]
struct SetOffFrom {
    at: Vec3,
    again: f64,
}

/// What a player has seen of a level (NAV-6.1).
#[derive(Clone, Debug, Default)]
struct Known {
    seen: BTreeSet<PlaceId>,
    /// The squares of the level that it has been in.
    been: BTreeSet<[i32; 3]>,
    /// The points to go to on each place that it has seen to have been all over it, those left.
    left: BTreeMap<PlaceId, Vec<Vec3>>,
    things: BTreeMap<usize, Thing>,
    hits: Hits,
    /// The things that the player has stood on.
    ridden: BTreeSet<usize>,
    /// What it had when it last looked, the bits of `items`: `None` until it looks in this life.
    items: Option<u32>,
    /// What moved each of the things that move, by their edicts, and what the player has used last.
    moved_by: BTreeMap<usize, Opener>,
    used: Option<Used>,
    /// The things that moved when it last looked, and when each that has moved set off last.
    moving: BTreeSet<usize>,
    set_off: BTreeMap<usize, f64>,
    /// Where the player was when each of them set off last by nothing that it used, as over a trigger that
    /// no one sees.
    set_off_from: BTreeMap<usize, SetOffFrom>,
    /// Where it goes back to so now, to set off again what has come back into its way.
    back_to: Option<(PlaceId, Vec3)>,
    /// Whether something has worked since the player last went back to what did not.
    has_changed: bool,
    /// Since when the player tries again what it has tried, having learnt nothing since (NAV-6.7).
    at_a_loss_since: Option<f64>,
    /// The things that it tries again so, by their edicts.
    again: BTreeSet<usize>,
    /// Where among the level's places the next look begins, and when that is.
    next: usize,
    looks: f64,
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

/// A player that finds its way through a level it has not seen (NAV-6): each frame, what it does next to
/// come to its [`Goal`].
#[derive(Clone)]
pub struct Navigator {
    journey: Journey,
    known: Known,
    using: Option<Using>,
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
    /// A player that has just come into the level `areas`, in a game that moves it as `me` has it.
    #[must_use]
    pub fn new(areas: &Areas, me: &Mover) -> Self {
        Self {
            journey: Journey::new(areas.moves_for(&me.motion)),
            known: Known::default(),
            using: None,
        }
    }

    /// Has the player hit what it shoots at so from now on.
    pub const fn hits(&mut self, hits: Hits) {
        self.known.hits = hits;
    }

    /// The player has died, and with it what it was doing and the items that it had: it goes for them again
    /// where they still are, and knows the level as before (NAV-6.12).
    pub fn dies(&mut self) {
        self.journey.dies();
        self.using = None;
        self.known.items = None;
        self.known.at_a_loss_since = None;
        let things = self.known.things.values_mut();
        for item in things.filter(|thing| thing.what == Use::Take) {
            item.is_tried = false;
        }
        // It would go back to what it tried again where it was trapped, and be trapped once more.
        for edict in std::mem::take(&mut self.known.again) {
            if let Some(thing) = self.known.things.get_mut(&edict) {
                thing.is_tried = true;
            }
        }
    }

    /// The player looks about without going anywhere, as it does at each [`Navigator::step`] (NAV-6.1).
    pub fn look(&mut self, level: Level<'_>) {
        if let Some(me) = level.player() {
            self.looks(&level, &me);
        }
    }

    /// The player goes back, before it gives up, to what did nothing when it tried it, as it does when it
    /// has found out that something works (NAV-6.5).
    pub const fn tries_again(&mut self) {
        self.known.learns();
        self.known.looks = 0.0;
        self.journey.looks_now();
    }

    /// The points that a player touches what is in `bounds` from, one in each place, on the world's
    /// floors and on the things that are there now (NAV-6.3).
    #[must_use]
    pub fn touches(&self, level: Level<'_>, bounds: Bounds) -> Vec<Vec3> {
        let scene = level.scene(self.journey.rests());
        let from = scene.ground().touched_from(bounds, UNDER);
        from.into_values().collect()
    }

    /// Whether a player may stand or swim at `point`, now or once a thing that it has seen there is back
    /// (NAV-6.19).
    #[must_use]
    pub fn is_place(&self, level: Level<'_>, point: Vec3) -> bool {
        level
            .scene(self.journey.rests())
            .place_ever_at(point)
            .is_some()
    }

    /// The middles of the places that the player has seen and that are there now.
    pub fn places_seen<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.rests());
        let seen = self.known.seen.iter();
        seen.filter_map(move |&place| scene.middle_of(place))
    }

    /// The middles of the places on things that move, those that are there now (NAV-5.3).
    pub fn places_on_things<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.rests());
        let places = self.journey.rests().places();
        places.filter_map(move |(place, _)| scene.middle_of(place))
    }

    /// How many places the player has seen, and how many squares of the level it has been in.
    #[must_use]
    pub fn known(&self) -> (usize, usize) {
        (self.known.seen.len(), self.known.been.len())
    }

    /// The middle of one of the places that the player has seen, the one numbered `n` of them, `None` when
    /// it has seen fewer or that one is not there now (NAV-6.11).
    #[must_use]
    pub fn place_seen(&self, level: Level<'_>, n: usize) -> Option<Vec3> {
        let &place = self.known.seen.iter().nth(n)?;
        level.scene(self.journey.rests()).middle_of(place)
    }

    /// How long the way to each of `points` is that the player of `level` knows, in the units that it runs
    /// in as long, `None` for one that it knows no way to (NAV-6.9). It looks about first.
    pub fn ways_to(&mut self, level: Level<'_>, points: &[Vec3]) -> Vec<Option<f32>> {
        let Some(me) = level.player() else {
            return vec![None; points.len()];
        };
        self.looks(&level, &me);
        let scene = level.scene(self.journey.rests());
        let Some(place) = scene.place_at(me.at) else {
            return vec![None; points.len()];
        };
        let here = Stand { place, at: me.at };
        let lengths = self
            .journey
            .lengths(&scene, here, |place| self.known.seen.contains(&place));
        let to = |&point: &Vec3| {
            let &(length, at) = lengths.get(&scene.place_ever_at(point)?)?;
            Some(length + (point - at).with_z(0.0).length())
        };
        points.iter().map(to).collect()
    }

    /// What the player of `level` does this frame to come to `goal` (NAV-6.2). It has no way when it has been everywhere that it can and tried all it has seen.
    pub fn step(&mut self, level: Level<'_>, goal: Goal) -> Step {
        let Some(me) = level.player() else {
            return Step::NoWay;
        };
        self.journey.on_level_end(match goal {
            Goal::Exit => LevelEnd::Taken,
            Goal::Place(_) | Goal::Anywhere | Goal::Everywhere => LevelEnd::KeptOut,
        });
        self.looks(&level, &me);
        let stands = match goal {
            Goal::Place(at) => {
                let place = level.scene(self.journey.rests()).place_ever_at(at);
                place.map(|place| (place, at))
            }
            Goal::Exit | Goal::Anywhere | Goal::Everywhere => None,
        };
        self.journey.goes_to(stands);
        let was_using = self.using.is_some();
        if let Some(command) = self.uses(&level, &me) {
            return Step::Go(command);
        }
        if was_using {
            // What that set off counts before the player chooses where to go (NAV-6.13).
            self.known.opens(&level, &mut self.journey, &me);
        }
        let known = &self.known;
        let choose = |journey: &Journey, scene: &crate::Scene<'_>, here| {
            known.choose(journey, scene, here, goal)
        };
        if let Some(command) = self.journey.advance(&level, &me, &choose) {
            return Step::Go(command);
        }
        // Where it is may be where it wants to be.
        let scene = level.scene(self.journey.rests());
        let Some(here) = scene.place_at(me.at) else {
            return if self.known.gives_up(level.world.time()) {
                Step::NoWay
            } else {
                Step::Go(UserCmd::default())
            };
        };
        if let Goal::Place(to) = goal
            && scene.place_ever_at(to) == Some(here)
            && !self.journey.is_kept_from(
                &scene,
                Stand {
                    place: here,
                    at: me.at,
                },
                to,
            )
        {
            return match self.journey.over_floor(&level, &me, to) {
                // It looks for what lets it by next.
                Step::NoWay => Step::Go(me.stops(level.areas)),
                step => step,
            };
        }
        if let Some((&edict, thing)) = self.known.wanted_at(here, me.at, goal) {
            let lasts = match thing.what {
                Use::Exit | Use::Press => PRESSES,
                Use::Stand | Use::Cover | Use::Take => STANDS,
                Use::Shoot => SHOOTS,
                Use::Enter => {
                    let at = thing.from.get(&here).copied().unwrap_or(me.at);
                    let entered = thing.entered(here, at);
                    if thing.has_worked && !me.is_at_rest() {
                        return Step::Go(me.stops(level.areas));
                    }
                    if !(thing.has_worked && self.journey.enters(&level, &entered)) {
                        self.journey.finds_out(&level, entered);
                    }
                    WATCHES
                }
            };
            let from = thing.from(self.known.hits);
            let at = from.get(&here).copied().unwrap_or(me.at);
            self.using = Some(Using {
                edict: Some(edict),
                what: thing.what,
                at,
                is_there: false,
                began: level.world.time(),
                until: level.world.time() + me.runs_to(at) + lasts,
            });
            return Step::Go(UserCmd::default());
        }
        if self.known.goes_back(&mut self.journey) {
            return Step::Go(UserCmd::default());
        }
        let now = level.world.time();
        if self.known.covers_more(goal, now)
            && let Some(at) = self.known.left_on(here, me.at)
        {
            self.using = Some(Using {
                edict: None,
                what: Use::Cover,
                at,
                is_there: false,
                began: level.world.time(),
                until: level.world.time() + me.runs_to(at) + STANDS,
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
            Goal::Place(_) if self.waits(now) => return Step::Go(me.stops(level.areas)),
            Goal::Place(_) | Goal::Anywhere => return Step::NoWay,
        }
        if let Some(command) = self.journey.breaks_out(&level, &me) {
            return Step::Go(command);
        }
        if self.known.try_again(&mut self.journey, level.world.time()) {
            return Step::Go(UserCmd::default());
        }
        Step::NoWay
    }

    /// The command of a player with no way on that is where a thing that moves comes to: it goes where none
    /// does, as from under a lift that would not come down on it (NAV-6.18). `None` when it is there, or
    /// has no way there.
    fn stands_clear(&mut self, level: &Level<'_>, me: &Mover) -> Option<UserCmd> {
        let choose = |journey: &Journey, scene: &crate::Scene<'_>, here: Stand| {
            if !scene.is_in_the_way_of_a_thing(here.at) {
                return Choice::Here;
            }
            let is_clear = |there: Stand| {
                let middle = scene.middle_of(there.place);
                there.place != here.place
                    && middle.is_some_and(|at| !scene.is_in_the_way_of_a_thing(at))
            };
            Choice::of(journey.route(scene, here, Dares::Return, is_clear, |_| true))
        };
        self.journey.advance(level, me, &choose)
    }

    /// Whether a way may open by itself soon: a move is kept out for a time only, or something that moves
    /// set off a short time ago, as a lift that comes back (NAV-6.18).
    fn waits(&mut self, now: f64) -> bool {
        self.journey.waits_for_a_way(now)
            || (self.known.has_set_off_since(now - COMES_BACK) && !self.known.gives_up(now))
    }

    /// The player looks about, when it is time to (NAV-5.2, NAV-6.1).
    fn looks(&mut self, level: &Level<'_>, me: &Mover) {
        self.journey.look(level, me);
        self.known.look(level, self.journey.rests(), me);
        self.known.opens(level, &mut self.journey, me);
    }

    /// The edict of what the player shoots at now, if anything (NAV-6.4).
    #[must_use]
    pub fn target(&self) -> Option<usize> {
        self.using
            .filter(|using| using.what == Use::Shoot && using.is_there)
            .and_then(|using| using.edict)
    }

    /// The command that goes on with using a thing, `None` when none is used or that is over
    /// (NAV-6.4).
    fn uses(&mut self, level: &Level<'_>, me: &Mover) -> Option<UserCmd> {
        let using = self.using?;
        let is_done = using.edict.is_some_and(|n| using.what.is_done(level, n));
        let is_over = is_done || level.world.time() > using.until;
        let Some(edict) = using.edict else {
            let Step::Go(command) = self.journey.over_floor(level, me, using.at) else {
                self.using = None;
                self.known.covers(using.at);
                return None;
            };
            if is_over || !me.on_ground {
                self.using = None;
                self.known.covers(using.at);
                return None;
            }
            return Some(command);
        };
        if using.what == Use::Enter {
            let Some(finding) = self.journey.found_out(level) else {
                return Some(me.stops(level.areas));
            };
            let here = level.scene(self.journey.rests()).place_at(me.at);
            let thing = self.known.things.get_mut(&edict);
            if let Some((thing, here)) = thing.zip(here) {
                let is_sent = matches!(finding, Finding::LevelEnd | Finding::Known);
                // One that led it to a place before, and to another now, may lead out the next time.
                if thing.has_worked && !is_sent && !is_over {
                    self.journey.finds_out(level, thing.entered(here, using.at));
                    return Some(me.stops(level.areas));
                }
                thing.is_tried = true;
                thing.has_worked |= finding == Finding::Way;
                thing.is_entered |= finding == Finding::Known;
            }
            self.using = None;
            return None;
        }
        // It shoots at a thing from where that lets it by at once, and not on its way there.
        if using.what == Use::Shoot && !using.is_there && level.world.time() <= using.until {
            if let Step::Go(command) = self.journey.over_floor(level, me, using.at) {
                return Some(command);
            }
            self.using = Some(Using {
                is_there: true,
                ..using
            });
        }
        let moves = is_moving(level.world, level.progs, edict);
        let is_touched = using.what == Use::Take && self.known.is_touched(edict, me);
        if is_over || is_touched || (moves && using.what != Use::Exit) {
            self.known.used = Some(Used {
                edict,
                what: using.what,
                began: using.began,
                ended: level.world.time(),
            });
            if let Some(thing) = self.known.things.get_mut(&edict) {
                thing.is_tried = true;
                thing.used = level.world.time();
                // A door that opens each time is news once.
                let works = !thing.has_worked && (moves || is_done);
                thing.has_worked |= works;
                if thing.what == Use::Press && !moves {
                    thing.keys = level.items_of(edict);
                }
                if works {
                    self.known.learns();
                }
            }
            self.using = None;
            if is_touched {
                // What it has now it sees before it chooses what is next.
                self.known.looks = 0.0;
                return Some(UserCmd::default());
            }
            return None;
        }
        if using.what == Use::Stand {
            return Some(me.keeps_to(using.at));
        }
        // First to where it is touched from, then at it.
        let thing = self.known.things.get(&edict)?;
        if using.what == Use::Shoot {
            return Some(UserCmd::default());
        }
        let nearest = me.at.max(thing.bounds.mins()).min(thing.bounds.maxs());
        let middle = thing.bounds.mins().midpoint(thing.bounds.maxs());
        let there = (using.at - me.at).with_z(0.0);
        let beside = (nearest - me.at).with_z(0.0).length() <= TOUCHES + 1.0;
        let way = if beside && there.length() < THERE {
            (middle - me.at).with_z(0.0)
        } else {
            there
        };
        Some(UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUN,
            ..UserCmd::default()
        })
    }
}

impl Known {
    /// The first move of the way to `goal`, or else to what may show the way there (NAV-6.2).
    fn choose(
        &self,
        journey: &Journey,
        scene: &crate::Scene<'_>,
        here: Stand,
        goal: Goal,
    ) -> Choice {
        let seen = |place| self.seen.contains(&place);
        let used = |is_wanted: &dyn Fn(&Thing) -> bool| -> BTreeSet<PlaceId> {
            let things = self.things.values().filter(|thing| is_wanted(thing));
            things
                .flat_map(|thing| thing.from(self.hits).keys().copied())
                .collect()
        };
        let ends = match goal {
            Goal::Exit => used(&|thing| thing.what == Use::Exit && !thing.is_tried),
            Goal::Place(to) => scene.place_ever_at(to).into_iter().collect(),
            Goal::Anywhere | Goal::Everywhere => BTreeSet::new(),
        };
        let now = scene.world.time();
        let is_end = |there: Stand| {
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
            && let Some(route) = journey.route(scene, here, Dares::NoReturn, is_end, seen)
        {
            return Choice::Go(route);
        }
        // It looks for a way to a place only where it can come back from.
        let dares = match goal {
            Goal::Exit | Goal::Everywhere => Dares::NoReturn,
            Goal::Place(_) | Goal::Anywhere => Dares::Return,
        };
        let first = used(&|thing| thing.is_wanted(goal) && self.comes_first(thing));
        if first.contains(&here.place) {
            return Choice::Here;
        }
        if !first.is_empty()
            && let Some(route) = {
                let is_first = |there: Stand| first.contains(&there.place);
                journey.route(scene, here, dares, is_first, seen)
            }
        {
            return Choice::Go(route);
        }
        let wanted = used(&|thing| thing.is_wanted(goal));
        if wanted.contains(&here.place) {
            return Choice::Here;
        }
        let is_new = |there: Stand| !seen(there.place) || wanted.contains(&there.place);
        if let Some(route) = journey.route(scene, here, dares, is_new, seen) {
            return Choice::Go(route);
        }
        if self.has_changed || !self.covers_more(goal, now) {
            return Choice::Nowhere;
        }
        if let Some((place, _)) = self.back_to {
            if place == here.place {
                return Choice::Here;
            }
            let is_there = |there: Stand| there.place == place;
            if let Some(route) = journey.route(scene, here, dares, is_there, seen) {
                return Choice::Go(route);
            }
        }
        // What is left of the floor it is on comes before another's.
        let is_left = |there: Stand| self.left.contains_key(&there.place);
        if is_left(here) {
            return Choice::Here;
        }
        Choice::of(journey.route(scene, here, dares, is_left, seen))
    }

    /// Whether a player on its way to `goal` walks over the parts of the floors where it has not been, once
    /// nothing else is left (NAV-6.6). One that waits for what has set off does not.
    fn covers_more(&self, goal: Goal, now: f64) -> bool {
        match goal {
            _ if self.back_to.is_some() => true,
            Goal::Exit | Goal::Everywhere => true,
            Goal::Place(_) => !self.has_set_off_since(now - COMES_BACK),
            Goal::Anywhere => false,
        }
    }

    /// What the player at `at` wants on its way to `goal` that it can use from `here`: an exit before
    /// anything else, then what comes first, then the nearest.
    fn wanted_at(&self, here: PlaceId, at: Vec3, goal: Goal) -> Option<(&usize, &Thing)> {
        let far = |thing: &Thing| {
            let from = thing.from(self.hits).get(&here);
            from.map_or(f32::INFINITY, |&from| (from - at).length())
        };
        self.things
            .iter()
            .filter(|(_, thing)| thing.is_wanted(goal) && thing.from(self.hits).contains_key(&here))
            .min_by(|(_, a), (_, b)| {
                let rank = |thing: &Thing| (thing.what != Use::Exit, !self.comes_first(thing));
                rank(a).cmp(&rank(b)).then(far(a).total_cmp(&far(b)))
            })
    }

    /// The player has seen `place`.
    fn sees(&mut self, scene: &crate::Scene<'_>, place: PlaceId) {
        if self.seen.insert(place) {
            self.at_a_loss_since = None;
            let mut points = scene.points_over(place);
            points.retain(|&point| !self.been.contains(&square(point)));
            if !points.is_empty() {
                self.left.insert(place, points);
            }
        }
    }

    /// Leaves out the points where the player would touch an exit that it knows, or slide on into one, as
    /// it goes there only to leave (NAV-6.6).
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
    fn covers(&mut self, at: Vec3) {
        self.back_to.take_if(|&mut (_, back)| back == at);
        let here = square(at);
        if self.been.insert(here) {
            self.left.retain(|_, points| {
                points.retain(|&point| square(point) != here);
                !points.is_empty()
            });
        }
    }

    /// The point of `here` that the player at `at` goes back to, or the nearest in a square where it has not
    /// been.
    fn left_on(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        if let Some((_, back)) = self.back_to.filter(|&(place, _)| place == here) {
            return Some(back);
        }
        let far = |point: &Vec3| (*point - at).length();
        let points = self.left.get(&here)?.iter().copied();
        points.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Whether the player's box is in that of the thing `edict`.
    fn is_touched(&self, edict: usize, me: &Mover) -> bool {
        let thing = self.things.get(&edict);
        thing.is_some_and(|thing| thing.is_at(me.at, TOUCHED))
    }

    /// Has the player go back to what did nothing when it tried it, once something else has worked since:
    /// a door may need the key that it has now (NAV-6.5). False when there is nothing.
    fn goes_back(&mut self, journey: &mut Journey) -> bool {
        if !std::mem::take(&mut self.has_changed) {
            return false;
        }
        self.again.clear();
        let mut any = journey.takes_up();
        for thing in self.things.values_mut() {
            if thing.is_tried && !thing.has_worked && !thing.has_moved && thing.what != Use::Take {
                thing.is_tried = false;
                any = true;
            }
        }
        any
    }

    /// Notes what the thing that the player used last sets off, and has it use a thing again when what that
    /// moves has stopped it since, as a door that has shut again (NAV-6.13).
    fn opens(&mut self, level: &Level<'_>, journey: &mut Journey, me: &Mover) {
        let now = level.world.time();
        let moving: BTreeSet<usize> = level.scene(journey.rests()).moving().collect();
        for &thing in moving.difference(&self.moving) {
            // What it kept the player from may be open for a while now.
            journey.lets_by(thing, now);
            let before = self.set_off.insert(thing, now);
            // One that goes back by itself says nothing of what set it off.
            let goes_back = before.is_some_and(|before| now - before < COMES_BACK);
            if self.used.is_none() && !goes_back {
                let (way, _) = me.velocity.with_z(0.0).normalize();
                let scene = level.scene(journey.rests());
                let at = [FURTHER_IN, FURTHER_IN / 2.0]
                    .map(|far| me.at + way * far)
                    .into_iter()
                    .find(|&on| scene.place_at(on).is_some())
                    .unwrap_or(me.at);
                self.set_off_from
                    .insert(thing, SetOffFrom { at, again: now });
            }
            // What the player tried in vain has opened for the first time: it goes to see (NAV-6.17).
            if before.is_none()
                && let Some(tried) = self.things.get_mut(&thing)
                && tried.what == Use::Press
                && !tried.has_worked
            {
                tried.is_tried = false;
            }
        }
        self.moving = moving;
        if let Some(over) = self.used.take_if(|used| now - used.ended > SETS_OFF) {
            // What it did not set off this time was set off by something else before.
            let set_off = &self.set_off;
            self.moved_by
                .retain(|thing, by| by.still_moves(&over, set_off.get(thing).copied()));
        }
        if let Some(used) = self.used {
            for (&thing, &at) in self.set_off.iter().filter(|&(_, &at)| at >= used.began) {
                if self
                    .moved_by
                    .insert(thing, Opener { used, in_vain: 0 })
                    .is_none()
                {
                    journey.may_pass(thing);
                }
                journey.lets_by(thing, at);
            }
        }
        let scene = level.scene(journey.rests());
        for (stopper, stop) in journey.stopped_by(now) {
            let still_bars = match stop.bar {
                Bar::InTheWay => scene.stop(stop.at).contains(&stopper),
                Bar::Away(place) => !scene.is_there(place),
            };
            if !still_bars || self.moving.contains(&stopper) {
                continue;
            }
            let Some(Opener { used: opener, .. }) = self.moved_by.get(&stopper) else {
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
            let Some(thing) = self.things.get_mut(&opener.edict) else {
                continue;
            };
            if thing.used > stop.when {
                continue;
            }
            if opener.edict != stopper {
                thing.is_tried = false;
            } else if opener.what == Use::Shoot
                && let Some(place) = scene.place_at(stop.at)
            {
                // Shot from afar it may be shut again before the player is there.
                thing.what = Use::Shoot;
                thing.is_tried = false;
                thing.from = BTreeMap::from([(place, stop.at)]);
            }
        }
    }

    /// Whether one of the things that move has set off since `when`.
    fn has_set_off_since(&self, when: f64) -> bool {
        self.set_off.values().any(|&at| at >= when)
    }

    /// The player has found out that something works.
    const fn learns(&mut self) {
        self.has_changed = true;
        self.at_a_loss_since = None;
    }

    /// Whether the player has gone on for long with nothing left to do, and learnt nothing.
    fn gives_up(&mut self, now: f64) -> bool {
        now - *self.at_a_loss_since.get_or_insert(now) > AT_A_LOSS
    }

    /// Has the player try once more what it has tried; false when there is nothing, or when it has done so
    /// for long and learnt nothing.
    fn try_again(&mut self, journey: &mut Journey, now: f64) -> bool {
        if self.gives_up(now) {
            // A move kept out of its routes for a time may yet lead on.
            return journey.waits_for_a_way(now);
        }
        let mut any = journey.takes_up();
        for (&edict, thing) in &mut self.things {
            if thing.is_tried && thing.what != Use::Take && !thing.is_entered {
                any = true;
                thing.is_tried = thing.from.is_empty();
                self.again.insert(edict);
            }
        }
        any || journey.waits_for_a_way(now)
    }

    /// Looks about from where the player is (NAV-6.1).
    fn look(&mut self, level: &Level<'_>, rests: &Rests, me: &Mover) {
        let scene = level.scene(rests);
        self.ridden.extend(me.carried_by);
        if let Some(here) = scene.place_at(me.at).filter(|_| me.on_ground || me.swims) {
            self.sees(&scene, here);
            self.covers(me.at);
        }
        if level.world.time() < self.looks {
            return;
        }
        self.looks = level.world.time() + LOOKS;
        self.has(level.items_of(level.id.edict()), me.at);
        let Some((eye, _)) = level.world.player_view(level.id) else {
            return;
        };
        let mut looking = Looking {
            // A line is cast through a game that may change, though this does not.
            world: level.world.copy_to_try(),
            progs: level.progs,
            eye,
        };
        self.look_at_places(level, rests, &mut looking);
        for body in level.world.bodies(level.progs) {
            self.look_at(&body, &scene, me.at, &mut looking);
        }
        self.keeps_off_exits(&me.motion);
        for (&edict, thing) in &mut self.things {
            if matches!(thing.what, Use::Exit | Use::Press | Use::Take | Use::Enter) {
                thing.touched_on(level.areas, rests, EdictNumber::new(edict));
            }
        }
        let dry = rests
            .places()
            .filter_map(|(place, _)| Some((rests.thing(place)?, place, scene.middle_of(place)?)));
        for (edict, place, middle) in dry.chain(rests.wet()) {
            if !self.seen.contains(&place) {
                continue;
            }
            let Some(bounds) = looking.bounds_of(edict) else {
                continue;
            };
            let is_tried = self.ridden.contains(&edict);
            // A lift's number is its button's too when it is both; standing on it is another use.
            let thing = self.things.entry(edict).or_insert_with(|| Thing {
                what: Use::Stand,
                bounds,
                from: BTreeMap::new(),
                beside: BTreeMap::new(),
                rests: 0,
                is_tried,
                has_worked: is_tried,
                keys: 0,
                used: 0.0,
                has_moved: false,
                is_entered: false,
            });
            if thing.what == Use::Stand {
                thing.from.insert(place, middle);
            }
        }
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
                thing.is_tried = false;
            }
        }
    }

    /// Whether `thing` comes before all else that a player looks for: a door that it has the key of, or the
    /// key of a door that is still locked (NAV-6.14).
    fn comes_first(&self, thing: &Thing) -> bool {
        let items = self.items.unwrap_or(0);
        match thing.what {
            Use::Press => thing.is_locked() && thing.keys & items != 0,
            Use::Take => {
                let is_for = |door: &Thing| door.is_locked() && door.keys & thing.keys != 0;
                thing.keys & !items != 0 && self.things.values().any(is_for)
            }
            Use::Exit | Use::Stand | Use::Enter | Use::Shoot | Use::Cover => false,
        }
    }

    /// Looks at the next of the places that the player has not seen.
    fn look_at_places(&mut self, level: &Level<'_>, rests: &Rests, looking: &mut Looking<'_>) {
        let scene = level.scene(rests);
        let count = rests.end(level.areas);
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
    fn is(&self, edict: usize, what: Use) -> bool {
        self.things
            .get(&edict)
            .is_some_and(|thing| thing.what == what)
    }

    /// Looks at `body`, which may be something to use (NAV-6.3).
    fn look_at(
        &mut self,
        body: &Body,
        scene: &crate::Scene<'_>,
        me: Vec3,
        looking: &mut Looking<'_>,
    ) {
        let Some(what) = Use::of(body, scene) else {
            // What was taken is there no more, and its edict may be another thing's soon. What was shot
            // has done its work, until it takes damage again.
            if self.is(body.number, Use::Take) {
                self.things.remove(&body.number);
            } else if self.is(body.number, Use::Shoot)
                && let Some(thing) = self.things.get_mut(&body.number)
            {
                thing.from.clear();
                thing.beside.clear();
                thing.is_tried = true;
            }
            return;
        };
        // What is shot at is shot from where it was seen.
        if what != Use::Shoot
            && let Some(thing) = self.things.get_mut(&body.number)
            && thing.what == what
        {
            thing.has_moved = (body.abs.mins() - thing.bounds.mins()).length() > MOVED;
            return;
        }
        let middle = body.abs.mins().midpoint(body.abs.maxs());
        // The middle of a box around an altar is in the stone.
        let nearest = looking.eye.max(body.abs.mins()).min(body.abs.maxs());
        let sees = |at| looking.sees(at, Some(body.number));
        if ![middle, nearest].into_iter().any(sees) {
            return;
        }
        if what == Use::Shoot {
            let Some(here) = scene.place_at(me) else {
                return;
            };
            let thing = self.things.entry(body.number).or_insert_with(|| Thing {
                what,
                bounds: body.abs,
                from: BTreeMap::new(),
                beside: BTreeMap::new(),
                rests: 0,
                is_tried: false,
                has_worked: false,
                keys: 0,
                used: 0.0,
                has_moved: false,
                is_entered: false,
            });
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
            let far = |at: Vec3| (at - middle).length();
            let best = thing.from.entry(here).or_insert(me);
            if far(me) < far(*best) {
                *best = me;
            }
            return;
        }
        let mut thing = Thing {
            what,
            bounds: body.abs,
            from: BTreeMap::new(),
            beside: BTreeMap::new(),
            rests: 0,
            is_tried: false,
            has_worked: false,
            keys: 0,
            used: 0.0,
            has_moved: false,
            is_entered: false,
        };
        if let Some(before) = self.things.get(&body.number) {
            thing.is_tried = before.is_tried;
            thing.has_worked = before.has_worked;
            thing.keys = before.keys;
            thing.used = before.used;
        }
        thing.from = Ground::new(scene.areas, Vec::new()).touched_from(body.abs, thing.under());
        self.things.insert(body.number, thing);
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
struct Looking<'a> {
    world: World,
    progs: &'a Progs<'a>,
    eye: Vec3,
}

impl Looking<'_> {
    /// Whether nothing but `edict` is between the eye and `at`.
    fn sees(&mut self, at: Vec3, edict: Option<usize>) -> bool {
        self.world
            .sight_line(self.progs, self.eye, at)
            .is_ok_and(|hit| {
                hit.point.is_none()
                    || (edict.is_some() && hit.edict.map(EdictNumber::index) == edict)
            })
    }

    fn bounds_of(&self, edict: usize) -> Option<Bounds> {
        let vector = |name| match self.world.edict_field(self.progs, edict, name) {
            Some(QcValue::Vector(value)) => Some(Vec3::from_array(value)),
            Some(_) | None => None,
        };
        Some(Bounds::new(vector("absmin")?, vector("absmax")?))
    }
}

impl crate::Scene<'_> {
    /// Points of `place` in each of the squares that it lies in, its middle among them.
    fn points_over(&self, place: PlaceId) -> Vec<Vec3> {
        let middle = self.middle_of(place).into_iter();
        middle
            .chain(self.areas.points_over(place, SQUARE))
            .collect()
    }
}

impl Ground<'_> {
    /// The places from which a player touches a thing in `bounds`, its origin up to `under` below that,
    /// with a point in each (NAV-6.3).
    fn touched_from(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        let low = bounds.mins() - Vec3::new(TOUCHES, TOUCHES, under);
        let high = bounds.maxs() + Vec3::new(TOUCHES, TOUCHES, OVER);
        let along = |low: f32, high: f32| {
            (0..=POINTS)
                .map(move |n| low + f32::from(n) * APART)
                .take_while(move |&at| at < high)
                .chain([high])
        };
        let middle = bounds.mins().midpoint(bounds.maxs());
        // From straight before it, as by its corner a player may miss it.
        let across = |at: Vec3| (at - middle).with_z(0.0).length();
        let mut found = BTreeMap::new();
        for x in along(low.x(), high.x()) {
            for y in along(low.y(), high.y()) {
                // From each height, as a thing may have more than one floor beside it, and a passage may
                // be low.
                for z in along(low.z(), high.z()) {
                    let over = Vec3::new(x, y, z);
                    let Some(height) = self.floor_under(over, z - low.z()) else {
                        continue;
                    };
                    let at = over.with_z(height);
                    let Some(place) = self.place_at(at) else {
                        continue;
                    };
                    let best = found.entry(place).or_insert(at);
                    if across(at) < across(*best) {
                        *best = at;
                    }
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec NAV-6.13: what a player has used twice in a row, and that moved nothing by it, does not move the thing
    #[test]
    fn what_is_used_in_vain_twice_moves_nothing() {
        let used = |edict, began| Used {
            edict,
            what: Use::Press,
            began,
            ended: began + 0.5,
        };
        let mut opener = Opener {
            used: used(7, 10.0),
            in_vain: 0,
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
