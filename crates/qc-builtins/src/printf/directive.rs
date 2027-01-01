// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_sprintf_internal

//! Reading one directive of a format, such as `%5.2f`.

use qc_types::c_int;

use super::Args;
use super::convert::{float_arg, float_to_i32};
use crate::DECIMAL;

/// The longest precision written out. A longer one only adds digits past the buffer, or
/// zeros that `%g` strips, since a double's exact decimal has fewer than 1100 digits after
/// its point. It is also the most that Rust's own formatting takes.
pub(super) const MAX_PRECISION: usize = 65535;

/// `%p`'s width when none is given, eight hexadecimal digits (BUILTIN-18.8).
const POINTER_WIDTH: i64 = 8;

/// The flags of a directive, `PRINTF_*`.
#[derive(Clone, Copy, Default)]
pub(super) struct Flags {
    pub(super) alternate: bool,
    pub(super) zero_pad: bool,
    pub(super) left: bool,
    pub(super) space: bool,
    pub(super) plus: bool,
}

/// Whether a numeric argument is read as a float or an integer (`isfloat`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Float,
    Integer,
}

/// One directive, read up to its conversion letter.
pub(super) struct Directive {
    pub(super) flags: Flags,
    pub(super) width: i64,
    pub(super) precision: Option<usize>,
    pub(super) kind: Kind,
    pub(super) wide: bool,
    pub(super) arg: usize,
    pub(super) conversion: u8,
}

/// Where the reader is in the format, and the next argument a directive takes.
pub(super) struct Reader<'f> {
    pub(super) format: &'f [u8],
    pub(super) at: usize,
    pub(super) first: usize,
    pub(super) next_arg: usize,
}

impl Reader<'_> {
    /// The byte at the reader, 0 past the end, as the C string's terminator.
    pub(super) fn peek(&self) -> u8 {
        self.format.get(self.at).copied().unwrap_or(0)
    }

    /// The decimal number at the reader, `strtol (s, &err, 10)` of digits stored in an `int`,
    /// and moves past it.
    fn number(&mut self) -> i64 {
        i64::from(c_int(self.long()))
    }

    /// `strtol (s, &err, 10)` of the digits at the reader, saturating at `LONG_MAX`.
    fn long(&mut self) -> i64 {
        let mut value = 0_i64;
        while self.peek().is_ascii_digit() {
            value = value
                .saturating_mul(i64::from(DECIMAL))
                .saturating_add(i64::from(self.peek().saturating_sub(b'0')));
            self.at = self.at.saturating_add(1);
        }
        value
    }

    /// The argument a `*` takes: `N$` after it, else the next one.
    fn star_arg(&mut self) -> Option<usize> {
        if self.peek().is_ascii_digit() {
            let n = self.number();
            if self.peek() != b'$' {
                return None;
            }
            self.at = self.at.saturating_add(1);
            Some(arg_position(n, self.first))
        } else {
            let arg = self.next_arg;
            self.next_arg = self.next_arg.saturating_add(1);
            Some(arg)
        }
    }

    /// The directive after a `%`, up to its conversion letter, which the reader is left at;
    /// `None` for an invalid one, which ends the output (`goto finished`).
    pub(super) fn directive(&mut self, args: &mut dyn Args) -> Option<Directive> {
        let mut flags = Flags::default();
        let mut width = -1_i64;
        let mut arg = None;
        if self.peek().is_ascii_digit() {
            let leading_zero = self.peek() == b'0';
            let n = self.number();
            if self.peek() == b'$' {
                arg = Some(arg_position(n, self.first));
                self.at = self.at.saturating_add(1);
            } else {
                if leading_zero {
                    flags.zero_pad = true;
                }
                width = if leading_zero && n == 0 { -1 } else { n };
            }
        }
        if width < 0 {
            loop {
                match self.peek() {
                    b'#' => flags.alternate = true,
                    b'0' => flags.zero_pad = true,
                    b'-' => flags.left = true,
                    b' ' => flags.space = true,
                    b'+' => flags.plus = true,
                    _ => break,
                }
                self.at = self.at.saturating_add(1);
            }
            if self.peek() == b'*' {
                self.at = self.at.saturating_add(1);
                let from = self.star_arg()?;
                let value = float_to_i32(float_arg(&*args, self.first, from));
                if value < 0 {
                    flags.left = true;
                }
                // `width = -width`, which leaves INT_MIN negative, as x86 does.
                width = i64::from(if value < 0 {
                    value.wrapping_neg()
                } else {
                    value
                });
            } else if self.peek().is_ascii_digit() {
                width = self.number();
            }
        }
        let mut precision = None;
        if self.peek() == b'.' {
            self.at = self.at.saturating_add(1);
            if self.peek() == b'*' {
                self.at = self.at.saturating_add(1);
                let from = self.star_arg()?;
                let value = float_to_i32(float_arg(&*args, self.first, from));
                precision = usize::try_from(value).ok();
            } else if self.peek().is_ascii_digit() {
                precision = usize::try_from(self.number()).ok();
            } else {
                return None;
            }
        }
        let mut kind = None;
        let mut wide = false;
        loop {
            match self.peek() {
                b'h' => kind = Some(Kind::Float),
                b'l' | b'L' => kind = Some(Kind::Integer),
                b'q' => wide = true,
                b'j' | b'z' | b't' => {}
                _ => break,
            }
            self.at = self.at.saturating_add(1);
        }
        let conversion = self.peek();
        if matches!(conversion, b'p' | b'P') {
            flags.zero_pad = true;
            if width < 0 {
                width = POINTER_WIDTH;
            }
            kind = kind.or(Some(Kind::Integer));
        } else if conversion == b'i' {
            kind = kind.or(Some(Kind::Integer));
        }
        let arg = arg.unwrap_or_else(|| {
            let next = self.next_arg;
            self.next_arg = self.next_arg.saturating_add(1);
            next
        });
        Some(Directive {
            flags,
            width: width.max(0),
            precision: precision.map(|p| p.min(MAX_PRECISION)),
            kind: kind.unwrap_or(Kind::Float),
            wide,
            arg,
            conversion,
        })
    }
}

/// The argument `N$` names: `N + (firstarg - 1)`.
fn arg_position(n: i64, first: usize) -> usize {
    usize::try_from(n)
        .unwrap_or(0)
        .saturating_add(first)
        .saturating_sub(1)
}
