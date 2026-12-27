// SPDX-License-Identifier: GPL-3.0-or-later

//! The things of a level that a player goes to for what they do (NAV-6.3).
//!
//! Implements NAV-6.3.

use std::collections::BTreeMap;

use qs_sim::{Body, EdictNumber, QcValue};
use qs_units::{Bounds, Vec3};

use crate::areas::{Areas, PlaceId};
use crate::explore::navigator::Goal;
use crate::explore::usables::TOUCHED;
use crate::motion::level::Level;
use crate::moves::{Lands, Move, Travel};
use crate::moving::ground::{Ground, OVER_BOX, UNDER};
use crate::moving::rests::{MovingThings, SOLID_BSP};
use crate::moving::scene::Scene;
use crate::route::journey::finding::Finding;
use crate::route::planner::Planner;

/// `SOLID_TRIGGER`.
const SOLID_TRIGGER: f32 = 1.0;
/// The class of what ends a level, in each of the games.
const EXIT: &[u8] = b"trigger_changelevel";
/// The classes of what sends a player elsewhere, in each of the games.
const SENDS: [&[u8]; 2] = [b"trigger_teleport", b"trigger_push"];
/// How much higher than it stands a player's box is at the top of a jump, and a little less.
const JUMPS: f32 = 40.0;
/// `FL_CLIENT` and `FL_MONSTER`.
const FL_CLIENT: f32 = 8.0;
const FL_MONSTER: f32 = 32.0;

/// How long, in seconds, a player runs at a thing to touch it, and stands on one to be taken along.
const PRESSES: f64 = 1.5;
const STANDS: f64 = 3.0;
/// How long, in seconds, a player tries again and again where a teleporter leads that leads
/// elsewhere each time.
const WATCHES: f64 = 30.0;
/// How long, in seconds, it shoots at a thing.
const SHOOTS: f64 = 6.0;

/// How far a player's weapon strikes, and so where it goes to hit a thing (NAV-6.4, BOT-6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// From afar: a shot, a missile or a beam.
    #[default]
    Ranged,
    /// Only what is just in front of its holder: id's `W_FireAxe` traces
    /// "`source + v_forward*64`", as Hexen II's gauntlets, warhammer, sickle, punch dagger and
    /// vorpal sword do (`gauntlet_fire`, `warhammer_fire`, `sickle_fire`, `fire_punchdagger`,
    /// `vorpal_melee`).
    Melee,
}

/// Something that a player goes to for what it does (NAV-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    /// It leaves the level by it.
    Exit,
    /// It runs against it, as a button or a door.
    Press,
    /// It stands on it, as a lift.
    Stand,
    /// It runs over it to have it, as a key.
    Take,
    /// It goes or jumps into it to be sent elsewhere, as a teleporter or a wind that blows it up a
    /// shaft.
    Enter,
    /// It shoots at it, as a button that no one reaches.
    Shoot,
    /// It walks over a part of a floor where it has not been.
    Cover,
}

impl Use {
    /// What a player uses `body` by, `None` when it is nothing to use (NAV-6.3).
    pub(crate) fn of(body: &Body, scene: &Scene<'_>) -> Option<Self> {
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
                let is_still = !scene.edicts().is_moving(EdictNumber::new(body.number));
                (is_model && is_still).then_some(Self::Take)
            };
        }
        // A box that bursts is shot by no one who only looks for a way.
        if body.takedamage > 0.0 && (is_brush || !is_model) {
            return Some(Self::Shoot);
        }
        let is_touched = matches!(
            scene.edicts().field(EdictNumber::new(body.number), "touch"),
            Some(QcValue::Function(name)) if !name.is_empty()
        );
        (is_brush && is_touched).then_some(Self::Press)
    }

    /// How long, in seconds, a player goes on with it once it is there (NAV-6.4).
    pub(crate) const fn lasts(self) -> f64 {
        match self {
            Self::Exit | Self::Press => PRESSES,
            Self::Stand | Self::Cover | Self::Take => STANDS,
            Self::Shoot => SHOOTS,
            Self::Enter => WATCHES,
        }
    }

    /// Whether the thing `edict` has done what the player uses it for.
    pub(crate) fn is_done(self, level: &Level<'_>, edict: EdictNumber) -> bool {
        match self {
            Self::Take => level.edicts().is_zero(edict, "solid"),
            Self::Shoot => level.edicts().is_zero(edict, "takedamage"),
            Self::Exit | Self::Press | Self::Stand | Self::Enter | Self::Cover => false,
        }
    }
}

