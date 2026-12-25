// SPDX-License-Identifier: GPL-3.0-or-later

//! The trial of a move in a copy of the game (NAV-3.6). Quake III tries a jump so before it keeps
//! it (`AAS_PredictClientMovement`), with movement code of its own; here it is the game's.
//!
//! Implements NAV-3.6 and NAV-3.7.

use qc_progs::Progs;
use qs_sim::{ClientId, EdictNumber, HostCommand, QcValue, World};
use qs_units::Vec3;

use crate::attempt::{Attempt, RUN};
use crate::edicts::Edicts;
use crate::moves::{Lands, Move, Travel};
use crate::player::{FRAMES_A_SECOND, Player, SAME_SPEED};
use crate::scene::Scene;

/// The most frames of a trial besides those of a run to its end: over two seconds.
const FRAMES: u16 = 160;
/// Under this many frames, a trial has run one.
const FIRST_FRAME: f32 = 1.5;
/// How many frames in a row a player may stand still before the trial has failed.
const STILL_FRAMES: u16 = 40;
/// How near where a trial began, and how near its speed, a player is for the trial to hold for it.
const SAME_PLACE: f32 = 24.0;
/// How far a player slides at most before it comes to rest. One that swims glides 41 units.
const SLIDES: f32 = 64.0;
/// The most frames of a trial that the player waits in, for a thing to come, to take it along or to
/// let it by: twenty seconds.
const WAITS: f32 = 1440.0;
/// The frames that it waits in for a thing that nothing in the game is about to move: a second.
const WAITS_IN_VAIN: f32 = 72.0;
/// The frames of one flight that are taken off the trial's: a second, longer than a jump. A player
/// that hops at a ledge too high for it is not to go on so.
const FLIGHT: f32 = 72.0;
/// The most frames in the air besides those, as in a wind that lets the player down slowly: twenty
/// seconds.
const ALOFT: f32 = 1440.0;
/// How far a player moves in a frame, at least, not to be still.
const STILL: f32 = 0.2;
/// How far a player goes in a frame at most, unless something sends it.
const SENT: f32 = 60.0;

/// A trial under way (NAV-3.6), which may be left and gone on with (NAV-4.4).
#[derive(Clone)]
pub(crate) struct Trial {
    pub(crate) attempt: Attempt,
    copy: World,
    id: ClientId,
    /// The player as the trial began, and as it is now in the copy.
    began: Player,
    me: Player,
    /// What the trial came to, once it is over.
    pub(crate) outcome: Option<Outcome>,
    /// The frames made, and those of them that the player waited in.
    frames: f32,
    waited: f32,
    /// The frames of the flight that the player is in now, and those over [`FLIGHT`] of each.
    flight: f32,
    aloft: f32,
    /// The most frames besides those waited in and those aloft.
    most: f32,
    /// How many frames in a row the player has stood still.
    still: u16,
    /// Whether something sent the player elsewhere, as a teleporter does.
    pub(crate) is_sent: bool,
}

impl Trial {
    /// The trial of `making` in `copy`, a copy of the game of `scene`, `None` without a player.
    pub(crate) fn new(
        attempt: Attempt,
        scene: &Scene<'_>,
        copy: World,
        id: ClientId,
    ) -> Option<Self> {
        let me = Player::of(&copy, scene.progs, id)?;
        let way = (attempt.planned.start - me.at).with_z(0.0).length() + attempt.planned.across();
        Some(Self {
            attempt,
            copy,
            id,
            began: me,
            me,
            outcome: None,
            frames: 0.0,
            waited: 0.0,
            flight: 0.0,
            aloft: 0.0,
            most: f32::from(FRAMES) + me.runs_for(way) * FRAMES_A_SECOND,
            still: 0,
            is_sent: false,
        })
    }

    /// How long the player has been at it, in seconds.
    pub(crate) fn time(&self) -> f64 {
        f64::from(self.frames / FRAMES_A_SECOND)
    }

