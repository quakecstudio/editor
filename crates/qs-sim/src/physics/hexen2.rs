// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_phys.c, SV_Physics, SV_PushRotate, SV_FlyExtras

//! What only Hexen II's server frame has (H2-12): move chains, how a pusher that turns carries an
//! entity, and the hover of a flying player.

use qc_builtins::hexen2_math::Axes;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;
use qs_units::{Axis, Vec3};

use super::pusher::PushMove;
use super::rules::Chain;
use crate::server::{FL_ONGROUND, ServerCall};

/// `FL_MOVECHAIN_ANGLE`: "when in a move chain, will update the angle" (H2-12.2).
const FL_MOVECHAIN_ANGLE: i32 = 32_768;
/// "chain a max of 10 objects" (H2-12.2).
const MAX_CHAIN: usize = 10;
/// FTE's most (FTEBI-21.28).
const FTE_MAX_CHAIN: usize = 16;
/// The tries `SV_PushRotate` makes to move an entity out of the pusher (H2-12.5).
const ROTATE_TRIES: usize = 13;
/// `t != 3`: the try that does not push (H2-12.5).
const TRY_NONE: usize = 3;
/// `hoverinc` (H2-12.6).
const HOVER_INC: f32 = 0.4;
/// The vertical speed within which a flying player hovers (H2-12.6).
const HOVER_BAND: f32 = 6.0;
/// The share of the player's vertical speed taken off once the key is released (H2-12.6).
const HOVER_FRICTION: f64 = 0.1;
/// No move: the first `testmove`, and try 3's (H2-12.5).
const STILL: Vec3 = Vec3::ZERO;
/// How far tries 9 and 12 move along the vector to the centre's z (H2-12.5).
const CENTRE_Z_SCALE: f32 = 3.0;
/// `YAW`, the index of the angle an entity a pusher turns is turned on (H2-12.5).
const YAW: usize = 1;

/// Where an entity was, and how it faced, before its physics, kept when it leads a move chain
/// (H2-12.2).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChainStart {
    /// The first entity of its chain.
    chain: usize,
    origin: Vec3,
    angles: [f32; 3],
}

/// The turn of a pusher with an angular velocity in one frame (H2-12.5).
pub(super) struct Turn {
    /// `amove`, how far it turns on each angle.
    amove: [f32; 3],
    /// The vectors of the turn undone.
    back: Axes,
}

impl Turn {
    /// The turn that `avelocity` makes in `movetime`; `None` when it is 0 on every angle.
    pub(super) fn new(avelocity: [f32; 3], movetime: f32) -> Option<Self> {
        avelocity.iter().any(|&v| v != 0.0).then(|| {
            let amove = avelocity.map(|v| v * movetime);
            Self {
                amove,
                back: Axes::of_angles(amove.map(|a| -a)),
            }
        })
    }

    /// `angles` with the whole turn, as the pusher's are.
    pub(super) fn applied_to(&self, angles: [f32; 3]) -> [f32; 3] {
        (Vec3::from(angles) + Vec3::from(self.amove)).get()
    }

    /// How far the turn is on yaw, the one angle that an entity it carries is turned on.
    fn yaw(&self) -> f32 {
        self.amove.get(YAW).copied().unwrap_or(0.0)
    }

    /// `angles` with the turn's yaw taken off again.
    pub(super) fn yaw_undone(&self, mut angles: [f32; 3]) -> [f32; 3] {
        if let Some(yaw) = angles.get_mut(YAW) {
            *yaw -= self.yaw();
        }
        angles
    }
}

