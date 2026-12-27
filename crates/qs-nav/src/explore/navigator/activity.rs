// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player uses an entity that it has come to, from when it sets out for it over the floor
//! until it has found out what came of it (NAV-6.4, NAV-6.10, NAV-6.16). It covers a part of a
//! floor the same way (NAV-6.6).
//!
//! Implements NAV-6.4, NAV-6.10 and NAV-6.16.

use qs_sim::{EdictNumber, UserCmd};
use qs_units::{Bounds, Vec3};

use crate::explore::activations::EntityUse;
use crate::explore::known_entity::{Action, TeleporterDecision, UseState, WeaponRange};
use crate::explore::navigator::{Frame, Goal, Navigator};
use crate::motion::travel::RUN_COMMAND_SPEED;
use crate::moving::ground::TOUCH_MARGIN;
use crate::route::floor_run::Step;
use crate::route::planner::Location;

/// How long, in seconds, it waits at most for an entity that it has set going to come to rest.
const SETTLE_TIMEOUT: f64 = 1.0;
/// How far to the side of the point that it touches an entity from a player runs straight at the
/// entity: half its width.
const STRAIGHT_RUN_OFFSET: f32 = 16.0;
/// How long a player brakes at most by an entity before it finds out where that leads, in seconds,
/// as a wind may hold it against a wall for good (NAV-6.16).
const BRAKE_TIMEOUT: f64 = 1.0;
/// The longest frame that the game runs, in seconds. The player did something else in what is
/// longer.
const LONGEST_FRAME: f64 = 0.1;

/// What a player does at the place where it is, between two routes. Quake III has a state of its
/// bot for each such thing, as `AINode_Seek_ActivateEntity` (`ai_dmnet.c`).
#[derive(Clone, Copy, Debug)]
pub(super) enum Activity {
    /// It uses an entity.
    ActivateEntity(ActivateGoal),
    /// It runs to `target`, a point of the floor where it has not been, until `deadline` at most.
    ExploreFloor { target: Vec3, deadline: f64 },
}

/// How far a player has come with an [`ActivateGoal`].
#[derive(Clone, Copy, Debug)]
enum ActivatePhase {
    /// It runs over the floor to where it uses the entity from.
    Approaching,
    /// It is there, and uses it until `deadline` at most.
    Activating { deadline: f64 },
}

impl ActivatePhase {
    /// Whether it has used the entity for as long as it does by `now`.
    fn is_over(self, now: f64) -> bool {
        match self {
            Self::Approaching => false,
            Self::Activating { deadline } => now > deadline,
        }
    }
}

/// What came of using an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivateResult {
    /// It moved.
    Moved,
    /// It did what the player used it for, and did not move.
    Done,
    Nothing,
}

/// An entity to use, and from where. It is Quake III's `bot_activategoal_t` (`ai_main.h`), which
/// has a bot shoot or push a button that opens its way.
#[derive(Clone, Copy, Debug)]
pub(super) struct ActivateGoal {
    entity: EdictNumber,
    /// The entity's box as the player set out for it.
    entity_bounds: Bounds,
    action: Action,
    /// Where the player uses it from.
    origin: Vec3,
    /// When the player set out for it.
    start_time: f64,
    phase: ActivatePhase,
    /// When the entity began to move, once it has.
    moved_time: Option<f64>,
}

impl ActivateGoal {
    pub(super) const fn edict(&self) -> EdictNumber {
        self.entity
    }
}

impl Navigator {
    /// The edict of what the player shoots at now, if anything (NAV-6.4).
    #[must_use]
    pub fn target(&self) -> Option<EdictNumber> {
        match self.activity? {
            Activity::ActivateEntity(ActivateGoal {
                entity: edict,
                action: Action::Shoot,
                phase: ActivatePhase::Activating { .. },
                ..
            }) => Some(edict),
            Activity::ActivateEntity(_) | Activity::ExploreFloor { .. } => None,
        }
    }

