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

use super::Delivery;
use super::sending::{Audience, Ears, Reach};
use crate::HALF;
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, PARM5, PARM6};
use crate::messages::Message;
use crate::messages::hexen2::Particles;
use crate::protocol::fteqw::{
    QUAKE_FORM, SVC_EFFECT, SVC_EFFECT2, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4,
    SVC_POINTPARTICLES, SVC_POINTPARTICLES1, SVC_TEMP_ENTITY_SIZED, SVC_TRAILPARTICLES, TempEntity,
};
use crate::protocol::{SVC_PARTICLE, SVC_STUFFTEXT, quakeworld};
use crate::server::ServerCall;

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

const BYTE: f32 = 255.0;
const MOST: i32 = 65535;
/// A flash lasts for 256ths of a second, and its radius is in eights of units.
const LIFETIME_PARTS: f32 = 256.0;
const RADIUS_STEP: f32 = 8.0;
/// How fast rain that has no speed of its own falls.
const RAIN_SPEED: f32 = 256.0;
const RAIN_SPREAD: f32 = 700.0;
/// `RAND_MAX` of id's engine, which `frandom` is a part of.
const DRAW_MASK: u32 = 0x7fff;

impl Message {
    /// `value` in a byte, first kept to what one holds.
    fn write_bounded_byte(&mut self, value: f32) {
        self.write_byte(float_to_int(value.clamp(0.0, BYTE)));
    }

