// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_R_DynamicLight_Set, PF_R_DynamicLight_Get, PF_R_DynamicLight_AddInternal, PF_R_DynamicLight_AddStatic, PF_R_DynamicLight_AddDynamic
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_InitDlights, CL_ClearDlight, CL_AllocSlight, CL_AllocDlight, CL_DecayLights

//! The lights that a client's program puts into the map (CSM-20).

use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::frame::Pause;
use crate::HALF;
use crate::angle_vectors;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// `RTL_FIRST`: the lights that move are numbered below this, those that stay from it on.
const FIRST_STATIC: usize = 64;
/// The highest number that `dynamiclight_set` makes a light of.
const MOST: usize = 1000;
/// How many more lights there is room for at a time.
const ROOM: usize = 8;
/// `MAX_QPATH`, less the end of the text.
const LONGEST_NAME: usize = 127;
/// How long ago a light ended that is only for the next scene.
const ENDED: f64 = 0.1;

/// Bits of a light's flags, `LFLAG_`.
const NORMAL: i32 = 1;
const REALTIME: i32 = 1 << 1;
const ON_MAP: i32 = 1 << 2;
const FLASH: i32 = 1 << 3;
const NO_SHADOWS: i32 = 1 << 8;
/// `LFLAG_DYNAMIC`.
const MOVING: i32 = ON_MAP | FLASH | NORMAL;
/// Bits of the last parameter of `dynamiclight_add`, `PFLAGS_`.
const ASKS_NO_SHADOW: i32 = 1;
const ASKS_CORONA: i32 = 2;

/// `dlight_t`: a light in the map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DynamicLight {
    /// The server's number of the entity that has it, or the program's own number of that, below
    /// 0. 0 for a light of no entity.
    pub key: i32,
    pub origin: Vec3,
    pub angles: [f32; 3],
    /// Forward, left and up.
    pub axes: [Vec3; 3],
    /// How fast it turns.
    pub rotation: Vec3,
    pub radius: f32,
    /// `die`: until when it is there, 0 for always.
    pub ends_at: f32,
    /// How much smaller, and how much darker, it gets in a second.
    pub decay: f32,
    pub fade: Vec3,
    pub color: Vec3,
    /// `lightcolourscales`: how strong its light is that comes from everywhere, that comes from
    /// it, and that shines.
    pub strengths: Vec3,
    pub corona: f32,
    pub corona_scale: f32,
    pub flags: i32,
    /// The picture that it throws on the walls.
    pub cube_map: Vec<u8>,
    /// Its own light style, which goes before `style`.
    pub pattern: Vec<u8>,
    pub style: i32,
    /// How wide a spotlight is, and how near its light starts.
    pub fov: f32,
    pub nearest: f32,
}

impl DynamicLight {
    /// Whether it lights the map as the game is played, not only what is lit ahead of time.
    #[must_use]
    pub const fn lights_the_map(&self) -> bool {
        self.radius > 0.0 && self.flags & (NORMAL | ON_MAP) != 0
    }
}

/// `lightfield_e`: what a program may set or ask of a light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LightField {
    Origin,
    Color,
    Radius,
    Flags,
    Style,
    Angles,
    Fov,
    Corona,
    CoronaScale,
    CubeMap,
    Ambient,
    Diffuse,
    Specular,
    Rotation,
    EndsAt,
    Fade,
    Decay,
    Pattern,
    Nearest,
    Owner,
}

impl LightField {
    /// Each at its number.
    const ALL: [Self; 20] = [
        Self::Origin,
        Self::Color,
        Self::Radius,
        Self::Flags,
        Self::Style,
        Self::Angles,
        Self::Fov,
        Self::Corona,
        Self::CoronaScale,
        Self::CubeMap,
        Self::Ambient,
        Self::Diffuse,
        Self::Specular,
        Self::Rotation,
        Self::EndsAt,
        Self::Fade,
        Self::Decay,
        Self::Pattern,
        Self::Nearest,
        Self::Owner,
    ];
    /// What asks for the number of the lights in place of a field.
    const COUNT: i32 = -1;

    fn of(number: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(number).ok()?).copied()
    }
}

/// `cl_dlights`: the lights by their numbers.
#[derive(Clone, Debug)]
pub(super) struct DynamicLights {
    lights: Vec<DynamicLight>,
    /// `rtlights_first` and `rtlights_max`: the numbers from the first to before the last are in
    /// use.
    first: usize,
    end: usize,
}