/// Whether a player has used a thing that it has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tried {
    /// Not yet, or not as the thing is now.
    No,
    Yes,
    /// It has, and means to once more when there is nothing new (NAV-6.2).
    Again,
    /// It has, in vain, and since then the thing has moved for the first time (NAV-6.17).
    Opened,
}

/// What a player does by a thing that sends it to a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    GoesIn,
    /// It stands by, as the thing may lead elsewhere soon.
    Waits,
    StaysOut,
}

/// A thing that a player has seen.
#[derive(Clone, Debug)]
pub(crate) struct Usable {
    pub(crate) what: Use,
    pub(crate) bounds: Bounds,
    /// Where the player goes to touch it, one point in each place that it is touched from.
    pub(crate) from: BTreeMap<PlaceId, Vec3>,
    /// Where it goes to strike it, when it is shot at.
    pub(crate) beside: BTreeMap<PlaceId, Vec3>,
    /// How many of the rests of things that move have been looked at for such a point.
    pub(crate) rests_seen: usize,
    pub(crate) tried: Tried,
    /// Whether it did something when it was tried.
    pub(crate) has_worked: bool,
    /// The bits of `items` that a door said it wants when the player ran at it, or that the player
    /// had from an item (NAV-6.14).
    pub(crate) keys: u32,
    /// How often the player has set out to use it.
    pub(crate) uses: u32,
    /// When the player used it last.
    pub(crate) used: f64,
    /// Whether it is elsewhere than where it was at rest first, as a door that stands open.
    pub(crate) has_moved: bool,
    /// Whether the player has gone into it.
    pub(crate) is_entered: bool,
    /// How long the player has braked by it, in seconds, since it last found out where it leads
    /// (NAV-6.16).
    pub(crate) braked: f64,
    /// Whether the player has found that it leads out of the level, though it may lead elsewhere
    /// now.
    pub(crate) leads_out: bool,
    /// From how far the player shot at it last and nothing came of it.
    pub(crate) missed_from: Option<f32>,
}

impl Usable {
    /// One in `bounds` that no player has tried, touched from nowhere yet.
    pub(crate) const fn new(what: Use, bounds: Bounds) -> Self {
        Self {
            what,
            bounds,
            from: BTreeMap::new(),
            beside: BTreeMap::new(),
            rests_seen: 0,
            tried: Tried::No,
            has_worked: false,
            keys: 0,
            uses: 0,
            used: 0.0,
            has_moved: false,
            is_entered: false,
            braked: 0.0,
            leads_out: false,
            missed_from: None,
        }
    }

    /// Where a player whose weapon has `reach` goes to use it.
    pub(crate) const fn from(&self, reach: Reach) -> &BTreeMap<PlaceId, Vec3> {
        match (self.what, reach) {
            (Use::Shoot, Reach::Melee) => &self.beside,
            _ => &self.from,
        }
    }

    /// How far its middle is from `at`.
    fn distance(&self, at: Vec3) -> f32 {
        (at - self.bounds.mins().midpoint(self.bounds.maxs())).length()
    }

    /// Whether `at` is no more than half as far from it as where the player shot at it in vain
    /// (NAV-6.20).
    fn is_much_nearer(&self, at: Vec3) -> bool {
        self.missed_from
            .is_some_and(|missed| self.distance(at) <= missed / 2.0)
    }

