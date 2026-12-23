// SPDX-License-Identifier: GPL-3.0-or-later

//! What the game moves a player by: its box, the step it walks up, and the numbers of the running
//! level that its runs, jumps and falls are worked out from. Whoever plans a player's moves reads
//! them here (BOT-4.16).

use qc_progs::{Game, Progs};

use crate::clients::{ClientId, Lifecycle};
use crate::collision::HULL1;
use crate::settings::Setting;
use crate::{QcValue, World};

/// `STEPSIZE`, the highest step a walker goes up or down (PHYS-8.3, MOVE-1.3, QW-10.5).
pub const STEP_HEIGHT: f32 = 18.0;
/// How fast a jump takes a player up (`client.qc`: `self.velocity_z = self.velocity_z + 270;`,
/// QW-10.7).
pub const JUMP_SPEED: f32 = 270.0;
/// The longest a jump is taken to be in the air, in seconds (BOT-4.16): a standing jump's time at a
/// gravity of 54.
const LONGEST_JUMP: f32 = 10.0;
/// Half the width of a player's box (`VEC_HULL_MAX`).
pub const PLAYER_HALF_WIDTH: f32 = HULL1.maxs().x();
/// How far a player's box reaches below its origin, which stands so far above the floor
/// (`VEC_HULL_MIN`).
pub const PLAYER_FEET: f32 = -HULL1.mins().z();
/// How far a player's box reaches above its origin (`VEC_HULL_MAX`).
pub const PLAYER_HEAD: f32 = HULL1.maxs().z();

/// The numbers a player's moves are made with (BOT-4.16).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// The speed a fall gains in a second: `sv_gravity` times the player's own share of it.
    pub gravity: f32,
    /// `sv_friction`: the share of its speed a runner on the ground loses in a second.
    pub friction: f32,
    /// `sv_accelerate`: how many times the speed it asks for a runner gains in a second.
    pub accelerate: f32,
    /// The fastest a player runs: `sv_maxspeed`, or its own `maxspeed` in QuakeWorld.
    pub max_speed: f32,
}

impl Motion {
    /// What id's `sv_phys.c` and `sv_user.c` declare each setting with: the numbers the jump and
    /// the leap of a map's graph were measured under (BOT-2.4).
    pub const DECLARED: Self = Self {
        gravity: 800.0,
        friction: 4.0,
        accelerate: 10.0,
        max_speed: 320.0,
    };

    /// How fast a player that asks to run at `asked` runs.
    #[must_use]
    pub const fn run_speed(&self, asked: f32) -> f32 {
        asked.min(self.max_speed)
    }

    /// How long a standing jump is in the air, in seconds: [`LONGEST_JUMP`] at most, and that where
    /// the gravity brings no one down.
    #[must_use]
    pub const fn jump_time(&self) -> f32 {
        if self.gravity > 0.0 {
            (2.0 * JUMP_SPEED / self.gravity).min(LONGEST_JUMP)
        } else {
            LONGEST_JUMP
        }
    }

    /// How far a player on the ground at `speed` slides once it lets go, at most: friction takes its
    /// share of the speed a second, and more once it is slower than `sv_stopspeed` (PHYS-9.3).
    #[must_use]
    pub const fn slide(&self, speed: f32) -> f32 {
        if self.friction > 0.0 {
            speed / self.friction
        } else {
            f32::INFINITY
        }
    }

    /// What a player that asks to run at `asked` against its speed takes off it in a second, on the
    /// ground besides friction and in the air (PHYS-9.2, PHYS-9.4).
    #[must_use]
    pub const fn braking(&self, asked: f32) -> f32 {
        self.accelerate * self.run_speed(asked)
    }
}

impl Default for Motion {
    fn default() -> Self {
        Self::DECLARED
    }
}

impl World {
    /// The numbers the level moves a player by that has none of its own (BOT-4.16): the settings,
    /// or in QuakeWorld what its server read of them when the level spawned (QW-7.3).
    #[must_use]
    pub fn motion(&self) -> Motion {
        match self.game() {
            Game::Quake | Game::Hexen2 => {
                let value =
                    |setting: Setting, declared| self.setting(setting.name()).unwrap_or(declared);
                Motion {
                    gravity: value(Setting::Gravity, Motion::DECLARED.gravity),
                    friction: value(Setting::Friction, Motion::DECLARED.friction),
                    accelerate: value(Setting::Accelerate, Motion::DECLARED.accelerate),
                    max_speed: value(Setting::MaxSpeed, Motion::DECLARED.max_speed),
                }
            }
            Game::QuakeWorld => {
                let vars = self.builtins.quakeworld.movevars;
                Motion {
                    gravity: vars.gravity,
                    friction: vars.friction,
                    accelerate: vars.accelerate,
                    max_speed: vars.maxspeed,
                }
            }
        }
    }

    /// The numbers client `id` is moved by in a level of `level`'s (BOT-4.16): its player's
    /// `gravity` scales the level's (PHYS-6.4), and in QuakeWorld the gravity scale and the top
    /// speed are those its server last took from the player's fields (QW-11.4).
    pub(crate) fn motion_of(&self, progs: &Progs<'_>, id: ClientId, level: Motion) -> Motion {
        match self.game() {
            Game::Quake | Game::Hexen2 => {
                let scale = match self.edict_field(progs, id.edict(), "gravity") {
                    Some(QcValue::Float(scale)) if scale != 0.0 => scale,
                    Some(_) | None => 1.0,
                };
                Motion {
                    gravity: level.gravity * scale,
                    ..level
                }
            }
            Game::QuakeWorld => self
                .builtins
                .messages
                .clients
                .get(id)
                .and_then(|client| match client.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .map_or(level, |client| Motion {
                    gravity: level.gravity * client.entgravity,
                    max_speed: client.maxspeed,
                    ..level
                }),
        }
    }
}
