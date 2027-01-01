// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_sprintf_internal

//! Writing what one directive stands for.

use qc_types::PROGS_VECTOR_SLOTS;
use std::fmt::Write as _;

use super::directive::{Directive, Flags, Kind, MAX_PRECISION, Reader};
use super::{Aligned, Args, Out, Side};
use crate::BuiltinError;

/// The longest buffer written to, FTE's: a wider field only adds what does not fit.
const LONGEST_BUFFER: usize = 65536;

/// A wide argument's high word's shift.
const WORD_BITS: u32 = 32;

/// `uint64_t`'s top bit, set back after the value less 2^63 is converted.
const TOP_BIT: u64 = 1 << 63;

/// A floating conversion's precision when none is given (BUILTIN-18.8).
const DEFAULT_PRECISION: usize = 6;

/// `%g` writes `%f` while the exponent is from -4 to below the precision (BUILTIN-18.8).
const GENERAL_LOWEST_EXPONENT: i64 = -4;

/// What `quotedbuf` keeps for the closing quote and its terminator past the text.
const QUOTED_ROOM: usize = 4;

/// Whether a conversion may pad with zeros under the `0` flag: not a character or a string, not
/// an integer with a precision, not an infinity or a NaN.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ZeroPad {
    /// Zeros between the sign and the digits.
    Allowed,
    /// Spaces.
    Never,
}

/// Whether argument `arg` was passed: `(a) >= firstarg && (a) < qcvm->argc`.
fn present(args: &dyn Args, first: usize, arg: usize) -> bool {
    arg >= first && arg < args.count()
}

/// `GETARG_FLOAT`.
pub(super) fn float_arg(args: &dyn Args, first: usize, arg: usize) -> f32 {
    if present(args, first, arg) {
        f32::from_bits(args.word(arg, 0))
    } else {
        0.0
    }
}

/// The 64 bits of argument `arg`'s first two slots, `G_DOUBLE` and `G_INT64`.
fn wide_bits(args: &dyn Args, first: usize, arg: usize) -> u64 {
    if present(args, first, arg) {
        u64::from(args.word(arg, 0)) | (u64::from(args.word(arg, 1)) << WORD_BITS)
    } else {
        0
    }
}

/// `GETARG_INT`.
fn int_arg(args: &dyn Args, first: usize, arg: usize) -> i32 {
    if present(args, first, arg) {
        i32::from_ne_bytes(args.word(arg, 0).to_ne_bytes())
    } else {
        0
    }
}

/// 2^63, where a 64-bit integer's range ends.
const TWO_63: f64 = f64::from_bits(0x43E0_0000_0000_0000);

/// x86-64's `cvttss2si` and `cvttsd2si` to 64 bits, which a C cast to `int64_t` compiles to:
/// truncation, and `INT64_MIN` for NaN and a value out of range.
fn to_i64(value: f64) -> i64 {
    if (-TWO_63..TWO_63).contains(&value) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "BUILTIN-18.8: inside the range the cast truncates as cvttsd2si does"
        )]
        let truncated = value.trunc() as i64;
        truncated
    } else {
        i64::MIN
    }
}

/// A C cast of a double to `uint64_t` on x86-64: below 2^63 `cvttsd2si`, from 2^63 the value
/// less 2^63 converted and its top bit set.
fn to_u64(value: f64) -> u64 {
    if value < TWO_63 {
        u64::from_ne_bytes(to_i64(value).to_ne_bytes())
    } else {
        u64::from_ne_bytes(to_i64(value - TWO_63).to_ne_bytes()) ^ TOP_BIT
    }
}

/// A C cast of a float to `int` on x86-64, `cvttss2si`: `INT32_MIN` out of range.
pub(super) fn float_to_i32(value: f32) -> i32 {
    i32::try_from(to_i64(f64::from(value))).unwrap_or(i32::MIN)
}

impl Directive {
    /// `GETARG_SNUMERIC (int64_t, a)`.
    fn signed_arg(&self, args: &dyn Args, first: usize) -> i64 {
        match (self.wide, self.kind) {
            (true, Kind::Float) => to_i64(f64::from_bits(wide_bits(args, first, self.arg))),
            (true, Kind::Integer) => {
                i64::from_ne_bytes(wide_bits(args, first, self.arg).to_ne_bytes())
            }
            (false, Kind::Float) => to_i64(f64::from(float_arg(args, first, self.arg))),
            (false, Kind::Integer) => i64::from(int_arg(args, first, self.arg)),
        }
    }

