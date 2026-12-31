// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_strpad, PF_chr2str, PF_strreplace, PF_strireplace, PF_stoh, PF_stov, PF_vtos, PF_ftos
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, Q_strncasecmp, Q_ftoa

//! The text of FTE's text and number builtins, without their parameters (FTEBI-3, FTEBI-4).

use core::cmp::Ordering;

use qc_types::PROGS_VECTOR_SLOTS;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_bytes::atof::atof;

use qs_bytes::unicode::{Encoding, Markup, unicode_encode};

/// `char result[8192]`: where most builtins make their text.
pub(crate) const LONGEST_RESULT: usize = 8192;
/// `char destbuf[4096]` of `PF_strpad` and `char resultbuf[4096]` of `PF_strreplace`.
const LONGEST_MADE: usize = 4096;
/// `char string[128]` of `PF_chr2str`.
const LONGEST_CHARACTERS: usize = 128;

/// How two texts are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Matching {
    Exact,
    AnyCase,
}

/// Which characters `chr2str` writes in the text's encoding: all, or those past a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Characters {
    Encoded,
    Bytes,
}

/// Where `strpad` puts its spaces, and how wide the text becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pad {
    Before(i32),
    After(i32),
}

impl Pad {
    /// A width below 0 is one before.
    pub(crate) const fn from_parm(width: i32) -> Self {
        if width < 0 {
            Self::Before(width.wrapping_neg())
        } else {
            Self::After(width)
        }
    }

    /// `PF_strpad`'s text (FTEBI-3.6).
    pub(crate) fn applied(self, text: &[u8]) -> Vec<u8> {
        let most = LONGEST_MADE.saturating_sub(1);
        match self {
            Self::Before(width) => {
                // A text wider than the width asks for fewer than no spaces, which C's comparison with
                // the buffer's size takes for more than it has.
                let spaces = usize::try_from(width.wrapping_sub(length(text)))
                    .unwrap_or(most)
                    .min(most);
                let mut out = vec![b' '; spaces];
                out.extend_from_slice(text);
                out.truncate(most);
                out
            }
            Self::After(width) => {
                let mut out = text.to_vec();
                out.truncate(most);
                let width = usize::try_from(width).unwrap_or(0).min(most);
                out.resize(out.len().max(width), b' ');
                out
            }
        }
    }
}

fn length(text: &[u8]) -> i32 {
    i32::try_from(text.len()).unwrap_or(i32::MAX)
}

/// `Q_strncasecmp`: -1, 0 or 1 for the first `most` bytes, all of them when `most` is below 0.
pub(crate) fn compare_ignoring_case(a: &[u8], b: &[u8], most: i32) -> i32 {
    let most = usize::try_from(most).unwrap_or(usize::MAX);
    let upper = |text: &[u8], at: usize| {
        let byte = text.get(at).copied().unwrap_or(0).to_ascii_uppercase();
        i8::from_ne_bytes([byte])
    };
    for at in 0..most.min(a.len().max(b.len())) {
        match upper(a, at).cmp(&upper(b, at)) {
            Ordering::Less => return -1,
            Ordering::Equal => {}
            Ordering::Greater => return 1,
        }
    }
    0
}

/// `PF_chr2str`'s text (FTEBI-3.7).
pub(crate) fn chr2str(codes: &[i32], encoding: Encoding, characters: Characters) -> Vec<u8> {
    let mut out = Vec::new();
    for code in codes {
        let past_a_byte = *code > i32::from(u8::MAX);
        match characters {
            Characters::Bytes if !past_a_byte => out.push(code.to_le_bytes()[0]),
            Characters::Bytes | Characters::Encoded => {
                let markup = if past_a_byte { Markup::On } else { Markup::Off };
                let room = LONGEST_CHARACTERS
                    .saturating_sub(1)
                    .saturating_sub(out.len());
                let bytes = unicode_encode(code.cast_unsigned(), room, encoding, markup);
                out.extend(bytes.unwrap_or_default());
            }
        }
    }
    // The program's text ends at the first 0.
    let end = out.iter().position(|byte| *byte == 0).unwrap_or(out.len());
    out.truncate(end);
    out
}

/// `PF_strreplace` and `PF_strireplace` (FTEBI-3.8).
pub(crate) fn replace(text: &[u8], wanted: &[u8], with: &[u8], matching: Matching) -> Vec<u8> {
    if wanted.is_empty() {
        return text.to_vec();
    }
    // A replacement as long as the buffer leaves no room, `result < resultbuf + a negative`.
    let room = LONGEST_MADE.saturating_sub(2).saturating_sub(with.len());
    let is_match = |rest: &[u8]| {
        rest.get(..wanted.len()).is_some_and(|part| match matching {
            Matching::Exact => part == wanted,
            Matching::AnyCase => part.eq_ignore_ascii_case(wanted),
        })
    };
    let mut out = Vec::new();
    let mut rest = text;
    while let [first, after @ ..] = rest {
        if out.len() >= room {
            break;
        }
        if is_match(rest) {
            out.extend_from_slice(with);
            rest = rest.get(wanted.len()..).unwrap_or_default();
        } else {
            out.push(*first);
            rest = after;
        }
    }
    out
}

