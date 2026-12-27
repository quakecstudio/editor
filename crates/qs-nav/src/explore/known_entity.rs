// SPDX-License-Identifier: GPL-3.0-or-later

//! The entities of a level that a player goes to for what they do (NAV-6.3).
//!
//! Implements NAV-6.3.

use std::collections::BTreeMap;

use qs_sim::{Body, EdictNumber, QcValue};
use qs_units::{Bounds, Vec3};

use crate::areas::{Areas, PlaceId};
use crate::explore::known_entities::TOUCH_DISTANCE;
use crate::explore::navigator::Goal;
use crate::motion::level::Level;
use crate::moving::ground::{Ground, TOUCH_ABOVE, TOUCH_BELOW};
use crate::moving::rests::{MovingEntities, SOLID_BSP};
use crate::moving::scene::Scene;
use crate::reachability::{Landing, Reachability, TravelType};
use crate::route::journey::finding::Destination;
use crate::route::planner::Planner;

/// `SOLID_TRIGGER`.
const SOLID_TRIGGER: f32 = 1.0;
/// The class of what ends a level, in each of the games.
const EXIT_CLASS: &[u8] = b"trigger_changelevel";
/// The classes of what sends a player elsewhere, in each of the games.
const TELEPORTER_CLASSES: [&[u8]; 2] = [b"trigger_teleport", b"trigger_push"];
/// How much higher than it stands a player's box is at the top of a jump, and a little less.
const JUMP_REACH: f32 = 40.0;
/// `FL_CLIENT` and `FL_MONSTER`.
const FL_CLIENT: f32 = 8.0;
const FL_MONSTER: f32 = 32.0;

/// How long, in seconds, a player runs at an entity to touch it, and stands on one to be taken
/// along.
const PUSH_TIME: f64 = 1.5;
const STAND_TIME: f64 = 3.0;
/// How long, in seconds, a player tries again and again where a teleporter leads that leads
/// elsewhere each time.
const TELEPORTER_WATCH_TIME: f64 = 30.0;
/// How long, in seconds, it shoots at an entity.
const SHOOT_TIME: f64 = 6.0;

/// How far a player's weapon strikes, and so where it goes to hit an entity (NAV-6.4, BOT-6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponRange {
    /// From afar: a shot, a missile or a beam.
    #[default]
    Ranged,
    /// Only what is just in front of its holder: id's `W_FireAxe` traces
    /// "`source + v_forward*64`", as Hexen II's gauntlets, warhammer, sickle, punch dagger and
    /// vorpal sword do (`gauntlet_fire`, `warhammer_fire`, `sickle_fire`, `fire_punchdagger`,
    /// `vorpal_melee`).
    Melee,
}

/// How a player uses an entity (NAV-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// It leaves the level by it.
    Exit,
    /// It runs against it, as a button or a door.
    Push,
    /// It stands on it, as a lift.
    StandOn,
    /// It runs over it to have it, as a key.
    PickUp,
    /// It goes or jumps into it to be sent elsewhere, as a teleporter or a wind that blows it up a
    /// shaft.
    Enter,
    /// It shoots at it, as a button that no one reaches.
    Shoot,
    /// It walks over a part of a floor where it has not been.
    ExploreFloor,
}

