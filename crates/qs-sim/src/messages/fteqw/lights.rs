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
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_units::Vec3;

use super::Delivery;
use crate::builtins::{PARM0, PARM1, PARM2};
use crate::protocol::SVC_LIGHTSTYLE;
use crate::protocol::fteqw::{
    STYLE_COLORS, STYLE_TINT_SCALE, STYLE_TINTED, STYLE_WIDE, SVC_LIGHTSTYLECOL,
};
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// The bits of [`STYLE_COLORS`] together.
const ALL_COLORS: i32 = 7;
const BRIGHTEST: f32 = 32767.0;
const BYTE: i32 = 0xff;
const BYTE_BITS: u32 = 8;

/// `MAX_NET_LIGHTSTYLES`.
const MOST_STYLES: usize = 0x1_0000;
/// The length from which a style's text is longer than a client of id's has room for.
const LONG_STYLE: usize = 64;
/// `'m' - 'a'` times 22: what `getlightstylergb` makes of a style that is not set.
const UNSET: i32 = 264;
/// What a brightness of 1 is in `getlightstylergb`.
const BRIGHTNESS_SCALE: f32 = 256.0;
const LETTERS_A_SECOND: f64 = 10.0;
/// The last letter that `lightstylestatic` sets, `y`.
const LAST_LETTER: i32 = 24;
/// The light of a place that a server which loads no map lights gives.
const PLAIN_LIGHT: Vec3 = Vec3::splat(128.0);
const WHITE: Vec3 = Vec3::splat(1.0);

/// Whether a client is told of a style as it comes in, or because the style has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Telling {
    Entering,
    Changed,
}

/// How bright a letter of a style is: `a` is 0.
fn brightness(letter: u8) -> i32 {
    i32::from(letter.cast_signed()).saturating_sub(i32::from(b'a'))
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about light.
    pub(super) fn light_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Lightstyle => self.lightstyle(),
            Function::Lightstylestatic => self.lightstylestatic(),
            Function::Lightstylevalue => self.lightstylevalue(),
            Function::Getlightstyle => self.getlightstyle(),
            Function::Getlightstylergb => self.getlightstylergb(),
            Function::SvGetlight => self.set_return_vector(PLAIN_LIGHT),
            _ => return None,
        })
    }

    /// The colour that a call may give a style as parameter 2.
    fn parm_color(&self) -> Vec3 {
        if self.argc() > usize::from(PARM2) {
            Vec3::from(self.vm.parm_vector(PARM2))
        } else {
            WHITE
        }
    }

    /// `PF_lightstyle` (FTEBI-32.1).
    fn lightstyle(&mut self) -> Result<(), RunError> {
        let style = float_to_int(self.vm.parm_float(PARM0));
        let text = self.parm_text(PARM1);
        self.set_style(style, &text, self.parm_color())
    }

    /// `PF_lightstylestatic` (FTEBI-32.6).
    fn lightstylestatic(&mut self) -> Result<(), RunError> {
        let style = float_to_int(self.vm.parm_float(PARM0));
        let steps = float_to_int(self.vm.parm_float(PARM1)).clamp(0, LAST_LETTER);
        let letter = u8::try_from(steps).unwrap_or(0).saturating_add(b'a');
        self.set_style(style, &[letter], self.parm_color())
    }

    /// The text of the style that parameter 0 is, and its colour; no text when it is not set.
    fn parm_style(&self) -> (Option<&[u8]>, Vec3) {
        let style = usize::try_from(float_to_int(self.vm.parm_float(PARM0))).ok();
        let styles = &self.server.builtins.engine().lightstyles;
        let text = style.and_then(|style| styles.get(style)?.as_deref());
        let color = style.and_then(|style| self.server.fte.style_colors.get(&style));
        let color = color.copied().unwrap_or(Vec3::ZERO);
        (text.map(str::as_bytes), color)
    }

    /// `PF_lightstylevalue` (FTEBI-32.5).
    fn lightstylevalue(&mut self) -> Result<(), RunError> {
        let (text, _) = self.parm_style();
        let first = text.and_then(|text| text.first().copied());
        let value = first.map_or(0, brightness);
        self.set_return(int_to_float(value))
    }

    /// `PF_getlightstyle` (FTEBI-32.3).
    fn getlightstyle(&mut self) -> Result<(), RunError> {
        let (text, color) = self.parm_style();
        let text = text.map(<[u8]>::to_vec);
        self.vm.set_parm_vector(PARM1, color);
        self.return_text(text)
    }

    /// `PF_getlightstylergb` (FTEBI-32.4).
    fn getlightstylergb(&mut self) -> Result<(), RunError> {
        let (text, color) = self.parm_style();
        let value = match text {
            None | Some([]) => UNSET,
            Some([b'=', number @ ..]) => float_to_int(c_atof(number) * BRIGHTNESS_SCALE),
            Some(letters) => {
                let now = double_to_int(self.clock() * LETTERS_A_SECOND);
                let at = usize::try_from(now).unwrap_or(0).checked_rem(letters.len());
                let letter = at.and_then(|at| letters.get(at).copied());
                letter.map_or(0, brightness)
            }
        };
        self.set_return_vector(color * (int_to_float(value) / BRIGHTNESS_SCALE))
    }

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
        self.server.fte.style_colors.insert(number, color);
        if is_active && let Some(message) = self.style_message(number, Telling::Changed) {
            self.send_to_all(Delivery::Reliable, &message)?;
        }
        Ok(())
    }

    /// The messages that tell a client which comes in of every style: id's 64 (NET-2.4), and under
    /// FTE the ones past them that are set (FTEBI-32.2).
    pub(in crate::messages) fn style_messages(&self) -> Vec<Vec<u8>> {
        let engine = self.server.builtins.engine();
        let count = if engine.profile.starts_as_fte() {
            engine.lightstyles.len()
        } else {
            LIMIT_MAX_LIGHTSTYLES
        };
        (0..count)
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
        let color = self.server.fte.style_colors.get(&style);
        let color = text.and(color).copied().unwrap_or(WHITE).get();
        let is_plain = |part: &f32| *part == 0.0 || part - 1.0 == 0.0;
        let mut parts = 0;
        for (bit, part) in STYLE_COLORS.into_iter().zip(color) {
            if part != 0.0 {
                parts |= bit;
            }
        }
        if !color.iter().all(is_plain) {
            parts = STYLE_TINTED | ALL_COLORS;
        }
        if number > BYTE {
            parts |= STYLE_WIDE;
        }
        let message = self.message_of(|message| {
            if parts == ALL_COLORS {
                message.write_byte(SVC_LIGHTSTYLE);
                message.write_byte(number);
            } else {
                message.write_byte(SVC_LIGHTSTYLECOL);
                message.write_byte(number & BYTE);
                message.write_byte(parts);
            }
            if parts & STYLE_WIDE != 0 {
                message.write_byte(number.wrapping_shr(BYTE_BITS));
            }
            if parts & STYLE_TINTED != 0 {
                for part in color {
                    let tint = (part * STYLE_TINT_SCALE).clamp(-BRIGHTEST, BRIGHTEST);
                    message.write_short(float_to_int(tint));
                }
            }
            message.write_string(text.map_or_default(String::as_bytes));
        });
        Some(message)
    }
}