    /// Begins to use what the player wants most of what it can use from `here`, `None` when there
    /// is nothing. One that sends it elsewhere it comes to rest by first (NAV-6.16).
    pub(super) fn begin_activating(&mut self, frame: &Frame<'_>, here: Location) -> Option<Step> {
        let &Frame { level, me, .. } = frame;
        let (edict, entity) = self.memory.best_entity_at(
            &self.journey.planner,
            here.place,
            me.position,
            (frame.goal, self.route_trap_policy(frame.goal)),
        )?;
        let now = level.world.time();
        let from = entity.use_points(self.memory.entities.weapon_range);
        let at = from.get(&here.place).copied().unwrap_or(me.position);
        let mut phase = ActivatePhase::Approaching;
        if entity.action == Action::Enter {
            let entered = entity.entry_reachability(here.place, at);
            let slides = !me.is_at_rest() && !me.is_in_the_air();
            if slides && entity.braking_time < BRAKE_TIMEOUT {
                if let Some(entity) = self.memory.entities.by_edict.get_mut(&edict) {
                    entity.braking_time += frame.elapsed.min(LONGEST_FRAME);
                }
                return Some(Step::Move(me.brake_command(&level.map.areas)));
            }
            if !(entity.has_worked && self.journey.use_known_destination(level, &entered)) {
                self.journey.begin_probe(level, entered);
            }
            phase = ActivatePhase::Activating {
                deadline: now + entity.action.duration(),
            };
        }
        self.activity = Some(Activity::ActivateEntity(ActivateGoal {
            entity: edict,
            entity_bounds: entity.bounds,
            action: entity.action,
            origin: at,
            start_time: now,
            phase,
            moved_time: None,
        }));
        self.memory.entities.note_use_started(edict);
        Some(Step::Move(UserCmd::default()))
    }

    /// Begins to run to a part of the floor where the player has not been, `None` when it does not
    /// or none is left (NAV-6.6).
    pub(super) fn begin_exploring_floor(
        &mut self,
        frame: &Frame<'_>,
        here: Location,
    ) -> Option<Step> {
        let now = frame.level.world.time();
        if !self.memory.explores_floors(frame.goal, now) {
            return None;
        }
        let to = self.memory.unexplored_point_on(here.place, here.point)?;
        self.activity = Some(Activity::ExploreFloor {
            target: to,
            deadline: now + frame.me.run_time_to(to) + Action::ExploreFloor.duration(),
        });
        Some(Step::Move(UserCmd::default()))
    }

    /// The command that goes on with what the player uses, `None` when that is nothing or is over
    /// (NAV-6.4).
    pub(super) fn continue_activity(&mut self, frame: &Frame<'_>) -> Option<UserCmd> {
        // What goes on puts itself back.
        match self.activity.take()? {
            Activity::ExploreFloor { target, deadline } => {
                self.continue_exploring_floor(frame, target, deadline)
            }
            Activity::ActivateEntity(activity) => {
                let bounds = self.memory.entities.by_edict.get(&activity.entity);
                let is_elsewhere =
                    bounds.map(|entity| entity.bounds) != Some(activity.entity_bounds);
                match activity.action {
                    Action::PickUp if is_elsewhere => None,
                    Action::Enter => self.continue_entering(frame, activity),
                    Action::Exit
                    | Action::Push
                    | Action::StandOn
                    | Action::PickUp
                    | Action::Shoot
                    | Action::ExploreFloor => self.continue_activating(frame, activity),
                }
            }
        }
    }

