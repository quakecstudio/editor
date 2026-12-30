// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseTEnt, CL_ParseBeam

//! The temporary entities as FTEQW's client shows them (FTENET-7).

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::int_to_float;
use qs_units::Vec3;

use super::MessageError;
use crate::HALF;
use crate::fteqw::client_program::{
    Beam, BeamKind, Burst, ClientSound, Cube, Effect, Fall, Flash, ModelEffect, PlainParticles,
    PlainTrail, Stain, Trail, Weather, WeatherKind,
};
use crate::fteqw::setting_values::SettingValues;
use crate::reading::Reader;

const EXPLOSION_SOUND: &[u8] = b"weapons/r_exp3.wav";
const EXPLOSION_SPRITE: &[u8] = b"progs/s_explod.spr";
/// The radius that the light of an explosion loses in a second.
const EXPLOSION_DECAY: f32 = 300.0;
/// The marks of a shot and of an explosion.
const SHOT_MARK: [i32; 3] = [-10; 3];
const BYTE: f32 = 255.0;
const DENSITY_FADE: f32 = 1024.0;
const EXPLOSION_COLOR: Vec3 = Vec3::new(4.0, 2.0, 0.5);
const EXPLOSION_FADE: Vec3 = Vec3::new(0.784, 0.92, 0.48);
const BLOOD_COLOR: i32 = 73;
/// What is drawn when the player's particles have none of an effect's names.
const PLAIN_WIZARD_SPIKE: PlainParticles = PlainParticles {
    color: 20,
    count: 30,
};
const PLAIN_KNIGHT_SPIKE: PlainParticles = PlainParticles {
    color: 226,
    count: 20,
};
const PLAIN_BULLET: PlainParticles = PlainParticles {
    color: 0,
    count: 10,
};
const PLAIN_SUPER_BULLET: PlainParticles = PlainParticles {
    color: 0,
    count: 20,
};
const PLAIN_LIGHTNING_BLOOD: PlainParticles = PlainParticles {
    color: 225,
    count: 50,
};
const PLAIN_PLASMA: PlainParticles = PlainParticles {
    color: 15,
    count: 50,
};
const PLAIN_NEX_BEAM: PlainTrail = PlainTrail::Colors {
    first: 15,
    spread: 0,
};
const PLAIN_RAIL: PlainTrail = PlainTrail::Colors {
    first: 208,
    spread: 8,
};

/// What of the player's settings changes how a server's effects look.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectSettings {
    /// `r_explosionlight`: how large the light of an explosion is, from 0 for none to 1.
    pub explosion_light: f32,
    /// `r_explosionlight_colour` and `r_explosionlight_fade`.
    pub explosion_color: Vec3,
    pub explosion_fade: Vec3,
    pub explosion_sprite: ExplosionSprite,
    /// `cl_staticsounds`: how loud the sounds are that a map has always.
    pub static_sounds: f32,
    /// `cl_part_density_fade_start` and `cl_part_density_fade`: how far away the particles of a
    /// server's program begin to be fewer, and over how far each particle is lost. 0 loses none.
    pub density_fade_start: f32,
    pub density_fade: f32,
}

/// `cl_expsprite`: whether an explosion has a sprite in its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExplosionSprite {
    #[default]
    Shown,
    Hidden,
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            explosion_light: 1.0,
            explosion_color: EXPLOSION_COLOR,
            explosion_fade: EXPLOSION_FADE,
            explosion_sprite: ExplosionSprite::Shown,
            static_sounds: 1.0,
            density_fade_start: DENSITY_FADE,
            density_fade: DENSITY_FADE,
        }
    }
}