    /// Each part of `speed` in a byte that has a sign.
    fn write_speed(&mut self, speed: Vec3) {
        for part in speed.get() {
            let part = float_to_int(part).clamp(i32::from(i8::MIN), i32::from(i8::MAX));
            self.write_byte(part);
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that shows an effect.
    pub(super) fn effect_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        let kind = match function {
            Function::TeSpike => TempEntity::Spike,
            Function::TeSuperspike => TempEntity::SuperSpike,
            Function::TeExplosion => match self.game() {
                Game::Quake | Game::Hexen2 => TempEntity::PlainExplosion,
                Game::QuakeWorld => TempEntity::Explosion,
            },
            Function::TeTarexplosion => TempEntity::TarExplosion,
            Function::TeWizspike => TempEntity::WizardSpike,
            Function::TeKnightspike => TempEntity::KnightSpike,
            Function::TeLavasplash => TempEntity::LavaSplash,
            Function::TeTeleport => TempEntity::Teleport,
            Function::TeGunshotquad => TempEntity::GunshotQuad,
            Function::TeSpikequad => TempEntity::SpikeQuad,
            Function::TeSuperspikequad => TempEntity::SuperSpikeQuad,
            Function::TeExplosionquad => TempEntity::ExplosionQuad,
            Function::TeSmallflash => TempEntity::SmallFlash,
            Function::TePlasmaburn => TempEntity::PlasmaBurn,
            _ => {
                let shown = self.hexen2_effect(function);
                return shown.or_else(|| self.shaped_effect(function));
            }
        };
        let place = self.parm_place(PARM0);
        Some(self.show_heard(kind, place, |message| message.write_place(place)))
    }

    /// Hexen II's particles in its own game, in the messages that its client shows (FTEBI-27.9).
    fn hexen2_effect(&mut self, function: Function) -> Option<Result<(), RunError>> {
        match self.game() {
            Game::Hexen2 => {}
            Game::Quake | Game::QuakeWorld => return None,
        }
        match function {
            Function::Particle2 => self.hexen2_particles(Particles::Box),
            Function::Particle3 => self.hexen2_particles(Particles::Cube),
            Function::Particle4 => self.hexen2_particles(Particles::Ball),
            Function::H2particleexplosion => self.hexen2_particle_explosion(),
            Function::H2rainGo => self.hexen2_rain(),
            _ => return None,
        }
        Some(Ok(()))
    }

    /// The effects that have more than a place.
    fn shaped_effect(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::TeLightning1 => self.te_beam(TempEntity::Lightning1),
            Function::TeLightning2 => self.te_beam(TempEntity::Lightning2),
            Function::TeLightning3 => self.te_beam(TempEntity::Lightning3),
            Function::TeBeam => self.te_beam(TempEntity::Beam),
            Function::TeGunshot => self.te_gunshot(),
            Function::TeBloodqw => self.te_bloodqw(),
            Function::TeLightningblood => self.te_lightningblood(),
            Function::TeBlooddp => self.te_blooddp(),
            Function::TeExplosion2 => self.te_explosion2(),
            Function::TeFlamejet => self.te_flamejet(),
            Function::TeMuzzleflash => self.te_muzzleflash(),
            Function::TeSpark => self.te_spark(),
            Function::TeCustomflash => self.te_customflash(),
            Function::TeParticlecube => self.te_particlecube(),
            Function::TeExplosionrgb => self.te_explosionrgb(),
            Function::TeParticlerain => self.te_weather(TempEntity::Rain),
            Function::TeParticlesnow => self.te_weather(TempEntity::Snow),
            Function::TeBloodshower => self.te_bloodshower(),
            Function::Effect => self.sprite_effect(),
            Function::Particle => self.particle(),
            Function::Particle2 => self.particle2(),
            Function::Particle3 => self.particle3(),
            Function::Particle4 => self.particle4(),
            Function::H2particleexplosion => self.particleexplosion(),
            Function::H2rainGo => self.rain_go(),
            Function::H2whiteflash => self.dowhiteflash(),
            Function::H2updatesoundpos => {
                self.con_dprintf(b"FTE-H2 FIXME: updatesoundpos not implemented\n")
            }
            Function::SvTrailparticles => self.trailparticles(),
            Function::SvPointparticles => self.pointparticles(),
            _ => return None,
        })
    }

    /// Parameter `n` as a whole number.
    pub(crate) fn parm_int(&self, n: u16) -> i32 {
        float_to_int(self.vm.parm_float(n))
    }

    /// `message` to the clients that `reach` is, which may be lost (FTEBI-27.2).
    fn show(&mut self, reach: Reach, message: &[u8]) -> Result<(), RunError> {
        let audience = Audience {
            reach,
            delivery: Delivery::Datagram,
            dimensions: self.sent_dimensions(),
        };
        self.send_to(&audience, message)
    }

    /// Shows the temporary entity `kind`, whose other parts `write` writes, to `reach`
    /// (FTEBI-27.1). Nothing is shown in a game that has no number for it.
    fn show_tent(
        &mut self,
        kind: TempEntity,
        reach: Reach,
        write: impl Fn(&mut Message),
    ) -> Result<(), RunError> {
        let Some(number) = kind.number(self.game()) else {
            return Ok(());
        };
        let body = self.message_of(|message| {
            message.write_bytes(&[number]);
            write(message);
        });
        let message = self.message_of(|message| {
            match self.game() {
                Game::Quake | Game::QuakeWorld => {
                    message.write_bytes(&[quakeworld::SVC_TEMP_ENTITY])
                }
                Game::Hexen2 => {
                    message.write_bytes(&[SVC_TEMP_ENTITY_SIZED]);
                    message.write_short(i32::try_from(body.len()).unwrap_or(0) | QUAKE_FORM);
                }
            }
            message.write_bytes(&body);
        });
        self.show(reach, &message)
    }

    /// The same to the clients that may hear `place`.
    fn show_heard(
        &mut self,
        kind: TempEntity,
        place: Vec3,
        write: impl Fn(&mut Message),
    ) -> Result<(), RunError> {
        self.show_tent(kind, Reach::Heard(place, Ears::Eyes), write)
    }

    /// The same to the clients that may see `place`.
    fn show_seen(
        &mut self,
        kind: TempEntity,
        place: Vec3,
        write: impl Fn(&mut Message),
    ) -> Result<(), RunError> {
        self.show_tent(kind, Reach::Seen(place), write)
    }

    /// `svc_particle`.
    fn particle_message(
        &self,
        place: Vec3,
        direction: Vec3,
        (count, color): (i32, i32),
    ) -> Vec<u8> {
        self.message_of(|message| {
            message.write_byte(SVC_PARTICLE);
            message.write_place(place);
            message.write_speed(direction * DIRECTION_SCALE);
            message.write_byte(count);
            message.write_byte(color);
        })
    }

    /// Blood of `color`, which Quake shows as particles that fly nowhere (FTEBI-27.4).
    fn show_drops(&mut self, place: Vec3, count: i32, color: i32) -> Result<(), RunError> {
        let count = count.saturating_mul(DROP).clamp(0, MOST_DROPS);
        let message = self.particle_message(place, Vec3::ZERO, (count, color));
        self.show(Reach::Heard(place, Ears::Eyes), &message)
    }

    /// `PF_te_gunshot` (FTEBI-27.3).
    fn te_gunshot(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        match self.parm_given(PARM1) {
            Some(count) => self.show_heard(TempEntity::Gunshots, place, |message| {
                message.write_byte(float_to_int(count));
                message.write_place(place);
            }),
            None => self.show_heard(TempEntity::Gunshot, place, |message| {
                message.write_place(place);
            }),
        }
    }

    fn te_bloodqw(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let count = self.parm_given(PARM1).map_or(1, float_to_int);
        match self.game() {
            Game::Quake | Game::Hexen2 => self.show_drops(place, count, BLOOD_COLOR),
            Game::QuakeWorld => self.show_heard(TempEntity::Blood, place, |message| {
                message.write_byte(count);
                message.write_place(place);
            }),
        }
    }

    fn te_lightningblood(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        match self.game() {
            Game::Quake | Game::Hexen2 => self.show_drops(place, 1, LIGHTNING_BLOOD_COLOR),
            Game::QuakeWorld => self.show_heard(TempEntity::LightningBlood, place, |message| {
                message.write_place(place);
            }),
        }
    }

    /// `PF_te_blooddp` (FTEBI-27.4).
    fn te_blooddp(&mut self) -> Result<(), RunError> {
        let (place, direction) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let count = self.parm_int(PARM2);
        match self.game() {
            Game::Quake | Game::Hexen2 => {
                let message = self.particle_message(place, direction, (count, BLOOD_COLOR));
                self.show(Reach::Seen(place), &message)
            }
            Game::QuakeWorld => {
                let drops = match count {
                    1..FEW_PARTICLES => 1,
                    _ => count.saturating_add(FEW_PARTICLES).wrapping_div(DROP),
                };
                self.show_seen(TempEntity::Blood, place, |message| {
                    message.write_byte(drops);
                    message.write_place(place);
                })
            }
        }
    }

    /// `PF_particle` (FTEBI-27.5).
    fn particle(&mut self) -> Result<(), RunError> {
        let (place, direction) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let color = self.parm_int(PARM2);
        let count = self.parm_int(PARM3).clamp(0, i32::from(u8::MAX));
        let message = self.particle_message(place, direction, (count, color));
        self.show(Reach::Seen(place), &message)
    }

    fn te_explosion2(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let most = i32::from(u8::MAX);
        let start = self.parm_int(PARM1).clamp(0, most);
        let length = self.parm_int(PARM2).clamp(0, most.saturating_sub(start));
        self.show_heard(TempEntity::ColoredExplosion, place, |message| {
            message.write_place(place);
            message.write_byte(start);
            message.write_byte(length);
        })
    }

    fn te_flamejet(&mut self) -> Result<(), RunError> {
        let (place, velocity) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let count = self.vm.parm_float(PARM2);
        self.show_heard(TempEntity::FlameJet, place, |message| {
            message.write_place(place);
            message.write_place(velocity);
            message.write_bounded_byte(count);
        })
    }

    /// `SV_beam_tempentity`.
    fn te_beam(&mut self, kind: TempEntity) -> Result<(), RunError> {
        let owner = self.vm.parm_edict(PARM0)?;
        let (start, end) = (self.parm_place(PARM1), self.parm_place(PARM2));
        self.show_heard(kind, start, |message| {
            message.write_entity(owner);
            message.write_place(start);
            message.write_place(end);
        })
    }

    fn te_muzzleflash(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        match self.game() {
            Game::QuakeWorld => {
                let message = self.message_of(|message| {
                    message.write_bytes(&[quakeworld::SVC_MUZZLEFLASH]);
                    message.write_entity(n);
                });
                let place = self.vector(n, "origin");
                self.show(Reach::Heard(place, Ears::Eyes), &message)
            }
            Game::Quake | Game::Hexen2 => {
                let effects = float_to_int(self.float(n, "effects")) | MUZZLE_FLASH;
                self.set_float(n, "effects", int_to_float(effects));
                Ok(())
            }
        }
    }

    fn te_spark(&mut self) -> Result<(), RunError> {
        let (place, velocity) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let count = self.vm.parm_float(PARM2);
        if count < 1.0 {
            return Ok(());
        }
        self.show_seen(TempEntity::Spark, place, |message| {
            message.write_place(place);
            message.write_speed(velocity);
            message.write_bounded_byte(count);
        })
    }

    fn te_customflash(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let (radius, lifetime) = (self.vm.parm_float(PARM1), self.vm.parm_float(PARM2));
        let color = self.parm_place(PARM3);
        if radius <= 0.0 || lifetime < LIFETIME_PARTS.recip() {
            return Ok(());
        }
        let smallest = match self.game() {
            Game::Quake | Game::Hexen2 => 0.0,
            Game::QuakeWorld => 1.0,
        };
        self.show_seen(TempEntity::CustomFlash, place, |message| {
            message.write_place(place);
            message.write_bounded_byte((radius / RADIUS_STEP - 1.0).max(smallest));
            message.write_bounded_byte(lifetime * LIFETIME_PARTS - 1.0);
            for part in color.get() {
                message.write_bounded_byte(part * BYTE);
            }
        })
    }

    fn te_particlecube(&mut self) -> Result<(), RunError> {
        let (mins, maxs) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let velocity = self.parm_place(PARM2);
        let (count, color) = (self.vm.parm_float(PARM3), self.vm.parm_float(PARM4));
        let falls = i32::from(self.parm_int(PARM5) != 0);
        let jitter = self.vm.parm_float(PARM6);
        if count < 1.0 {
            return Ok(());
        }
        self.show_seen(TempEntity::ParticleCube, (mins + maxs) * HALF, |message| {
            for place in [mins, maxs, velocity] {
                message.write_place(place);
            }
            message.write_short(float_to_int(count.min(int_to_float(MOST))));
            message.write_bounded_byte(color);
            message.write_byte(falls);
            message.write_coord(jitter);
        })
    }

    /// `PF_te_explosionrgb`, with the colour that the program gives (FTEBI-27.6).
    fn te_explosionrgb(&mut self) -> Result<(), RunError> {
        let (place, color) = (self.parm_place(PARM0), self.parm_place(PARM1));
        self.show_seen(TempEntity::LitExplosion, place, |message| {
            message.write_place(place);
            for part in color.get() {
                message.write_bounded_byte(part * BYTE);
            }
        })
    }

    /// `PF_te_particlerain` and `PF_te_particlesnow`.
    fn te_weather(&mut self, kind: TempEntity) -> Result<(), RunError> {
        let places = [PARM0, PARM1, PARM2].map(|n| self.parm_place(n));
        let (count, color) = (self.vm.parm_float(PARM3), self.parm_int(PARM4));
        if count < 1.0 {
            return Ok(());
        }
        self.show_weather(kind, places, count, color)
    }

    fn show_weather(
        &mut self,
        kind: TempEntity,
        places: [Vec3; 3],
        count: f32,
        color: i32,
    ) -> Result<(), RunError> {
        self.show_tent(kind, Reach::All, |message| {
            for place in places {
                message.write_place(place);
            }
            message.write_short(float_to_int(count.min(int_to_float(MOST))));
            message.write_byte(color);
        })
    }

    /// `PF_h2rain_go`, which falls from the top of the box at a speed of its own.
    fn rain_go(&mut self) -> Result<(), RunError> {
        let (mins, maxs) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let direction = self.parm_place(PARM3);
        let (color, count) = (self.parm_int(PARM4), self.vm.parm_float(PARM5));
        let drawn = self.rand() & DRAW_MASK;
        let chance = int_to_float(drawn.cast_signed()) / int_to_float(DRAW_MASK.cast_signed());
        let speed = -(chance * RAIN_SPREAD + RAIN_SPEED);
        let places = [mins.with_z(maxs.z()), maxs, direction.with_z(speed)];
        self.show_weather(TempEntity::Rain, places, count, color)
    }

    fn te_bloodshower(&mut self) -> Result<(), RunError> {
        let (mins, maxs) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let (speed, count) = (self.vm.parm_float(PARM2), self.vm.parm_float(PARM3));
        self.show_seen(TempEntity::BloodShower, (mins + maxs) * HALF, |message| {
            message.write_place(mins);
            message.write_place(maxs);
            message.write_coord(speed);
            message.write_short(float_to_int(count.clamp(0.0, int_to_float(MOST))));
        })
    }

    /// `PF_effect` and `SV_Effect` (FTEBI-27.8).
    fn sprite_effect(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let name = self.parm_text(PARM1);
        let (first, last) = (self.parm_int(PARM2), self.parm_int(PARM3));
        let rate = self.parm_int(PARM4);
        let model = self.model_index(&name)?;
        let most = i32::from(u8::MAX);
        let message = self.message_of(|message| {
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
        self.show(Reach::Seen(place), &message)
    }

    /// `PF_particle2`: particles whose speeds are in a box (FTEBI-27.9).
    fn particle2(&mut self) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let speeds = [self.parm_place(PARM1), self.parm_place(PARM2)];
        let (color, effect) = (self.parm_int(PARM3), self.parm_int(PARM4));
        let count = self.vm.parm_float(PARM5);
        let message = self.message_of(|message| {
            message.write_byte(SVC_PARTICLE2);
            message.write_place(place);
            for part in speeds.into_iter().flat_map(Vec3::get) {
                message.write_float(part);
            }
            message.write_short(color);
            message.write_bounded_byte(count);
            message.write_byte(effect);
        });
        self.show(Reach::Seen(place), &message)
    }

    /// `PF_particle3`: particles that start in a box.
    fn particle3(&mut self) -> Result<(), RunError> {
        let (place, size) = (self.parm_place(PARM0), self.parm_place(PARM1));
        let (color, effect) = (self.parm_int(PARM2), self.parm_int(PARM3));
        let count = self.parm_int(PARM4);
        let message = self.message_of(|message| {
            message.write_byte(SVC_PARTICLE3);
            message.write_place(place);
            for part in size.get() {
                message.write_byte(float_to_int(part));
            }
            message.write_short(color);
            message.write_byte(count);
            message.write_byte(effect);
        });
        self.show(Reach::Seen(place), &message)
    }

    /// `PF_particle4`: particles that start in a ball.
    fn particle4(&mut self) -> Result<(), RunError> {
        let effect = self.parm_int(PARM3);
        let count = self.parm_int(PARM4).clamp(0, i32::from(u8::MAX));
        self.show_ball(count, effect)
    }

    fn particleexplosion(&mut self) -> Result<(), RunError> {
        self.show_ball(self.parm_int(PARM3), EXPLODES)
    }

    /// Particles in the ball that the first three parameters are: its place, radius and colour.
    fn show_ball(&mut self, count: i32, effect: i32) -> Result<(), RunError> {
        let place = self.parm_place(PARM0);
        let (radius, color) = (self.parm_int(PARM1), self.parm_int(PARM2));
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

    fn dowhiteflash(&mut self) -> Result<(), RunError> {
        let message = self.message_of(|message| {
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(b"wf\n");
        });
        let audience = Audience {
            reach: Reach::All,
            delivery: Delivery::Reliable,
            dimensions: self.sent_dimensions(),
        };
        self.send_to(&audience, &message)
    }

    /// `PF_sv_trailparticles` (FTEBI-27.10).
    fn trailparticles(&mut self) -> Result<(), RunError> {
        // DarkPlaces has the first two the other way round. The bits of a number are no entity.
        let second = EntityRef::from_bits(self.vm.parm_raw(PARM1));
        let second = self.vm.machine_view().edicts().edict_number(second);
        let (effect, n) = match second {
            Some(n) => (self.parm_int(PARM0), n.index()),
            None => (self.parm_int(PARM1), self.vm.parm_edict(PARM0)?),
        };
        let (start, end) = (self.parm_place(PARM2), self.parm_place(PARM3));
        if effect <= 0 {
            return Ok(());
        }
        let message = self.message_of(|message| {
            message.write_byte(SVC_TRAILPARTICLES);
            message.write_entity(n);
            message.write_short(effect);
            message.write_place(start);
            message.write_place(end);
        });
        self.show(Reach::Heard(start, Ears::Eyes), &message)
    }

    /// `PF_sv_pointparticles` (FTEBI-27.10).
    fn pointparticles(&mut self) -> Result<(), RunError> {
        let effect = self.parm_int(PARM0);
        let place = self.parm_place(PARM1);
        let velocity = if self.argc() > usize::from(PARM2) {
            self.parm_place(PARM2)
        } else {
            Vec3::ZERO
        };
        let count = self.parm_given(PARM3).map_or(1, float_to_int).min(MOST);
        if effect <= 0 {
            return Ok(());
        }
        let is_plain = count == 1 && velocity.is_zero();
        let message = self.message_of(|message| {
            message.write_byte(if is_plain {
                SVC_POINTPARTICLES1
            } else {
                SVC_POINTPARTICLES
            });
            message.write_short(effect);
            message.write_place(place);
            if !is_plain {
                message.write_place(velocity);
                message.write_short(count);
            }
        });
        self.show(Reach::Heard(place, Ears::Eyes), &message)
    }
}
