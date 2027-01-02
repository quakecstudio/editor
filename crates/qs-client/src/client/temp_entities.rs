// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_tent.c, CL_InitTEnts, CL_ParseBeam, CL_ParseTEnt, CL_NewTempEntity, CL_UpdateTEnts

//! Temporary entities, `cl_tent.c`: the server's one-off effects and the beams (CLIENT-6).

use qc_edict::SoundEntity;
use qc_progs::Game;
use qc_vm::convert::{double_to_float, double_to_int, int_to_float};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_sound::Playing;
use qs_units::Vec3;

use crate::client::error::ParseError;
use crate::client::event::{Event, SoundRef, SoundStart};
use crate::client::{Client, ModelIndex};
use crate::message::Reader;
use crate::models::Random;
use crate::scene::{EntitySlot, Paint, PoseBlend, SceneEntity};
use crate::view::{AXES, FULL_TURN, HALF_TURN};

/// How long a beam lives (CLIENT-6.2).
pub const CLIENT_BEAM_TIME: f32 = 0.2;
/// The units between a beam's segments (CLIENT-6.4).
pub const CLIENT_BEAM_STEP: f32 = 30.0;

/// `R_RunParticleEffect (pos, vec3_origin, 20, 30)` for `TE_WIZSPIKE`.
pub(super) const WIZSPIKE_EFFECT: (i32, i32) = (20, 30);
/// `R_RunParticleEffect (pos, vec3_origin, 226, 20)` for `TE_KNIGHTSPIKE`.
pub(super) const KNIGHTSPIKE_EFFECT: (i32, i32) = (226, 20);

/// `R_RunParticleEffect (pos, vec3_origin, 0, 10)` for `TE_SPIKE`.
pub(super) const SPIKE_EFFECT: (i32, i32) = (0, 10);
/// `R_RunParticleEffect (pos, vec3_origin, 0, 20)` for `TE_SUPERSPIKE` and `TE_GUNSHOT`.
pub(super) const GUNSHOT_EFFECT: (i32, i32) = (0, 20);

/// `if ( rand() % 5 )`: one spike in five ricochets, the rest tink.
const RICOCHET_ODDS: i32 = 5;
/// `rnd = rand() & 3`: which ricochet sound.
const RICOCHET_MASK: i32 = 3;

/// An explosion's light: `dl->radius = 350; dl->die = cl.time + 0.5; dl->decay = 300;`.
const EXPLOSION_LIGHT_RADIUS: f32 = 350.0;
/// How long an explosion's light lasts.
const EXPLOSION_LIGHT_TIME: f32 = 0.5;

/// How fast an explosion's light fades.
const EXPLOSION_LIGHT_DECAY: f32 = 300.0;
/// An explosion's sound.
pub(super) const EXPLOSION_SOUND: &str = "weapons/r_exp3.wav";

/// The beam models `CL_ParseBeam` is given for `TE_LIGHTNING1` to `TE_LIGHTNING3` and
/// `TE_BEAM`: [`CLIENT_BEAM_MODELS`] indices plus 1.
pub(super) const LIGHTNING1_MODEL: usize = 1;
/// See [`LIGHTNING1_MODEL`].
pub(super) const LIGHTNING2_MODEL: usize = 2;

/// See [`LIGHTNING1_MODEL`].
pub(super) const LIGHTNING3_MODEL: usize = 3;
/// See [`LIGHTNING1_MODEL`].
pub(super) const BEAM_MODEL: usize = 4;

/// A beam's segment pitch straight up and straight down (`CL_UpdateTEnts`).
pub(super) const PITCH_UP: f32 = 90.0;
/// See [`PITCH_UP`].
pub(super) const PITCH_DOWN: f32 = 270.0;

