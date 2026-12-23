// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a `trigger_push` carries a player (BOT-2.32): the push sets the player's velocity at
//! each touch, gravity pulls the player down between, and the player steers a little in the air,
//! frame by frame until it lands.

use qs_sim::{JUMP_SPEED, Motion};
use qs_units::{Axis, Vec3};

use super::{Crossed, FINE, Ground, Held, Landing, Way};

/// How long a frame of a flight is: id's client sends a move 72 times a second (PHYS-9.4).
const FRAME: f32 = 1.0 / 72.0;
/// How many frames a flight is followed for, 10 seconds, before it is taken to land nowhere.
const MOST_FRAMES: u16 = 720;
/// The fastest a player in the air steers itself along the way it asks for:
/// `SV_AirAccelerate`'s "`if (wishspd > 30) wishspd = 30;`".
const AIR_STEER: f32 = 30.0;
/// The ways a player in the air may steer: none, and each way along an axis.
const STEERS: [[f32; 2]; 5] = [[0.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];

/// How a flight starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Launch {
    /// On the ground or falling: it is a flight once a push carries the player.
    ByPush,
    /// By a jump, already off the ground.
    Jumped,
}

impl Ground<'_> {
    /// Where the pushes carry a player at `at` holding `held` (BOT-2.32): one whose box touches
    /// a push already, and one who jumps into a push over it. Each flight is followed once for
    /// each way the player steers in the air.
    pub(super) fn flights(&self, held: Held, at: Vec3) -> Vec<Landing> {
        let mut flights = Vec::new();
        let touching = self.pushes.iter().any(|push| push.volume.touched(at, 0.0));
        let jumped = self.jump.is_some_and(|jump| {
            let top = at.with_z(at.z() + jump.height);
            !touching && self.pushes.iter().any(|push| push.volume.touched(top, 0.0))
        });
        let (velocity, launch) = if touching {
            (Vec3::splat(0.0), Launch::ByPush)
        } else if jumped {
            (Vec3::new(0.0, 0.0, JUMP_SPEED), Launch::Jumped)
        } else {
            return flights;
        };
        for [x, y] in STEERS {
            flights.extend(
                self.fly(held, at, velocity, Vec3::new(x, y, 0.0), Launch::ByPush)
                    .map(|landing| Landing {
                        way: match landing.way {
                            Way::Gone => Way::Flown(launch),
                            Way::Leapt | Way::Sent(_) | Way::Flown(_) => landing.way,
                        },
                        ..landing
                    }),
            );
        }
        flights
    }

    /// Where a running jump carries a player at `at` holding `held`, under a gravity weaker than
    /// the one the measured jumps hold for (BOT-2.40): none under that gravity or a stronger one,
    /// where the measured jumps are the player's. The player runs at its top speed
    /// along each pace of `steps` and jumps, [`JUMP_SPEED`] up: those a leap is tried along, as no
    /// pace there lands on level ground. It holds that way in the air, and the flight is followed
    /// to where it lands.
    pub(super) fn jumps(&self, held: Held, at: Vec3, steps: &[[f32; 2]]) -> Vec<Landing> {
        if self.jump.is_none() || self.motion.gravity >= Motion::DECLARED.gravity {
            return Vec::new();
        }
        steps
            .iter()
            .filter_map(|&[x, y]| {
                let (way, _) = Vec3::new(x, y, 0.0).normalize();
                let velocity = way * self.motion.max_speed + Vec3::new(0.0, 0.0, JUMP_SPEED);
                let landing = self.fly(held, at, velocity, way, Launch::Jumped)?;
                Some(Landing {
                    way: match landing.way {
                        Way::Gone => Way::Leapt,
                        Way::Leapt | Way::Sent(_) | Way::Flown(_) => landing.way,
                    },
                    ..landing
                })
            })
            .collect()
    }

    /// A flight from `from` at `velocity`, the player asking to go along `steer`: where it lands
    /// once it has been launched, by a jump or a push, as `SV_Physics_Client` moves it. Each
    /// frame, in order:
    /// 1. A push the player's box touches sets its velocity (`trigger_push_touch`).
    /// 2. The player steers (`SV_AirAccelerate`).
    /// 3. Gravity pulls it down (`SV_AddGravity`).
    /// 4. It moves, sliding along what it meets (`SV_FlyMove`).
    ///
    /// `None` when nothing launches it, it lands in lava, or it is still in the air after
    /// [`MOST_FRAMES`].
    fn fly(
        &self,
        held: Held,
        from: Vec3,
        mut velocity: Vec3,
        steer: Vec3,
        launch: Launch,
    ) -> Option<Landing> {
        let motion = self.motion;
        let mut at = from;
        let mut launched = launch == Launch::Jumped;
        let mut crossed = Crossed::default();
        for _ in 0..MOST_FRAMES {
            let push = self.pushes.iter().find(|push| push.volume.touched(at, 0.0));
            if let Some(push) = push {
                velocity = push.velocity;
                launched = true;
            }
            let along = velocity.x() * steer.x() + velocity.y() * steer.y();
            let add = AIR_STEER - along;
            if add > 0.0 {
                velocity += steer * add.min(motion.accelerate * motion.max_speed * FRAME);
            }
            velocity[Axis::Z] -= motion.gravity * FRAME;
            let was = at;
            let step = velocity * FRAME;
            if self.blocked(held, at + step) {
                for axis in [Axis::Z, Axis::X, Axis::Y] {
                    let mut moved = at;
                    moved[axis] += step[axis];
                    if self.blocked(held, moved) {
                        velocity[axis] = 0.0;
                    } else {
                        at = moved;
                    }
                }
            } else {
                at += step;
            }
            crossed = crossed.with(self.crossed_in(was, at));
            if self.in_lava(at) {
                return None;
            }
            if let Some(teleport) = self
                .teleports
                .iter()
                .find(|teleport| teleport.works(held) && teleport.volume.touched(at, 0.0))
            {
                let sent = self.fall(held, self.on_lattice(held, teleport.to));
                return launched.then_some(Landing {
                    way: Way::Sent(at),
                    crossed: crossed.with(sent.crossed),
                    ..sent
                });
            }
            let in_push = self.pushes.iter().any(|push| push.volume.touched(at, 0.0));
            let down = velocity.z() <= 0.0;
            let grounded = self.blocked(held, at.with_z(at.z() - FINE));
            if launched && !in_push && down && (grounded || self.swimming(at)) {
                let landed = self.fall(held, self.on_lattice(held, at));
                return Some(Landing {
                    crossed: crossed.with(landed.crossed),
                    ..landed
                });
            }
        }
        None
    }
}