    /// `GETARG_UNUMERIC (uint64_t, a)`.
    fn unsigned_arg(&self, args: &dyn Args, first: usize) -> u64 {
        match (self.wide, self.kind) {
            (true, Kind::Float) => to_u64(f64::from_bits(wide_bits(args, first, self.arg))),
            (true, Kind::Integer) => wide_bits(args, first, self.arg),
            (false, Kind::Float) => to_u64(f64::from(float_arg(args, first, self.arg))),
            (false, Kind::Integer) => u64::from(u32::from_ne_bytes(
                int_arg(args, first, self.arg).to_ne_bytes(),
            )),
        }
    }

    /// `GETARG_SNUMERIC (double, a)`.
    fn double_arg(&self, args: &dyn Args, first: usize) -> f64 {
        match (self.wide, self.kind) {
            (true, Kind::Float) => f64::from_bits(wide_bits(args, first, self.arg)),
            #[expect(
                clippy::cast_precision_loss,
                reason = "BUILTIN-18.8: C's (double) of an int64_t rounds to nearest as this does"
            )]
            (true, Kind::Integer) => {
                i64::from_ne_bytes(wide_bits(args, first, self.arg).to_ne_bytes()) as f64
            }
            (false, Kind::Float) => f64::from(float_arg(args, first, self.arg)),
            (false, Kind::Integer) => f64::from(int_arg(args, first, self.arg)),
        }
    }

    /// Writes the directive; `false` for a conversion letter vkQuake does not know, which ends
    /// the output.
    pub(super) fn convert(
        &self,
        reader: &Reader<'_>,
        args: &mut dyn Args,
        out: &mut Out,
    ) -> Result<bool, BuiltinError> {
        let first = reader.first;
        let text = match self.conversion {
            b'd' | b'i' => {
                let value = self.signed_arg(&*args, first);
                let sign = if value < 0 {
                    "-"
                } else if self.flags.plus {
                    "+"
                } else if self.flags.space {
                    " "
                } else {
                    ""
                };
                self.integer(sign, value.unsigned_abs().to_string(), "")
            }
            b'o' | b'u' | b'x' | b'X' | b'p' | b'P' => {
                let value = self.unsigned_arg(&*args, first);
                let (digits, prefix) = match self.conversion {
                    b'o' => (format!("{value:o}"), ""),
                    b'u' => (value.to_string(), ""),
                    b'x' | b'p' => (format!("{value:x}"), if value == 0 { "" } else { "0x" }),
                    _ => (format!("{value:X}"), if value == 0 { "" } else { "0X" }),
                };
                let prefix = if self.flags.alternate { prefix } else { "" };
                self.integer("", digits, prefix)
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                self.floating(self.conversion, self.double_arg(&*args, first))
            }
            b'v' | b'V' => {
                let conversion = if self.conversion == b'v' { b'g' } else { b'G' };
                let mut parts = Vec::new();
                for offset in 0..PROGS_VECTOR_SLOTS {
                    let value = if present(&*args, first, self.arg) {
                        let word = args.word(self.arg, offset);
                        match self.kind {
                            Kind::Float => f64::from(f32::from_bits(word)),
                            Kind::Integer => f64::from(i32::from_ne_bytes(word.to_ne_bytes())),
                        }
                    } else {
                        0.0
                    };
                    parts.push(self.floating(conversion, value));
                }
                parts.join(&b' ')
            }
            b'c' => {
                let value = match self.kind {
                    Kind::Float => to_i64(f64::from(float_arg(&*args, first, self.arg))),
                    Kind::Integer => i64::from(int_arg(&*args, first, self.arg)),
                };
                let [a, b, c, d, ..] = value.to_le_bytes();
                let text = if self.flags.alternate {
                    vec![a]
                } else {
                    args.character(u32::from_le_bytes([a, b, c, d]))
                };
                self.character(args, &text)
            }
            b's' => {
                let text = self.string_arg(args, first)?;
                self.text(args, &text)
            }
            b'S' => {
                let text = self.string_arg(args, first)?;
                let text = args.quoted(&text);
                self.text(args, &text)
            }
            _ => return Ok(false),
        };
        out.write(&text);
        Ok(true)
    }

    /// `%s` and `%S`.
    fn text(&self, args: &mut dyn Args, text: &[u8]) -> Vec<u8> {
        self.aligned(args, text).unwrap_or_else(|| {
            let kept = cut(text, self.precision);
            self.flags.pad(self.width, Vec::new(), kept, ZeroPad::Never)
        })
    }

    /// `%c`, which has no precision where a width counts bytes.
    fn character(&self, args: &mut dyn Args, text: &[u8]) -> Vec<u8> {
        self.aligned(args, text).unwrap_or_else(|| {
            let text = text.to_vec();
            self.flags.pad(self.width, Vec::new(), text, ZeroPad::Never)
        })
    }

    /// `text` where a width counts characters, which `#` says it does not.
    fn aligned(&self, args: &mut dyn Args, text: &[u8]) -> Option<Vec<u8>> {
        if self.flags.alternate {
            return None;
        }
        let how = Aligned {
            side: if self.flags.left {
                Side::Left
            } else {
                Side::Right
            },
            width: usize::try_from(self.width).unwrap_or(0),
            precision: self.precision,
        };
        args.aligned(text, how)
    }

    /// `GETARG_STRING`: the directive's argument's text, empty when it was not passed.
    fn string_arg(&self, args: &mut dyn Args, first: usize) -> Result<Vec<u8>, BuiltinError> {
        if present(&*args, first, self.arg) {
            args.string(self.arg)
        } else {
            Ok(Vec::new())
        }
    }

    /// An integer conversion: `digits` of the magnitude, at least `precision` of them and none for
    /// a zero with precision 0, after `sign` and `prefix`, padded to the width.
    fn integer(&self, sign: &str, digits: String, prefix: &str) -> Vec<u8> {
        // Every base writes a zero as `0`.
        let zero = digits == "0";
        let mut digits = digits.into_bytes();
        if let Some(precision) = self.precision {
            if precision == 0 && zero {
                digits.clear();
            }
            if digits.len() < precision {
                let mut padded = vec![b'0'; precision.saturating_sub(digits.len())];
                padded.append(&mut digits);
                digits = padded;
            }
        }
        if self.conversion == b'o' && self.flags.alternate && digits.first() != Some(&b'0') {
            digits.insert(0, b'0');
        }
        let mut head = sign.as_bytes().to_vec();
        head.extend_from_slice(prefix.as_bytes());
        let zeros = if self.precision.is_none() {
            ZeroPad::Allowed
        } else {
            ZeroPad::Never
        };
        self.flags.pad(self.width, head, digits, zeros)
    }

    /// A floating conversion `e`, `E`, `f`, `F`, `g` or `G` of `value`, as glibc writes it.
    fn floating(&self, conversion: u8, value: f64) -> Vec<u8> {
        let upper = conversion.is_ascii_uppercase();
        let sign = if value.is_sign_negative() {
            "-"
        } else if self.flags.plus {
            "+"
        } else if self.flags.space {
            " "
        } else {
            ""
        };
        let magnitude = value.abs();
        let body = if magnitude.is_nan() {
            String::from(if upper { "NAN" } else { "nan" })
        } else if magnitude.is_infinite() {
            String::from(if upper { "INF" } else { "inf" })
        } else {
            let precision = self.precision.unwrap_or(DEFAULT_PRECISION);
            let text = match conversion.to_ascii_lowercase() {
                b'f' => self.flags.fixed(magnitude, precision),
                b'e' => self.flags.exponent(magnitude, precision),
                _ => self.flags.general(magnitude, precision),
            };
            if upper {
                text.to_ascii_uppercase()
            } else {
                text
            }
        };
        self.flags.pad(
            self.width,
            sign.as_bytes().to_vec(),
            body.into_bytes(),
            if value.is_finite() {
                ZeroPad::Allowed
            } else {
                ZeroPad::Never
            },
        )
    }
}

