// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_point_tempentity, SV_beam_tempentity, SV_Effect, PF_particle, PF_te_blooddp, PF_particle2, PF_particle3, PF_particle4, PF_h2particleexplosion, PF_h2rain_go, PF_h2updatesoundpos, PF_h2whiteflash, PF_sv_trailparticles, PF_sv_pointparticles, PF_te_gunshot, PF_te_gunshotquad, PF_te_spike, PF_te_spikequad, PF_te_lightningblood, PF_te_bloodqw, PF_te_superspike, PF_te_superspikequad, PF_te_explosion, PF_te_explosionquad, PF_te_tarexplosion, PF_te_wizspike, PF_te_knightspike, PF_te_lavasplash, PF_te_teleport, PF_te_explosion2, PF_te_flamejet, PF_te_lightning1, PF_te_lightning2, PF_te_lightning3, PF_te_beam, PF_te_muzzleflash, PF_te_spark, PF_te_smallflash, PF_te_customflash, PF_te_particlecube, PF_te_explosionrgb, PF_te_particlerain, PF_te_particlesnow, PF_te_bloodshower, PF_effect, PF_te_plasmaburn

//! The effects that a program shows with one call of a builtin (FTEBI-27).

use qc_builtins::fte::Function;
use qc_progs::Game;
use qc_types::EntityRef;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::map::MapCall;
use super::sending::{Audience, Delivery, Ears, Reach, SVC_TEMP_ENTITY_SIZED};
use crate::HALF;
use crate::builtins::{PARM3, PARM4, PARM5, PARM6};
use crate::messages::Message;
use crate::protocol::{SVC_PARTICLE, SVC_STUFFTEXT, SVC_TEMP_ENTITY, quakeworld};
use crate::server::ServerCall;

/// `TE_*`: what a temporary entity is.
const SPIKE: i32 = 0;
const SUPER_SPIKE: i32 = 1;
const GUNSHOT: i32 = 2;
const EXPLOSION: i32 = 3;
const TAR_EXPLOSION: i32 = 4;
const LIGHTNING1: i32 = 5;
const LIGHTNING2: i32 = 6;
const WIZARD_SPIKE: i32 = 7;
const KNIGHT_SPIKE: i32 = 8;
const LIGHTNING3: i32 = 9;
const LAVA_SPLASH: i32 = 10;
const TELEPORT: i32 = 11;
/// `TEQW_*` and `TENQ_*`: the ones whose number is not the same in Quake and in QuakeWorld.
const QUAKEWORLD_BLOOD: i32 = 12;
const QUAKE_EXPLOSION2: i32 = 12;
const QUAKEWORLD_LIGHTNING_BLOOD: i32 = 13;
const QUAKE_BEAM: i32 = 13;
const QUAKEWORLD_BEAM: i32 = 18;
const QUAKEWORLD_EXPLOSION2: i32 = 19;
/// The other game's gunshot: the one with a count in Quake, and with none in QuakeWorld.
const OTHER_GUNSHOT: i32 = 21;
/// `TEDP_*`: DarkPlaces' own.
const SPARK: i32 = 51;
const BLOOD_SHOWER: i32 = 52;
const EXPLOSION_RGB: i32 = 53;
const PARTICLE_CUBE: i32 = 54;
const PARTICLE_RAIN: i32 = 55;
const PARTICLE_SNOW: i32 = 56;
const GUNSHOT_QUAD: i32 = 57;
const SPIKE_QUAD: i32 = 58;
const SUPER_SPIKE_QUAD: i32 = 59;
const EXPLOSION_QUAD: i32 = 70;
const SMALL_FLASH: i32 = 72;
const CUSTOM_FLASH: i32 = 73;
const FLAME_JET: i32 = 74;
const PLASMA_BURN: i32 = 75;