impl EffectSettings {
    /// The settings that `cvars` has, each of them as FTEQW starts with it when it is not there.
    #[must_use]
    pub fn of(cvars: &Cvars) -> Self {
        let otherwise = Self::default();
        let values = SettingValues(cvars);
        let number = |name, otherwise| values.number(name, otherwise);
        let color = |name, otherwise: Vec3| Vec3::from(values.numbers(name, otherwise.get()));
        Self {
            explosion_light: number("r_explosionlight", otherwise.explosion_light).clamp(0.0, 1.0),
            explosion_color: color("r_explosionlight_colour", otherwise.explosion_color),
            explosion_fade: color("r_explosionlight_fade", otherwise.explosion_fade),
            explosion_sprite: if values.is_on("cl_expsprite") {
                ExplosionSprite::Shown
            } else {
                ExplosionSprite::Hidden
            },
            static_sounds: number("cl_staticsounds", otherwise.static_sounds),
            density_fade_start: number("cl_part_density_fade_start", otherwise.density_fade_start),
            density_fade: number("cl_part_density_fade", otherwise.density_fade),
        }
    }
}

/// `TE_*`, as QuakeWorld's servers number them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Spike,
    SuperSpike,
    Gunshots,
    Explosion,
    TarExplosion,
    Lightning1,
    Lightning2,
    WizardSpike,
    KnightSpike,
    Lightning3,
    LavaSplash,
    Teleport,
    Blood,
    LightningBlood,
    Bullet,
    SuperBullet,
    NehahraExplosion,
    RailTrail,
    /// Of Nehahra's, which has the name of a model before the beam.
    ModelBeam,
    Beam,
    ColoredExplosion,
    PlainExplosion,
    Gunshot,
    BloodSpray,
    Spark,
    BloodShower,
    LitExplosion,
    ParticleCube,
    Rain,
    Snow,
    GunshotQuad,
    SpikeQuad,
    SuperSpikeQuad,
    ExplosionQuad,
    SmallFlash,
    CustomFlash,
    FlameJet,
    PlasmaBurn,
    NexBeam,
    Smoke,
    BigExplosion,
    PlasmaHit,
}

impl Kind {
    /// The kind that `number` is in the messages of `form`.
    const fn of(number: u8, form: Game) -> Option<Self> {
        match form {
            Game::Quake | Game::Hexen2 => match number {
                2 => return Some(Self::Gunshot),
                3 => return Some(Self::PlainExplosion),
                12 => return Some(Self::ColoredExplosion),
                13 => return Some(Self::Beam),
                15 => return Some(Self::RailTrail),
                17 => return Some(Self::ModelBeam),
                20 => return Some(Self::Explosion),
                21 => return Some(Self::Gunshots),
                _ => {}
            },
            Game::QuakeWorld => {}
        }
        Some(match number {
            0 => Self::Spike,
            1 => Self::SuperSpike,
            2 => Self::Gunshots,
            3 => Self::Explosion,
            4 => Self::TarExplosion,
            5 => Self::Lightning1,
            6 => Self::Lightning2,
            7 => Self::WizardSpike,
            8 => Self::KnightSpike,
            9 => Self::Lightning3,
            10 => Self::LavaSplash,
            11 => Self::Teleport,
            12 => Self::Blood,
            13 => Self::LightningBlood,
            14 => Self::Bullet,
            15 => Self::SuperBullet,
            16 => Self::NehahraExplosion,
            17 => Self::RailTrail,
            18 => Self::Beam,
            19 => Self::ColoredExplosion,
            20 => Self::PlainExplosion,
            21 => Self::Gunshot,
            50 => Self::BloodSpray,
            51 => Self::Spark,
            52 => Self::BloodShower,
            53 => Self::LitExplosion,
            54 => Self::ParticleCube,
            55 => Self::Rain,
            56 => Self::Snow,
            57 => Self::GunshotQuad,
            58 => Self::SpikeQuad,
            59 => Self::SuperSpikeQuad,
            70 => Self::ExplosionQuad,
            72 => Self::SmallFlash,
            73 => Self::CustomFlash,
            74 => Self::FlameJet,
            75 => Self::PlasmaBurn,
            76 => Self::NexBeam,
            77 => Self::Smoke,
            78 => Self::BigExplosion,
            79 => Self::PlasmaHit,
            _ => return None,
        })
    }
}

/// Reads the temporary entities of a message.
pub(super) struct Tents<'t, 'm> {
    pub(super) message: &'t mut Reader<'m>,
    pub(super) settings: &'t EffectSettings,
    /// C's `rand`.
    pub(super) rand: &'t mut dyn FnMut() -> i32,
}