/// `rand()%360`: a beam segment's roll, in whole degrees.
const BEAM_ROLLS: i32 = 360;
pub(super) const TE_SPIKE: i32 = 0;
pub(super) const TE_SUPERSPIKE: i32 = 1;
pub(super) const TE_GUNSHOT: i32 = 2;
pub(super) const TE_EXPLOSION: i32 = 3;
const TE_TAREXPLOSION: i32 = 4;
pub(super) const TE_LIGHTNING1: i32 = 5;
pub(super) const TE_LIGHTNING2: i32 = 6;
pub(super) const TE_WIZSPIKE: i32 = 7;
pub(super) const TE_KNIGHTSPIKE: i32 = 8;
pub(super) const TE_LIGHTNING3: i32 = 9;
pub(super) const TE_LAVASPLASH: i32 = 10;
pub(super) const TE_TELEPORT: i32 = 11;
const TE_EXPLOSION2: i32 = 12;
const TE_BEAM: i32 = 13;
/// The sounds the temporary entities play, precached by the client (CLIENT-6.1).
pub const CLIENT_TENT_SOUNDS: [&str; 7] = [
    "wizard/hit.wav",
    "hknight/hit.wav",
    "weapons/tink1.wav",
    "weapons/ric1.wav",
    "weapons/ric2.wav",
    "weapons/ric3.wav",
    "weapons/r_exp3.wav",
];

/// The beam models (CLIENT-6.2).
pub const CLIENT_BEAM_MODELS: [&str; 4] = [
    "progs/bolt.mdl",
    "progs/bolt2.mdl",
    "progs/bolt3.mdl",
    "progs/beam.mdl",
];

/// A beam, `beam_t` (CLIENT-6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Beam {
    entity: i32,
    /// The beam model as a [`CLIENT_BEAM_MODELS`] index plus 1, 0 for none.
    model: usize,
    endtime: f32,
    start: Vec3,
    end: Vec3,
}

impl Beam {
    /// Whether it is still drawn at `time`.
    pub(super) fn is_alive(&self, time: f32) -> bool {
        self.model != 0 && self.endtime >= time
    }
}

impl Client {
    /// `CL_ParseTEnt` (CLIENT-6.1 to CLIENT-6.3).
    pub(super) fn parse_temp_entity(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        if self.fteqw.is_some() {
            return self.read_temp_entity(Game::Quake, r, rand, events);
        }
        let kind = r.byte();
        self.temp_entity(kind, r, rand, events)
    }

    /// The temporary entity `kind`, its type byte read, as `CL_ParseTEnt` reads the rest.
    pub(super) fn temp_entity(
        &mut self,
        kind: i32,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let time = self.clock.time;
        match kind {
            TE_WIZSPIKE | TE_KNIGHTSPIKE | TE_SPIKE | TE_SUPERSPIKE | TE_GUNSHOT => {
                let pos = r.coords();
                let (color, count) = match kind {
                    TE_WIZSPIKE => WIZSPIKE_EFFECT,
                    TE_KNIGHTSPIKE => KNIGHTSPIKE_EFFECT,
                    TE_SPIKE => SPIKE_EFFECT,
                    _ => GUNSHOT_EFFECT,
                };
                self.particles
                    .run_effect(rand, time, pos, Vec3::from([0.0; AXES]), color, count);
                match kind {
                    TE_WIZSPIKE => events.push(Self::temp_sound("wizard/hit.wav", pos)),
                    TE_KNIGHTSPIKE => events.push(Self::temp_sound("hknight/hit.wav", pos)),
                    TE_SPIKE | TE_SUPERSPIKE => events.push(Self::ricochet(rand, pos)),
                    _ => {}
                }
            }
            TE_EXPLOSION | TE_EXPLOSION2 => {
                let pos = r.coords();
                if kind == TE_EXPLOSION {
                    self.particles.explosion(rand, time, pos);
                } else {
                    let color_start = r.byte();
                    let color_length = r.byte();
                    self.particles
                        .explosion2(rand, time, pos, color_start, color_length);
                }
                self.explosion_light(pos);
                events.push(Self::temp_sound(EXPLOSION_SOUND, pos));
            }
            TE_TAREXPLOSION => {
                let pos = r.coords();
                self.particles.blob_explosion(rand, time, pos);
                events.push(Self::temp_sound(EXPLOSION_SOUND, pos));
            }
            TE_LIGHTNING1 | TE_LIGHTNING2 | TE_LIGHTNING3 | TE_BEAM => {
                let model = match kind {
                    TE_LIGHTNING1 => LIGHTNING1_MODEL,
                    TE_LIGHTNING2 => LIGHTNING2_MODEL,
                    TE_LIGHTNING3 => LIGHTNING3_MODEL,
                    _ => BEAM_MODEL,
                };
                self.parse_beam(r, model);
            }
            TE_LAVASPLASH => {
                let pos = r.coords();
                self.particles.lava_splash(rand, time, pos);
            }
            TE_TELEPORT => {
                let pos = r.coords();
                self.particles.teleport_splash(rand, time, pos);
            }
            other => return Err(ParseError::TempEntity(other)),
        }
        Ok(())
    }

