// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_boxparticles, PF_cs_pointparticles, PF_cs_trailparticles, PF_cs_particleeffectnum, PF_cs_particleeffectquery, PF_cs_particle, PF_cs_particle2, PF_cs_particle3, PF_cs_particle4, PF_cl_effect, PF_cl_te_gunshot, PF_cl_te_bloodqw, PF_cl_te_blooddp, PF_cl_te_lightningblood, PF_cl_te_spike, PF_cl_te_superspike, PF_cl_te_explosion, PF_cl_te_tarexplosion, PF_cl_te_wizspike, PF_cl_te_knightspike, PF_cl_te_lavasplash, PF_cl_te_teleport, PF_cl_te_gunshotquad, PF_cl_te_spikequad, PF_cl_te_superspikequad, PF_cl_te_explosionquad, PF_cl_te_customflash, PF_cl_te_bloodshower, PF_cl_te_particlecube, PF_cl_te_spark, PF_cl_te_smallflash, PF_cl_te_explosion2, PF_cl_te_flamejet, PF_cl_te_lightning1, PF_cl_te_lightning2, PF_cl_te_lightning3, PF_cl_te_beam, PF_cl_te_plasmaburn, PF_cl_te_explosionrgb, PF_cl_te_particlerain, PF_cl_te_particlesnow
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_TranslateParticleFromServer

//! The effects that a client's program shows: particles, flashes, beams and short lived models
//! (CSM-15).

use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::devices::EffectText;
use super::lights::LightStyle;
use super::scene::StaticEntity;
use super::sounds::{ClientSound, Listener, QueuedAudio, Reverb};
use crate::HALF;
use crate::builtins::{PARM3, PARM4, PARM5, PARM6, PARM7};
use crate::fteqw::map::MapCall;
use crate::server::{Server, ServerCall};

/// `MAX_SSPARTICLESPRE` and `MAX_CSPARTICLESPRE`: the effects of the server's and the program's
/// own are numbered below this.
const MOST_EFFECTS: i32 = 1024;
/// `MAX_EDICTS`: no entity has this number, and every number but 0 has more as a whole one.
const MOST_ENTITIES: i32 = (1 << 22) - 1;

/// What a client's program has its client show or play, once.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Sound(ClientSound),
    /// Changes the sound that the entity plays on the channel, which goes on from where it is.
    ChangeSound(ClientSound),
    StopSound {
        entity: EdictNumber,
        channel: i32,
    },
    /// A sound that starts again for as long as the map is there.
    StaticSound {
        place: Vec3,
        name: Vec<u8>,
        volume: f32,
        attenuation: f32,
    },
    Audio(QueuedAudio),
    Burst(Burst),
    Trail(Trail),
    ModelTrail(ModelTrail),
    Cube(Cube),
    Weather(Weather),
    Scatter(Scatter),
    Beam(Beam),
    Flash(Flash),
    Stain(Stain),
    Model(ModelEffect),
    LightStyle(LightStyle),
    StaticEntity(Box<StaticEntity>),
    Listener(Listener),
    Reverb(Reverb),
}

/// Particles from one place.
#[derive(Clone, Debug, PartialEq)]
pub struct Burst {
    /// The effects to use and how much of each. The first that the client has is shown alone.
    pub choices: Vec<(Vec<u8>, f32)>,
    pub place: Vec3,
    pub direction: Option<Vec3>,
    /// What is shown when the client has none of them.
    pub plain: Option<PlainParticles>,
}

/// The particles of id's own engine, `R_RunParticleEffect`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlainParticles {
    /// A number of the palette.
    pub color: i32,
    pub count: i32,
}

/// Particles from one place to another.
#[derive(Clone, Debug, PartialEq)]
pub struct Trail {
    pub effect: Vec<u8>,
    pub start: Vec3,
    pub end: Vec3,
    /// How long the thing that leaves it took for the way.
    pub seconds: f32,
    /// The program's entity that leaves it, whose next trail goes on from this one. The world
    /// stands for none.
    pub entity: EdictNumber,
    pub plain: PlainTrail,
}

