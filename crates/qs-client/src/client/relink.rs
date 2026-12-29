// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_main.c, CL_LerpPoint, CL_RelinkEntities
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_RelinkEntities

//! `CL_RelinkEntities`: each frame, where every entity stands between two messages, and the lights
//! and trails its effects give (CLIENT-5).

use crate::view::{AXES, FULL_TURN, HALF_TURN};
use qc_builtins::math::anglemod;
use qc_vm::convert::int_to_float;
use qs_sim::angle_vectors;
use qs_units::{Axis, Vec3};

use crate::client::demo::DemoPace;
use crate::client::game_state::GameState;
use crate::client::hexen2::{H2_EF_NODRAW, H2_ROTATE_PHASE, H2_ROTATE_SPEED};
use crate::client::{Client, ModelIndex};
use crate::entity::Entity;
use crate::models::{ModelKind, Random, flags};
use crate::particles::{Trail, TrailSpacing};
use crate::scene::{EntitySlot, PoseBlend, SceneEntity, WHITE_LIGHT};

/// `CL_LerpPoint`'s dropped-packet gap (CLIENT-5.2).
pub const CLIENT_LERP_MAX_GAP: f32 = 0.1;
/// A move larger than this is a teleport (CLIENT-5.4).
pub const CLIENT_TELEPORT_DISTANCE: f32 = 100.0;

/// `bobjrotate`'s degrees per second (CLIENT-5.3).
pub const CLIENT_ROTATE_SPEED: f32 = 100.0;
/// `if (frac < -0.01)`: how far before the last message the time may fall before it is moved.
const LERP_BEHIND: f32 = -0.01;

/// `if (frac > 1.01)`: how far past the latest message the time may run.
const LERP_AHEAD: f32 = 1.01;
/// `dl->radius = 200 + (rand()&31)`: a muzzle flash's base radius.
pub(super) const FLASH_RADIUS: f32 = 200.0;

/// `dl->radius = 200 + (rand()&31)`: a dim light's base radius.
pub(super) const DIM_RADIUS: f32 = 200.0;
/// `dl->origin[2] += 16`: how far up a bright light is.
pub(super) const BRIGHT_UP: f32 = 16.0;

/// `rand()&31`: what a light's radius may add.
pub(super) const LIGHT_JITTER: i32 = 31;
/// `VectorMA (dl->origin, 18, fv, dl->origin)`: how far ahead a muzzle flash is.
pub(super) const FLASH_AHEAD: f32 = 18.0;

/// `dl->origin[2] += 16`: how far up a muzzle flash is.
pub(super) const FLASH_UP: f32 = 16.0;
/// `dl->minlight = 32`.
pub(super) const FLASH_MINLIGHT: f32 = 32.0;

/// `dl->die = cl.time + 0.1`: how long a muzzle flash lasts.
pub(super) const FLASH_TIME: f32 = 0.1;
/// `dl->radius = 400 + (rand()&31)`: a bright light's base radius.
pub(super) const BRIGHT_RADIUS: f32 = 400.0;

/// `dl->die = cl.time + 0.001`: a light that lasts one frame.
const ONE_FRAME: f32 = 0.001;
/// `dl->radius = 200; dl->die = cl.time + 0.01;`: a rocket's light.
const ROCKET_LIGHT_RADIUS: f32 = 200.0;

/// See [`ROCKET_LIGHT_RADIUS`].
const ROCKET_LIGHT_TIME: f32 = 0.01;
const EF_BRIGHTFIELD: i32 = 1;
pub(super) const EF_MUZZLEFLASH: i32 = 2;
pub(super) const EF_BRIGHTLIGHT: i32 = 4;
pub(super) const EF_DIMLIGHT: i32 = 8;
/// The 2021 rerelease's quad damage and pentagram lights, QuakeSpasm's `EF_QEX_QUADLIGHT` and
/// `EF_QEX_PENTALIGHT` (`Quake/gl_model.h`), and their colours (CLIENT-5.8).
const EF_QEX_QUADLIGHT: i32 = 16;
const EF_QEX_PENTALIGHT: i32 = 32;

