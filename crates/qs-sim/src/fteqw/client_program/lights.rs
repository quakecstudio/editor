// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_lightstyle, PF_getlightstyle, PF_getlightstylergb, PF_cl_getlight
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rlight.c, R_BumpLightstyles, R_UpdateLightStyle

//! The light styles of a client, which its program and the server both set, and the light of the
//! map (CSM-16).

use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_units::Vec3;

use super::effects::Effect;
use super::side::ClientSide;
use crate::fteqw::lights::{BRIGHTNESS_SCALE, MOST_STYLES, NORMAL, NORMAL_SCALE, brightness};
use crate::fteqw::map::MapCall;
use crate::spawn::c_atof;

/// `MAX_STYLESTRING`, less the end of the text: a longer pattern is cut.
const LONGEST: usize = 63;

/// How a light style of the client's changes.
#[derive(Clone, Debug, PartialEq)]
pub struct LightStyle {
    pub number: usize,
    /// A letter for each tenth of a second, `=` and a brightness, or nothing for the light as the
    /// map has it.
    pub pattern: Vec<u8>,
    pub color: Vec3,
}

/// What a style is now.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Style {
    pattern: Vec<u8>,
    color: Vec3,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            pattern: Vec::new(),
            color: Vec3::splat(1.0),
        }
    }
}

impl Style {
    /// `d_lightstylevalue`: 256 is a surface as the map has it.
    fn value(&self, pace: &Pace) -> i32 {
        let scaled = |value: f32| float_to_int(value * int_to_float(NORMAL_SCALE) * pace.scale);
        match self.pattern.as_slice() {
            [] => float_to_int(int_to_float(NORMAL) * pace.scale),
            [b'=', number @ ..] => float_to_int(c_atof(number) * BRIGHTNESS_SCALE * pace.scale),
            letters => {
                let step = pace.letters.max(0.0);
                let whole = usize::try_from(double_to_int(step)).unwrap_or(0);
                let letter = |at: usize| {
                    let at = at.checked_rem(letters.len());
                    let letter = at.and_then(|at| letters.get(at).copied());
                    letter.map_or(0, brightness)
                };
                let (now, next) = (letter(whole), letter(whole.saturating_add(1)));
                let apart = now.saturating_sub(next);
                match pace.smooth {
                    Some(most) if (most.saturating_neg()..=most).contains(&apart) => {
                        let part = double_to_float(step.fract());
                        let (now, next) = (int_to_float(now), int_to_float(next));
                        scaled(now * (1.0 - part) + next * part)
                    }
                    Some(_) | None => scaled(int_to_float(now)),
                }
            }
        }
    }
}

/// How the player has the styles shown.
struct Pace {
    /// How many letters of each pattern have gone by.
    letters: f64,
    /// `r_lightstylescale`.
    scale: f32,
    /// `r_lightstylesmooth_limit`: the most that two letters are apart for the light to go smoothly
    /// from one to the other, `None` when it never does.
    smooth: Option<i32>,
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about light; `None` when it is another's.
    pub(super) fn client_lights(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsLightstyle => self.change_style(),
            Function::Getlightstyle => self.style_pattern(),
            Function::Getlightstylergb => self.style_color(),
            Function::ClGetlight => self.light_there(),
            _ => return None,
        })
    }

    fn change_style(&mut self) -> Result<(), RunError> {
        let style = LightStyle {
            number: usize::try_from(self.int_of(0)?).unwrap_or(MOST_STYLES),
            pattern: self.text(1)?,
            color: if self.call().argc() > 2 {
                self.point(2)?
            } else {
                Vec3::splat(1.0)
            },
        };
        let mut world = self.world();
        if let Some(style) = world.side().set_style(style) {
            world.show_effect(Effect::LightStyle(style));
        }
        Ok(())
    }

    fn style_asked(&mut self) -> Result<(usize, Option<Style>), RunError> {
        let number = usize::try_from(self.int_of(0)?).unwrap_or(MOST_STYLES);
        let style = self.world().side().styles.get(number).cloned();
        Ok((number, style))
    }

    /// `PF_getlightstyle` (CSM-16.2).
    fn style_pattern(&mut self) -> Result<(), RunError> {
        let (_, style) = self.style_asked()?;
        let color = style.as_ref().map_or(Vec3::ZERO, |style| style.color);
        self.read(|call| {
            let mut call = call.call();
            call.set_parm_slots(1, color.get().map(Slot::from_f32))?;
            match style.filter(|style| !style.pattern.is_empty()) {
                Some(style) => call.return_string(style.pattern),
                None => call.return_int(0),
            }
        })
    }

    /// `PF_getlightstylergb` (CSM-16.3).
    fn style_color(&mut self) -> Result<(), RunError> {
        const LETTERS_A_SECOND: f32 = 10.0;
        const SMOOTH_LIMIT: f32 = 2.0;
        let (number, style) = self.style_asked()?;
        let mut world = self.world();
        if number >= MOST_STYLES {
            return world.con_printf(b"PF_getlightstyle: stnum > MAX_LIGHTSTYLES");
        }
        let speed = world.setting_named("r_lightstylespeed", LETTERS_A_SECOND);
        let limit = world.setting_named("r_lightstylesmooth_limit", SMOOTH_LIMIT);
        let pace = Pace {
            letters: world.side().frame.time * f64::from(speed),
            scale: world.setting_named("r_lightstylescale", 1.0),
            smooth: world
                .is_on("r_lightstylesmooth")
                .then(|| float_to_int(limit)),
        };
        let style = style.unwrap_or_default();
        let light = style.color * (int_to_float(style.value(&pace)) / BRIGHTNESS_SCALE);
        self.read(|call| call.call().return_vector(light.get()))
    }

    fn light_there(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let light = self.world().side().devices.get().light_at(place);
        self.read(|call| call.call().return_vector(light.get()))
    }
}

impl ClientSide {
    /// `R_UpdateLightStyle`: the change as it was made, `None` for a number that no style has
    /// (CSM-16.1).
    pub(super) fn set_style(&mut self, mut style: LightStyle) -> Option<LightStyle> {
        if style.number >= MOST_STYLES {
            return None;
        }
        style.pattern.truncate(LONGEST);
        if style.pattern.is_empty() {
            style.color = Vec3::splat(1.0);
        }
        let room = style.number.saturating_add(1);
        if self.styles.len() < room {
            self.styles.resize(room, Style::default());
        }
        if let Some(kept) = self.styles.get_mut(style.number) {
            kept.pattern.clone_from(&style.pattern);
            kept.color = style.color;
        }
        Some(style)
    }
}