impl Action {
    /// What a player uses `body` by, `None` when it is nothing to use (NAV-6.3).
    pub(crate) fn of(body: &Body, scene: &Scene<'_>) -> Option<Self> {
        let has = |flag: f32| (body.flags / flag).rem_euclid(2.0) >= 1.0;
        if has(FL_CLIENT) || has(FL_MONSTER) {
            return None;
        }
        let is_model = body.modelindex > 1.0;
        let is_brush = is_model && body.solid.total_cmp(&SOLID_BSP).is_eq();
        if body.solid.total_cmp(&SOLID_TRIGGER).is_eq() {
            return if body.classname == EXIT_CLASS {
                Some(Self::Exit)
            } else if TELEPORTER_CLASSES.contains(&body.classname.as_slice()) {
                Some(Self::Enter)
            } else {
                // One that flies, as a ball of lava does, is there to be kept out of the way of.
                let is_still = !scene.edicts().is_moving(EdictNumber::new(body.number));
                (is_model && is_still).then_some(Self::PickUp)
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
        (is_brush && is_touched).then_some(Self::Push)
    }

    /// How long, in seconds, a player goes on with it once it is there (NAV-6.4).
    pub(crate) const fn duration(self) -> f64 {
        match self {
            Self::Exit | Self::Push => PUSH_TIME,
            Self::StandOn | Self::ExploreFloor | Self::PickUp => STAND_TIME,
            Self::Shoot => SHOOT_TIME,
            Self::Enter => TELEPORTER_WATCH_TIME,
        }
    }

    /// Whether the entity `edict` has done what the player uses it for.
    pub(crate) fn is_done(self, level: &Level<'_>, edict: EdictNumber) -> bool {
        match self {
            Self::PickUp => level.edicts().is_zero(edict, "solid"),
            Self::Shoot => level.edicts().is_zero(edict, "takedamage"),
            Self::Exit | Self::Push | Self::StandOn | Self::Enter | Self::ExploreFloor => false,
        }
    }
}

/// Whether a player has used an entity that it has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UseState {
    /// Not yet, or not as the entity is now.
    Untried,
    /// It has.
    Tried,
    /// It has, and means to once more when there is nothing new (NAV-6.2).
    Retry,
    /// It has, in vain, and since then the entity has moved for the first time (NAV-6.17).
    MovedSince,
}

/// Whether a player goes into an entity that sends it to a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TeleporterDecision {
    /// It goes in.
    Enter,
    /// It stands by, as the entity may lead elsewhere soon.
    Wait,
    /// It leaves it alone.
    StayOut,
}

/// An entity that a player has seen and may use, and what came of that.
#[derive(Clone, Debug)]
pub(crate) struct KnownEntity {
    pub(crate) action: Action,
    pub(crate) bounds: Bounds,
    /// Where the player goes to touch it, one point in each place that it is touched from.
    pub(crate) touch_points: BTreeMap<PlaceId, Vec3>,
    /// Where it goes to strike it, when it is shot at.
    pub(crate) strike_points: BTreeMap<PlaceId, Vec3>,
    /// How many of the rests of entities that move have been looked at for such a point.
    pub(crate) rests_checked: usize,
    pub(crate) use_state: UseState,
    /// Whether it did something when it was tried.
    pub(crate) has_worked: bool,
    /// The bits of `items` that a door said it wants when the player ran at it, or that the player
    /// had from an item (NAV-6.14).
    pub(crate) keys: u32,
    /// How often the player has set out to use it.
    pub(crate) use_count: u32,
    /// When the player used it last.
    pub(crate) last_used_time: f64,
    /// Whether it is elsewhere than where it was at rest first, as a door that stands open.
    pub(crate) has_moved: bool,
    /// Whether the player has gone into it.
    pub(crate) is_entered: bool,
    /// How long the player has braked by it, in seconds, since it last found out where it leads
    /// (NAV-6.16).
    pub(crate) braking_time: f64,
    /// Whether the player has found that it leads out of the level, though it may lead elsewhere
    /// now.
    pub(crate) leads_to_exit: bool,
    /// From how far the player shot at it last and nothing came of it.
    pub(crate) miss_distance: Option<f32>,
}

impl KnownEntity {
    /// One in `bounds` that no player has tried, touched from nowhere yet.
    pub(crate) const fn new(action: Action, bounds: Bounds) -> Self {
        Self {
            action,
            bounds,
            touch_points: BTreeMap::new(),
            strike_points: BTreeMap::new(),
            rests_checked: 0,
            use_state: UseState::Untried,
            has_worked: false,
            keys: 0,
            use_count: 0,
            last_used_time: 0.0,
            has_moved: false,
            is_entered: false,
            braking_time: 0.0,
            leads_to_exit: false,
            miss_distance: None,
        }
    }

    /// Where a player whose weapon has `reach` goes to use it.
    pub(crate) const fn use_points(&self, range: WeaponRange) -> &BTreeMap<PlaceId, Vec3> {
        match (self.action, range) {
            (Action::Shoot, WeaponRange::Melee) => &self.strike_points,
            _ => &self.touch_points,
        }
    }

