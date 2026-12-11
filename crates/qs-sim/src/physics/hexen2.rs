// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_phys.c, SV_Physics, SV_CheckVelocity, SV_PushEntity, SV_PushRotate, SV_FlyExtras

//! Hexen II's server frame where it is not Quake's (H2-12): move chains, the velocity bound,
//! phased and swimming pushes, rotating pushers and the hover of a flying player.

use qc_builtins::hexen2_math::Axes;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use super::{MoveType, add, dot, is_nan, subtract};
use crate::builtins::{FL_ONGROUND, SimCall};
use crate::collision::{FL_MONSTER, MoveKind, Solid, Trace, test_entity_position};
use crate::settings::Setting;

/// `SOLID_PHASE`: "won't slow down when hitting entities flagged as FL_MONSTER" (H2-12.4).
pub(super) const H2_SOLID_PHASE: f32 = 5.0;
/// `FL_MOVECHAIN_ANGLE`: "when in a move chain, will update the angle" (H2-12.2).
const FL_MOVECHAIN_ANGLE: i32 = 32_768;
/// "chain a max of 10 objects" (H2-12.2).
const MAX_CHAIN: usize = 10;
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
/// `SOLID_BSP`, the pusher's solid put back after each push (H2-12.5).
const SOLID_BSP: f32 = 4.0;
/// No move: the first `testmove`, and try 3's (H2-12.5).
const STILL: [f32; 3] = [0.0; 3];
/// How far tries 9 and 12 move along the vector to the centre's z (H2-12.5).
const CENTRE_Z_SCALE: f32 = 3.0;
/// `YAW`, the index of the angle an entity a pusher turns is turned on (H2-12.5).
const YAW: usize = 1;

/// Where an entity was, and how it faced, before its physics, kept when it leads a move chain
/// (H2-12.2).
#[derive(Clone, Copy, Debug)]
pub(super) struct ChainStart {
    /// The first entity of its chain.
    chain: usize,
    origin: [f32; 3],
    angles: [f32; 3],
}