const QUAD_COLOR: [f32; 3] = [0.25, 0.25, 1.0];

const PENTA_COLOR: [f32; 3] = [1.0, 0.25, 0.25];

impl Client {
    /// `CL_LerpPoint` (CLIENT-5.2): the client interpolates even with a local server, a
    /// deliberate divergence.
    fn lerp_point(&mut self) -> f32 {
        // QW-14.16: QuakeWorld's client draws each entity where its latest packet put it, "no
        // interpolation right now", and its clock (QW-14.14) is the host's, `cl.time = realtime - cls.latency -
        // cl_pushlatency.value*0.001; if (cl.time > realtime) cl.time = realtime;` with
        // `pushlatency` -999, never held to the messages' times.
        if match &self.state {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            return 1.0;
        }
        let mut f = self.clock.messages[0] - self.clock.messages[1];
        // CLIENT-10.7: "`if (!f || cls.timedemo || sv.active)`", but for the local server.
        let timedemo = self
            .playback
            .is_some_and(|playback| playback.pace == DemoPace::EveryFrame);
        if f == 0.0 || timedemo {
            self.clock.time = self.clock.messages[0];
            return 1.0;
        }
        if f > CLIENT_LERP_MAX_GAP {
            self.clock.messages[1] = self.clock.messages[0] - CLIENT_LERP_MAX_GAP;
            f = CLIENT_LERP_MAX_GAP;
        }
        let mut frac = (self.clock.time - self.clock.messages[1]) / f;
        if frac < 0.0 {
            if frac < LERP_BEHIND {
                self.clock.time = self.clock.messages[1];
            }
            frac = 0.0;
        } else if frac > 1.0 {
            if frac > LERP_AHEAD {
                self.clock.time = self.clock.messages[0];
            }
            frac = 1.0;
        }
        frac
    }