    /// How far its middle is from `at`.
    fn distance(&self, at: Vec3) -> f32 {
        (at - self.bounds.mins().midpoint(self.bounds.maxs())).length()
    }

    /// Whether `at` is no more than half as far from it as where the player shot at it in vain
    /// (NAV-6.20).
    fn is_much_nearer(&self, at: Vec3) -> bool {
        self.miss_distance
            .is_some_and(|missed| self.distance(at) <= missed / 2.0)
    }

    /// The player sees it from `at` on `place`: that is where it shoots at it from there, when it
    /// is the nearest such point. A player that shot at it in vain does so again from much nearer
    /// (NAV-6.20).
    pub(crate) fn add_strike_point(&mut self, place: PlaceId, at: Vec3) {
        if self.use_state == UseState::Tried && !self.has_worked && self.is_much_nearer(at) {
            self.touch_points.clear();
            self.use_state = UseState::Untried;
        }
        let best = self.touch_points.get(&place);
        if best.is_none_or(|&best| self.distance(at) < self.distance(best)) {
            self.touch_points.insert(place, at);
        }
    }

    /// The player has shot at it from `at` in vain. It does so again at once from where it has seen
    /// it from much nearer (NAV-6.20).
    pub(crate) fn note_missed(&mut self, at: Vec3) {
        self.miss_distance = Some(self.distance(at));
        if self
            .touch_points
            .values()
            .any(|&from| self.is_much_nearer(from))
        {
            let mut from = std::mem::take(&mut self.touch_points);
            from.retain(|_, from| self.is_much_nearer(*from));
            self.touch_points = from;
            self.use_state = UseState::Untried;
        }
    }

    /// The player means to shoot it open again: from the place `start` of the move that it stopped,
    /// when the player has seen it from there, so that it makes the move at once, else from where
    /// it `stopped` the player. Shot from afar it may be shut again before the player is there
    /// (NAV-6.13). False when that is nowhere.
    pub(crate) fn aim_from_reachability(
        &mut self,
        start: Option<PlaceId>,
        stopped: Option<(PlaceId, Vec3)>,
    ) -> bool {
        let start = start.and_then(|place| Some((place, *self.touch_points.get(&place)?)));
        let Some(from) = start.or(stopped) else {
            return false;
        };
        self.action = Action::Shoot;
        self.use_state = UseState::Untried;
        self.touch_points = BTreeMap::from([from]);
        true
    }

    /// Whether a player that has a weapon of `reach` leaves it alone, as it does while it `avoids`
    /// any of the places that it would use it from (NAV-6.22).
    pub(crate) fn is_avoided(&self, range: WeaponRange, avoids: impl Fn(PlaceId) -> bool) -> bool {
        self.use_points(range).keys().any(|&place| avoids(place))
    }

    /// Whether a player at `at` touches it, or is less than `across` from it to the side.
    pub(crate) fn is_within_reach(&self, at: Vec3, across: f32) -> bool {
        let nearest = at.max(self.bounds.mins()).min(self.bounds.maxs());
        let [x, y, z] = (nearest - at).get();
        x.abs() < across && y.abs() < across && (-TOUCH_ABOVE..=TOUCH_BELOW).contains(&z)
    }

    /// Whether a player on its way to `goal` tries it: an exit only to leave by it.
    pub(crate) fn is_wanted(&self, goal: Goal) -> bool {
        let is_set_off = matches!(self.action, Action::Push | Action::Shoot) && self.has_moved;
        let is_due = match self.use_state {
            UseState::Untried | UseState::Retry => !is_set_off,
            UseState::Tried => false,
            UseState::MovedSince => true,
        };
        is_due && (self.action != Action::Exit || goal == Goal::Exit)
    }

    /// Whether what it does would be news to the player, and so comes before what it uses again
    /// (NAV-6.2).
    pub(crate) const fn is_new(&self) -> bool {
        matches!(self.use_state, UseState::Untried)
    }

    /// Whether it is a door that has not opened to the player yet, and wants a key.
    pub(crate) fn is_locked(&self) -> bool {
        self.action == Action::Push && !self.has_worked && self.keys != 0
    }