    /// Whether what the trial says holds for the player as `me` has it: it began from about there
    /// and moving about so, or it ended the level, which may not wait for the player to stand still
    /// (NAV-4.4).
    pub(crate) fn holds_for(&self, me: &Player) -> bool {
        let is_knocked = self.began.is_at_rest() && !me.is_at_rest();
        (me.at - self.began.at).length() < SAME_PLACE
            && (is_knocked
                || self.outcome == Some(Outcome::LevelEnd)
                || (me.velocity - self.began.velocity).length() < SAME_SPEED)
    }

    /// Whether the player is no further from where the trial began than it slides.
    pub(crate) fn is_near(&self, me: &Player) -> bool {
        (me.at - self.began.at).length() < SLIDES
    }

    /// Where the player is in the trial now.
    pub(crate) const fn at(&self) -> Vec3 {
        self.me.at
    }

    /// Whether the player was swimming as the trial began.
    pub(crate) const fn began_in_water(&self) -> bool {
        self.began.swims
    }

    /// The trial is of `mv` from now on, which ends where it did, and so it has made it.
    pub(crate) fn leads_by(&mut self, mv: Move) {
        self.attempt.planned = mv;
        self.outcome = Some(Outcome::Made(self.frames / FRAMES_A_SECOND));
    }

    /// How the player is as the trial left it, when it has come to rest or was sent there.
    pub(crate) fn ended(&self) -> Option<&Player> {
        let is_there = (self.me.on_ground || self.me.swims) && self.me.carried_by.is_none();
        (is_there && (self.still > STILL_FRAMES || self.is_sent)).then_some(&self.me)
    }

    /// The game as the trial has it.
    pub(crate) const fn world(&self) -> &World {
        &self.copy
    }

    /// The game as the trial left it.
    pub(crate) fn into_world(self) -> World {
        self.copy
    }

    /// The whole trial.
    pub(crate) fn whole(mut self, scene: &Scene<'_>) -> Outcome {
        loop {
            self.goes_on(scene);
            if let Some(outcome) = self.outcome {
                return outcome;
            }
        }
    }

    /// Makes one frame more. `scene` is the player's own game, for what it knows.
    pub(crate) fn goes_on(&mut self, scene: &Scene<'_>) {
        self.outcome = self.frame(scene);
    }

    /// Makes one frame more, and says what the trial came to when that ended it.
    fn frame(&mut self, scene: &Scene<'_>) -> Option<Outcome> {
        if self.frames >= self.most + self.waited + self.aloft {
            return Some(Outcome::Missed(self.me.at));
        }
        let progs = scene.progs;
        let now = Scene {
            world: &self.copy,
            ..*scene
        };
        if self.waited >= WAITS_IN_VAIN && self.attempt.waits_in_vain(&now) {
            return Some(Outcome::Missed(self.me.at));
        }
        let is_sent_up = self.attempt.planned.lands == Lands::Elsewhere && self.me.is_in_the_air();
        let waits = self.waited < WAITS
            && (self.me.carried_by.is_some()
                || is_sent_up
                || self.attempt.waits(&now, &self.me)
                || (self.still > 0 && now.moves_beside(self.me.at)));
        let command = self.attempt.command(&now, &self.me);
        self.copy.set_command(self.id, command);
        let frametime = f64::from(1.0 / FRAMES_A_SECOND);
        if self.copy.frame(progs, frametime).is_err() {
            return Some(Outcome::Untried);
        }
        drop(self.copy.take_messages(self.id));
        self.frames += 1.0;
        self.flight = if self.me.is_in_the_air() {
            self.flight + 1.0
        } else {
            0.0
        };
        if waits {
            self.waited += 1.0;
        } else if self.flight > FLIGHT && self.aloft < ALOFT {
            self.aloft += 1.0;
        }
        let Some(me) = Player::of(&self.copy, progs, self.id) else {
            return Some(Outcome::Untried);
        };
        let moved = me.at - self.me.at;
        self.me = me;
        let asked = self.copy.take_host_command();
        if has_left_level(&self.copy, progs, self.id, asked.as_ref()) {
            return Some(Outcome::LevelEnd);
        }
        let is_sent_now = moved.with_z(0.0).length() > SENT;
        if is_sent_now {
            // One put in solid, as in a shut door, is back where it was before (PHYS-8.7).
            if self.frames < FIRST_FRAME {
                return Some(Outcome::Untried);
            }
            self.is_sent = true;
        }
        let now = Scene {
            world: &self.copy,
            ..*scene
        };
        if self.attempt.is_made(&now, &me) {
            return Some(Outcome::Made(self.frames / FRAMES_A_SECOND));
        }
        // One sent out of water swims in the game's fields until its next frame.
        if self.is_sent && !is_sent_now && (me.on_ground || me.swims) {
            return Some(Outcome::Missed(me.at));
        }
        if moved.length() >= STILL {
            self.still = 0;
        } else if !waits && !me.is_in_the_air() {
            self.still = self.still.saturating_add(1);
        }
        (self.still > STILL_FRAMES).then_some(Outcome::Missed(me.at))
    }
}

