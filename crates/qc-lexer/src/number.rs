// SPDX-License-Identifier: GPL-3.0-or-later

//! Numbers, as each dialect reads them.

use qc_diag::{Code, Span};

use super::Lexer;
use super::atof::atof;
use super::convert::{c_atoi, f32_to_i64, f64_to_i64, hex_float, i64_to_f64, int_to_f32};
use super::flags::LexFlag;
use super::token::TokenKind;

/// The sign a number is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Plus,
    Minus,
}

/// The base a number is written in (FTEF-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    Octal,
    Decimal,
    Hex,
}

impl Base {
    /// How many digits the base has.
    const fn radix(self) -> u64 {
        match self {
            Self::Octal => 8,
            Self::Decimal => 10,
            Self::Hex => 16,
        }
    }
}

/// The base whose digits are `0` to `9` and every letter.
const LETTER_DIGITS: u32 = 36;

/// Whether a number is written with a type suffix, such as the `i` of `1i` (FTEF-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TypeSuffix {
    Written,
    Absent,
}

/// The `int` that `pr_immediate._int = num;` keeps of `whole`; an error, with that `int`, when
/// FTEQCC warns that it is not the number, which it does not when the `int` is negative.
fn as_int(whole: i64) -> Result<i32, i32> {
    let [a, b, c, d, ..] = whole.to_le_bytes();
    let int = i32::from_le_bytes([a, b, c, d]);
    if i64::from(int) != whole && int >= 0 {
        Err(int)
    } else {
        Ok(int)
    }
}