/// `svcfte_*`.
pub(super) const SVC_PARTICLE2: i32 = 63;
pub(super) const SVC_PARTICLE3: i32 = 64;
pub(super) const SVC_PARTICLE4: i32 = 65;
pub(super) const SVC_EFFECT: i32 = 74;
pub(super) const SVC_EFFECT2: i32 = 75;
pub(super) const SVC_TRAIL_PARTICLES: i32 = 80;
pub(super) const SVC_POINT_PARTICLES: i32 = 81;
pub(super) const SVC_POINT_PARTICLES1: i32 = 82;

/// The palette's blood, and what a lightning bolt draws.
const BLOOD_COLOR: i32 = 73;
const LIGHTNING_BLOOD_COLOR: i32 = 225;
/// The particles of one drop of QuakeWorld's blood, and the most of them: 255 is an explosion.
const DROP: i32 = 20;
const MOST_DROPS: i32 = 254;
/// Fewer particles than this are one drop.
const FEW_PARTICLES: i32 = 10;
/// A direction in a particle's message is in sixteenths.
const DIRECTION_SCALE: f32 = 16.0;
/// `particle4`'s effect that explodes.
const EXPLODES: i32 = 255;
/// `EF_MUZZLEFLASH`.
const MUZZLE_FLASH: i32 = 2;
/// That a sized temporary entity is in Quake's form.
pub(super) const QUAKE_FORM: i32 = 0x8000;

const BYTE: f32 = 255.0;
const MOST: i32 = 65535;
const PARTS: f32 = 256.0;
const RADIUS_STEP: f32 = 8.0;
/// How fast rain that has no speed of its own falls.
const RAIN_SPEED: f32 = 256.0;
const RAIN_SPREAD: f32 = 700.0;

/// `frandom`: what a draw is cut to.
const DRAW_MASK: u32 = 0x7fff;

/// A number as the low byte that a message holds of it, first kept to what a byte holds.
fn byte(value: f32) -> i32 {
    float_to_int(value.clamp(0.0, BYTE))
}

/// What `TEQW_QWBLOOD` counts for a number of particles.
fn drops(count: i32) -> i32 {
    count.saturating_add(FEW_PARTICLES).wrapping_div(DROP)
}