/// What a [`Trail`] is when the client does not have its effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlainTrail {
    #[default]
    Nothing,
    /// The trail of a bleeding thing, `TR_BLOOD`.
    Blood,
    /// Dots of any of `spread` colours of the palette from `first` on.
    Colors { first: i32, spread: i32 },
}

/// A mark on the walls near a place, `Surf_AddStain`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stain {
    pub place: Vec3,
    /// What is added to the red, green and blue of the light there.
    pub color: [i32; 3],
    pub radius: f32,
}

impl Stain {
    /// The mark of an explosion.
    const fn of_explosion(place: Vec3) -> Self {
        const RADIUS: f32 = 100.0;
        const COLOR: [i32; 3] = [-1; 3];
        Self {
            place,
            color: COLOR,
            radius: RADIUS,
        }
    }
}

/// What a model leaves behind it, such as a rocket's smoke.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelTrail {
    /// The file of the model.
    pub model: String,
    pub start: Vec3,
    pub end: Vec3,
    /// How long the model took for the way.
    pub seconds: f32,
    /// The server's entity that has the model, whose next trail goes on from this one.
    pub entity: EdictNumber,
}

/// Whether particles fall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fall {
    Floats,
    Falls,
}

/// Particles anywhere in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// `None` for the client's own for such a box, `te_cube` or `te_cube_g`.
    pub effect: Option<Vec<u8>>,
    pub corners: [Vec3; 2],
    /// The least and the most that each moves by.
    pub velocities: [Vec3; 2],
    pub count: f32,
    pub color: i32,
    pub fall: Fall,
    pub jitter: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    Rain,
    Snow,
}

/// Rain or snow in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub kind: WeatherKind,
    pub corners: [Vec3; 2],
    pub velocity: Vec3,
    pub count: f32,
    pub color: i32,
}

/// How the particles of a [`Scatter`] are spread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spread {
    /// Each flies some way between two.
    Between([Vec3; 2]),
    /// Each starts up to this far to each side.
    Box(Vec3),
    /// Each starts up to this far along each axis.
    Radius(f32),
}

/// The particles of Hexen II, `R_RunParticleEffect2` to `R_RunParticleEffect4`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scatter {
    pub place: Vec3,
    pub spread: Spread,
    pub color: i32,
    /// Which of Hexen II's kinds of particle.
    pub kind: i32,
    pub count: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeamKind {
    /// The shambler's, the thunderbolt's and the boss's lightning.
    Lightning1,
    Lightning2,
    Lightning3,
    /// The grappling hook's.
    Grapple,
}

/// A beam, which takes the place of the last one of the same entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub kind: BeamKind,
    /// The program's own entity. The world stands for none.
    pub entity: EdictNumber,
    pub start: Vec3,
    pub end: Vec3,
}

/// A light that goes out by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    pub place: Vec3,
    pub radius: f32,
    pub seconds: f32,
    /// How much smaller its radius gets in a second.
    pub decay: f32,
    pub color: Vec3,
    /// How much of each colour it loses in a second.
    pub fade: Vec3,
}

impl Flash {
    /// `CL_AllocDlight`: a white light.
    pub(in crate::fteqw) const fn new(place: Vec3, radius: f32, seconds: f32) -> Self {
        Self {
            place,
            radius,
            seconds,
            decay: 0.0,
            color: Vec3::splat(1.0),
            fade: Vec3::ZERO,
        }
    }
}

/// A sprite or a model that shows some of its frames and goes. A model also fades out.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelEffect {
    pub name: Vec<u8>,
    pub place: Vec3,
    pub first_frame: i32,
    /// How many frames it shows, 0 for all from the first on.
    pub frames: i32,
    /// Frames in a second.
    pub rate: f32,
}

impl ModelEffect {
    /// `CL_AllocExplosion`: the sprite `name` once from its first frame to its last.
    pub(in crate::fteqw) fn explosion(place: Vec3, name: &[u8]) -> Self {
        const RATE: f32 = 10.0;
        Self {
            name: name.to_vec(),
            place,
            first_frame: 0,
            frames: 0,
            rate: RATE,
        }
    }
}