impl Default for DynamicLights {
    fn default() -> Self {
        Self {
            lights: vec![DynamicLight::default(); FIRST_STATIC],
            first: FIRST_STATIC,
            end: FIRST_STATIC,
        }
    }
}

impl DynamicLights {
    /// The lights that give light now.
    pub(super) fn lit(&self) -> Vec<DynamicLight> {
        let in_use = self.lights.get(self.first..self.end).unwrap_or_default();
        let lit = in_use.iter().filter(|light| light.radius > 0.0);
        lit.cloned().collect()
    }

    /// `CL_AllocSlight`: the number of a light that stays, and is made of `light`.
    fn add_static(&mut self, light: DynamicLight) -> usize {
        let numbers = FIRST_STATIC..self.end;
        let is_unused = |number: &usize| {
            let light = self.lights.get(*number);
            light.is_some_and(|light| light.radius <= 0.0)
        };
        let number = numbers.into_iter().find(is_unused).unwrap_or(self.end);
        self.end = self.end.max(number.saturating_add(1));
        if self.end > self.lights.len() {
            let room = self.lights.len().saturating_add(ROOM);
            self.lights.resize(room, DynamicLight::default());
        }
        self.put(number, light);
        number
    }

    /// `CL_AllocDlight`: the number of a light that moves, and is made of `light`. It takes the
    /// place of the one with the same key.
    fn add_moving(&mut self, light: DynamicLight) -> usize {
        let of = |number: usize| self.lights.get(number);
        let mut in_use = self.first..FIRST_STATIC;
        let same = in_use
            .find(|number| light.key != 0 && of(*number).is_some_and(|of| of.key == light.key));
        let number = same.unwrap_or_else(|| {
            let mut from_last = (self.first..FIRST_STATIC).rev();
            from_last
                .find(|number| of(*number).is_some_and(|light| light.radius == 0.0))
                .unwrap_or_else(|| self.first.saturating_sub(1))
        });
        self.first = self.first.min(number);
        self.put(number, light);
        number
    }

    fn put(&mut self, number: usize, light: DynamicLight) {
        if let Some(kept) = self.lights.get_mut(number) {
            *kept = light;
        }
    }

    /// The light of `number` to change, which there is room for from now on (CSM-20.3).
    fn change(&mut self, number: usize) -> Option<&mut DynamicLight> {
        if number >= self.lights.len() {
            if number > MOST {
                return None;
            }
            let room = number.saturating_add(1).next_multiple_of(ROOM);
            self.lights.resize(room, DynamicLight::default());
            self.end = self.end.max(FIRST_STATIC.saturating_add(1));
        }
        self.lights.get_mut(number)
    }

    /// `CL_DecayLights` (CSM-20.5): what `seconds` do to the lights that move, at `now`.
    fn decay(&mut self, now: f32, seconds: f32, pace: f32) {
        for number in self.first..FIRST_STATIC {
            let Some(light) = self.lights.get_mut(number) else {
                break;
            };
            if light.radius == 0.0 || light.ends_at == 0.0 {
                continue;
            }
            let has_ended = light.ends_at < now;
            if !has_ended {
                // At the slower pace a light also ends sooner.
                light.ends_at -= seconds * (1.0 - pace);
                light.radius -= seconds * light.decay * pace;
            }
            if has_ended || light.radius < 0.0 {
                light.radius = 0.0;
                if number == self.first {
                    self.first = self.first.saturating_add(1);
                }
                continue;
            }
            let faded = light.color - light.fade * seconds;
            let [red, green, blue] = light.fade.get().map(|fade| fade != 0.0);
            let held = faded.max(Vec3::ZERO);
            light.color = Vec3::new(
                if red { held.x() } else { light.color.x() },
                if green { held.y() } else { light.color.y() },
                if blue { held.z() } else { light.color.z() },
            );
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the program's own lights; `None` when it is
    /// another's.
    pub(super) fn dynamic_lights(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RDynamicLightAddDynamic => self.dynamiclight_add(),
            Function::RDynamicLightAddStatic => self.dynamiclight_spawnstatic(),
            Function::RDynamicLightGet => self.dynamiclight_get(),
            Function::RDynamicLightSet => self.dynamiclight_set(),
            _ => return None,
        })
    }