impl Flags {
    /// `head` and `body` padded to `width`: on the right with `-`, with zeros between them when
    /// the conversion and the `0` flag allow, else with spaces before.
    fn pad(self, width: i64, head: Vec<u8>, body: Vec<u8>, zeros: ZeroPad) -> Vec<u8> {
        let len = head.len().saturating_add(body.len());
        let width = usize::try_from(width).unwrap_or(0).min(LONGEST_BUFFER);
        let fill = width.saturating_sub(len);
        let mut out = Vec::with_capacity(len.saturating_add(fill));
        if self.left {
            out.extend(head);
            out.extend(body);
            out.resize(out.len().saturating_add(fill), b' ');
        } else if self.zero_pad && zeros == ZeroPad::Allowed {
            out.extend(head);
            out.resize(out.len().saturating_add(fill), b'0');
            out.extend(body);
        } else {
            out.resize(fill, b' ');
            out.extend(head);
            out.extend(body);
        }
        out
    }
    /// `%f`: the value rounded to `precision` places, a point kept with `#`.
    fn fixed(self, value: f64, precision: usize) -> String {
        // `%g` asks for more places than it has digits when the value is below 0.1.
        let precision = precision.min(MAX_PRECISION);
        let mut text = format!("{value:.precision$}");
        if precision == 0 && self.alternate {
            text.push('.');
        }
        text
    }
    /// `%e`: one digit, `precision` places and an exponent of at least two digits with its sign.
    fn exponent(self, value: f64, precision: usize) -> String {
        let (mantissa, exp) = split_exponent(value, precision);
        let mut text = mantissa;
        if precision == 0 && self.alternate {
            text.push('.');
        }
        let sign = if exp < 0 { '-' } else { '+' };
        text.push('e');
        text.push(sign);
        _ = write!(text, "{:02}", exp.unsigned_abs());
        text
    }
    /// `%g`: `%e` or `%f` by the exponent `%e` would show, `P` significant digits, and trailing
    /// zeros and a trailing point removed unless `#`.
    fn general(self, value: f64, precision: usize) -> String {
        let p = precision.max(1);
        let (_, x) = split_exponent(value, p.saturating_sub(1));
        let p_i = i64::try_from(p).unwrap_or(i64::MAX);
        let x = i64::from(x);
        let text = if p_i > x && x >= GENERAL_LOWEST_EXPONENT {
            let places = usize::try_from(p_i.saturating_sub(1).saturating_sub(x)).unwrap_or(0);
            self.fixed(value, places)
        } else {
            self.exponent(value, p.saturating_sub(1))
        };
        if self.alternate {
            return text;
        }
        let (number, tail) = match text.find('e') {
            Some(at) => text.split_at(at),
            None => (text.as_str(), ""),
        };
        let number = if number.contains('.') {
            number.trim_end_matches('0').trim_end_matches('.')
        } else {
            number
        };
        format!("{number}{tail}")
    }
}