/// The effects of explosions, and what they are shown by when the client has no such effect.
const EXPLOSION: &str = "TE_EXPLOSION";
const EXPLOSION_PLAIN: PlainParticles = PlainParticles {
    color: 107,
    count: 1024,
};
const EXPLOSION_SOUND: &[u8] = b"weapons/r_exp3.wav";
/// FTEQW plays this for the scrag's spike too.
const SPIKE_SOUND: &[u8] = b"hknight/hit.wav";
const EXPLOSION_DECAY: f32 = 300.0;
/// `r_explosionlight`: how large the light of an explosion is, from 0 for none to 1.
const EXPLOSION_LIGHT: &str = "r_explosionlight";

const GUNSHOT: &str = "TE_GUNSHOT";
const SPIKE: &str = "TE_SPIKE";
const SUPER_SPIKE: &str = "TE_SUPERSPIKE";
/// How many gunshots a spike is shown by, and a stronger one.
const SPIKE_SHOTS: f32 = 10.0;
const SUPER_SPIKE_SHOTS: f32 = 20.0;
const BLOOD: &str = "TE_BLOOD";
const QUAKEWORLD_BLOOD: &str = "TE_QWBLOOD";
const BLOOD_COLOR: i32 = 73;
/// How many plain particles a gunshot is, and one of the blood of a hit.
const SHOT_PARTICLES: f32 = 20.0;

const fn plain(color: i32, count: i32) -> Option<PlainParticles> {
    Some(PlainParticles { color, count })
}

impl Burst {
    pub(in crate::fteqw) fn at(
        place: Vec3,
        choices: &[(&str, f32)],
        plain: Option<PlainParticles>,
    ) -> Self {
        let owned = |(name, count): &(&str, f32)| (name.as_bytes().to_vec(), *count);
        Self {
            choices: choices.iter().map(owned).collect(),
            place,
            direction: None,
            plain,
        }
    }

    /// The same, with `name` tried before the others.
    pub(in crate::fteqw) fn or_first(mut self, name: &str) -> Self {
        self.choices.insert(0, (name.as_bytes().to_vec(), 1.0));
        self
    }

    fn gunshot(place: Vec3) -> Self {
        const COUNT: i32 = 20;
        Self::at(place, &[(GUNSHOT, 1.0)], plain(0, COUNT))
    }

    pub(in crate::fteqw) fn spike(place: Vec3) -> Self {
        const COUNT: i32 = 10;
        let choices = [(SPIKE, 1.0), (GUNSHOT, SPIKE_SHOTS)];
        Self::at(place, &choices, plain(0, COUNT))
    }

    pub(in crate::fteqw) fn super_spike(place: Vec3) -> Self {
        const COUNT: i32 = 20;
        let choices = [
            (SUPER_SPIKE, 1.0),
            (SPIKE, 2.0),
            (GUNSHOT, SUPER_SPIKE_SHOTS),
        ];
        Self::at(place, &choices, plain(0, COUNT))
    }