impl ServerCall<'_, '_, '_> {
    /// The start of `ent`'s move chain, `None` when its `movechain` is the world (H2-12.2) and in
    /// an engine with no chains.
    pub(crate) fn chain_start(&self, ent: usize) -> Option<ChainStart> {
        let chain = self.chained(ent)?;
        (chain != 0).then(|| ChainStart {
            chain,
            origin: self.vector(ent, "origin"),
            angles: self.angles(ent, "angles"),
        })
    }

    /// The entity that `ent`'s `movechain` names, `None` in an engine with no chains. Quake's
    /// programs add the field themselves for FTE.
    fn chained(&self, ent: usize) -> Option<usize> {
        match self.server.rules.chain {
            Chain::None => None,
            Chain::Moves => Some(self.entity(ent, "movechain")),
            Chain::MovesAndLinks => Some(self.edict_of(self.progs_raw(ent, "movechain"))),
        }
    }

    /// `SV_Physics`' move chain after `ent`'s physics (H2-12.2, FTEBI-21.28): when it moved or
    /// turned, the entities of its chain move by as much, turn with it when they are flagged
    /// `FL_MOVECHAIN_ANGLE`, and have `chainmoved` run when it moved.
    pub(crate) fn move_chain(&mut self, ent: usize, start: ChainStart) -> Result<(), RunError> {
        let rule = self.server.rules.chain;
        let origin = self.vector(ent, "origin");
        let angles = self.angles(ent, "angles");
        // VectorCompare: the floats compared exactly (H2-12.2).
        let origin_moved = origin != start.origin;
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-12.2: VectorCompare compares the floats"
        )]
        let turned = angles != start.angles;
        if !origin_moved && !turned {
            return Ok(());
        }
        let moved = origin - start.origin;
        let turn = Vec3::from(angles) - Vec3::from(start.angles);
        let most = match rule {
            Chain::None | Chain::Moves => MAX_CHAIN,
            Chain::MovesAndLinks => FTE_MAX_CHAIN,
        };
        let mut link = start.chain;
        for _ in 0..most {
            if self.is_free(link) {
                break;
            }
            let at = moved + self.vector(link, "origin");
            self.set_vector(link, "origin", at);
            if self.flags(link) & FL_MOVECHAIN_ANGLE != 0 {
                let facing = (turn + Vec3::from(self.angles(link, "angles"))).get();
                self.set_angles(link, "angles", facing);
            }
            let chainmoved = match rule {
                Chain::None | Chain::Moves => self.function(link, "chainmoved"),
                Chain::MovesAndLinks => {
                    if origin_moved {
                        self.link(link)?;
                    }
                    self.progs_raw(link, "chainmoved")
                }
            };
            if origin_moved && chainmoved != 0 {
                let (link_value, ent_value) = (self.value_of(link), self.value_of(ent));
                self.set_global("self", Slot::from_i32(link_value));
                self.set_global("other", Slot::from_i32(ent_value));
                self.run(chainmoved)?;
            }
            link = self.chained(link).unwrap_or(0);
            if link == 0 {
                break;
            }
        }
        Ok(())
    }

    /// One entity of `SV_PushRotate` (H2-12.5): carries `n` with the pusher's move and the turn
    /// about the pusher's origin, trying twelve other pushes; whether every try left it in solid.
    pub(super) fn rotate_entity(
        &mut self,
        pusher: usize,
        n: usize,
        push: &PushMove,
        turn: &Turn,
    ) -> Result<bool, RunError> {
        let (step, movetime, back) = (push.step, push.movetime, &turn.back);
        // "Use center of model, like in QUAKE!!!!", from the box before the push.
        let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
        let center = (absmin + absmax).map(|c| c / 2.0);
        // "put check in first move spot", then back.
        let first = self.vector(n, "origin") + step;
        self.set_vector(n, "origin", first - step);
        let mut org = center - self.vector(pusher, "origin");
        let org2 = Vec3::new(
            org.dot(Vec3::from(back.forward)),
            -org.dot(Vec3::from(back.right)),
            org.dot(Vec3::from(back.up)),
        );
        let move3 = step + (org2 - org);
        let [m0, m1, m2] = move3.get();
        let mut testmove = STILL;
        let mut blocked = false;
        for t in 0..ROTATE_TRIES {
            let take_back = !matches!(t, 0 | 4);
            if take_back {
                let origin = self.vector(n, "origin") - testmove;
                self.set_vector(n, "origin", origin);
            }
            let [o0, o1, o2] = org.get();
            testmove = match t {
                0 => move3,
                1 => Vec3::new(m0, m1, 0.0),
                2 => Vec3::new(0.0, 0.0, m2),
                TRY_NONE => STILL,
                // `x * -1` is `-x`, the sign flipped.
                4 => Vec3::new(-m0, -m1, m2),
                5 => Vec3::new(m0, m1, -m2),
                6 => -move3,
                7 => move3 * 2.0,
                8 => {
                    org = org * movetime;
                    org
                }
                9 => Vec3::new(0.0, 0.0, o2 * CENTRE_Z_SCALE),
                10 => Vec3::new(o0 * 2.0, o1 * 2.0, 0.0),
                11 => Vec3::new(o0 * -2.0, o1 * -2.0, o2),
                _ => Vec3::new(o0, o1, -(o2 * CENTRE_Z_SCALE)),
            };
            if t != TRY_NONE {
                // "THIS IS VERY BAD BAD HACK..."
                let solid = self.solid_after_push(pusher);
                self.set_float(pusher, "solid", 0.0);
                self.push_entity(n, move3)?;
                let mut angles = self.angles(n, "angles");
                if let Some(yaw) = angles.get_mut(YAW) {
                    *yaw += turn.yaw();
                }
                self.set_angles(n, "angles", angles);
                self.set_float(pusher, "solid", solid);
            }
            blocked = self.stuck(n)?;
            if !blocked {
                break;
            }
        }
        Ok(blocked)
    }

    /// `SV_FlyExtras` (H2-12.6): a flying or swimming player is on the ground, hovers up and
    /// down while slow, and otherwise slows by a tenth of `sv_player`'s vertical speed.
    pub(crate) fn fly_extras(&mut self, ent: usize, sv_player: usize) {
        let flags = self.flags(ent) | FL_ONGROUND;
        self.set_flags(ent, flags);
        let mut velocity = self.vector(ent, "velocity");
        let mut z = velocity.z();
        if (-HOVER_BAND..=HOVER_BAND).contains(&z) {
            z += self.float(ent, "hoverz");
            let hoverz = if z >= HOVER_BAND {
                Some(-HOVER_INC)
            } else if z <= -HOVER_BAND {
                Some(HOVER_INC)
            } else {
                None
            };
            if let Some(hoverz) = hoverz {
                self.set_float(ent, "hoverz", hoverz);
                z += hoverz;
            }
        } else {
            let player = self.vector(sv_player, "velocity").z();
            z = double_to_float(f64::from(z) - f64::from(player) * HOVER_FRICTION);
        }
        velocity[Axis::Z] = z;
        self.set_vector(ent, "velocity", velocity);
    }
}