    /// The player sees it from `at` on `place`: that is where it shoots at it from there, when it
    /// is the nearest such point. A player that shot at it in vain does so again from much nearer
    /// (NAV-6.20).
    pub(crate) fn see_from(&mut self, place: PlaceId, at: Vec3) {
        if self.tried == Tried::Yes && !self.has_worked && self.is_much_nearer(at) {
            self.from.clear();
            self.tried = Tried::No;
        }
        let best = self.from.get(&place);
        if best.is_none_or(|&best| self.distance(at) < self.distance(best)) {
            self.from.insert(place, at);
        }
    }

    /// The player has shot at it from `at` in vain. It does so again at once from where it has seen
    /// it from much nearer (NAV-6.20).
    pub(crate) fn miss_from(&mut self, at: Vec3) {
        self.missed_from = Some(self.distance(at));
        if self.from.values().any(|&from| self.is_much_nearer(from)) {
            let mut from = std::mem::take(&mut self.from);
            from.retain(|_, from| self.is_much_nearer(*from));
            self.from = from;
            self.tried = Tried::No;
        }
    }

    /// The player means to shoot it open again: from the place `start` of the move that it stopped,
    /// when the player has seen it from there, so that it makes the move at once, else from where
    /// it `stopped` the player. Shot from afar it may be shut again before the player is there
    /// (NAV-6.13). False when that is nowhere.
    pub(crate) fn is_shot_from(
        &mut self,
        start: Option<PlaceId>,
        stopped: Option<(PlaceId, Vec3)>,
    ) -> bool {
        let start = start.and_then(|place| Some((place, *self.from.get(&place)?)));
        let Some(from) = start.or(stopped) else {
            return false;
        };
        self.what = Use::Shoot;
        self.tried = Tried::No;
        self.from = BTreeMap::from([from]);
        true
    }

    /// Whether a player that has a weapon of `reach` leaves it alone, as it does while it `avoids`
    /// any of the places that it would use it from (NAV-6.22).
    pub(crate) fn is_left_alone(&self, reach: Reach, avoids: impl Fn(PlaceId) -> bool) -> bool {
        self.from(reach).keys().any(|&place| avoids(place))
    }

    /// Whether a player at `at` touches it, or is less than `across` from it to the side.
    pub(crate) fn is_at(&self, at: Vec3, across: f32) -> bool {
        let nearest = at.max(self.bounds.mins()).min(self.bounds.maxs());
        let [x, y, z] = (nearest - at).get();
        x.abs() < across && y.abs() < across && (-OVER_BOX..=UNDER).contains(&z)
    }

    /// Whether a player on its way to `goal` tries it: an exit only to leave by it.
    pub(crate) fn is_wanted(&self, goal: Goal) -> bool {
        let is_set_off = matches!(self.what, Use::Press | Use::Shoot) && self.has_moved;
        let is_due = match self.tried {
            Tried::No | Tried::Again => !is_set_off,
            Tried::Yes => false,
            Tried::Opened => true,
        };
        is_due && (self.what != Use::Exit || goal == Goal::Exit)
    }

    /// Whether what it does would be news to the player, and so comes before what it uses again
    /// (NAV-6.2).
    pub(crate) const fn is_new(&self) -> bool {
        matches!(self.tried, Tried::No)
    }

    /// Whether it is a door that has not opened to the player yet, and wants a key.
    pub(crate) fn is_locked(&self) -> bool {
        self.what == Use::Press && !self.has_worked && self.keys != 0
    }

    /// How far under its box a player's origin may be as it touches it, or as it jumps up into it.
    pub(crate) const fn under(&self) -> f32 {
        match self.what {
            Use::Enter => UNDER + JUMPS,
            Use::Exit | Use::Press | Use::Stand | Use::Take | Use::Shoot | Use::Cover => UNDER,
        }
    }

    /// What the player does by it now that it leads where `finding` says (NAV-6.7, NAV-6.16).
    pub(crate) const fn entry(&self, finding: Finding) -> Entry {
        match finding {
            Finding::LevelEnd => Entry::GoesIn,
            Finding::Known | Finding::Wanted if self.leads_out => Entry::Waits,
            Finding::Known if self.is_entered => Entry::StaysOut,
            Finding::Known | Finding::Wanted => Entry::GoesIn,
            Finding::Way | Finding::Nothing if self.has_worked || self.leads_out => Entry::Waits,
            Finding::Way | Finding::Nothing => Entry::StaysOut,
        }
    }