    pub(in crate::fteqw) fn explosion(place: Vec3) -> Self {
        Self::at(place, &[(EXPLOSION, 1.0)], Some(EXPLOSION_PLAIN))
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that shows an effect; `None` when it is another's.
    pub(super) fn client_effects(&mut self, function: Function) -> Option<Result<(), RunError>> {
        if let Some(done) = self.particles(function) {
            return Some(done);
        }
        if let Some(done) = self.flashes(function) {
            return Some(done);
        }
        self.shots(function)
    }

    /// Those that the program names, or describes itself.
    fn particles(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsParticleeffectnum => self.own_effect_number(),
            Function::CsParticleeffectquery => self.particleeffectquery(),
            Function::CsPointparticles => self.pointparticles(),
            Function::CsTrailparticles => self.trailparticles(),
            Function::CsBoxparticles => self.boxparticles(),
            Function::CsParticle => self.plain_particles(),
            Function::CsParticle2 => self.fly_between(),
            Function::CsParticle3 => self.start_in_box(),
            Function::CsParticle4 => self.start_around(),
            Function::ClEffect => self.model_effect(),
            Function::ClTeBloodshower => self.blood_in_box(),
            Function::ClTeParticlecube => self.cube_of_particles(),
            Function::ClTeParticlerain => self.falling(WeatherKind::Rain),
            Function::ClTeParticlesnow => self.falling(WeatherKind::Snow),
            _ => return None,
        })
    }

    /// Those with a light or a sound.
    fn flashes(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ClTeExplosion => self.explode(Burst::explosion),
            Function::ClTeExplosionquad => {
                self.explode(|place| Burst::explosion(place).or_first("te_explosionquad"))
            }
            Function::ClTeExplosionrgb => self.explode_in_color(),
            Function::ClTeExplosion2 => self.explode_in_range(),
            Function::ClTeTarexplosion => {
                self.show_and_play(&[("TE_TAREXPLOSION", 1.0)], None, EXPLOSION_SOUND)
            }
            Function::ClTeWizspike => {
                const WIZARD: Option<PlainParticles> = plain(20, 30);
                self.show_and_play(&[("TE_WIZSPIKE", 1.0)], WIZARD, SPIKE_SOUND)
            }
            Function::ClTeKnightspike => {
                const KNIGHT: Option<PlainParticles> = plain(226, 20);
                self.show_and_play(&[("TE_KNIGHTSPIKE", 1.0)], KNIGHT, SPIKE_SOUND)
            }
            Function::ClTeCustomflash => self.customflash(),
            Function::ClTeSmallflash => self.smallflash(),
            _ => return None,
        })
    }

    /// Those of shots, and the beams.
    fn shots(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ClTeGunshot => self.shot(&[GUNSHOT], 0),
            Function::ClTeBloodqw => self.shot(&[QUAKEWORLD_BLOOD, BLOOD], BLOOD_COLOR),
            Function::ClTeBlooddp => self.blood_spray(),
            Function::ClTeLightningblood => {
                const BLOOD: Option<PlainParticles> = plain(225, 50);
                self.show_at(|place| Burst::at(place, &[("TE_LIGHTNINGBLOOD", 1.0)], BLOOD))
            }
            Function::ClTeSpike => self.show_at(Burst::spike),
            Function::ClTeSuperspike => self.show_at(Burst::super_spike),
            Function::ClTeGunshotquad => {
                self.show_at(|place| Burst::gunshot(place).or_first("te_gunshotquad"))
            }
            Function::ClTeSpikequad => {
                self.show_at(|place| Burst::spike(place).or_first("te_spikequad"))
            }
            Function::ClTeSuperspikequad => {
                self.show_at(|place| Burst::super_spike(place).or_first("te_superspikequad"))
            }
            Function::ClTeLavasplash => {
                self.show_at(|place| Burst::at(place, &[("TE_LAVASPLASH", 1.0)], None))
            }
            Function::ClTeTeleport => {
                self.show_at(|place| Burst::at(place, &[("TE_TELEPORT", 1.0)], None))
            }
            Function::ClTePlasmaburn => {
                const PLASMA: Option<PlainParticles> = plain(15, 50);
                self.show_at(|place| Burst::at(place, &[("te_plasmaburn", 1.0)], PLASMA))
            }
            Function::ClTeSpark => self.sparks(),
            Function::ClTeFlamejet => self.flamejet(),
            Function::ClTeLightning1 => self.beam_of(BeamKind::Lightning1),
            Function::ClTeLightning2 => self.beam_of(BeamKind::Lightning2),
            Function::ClTeLightning3 => self.beam_of(BeamKind::Lightning3),
            Function::ClTeBeam => self.beam_of(BeamKind::Grapple),
            _ => return None,
        })
    }

    fn show_effect(&mut self, effect: Effect) -> Result<(), RunError> {
        self.world().show_effect(effect);
        Ok(())
    }

    /// Shows the burst that `make` has for the place of parameter 0.
    fn show_at(&mut self, make: impl FnOnce(Vec3) -> Burst) -> Result<(), RunError> {
        let place = self.point(0)?;
        self.show_effect(Effect::Burst(make(place)))
    }

    fn show_and_play(
        &mut self,
        choices: &[(&str, f32)],
        plain: Option<PlainParticles>,
        sound: &[u8],
    ) -> Result<(), RunError> {
        let place = self.point(0)?;
        self.show_effect(Effect::Burst(Burst::at(place, choices, plain)))?;
        self.world().play_sound(ClientSound::at(place, sound));
        Ok(())
    }

    /// `PF_cs_particleeffectnum` (CSM-15.1).
    fn own_effect_number(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let servers = &self.server.fteqw.particles;
        let mut named = servers.iter().take_while(|known| !known.is_empty());
        let number = named.position(|known| *known == name);
        if let Some(place) = number.and_then(|place| i32::try_from(place).ok()) {
            return self.give(int_to_float(place.saturating_add(1)));
        }
        let mut world = self.world();
        let own = &mut world.side().effects;
        let place = own.iter().position(|known| *known == name);
        let place = place.unwrap_or(own.len());
        let number = i32::try_from(place).unwrap_or(i32::MAX).saturating_add(1);
        if number >= MOST_EFFECTS {
            return self.give(0.0);
        }
        if place == own.len() {
            own.push(name);
        }
        self.give(int_to_float(number.saturating_neg()))
    }

    /// `PF_cs_particleeffectquery`.
    fn particleeffectquery(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        let text = if self.number_of(1)? == 0.0 {
            EffectText::Name
        } else {
            EffectText::Script
        };
        let mut world = self.world();
        let name = world.effect_name(number);
        let written = name.and_then(|name| world.side().devices.get().effect_text(&name, text));
        match written {
            Some(written) => self.give_text(written),
            None => self.give_int(0),
        }
    }

    fn pointparticles(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        let place = self.point(1)?;
        let direction = if self.call().argc() > 2 {
            self.point(2)?
        } else {
            Vec3::ZERO
        };
        let count = self.optional(PARM3)?.unwrap_or(1.0);
        let Some(name) = self.world().effect_name(number) else {
            return Ok(());
        };
        self.show_effect(Effect::Burst(Burst {
            choices: vec![(name, count)],
            place,
            direction: Some(direction),
            plain: None,
        }))
    }

    /// `PF_cs_trailparticles` (CSM-15.4).
    fn trailparticles(&mut self) -> Result<(), RunError> {
        let is_entity = (0..MOST_ENTITIES).contains(&self.whole(1)?);
        let (number, entity) = if is_entity {
            (self.int_of(0)?, self.entity(1)?)
        } else {
            (self.int_of(1)?, self.entity(0)?)
        };
        let (start, end) = (self.point(2)?, self.point(PARM3)?);
        let mut world = self.world();
        let seconds = world.side().frame.frame_time;
        let Some(effect) = world.effect_name(number) else {
            return Ok(());
        };
        self.show_effect(Effect::Trail(Trail {
            effect,
            start,
            end,
            seconds: double_to_float(seconds),
            entity: EdictNumber::new(entity),
            plain: PlainTrail::Nothing,
        }))
    }

    /// `PF_cs_boxparticles` (CSM-15.5).
    fn boxparticles(&mut self) -> Result<(), RunError> {
        const AS_TRAIL: i32 = 128;
        let number = self.int_of(0)?;
        let corners = [self.point(2)?, self.point(PARM3)?];
        let velocities = [self.point(PARM4)?, self.point(PARM5)?];
        let count = self.number_of(PARM6)?;
        let flags = if self.call().argc() > PARM7 {
            self.int_of(PARM7)?
        } else {
            0
        };
        let effect = self.world().effect_name(number);
        if flags & AS_TRAIL == 0 {
            self.show_effect(Effect::Cube(Cube {
                effect,
                corners,
                velocities,
                count,
                color: 0,
                fall: Fall::Falls,
                jitter: 0.0,
            }))?;
        } else if let Some(effect) = effect {
            let [start, end] = corners;
            self.show_effect(Effect::Trail(Trail {
                effect,
                start,
                end,
                seconds: 1.0,
                entity: EdictNumber::WORLD,
                plain: PlainTrail::Nothing,
            }))?;
        }
        let others = flags & !AS_TRAIL;
        if others != 0 {
            self.world().warn_of_flags(others)?;
        }
        Ok(())
    }

    /// `PF_cs_particle`, which takes the colour for the count too (CSM-15.6).
    fn plain_particles(&mut self) -> Result<(), RunError> {
        let (place, direction) = (self.point(0)?, self.point(1)?);
        let color = self.int_of(2)?;
        self.show_effect(Effect::Burst(Burst {
            choices: Vec::new(),
            place,
            direction: Some(direction),
            plain: plain(color, color),
        }))
    }

    /// The particles of Hexen II whose colour, kind and count start at parameter `first`.
    fn scatter(&mut self, spread: Spread, [color, kind, count]: [u16; 3]) -> Result<(), RunError> {
        let scatter = Scatter {
            place: self.point(0)?,
            spread,
            color: self.int_of(color)?,
            kind: self.int_of(kind)?,
            count: self.int_of(count)?,
        };
        self.show_effect(Effect::Scatter(scatter))
    }

    fn fly_between(&mut self) -> Result<(), RunError> {
        let spread = Spread::Between([self.point(1)?, self.point(2)?]);
        self.scatter(spread, [PARM3, PARM4, PARM5])
    }

    fn start_in_box(&mut self) -> Result<(), RunError> {
        let spread = Spread::Box(self.point(1)?);
        self.scatter(spread, [2, PARM3, PARM4])
    }

    fn start_around(&mut self) -> Result<(), RunError> {
        let spread = Spread::Radius(self.number_of(1)?);
        self.scatter(spread, [2, PARM3, PARM4])
    }

    /// `PF_cl_effect`.
    fn model_effect(&mut self) -> Result<(), RunError> {
        let model = ModelEffect {
            place: self.point(0)?,
            name: self.text(1)?,
            first_frame: self.int_of(2)?,
            frames: self.int_of(PARM3)?,
            rate: self.number_of(PARM4)?,
        };
        let name = String::from_utf8_lossy(&model.name).into_owned();
        let mut world = self.world();
        if world.game_file(&name).is_none() {
            let text = format!("PF_cl_effect: Couldn't load model {name}\n");
            return world.con_printf(text.as_bytes());
        }
        self.show_effect(Effect::Model(model))
    }

    fn blood_in_box(&mut self) -> Result<(), RunError> {
        let corners = [self.point(0)?, self.point(1)?];
        let velocity = Vec3::ZERO.with_z(-self.number_of(2)?);
        let cube = Cube {
            effect: Some(b"te_bloodshower".to_vec()),
            corners,
            velocities: [velocity; 2],
            count: self.number_of(PARM3)?,
            color: 0,
            fall: Fall::Floats,
            jitter: 0.0,
        };
        self.show_effect(Effect::Cube(cube))
    }

    fn cube_of_particles(&mut self) -> Result<(), RunError> {
        let cube = Cube {
            effect: None,
            corners: [self.point(0)?, self.point(1)?],
            velocities: [self.point(2)?; 2],
            count: self.number_of(PARM3)?,
            color: self.int_of(PARM4)?,
            fall: if self.int_of(PARM5)? == 0 {
                Fall::Floats
            } else {
                Fall::Falls
            },
            jitter: self.number_of(PARM6)?,
        };
        self.show_effect(Effect::Cube(cube))
    }

    fn falling(&mut self, kind: WeatherKind) -> Result<(), RunError> {
        let weather = Weather {
            kind,
            corners: [self.point(0)?, self.point(1)?],
            velocity: self.point(2)?,
            count: self.number_of(PARM3)?,
            color: self.int_of(PARM4)?,
        };
        self.show_effect(Effect::Weather(weather))
    }

    /// An explosion at parameter 0 with a flash, a mark on the walls and a sound (CSM-15.8).
    fn explode(&mut self, make: impl FnOnce(Vec3) -> Burst) -> Result<(), RunError> {
        const COLOR: Vec3 = Vec3::new(0.2, 0.155, 0.05);
        const FADE: Vec3 = Vec3::new(0.196, 0.23, 0.12);
        let place = self.point(0)?;
        self.show_effect(Effect::Burst(make(place)))?;
        self.show_effect(Effect::Stain(Stain::of_explosion(place)))?;
        self.flash_of_explosion(place, 1.0, |flash| Flash {
            color: COLOR,
            fade: FADE,
            ..flash
        });
        self.world()
            .play_sound(ClientSound::at(place, EXPLOSION_SOUND));
        Ok(())
    }

    fn explode_in_color(&mut self) -> Result<(), RunError> {
        const SHARE: f32 = 0.4;
        let (place, color) = (self.point(0)?, self.point(1)?);
        self.show_effect(Effect::Burst(Burst::explosion(place)))?;
        self.show_effect(Effect::Stain(Stain::of_explosion(place)))?;
        self.flash_of_explosion(place, HALF, |flash| Flash {
            color: color * SHARE,
            ..flash
        });
        self.world()
            .play_sound(ClientSound::at(place, EXPLOSION_SOUND));
        Ok(())
    }

    /// `PF_cl_te_explosion2`: one whose particles have some of the palette's colours.
    fn explode_in_range(&mut self) -> Result<(), RunError> {
        const RADIUS: f32 = 350.0;
        let place = self.point(0)?;
        let (first, count) = (self.int_of(1)?, self.int_of(2)?);
        let effect = format!("TE_EXPLOSION2_{first}_{count}");
        let choices = [(effect.as_str(), 1.0), (EXPLOSION, 1.0)];
        self.show_effect(Effect::Burst(Burst::at(place, &choices, None)))?;
        self.flash_of_explosion(place, HALF, |flash| Flash {
            radius: RADIUS,
            ..flash
        });
        self.world()
            .play_sound(ClientSound::at(place, EXPLOSION_SOUND));
        Ok(())
    }

    /// The light of an explosion, as `change` has it, unless the player wants none.
    fn flash_of_explosion(
        &mut self,
        place: Vec3,
        seconds: f32,
        change: impl FnOnce(Flash) -> Flash,
    ) {
        const LEAST: f32 = 150.0;
        const MORE: f32 = 200.0;
        let mut world = self.world();
        let light = world.setting_named(EXPLOSION_LIGHT, 1.0).clamp(0.0, 1.0);
        if light > 0.0 {
            world.show_effect(Effect::Flash(change(Flash {
                decay: EXPLOSION_DECAY,
                ..Flash::new(place, light.mul_add(MORE, LEAST), seconds)
            })));
        }
    }

    fn customflash(&mut self) -> Result<(), RunError> {
        let (place, radius, seconds) = (self.point(0)?, self.number_of(1)?, self.number_of(2)?);
        let color = self.point(PARM3)?;
        self.show_effect(Effect::Flash(Flash {
            decay: radius / seconds,
            color: color * HALF,
            ..Flash::new(place, radius, seconds)
        }))
    }

    fn smallflash(&mut self) -> Result<(), RunError> {
        const RADIUS: f32 = 200.0;
        const SECONDS: f32 = 0.2;
        const DECAY: f32 = 1000.0;
        let place = self.point(0)?;
        self.show_effect(Effect::Flash(Flash {
            decay: DECAY,
            color: Vec3::splat(2.0),
            ..Flash::new(place, RADIUS, SECONDS)
        }))
    }

    /// A shot at parameter 0, as many times as parameter 1 says when it is there.
    fn shot(&mut self, effects: &[&str], color: i32) -> Result<(), RunError> {
        let place = self.point(0)?;
        let times = self.optional(1)?.unwrap_or(1.0);
        let choices: Vec<_> = effects.iter().map(|name| (*name, times)).collect();
        let count = float_to_int(SHOT_PARTICLES * times);
        self.show_effect(Effect::Burst(Burst::at(
            place,
            &choices,
            plain(color, count),
        )))
    }

    fn blood_spray(&mut self) -> Result<(), RunError> {
        let (place, direction, times) = (self.point(0)?, self.point(1)?, self.number_of(2)?);
        let count = float_to_int(SHOT_PARTICLES * times);
        let choices = [(BLOOD, times), (QUAKEWORLD_BLOOD, times)];
        self.show_effect(Effect::Burst(Burst {
            direction: Some(direction),
            ..Burst::at(place, &choices, plain(BLOOD_COLOR, count))
        }))
    }

    fn sparks(&mut self) -> Result<(), RunError> {
        let (place, direction, count) = (self.point(0)?, self.point(1)?, self.number_of(2)?);
        self.show_effect(Effect::Burst(Burst {
            direction: Some(direction),
            ..Burst::at(place, &[("TE_SPARK", count)], None)
        }))
    }

    /// `PF_cl_te_flamejet`, which reads the server's message and not its parameters (CSM-15.7).
    fn flamejet(&mut self) -> Result<(), RunError> {
        const COLOR: i32 = 232;
        let mut world = self.world();
        let (place, velocity, count) = world.side().incoming.read(|message| {
            let mut point = || Vec3::new(message.coord(), message.coord(), message.coord());
            let (place, velocity) = (point(), point());
            (place, velocity, message.byte())
        });
        let amount = int_to_float(count);
        self.show_effect(Effect::Burst(Burst {
            direction: Some(velocity),
            ..Burst::at(place, &[("TE_FLAMEJET", amount)], plain(COLOR, count))
        }))
    }

    fn beam_of(&mut self, kind: BeamKind) -> Result<(), RunError> {
        let beam = Beam {
            kind,
            entity: EdictNumber::new(self.entity(0)?),
            start: self.point(1)?,
            end: self.point(2)?,
        };
        self.show_effect(Effect::Beam(beam))
    }
}