impl Lexer<'_> {
    /// A number as `PR_LexNumber` reads it: the first byte whatever it is, then digits and
    /// dots, converted with `atof` (QC-4.1, QC-5.1). In an FTEQCC dialect, where only a vector
    /// component is read here, a trailing lowercase `f`, as `QCC_PR_LexFloat` skips it, is part
    /// of the token but not of the value (FTEF-13.6).
    pub(super) fn number(&mut self) -> f32 {
        let start = self.pos;
        self.bump(1);
        while self
            .peek(0)
            .is_some_and(|b| b.is_ascii_digit() || b == b'.')
        {
            self.bump(1);
        }
        let span = Span::new(start, self.pos);
        let value = atof(self.bytes(span));
        if self.dialect.has_fteqcc_extensions() && self.peek(0) == Some(b'f') {
            self.bump(1);
        }
        self.check_length(self.pos.saturating_sub(start), span);
        value
    }

    /// A number as FTEQCC's `QCC_PR_LexNumber` reads it (FTEF-3.1, FTEF-3.2): an optional
    /// `-`, then `0x` for base 16 or a leading `0` for base 8, the digits of the base, and a
    /// type suffix (`i`, `u`, `l` in their combinations, `f` or `d`) that is part of the token
    /// but not of the value; a `.` not followed by another `.` starts a fraction, read with
    /// `atof` and ended by an optional `f` or `d`. The value is kept as a float: the literal's
    /// type is the compiler's (FTEF-3.5).
    pub(super) fn fteqcc_number(&mut self) -> f32 {
        let start = self.pos;
        let sign = if self.peek(0) == Some(b'-') {
            self.bump(1);
            Sign::Minus
        } else {
            Sign::Plus
        };
        let base = self.base();
        let digits = self.pos;
        let whole = self.digits(base);
        if self.peek(0) == Some(b'.') && self.peek(1) != Some(b'.') {
            return self.fraction(start, sign, base, digits);
        }
        // `longlong num`: the digits accumulate in a signed 64-bit integer, which wraps on the
        // two's complement builds FTEQCC runs on (FTEF-13.19).
        let whole = i64::from_le_bytes(whole.to_le_bytes());
        let whole = match sign {
            Sign::Plus => whole,
            Sign::Minus => whole.wrapping_neg(),
        };
        let suffix = self.type_suffix(start, whole);
        self.check_length(self.pos.saturating_sub(start), Span::new(start, self.pos));
        self.check_suffix(start, self.pos);
        match suffix {
            // `(float)(num*sign)`: the whole number rounded to the nearest float.
            TypeSuffix::Written => int_to_f32(whole),
            TypeSuffix::Absent => self.untyped(start, base, whole),
        }
    }

    /// The base a number is written in, at its first byte after any `-`, whose `0x` or leading
    /// `0` is passed over.
    fn base(&mut self) -> Base {
        match (self.peek(0), self.peek(1)) {
            (Some(b'0'), Some(b'x' | b'X')) => {
                self.bump(2);
                Base::Hex
            }
            (Some(b'0'), _) => {
                self.bump(1);
                // FTEF-13.19: `if (*pr_file_p >= '0' && *pr_file_p <= '9')`.
                if self.peek(0).is_some_and(|b| b.is_ascii_digit()) {
                    let zero = self.pos.saturating_sub(1);
                    self.error(
                        Code::W0110,
                        "A leading 0 is interpreted as base-8.",
                        Span::new(zero, self.pos),
                    );
                }
                Base::Octal
            }
            _ => Base::Decimal,
        }
    }

    /// The value of the digits of `base` from here, wrapping at 64 bits.
    fn digits(&mut self, base: Base) -> u64 {
        let radix = base.radix();
        let mut value: u64 = 0;
        while let Some(digit) = self
            .peek(0)
            .and_then(|c| char::from(c).to_digit(LETTER_DIGITS))
            .map(u64::from)
            .filter(|&digit| digit < radix)
        {
            value = value.wrapping_mul(radix).wrapping_add(digit);
            self.bump(1);
        }
        value
    }

    /// The rest of the number from `start` at the `.` of its fraction, the digits before which
    /// start at `digits`.
    fn fraction(&mut self, start: usize, sign: Sign, base: Base, digits: usize) -> f32 {
        let whole = Span::new(digits, self.pos);
        self.bump(1);
        let fraction = self.pos;
        while self.peek(0).is_some_and(|b| b.is_ascii_digit()) {
            self.bump(1);
        }
        let value = if base == Base::Hex {
            // FTE-23.2: C's `atof` reads `0x` and a fraction as a hexadecimal float.
            let fraction = self.bytes(Span::new(fraction, self.pos));
            let value = hex_float(self.bytes(whole), fraction);
            match sign {
                Sign::Plus => value,
                Sign::Minus => -value,
            }
        } else {
            atof(self.bytes(Span::new(start, self.pos)))
        };
        // `pr_file_p++; break;` passes over an `f` or `d` that is not put in `pr_token`.
        let text_end = self.pos;
        if matches!(self.peek(0), Some(b'f' | b'F' | b'd' | b'D')) {
            self.bump(1);
        }
        self.check_length(self.pos.saturating_sub(start), Span::new(start, self.pos));
        self.check_suffix(start, text_end);
        value
    }

    /// Passes over the type suffix of the whole number `whole` from `start`, if it has one, which
    /// sets `pr_immediate_type`, with FTEQCC's warning when the type does not hold the number.
    fn type_suffix(&mut self, start: usize, whole: i64) -> TypeSuffix {
        let fits = match self.peek(0) {
            Some(b'f' | b'F') => {
                self.bump(1);
                // `if ((longlong)pr_immediate._float != (longlong)num)`.
                f32_to_i64(int_to_f32(whole)) == whole
            }
            Some(b'd' | b'D') => {
                self.bump(1);
                f64_to_i64(i64_to_f64(whole)) == whole
            }
            Some(c @ (b'i' | b'I' | b'u' | b'U' | b'l' | b'L')) => {
                // `if (islong >= (flag_ILP32?2:1))`: 64 bits (FTEF-12.12).
                let ls = self.integer_suffix(c);
                let long = ls >= if self.flags.has(LexFlag::Ilp32) { 2 } else { 1 };
                long || as_int(whole).is_ok()
            }
            _ => return TypeSuffix::Absent,
        };
        if !fits {
            self.overflow(start, "numerical overflow".to_owned());
        }
        TypeSuffix::Written
    }

    /// The value of the whole number `whole` from `start`, which has no type suffix.
    fn untyped(&mut self, start: usize, base: Base, whole: i64) -> f32 {
        let value = int_to_f32(whole);
        // FTEF-12.12: with `assumeint` a number with no suffix is an integer, whose value this
        // profile keeps as a float (FTEF-13.5), with no float's warning.
        if self.flags.has(LexFlag::AssumeInt) || base != Base::Hex {
            return value;
        }
        // FTEF-12.12: with `qccx` a hex number is `goto qccxhex;`, an `int` whose bits are the
        // float.
        if self.flags.has(LexFlag::Qccx) {
            let int = as_int(whole).unwrap_or_else(|int| {
                self.overflow(start, "numerical overflow".to_owned());
                int
            });
            return f32::from_bits(int.cast_unsigned());
        }
        // `if ((longlong)pr_immediate._float != (longlong)num && base == 16)`: "numerical
        // overflow %lld will be rounded to %f".
        if f32_to_i64(value) != whole {
            let message = format!(
                "numerical overflow {whole} will be rounded to {:.6}",
                f64::from(value)
            );
            self.overflow(start, message);
        }
        value
    }

    /// FTEQCC's warning "numerical overflow" (`WARN_OVERFLOW`, F312) at the number from
    /// `start` (FTEF-13.19).
    fn overflow(&mut self, start: usize, message: String) {
        self.error(Code::W0111, message, Span::new(start, self.pos));
    }

    /// FTEQCC's "bad suffix on number" after the number from `start`, whose `pr_token` is its
    /// text to `text_end` (FTEF-13.17): `QCC_PR_ParseWarning(ERR_NOTANUMBER, ...)`, an error as
    /// its code is an `ERR_` one, when a letter, a digit, `_` or a byte of 0x80 or more follows.
    fn check_suffix(&mut self, start: usize, text_end: usize) {
        let junk = self
            .peek(0)
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80);
        if !junk {
            return;
        }
        // `pr_token[tokenlen++] = 'x';` writes a lowercase `x` for `0X` too.
        let mut token = self.word_text(Span::new(start, text_end));
        if let Some(at) = token.find("0X") {
            token.replace_range(at..at.saturating_add(2), "0x");
        }
        self.error(
            Code::E0124,
            format!("bad suffix on number {token}"),
            Span::new(start, self.pos),
        );
    }

    /// The integer suffix of an FTEQCC number, whose first byte `c` is next: `i` or `u`, then
    /// an optional `l` or `ll`; or `l` or `ll`, then an optional `i` or `u` (FTEF-3.1).
    /// Returns how many `l`s it has, FTEQCC's `islong` (`islong >= (flag_ILP32?2:1)`, FTEF-13.19,
    /// FTEF-12.12).
    fn integer_suffix(&mut self, c: u8) -> u8 {
        self.bump(1);
        if matches!(c, b'l' | b'L') {
            let mut ls = 1;
            if self.peek(0) == Some(c) {
                self.bump(1);
                ls = 2;
            }
            if matches!(self.peek(0), Some(b'i' | b'I' | b'u' | b'U')) {
                self.bump(1);
            }
            ls
        } else if let Some(l @ (b'l' | b'L')) = self.peek(0) {
            self.bump(1);
            if self.peek(0) == Some(l) {
                self.bump(1);
                return 2;
            }
            1
        } else {
            0
        }
    }

    /// Whether FTEQCC's `qccx` flag is on, in an FTEQCC dialect (FTEF-12.12), and reads a character
    /// constant, a `%N` or a `:` in a string as QCCX does.
    pub(super) const fn qccx(&self) -> bool {
        self.dialect.has_fteqcc_extensions() && self.flags.has(LexFlag::Qccx)
    }

    /// FTEQCC's F313 warning at the token from `start` (FTEF-12.12).
    pub(super) fn denormal(&mut self, start: usize, message: &str) {
        self.error(Code::W0121, message, Span::new(start, self.pos));
    }

    /// QCCX's `%N`, at its `%` under the `qccx` flag (FTEF-12.12): "denormalized immediate", and
    /// a float whose bits are the `int` `QCC_PR_LexInteger` reads after the `%`.
    pub(super) fn denormal_immediate(&mut self) {
        let start = self.pos;
        self.bump(1);
        let digits = self.pos;
        if self.peek(0) == Some(b'0') && matches!(self.peek(1), Some(b'x' | b'X')) {
            self.bump(2);
        }
        // `do { ... } while (...)`: the first byte is taken whatever it is.
        self.bump(1);
        while self.peek(0).is_some_and(|b| {
            b.is_ascii_digit()
                || (b'a'..=b'f').contains(&b)
                || (b == b'.' && self.peek(1) != Some(b'.'))
        }) {
            self.bump(1);
        }
        // `return atoi (pr_token);`, which reads a hex number's `0` only.
        let text = self.bytes(Span::new(digits, self.pos)).to_vec();
        let bits = c_atoi(&text);
        self.denormal(start, "denormalized immediate");
        self.push(
            TokenKind::Float(f32::from_bits(bits.cast_unsigned())),
            start,
        );
    }
}