/// `PF_ftos`'s text (FTEBI-4.1).
pub(crate) fn ftos(value: f32) -> Vec<u8> {
    let whole = float_to_int(value);
    #[expect(clippy::float_cmp, reason = "spec FTEBI-4.1: `if (v == (int)v)`")]
    if value == int_to_float(whole) {
        return whole.to_string().into_bytes();
    }
    q_ftoa(value)
}

/// `Q_ftoa`: as many decimal places as the number needs, without the zeros at the end.
fn q_ftoa(value: f32) -> Vec<u8> {
    /// The bits of a float's exponent, and what it is stored with.
    const EXPONENT_SHIFT: u32 = 23;
    const EXPONENT_MASK: u32 = 0xff;
    const BIAS: i32 = 127;
    /// FTE's `log10(2)`, and the places it adds.
    const DIGITS_PER_BIT: f32 = core::f32::consts::LOG10_2;
    const PLACES_ADDED: i32 = 8;
    if !value.is_finite() {
        let sign = if value.is_sign_negative() { "-" } else { "" };
        let name = if value.is_nan() { "NAN" } else { "INF" };
        return format!("{sign}1.#{name}").into_bytes();
    }
    let exponent = value.to_bits().wrapping_shr(EXPONENT_SHIFT) & EXPONENT_MASK;
    let exponent = BIAS.wrapping_sub(exponent.cast_signed());
    let places = float_to_int(int_to_float(exponent) * DIGITS_PER_BIT).wrapping_add(PLACES_ADDED);
    let Some(places) = usize::try_from(places).ok().filter(|places| *places > 0) else {
        return format!("{value:.0}").into_bytes();
    };
    let text = format!("{value:.places$}");
    text.trim_end_matches('0')
        .trim_end_matches('.')
        .as_bytes()
        .to_vec()
}

/// `PF_vtos`'s text (FTEBI-4.2).
pub(crate) fn vtos(value: [f32; 3]) -> Vec<u8> {
    let part = |value: f32| match value {
        value if value.is_nan() => "nan".to_owned(),
        value if value.is_infinite() && value < 0.0 => "-inf".to_owned(),
        value if value.is_infinite() => "inf".to_owned(),
        value => format!("{value:.6}"),
    };
    let [x, y, z] = value.map(part);
    format!("'{x} {y} {z}'").into_bytes()
}

/// `PF_stov`'s vector (FTEBI-4.4).
pub(crate) fn stov(text: &[u8]) -> [f32; 3] {
    let mut out = [0.0; PROGS_VECTOR_SLOTS];
    let mut rest = text.strip_prefix(b"'").unwrap_or(text);
    for part in &mut out {
        while let [b' ' | b'\t', after @ ..] = rest {
            rest = after;
        }
        *part = double_to_float(atof(rest));
        if *part == 0.0 && !matches!(rest.first(), Some(b'-' | b'+' | b'0'..=b'9')) {
            break;
        }
        while let [byte, after @ ..] = rest
            && !matches!(byte, b' ' | b'\t' | b'\'')
        {
            rest = after;
        }
        if rest.first() == Some(&b'\'') {
            break;
        }
    }
    out
}

/// `strtoul (text, NULL, 16)` in an `int` (FTEBI-4.5).
pub(crate) fn stoh(text: &[u8]) -> i32 {
    const HEXADECIMAL: u32 = 16;
    let mut rest = text.trim_ascii_start();
    let mut negative = false;
    if let [sign @ (b'-' | b'+'), after @ ..] = rest {
        negative = *sign == b'-';
        rest = after;
    }
    if let [b'0', b'x' | b'X', digit, ..] = rest
        && digit.is_ascii_hexdigit()
    {
        rest = rest.get(2..).unwrap_or_default();
    }
    let mut value = Some(0_u64);
    for byte in rest {
        let Some(digit) = char::from(*byte).to_digit(HEXADECIMAL) else {
            break;
        };
        value = value
            .and_then(|value| value.checked_mul(u64::from(HEXADECIMAL)))
            .and_then(|value| value.checked_add(u64::from(digit)));
    }
    // Past `ULONG_MAX` the answer is `ULONG_MAX`, whatever the sign.
    let value = match value {
        None => u64::MAX,
        Some(value) if negative => value.wrapping_neg(),
        Some(value) => value,
    };
    let [a, b, c, d, ..] = value.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

#[cfg(test)]
mod tests {
    use super::vtos;

    // spec FTEBI-4.2: a part that is no number is written as C's `printf` writes it
    #[test]
    fn vtos_writes_infinities_and_no_number() {
        let text = vtos([f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
        assert_eq!(text, b"'nan inf -inf'");
    }
}