    /// How far under its box a player's origin may be as it touches it, or as it jumps up into it.
    pub(crate) const fn touch_depth(&self) -> f32 {
        match self.action {
            Action::Enter => TOUCH_BELOW + JUMP_REACH,
            Action::Exit
            | Action::Push
            | Action::StandOn
            | Action::PickUp
            | Action::Shoot
            | Action::ExploreFloor => TOUCH_BELOW,
        }
    }

    /// What the player does by it now that it leads where `finding` says (NAV-6.7, NAV-6.16).
    pub(crate) const fn teleporter_decision(&self, finding: Destination) -> TeleporterDecision {
        match finding {
            Destination::Exit => TeleporterDecision::Enter,
            Destination::KnownPlace | Destination::WantedPlace if self.leads_to_exit => {
                TeleporterDecision::Wait
            }
            Destination::KnownPlace if self.is_entered => TeleporterDecision::StayOut,
            Destination::KnownPlace | Destination::WantedPlace => TeleporterDecision::Enter,
            Destination::OtherPlace | Destination::Nowhere
                if self.has_worked || self.leads_to_exit =>
            {
                TeleporterDecision::Wait
            }
            Destination::OtherPlace | Destination::Nowhere => TeleporterDecision::StayOut,
        }
    }

    /// The player has found out where it leads. One that leads out it leaves by, or tries at once
    /// again (NAV-6.16).
    pub(crate) const fn note_destination(&mut self, finding: Destination) {
        self.use_state = UseState::Tried;
        self.braking_time = 0.0;
        match finding {
            Destination::OtherPlace | Destination::KnownPlace | Destination::WantedPlace => {
                self.has_worked = true
            }
            Destination::Exit => {
                self.use_state = UseState::Untried;
                self.leads_to_exit = true;
            }
            Destination::Nowhere => {}
        }
    }

    /// Whether the player knows that it sends it into a trap from outside that: it does so wherever
    /// the player has found it to lead, and does not lead out of the level (NAV-6.23).
    pub(crate) fn leads_into_a_trap(&self, planner: &Planner) -> bool {
        // One that it tried in vain ends where it began (NAV-6.10).
        let is_sent = |reach: &&Reachability| {
            reach.landing == Landing::Elsewhere
                && reach.to != reach.from
                && self.is_within_reach(reach.end, TOUCH_DISTANCE)
        };
        let found = planner.reachabilities.found().iter();
        let mut into = found
            .filter(is_sent)
            .map(|reach| planner.enters_trap(reach))
            .peekable();
        self.action == Action::Enter
            && !self.leads_to_exit
            && into.peek().is_some()
            && into.all(|enters| enters)
    }

    /// The move into it of a player that goes to `at` on `place` first, which leads where it sends
    /// the player (NAV-6.10).
    pub(crate) fn entry_reachability(&self, place: PlaceId, at: Vec3) -> Reachability {
        let middle = self.bounds.mins().midpoint(self.bounds.maxs());
        let jumps = self.bounds.mins().z() > at.z() + TOUCH_BELOW;
        Reachability {
            from: place,
            to: place,
            travel_type: if jumps {
                TravelType::BarrierJump
            } else {
                TravelType::Walk
            },
            start: at,
            end: middle.with_z(if jumps {
                self.bounds.maxs().z()
            } else {
                at.z()
            }),
            takeoff: 0.0,
            landing: Landing::Elsewhere,
        }
    }

    /// Adds where a player uses it from on `ground`, by touching it. One that is pressed is not
    /// used from where the world stops the player, once there is a point where it does not
    /// (NAV-6.4).
    fn add_use_points(&mut self, ground: &Ground<'_>) {
        let under = self.touch_depth();
        let points = match self.action {
            Action::Push => ground.push_points(self.bounds, under),
            Action::Shoot
            | Action::PickUp
            | Action::StandOn
            | Action::Enter
            | Action::Exit
            | Action::ExploreFloor => ground.touch_points(self.bounds, under),
        };
        for (place, at) in points {
            self.touch_points.entry(place).or_insert(at);
        }
        let is_open = |at: &Vec3| ground.areas.is_open_into(self.bounds, *at);
        if self.action == Action::Push && self.touch_points.values().any(is_open) {
            self.touch_points.retain(|_, at| is_open(at));
        }
    }

