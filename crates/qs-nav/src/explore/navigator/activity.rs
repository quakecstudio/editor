// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player uses an entity that it can get to on its own floor, from setting out until it knows
//! what came of it (NAV-6.4, NAV-6.10, NAV-6.16). It runs over the unexplored parts of a floor in
//! the same way (NAV-6.6).
//!
//! Implements NAV-6.4, NAV-6.10, NAV-6.16 and NAV-6.30.

use qs_sim::{EdictNumber, UserCmd};
use qs_units::{Bounds, Vec3};

use crate::areas::Location;
use crate::explore::Goal;
use crate::explore::activations::EntityUse;
use crate::explore::known_entity::{Action, TeleporterDecision, UseState, WeaponRange};
use crate::explore::navigator::{Frame, Navigator};
use crate::motion::travel::RUN_COMMAND_SPEED;
use crate::moving::ground::TOUCH_MARGIN;
use crate::route::Step;

/// How long the player waits for an entity that it has set in motion to stop, in seconds.
const SETTLE_TIMEOUT: f64 = 1.0;
/// The player runs straight at the entity once it is no further than this to the side of its touch
/// point: half a player's width.
const STRAIGHT_RUN_OFFSET: f32 = 16.0;
/// How long the player brakes beside an entity before it finds out where that leads, in seconds. A
/// wind may hold the player against a wall for good (NAV-6.16).
const BRAKE_TIMEOUT: f64 = 1.0;
/// The longest frame that the game runs, in seconds. When more time has passed, the player was
/// doing something else.
const LONGEST_FRAME: f64 = 0.1;

/// What a player does where it is, between two routes. Quake III's bot has a state for each such
/// thing, as `AINode_Seek_ActivateEntity` (`ai_dmnet.c`).
#[derive(Clone, Copy, Debug)]
pub(super) enum Activity {
    /// The player uses an entity.
    ActivateEntity(ActivateGoal),
    /// The player runs to `target`, in a part of the floor where it has not been. It stops at
    /// `deadline`.
    ExploreFloor { target: Vec3, deadline: f64 },
}

/// How far a player has got with an [`ActivateGoal`].
#[derive(Clone, Copy, Debug)]
enum ActivatePhase {
    /// The player runs over the floor to where it uses the entity from.
    Approaching,
    /// The player uses the entity, and stops at `deadline`.
    Activating { deadline: f64 },
}

impl ActivatePhase {
    /// Whether the time to use the entity is over.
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
    /// The entity moved.
    Moved,
    /// The entity did what it was used for, but did not move.
    Done,
    Nothing,
}

/// An entity that the player uses, and how. This is Quake III's `bot_activategoal_t` (`ai_main.h`),
/// by which a bot shoots or pushes a button that opens its way.
#[derive(Clone, Copy, Debug)]
pub(super) struct ActivateGoal {
    entity: EdictNumber,
    /// The entity's box when the player set out.
    entity_bounds: Bounds,
    action: Action,
    /// The point that the player uses the entity from.
    origin: Vec3,
    /// When the player set out.
    start_time: f64,
    phase: ActivatePhase,
    /// When the entity began to move, `None` before that.
    moved_time: Option<f64>,
    /// Whether the player has come against the entity.
    has_touched: bool,
}

impl Navigator {
    /// The entity that the player shoots at now, if any (NAV-6.4).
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