    /// `PF_R_DynamicLight_AddInternal`: the light that the call asks for (CSM-20.1).
    fn light_asked(&mut self, flags: i32) -> Result<DynamicLight, RunError> {
        let has = |call: &mut Self, n: u16| call.call().argc() > n;
        let origin = self.point(0)?;
        let radius = self.number_of(1)?;
        let color = self.point(2)?;
        let style = self.optional(PARM3)?.map_or(0, float_to_int);
        let mut cube_map = if has(self, PARM4) {
            self.text(PARM4)?
        } else {
            Vec::new()
        };
        cube_map.truncate(LONGEST_NAME);
        let asked = self.optional(PARM5)?.map_or(ASKS_CORONA, float_to_int);
        let new = self.world().new_light();
        Ok(DynamicLight {
            origin,
            radius,
            color,
            style,
            cube_map,
            corona: if asked & ASKS_CORONA != 0 { 1.0 } else { 0.0 },
            flags: if asked & ASKS_NO_SHADOW != 0 {
                flags | NO_SHADOWS
            } else {
                flags
            },
            ..new
        })
    }

    fn dynamiclight_add(&mut self) -> Result<(), RunError> {
        let light = self.light_asked(MOVING)?;
        let n = self.program_self();
        let mut world = self.world();
        let is_there = world.vector(n, "origin") == light.origin;
        let own = i32::try_from(n).unwrap_or(0).saturating_neg();
        let now = world.side().frame.time;
        let light = DynamicLight {
            key: if is_there { own } else { 0 },
            ends_at: double_to_float(now - ENDED),
            ..light
        };
        let number = world.side().lights.add_moving(light);
        self.give_number_of(number)
    }

    fn dynamiclight_spawnstatic(&mut self) -> Result<(), RunError> {
        let light = self.light_asked(NORMAL | REALTIME)?;
        let number = self.world().side().lights.add_static(light);
        self.give_number_of(number)
    }

    fn give_number_of(&mut self, number: usize) -> Result<(), RunError> {
        self.give(int_to_float(i32::try_from(number).unwrap_or(0)))
    }

    /// `PF_R_DynamicLight_Set` (CSM-20.3).
    fn dynamiclight_set(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        let field = LightField::of(self.int_of(1)?);
        let value = self.point(2)?;
        let text = match field {
            Some(LightField::CubeMap | LightField::Pattern) => self.text(2)?,
            _ => Vec::new(),
        };
        let owner = match field {
            Some(LightField::Owner) => {
                let n = self.entity(2)?;
                let shows = float_to_int(self.world().extra(n, "entnum"));
                if shows > 0 {
                    shows
                } else {
                    i32::try_from(n).unwrap_or(0).saturating_neg()
                }
            }
            _ => 0,
        };
        let mut world = self.world();
        let lights = &mut world.side().lights;
        let Ok(number) = usize::try_from(number) else {
            return Ok(());
        };
        let Some(light) = lights.change(number) else {
            return Ok(());
        };
        let Some(field) = field else {
            return Ok(());
        };
        light.set(field, value, (text, owner));
        if field == LightField::Radius {
            lights.end = lights.end.max(number.saturating_add(1));
        }
        Ok(())
    }

    /// `PF_R_DynamicLight_Get` (CSM-20.4).
    fn dynamiclight_get(&mut self) -> Result<(), RunError> {
        let (number, asked) = (self.int_of(0)?, self.int_of(1)?);
        let mut world = self.world();
        let lights = &world.side().lights;
        let number = usize::try_from(number).ok();
        let known = number.filter(|number| *number < lights.end);
        let Some(light) = known.and_then(|number| lights.lights.get(number)) else {
            let end = lights.end;
            return if asked == LightField::COUNT {
                self.give_number_of(end)
            } else {
                self.give_int(0)
            };
        };
        let light = light.clone();
        let one = |value: f32| Vec3::new(value, 0.0, 0.0);
        let [ambient, diffuse, specular] = light.strengths.get();
        let value = match LightField::of(asked) {
            Some(LightField::CubeMap) => return self.give_text(light.cube_map),
            Some(LightField::Pattern) => return self.give_text(light.pattern),
            Some(LightField::Owner) => {
                let owner = world.owner_of(light.key);
                return self.give_entity(owner.index());
            }
            None => return self.give_int(0),
            Some(LightField::Origin) => light.origin,
            Some(LightField::Color) => light.color,
            Some(LightField::Radius) => one(light.radius),
            Some(LightField::Flags) => one(int_to_float(light.flags)),
            Some(LightField::Style) => one(int_to_float(light.style)),
            Some(LightField::Angles) => light.angles.into(),
            Some(LightField::Fov) => one(light.fov),
            Some(LightField::Nearest) => one(light.nearest),
            Some(LightField::Corona) => one(light.corona),
            Some(LightField::CoronaScale) => one(light.corona_scale),
            Some(LightField::Ambient) => one(ambient),
            Some(LightField::Diffuse) => one(diffuse),
            Some(LightField::Specular) => one(specular),
            Some(LightField::Rotation) => light.rotation,
            Some(LightField::EndsAt) => one(light.ends_at),
            Some(LightField::Fade) => light.fade,
            Some(LightField::Decay) => one(light.decay),
        };
        self.read(|call| {
            let slots = value.get().map(Slot::from_f32);
            call.call().return_slots(slots)
        })
    }
}

