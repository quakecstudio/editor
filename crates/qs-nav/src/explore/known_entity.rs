// SPDX-License-Identifier: GPL-3.0-or-later

//! An entity of the level that a player may use, and what came of using it (NAV-6.3).
//!
//! Implements NAV-6.3.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::{Body, EdictNumber, QcValue};
use qs_units::{Bounds, Vec3};

use crate::areas::{Areas, Location, PlaceId};
use crate::explore::Goal;
use crate::motion::level::Level;
use crate::moving::ground::{Ground, TOUCH_ABOVE, TOUCH_BELOW};
use crate::moving::rests::{MovingEntities, SOLID_BSP};
use crate::moving::scene::Scene;
use crate::reachability::{Landing, Reachability, TravelType};
use crate::route::journey::finding::Destination;

/// The value of `solid` for a trigger.
const SOLID_TRIGGER: f32 = 1.0;
/// The class of the entity that ends a level, in every game.
const EXIT_CLASS: &[u8] = b"trigger_changelevel";
/// The classes of the entities that send a player elsewhere, in every game.
const TELEPORTER_CLASSES: [&[u8]; 2] = [b"trigger_teleport", b"trigger_push"];
/// How much higher a player reaches at the top of a jump, less a little.
const JUMP_REACH: f32 = 40.0;
/// The bits of `flags` for a player and for a monster.
const FL_CLIENT: f32 = 8.0;
const FL_MONSTER: f32 = 32.0;

/// How long a player runs against an entity, and then how long it stands on one, in seconds.
const PUSH_TIME: f64 = 1.5;
const STAND_TIME: f64 = 3.0;
/// How long a player watches a teleporter that leads somewhere else each time, in seconds.
const TELEPORTER_WATCH_TIME: f64 = 30.0;
/// How long a player shoots at an entity, in seconds.
const SHOOT_TIME: f64 = 6.0;

/// How far a player's weapon reaches. This decides where the player goes to hit an entity (NAV-6.4,
/// BOT-6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponRange {
    /// Far: a shot, a missile or a beam.
    #[default]
    Ranged,
    /// Only just in front of the player. id's `W_FireAxe` traces "`source + v_forward*64`". Hexen
    /// II's gauntlets, warhammer, sickle, punch dagger and vorpal sword do the same
    /// (`gauntlet_fire`, `warhammer_fire`, `sickle_fire`, `fire_punchdagger`, `vorpal_melee`).
    Melee,
}

/// How a player uses an entity (NAV-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// To leave the level by it.
    Exit,
    /// To run against it, as a button or a door.
    Push,
    /// To stand on it, as a lift.
    StandOn,
    /// To run over it and take it, as a key.
    PickUp,
    /// To go or jump into it and be sent elsewhere, as a teleporter or a wind that blows up a
    /// shaft.
    Enter,
    /// To shoot at it, as a button that is out of reach.
    Shoot,
    /// To run over a part of a floor where the player has not been. This is the only one without an
    /// entity.
    ExploreFloor,
}

impl Action {
    /// How a player uses `body`, `None` when `body` is nothing to use (NAV-6.3).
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
                // A trigger with a model that flies is something to keep away from, as a ball of
                // lava.
                let is_still = !scene.edicts().is_moving(EdictNumber::new(body.number));
                (is_model && is_still).then_some(Self::PickUp)
            };
        }
        // A player that looks for a way does not shoot at a box that explodes.
        if body.takedamage > 0.0 && (is_brush || !is_model) {
            return Some(Self::Shoot);
        }
        let is_touched = matches!(
            scene.edicts().field(EdictNumber::new(body.number), "touch"),
            Some(QcValue::Function(name)) if !name.is_empty()
        );
        (is_brush && is_touched).then_some(Self::Push)
    }

    /// How long the player goes on with this once it is at the entity, in seconds (NAV-6.4).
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

/// Whether a player has used an entity that it knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UseState {
    /// The player has not used it, or not since it changed.
    Untried,
    /// The player has used it.
    Tried,
    /// The player has used it, and will try again when there is nothing new (NAV-6.2).
    Retry,
    /// The player has used it in vain, and since then it has moved for the first time (NAV-6.17).
    MovedSince,
}

/// Whether a player goes into an entity that would send it elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TeleporterDecision {
    /// The player goes in.
    Enter,
    /// The player stands beside it, because it may lead elsewhere soon.
    Wait,
    /// The player leaves it alone.
    StayOut,
}

