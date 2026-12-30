// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseCustomTEnt, CL_SpawnCustomTEnt, CL_RunPCustomTEnts, CL_ClearCustomTEnts
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_ReadDir

//! The effects that a server's program has made itself, as the client shows them (FTENET-8).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_vm::convert::int_to_float;
use qs_mdl::mdl::MDL_VERTEX_NORMALS;
use qs_units::Vec3;

use super::MessageError;
use crate::fteqw::client_program::{Burst, Effect, Flash, PlainTrail, Stain, Trail};
use crate::fteqw::tents::{DEFINES, GONE, Style};
use crate::reading::Reader;

const COLOR_SCALE: f32 = 255.0;
const TIME_SCALE: f32 = 16.0;
const FADE_SCALE: f32 = 64.0;
const RADIUS_SCALE: f32 = 4.0;
/// The radius of the mark that an effect leaves.
const MARK_RADIUS: f32 = 40.0;
/// `RAND_MAX` of `frandom`.
const DRAW_MASK: i32 = 0x7fff;
/// An effect that stays is shown again after this many seconds.
const AGAIN: f64 = 1.0 / 60.0;

/// `clcustomtents_t`: how an effect looks.
#[derive(Clone, Debug, Default, PartialEq)]
struct Looks {
    style: Style,
    name: Vec<u8>,
    mark: Option<[i32; 3]>,
    /// The byte that FTEQW has the light fade by.
    mark_size: f32,
    light: Option<Light>,
    /// The message that said so, after the effect's number.
    definition: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Light {
    color: Vec3,
    radius: f32,
    seconds: f32,
    fade: Vec3,
}

/// `custtentinst_t`: an effect that is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    kind: u8,
    entity: i32,
    place: Vec3,
    end: Vec3,
    direction: Vec3,
    count: i32,
}

/// What a client knows of the server's own effects.
#[derive(Clone, Debug, Default)]
pub(super) struct CustomEffects {
    looks: BTreeMap<u8, Looks>,
    /// The ones that stay until the server takes them away.
    staying: Vec<Shown>,
    shown_at: f64,
}

impl Looks {
    /// The definition of an effect, after its number.
    fn read(message: &mut Reader<'_>) -> Self {
        let start = message.at();
        let style = Style::from_bits(message.byte());
        let name = message.string();
        let (mark, mark_size) = if style.has(Style::STAINS) {
            let color = [message.char(), message.char(), message.char()];
            (Some(color), int_to_float(message.byte()))
        } else {
            (None, 0.0)
        };
        let light = style.has(Style::GLOWS).then(|| {
            let mut part = |scale: f32| int_to_float(message.byte()) / scale;
            let mut color = |scale: f32| Vec3::new(part(scale), part(scale), part(scale));
            let tint = color(COLOR_SCALE);
            let [radius, time] = [message.byte(), message.byte()].map(int_to_float);
            let mut part = |scale: f32| int_to_float(message.byte()) / scale;
            Light {
                color: tint,
                radius: radius * RADIUS_SCALE,
                seconds: time / TIME_SCALE,
                fade: if style.has(Style::FADES) {
                    Vec3::new(part(FADE_SCALE), part(FADE_SCALE), part(FADE_SCALE))
                } else {
                    Vec3::ZERO
                },
            }
        });
        let read = message.message().get(start..message.at());
        Self {
            style,
            name,
            mark,
            mark_size,
            light,
            definition: read.map_or_default(<[u8]>::to_vec),
        }
    }