impl ServerCall<'_, '_, '_> {
    /// Has the client show `effect`, after those that the program asked for before.
    pub(super) fn show_effect(&mut self, effect: Effect) {
        self.side().asked.effects.push(effect);
    }

    /// `CL_TranslateParticleFromServer`: the name of effect `number`, which is the server's when it
    /// is above 0 and the program's own when it is below (CSM-15.1).
    fn effect_name(&mut self, number: i32) -> Option<Vec<u8>> {
        let place = usize::try_from(number.unsigned_abs())
            .ok()?
            .checked_sub(1)?;
        let names = if number > 0 {
            &self.server.fteqw.particles
        } else {
            &self.side().effects
        };
        names.get(place).filter(|name| !name.is_empty()).cloned()
    }

    /// Says, once a second at most, that `boxparticles` does not know `flags`.
    fn warn_of_flags(&mut self, flags: i32) -> Result<(), RunError> {
        let side = self.side();
        let now = side.frame.now;
        let is_soon = side
            .flags_warned
            .is_some_and(|last| last <= now && last >= now - 1.0);
        if is_soon {
            return Ok(());
        }
        side.flags_warned = Some(now);
        let text = format!("PF_cs_boxparticles: flags & {flags:x} is not supported\n");
        self.con_dprintf(text.as_bytes())
    }
}

impl Server {
    /// The server gives its particle effect of number `number`, from 1 on, the name `name`.
    pub(super) fn learn_effect(&mut self, number: usize, name: &[u8]) {
        let Some(place) = number.checked_sub(1) else {
            return;
        };
        let names = &mut self.fteqw.particles;
        if names.len() < number {
            names.resize(number, Vec::new());
        }
        if let Some(kept) = names.get_mut(place) {
            name.clone_into(kept);
        }
    }
}