/// An entity that a player has seen and may use, and what came of using it.
#[derive(Clone, Debug)]
pub(crate) struct KnownEntity {
    pub(crate) action: Action,
    pub(crate) bounds: Bounds,
    /// Where the player uses the entity from, one point in each place. For an entity to shoot at,
    /// this is where the player has seen it from.
    pub(crate) touch_points: BTreeMap<PlaceId, Vec3>,
    /// Where the player strikes the entity from with a weapon that reaches only just in front, one
    /// point in each place.
    pub(crate) strike_points: BTreeMap<PlaceId, Vec3>,
    /// How many rests of moving entities have been searched for touch points.
    pub(crate) rests_checked: usize,
    pub(crate) use_state: UseState,
    /// Whether using the entity has done something.
    pub(crate) has_worked: bool,
    /// For a door, the bits of `items` that the door said it wants when the player ran against it.
    /// For an item, the bits that the player got from it (NAV-6.14).
    pub(crate) keys: u32,
    /// How often the player has set out to use the entity.
    pub(crate) use_count: u32,
    /// When the player last used the entity.
    pub(crate) last_used_time: f64,
    /// Whether the entity is away from its first rest, as a door that stands open.
    pub(crate) has_moved: bool,
    /// Whether the player has gone into the entity.
    pub(crate) is_entered: bool,
    /// How long the player has braked beside the entity since it last found out where the entity
    /// leads, in seconds (NAV-6.16).
    pub(crate) braking_time: f64,
    /// Whether the entity has led out of the level at some time. It may lead elsewhere now.
    pub(crate) leads_to_exit: bool,
    /// How far away the player was when it last shot at the entity in vain.
    pub(crate) miss_distance: Option<f32>,
}

impl KnownEntity {
    /// An entity in `bounds` that the player has not used, with no point yet to use it from.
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

    /// Where a player whose weapon has the range `range` uses the entity from.
    pub(crate) const fn use_points(&self, range: WeaponRange) -> &BTreeMap<PlaceId, Vec3> {
        match (self.action, range) {
            (Action::Shoot, WeaponRange::Melee) => &self.strike_points,
            _ => &self.touch_points,
        }
    }

    /// How far the middle of the entity is from `at`.
    fn distance(&self, at: Vec3) -> f32 {
        (at - self.bounds.mins().midpoint(self.bounds.maxs())).length()
    }

    /// Whether `at` is at most half as far from the entity as where the player last shot at it in
    /// vain (NAV-6.20).
    fn is_much_nearer(&self, at: Vec3) -> bool {
        self.miss_distance
            .is_some_and(|missed| self.distance(at) <= missed / 2.0)
    }

    /// Notes that the player sees the entity from `at` on `place`, and so may shoot at it from
    /// there. Each place keeps the point nearest to the entity. When the player has shot at the
    /// entity in vain and is much nearer now, it tries again (NAV-6.20).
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

    /// Notes that the player has shot at the entity from `at` in vain. It tries again at once from
    /// points that are much nearer, when it knows any (NAV-6.20).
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

    /// Has the player shoot the entity open again (NAV-6.13). False when there is nowhere to do it
    /// from.
    ///
    /// The entity stopped a move that starts at the place `start`. The player shoots from there
    /// when it has seen the entity from there, and so can make the move at once. Otherwise it
    /// shoots from where the entity `stopped` it. If it shot from further away, the entity could be
    /// shut again before the player is there.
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

    /// Whether the player leaves the entity alone, because `avoids` is true for a place that it
    /// would use the entity from (NAV-6.22).
    pub(crate) fn is_avoided(&self, range: WeaponRange, avoids: impl Fn(PlaceId) -> bool) -> bool {
        self.use_points(range).keys().any(|&place| avoids(place))
    }

    /// Whether a player at `at` touches the entity, or is less than `across` from it to the side.
    pub(crate) fn is_within_reach(&self, at: Vec3, across: f32) -> bool {
        let nearest = at.max(self.bounds.mins()).min(self.bounds.maxs());
        let [x, y, z] = (nearest - at).get();
        x.abs() < across && y.abs() < across && (-TOUCH_ABOVE..=TOUCH_BELOW).contains(&z)
    }

    /// Whether a player with the goal `goal` wants to use the entity now. It wants an exit only to
    /// leave.
    pub(crate) fn is_wanted(&self, goal: Goal) -> bool {
        let is_set_off = matches!(self.action, Action::Push | Action::Shoot) && self.has_moved;
        let is_due = match self.use_state {
            UseState::Untried | UseState::Retry => !is_set_off,
            UseState::Tried => false,
            UseState::MovedSince => true,
        };
        is_due && (self.action != Action::Exit || goal == Goal::Exit)
    }

    /// Whether the player has not used the entity yet. Then it comes before those to use again
    /// (NAV-6.2).
    pub(crate) const fn is_new(&self) -> bool {
        matches!(self.use_state, UseState::Untried)
    }