    /// `CL_SpawnCustomTEnt`.
    fn effects(&self, shown: &Shown, rand: &mut dyn FnMut() -> i32) -> Vec<Effect> {
        let has_way = self.style.has(Style::VELOCITY) || self.style.has(Style::DIRECTION);
        let direction = has_way.then_some(shown.direction);
        let burst = |place: Vec3, count: i32| {
            Effect::Burst(Burst {
                choices: vec![(self.name.clone(), int_to_float(count))],
                place,
                direction,
                plain: None,
            })
        };
        let mut effects = if !self.style.has(Style::BEAM) {
            vec![burst(shown.place, shown.count)]
        } else if has_way {
            let mut anywhere = || {
                let line = shown.end - shown.place;
                let along = Vec3::new(draw(rand), draw(rand), draw(rand));
                shown.place + line.mul_each(along)
            };
            (0..shown.count).map(|_| burst(anywhere(), 1)).collect()
        } else {
            vec![Effect::Trail(Trail {
                effect: self.name.clone(),
                start: shown.place,
                end: shown.end,
                seconds: 1.0,
                entity: EdictNumber::WORLD,
                plain: PlainTrail::Nothing,
            })]
        };
        effects.extend(self.mark.map(|color| {
            Effect::Stain(Stain {
                place: shown.end,
                color,
                radius: MARK_RADIUS,
            })
        }));
        effects.extend(self.light.map(|light| {
            Effect::Flash(Flash {
                decay: self.mark_size / light.seconds,
                color: light.color,
                fade: light.fade,
                ..Flash::new(shown.place, light.radius, light.seconds)
            })
        }));
        effects
    }

    fn read_shown(&self, message: &mut Reader<'_>, kind: u8, entity: i32) -> Shown {
        let place = message.coords();
        Shown {
            kind,
            entity,
            place,
            end: if self.style.has(Style::BEAM) {
                message.coords()
            } else {
                place
            },
            count: if self.style.has(Style::COUNT) {
                message.byte()
            } else {
                1
            },
            direction: if self.style.has(Style::VELOCITY) {
                message.coords()
            } else if self.style.has(Style::DIRECTION) {
                message.dir()
            } else {
                Vec3::ZERO
            },
        }
    }
}

/// `frandom`: a number from 0 to 1.
fn draw(rand: &mut dyn FnMut() -> i32) -> f32 {
    int_to_float(rand() & DRAW_MASK) / int_to_float(DRAW_MASK)
}

impl CustomEffects {
    /// The number of each effect, and the message that says how it looks.
    pub(super) fn definitions(&self) -> impl Iterator<Item = (u8, &[u8])> {
        let looks = self.looks.iter();
        looks.map(|(number, looks)| (*number, looks.definition.as_slice()))
    }

    /// `CL_ParseCustomTEnt`: the effects to show now.
    pub(super) fn read(
        &mut self,
        message: &mut Reader<'_>,
        rand: &mut dyn FnMut() -> i32,
    ) -> Result<Vec<Effect>, MessageError> {
        let kind = message.byte_u8();
        if i32::from(kind) == DEFINES {
            let number = message.byte_u8();
            if i32::from(number) == DEFINES {
                return Err(MessageError::CustomEffect);
            }
            self.looks.insert(number, Looks::read(message));
            return Ok(Vec::new());
        }
        let looks = self.looks.get(&kind).cloned().unwrap_or_default();
        let stays = looks.style.has(Style::PERSISTS);
        let entity = if stays {
            i32::from(message.unsigned_short())
        } else {
            0
        };
        if entity & GONE != 0 {
            let entity = entity & !GONE;
            self.staying.retain(|shown| shown.entity != entity);
            return Ok(Vec::new());
        }
        let shown = looks.read_shown(message, kind, entity);
        if stays {
            self.staying.push(shown);
            return Ok(Vec::new());
        }
        Ok(looks.effects(&shown, rand))
    }

    /// `CL_RunPCustomTEnts`: the effects that stay, up to 60 times in a second.
    pub(super) fn again(&mut self, now: f64, rand: &mut dyn FnMut() -> i32) -> Vec<Effect> {
        if (0.0..AGAIN).contains(&(now - self.shown_at)) {
            return Vec::new();
        }
        self.shown_at = now;
        let mut effects = Vec::new();
        for shown in &self.staying {
            if let Some(looks) = self.looks.get(&shown.kind) {
                effects.extend(looks.effects(shown, rand));
            }
        }
        effects
    }
}

impl Reader<'_> {
    /// `MSG_ReadDir`: one of the normals of a model's corners.
    fn dir(&mut self) -> Vec3 {
        let normal = MDL_VERTEX_NORMALS.get(usize::from(self.byte_u8()));
        normal.copied().map_or(Vec3::ZERO, Vec3::from_array)
    }
}