    /// Begins to use the entity that the player wants most, of those that it can use from `here`.
    /// `None` when there is none. Beside an entity that sends it elsewhere, the player comes to
    /// rest first (NAV-6.16).
    pub(super) fn begin_activating(&mut self, frame: &Frame<'_>, here: Location) -> Option<Step> {
        let &Frame { level, me, .. } = frame;
        let (edict, entity) = self
            .memory
            .best_entity_at(here.place, me.position, frame.goal)?;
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
            has_touched: false,
        }));
        self.memory.entities.note_use_started(edict);
        Some(Step::Move(UserCmd::default()))
    }

    /// Begins to run to a part of the floor where the player has not been. `None` when there is
    /// none, or when the player does not explore floors now (NAV-6.6).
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

    /// The command that goes on with what the player is doing. `None` when that is nothing, or is
    /// over (NAV-6.4).
    pub(super) fn continue_activity(&mut self, frame: &Frame<'_>) -> Option<UserCmd> {
        // The activity is taken out here. A function that goes on with it puts it back.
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

    /// Goes on running to `target`. The point counts as visited when the player is there, and also
    /// when it cannot get there.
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

    /// Goes on finding out where an entity leads, and then goes in or not (NAV-6.10, NAV-6.16).
    fn continue_entering(&mut self, frame: &Frame<'_>, activity: ActivateGoal) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        // The player goes in at once when the entity leads to a place where it has not been.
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

    /// Goes on using an entity that the player runs against, runs over, stands on or shoots at
    /// (NAV-6.4).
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
            // A button acts only once it is all the way in (NAV-6.4).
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
        // What lies behind a crusher is left for another time (NAV-4.16). The player waits for one
        // that moves now (NAV-4.19).
        let (planner, scene) = (&self.journey.planner, level.scene(self.journey.entities()));
        let is_out_of_reach = matches!(activity.phase, ActivatePhase::Approaching)
            && planner.runs_into_deadly_path(&scene, me.position, activity.origin)
            && !planner.runs_before_crusher(&scene, me.position, activity.origin);
        let is_over = is_done || is_out_of_reach || activity.phase.is_over(now);
        activity.has_touched |= self.memory.entities.is_against(edict, me);
        let is_missed = is_over && !is_done && !is_out_of_reach && !activity.has_touched;
        if is_missed
            && action == Action::Push
            && let Some(entity) = self.memory.entities.by_edict.get_mut(&edict)
            && entity.drop_touch_point(activity.origin, &level.map.areas)
        {
            return None;
        }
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
                // The player sees what it carries now before it chooses what is next.
                self.memory.look_now();
                return Some(UserCmd::default());
            }
            return None;
        }
        let command = self.approach_entity(frame, &mut activity);
        self.activity = Some(Activity::ActivateEntity(activity));
        command
    }

    /// Notes that the player has used the entity `edict`, and what came of it.
    fn note_tried(&mut self, frame: &Frame<'_>, edict: EdictNumber, outcome: ActivateResult) {
        let &Frame { level, me, .. } = frame;
        let range = self.memory.entities.weapon_range;
        let leads_nowhere = !self.journey.entities().has_moved_to_rest(edict);
        let Some(entity) = self.memory.entities.by_edict.get_mut(&edict) else {
            return;
        };
        entity.use_state = UseState::Tried;
        entity.last_used_time = level.world.time();
        // A lift that has only set off may be stopped on its way (NAV-6.32).
        let is_unfinished_ride = entity.action == Action::StandOn && leads_nowhere;
        // A door that opens every time is news only the first time.
        let works = !entity.has_worked && outcome != ActivateResult::Nothing && !is_unfinished_ride;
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

    /// The command that takes the player over the floor to its touch point, and then straight at
    /// the entity.
    fn approach_entity(
        &mut self,
        frame: &Frame<'_>,
        activity: &mut ActivateGoal,
    ) -> Option<UserCmd> {
        let &Frame { level, me, .. } = frame;
        let entity = self.memory.entities.by_edict.get(&activity.entity)?;
        // The player may touch the entity before it is at the touch point.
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
        // A player that shoots stands still.
        if activity.action == Action::Shoot {
            return Some(me.brake_command(&level.map.areas));
        }
        let middle = entity.bounds.mins().midpoint(entity.bounds.maxs());
        let there = (activity.origin - me.position).with_z(0.0);
        let at_it = (nearest - me.position).with_z(0.0);
        let (toward, far) = at_it.normalize();
        let aside = (there - toward * there.dot(toward)).length();
        // Beside an entity that is flush with a wall, the wall stops the player and not the entity.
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