    /// Whether the entity is a door that has not opened to the player yet and wants a key.
    pub(crate) fn is_locked(&self) -> bool {
        self.action == Action::Push && !self.has_worked && self.keys != 0
    }

    /// How far under the entity's box a player's origin may be to touch it. A player jumps up into
    /// an entity that sends it elsewhere, so there it may be lower.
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

    /// What the player does at the entity, now that the entity leads where `finding` says (NAV-6.7,
    /// NAV-6.16).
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

    /// Notes where the entity leads. When that is out of the level, the player uses the entity
    /// again at once (NAV-6.16).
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

    /// The move into the entity from `at` on `place` (NAV-6.10). It leads wherever the entity sends
    /// the player.
    pub(crate) fn entry_reachability(&self, place: PlaceId, at: Vec3) -> Reachability {
        let middle = self.bounds.mins().midpoint(self.bounds.maxs());
        let jumps = self.bounds.mins().z() > at.z() + TOUCH_BELOW;
        let (travel_type, height) = if jumps {
            (TravelType::BarrierJump, self.bounds.maxs().z())
        } else {
            (TravelType::Walk, at.z())
        };
        let from = Location { place, point: at };
        let into = Location {
            place,
            point: middle.with_z(height),
        };
        Reachability {
            landing: Landing::Elsewhere,
            ..Reachability::new(travel_type, from, into)
        }
    }

    /// Adds the points on `ground` from which the player uses the entity. For an entity to push,
    /// points where the world stops the player count only while there is no better one (NAV-6.4).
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

    /// Leaves out the point `from`, where the player ran at the entity and never came against it
    /// (NAV-6.30). False when that was the last point. Then the player knows them all again, because
    /// someone may have stood in its way.
    pub(crate) fn drop_touch_point(&mut self, from: Vec3, areas: &Areas) -> bool {
        self.touch_points.retain(|_, at| *at != from);
        let has_more = !self.touch_points.is_empty();
        if !has_more {
            self.rests_checked = 0;
            self.find_world_touch_points(areas);
        }
        has_more
    }

    /// Finds the points on the world's floors from which the player uses the entity.
    pub(crate) fn find_world_touch_points(&mut self, areas: &Areas) {
        self.add_use_points(&Ground::new(areas, Vec::new()));
    }

    /// Finds the points on moving entities from which the player uses this entity, on the rests
    /// that were not searched yet. `edict` is this entity.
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
                let known: BTreeSet<PlaceId> = self.touch_points.keys().copied().collect();
                self.add_use_points(&ground);
                self.retry_from_new_points(&known);
            }
        }
    }

    /// Has the player try again an entity that sent it nowhere, now that something has moved and it
    /// can enter from a place that is not among `known` (NAV-6.24). It tries only from there.
    fn retry_from_new_points(&mut self, known: &BTreeSet<PlaceId>) {
        let is_vain = self.use_state == UseState::Tried && !self.has_worked;
        let any_new = self.touch_points.keys().any(|place| !known.contains(place));
        if self.action == Action::Enter && is_vain && any_new {
            self.touch_points.retain(|place, _| !known.contains(place));
            self.use_state = UseState::Untried;
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;
    use crate::areas::tests::{areas, cuboid, slab};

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

    // spec NAV-6.24: a stream of air that led nowhere is tried again, from the new place alone, once
    // the player can enter it from one; not without a new place, not once it has worked, and a thing
    // to push is not
    #[test]
    fn a_stream_that_led_nowhere_is_tried_again_from_a_new_place() {
        let [old, new] = [2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let entered_from = |action, has_worked, places: &[PlaceId]| {
            let mut stream = KnownEntity::new(action, Bounds::at(Vec3::ZERO));
            (stream.use_state, stream.has_worked) = (UseState::Tried, has_worked);
            stream.touch_points = places.iter().map(|&place| (place, Vec3::ZERO)).collect();
            stream.retry_from_new_points(&BTreeSet::from([old]));
            let places: Vec<PlaceId> = stream.touch_points.into_keys().collect();
            (stream.use_state, places)
        };
        let both = vec![old, new];
        assert_eq!(
            entered_from(Action::Enter, false, &both),
            (UseState::Untried, vec![new])
        );
        assert_eq!(
            entered_from(Action::Enter, false, &[old]),
            (UseState::Tried, vec![old])
        );
        for (action, has_worked) in [(Action::Enter, true), (Action::Push, false)] {
            assert_eq!(
                entered_from(action, has_worked, &both),
                (UseState::Tried, both.clone()),
                "{action:?}"
            );
        }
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
}