impl SimCall<'_, '_, '_> {
    /// The start of `ent`'s move chain, `None` when its `movechain` is the world (H2-12.2).
    pub(super) fn chain_start(&self, ent: usize) -> Option<ChainStart> {
        let chain = self.entity(ent, "movechain");
        (chain != 0).then(|| ChainStart {
            chain,
            origin: self.vector(ent, "origin"),
            angles: self.vector(ent, "angles"),
        })
    }

    /// `SV_Physics`' move chain after `ent`'s physics (H2-12.2): when it moved or turned, up
    /// to ten entities of its chain move by as much, turn with it when they are flagged
    /// `FL_MOVECHAIN_ANGLE`, and have `chainmoved` run when it moved.
    pub(super) fn move_chain(&mut self, ent: usize, start: ChainStart) -> Result<(), RunError> {
        let origin = self.vector(ent, "origin");
        let angles = self.vector(ent, "angles");
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-12.2: VectorCompare compares the floats"
        )]
        let origin_moved = origin != start.origin;
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-12.2: VectorCompare compares the floats"
        )]
        let turned = angles != start.angles;
        if !origin_moved && !turned {
            return Ok(());
        }
        let moved = subtract(origin, start.origin);
        let turn = subtract(angles, start.angles);
        let mut link = start.chain;
        for _ in 0..MAX_CHAIN {
            if self.is_free(link) {
                break;
            }
            let at = add(moved, self.vector(link, "origin"));
            self.set_vector(link, "origin", at);
            if self.flags(link) & FL_MOVECHAIN_ANGLE != 0 {
                let facing = add(turn, self.vector(link, "angles"));
                self.set_vector(link, "angles", facing);
            }
            let chainmoved = self.function(link, "chainmoved");
            if origin_moved && chainmoved != 0 {
                let (link_value, ent_value) = (self.value_of(link), self.value_of(ent));
                self.set_global("self", Slot::from_i32(link_value));
                self.set_global("other", Slot::from_i32(ent_value));
                self.run(chainmoved)?;
            }
            link = self.entity(link, "movechain");
            if link == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Hexen II's `SV_CheckVelocity` (H2-12.3): a NaN component of the velocity or the origin
    /// made 0, then a velocity longer than `sv_maxvelocity` scaled down to it.
    pub(super) fn check_velocity_hexen2(&mut self, ent: usize) {
        let velocity = self
            .vector(ent, "velocity")
            .map(|v| if is_nan(v) { 0.0 } else { v });
        let origin = self
            .vector(ent, "origin")
            .map(|v| if is_nan(v) { 0.0 } else { v });
        let max = self.setting(Setting::MaxVelocity);
        // `VectorLength`, the square root of the float dot product taken in double.
        let length = double_to_float(f64::from(dot(velocity, velocity)).sqrt());
        let velocity = if length > max {
            let scale = max / length;
            velocity.map(|v| v * scale)
        } else {
            velocity
        };
        self.set_vector(ent, "velocity", velocity);
        self.set_vector(ent, "origin", origin);
    }

    /// Hexen II's `SV_PushEntity` (H2-12.4): a bouncing missile is traced as a missile and a
    /// swimmer kept in water; a bouncer that starts in solid stays put; a phased entity passes
    /// through a monster or a walker, touching it on the way.
    pub(super) fn push_entity_hexen2(
        &mut self,
        ent: usize,
        push: [f32; 3],
    ) -> Result<Trace, RunError> {
        let origin = self.vector(ent, "origin");
        let end = add(origin, push);
        let movetype = self.movetype(ent);
        let solid = self.solid(ent);
        let kind = if matches!(movetype, MoveType::FlyMissile | MoveType::BounceMissile) {
            MoveKind::Missile
        } else if matches!(solid, Solid::Trigger | Solid::Not) {
            MoveKind::NoMonsters
        } else if movetype == MoveType::Swim {
            MoveKind::Water
        } else {
            MoveKind::Normal
        };
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        let mut trace = self.trace((origin, mins, maxs, end), kind, ent)?;
        if solid != Solid::Other(H2_SOLID_PHASE) {
            if movetype == MoveType::Bounce && (trace.allsolid || trace.startsolid) {
                trace.fraction = 0.0;
                return Ok(trace);
            }
            self.set_vector(ent, "origin", trace.endpos);
        } else {
            match trace.ent {
                Some(hit)
                    if self.flags(hit) & FL_MONSTER != 0
                        || self.movetype(hit) == MoveType::Walk =>
                {
                    let impact = trace.endpos;
                    trace = self.trace((origin, mins, maxs, end), MoveKind::Phase, ent)?;
                    self.set_vector(ent, "origin", impact);
                    self.impact(ent, hit)?;
                    self.set_vector(ent, "origin", trace.endpos);
                }
                Some(_) | None => self.set_vector(ent, "origin", trace.endpos),
            }
        }
        self.link(ent, true)?;
        if let Some(hit) = trace.ent {
            self.impact(ent, hit)?;
        }
        Ok(trace)
    }

    /// `SV_PushRotate` (H2-12.5): a pusher with an angular velocity turns as it moves, and
    /// each entity it carries or meets is pushed by the move and the turn about the pusher's
    /// origin, trying twelve other pushes before it blocks.
    pub(super) fn push_rotate(&mut self, pusher: usize, movetime: f32) -> Result<(), RunError> {
        let amove = self.vector(pusher, "avelocity").map(|v| v * movetime);
        let step = self.vector(pusher, "velocity").map(|v| v * movetime);
        let mins = add(self.vector(pusher, "absmin"), step);
        let maxs = add(self.vector(pusher, "absmax"), step);
        let back = Axes::of_angles(amove.map(|a| -a));
        let pushorig = self.vector(pusher, "origin");
        let pushorigangles = self.vector(pusher, "angles");
        self.set_vector(pusher, "origin", add(pushorig, step));
        self.set_vector(pusher, "angles", add(pushorigangles, amove));
        let ltime = self.float(pusher, "ltime");
        self.set_float(pusher, "ltime", ltime + movetime);
        self.link(pusher, false)?;
        let mut moved: Vec<(usize, [f32; 3])> = Vec::new();
        let mut check = 1;
        while check < self.context.machine_view().edicts().num_edicts() {
            let n = check;
            check = check.saturating_add(1);
            if self.is_free(n)
                || matches!(
                    self.movetype(n),
                    MoveType::Push | MoveType::None | MoveType::Follow | MoveType::Noclip
                )
            {
                continue;
            }
            let riding =
                self.flags(n) & FL_ONGROUND != 0 && self.entity(n, "groundentity") == pusher;
            if !riding {
                let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
                let apart = absmin.iter().zip(maxs).any(|(a, m)| *a >= m)
                    || absmax.iter().zip(mins).any(|(a, m)| *a <= m);
                if apart || !test_entity_position(self, n).map_err(|e| self.error(e))? {
                    continue;
                }
            }
            if self.movetype(n) != MoveType::Walk {
                let flags = self.flags(n) & !FL_ONGROUND;
                self.set_flags(n, flags);
            }
            let entorig = self.vector(n, "origin");
            moved.push((n, entorig));
            if self.rotate_entity(pusher, n, (step, amove), (&back, movetime))? {
                self.block_rotation(pusher, n, (entorig, pushorig, pushorigangles), movetime)?;
                for (m, from) in moved {
                    self.set_vector(m, "origin", from);
                    let mut angles = self.vector(m, "angles");
                    if let Some(yaw) = angles.get_mut(YAW) {
                        *yaw -= amove.get(YAW).copied().unwrap_or(0.0);
                    }
                    self.set_vector(m, "angles", angles);
                    self.link(m, false)?;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// One entity of `SV_PushRotate` (H2-12.5): the push that carries `n` with the move `step`
    /// and the turn `amove`, `back` the vectors of the turn undone; whether every try left it
    /// in solid. A corpse, or a point, that stays in solid does not block.
    fn rotate_entity(
        &mut self,
        pusher: usize,
        n: usize,
        (step, amove): ([f32; 3], [f32; 3]),
        (back, movetime): (&Axes, f32),
    ) -> Result<bool, RunError> {
        // "Use center of model, like in QUAKE!!!!", from the box before the push.
        let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
        let center = [0, 1, 2].map(|i| (at(absmin, i) + at(absmax, i)) / 2.0);
        // "put check in first move spot", then back.
        let first = add(self.vector(n, "origin"), step);
        self.set_vector(n, "origin", subtract(first, step));
        let mut org = subtract(center, self.vector(pusher, "origin"));
        let org2 = [
            dot(org, back.forward),
            -dot(org, back.right),
            dot(org, back.up),
        ];
        let move3 = add(step, subtract(org2, org));
        let [m0, m1, m2] = move3;
        let mut testmove = STILL;
        let mut blocked = false;
        for t in 0..ROTATE_TRIES {
            let take_back = !matches!(t, 0 | 4);
            if take_back {
                let origin = subtract(self.vector(n, "origin"), testmove);
                self.set_vector(n, "origin", origin);
            }
            let [o0, o1, o2] = org;
            testmove = match t {
                0 => move3,
                1 => [m0, m1, 0.0],
                2 => [0.0, 0.0, m2],
                TRY_NONE => STILL,
                // `x * -1` is `-x`, the sign flipped.
                4 => [-m0, -m1, m2],
                5 => [m0, m1, -m2],
                6 => [-m0, -m1, -m2],
                7 => move3.map(|m| m * 2.0),
                8 => {
                    org = org.map(|o| o * movetime);
                    org
                }
                9 => [0.0, 0.0, o2 * CENTRE_Z_SCALE],
                10 => [o0 * 2.0, o1 * 2.0, 0.0],
                11 => [o0 * -2.0, o1 * -2.0, o2],
                _ => [o0, o1, -(o2 * CENTRE_Z_SCALE)],
            };
            if t != TRY_NONE {
                // "THIS IS VERY BAD BAD HACK..."
                self.set_float(pusher, "solid", 0.0);
                self.push_entity(n, move3)?;
                let mut angles = self.vector(n, "angles");
                if let Some(yaw) = angles.get_mut(YAW) {
                    *yaw += at(amove, YAW);
                }
                self.set_vector(n, "angles", angles);
                self.set_float(pusher, "solid", SOLID_BSP);
            }
            blocked = test_entity_position(self, n).map_err(|e| self.error(e))?;
            if !blocked {
                break;
            }
        }
        if !blocked {
            return Ok(false);
        }
        let (mins, maxs) = (self.vector(n, "mins"), self.vector(n, "maxs"));
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-12.5: id compares mins[0] == maxs[0] as floats"
        )]
        let point = at(mins, 0) == at(maxs, 0);
        if point {
            return Ok(false);
        }
        if matches!(self.solid(n), Solid::Not | Solid::Trigger) {
            // "corpse"
            let flat = [0.0, 0.0, at(mins, 2)];
            self.set_vector(n, "mins", flat);
            self.set_vector(n, "maxs", flat);
            return Ok(false);
        }
        Ok(true)
    }

    /// `SV_PushRotate`'s failed move (H2-12.5): `n` goes back to `entorig`, the pusher to where
    /// and how it was and its time back, and its `blocked` runs.
    fn block_rotation(
        &mut self,
        pusher: usize,
        n: usize,
        (entorig, pushorig, pushorigangles): ([f32; 3], [f32; 3], [f32; 3]),
        movetime: f32,
    ) -> Result<(), RunError> {
        self.set_vector(n, "origin", entorig);
        self.link(n, true)?;
        self.set_vector(pusher, "origin", pushorig);
        self.set_vector(pusher, "angles", pushorigangles);
        self.link(pusher, false)?;
        let ltime = self.float(pusher, "ltime");
        self.set_float(pusher, "ltime", ltime - movetime);
        let blocked = self.function(pusher, "blocked");
        if blocked != 0 {
            let (p, o) = (self.value_of(pusher), self.value_of(n));
            self.set_global("self", Slot::from_i32(p));
            self.set_global("other", Slot::from_i32(o));
            self.run(blocked)?;
        }
        Ok(())
    }

    /// `SV_FlyExtras` (H2-12.6): a flying or swimming player is on the ground, hovers up and
    /// down while slow, and otherwise slows by a tenth of `sv_player`'s vertical speed.
    pub(crate) fn fly_extras(&mut self, ent: usize, sv_player: usize) {
        let flags = self.flags(ent) | FL_ONGROUND;
        self.set_flags(ent, flags);
        let [x, y, mut z] = self.vector(ent, "velocity");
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
            let player = at(self.vector(sv_player, "velocity"), 2);
            z = double_to_float(f64::from(z) - f64::from(player) * HOVER_FRICTION);
        }
        self.set_vector(ent, "velocity", [x, y, z]);
    }
}

/// `v[i]`.
fn at(v: [f32; 3], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(0.0)
}