    /// A temporary entity's sound at `pos`: entity -1, channel 0, full volume and
    /// attenuation 1 (CLIENT-6.1).
    pub(super) fn temp_sound(name: &'static str, pos: Vec3) -> Event {
        Event::Sound(SoundStart {
            entity: SoundEntity::TEMPORARY,
            channel: 0,
            sound: SoundRef::Name(name),
            origin: pos,
            volume: 1.0,
            attenuation: 1.0,
            playing: Playing::default(),
        })
    }

    /// A spike's hit (CLIENT-6.1, H2-18.12): `tink1` when `rand() % 5`, else `ric1`, `ric2`
    /// or `ric3` by `rand() & 3`.
    pub(super) fn ricochet(rand: &mut dyn Random, pos: Vec3) -> Event {
        if rand.rand().checked_rem(RICOCHET_ODDS).unwrap_or(0) != 0 {
            return Self::temp_sound("weapons/tink1.wav", pos);
        }
        let name = match rand.rand() & RICOCHET_MASK {
            1 => "weapons/ric1.wav",
            2 => "weapons/ric2.wav",
            _ => "weapons/ric3.wav",
        };
        Self::temp_sound(name, pos)
    }

    /// An explosion's light at `pos` (CLIENT-6.1, H2-18.12): radius 350, half a second,
    /// fading 300 a second.
    pub(super) fn explosion_light(&mut self, pos: Vec3) {
        let die = self.clock.time + EXPLOSION_LIGHT_TIME;
        let dl = self.lights.alloc(0, self.clock.time);
        dl.origin = pos;
        dl.radius = EXPLOSION_LIGHT_RADIUS;
        dl.die = die;
        dl.decay = EXPLOSION_LIGHT_DECAY;
    }

    /// `CL_ParseBeam (m)` (CLIENT-6.2).
    fn parse_beam(&mut self, r: &mut Reader<'_>, model: usize) {
        let ent = r.short();
        self.show_beam(ent, model, (r.coords(), r.coords()));
    }

    /// `CL_NewBeam`'s slot for a beam of `ent`: its last one, else one that is over. FTE has room
    /// for every beam, and the world, 0, may have many (FTENET-11.3).
    pub(super) fn show_beam(&mut self, ent: i32, model: usize, (start, end): (Vec3, Vec3)) {
        let time = self.clock.time;
        let set = |b: &mut Beam| {
            b.entity = ent;
            b.model = model;
            b.endtime = time + CLIENT_BEAM_TIME;
            b.start = start;
            b.end = end;
        };
        let takes_last = self.fteqw.is_none() || ent != 0;
        let mut beams = self.beams.iter_mut();
        if let Some(b) = beams.find(|b| takes_last && b.entity == ent) {
            set(b);
            return;
        }
        if let Some(b) = self
            .beams
            .iter_mut()
            .find(|b| b.model == 0 || b.endtime < time)
        {
            set(b);
        } else if self.fteqw.is_some() {
            let mut beam = Beam::default();
            set(&mut beam);
            self.beams.push(beam);
        }
        // Else: `beam list overflow!`, a console message.
    }