/// `%g` of `value`, with no flags and the usual precision.
#[must_use]
pub fn general(value: f64) -> String {
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let digits = if value.is_nan() {
        "nan".to_owned()
    } else if value.is_infinite() {
        "inf".to_owned()
    } else {
        Flags::default().general(value.abs(), DEFAULT_PRECISION)
    };
    format!("{sign}{digits}")
}

/// `%S`'s argument quoted for tokenizing: in double quotes, a leading `\` too and `\n`, `\r`
/// and `\"` escaped when it has one of those, or would not fit `quotedbuf`.
pub(super) fn quoted(text: &[u8]) -> Vec<u8> {
    const QUOTED_LEN: usize = 65536;
    let mut buf = vec![b'\\', b'"'];
    let mut warn = false;
    let mut leftover = false;
    for &byte in text {
        if buf.len() >= QUOTED_LEN.saturating_sub(QUOTED_ROOM) {
            leftover = true;
            break;
        }
        match byte {
            b'\n' => {
                buf.extend_from_slice(b"\\n");
                warn = true;
            }
            b'\r' => {
                buf.extend_from_slice(b"\\r");
                warn = true;
            }
            b'"' => {
                buf.extend_from_slice(b"\\\"");
                warn = true;
            }
            _ => buf.push(byte),
        }
    }
    buf.push(b'"');
    if warn || leftover {
        buf
    } else {
        buf.split_off(1)
    }
}

/// `text` cut to `precision` bytes, as `%.Ns` reads at most N.
fn cut(text: &[u8], precision: Option<usize>) -> Vec<u8> {
    let end = precision.map_or(text.len(), |p| p.min(text.len()));
    text.get(..end).unwrap_or(text).to_vec()
}

/// Rust's `{:.precision$e}` of `value` as its mantissa and its exponent.
fn split_exponent(value: f64, precision: usize) -> (String, i32) {
    let text = format!("{value:.precision$e}");
    match text.split_once('e') {
        Some((mantissa, exp)) => (mantissa.to_owned(), exp.parse().unwrap_or(0)),
        None => (text, 0),
    }
}
