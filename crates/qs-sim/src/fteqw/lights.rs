// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_applylightstyle, PF_lightstyle, PF_getlightstyle, PF_getlightstylergb, PF_lightstylevalue, PF_lightstylestatic, PF_sv_getlight
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_SendLightstyle

//! How bright a map's lights are, and their colours (FTEBI-32).

use qc_builtins::engine_state::LIMIT_MAX_LIGHTSTYLES;
use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_units::Vec3;

use super::map::MapCall;
use super::sending::Delivery;
use crate::protocol::SVC_LIGHTSTYLE;
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// `svcfte_lightstylecol`.
pub(super) const SVC_COLORED_STYLE: i32 = 57;
/// The parts of a style that `svcfte_lightstylecol` says it has: one bit for each colour.
pub(super) const COLOR_BITS: [i32; 3] = [1, 1 << 1, 1 << 2];
pub(super) const ALL_COLORS: i32 = 7;
/// The style's number has 16 bits.
pub(super) const WIDE: i32 = 0x40;
/// Each colour is a fraction of 1024.
pub(super) const TINTED: i32 = 0x80;
pub(super) const TINT_SCALE: f32 = 1024.0;
const BRIGHTEST: f32 = 32767.0;
const BYTE: i32 = 0xff;
const BYTE_BITS: u32 = 8;

/// `MAX_NET_LIGHTSTYLES`.
pub(super) const MOST_STYLES: usize = 0x1_0000;
/// The length from which a style's text is longer than a client of id's has room for.
const LONG_STYLE: usize = 64;
/// `'m' - 'a'`, how bright a light is that has no style, and what `getlightstylergb` makes of it.
pub(super) const NORMAL: i32 = 12 * NORMAL_SCALE;
pub(super) const NORMAL_SCALE: i32 = 22;
pub(super) const BRIGHTNESS_SCALE: f32 = 256.0;
const LETTERS_A_SECOND: f64 = 10.0;
/// The last letter that `lightstylestatic` sets.
const LAST_LETTER: i32 = 24;
/// The light of a place that a server which loads no map lights gives.
const PLAIN_LIGHT: Vec3 = Vec3::splat(128.0);

/// Whether a client is told of a style as it comes in, or because the style has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Telling {
    Entering,
    Changed,
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about light.
    pub(super) fn light(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Lightstyle => self.lightstyle(),
            Function::Lightstylestatic => self.lightstylestatic(),
            Function::Lightstylevalue => self.lightstylevalue(),
            Function::Getlightstyle => self.getlightstyle(),
            Function::Getlightstylergb => self.getlightstylergb(),
            Function::SvGetlight => self.read(|call| call.call().return_vector(PLAIN_LIGHT.get())),
            _ => return None,
        })
    }

    /// The colour that a call may give a style as parameter 2.
    fn color(&mut self) -> Result<Vec3, RunError> {
        if self.call().argc() > 2 {
            self.point(2)
        } else {
            Ok(Vec3::splat(1.0))
        }
    }

    /// `PF_lightstyle` (FTEBI-32.1).
    fn lightstyle(&mut self) -> Result<(), RunError> {
        let color = self.color()?;
        let (style, text) = (self.int_of(0)?, self.text(1)?);
        self.world().set_style(style, &text, color)
    }

    /// `PF_lightstylestatic` (FTEBI-32.6).
    fn lightstylestatic(&mut self) -> Result<(), RunError> {
        let (style, number) = (self.int_of(0)?, self.int_of(1)?);
        let color = self.color()?;
        let steps = number.clamp(0, LAST_LETTER);
        let letter = u8::try_from(steps).unwrap_or(0).saturating_add(b'a');
        self.world().set_style(style, &[letter], color)
    }

    /// The style that parameter 0 is, and its text when it has one.
    fn style(&mut self) -> Result<(Option<usize>, Option<Vec<u8>>), RunError> {
        let style = usize::try_from(self.int_of(0)?).ok();
        let styles = &self.server.builtins.engine().lightstyles;
        let text = style.and_then(|style| styles.get(style)?.as_ref());
        let text = text.map(|text| text.as_bytes().to_vec());
        Ok((style, text))
    }

    fn color_of(&self, style: Option<usize>) -> Vec3 {
        style
            .and_then(|style| self.server.fteqw.style_colors.get(&style))
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    /// `PF_lightstylevalue` (FTEBI-32.5).
    fn lightstylevalue(&mut self) -> Result<(), RunError> {
        let (_, text) = self.style()?;
        let first = text.and_then(|text| text.first().copied());
        let value = first.map_or(0, brightness);
        self.read(|call| call.call().return_float(int_to_float(value)))
    }

    /// `PF_getlightstyle` (FTEBI-32.3).
    fn getlightstyle(&mut self) -> Result<(), RunError> {
        let (style, text) = self.style()?;
        let color = self.color_of(style).get().map(Slot::from_f32);
        self.read(|call| {
            let mut call = call.call();
            call.set_parm_slots(1, color)?;
            match text {
                Some(text) => call.return_string(text),
                None => call.return_int(0),
            }
        })
    }

    /// `PF_getlightstylergb` (FTEBI-32.4).
    fn getlightstylergb(&mut self) -> Result<(), RunError> {
        let (style, text) = self.style()?;
        let value = match text.as_deref() {
            None | Some([]) => NORMAL,
            Some([b'=', number @ ..]) => float_to_int(c_atof(number) * BRIGHTNESS_SCALE),
            Some(letters) => {
                let now = double_to_int(self.world().clock() * LETTERS_A_SECOND);
                let at = usize::try_from(now).unwrap_or(0).checked_rem(letters.len());
                let letter = at.and_then(|at| letters.get(at).copied());
                letter.map_or(0, brightness)
            }
        };
        let light = self.color_of(style) * (int_to_float(value) / BRIGHTNESS_SCALE);
        self.read(|call| call.call().return_vector(light.get()))
    }
}