    /// `CL_UpdateTEnts` (CLIENT-6.4): a temporary entity every 30 units along each live
    /// beam, walked with its own index (a deliberate divergence from id's undefined read).
    pub(super) fn update_temp_entities(&mut self, rand: &mut dyn Random) -> usize {
        let time = self.clock.time;
        let mut count = 0;
        // QW-14.17: QuakeWorld's own beams start at `cl.simorg`.
        let viewentity_origin = self.state.simulated_origin().unwrap_or_else(|| {
            self.entities
                .get(self.level.viewentity)
                .map_or_default(|e| e.origin)
        });
        let viewentity = i32::try_from(self.level.viewentity).unwrap_or(-1);
        let beam_models: Vec<usize> = (1..=CLIENT_BEAM_MODELS.len())
            .map(|m| self.beam_model_index(m))
            .collect();
        for b in &mut self.beams {
            if b.model == 0 || b.endtime < time {
                continue;
            }
            if b.entity == viewentity {
                b.start = viewentity_origin;
            }
            let dist = b.end - b.start;
            let [dx, dy, dz] = dist.get();
            let (yaw, pitch) = if dy == 0.0 && dx == 0.0 {
                (0.0, if dz > 0.0 { PITCH_UP } else { PITCH_DOWN })
            } else {
                let yaw = f64::from(dy).atan2(f64::from(dx)) * f64::from(HALF_TURN)
                    / core::f64::consts::PI;
                let mut yaw = int_to_float(double_to_int(yaw));
                if yaw < 0.0 {
                    yaw += FULL_TURN;
                }
                let forward = double_to_float(f64::from(dx * dx + dy * dy).sqrt());
                let pitch = f64::from(dz).atan2(f64::from(forward)) * f64::from(HALF_TURN)
                    / core::f64::consts::PI;
                let mut pitch = int_to_float(double_to_int(pitch));
                if pitch < 0.0 {
                    pitch += FULL_TURN;
                }
                (yaw, pitch)
            };
            let mut org = b.start;
            let (unit, mut d) = dist.normalize();
            let model = beam_models
                .get(b.model.wrapping_sub(1))
                .copied()
                .unwrap_or(0);
            while d > 0.0 {
                if self.drawn.entities.len() >= self.limits.visedicts
                    || count >= self.limits.temp_entities
                {
                    return count;
                }
                count = count.saturating_add(1);
                let roll = int_to_float(rand.rand().checked_rem(BEAM_ROLLS).unwrap_or(0));
                self.drawn.entities.push(SceneEntity {
                    paint: Paint::default(),
                    entity: EntitySlot::NONE,
                    model: ModelIndex::new(model),
                    origin: org,
                    angles: [pitch, yaw, roll],
                    frame: 0,
                    colormap: 0,
                    skin: 0,
                    syncbase: 0.0,
                    poses: Some(PoseBlend {
                        previous: 0,
                        current: 0,
                        blend: 1.0,
                    }),
                    animation: None,
                    alpha: EntAlpha::DEFAULT,
                    scale: EntScale::DEFAULT,
                    looks: None,
                });
                org += unit * CLIENT_BEAM_STEP;
                d -= CLIENT_BEAM_STEP;
            }
        }
        count
    }

    /// The precache index a beam's model has, found by name among the server's models;
    /// the host precaches the four beam models with the map, so one is always there.
    fn beam_model_index(&self, beam: usize) -> usize {
        let name = CLIENT_BEAM_MODELS
            .get(beam.wrapping_sub(1))
            .copied()
            .unwrap_or_default();
        self.level
            .model_names
            .iter()
            .position(|n| n == name)
            .unwrap_or(0)
    }
}