    /// Runs on to `target`. The player has been there once it is, or cannot come there.
    fn continue_exploring_floor(
        &mut self,
        frame: &Frame<'_>,
        target: Vec3,
        deadline: f64,
    ) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let step = self.journey.run_over_floor(level, me, target);
        let is_over = level.world.time() > deadline || me.is_in_the_air();
        match step {
            Step::Move(command) if !is_over => {
                self.activity = Some(Activity::ExploreFloor { target, deadline });
                Some(command)
            }
            Step::Move(_) | Step::Arrived | Step::NoRoute => {
                self.memory.note_visited(target);
                None
            }
        }
    }

    /// Goes on finding out where an entity leads, and goes in or not (NAV-6.10, NAV-6.16).
    fn continue_entering(&mut self, frame: &Frame<'_>, activity: ActivateGoal) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        // It goes in at once where it has not been yet.
        let goes_on = matches!(frame.goal, Goal::Exit | Goal::ExploreEverything);
        let seen = &self.memory.seen;
        let is_wanted = |to| goes_on && !seen.has_visited(to);
        let Some(finding) = self.journey.continue_probe(level, is_wanted) else {
            self.activity = Some(Activity::ActivateEntity(activity));
            return Some(me.brake_command(&level.map.areas));
        };
        let here = level.scene(self.journey.entities()).place_at(me.position)?;
        let entity = self.memory.entities.by_edict.get_mut(&activity.entity)?;
        let entry = entity.teleporter_decision(finding);
        if entry == TeleporterDecision::Wait && !activity.phase.is_over(level.world.time()) {
            self.journey
                .begin_probe(level, entity.entry_reachability(here, activity.origin));
            self.activity = Some(Activity::ActivateEntity(activity));
            return Some(me.brake_command(&level.map.areas));
        }
        if entry != TeleporterDecision::Enter {
            self.journey.drop_prediction();
        }
        entity.note_destination(finding);
        None
    }

    /// Goes on with an entity that the player runs at, over or on to, or shoots at (NAV-6.4).
    fn continue_activating(
        &mut self,
        frame: &Frame<'_>,
        mut activity: ActivateGoal,
    ) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let ActivateGoal {
            entity: edict,
            action,
            ..
        } = activity;
        let now = level.world.time();
        let is_moving = level.edicts().is_moving(edict);
        if is_moving && matches!(action, Action::Push | Action::Shoot) {
            // A button sets off what it opens only once it is all the way in (NAV-6.4).
            let moved_time = *activity.moved_time.get_or_insert(now);
            if now - moved_time < SETTLE_TIMEOUT {
                self.activity = Some(Activity::ActivateEntity(activity));
                return Some(me.brake_command(&level.map.areas));
            }
        }
        let is_done = action.is_done(level, edict);
        let has_moved = is_moving || activity.moved_time.is_some();
        let is_touched = action == Action::PickUp && self.memory.entities.is_touched(edict, me);
        if matches!(activity.phase, ActivatePhase::Activating { .. }) || is_touched || has_moved {
            self.memory.activations.note_use(EntityUse {
                entity: edict,
                action,
                start_time: activity.start_time,
                end_time: now,
            });
        }
        let is_over = is_done || activity.phase.is_over(now);
        if is_over || is_touched || (has_moved && action != Action::Exit) {
            let outcome = if has_moved {
                ActivateResult::Moved
            } else if is_done {
                ActivateResult::Done
            } else {
                ActivateResult::Nothing
            };
            self.note_tried(frame, edict, outcome);
            if is_touched {
                // What it has now it sees before it chooses what is next.
                self.memory.look_now();
                return Some(UserCmd::default());
            }
            return None;
        }
        let command = self.approach_entity(frame, &mut activity);
        self.activity = Some(Activity::ActivateEntity(activity));
        command
    }

    /// The player is done with the entity `edict`, and that was the `outcome`.
    fn note_tried(&mut self, frame: &Frame<'_>, edict: EdictNumber, outcome: ActivateResult) {
        let &Frame { level, me, .. } = frame;
        let range = self.memory.entities.weapon_range;
        let Some(entity) = self.memory.entities.by_edict.get_mut(&edict) else {
            return;
        };
        entity.use_state = UseState::Tried;
        entity.last_used_time = level.world.time();
        // A door that opens each time is news once.
        let works = !entity.has_worked && outcome != ActivateResult::Nothing;
        entity.has_worked |= works;
        if entity.action == Action::Push && outcome != ActivateResult::Moved {
            entity.keys = level.edicts().items(edict);
        }
        if entity.action == Action::Shoot && range != WeaponRange::Melee && !works {
            entity.note_missed(me.position);
        }
        if works {
            self.memory.retries.note_news();
        }
    }

    /// The command that takes the player over the floor to where it uses the entity, and then
    /// straight at it.
    fn approach_entity(
        &mut self,
        frame: &Frame<'_>,
        activity: &mut ActivateGoal,
    ) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let entity = self.memory.entities.by_edict.get(&activity.entity)?;
        // One that it runs against or over it may come to before it is where it meant to touch it.
        let nearest = me
            .position
            .max(entity.bounds.mins())
            .min(entity.bounds.maxs());
        let is_beside = (nearest - me.position).with_z(0.0).length() <= TOUCH_MARGIN + 1.0
            && matches!(
                activity.action,
                Action::Push | Action::Exit | Action::PickUp
            );
        if matches!(activity.phase, ActivatePhase::Approaching) {
            if !is_beside
                && let Step::Move(command) = self.journey.run_over_floor(level, me, activity.origin)
            {
                return Some(command);
            }
            activity.phase = ActivatePhase::Activating {
                deadline: level.world.time() + activity.action.duration(),
            };
        }
        if activity.action == Action::StandOn {
            return Some(me.stand_at_command(activity.origin));
        }
        // First to where it is touched from, then straight at it: its middle may be far along it.
        if activity.action == Action::Shoot {
            return Some(me.brake_command(&level.map.areas));
        }
        let middle = entity.bounds.mins().midpoint(entity.bounds.maxs());
        let there = (activity.origin - me.position).with_z(0.0);
        let at_it = (nearest - me.position).with_z(0.0);
        let (toward, far) = at_it.normalize();
        let aside = (there - toward * there.dot(toward)).length();
        // Against the wall beside an entity that is flush with it, the wall stops the player.
        let is_before = |at: Vec3| level.map.areas.is_open_into(entity.bounds, at);
        let is_blocked = activity.action == Action::Push
            && !is_before(me.position)
            && is_before(activity.origin);
        let way = if !is_beside || aside >= STRAIGHT_RUN_OFFSET || is_blocked {
            there
        } else if far > 0.0 {
            at_it
        } else {
            (middle - me.position).with_z(0.0)
        };
        Some(UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUN_COMMAND_SPEED,
            ..UserCmd::default()
        })
    }
}