impl ServerCall<'_, '_, '_> {
    /// `message` to the clients that `reach` is, which may be lost.
    pub(super) fn show(&mut self, reach: Reach, message: &[u8]) -> Result<(), RunError> {
        let audience = Audience {
            reach,
            delivery: Delivery::Datagram,
            dimensions: self.sent_dimensions(),
        };
        self.send_to(audience, message)
    }

    /// A temporary entity of kind `kind`, whose other parts `write` writes (FTEBI-27.1).
    fn tent(&self, kind: i32, write: impl Fn(&mut Message)) -> Vec<u8> {
        let body = self.message_of(|message| {
            message.write_byte(kind);
            write(message);
        });
        self.message_of(|message| {
            match self.game() {
                Game::Quake | Game::QuakeWorld => message.write_byte(SVC_TEMP_ENTITY),
                Game::Hexen2 => {
                    message.write_byte(i32::from(SVC_TEMP_ENTITY_SIZED));
                    message.write_short(i32::try_from(body.len()).unwrap_or(0) | QUAKE_FORM);
                }
            }
            message.write_bytes(&body);
        })
    }

    /// `quake` in a program of Quake's or Hexen II's, `quakeworld` in one of QuakeWorld's.
    fn by_form<T>(&self, quake: T, quakeworld: T) -> T {
        match self.game() {
            Game::Quake | Game::Hexen2 => quake,
            Game::QuakeWorld => quakeworld,
        }
    }

    /// `svc_particle`.
    fn particles(&self, place: Vec3, direction: Vec3, count: i32, color: i32) -> Vec<u8> {
        self.message_of(|message| {
            message.write_byte(SVC_PARTICLE);
            message.write_place(place);
            for part in direction.get() {
                let part = float_to_int(part * DIRECTION_SCALE);
                message.write_byte(part.clamp(i32::from(i8::MIN), i32::from(i8::MAX)));
            }
            message.write_byte(count);
            message.write_byte(color);
        })
    }

    /// A temporary entity that is no more than a place, `SV_point_tempentity`.
    fn show_point(&mut self, kind: i32, place: Vec3) -> Result<(), RunError> {
        let message = self.tent(kind, |message| message.write_place(place));
        self.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    /// The same with a count before the place.
    fn show_counted(&mut self, kind: i32, place: Vec3, count: i32) -> Result<(), RunError> {
        let message = self.tent(kind, |message| {
            message.write_byte(count);
            message.write_place(place);
        });
        self.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    /// Blood of `color` with no direction, which Quake has no temporary entity for.
    fn show_drops(&mut self, place: Vec3, count: i32, color: i32) -> Result<(), RunError> {
        let count = count.saturating_mul(DROP).clamp(0, MOST_DROPS);
        let message = self.particles(place, Vec3::ZERO, count, color);
        self.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    /// `PF_te_gunshot`, `count` `None` for the call that gives none (FTEBI-27.3).
    fn show_gunshot(&mut self, place: Vec3, count: Option<i32>) -> Result<(), RunError> {
        let (with_count, with_none) =
            self.by_form((OTHER_GUNSHOT, GUNSHOT), (GUNSHOT, OTHER_GUNSHOT));
        match count {
            Some(count) => self.show_counted(with_count, place, count),
            None => self.show_point(with_none, place),
        }
    }

    /// `SV_beam_tempentity`.
    fn show_beam(
        &mut self,
        kind: i32,
        owner: usize,
        (start, end): (Vec3, Vec3),
    ) -> Result<(), RunError> {
        let message = self.tent(kind, |message| {
            message.write_entity(owner);
            message.write_place(start);
            message.write_place(end);
        });
        self.show(Reach::Heard(start, Ears::Eyes), &message)
    }

    fn show_weather(
        &mut self,
        kind: i32,
        places: [Vec3; 3],
        count: f32,
        color: i32,
    ) -> Result<(), RunError> {
        let message = self.tent(kind, |message| {
            for place in places {
                message.write_place(place);
            }
            message.write_short(float_to_int(count.min(int_to_float(MOST))));
            message.write_byte(color);
        });
        self.show(Reach::All, &message)
    }

    fn show_ball(
        &mut self,
        place: Vec3,
        radius: i32,
        [color, count, effect]: [i32; 3],
    ) -> Result<(), RunError> {
        let message = self.message_of(|message| {
            message.write_byte(SVC_PARTICLE4);
            message.write_place(place);
            message.write_byte(radius.clamp(0, i32::from(u8::MAX)));
            message.write_short(color);
            message.write_byte(count);
            message.write_byte(effect);
        });
        self.show(Reach::Seen(place), &message)
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that shows an effect.
    pub(super) fn effect(&mut self, function: Function) -> Option<Result<(), RunError>> {
        let kind = match function {
            Function::TeSpike => SPIKE,
            Function::TeSuperspike => SUPER_SPIKE,
            Function::TeExplosion => EXPLOSION,
            Function::TeTarexplosion => TAR_EXPLOSION,
            Function::TeWizspike => WIZARD_SPIKE,
            Function::TeKnightspike => KNIGHT_SPIKE,
            Function::TeLavasplash => LAVA_SPLASH,
            Function::TeTeleport => TELEPORT,
            Function::TeGunshotquad => GUNSHOT_QUAD,
            Function::TeSpikequad => SPIKE_QUAD,
            Function::TeSuperspikequad => SUPER_SPIKE_QUAD,
            Function::TeExplosionquad => EXPLOSION_QUAD,
            Function::TeSmallflash => SMALL_FLASH,
            Function::TePlasmaburn => PLASMA_BURN,
            Function::TeLightning1 => return Some(self.beam(LIGHTNING1)),
            Function::TeLightning2 => return Some(self.beam(LIGHTNING2)),
            Function::TeLightning3 => return Some(self.beam(LIGHTNING3)),
            Function::TeBeam => {
                let kind = self.world().by_form(QUAKE_BEAM, QUAKEWORLD_BEAM);
                return Some(self.beam(kind));
            }
            Function::TeParticlerain => return Some(self.weather(PARTICLE_RAIN)),
            Function::TeParticlesnow => return Some(self.weather(PARTICLE_SNOW)),
            _ => return self.shaped_effect(function),
        };
        Some(
            self.point(0)
                .and_then(|place| self.world().show_point(kind, place)),
        )
    }

    fn shaped_effect(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::TeGunshot => self.gunshot(),
            Function::TeBloodqw => self.blood(),
            Function::TeLightningblood => self.lightning_blood(),
            Function::TeBlooddp => self.blood_particles(),
            Function::TeExplosion2 => self.colored_explosion(),
            Function::TeFlamejet => self.flame_jet(),
            Function::TeMuzzleflash => self.muzzle_flash(),
            Function::TeSpark => self.spark(),
            Function::TeCustomflash => self.custom_flash(),
            Function::TeParticlecube => self.particle_cube(),
            Function::TeExplosionrgb => self.lit_explosion(),
            Function::TeBloodshower => self.blood_shower(),
            Function::Effect => self.sprite_effect(),
            Function::Particle => self.particle(),
            Function::Particle2 => self.particle_box(),
            Function::Particle3 => self.particle_cloud(),
            Function::Particle4 => self.particle_ball(),
            Function::H2particleexplosion => self.particle_explosion(),
            Function::H2rainGo => self.rain(),
            Function::H2whiteflash => self.white_flash(),
            Function::H2updatesoundpos => self
                .world()
                .con_dprintf(b"FTE-H2 FIXME: updatesoundpos not implemented\n"),
            Function::SvTrailparticles => self.trail(),
            Function::SvPointparticles => self.burst(),
            _ => return None,
        })
    }

    pub(super) fn int_of(&mut self, n: u16) -> Result<i32, RunError> {
        self.number_of(n).map(float_to_int)
    }

    /// A count that a call may leave out, which is then 1.
    fn count(&mut self) -> Result<i32, RunError> {
        Ok(self.optional(1)?.map_or(1, float_to_int))
    }

    fn gunshot(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let count = self.optional(1)?.map(float_to_int);
        self.world().show_gunshot(place, count)
    }

    fn blood(&mut self) -> Result<(), RunError> {
        let (place, count) = (self.point(0)?, self.count()?);
        let mut world = self.world();
        match world.game() {
            Game::Quake | Game::Hexen2 => world.show_drops(place, count, BLOOD_COLOR),
            Game::QuakeWorld => world.show_counted(QUAKEWORLD_BLOOD, place, count),
        }
    }

    fn lightning_blood(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let mut world = self.world();
        match world.game() {
            Game::Quake | Game::Hexen2 => world.show_drops(place, 1, LIGHTNING_BLOOD_COLOR),
            Game::QuakeWorld => world.show_point(QUAKEWORLD_LIGHTNING_BLOOD, place),
        }
    }

    /// `PF_te_blooddp` (FTEBI-27.4).
    fn blood_particles(&mut self) -> Result<(), RunError> {
        let (place, direction) = (self.point(0)?, self.point(1)?);
        let count = self.int_of(2)?;
        let mut world = self.world();
        let message = match world.game() {
            Game::Quake | Game::Hexen2 => world.particles(place, direction, count, BLOOD_COLOR),
            Game::QuakeWorld => {
                let is_few = (1..FEW_PARTICLES).contains(&count);
                let count = if is_few { 1 } else { drops(count) };
                world.tent(QUAKEWORLD_BLOOD, |message| {
                    message.write_byte(count);
                    message.write_place(place);
                })
            }
        };
        world.show(Reach::Seen(place), &message)
    }

    /// `PF_particle` (FTEBI-27.5).
    fn particle(&mut self) -> Result<(), RunError> {
        let (place, direction) = (self.point(0)?, self.point(1)?);
        let color = self.int_of(2)? & i32::from(u8::MAX);
        let count = self.int_of(PARM3)?.clamp(0, i32::from(u8::MAX));
        let mut world = self.world();
        let message = match world.game() {
            Game::QuakeWorld if color == BLOOD_COLOR => {
                let count = if count < FEW_PARTICLES {
                    1
                } else {
                    drops(count)
                };
                world.tent(QUAKEWORLD_BLOOD, |message| {
                    message.write_byte(count);
                    message.write_place(place);
                })
            }
            Game::QuakeWorld if color == LIGHTNING_BLOOD_COLOR => {
                world.tent(QUAKEWORLD_LIGHTNING_BLOOD, |message| {
                    message.write_place(place);
                })
            }
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {
                world.particles(place, direction, count, color)
            }
        };
        world.show(Reach::Seen(place), &message)
    }

    fn colored_explosion(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let most = i32::from(u8::MAX);
        let start = self.int_of(1)?.clamp(0, most);
        let length = self.int_of(2)?.clamp(0, most.saturating_sub(start));
        let mut world = self.world();
        let kind = world.by_form(QUAKE_EXPLOSION2, QUAKEWORLD_EXPLOSION2);
        let message = world.tent(kind, |message| {
            message.write_place(place);
            message.write_byte(start);
            message.write_byte(length);
        });
        world.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    fn flame_jet(&mut self) -> Result<(), RunError> {
        let (place, velocity) = (self.point(0)?, self.point(1)?);
        let count = byte(self.number_of(2)?);
        let mut world = self.world();
        let message = world.tent(FLAME_JET, |message| {
            message.write_place(place);
            message.write_place(velocity);
            message.write_byte(count);
        });
        world.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    fn beam(&mut self, kind: i32) -> Result<(), RunError> {
        let owner = self.entity(0)?;
        let line = (self.point(1)?, self.point(2)?);
        self.world().show_beam(kind, owner, line)
    }

    fn muzzle_flash(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        match world.game() {
            Game::QuakeWorld => {
                let message = world.message_of(|message| {
                    message.write_byte(i32::from(quakeworld::SVC_MUZZLEFLASH));
                    message.write_entity(n);
                });
                let place = world.vector(n, "origin");
                world.show(Reach::Heard(place, Ears::Eyes), &message)
            }
            Game::Quake | Game::Hexen2 => {
                let effects = float_to_int(world.float(n, "effects")) | MUZZLE_FLASH;
                world.set_float(n, "effects", int_to_float(effects));
                Ok(())
            }
        }
    }

    fn spark(&mut self) -> Result<(), RunError> {
        let (place, velocity) = (self.point(0)?, self.point(1)?);
        let count = self.number_of(2)?;
        if count < 1.0 {
            return Ok(());
        }
        let mut world = self.world();
        let message = world.tent(SPARK, |message| {
            message.write_place(place);
            for speed in velocity.get() {
                let speed = float_to_int(speed);
                message.write_byte(speed.clamp(i32::from(i8::MIN), i32::from(i8::MAX)));
            }
            message.write_byte(byte(count));
        });
        world.show(Reach::Seen(place), &message)
    }

    fn custom_flash(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let (radius, lifetime) = (self.number_of(1)?, self.number_of(2)?);
        let color = self.point(PARM3)?;
        if radius <= 0.0 || lifetime < PARTS.recip() {
            return Ok(());
        }
        let mut world = self.world();
        let least = world.by_form(0.0, 1.0);
        let message = world.tent(CUSTOM_FLASH, |message| {
            message.write_place(place);
            message.write_byte(byte((radius / RADIUS_STEP - 1.0).max(least)));
            message.write_byte(byte(lifetime * PARTS - 1.0));
            for part in color.get() {
                message.write_byte(byte(part * BYTE));
            }
        });
        world.show(Reach::Seen(place), &message)
    }

    fn particle_cube(&mut self) -> Result<(), RunError> {
        let (mins, maxs) = (self.point(0)?, self.point(1)?);
        let velocity = self.point(2)?;
        let count = self.number_of(PARM3)?;
        let color = byte(self.number_of(PARM4)?);
        let falls = i32::from(self.int_of(PARM5)? != 0);
        let jitter = self.number_of(PARM6)?;
        if count < 1.0 {
            return Ok(());
        }
        let mut world = self.world();
        let message = world.tent(PARTICLE_CUBE, |message| {
            for place in [mins, maxs, velocity] {
                message.write_place(place);
            }
            message.write_short(float_to_int(count.min(int_to_float(MOST))));
            message.write_byte(color);
            message.write_byte(falls);
            message.write_coord(jitter);
        });
        world.show(Reach::Seen((mins + maxs) * HALF), &message)
    }

    /// `PF_te_explosionrgb`, with the colour that the program gives (FTEBI-27.6).
    fn lit_explosion(&mut self) -> Result<(), RunError> {
        let (place, color) = (self.point(0)?, self.point(1)?);
        let mut world = self.world();
        let message = world.tent(EXPLOSION_RGB, |message| {
            message.write_place(place);
            for part in color.get() {
                message.write_byte(byte(part * BYTE));
            }
        });
        world.show(Reach::Seen(place), &message)
    }

    /// `PF_te_particlerain` and `PF_te_particlesnow`.
    fn weather(&mut self, kind: i32) -> Result<(), RunError> {
        let places = [self.point(0)?, self.point(1)?, self.point(2)?];
        let (count, color) = (self.number_of(PARM3)?, self.int_of(PARM4)?);
        if count < 1.0 {
            return Ok(());
        }
        self.world().show_weather(kind, places, count, color)
    }

    /// `PF_h2rain_go`, which falls from the top of the box at a speed of its own.
    fn rain(&mut self) -> Result<(), RunError> {
        let (mins, maxs, direction) = (self.point(0)?, self.point(1)?, self.point(PARM3)?);
        let (color, count) = (self.int_of(PARM4)?, self.number_of(PARM5)?);
        let drawn = self.world().rand() & DRAW_MASK;
        let chance = int_to_float(drawn.cast_signed()) / int_to_float(DRAW_MASK.cast_signed());
        let speed = -(chance * RAIN_SPREAD + RAIN_SPEED);
        let places = [mins.with_z(maxs.z()), maxs, direction.with_z(speed)];
        self.world()
            .show_weather(PARTICLE_RAIN, places, count, color)
    }

    fn blood_shower(&mut self) -> Result<(), RunError> {
        let (mins, maxs) = (self.point(0)?, self.point(1)?);
        let (speed, count) = (self.number_of(2)?, self.number_of(PARM3)?);
        let mut world = self.world();
        let message = world.tent(BLOOD_SHOWER, |message| {
            message.write_place(mins);
            message.write_place(maxs);
            message.write_coord(speed);
            message.write_short(float_to_int(count.clamp(0.0, int_to_float(MOST))));
        });
        world.show(Reach::Seen((mins + maxs) * HALF), &message)
    }

    /// `PF_effect` and `SV_Effect` (FTEBI-27.8).
    fn sprite_effect(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let name = self.text(1)?;
        let (first, last) = (self.int_of(2)?, self.int_of(PARM3)?);
        let rate = self.int_of(PARM4)?;
        let mut world = self.world();
        let model = world.model_index(&name)?;
        let most = i32::from(u8::MAX);
        let message = world.message_of(|message| {
            if first > most || model > most {
                message.write_byte(SVC_EFFECT2);
                message.write_place(place);
                message.write_short(model);
                message.write_short(first);
            } else {
                message.write_byte(SVC_EFFECT);
                message.write_place(place);
                message.write_byte(model);
                message.write_byte(first);
            }
            message.write_byte(last);
            message.write_byte(rate);
        });
        world.show(Reach::Seen(place), &message)
    }

    /// `PF_particle2`: particles whose speeds are in a box (FTEBI-27.9).
    fn particle_box(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let speeds = [self.point(1)?, self.point(2)?];
        let (color, effect) = (self.int_of(PARM3)?, self.int_of(PARM4)?);
        let count = byte(self.number_of(PARM5)?);
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(SVC_PARTICLE2);
            message.write_place(place);
            for part in speeds.into_iter().flat_map(Vec3::get) {
                message.write_float(part);
            }
            message.write_short(color);
            message.write_byte(count);
            message.write_byte(effect);
        });
        world.show(Reach::Seen(place), &message)
    }

    /// `PF_particle3`: particles that start in a box.
    fn particle_cloud(&mut self) -> Result<(), RunError> {
        let (place, size) = (self.point(0)?, self.point(1)?);
        let (color, effect) = (self.int_of(2)?, self.int_of(PARM3)?);
        let count = self.int_of(PARM4)?;
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(SVC_PARTICLE3);
            message.write_place(place);
            for part in size.get() {
                message.write_byte(float_to_int(part));
            }
            message.write_short(color);
            message.write_byte(count);
            message.write_byte(effect);
        });
        world.show(Reach::Seen(place), &message)
    }

    /// `PF_particle4`: particles that start in a ball.
    fn particle_ball(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let (radius, color) = (self.int_of(1)?, self.int_of(2)?);
        let effect = self.int_of(PARM3)?;
        let count = self.int_of(PARM4)?.clamp(0, i32::from(u8::MAX));
        self.world()
            .show_ball(place, radius, [color, count, effect])
    }

    fn particle_explosion(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let (radius, color) = (self.int_of(1)?, self.int_of(2)?);
        let count = self.int_of(PARM3)?;
        self.world()
            .show_ball(place, radius, [color, count, EXPLODES])
    }

    fn white_flash(&mut self) -> Result<(), RunError> {
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(b"wf\n");
        });
        let audience = Audience {
            reach: Reach::All,
            delivery: Delivery::Reliable,
            dimensions: world.sent_dimensions(),
        };
        world.send_to(audience, &message)
    }

    /// `PF_sv_trailparticles` (FTEBI-27.10).
    fn trail(&mut self) -> Result<(), RunError> {
        // DarkPlaces has the first two the other way round. The bits of a number are no entity.
        let second = EntityRef::from_bits(self.whole(1)?);
        let world = self.world();
        let second = world.vm.machine_view().edicts().edict_number(second);
        let (effect, n) = match second {
            Some(n) => (self.int_of(0)?, n.index()),
            None => (self.int_of(1)?, self.entity(0)?),
        };
        let (start, end) = (self.point(2)?, self.point(PARM3)?);
        if effect <= 0 {
            return Ok(());
        }
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(SVC_TRAIL_PARTICLES);
            message.write_entity(n);
            message.write_short(effect);
            message.write_place(start);
            message.write_place(end);
        });
        world.show(Reach::Heard(start, Ears::Eyes), &message)
    }

    /// `PF_sv_pointparticles`.
    fn burst(&mut self) -> Result<(), RunError> {
        let effect = self.int_of(0)?;
        let place = self.point(1)?;
        let velocity = if self.call().argc() > 2 {
            self.point(2)?
        } else {
            Vec3::ZERO
        };
        let count = self.optional(PARM3)?.map_or(1, float_to_int).min(MOST);
        if effect <= 0 {
            return Ok(());
        }
        let is_plain = count == 1 && velocity.dot(velocity) == 0.0;
        let mut world = self.world();
        let message = world.message_of(|message| {
            message.write_byte(if is_plain {
                SVC_POINT_PARTICLES1
            } else {
                SVC_POINT_PARTICLES
            });
            message.write_short(effect);
            message.write_place(place);
            if !is_plain {
                message.write_place(velocity);
                message.write_short(count);
            }
        });
        world.show(Reach::Heard(place, Ears::Eyes), &message)
    }
}