    /// `CL_RelinkEntities` (CLIENT-5.3 to CLIENT-5.6), with the move and animation lerps of
    /// CLIENT-7, and Hexen II's (H2-20).
    pub(super) fn relink_entities(&mut self, rand: &mut dyn Random) {
        let frac = self.lerp_point();
        self.drawn.entities.clear();
        let [m0, m1] = self.player.mvelocity;
        self.player.velocity = m1.scaled_add(frac, m0 - m1);
        // CLIENT-10.7: a playing demo's view turns between its last two messages' angles,
        // the short way round.
        if let Some(playback) = self.playback {
            let [latest, before] = playback.mviewangles;
            for (angle, (m0, m1)) in self
                .player
                .viewangles
                .iter_mut()
                .zip(latest.iter().zip(before))
            {
                let mut d = m0 - m1;
                if d > HALF_TURN {
                    d -= FULL_TURN;
                } else if d < -HALF_TURN {
                    d += FULL_TURN;
                }
                *angle = m1 + frac * d;
            }
        }
        let bobjrotate = anglemod(CLIENT_ROTATE_SPEED * self.clock.time);
        let time = self.clock.time;
        let viewentity = self.level.viewentity;
        let mtime0 = self.clock.messages[0];
        for i in 1..self.entities.len() {
            // H2-20.1: a Hexen II entity the frames have, `BE_ON`, stays when the latest
            // message leaves it out.
            let kept = match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .is_some_and(|h2| h2.kept(i));
            let Some(ent) = self.entities.get_mut(i) else {
                break;
            };
            if !ent.has_model() {
                continue;
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec CLIENT-5.4: a slot not in the latest message, by its exact time, loses its model"
            )]
            let missing = ent.msgtime != mtime0;
            if missing && !kept {
                ent.model = 0;
                ent.lerpflags.reset_move = true;
                ent.lerpflags.reset_anim = true;
                continue;
            }
            let oldorg = ent.origin;
            if ent.forcelink || missing {
                ent.origin = ent.msg_origins[0];
                ent.angles = ent.msg_angles[0];
            } else {
                let mut f = frac;
                let delta = ent.msg_origins[0] - ent.msg_origins[1];
                if Axis::ALL.into_iter().any(|axis| {
                    delta[axis] > CLIENT_TELEPORT_DISTANCE
                        || delta[axis] < -CLIENT_TELEPORT_DISTANCE
                }) {
                    f = 1.0;
                }
                // CLIENT-7.2: a stepping entity under r_lerpmove is moved by its own lerp.
                if ent.lerpflags.movestep && self.settings.lerp.moves {
                    f = 1.0;
                }
                #[expect(
                    clippy::float_cmp,
                    reason = "spec CLIENT-7.2: a teleport, f exactly 1 from a large delta, resets the move lerp"
                )]
                if f == 1.0
                    && Axis::ALL
                        .into_iter()
                        .any(|axis| delta[axis].abs() > CLIENT_TELEPORT_DISTANCE)
                {
                    ent.lerpflags.reset_move = true;
                }
                ent.origin = ent.msg_origins[1].scaled_add(f, delta);
                for j in 0..AXES {
                    let (Some(a), Some(new), Some(old)) = (
                        ent.angles.get_mut(j),
                        ent.msg_angles[0].get(j),
                        ent.msg_angles[1].get(j),
                    ) else {
                        break;
                    };
                    let mut d = new - old;
                    if d > HALF_TURN {
                        d -= FULL_TURN;
                    } else if d < -HALF_TURN {
                        d += FULL_TURN;
                    }
                    *a = old + f * d;
                }
            }
            let model = self.level.models.get(ent.model).and_then(Option::as_ref);
            let model_flags = model.map_or(0, |m| m.flags);
            if model_flags & flags::ROTATE != 0 {
                ent.angles[1] = match self.state {
                    // H2-20.5: `R_RotateForEntity2`'s yaw, which starts from the origin.
                    GameState::Hexen2(_) => anglemod(
                        (ent.origin.x() + ent.origin.y()) * H2_ROTATE_PHASE
                            + H2_ROTATE_SPEED * time,
                    ),
                    GameState::Quake | GameState::QuakeWorld(_) => bobjrotate,
                };
            }
            ent.forcelink = false;
            let effects = ent.effects;
            let moved = (oldorg, ent.origin);
            if match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            } {
                self.relink_effects_hexen2(rand, i, moved, model_flags);
            } else {
                self.relink_effects(rand, i, moved, model_flags);
            }
            if i == viewentity {
                continue;
            }
            // H2-20.5: "`if (ent->effects & EF_NODRAW) continue;`".
            if match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            } && effects & H2_EF_NODRAW != 0
            {
                continue;
            }
            if self.drawn.entities.len() < self.limits.visedicts {
                let scene = self.scene_entity(i);
                self.drawn.entities.push(scene);
            }
        }
    }

    /// `CL_RelinkEntities`' effects of slot `i`, which `moved` from its old origin to its
    /// new one, and its model's trail by `model_flags` (CLIENT-5.5 to CLIENT-5.8).
    fn relink_effects(
        &mut self,
        rand: &mut dyn Random,
        i: usize,
        (oldorg, origin): (Vec3, Vec3),
        model_flags: i32,
    ) {
        let time = self.clock.time;
        let Some(&Entity {
            angles, effects, ..
        }) = self.entities.get(i)
        else {
            return;
        };
        let n = i32::try_from(i).unwrap_or(0);
        if effects & EF_BRIGHTFIELD != 0 {
            self.particles.entity_field(rand, time, origin);
        }
        if effects & EF_MUZZLEFLASH != 0 {
            let (forward, _, _) = angle_vectors(angles);
            let radius = FLASH_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            let dl = self.lights.alloc(n, self.clock.time);
            let mut at = origin;
            at[Axis::Z] += FLASH_UP;
            dl.origin = at.scaled_add(FLASH_AHEAD, forward);
            dl.radius = radius;
            dl.minlight = FLASH_MINLIGHT;
            dl.die = time + FLASH_TIME;
            if let Some(ent) = self.entities.get_mut(i) {
                ent.lerpflags.reset_anim = true;
                ent.lerpflags.reset_anim2 = true;
            }
            if i == self.level.viewentity {
                self.drawn.weapon.lerpflags.reset_anim = true;
                self.drawn.weapon.lerpflags.reset_anim2 = true;
            }
        }
        if effects & EF_BRIGHTLIGHT != 0 {
            let radius = BRIGHT_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            let dl = self.lights.alloc(n, self.clock.time);
            dl.origin = origin;
            dl.origin[Axis::Z] += BRIGHT_UP;
            dl.radius = radius;
            dl.die = time + ONE_FRAME;
        }
        // CLIENT-5.8: the rerelease's two coloured lights are dim lights.
        for (effect, color) in [
            (EF_DIMLIGHT, WHITE_LIGHT),
            (EF_QEX_QUADLIGHT, QUAD_COLOR),
            (EF_QEX_PENTALIGHT, PENTA_COLOR),
        ] {
            if effects & effect != 0 {
                let radius = DIM_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
                let dl = self.lights.alloc(n, self.clock.time);
                dl.origin = origin;
                dl.radius = radius;
                dl.die = time + ONE_FRAME;
                dl.color = color;
            }
        }
        // The first of the model's trail flags, in `CL_RelinkEntities`' order; a
        // QuakeWorld client left its trails in `CL_LinkPacketEntities` (QW-14.16).
        let trail = [
            (flags::GIB, Trail::Blood),
            (flags::ZOMGIB, Trail::SlightBlood),
            (flags::TRACER, Trail::Tracer),
            (flags::TRACER2, Trail::Tracer2),
            (flags::ROCKET, Trail::Rocket),
            (flags::GRENADE, Trail::Smoke),
            (flags::TRACER3, Trail::Voor),
        ]
        .into_iter()
        .filter(|_| match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        })
        .find(|&(flag, _)| model_flags & flag != 0);
        if let Some((_, trail)) = trail {
            self.particles
                .rocket_trail(rand, time, (oldorg, origin), trail, TrailSpacing::Normal);
            if trail == Trail::Rocket {
                let dl = self.lights.alloc(n, self.clock.time);
                dl.origin = origin;
                dl.radius = ROCKET_LIGHT_RADIUS;
                dl.die = time + ROCKET_LIGHT_TIME;
            }
        }
    }

    /// Entity slot `i` as the renderer draws it, with its lerps set up (CLIENT-7.3,
    /// CLIENT-7.4).
    fn scene_entity(&mut self, i: usize) -> SceneEntity {
        let time = self.clock.time;
        let lerp = self.settings.lerp;
        let info = self
            .entities
            .get(i)
            .and_then(|e| self.level.models.get(e.model))
            .and_then(Option::as_ref)
            .cloned();
        let Some(ent) = self.entities.get_mut(i) else {
            return SceneEntity::default();
        };
        let (origin, angles) = ent.setup_transform(time, lerp);
        let poses = info
            .as_ref()
            .filter(|m| matches!(m.kind, ModelKind::Alias { .. }))
            .map(|m| ent.setup_alias_frame(m, time, lerp));
        SceneEntity {
            entity: EntitySlot::new(i),
            model: ModelIndex::new(ent.model),
            origin,
            angles,
            frame: ent.frame,
            colormap: ent.colormap,
            skin: ent.skin,
            syncbase: ent.syncbase,
            poses,
            alpha: ent.alpha,
            scale: ent.scale,
            looks: match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .and_then(|h| h.entity(i))
            .map(|h| h.looks.draw()),
        }
    }

    /// The weapon's poses (CLIENT-7.3), after `cl.viewent`'s model and frame are set.
    pub(super) fn alias_poses_for_weapon(&mut self) -> Option<PoseBlend> {
        let info = self
            .level
            .models
            .get(self.drawn.weapon.model)?
            .as_ref()?
            .clone();
        matches!(info.kind, ModelKind::Alias { .. }).then(|| {
            self.drawn
                .weapon
                .setup_alias_frame(&info, self.clock.time, self.settings.lerp)
        })
    }
}