impl Tents<'_, '_> {
    /// `CL_ParseTEnt`: the effects of a temporary entity in the messages of `form`.
    pub(super) fn read(&mut self, form: Game) -> Result<Vec<Effect>, MessageError> {
        let number = self.message.byte();
        let kind = u8::try_from(number)
            .ok()
            .and_then(|number| Kind::of(number, form));
        kind.map(|kind| self.effects(kind))
            .ok_or(MessageError::TempEntity(number))
    }

    fn effects(&mut self, kind: Kind) -> Vec<Effect> {
        match kind {
            Kind::Spike
            | Kind::SuperSpike
            | Kind::Bullet
            | Kind::SuperBullet
            | Kind::SpikeQuad
            | Kind::SuperSpikeQuad
            | Kind::WizardSpike
            | Kind::KnightSpike => self.spike(kind),
            Kind::Gunshots | Kind::Gunshot | Kind::GunshotQuad => self.gunshot(kind),
            Kind::Blood | Kind::LightningBlood | Kind::BloodSpray | Kind::BloodShower => {
                self.blood(kind)
            }
            Kind::Explosion
            | Kind::PlainExplosion
            | Kind::ExplosionQuad
            | Kind::TarExplosion
            | Kind::ColoredExplosion
            | Kind::NehahraExplosion
            | Kind::LitExplosion
            | Kind::BigExplosion => self.explosion(kind),
            Kind::Lightning1 => vec![self.beam(BeamKind::Lightning1)],
            Kind::Lightning2 => vec![self.beam(BeamKind::Lightning2)],
            Kind::Lightning3 => vec![self.beam(BeamKind::Lightning3)],
            Kind::Beam => vec![self.beam(BeamKind::Grapple)],
            Kind::ModelBeam => {
                self.message.string();
                vec![self.beam(BeamKind::Lightning2)]
            }
            Kind::RailTrail | Kind::NexBeam => vec![self.trail(kind)],
            Kind::SmallFlash | Kind::CustomFlash => vec![Effect::Flash(self.flash(kind))],
            Kind::ParticleCube => vec![self.cube()],
            Kind::Rain => vec![self.weather(WeatherKind::Rain)],
            Kind::Snow => vec![self.weather(WeatherKind::Snow)],
            Kind::LavaSplash
            | Kind::Teleport
            | Kind::Spark
            | Kind::FlameJet
            | Kind::PlasmaBurn
            | Kind::Smoke
            | Kind::PlasmaHit => self.splash(kind),
        }
    }

    fn spike(&mut self, kind: Kind) -> Vec<Effect> {
        const SPIKE_MARK: f32 = 20.0;
        const WIZARD_MARK: [i32; 3] = [-10, 0, -10];
        const BULLETS: f32 = 10.0;
        let place = self.message.coords();
        let (burst, sound) = match kind {
            Kind::WizardSpike => {
                let plain = PLAIN_WIZARD_SPIKE;
                let burst = Burst::at(place, &[("TE_WIZSPIKE", 1.0)], Some(plain));
                (burst, b"wizard/hit.wav".as_slice())
            }
            Kind::KnightSpike => {
                let plain = PLAIN_KNIGHT_SPIKE;
                let burst = Burst::at(place, &[("TE_KNIGHTSPIKE", 1.0)], Some(plain));
                (burst, b"hknight/hit.wav".as_slice())
            }
            Kind::Bullet => {
                let plain = PLAIN_BULLET;
                let choices = [("TE_BULLET", 1.0), ("TE_GUNSHOT", BULLETS)];
                (Burst::at(place, &choices, Some(plain)), self.ricochet())
            }
            Kind::SuperBullet => {
                let plain = PLAIN_SUPER_BULLET;
                let choices = [
                    ("TE_SUPERBULLET", 1.0),
                    ("TE_BULLET", 2.0),
                    ("TE_GUNSHOT", BULLETS + BULLETS),
                ];
                (Burst::at(place, &choices, Some(plain)), self.ricochet())
            }
            Kind::SuperSpike => (Burst::super_spike(place), self.ricochet()),
            Kind::SpikeQuad => (
                Burst::spike(place).or_first("TE_SPIKEQUAD"),
                self.ricochet(),
            ),
            Kind::SuperSpikeQuad => (
                Burst::super_spike(place).or_first("TE_SUPERSPIKEQUAD"),
                self.ricochet(),
            ),
            _ => (Burst::spike(place), self.ricochet()),
        };
        let color = if kind == Kind::WizardSpike {
            WIZARD_MARK
        } else {
            SHOT_MARK
        };
        vec![
            stain(place, color, SPIKE_MARK),
            Effect::Burst(burst),
            Effect::Sound(ClientSound::at(place, sound)),
        ]
    }