/// How bright a letter of a style is: `a` is 0.
pub(super) fn brightness(letter: u8) -> i32 {
    i32::from(letter.cast_signed()).saturating_sub(i32::from(b'a'))
}

impl ServerCall<'_, '_, '_> {
    /// `PF_applylightstyle` (FTEBI-32.1).
    fn set_style(&mut self, style: i32, text: &[u8], color: Vec3) -> Result<(), RunError> {
        let number = usize::try_from(style).ok();
        let Some(number) = number.filter(|number| *number < MOST_STYLES) else {
            return self.con_printf(format!("WARNING: Bad lightstyle {style}.\n").as_bytes());
        };
        if text.len() >= LONG_STYLE {
            self.con_printf(
                b"WARNING: Style string is longer than standard (63). Some clients could crash.\n",
            )?;
        }
        let engine = self.server.builtins.engine_mut();
        if number >= engine.lightstyles.len() {
            engine.set_lightstyle_room(number.saturating_add(1));
        }
        engine.set_lightstyle(number, text);
        let is_active = engine.server_active;
        self.server.fteqw.style_colors.insert(number, color);
        let Some(message) = is_active
            .then(|| self.style_message(number, Telling::Changed))
            .flatten()
        else {
            return Ok(());
        };
        for id in self.server.clients.max().ids() {
            if self.is_playing(id) {
                self.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }

    /// The messages that tell a client which comes in of every style.
    pub(crate) fn style_messages(&self) -> Vec<Vec<u8>> {
        let count = self.server.builtins.engine().lightstyles.len();
        (0..count.max(LIMIT_MAX_LIGHTSTYLES))
            .filter_map(|style| self.style_message(style, Telling::Entering))
            .collect()
    }

    /// `SV_SendLightstyle` (FTEBI-32.2): `None` for a style past id's that a client which comes in
    /// needs no word of.
    fn style_message(&self, style: usize, telling: Telling) -> Option<Vec<u8>> {
        let text = self.server.builtins.engine().lightstyles.get(style);
        let text = text.and_then(Option::as_ref);
        if style >= LIMIT_MAX_LIGHTSTYLES && telling == Telling::Entering && text.is_none() {
            return None;
        }
        let number = i32::try_from(style).unwrap_or(0);
        let color = self.server.fteqw.style_colors.get(&style);
        let color = text.and(color).copied().unwrap_or(Vec3::splat(1.0)).get();
        let is_plain = |part: &f32| *part == 0.0 || part - 1.0 == 0.0;
        let mut parts = 0;
        for (bit, part) in COLOR_BITS.into_iter().zip(color) {
            if part != 0.0 {
                parts |= bit;
            }
        }
        if !color.iter().all(is_plain) {
            parts = TINTED | ALL_COLORS;
        }
        if number > BYTE {
            parts |= WIDE;
        }
        let message = self.message_of(|message| {
            if parts == ALL_COLORS {
                message.write_byte(SVC_LIGHTSTYLE);
                message.write_byte(number);
            } else {
                message.write_byte(SVC_COLORED_STYLE);
                message.write_byte(number & BYTE);
                message.write_byte(parts);
            }
            if parts & WIDE != 0 {
                message.write_byte(number.wrapping_shr(BYTE_BITS));
            }
            if parts & TINTED != 0 {
                for part in color {
                    let tint = (part * TINT_SCALE).clamp(-BRIGHTEST, BRIGHTEST);
                    message.write_short(float_to_int(tint));
                }
            }
            message.write_string(text.map_or_default(String::as_bytes));
        });
        Some(message)
    }
}