    /// Finds where it is touched from on the floors of the world.
    pub(crate) fn find_world_touch_points(&mut self, areas: &Areas) {
        self.add_use_points(&Ground::new(areas, Vec::new()));
    }

    /// Finds where it is touched from on the tops of the entities that move, those of `rests` not
    /// looked at yet; `edict` is its own.
    pub(crate) fn find_rest_touch_points(
        &mut self,
        areas: &Areas,
        entities: &MovingEntities,
        edict: EdictNumber,
    ) {
        for ground in entities
            .grounds_with_rests(areas, edict, self.bounds)
            .skip(self.rests_checked)
        {
            self.rests_checked = self.rests_checked.saturating_add(1);
            if let Some(ground) = ground {
                self.add_use_points(&ground);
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
    use crate::route::known_reachabilities::KnownReachabilities;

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
        let mut entity = KnownEntity::new(Action::Push, panel);
        let mut heights_on = |areas: &Areas| {
            entity.find_world_touch_points(areas);
            let heights: Vec<f32> = entity.touch_points.values().map(|at| at.z()).collect();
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
        let mut entity = KnownEntity::new(Action::Push, Bounds::at(Vec3::ZERO));
        assert!(entity.is_new() && entity.is_wanted(Goal::Exit));
        entity.has_moved = true;
        entity.use_state = UseState::MovedSince;
        assert!(!entity.is_new() && entity.is_wanted(Goal::Exit));
        entity.use_state = UseState::Tried;
        assert!(!entity.is_wanted(Goal::Exit));
    }

    // spec NAV-6.22: a player that leaves one of the places alone that it would use an entity from
    // leaves the entity alone, and not for a place that it does not use it from
    #[test]
    fn an_entity_is_left_alone_as_a_whole() {
        let [left_off, other, elsewhere] = [1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut button = KnownEntity::new(Action::Push, Bounds::at(Vec3::ZERO));
        button.add_strike_point(left_off, Vec3::ZERO);
        button.add_strike_point(other, Vec3::ZERO);
        assert!(button.is_avoided(WeaponRange::Ranged, |place| place == left_off));
        assert!(!button.is_avoided(WeaponRange::Ranged, |place| place == elsewhere));
    }

    // spec NAV-6.20: a player that shot at an entity in vain shoots at it again from half as far,
    // whether it has seen it from there before or sees it so later, and not from a little nearer
    #[test]
    fn an_entity_shot_at_in_vain_is_shot_at_again_from_nearer() {
        let place = |n| PlaceId::numbered(n).unwrap();
        let [far, nearer, near] = [400.0, 210.0, 200.0].map(|x| Vec3::new(x, 0.0, 0.0));
        let missed = |also: Option<Vec3>| {
            let mut entity = KnownEntity::new(Action::Shoot, Bounds::at(Vec3::ZERO));
            entity.add_strike_point(place(1), far);
            if let Some(at) = also {
                entity.add_strike_point(place(2), at);
            }
            entity.use_state = UseState::Tried;
            entity.note_missed(far);
            entity
        };
        let mut entity = missed(None);
        entity.add_strike_point(place(2), nearer);
        assert_eq!(entity.use_state, UseState::Tried);
        entity.add_strike_point(place(3), near);
        assert_eq!(entity.use_state, UseState::Untried);
        assert_eq!(entity.touch_points, BTreeMap::from([(place(3), near)]));

        let entity = missed(Some(near));
        assert_eq!(entity.use_state, UseState::Untried);
        assert_eq!(entity.touch_points, BTreeMap::from([(place(2), near)]));

        let mut worked = missed(None);
        worked.has_worked = true;
        worked.add_strike_point(place(3), near);
        assert_eq!(
            worked.use_state,
            UseState::Tried,
            "it has nothing more to shoot at"
        );
    }

    // spec NAV-6.3: a player leaves alone a door that stands open, whether it is pressed or shot at
    #[test]
    fn what_stands_open_is_left_alone() {
        for what in [Action::Push, Action::Shoot] {
            let mut door = KnownEntity::new(what, Bounds::at(Vec3::ZERO));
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
            let mut shutter = KnownEntity::new(Action::Shoot, Bounds::at(Vec3::ZERO));
            shutter.use_state = UseState::Tried;
            shutter.touch_points.insert(ledge, on_ledge);
            assert!(shutter.aim_from_reachability(start, Some((below, fallen))));
            assert_eq!(shutter.use_state, UseState::Untried);
            shutter.touch_points
        };
        assert_eq!(shot_from(Some(ledge)), BTreeMap::from([(ledge, on_ledge)]));
        assert_eq!(shot_from(None), BTreeMap::from([(below, fallen)]));
        assert_eq!(shot_from(Some(below)), BTreeMap::from([(below, fallen)]));
        let mut unseen = KnownEntity::new(Action::Shoot, Bounds::at(Vec3::ZERO));
        assert!(!unseen.aim_from_reachability(Some(ledge), None));
    }

    // spec NAV-6.16: a teleporter that has led out of the level stays one to try until the player
    // leaves by it, and is not gone into while it leads to a place that the player knows; another
    // is done with then
    #[test]
    fn a_teleporter_that_has_led_out_is_not_done_with() {
        let mut teleporter = KnownEntity::new(Action::Enter, Bounds::at(Vec3::ZERO));
        teleporter.note_destination(Destination::OtherPlace);
        assert!(teleporter.has_worked && !teleporter.is_wanted(Goal::Exit));
        assert_eq!(
            teleporter.teleporter_decision(Destination::KnownPlace),
            TeleporterDecision::Enter
        );
        assert_eq!(
            teleporter.teleporter_decision(Destination::Nowhere),
            TeleporterDecision::Wait
        );
        teleporter.is_entered = true;
        assert_eq!(
            teleporter.teleporter_decision(Destination::KnownPlace),
            TeleporterDecision::StayOut
        );
        assert_eq!(
            teleporter.teleporter_decision(Destination::WantedPlace),
            TeleporterDecision::Enter
        );

        let mut leads_out = KnownEntity::new(Action::Enter, Bounds::at(Vec3::ZERO));
        assert_eq!(
            leads_out.teleporter_decision(Destination::Nowhere),
            TeleporterDecision::StayOut
        );
        assert_eq!(
            leads_out.teleporter_decision(Destination::Exit),
            TeleporterDecision::Enter
        );
        leads_out.note_destination(Destination::Exit);
        assert!(leads_out.is_wanted(Goal::Exit));
        for finding in [
            Destination::KnownPlace,
            Destination::WantedPlace,
            Destination::Nowhere,
        ] {
            assert_eq!(
                leads_out.teleporter_decision(finding),
                TeleporterDecision::Wait
            );
        }
    }

    // spec NAV-6.23: a teleporter leads into a trap when all the places that it was found to lead
    // to are in one that the player is not in, and never once it has led out of the level
    #[test]
    fn a_teleporter_within_a_trap_leads_into_none() {
        let [hall, room, pit, ledge] = [0, 1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        planner.note_dead_end([hall, room]);
        planner.note_death();
        planner.note_deadly_place(pit);
        let mut teleporter = KnownEntity::new(Action::Enter, Bounds::at(Vec3::ZERO));
        let found = |planner: &mut Planner, to| {
            let entered = teleporter.entry_reachability(hall, Vec3::ZERO);
            planner.reachabilities.add(Reachability { to, ..entered });
            teleporter.leads_into_a_trap(planner)
        };
        let mut other = planner.clone();
        assert!(!found(&mut planner, hall), "tried in vain");
        assert!(!found(&mut planner, room), "in the trap that it is in");
        assert!(found(&mut other, pit));
        assert!(
            !found(&mut other, ledge),
            "it reachabilities what it leads to"
        );
        let mut out = planner.clone();
        out.reachabilities = KnownReachabilities::of(Arc::from([]));
        assert!(found(&mut out, pit));
        teleporter.note_destination(Destination::Exit);
        assert!(!teleporter.leads_into_a_trap(&out));
    }
}