    /// The sound of a nail that hits a wall.
    fn ricochet(&mut self) -> &'static [u8] {
        /// One in this many does not simply tink.
        const RARE: i32 = 5;
        const SOUNDS: i32 = 3;
        if (self.rand)().checked_rem(RARE) != Some(0) {
            return b"weapons/tink1.wav";
        }
        match (self.rand)() & SOUNDS {
            1 => b"weapons/ric1.wav",
            2 => b"weapons/ric2.wav",
            _ => b"weapons/ric3.wav",
        }
    }

    fn gunshot(&mut self, kind: Kind) -> Vec<Effect> {
        const PARTICLES: i32 = 20;
        const MARK: f32 = 20.0;
        let count = if kind == Kind::Gunshots {
            self.message.byte()
        } else {
            1
        };
        let place = self.message.coords();
        let plain = PlainParticles {
            color: 0,
            count: PARTICLES.wrapping_mul(count),
        };
        let burst = Burst::at(place, &[("TE_GUNSHOT", int_to_float(count))], Some(plain));
        let burst = if kind == Kind::GunshotQuad {
            burst.or_first("TE_GUNSHOTQUAD")
        } else {
            burst
        };
        vec![stain(place, SHOT_MARK, MARK), Effect::Burst(burst)]
    }

    fn blood(&mut self, kind: Kind) -> Vec<Effect> {
        const PARTICLES: i32 = 20;
        const MARK: ([i32; 3], f32) = ([0, -10, -10], 40.0);
        const LIGHTNING_MARK: ([i32; 3], f32) = ([1, -10, -10], 20.0);
        match kind {
            Kind::LightningBlood => {
                let place = self.message.coords();
                let plain = PLAIN_LIGHTNING_BLOOD;
                let burst = Burst::at(place, &[("TE_LIGHTNINGBLOOD", 1.0)], Some(plain));
                let (color, radius) = LIGHTNING_MARK;
                vec![stain(place, color, radius), Effect::Burst(burst)]
            }
            Kind::BloodSpray => {
                vec![Effect::Burst(self.thrown("TE_BLOOD"))]
            }
            Kind::BloodShower => {
                let corners = [self.message.coords(), self.message.coords()];
                let velocity = Vec3::ZERO.with_z(-self.message.coord());
                vec![Effect::Cube(Cube {
                    effect: Some(b"te_bloodshower".to_vec()),
                    corners,
                    velocities: [velocity; 2],
                    count: int_to_float(self.message.short()),
                    color: 0,
                    fall: Fall::Floats,
                    jitter: 0.0,
                })]
            }
            _ => {
                let count = self.message.byte();
                let place = self.message.coords();
                let times = int_to_float(count);
                let plain = PlainParticles {
                    color: BLOOD_COLOR,
                    count: PARTICLES.wrapping_mul(count),
                };
                let choices = [("TE_BLOOD", times), ("TE_QWBLOOD", times)];
                let (color, radius) = MARK;
                vec![
                    stain(place, color, radius),
                    Effect::Burst(Burst::at(place, &choices, Some(plain))),
                ]
            }
        }
    }

    /// The effect `name` with a direction of three bytes and a count.
    fn thrown(&mut self, name: &str) -> Burst {
        let place = self.message.coords();
        let mut part = || int_to_float(self.message.char());
        let direction = Vec3::new(part(), part(), part());
        let count = int_to_float(self.message.byte());
        Burst {
            direction: Some(direction),
            ..Burst::at(place, &[(name, count)], None)
        }
    }

    fn explosion(&mut self, kind: Kind) -> Vec<Effect> {
        const MARK: ([i32; 3], f32) = ([-1; 3], 100.0);
        let place = self.message.coords();
        let mut effects = vec![Effect::Burst(self.blast(kind, place))];
        let (color, radius) = MARK;
        effects.extend(match kind {
            Kind::TarExplosion | Kind::ColoredExplosion => None,
            _ => Some(stain(place, color, radius)),
        });
        let light = self.explosion_light(kind, place);
        if self.settings.explosion_light > 0.0 {
            effects.extend(light.map(Effect::Flash));
        }
        effects.push(Effect::Sound(ClientSound::at(place, EXPLOSION_SOUND)));
        if matches!(kind, Kind::Explosion | Kind::ExplosionQuad)
            && self.settings.explosion_sprite == ExplosionSprite::Shown
        {
            effects.push(Effect::Model(ModelEffect::explosion(
                place,
                EXPLOSION_SPRITE,
            )));
        }
        effects
    }

    fn blast(&mut self, kind: Kind, place: Vec3) -> Burst {
        match kind {
            Kind::ExplosionQuad => Burst::explosion(place).or_first("TE_EXPLOSIONQUAD"),
            Kind::BigExplosion => Burst::explosion(place).or_first("TE_TEI_BIGEXPLOSION"),
            Kind::TarExplosion => Burst::at(place, &[("TE_TAREXPLOSION", 1.0)], None),
            Kind::ColoredExplosion => {
                let (first, count) = (self.message.byte(), self.message.byte());
                let name = format!("TE_EXPLOSION2_{first}_{count}");
                Burst::at(place, &[(&name, 1.0), ("TE_EXPLOSION", 1.0)], None)
            }
            _ => Burst::explosion(place),
        }
    }

    fn explosion_light(&mut self, kind: Kind, place: Vec3) -> Option<Flash> {
        const LEAST: f32 = 150.0;
        const MORE: f32 = 200.0;
        const USUAL_SECONDS: f32 = 0.75;
        const QUAD_COLOR: Vec3 = Vec3::new(4.0, 2.0, 0.5);
        const QUAD_FADE: Vec3 = Vec3::new(0.196, 0.23, 0.12);
        const COLORED_RADIUS: f32 = 350.0;
        const LIT_SHARE: f32 = 0.4;
        const BIG: f32 = 500.0;
        const BIG_COLOR: Vec3 = Vec3::new(2.0, 1.5, 0.75);
        let radius = self.settings.explosion_light.mul_add(MORE, LEAST);
        let decaying = |radius: f32, seconds: f32| Flash {
            decay: EXPLOSION_DECAY,
            ..Flash::new(place, radius, seconds)
        };
        Some(match kind {
            Kind::TarExplosion => return None,
            Kind::ExplosionQuad => Flash {
                color: QUAD_COLOR,
                fade: QUAD_FADE,
                ..decaying(radius, 1.0)
            },
            Kind::ColoredExplosion => decaying(COLORED_RADIUS, HALF),
            Kind::LitExplosion => {
                let mut part = || int_to_float(self.message.byte()) / BYTE;
                let color = Vec3::new(part(), part(), part());
                Flash {
                    color: color * LIT_SHARE,
                    ..decaying(radius, HALF)
                }
            }
            Kind::NehahraExplosion => Flash {
                color: self.message.coords() * LIT_SHARE,
                ..decaying(radius, HALF)
            },
            Kind::BigExplosion => Flash {
                decay: BIG,
                color: BIG_COLOR,
                ..Flash::new(place, BIG * self.settings.explosion_light, 1.0)
            },
            _ => Flash {
                decay: radius + radius,
                color: self.settings.explosion_color,
                fade: self.settings.explosion_fade,
                ..Flash::new(place, radius, USUAL_SECONDS)
            },
        })
    }

    /// `CL_ParseBeam`.
    fn beam(&mut self, kind: BeamKind) -> Effect {
        let entity = usize::try_from(self.message.entity()).unwrap_or(0);
        Effect::Beam(Beam {
            kind,
            entity: EdictNumber::new(entity),
            start: self.message.coords(),
            end: self.message.coords(),
        })
    }

    fn trail(&mut self, kind: Kind) -> Effect {
        let (start, end) = (self.message.coords(), self.message.coords());
        let (effect, plain) = if kind == Kind::NexBeam {
            // What follows says nothing: "sigh...".
            self.message.coords();
            let plain = PLAIN_NEX_BEAM;
            (b"te_nexbeam".to_vec(), plain)
        } else {
            let plain = PLAIN_RAIL;
            (b"TE_RAILTRAIL".to_vec(), plain)
        };
        Effect::Trail(Trail {
            effect,
            start,
            end,
            seconds: 1.0,
            entity: EdictNumber::WORLD,
            plain,
        })
    }

    fn flash(&mut self, kind: Kind) -> Flash {
        const SMALL: (f32, f32, f32) = (200.0, 0.2, 1000.0);
        const RADIUS_STEP: f32 = 8.0;
        const PARTS: f32 = 256.0;
        const COLOR_STEPS: Vec3 = Vec3::new(127.0, 127.5, 127.0);
        let place = self.message.coords();
        if kind == Kind::SmallFlash {
            let (radius, seconds, decay) = SMALL;
            return Flash {
                decay,
                color: Vec3::splat(2.0),
                ..Flash::new(place, radius, seconds)
            };
        }
        let radius = int_to_float(self.message.byte()) * RADIUS_STEP;
        let seconds = (int_to_float(self.message.byte()) + 1.0) / PARTS;
        let color = COLOR_STEPS.map(|steps| int_to_float(self.message.byte()) / steps);
        Flash {
            decay: radius / seconds,
            color,
            ..Flash::new(place, radius, seconds)
        }
    }

    fn cube(&mut self) -> Effect {
        let corners = [self.message.coords(), self.message.coords()];
        let velocity = self.message.coords();
        Effect::Cube(Cube {
            effect: None,
            corners,
            velocities: [velocity; 2],
            count: int_to_float(self.message.short()),
            color: self.message.byte(),
            fall: if self.message.byte() == 0 {
                Fall::Floats
            } else {
                Fall::Falls
            },
            // FTEQW keeps it as a whole number.
            jitter: self.message.coord().trunc(),
        })
    }

    fn weather(&mut self, kind: WeatherKind) -> Effect {
        Effect::Weather(Weather {
            kind,
            corners: [self.message.coords(), self.message.coords()],
            velocity: self.message.coords(),
            count: int_to_float(i32::from(self.message.unsigned_short())),
            color: self.message.byte(),
        })
    }

    /// The ones that are only particles.
    fn splash(&mut self, kind: Kind) -> Vec<Effect> {
        const PLASMA_MARK: f32 = 30.0;
        const FLAME: i32 = 232;
        if kind == Kind::Spark {
            return vec![Effect::Burst(self.thrown("TE_SPARK"))];
        }
        let place = self.message.coords();
        let mut flown = |name: &str, color: Option<i32>| {
            let direction = self.message.coords();
            let count = self.message.byte();
            let plain = color.map(|color| PlainParticles { color, count });
            Burst {
                direction: Some(direction),
                ..Burst::at(place, &[(name, int_to_float(count))], plain)
            }
        };
        let burst = match kind {
            Kind::LavaSplash => Burst::at(place, &[("TE_LAVASPLASH", 1.0)], None),
            Kind::Teleport => Burst::at(place, &[("TE_TELEPORT", 1.0)], None),
            Kind::FlameJet => flown("TE_FLAMEJET", Some(FLAME)),
            Kind::Smoke => flown("TE_TEI_SMOKE", None),
            Kind::PlasmaHit => flown("TE_TEI_PLASMAHIT", None),
            _ => {
                let plain = PLAIN_PLASMA;
                let burst = Burst::at(place, &[("te_plasmaburn", 1.0)], Some(plain));
                return vec![stain(place, SHOT_MARK, PLASMA_MARK), Effect::Burst(burst)];
            }
        };
        vec![Effect::Burst(burst)]
    }
}

const fn stain(place: Vec3, color: [i32; 3], radius: f32) -> Effect {
    Effect::Stain(Stain {
        place,
        color,
        radius,
    })
}