    /// The player has found out where it leads. One that leads out it leaves by, or tries at once
    /// again (NAV-6.16).
    pub(crate) const fn has_been_tried(&mut self, finding: Finding) {
        self.tried = Tried::Yes;
        self.braked = 0.0;
        match finding {
            Finding::Way | Finding::Known | Finding::Wanted => self.has_worked = true,
            Finding::LevelEnd => {
                self.tried = Tried::No;
                self.leads_out = true;
            }
            Finding::Nothing => {}
        }
    }

    /// Whether the player knows that it sends it into a trap from outside that: it does so wherever
    /// the player has found it to lead, and does not lead out of the level (NAV-6.23).
    pub(crate) fn leads_into_a_trap(&self, planner: &Planner) -> bool {
        // One that it tried in vain ends where it began (NAV-6.10).
        let is_sent = |mv: &&Move| {
            mv.lands == Lands::Elsewhere && mv.to != mv.from && self.is_at(mv.end, TOUCHED)
        };
        let found = planner.moves.found().iter();
        let mut into = found
            .filter(is_sent)
            .map(|mv| planner.enters_trap(mv))
            .peekable();
        self.what == Use::Enter
            && !self.leads_out
            && into.peek().is_some()
            && into.all(|enters| enters)
    }

    /// The move into it of a player that goes to `at` on `place` first, which leads where it sends
    /// the player (NAV-6.10).
    pub(crate) fn entered(&self, place: PlaceId, at: Vec3) -> Move {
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

    /// Adds where a player uses it from on `ground`, by touching it. One that is pressed is not used
    /// from where the world stops the player, once there is a point where it does not (NAV-6.4).
    fn used_on(&mut self, ground: &Ground<'_>) {
        let under = self.under();
        let points = match self.what {
            Use::Press => ground.pressed_from(self.bounds, under),
            Use::Shoot | Use::Take | Use::Stand | Use::Enter | Use::Exit | Use::Cover => {
                ground.touched_from(self.bounds, under)
            }
        };
        for (place, at) in points {
            self.from.entry(place).or_insert(at);
        }
        let is_open = |at: &Vec3| ground.areas.is_open_into(self.bounds, *at);
        if self.what == Use::Press && self.from.values().any(is_open) {
            self.from.retain(|_, at| is_open(at));
        }
    }

    /// Finds where it is touched from on the floors of the world.
    pub(crate) fn touched_on_world(&mut self, areas: &Areas) {
        self.used_on(&Ground::new(areas, Vec::new()));
    }

    /// Finds where it is touched from on the tops of the things that move, those of `rests` not
    /// looked at yet; `edict` is its own.
    pub(crate) fn touched_on(&mut self, areas: &Areas, things: &MovingThings, edict: EdictNumber) {
        for ground in things
            .grounds(areas, edict, self.bounds)
            .skip(self.rests_seen)
        {
            self.rests_seen = self.rests_seen.saturating_add(1);
            if let Some(ground) = ground {
                self.used_on(&ground);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use std::sync::Arc;

    use super::*;
    use crate::areas::tests::{areas, cuboid, slab};
    use crate::route::known_moves::KnownMoves;

    // spec NAV-6.4: a panel is pressed from the floor, though the wall stops the player there, only
    // until there is a point where the panel itself stops it, as on a lift that has come up
    #[test]
    fn a_blocked_point_is_left_for_an_open_one() {
        let floor = slab(-256.0, 256.0, 0.0);
        let wall = |from: f64, to: f64, front: f64| cuboid([from, front, 0.0], [to, 64.0, 200.0]);
        let shut = areas(vec![floor.clone(), wall(-256.0, 256.0, 0.0)]);
        let niche = [
            wall(-256.0, -24.0, 0.0),
            wall(-24.0, 24.0, 24.0),
            wall(24.0, 256.0, 0.0),
        ];
        let lift = cuboid([-64.0, -64.0, 0.0], [64.0, 24.0, 60.0]);
        let raised = areas([floor, lift].into_iter().chain(niche).collect());

        let panel = Bounds::new(Vec3::new(-24.0, 0.0, 40.0), Vec3::new(24.0, 24.0, 100.0));
        let mut thing = Usable::new(Use::Press, panel);
        let mut heights_on = |areas: &Areas| {
            thing.touched_on_world(areas);
            let heights: Vec<f32> = thing.from.values().map(|at| at.z()).collect();
            heights
        };
        let low = heights_on(&shut);
        assert!(!low.is_empty() && low.iter().all(|&z| z < 50.0), "{low:?}");
        let up = heights_on(&raised);
        assert!(!up.is_empty() && up.iter().all(|&z| z > 80.0), "{up:?}");
    }

    // spec NAV-6.17: a door that the player tried in vain, and that has opened since, is wanted,
    // but not as something new
    #[test]
    fn what_has_opened_is_wanted_and_not_new() {
        let mut thing = Usable::new(Use::Press, Bounds::at(Vec3::ZERO));
        assert!(thing.is_new() && thing.is_wanted(Goal::Exit));
        thing.has_moved = true;
        thing.tried = Tried::Opened;
        assert!(!thing.is_new() && thing.is_wanted(Goal::Exit));
        thing.tried = Tried::Yes;
        assert!(!thing.is_wanted(Goal::Exit));
    }

    // spec NAV-6.22: a player that leaves one of the places alone that it would use a thing from
    // leaves the thing alone, and not for a place that it does not use it from
    #[test]
    fn a_thing_is_left_alone_as_a_whole() {
        let [left_off, other, elsewhere] = [1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut button = Usable::new(Use::Press, Bounds::at(Vec3::ZERO));
        button.see_from(left_off, Vec3::ZERO);
        button.see_from(other, Vec3::ZERO);
        assert!(button.is_left_alone(Reach::Ranged, |place| place == left_off));
        assert!(!button.is_left_alone(Reach::Ranged, |place| place == elsewhere));
    }

    // spec NAV-6.20: a player that shot at a thing in vain shoots at it again from half as far,
    // whether it has seen it from there before or sees it so later, and not from a little nearer
    #[test]
    fn a_thing_shot_at_in_vain_is_shot_at_again_from_nearer() {
        let place = |n| PlaceId::numbered(n).unwrap();
        let [far, nearer, near] = [400.0, 210.0, 200.0].map(|x| Vec3::new(x, 0.0, 0.0));
        let missed = |also: Option<Vec3>| {
            let mut thing = Usable::new(Use::Shoot, Bounds::at(Vec3::ZERO));
            thing.see_from(place(1), far);
            if let Some(at) = also {
                thing.see_from(place(2), at);
            }
            thing.tried = Tried::Yes;
            thing.miss_from(far);
            thing
        };
        let mut thing = missed(None);
        thing.see_from(place(2), nearer);
        assert_eq!(thing.tried, Tried::Yes);
        thing.see_from(place(3), near);
        assert_eq!(thing.tried, Tried::No);
        assert_eq!(thing.from, BTreeMap::from([(place(3), near)]));

        let thing = missed(Some(near));
        assert_eq!(thing.tried, Tried::No);
        assert_eq!(thing.from, BTreeMap::from([(place(2), near)]));

        let mut worked = missed(None);
        worked.has_worked = true;
        worked.see_from(place(3), near);
        assert_eq!(worked.tried, Tried::Yes, "it has nothing more to shoot at");
    }

    // spec NAV-6.3: a player leaves alone a door that stands open, whether it is pressed or shot at
    #[test]
    fn what_stands_open_is_left_alone() {
        for what in [Use::Press, Use::Shoot] {
            let mut door = Usable::new(what, Bounds::at(Vec3::ZERO));
            assert!(door.is_wanted(Goal::Exit));
            door.has_moved = true;
            assert!(!door.is_wanted(Goal::Exit), "{what:?}");
        }
    }

    // spec NAV-6.13: a shutter is shot again from where the move starts that it stopped, once the
    // player has seen it from there, and from where it stopped the player otherwise
    #[test]
    fn a_shutter_is_shot_from_where_the_move_starts() {
        let [ledge, below] = [2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let [on_ledge, fallen] = [Vec3::new(0.0, 0.0, 64.0), Vec3::ZERO];
        let shot_from = |start| {
            let mut shutter = Usable::new(Use::Shoot, Bounds::at(Vec3::ZERO));
            shutter.tried = Tried::Yes;
            shutter.from.insert(ledge, on_ledge);
            assert!(shutter.is_shot_from(start, Some((below, fallen))));
            assert_eq!(shutter.tried, Tried::No);
            shutter.from
        };
        assert_eq!(shot_from(Some(ledge)), BTreeMap::from([(ledge, on_ledge)]));
        assert_eq!(shot_from(None), BTreeMap::from([(below, fallen)]));
        assert_eq!(shot_from(Some(below)), BTreeMap::from([(below, fallen)]));
        let mut unseen = Usable::new(Use::Shoot, Bounds::at(Vec3::ZERO));
        assert!(!unseen.is_shot_from(Some(ledge), None));
    }

    // spec NAV-6.16: a teleporter that has led out of the level stays one to try until the player
    // leaves by it, and is not gone into while it leads to a place that the player knows; another
    // is done with then
    #[test]
    fn a_teleporter_that_has_led_out_is_not_done_with() {
        let mut teleporter = Usable::new(Use::Enter, Bounds::at(Vec3::ZERO));
        teleporter.has_been_tried(Finding::Way);
        assert!(teleporter.has_worked && !teleporter.is_wanted(Goal::Exit));
        assert_eq!(teleporter.entry(Finding::Known), Entry::GoesIn);
        assert_eq!(teleporter.entry(Finding::Nothing), Entry::Waits);
        teleporter.is_entered = true;
        assert_eq!(teleporter.entry(Finding::Known), Entry::StaysOut);
        assert_eq!(teleporter.entry(Finding::Wanted), Entry::GoesIn);

        let mut leads_out = Usable::new(Use::Enter, Bounds::at(Vec3::ZERO));
        assert_eq!(leads_out.entry(Finding::Nothing), Entry::StaysOut);
        assert_eq!(leads_out.entry(Finding::LevelEnd), Entry::GoesIn);
        leads_out.has_been_tried(Finding::LevelEnd);
        assert!(leads_out.is_wanted(Goal::Exit));
        for finding in [Finding::Known, Finding::Wanted, Finding::Nothing] {
            assert_eq!(leads_out.entry(finding), Entry::Waits);
        }
    }

    // spec NAV-6.23: a teleporter leads into a trap when all the places that it was found to lead to
    // are in one that the player is not in, and never once it has led out of the level
    #[test]
    fn a_teleporter_within_a_trap_leads_into_none() {
        let [hall, room, pit, ledge] = [0, 1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        planner.note_no_way_on([hall, room]);
        planner.note_death();
        planner.note_killed_at(pit);
        let mut teleporter = Usable::new(Use::Enter, Bounds::at(Vec3::ZERO));
        let found = |planner: &mut Planner, to| {
            let entered = teleporter.entered(hall, Vec3::ZERO);
            planner.moves.add(Move { to, ..entered });
            teleporter.leads_into_a_trap(planner)
        };
        let mut other = planner.clone();
        assert!(!found(&mut planner, hall), "tried in vain");
        assert!(!found(&mut planner, room), "in the trap that it is in");
        assert!(found(&mut other, pit));
        assert!(!found(&mut other, ledge), "it moves what it leads to");
        let mut out = planner.clone();
        out.moves = KnownMoves::of(Arc::from([]));
        assert!(found(&mut out, pit));
        teleporter.has_been_tried(Finding::LevelEnd);
        assert!(!teleporter.leads_into_a_trap(&out));
    }
}