impl DynamicLight {
    fn set(&mut self, field: LightField, value: Vec3, (text, owner): (Vec<u8>, i32)) {
        let [first, _, _] = value.get();
        let [ambient, diffuse, specular] = self.strengths.get();
        match field {
            LightField::Origin => self.origin = value,
            LightField::Color => self.color = value,
            LightField::Radius => self.radius = first,
            LightField::Flags => self.flags = float_to_int(first),
            LightField::Style => self.style = float_to_int(first),
            LightField::Angles => {
                self.angles = value.get();
                let (forward, right, up) = angle_vectors(self.angles);
                self.axes = [forward, -right, up];
            }
            LightField::Fov => self.fov = first,
            LightField::Nearest => self.nearest = first,
            LightField::Corona => self.corona = first,
            LightField::CoronaScale => self.corona_scale = first,
            LightField::CubeMap => {
                self.cube_map = text;
                self.cube_map.truncate(LONGEST_NAME);
            }
            LightField::Pattern => self.pattern = text,
            LightField::Ambient => self.strengths = Vec3::new(first, diffuse, specular),
            LightField::Diffuse => self.strengths = Vec3::new(ambient, first, specular),
            LightField::Specular => self.strengths = Vec3::new(ambient, diffuse, first),
            LightField::Rotation => self.rotation = value,
            LightField::EndsAt => self.ends_at = first,
            LightField::Fade => self.fade = value,
            LightField::Decay => self.decay = first,
            LightField::Owner => self.key = owner,
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// `CL_ClearDlight`: a light that nothing has been said of (CSM-20.2).
    fn new_light(&mut self) -> DynamicLight {
        const CORONA_SCALE: f32 = 0.35;
        const SPECULAR: f32 = 4.0;
        let scale = self.setting_named("gl_flashblendscale", CORONA_SCALE);
        let strength = |name: &str, otherwise: f32| {
            self.setting_named(&format!("r_shadow_realtime_dlight_{name}"), otherwise)
        };
        DynamicLight {
            axes: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            corona_scale: scale.clamp(0.0, 1.0),
            strengths: Vec3::new(
                strength("ambient", 0.0),
                strength("diffuse", 1.0),
                strength("specular", SPECULAR),
            ),
            ..DynamicLight::default()
        }
    }

    /// The program's entity that a light of `key` is of, the world when the program has none.
    fn owner_of(&mut self, key: i32) -> EdictNumber {
        let Ok(number) = usize::try_from(key.unsigned_abs()) else {
            return EdictNumber::WORLD;
        };
        let count = self.vm.machine_view().edicts().num_edicts();
        if key < 0 && number < count {
            return EdictNumber::new(number);
        }
        let shown = self.side().entities.get(&EdictNumber::new(number));
        let shown = shown.copied().filter(|_| key > 0);
        shown.unwrap_or(EdictNumber::WORLD)
    }

    /// `CL_DecayLights`, as a scene starts.
    pub(super) fn decay_lights(&mut self) {
        const SLOWER: i32 = 2;
        let is_slower = float_to_int(self.setting_named("r_dynamic", 1.0)) == SLOWER;
        let side = self.side();
        let seconds = match side.frame.pause {
            Pause::Running => double_to_float(side.frame.frame_time),
            Pause::Paused => 0.0,
        };
        let now = double_to_float(side.frame.time);
        let pace = if is_slower { HALF } else { 1.0 };
        side.lights.decay(now, seconds, pace);
    }
}