/// What a trial of a move came to (NAV-3.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// The player made it, in so many seconds.
    Made(f32),
    /// The player ended here instead.
    Missed(Vec3),
    /// The level ended.
    LevelEnd,
    /// The game did not put the player at the start, or stopped.
    Untried,
}

/// Whether client `id` is out of the level that `world` runs, when the game has just asked its host
/// for `asked`: the intermission holds it, as id's `execute_changelevel` does ("`other.movetype =
/// MOVETYPE_NONE;`", "`other.solid = SOLID_NOT;`"), or another level is to load. A level asked for
/// again, as single player does when the player dies (PHYS-10.6), is not left.
#[must_use]
pub fn has_left_level(
    world: &World,
    progs: &Progs<'_>,
    id: ClientId,
    asked: Option<&HostCommand>,
) -> bool {
    let (edicts, me) = (Edicts::of(world, progs), EdictNumber::new(id.edict()));
    let is_held = edicts.is_zero(me, "movetype") && edicts.is_zero(me, "solid");
    let loads_another = asked.is_some_and(|asked| match asked {
        HostCommand::Changelevel { .. }
        | HostCommand::Changelevel2 { .. }
        | HostCommand::Map(_) => true,
        HostCommand::Restart(_)
        | HostCommand::Save(_)
        | HostCommand::Load(_)
        | HostCommand::Quit => false,
    });
    is_held || loads_another
}

impl Move {
    /// Tries it with client `id` in a copy of the game of `scene`, which it leaves as it was
    /// (NAV-3.6).
    #[must_use]
    pub fn tried(&self, scene: &Scene<'_>, id: ClientId) -> Outcome {
        let progs = scene.progs;
        let mut copy = scene.world.copy_to_try();
        let Some(before) = Player::of(&copy, progs, id) else {
            return Outcome::Untried;
        };
        if !self.place(&mut copy, progs, id, &before) {
            return Outcome::Untried;
        }
        Trial::new(Attempt::new(*self), scene, copy, id)
            .map_or(Outcome::Untried, |trial| trial.whole(scene))
    }

    /// Puts the player at its start, at rest or, for a leap, at the run it needs; false when the
    /// game does not take it.
    fn place(&self, world: &mut World, progs: &Progs<'_>, id: ClientId, before: &Player) -> bool {
        let Some(QcValue::Vector([_, _, height])) = world.edict_field(progs, id.edict(), "origin")
        else {
            return false;
        };
        let raised = before.at.z() - height;
        let origin = self.start.with_z(self.start.z() - raised);
        let velocity = match self.travel {
            Travel::Walk
            | Travel::Jump
            | Travel::Fall
            | Travel::Swim
            | Travel::ClimbOut
            | Travel::Ride => Vec3::ZERO,
            Travel::Leap => {
                let (way, _) = (self.end - self.start).with_z(0.0).normalize();
                way * before.motion.run_speed(RUN)
            }
        };
        [("origin", origin), ("velocity", velocity)]
            .into_iter()
            .all(|(field, value)| {
                let value = QcValue::Vector(value.get());
                world
                    .set_field_value(progs, id.edict(), field, &value)
                    .is_ok()
            })
    }
}
