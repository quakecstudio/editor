// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! C's `fscanf` over a file's bytes, for the directives the engines' saved-game readers use:
//! white space, ordinary characters, `%d`, `%i`, `%u`, `%f` and `%s` (ISO C99, N1256
//! 7.19.6.2), with `fgetc` and `ungetc` beside them (H2-15.6); and `printf`'s `%f`, which
//! writes the numbers they read back.

use crate::atof::strtod;
use crate::is_c_space;

/// The base of `%d` and `%u`, and the bases `%i` tells apart by a prefix.
const DECIMAL: u32 = 10;
const OCTAL: u32 = 8;
const HEXADECIMAL: u32 = 16;

/// What one conversion of [`Scan::scanf`] stored.
#[derive(Clone, Debug, PartialEq)]
pub enum Conversion {
    /// `%d` or `%i`.
    Int(i32),
    /// `%u`.
    Unsigned(u32),
    /// `%f`.
    Float(f32),
    /// `%s`.
    Word(Vec<u8>),
}

/// A file being read with `fscanf`, `fgetc` and `ungetc`: its bytes and where the next read
/// starts.
#[derive(Clone, Debug)]
pub struct Scan<'a> {
    text: &'a [u8],
    pos: usize,
}

/// The base an integer conversion reads in: `%d` and `%u` decimal, `%i` the one its prefix
/// gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {
    Decimal,
    Prefixed,
}

impl<'a> Scan<'a> {
    /// A file of `text`, read from its start.
    #[must_use]
    pub const fn new(text: &'a [u8]) -> Self {
        Self { text, pos: 0 }
    }

    /// How many bytes have been read.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// The bytes not read yet.
    #[must_use]
    pub fn rest(&self) -> &'a [u8] {
        self.text.get(self.pos..).unwrap_or_default()
    }

    /// `fgetc`: the next byte, `None` (`EOF`) at the end.
    pub fn getc(&mut self) -> Option<u8> {
        let byte = self.text.get(self.pos).copied()?;
        self.pos = self.pos.saturating_add(1);
        Some(byte)
    }

    /// `ungetc(c, file)` of what [`Self::getc`] last returned: the byte read again next, and
    /// nothing done for `None`, as `ungetc(EOF, file)` does nothing.
    pub const fn ungetc(&mut self, read: Option<u8>) {
        if read.is_some() {
            self.pos = self.pos.saturating_sub(1);
        }
    }

    /// `fscanf(file, format, ...)`: each directive of `format` in turn, a white-space character
    /// passing over any white space, an ordinary character matching itself and a conversion
    /// reading its item; the conversions that stored a value, in order, whose count is what
    /// `fscanf` returns. The first that fails ends the call: a byte that does not match, or a
    /// conversion with nothing to read, is left unread, and the directives after it are not
    /// run. White space before a conversion is read even when the conversion then fails.
    pub fn scanf(&mut self, format: &[u8]) -> Vec<Conversion> {
        let mut stored = Vec::new();
        let mut directives = format.iter();
        while let Some(&directive) = directives.next() {
            if is_c_space(directive) {
                self.skip_space();
                continue;
            }
            if directive != b'%' {
                if self.text.get(self.pos) != Some(&directive) {
                    break;
                }
                self.pos = self.pos.saturating_add(1);
                continue;
            }
            let conversion = match directives.next() {
                Some(b'd') => self.integer(Base::Decimal).map(|n| Conversion::Int(int(n))),
                Some(b'i') => self
                    .integer(Base::Prefixed)
                    .map(|n| Conversion::Int(int(n))),
                Some(b'u') => self
                    .integer(Base::Decimal)
                    .map(|n| Conversion::Unsigned(unsigned(n))),
                Some(b'f') => self.float().map(Conversion::Float),
                Some(b's') => self.word().map(Conversion::Word),
                _ => None,
            };
            match conversion {
                Some(conversion) => stored.push(conversion),
                None => break,
            }
        }
        stored
    }

    /// Passes over white space, `isspace`.
    fn skip_space(&mut self) {
        while self.text.get(self.pos).copied().is_some_and(is_c_space) {
            self.pos = self.pos.saturating_add(1);
        }
    }

    /// `%f`: white space, then the input item (N1256 7.19.6.2 paragraph 9): the longest run of
    /// bytes that is, or begins, a number `strtod` reads, which is read whether or not it is
    /// one. A whole number is stored in a `float` as `strtof` rounds it: a decimal number
    /// straight to the nearest `float`, a hexadecimal one through the nearest `double`.
    fn float(&mut self) -> Option<f32> {
        self.skip_space();
        let rest = self.rest();
        let (length, form) = float_item(rest);
        self.pos = self.pos.saturating_add(length);
        let item = rest.get(..length)?;
        match form? {
            FloatForm::Decimal => core::str::from_utf8(item).ok()?.parse::<f32>().ok(),
            FloatForm::Other => Some(nearest_float(strtod(item).0)),
        }
    }

    /// `%d`, `%u` and `%i`: white space, then the input item, an optional sign and digits of
    /// `base` as `strtol` reads them, `%i`'s `0x` included; the value, saturated far past any
    /// `int`, `None` for an item that is only the start of a number.
    fn integer(&mut self, base: Base) -> Option<i128> {
        self.skip_space();
        let rest = self.rest();
        let (negative, sign) = match rest.first() {
            Some(b'-') => (true, 1),
            Some(b'+') => (false, 1),
            _ => (false, 0),
        };
        let body = rest.get(sign..).unwrap_or_default();
        let (radix, prefix) = match (base, body) {
            (Base::Prefixed, [b'0', b'x' | b'X', ..]) => (HEXADECIMAL, 2),
            (Base::Prefixed, [b'0', ..]) => (OCTAL, 0),
            _ => (DECIMAL, 0),
        };
        let digits = body.get(prefix..).unwrap_or_default();
        let count = digits
            .iter()
            .take_while(|b| char::from(**b).is_digit(radix))
            .count();
        self.pos = self
            .pos
            .saturating_add(sign)
            .saturating_add(prefix)
            .saturating_add(count);
        if count == 0 {
            return None;
        }
        let magnitude = digits.iter().take(count).fold(0_i128, |n, b| {
            let digit = char::from(*b).to_digit(radix).unwrap_or(0);
            n.saturating_mul(i128::from(radix))
                .saturating_add(i128::from(digit))
        });
        Some(if negative {
            magnitude.saturating_neg()
        } else {
            magnitude
        })
    }

    /// `%s`: white space, then the bytes up to the next white space; `None` at the end.
    fn word(&mut self) -> Option<Vec<u8>> {
        self.skip_space();
        let rest = self.rest();
        let length = rest.iter().take_while(|&&b| !is_c_space(b)).count();
        let word = rest.get(..length).filter(|_| length > 0)?.to_vec();
        self.pos = self.pos.saturating_add(length);
        Some(word)
    }
}

/// What a `%f` input item that is a whole number is: decimal, or another form `strtod` reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FloatForm {
    Decimal,
    Other,
}

/// The `%f` input item at the start of `text` (N1256 7.19.6.2 paragraph 9): its length, and
/// its form when it is a whole number rather than only the start of one (`1e+`, `0x`, `in`,
/// `nan(`).
fn float_item(text: &[u8]) -> (usize, Option<FloatForm>) {
    let sign = usize::from(matches!(text.first(), Some(b'-' | b'+')));
    let body = text.get(sign..).unwrap_or_default();
    let (length, form) = special_item(body)
        .or_else(|| hex_item(body))
        .unwrap_or_else(|| decimal_item(body));
    (sign.saturating_add(length), form)
}

/// `inf`, `infinity` and `nan` with an optional `(` letters, digits and `_` `)`, in any case:
/// the item, which is whole at `inf`, `infinity`, `nan` and a closed `nan(...)`; `None` when
/// `text` does not begin with any of them.
fn special_item(text: &[u8]) -> Option<(usize, Option<FloatForm>)> {
    let common = |word: &[u8]| {
        text.iter()
            .zip(word)
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count()
    };
    let infinity = common(b"infinity");
    if infinity > 0 {
        let whole = infinity == INF.len() || infinity == INFINITY.len();
        return Some((infinity, whole.then_some(FloatForm::Other)));
    }
    let nan = common(b"nan");
    if nan == 0 {
        return None;
    }
    if nan < NAN.len() || text.get(nan) != Some(&b'(') {
        return Some((nan, (nan == NAN.len()).then_some(FloatForm::Other)));
    }
    let inner = text.get(nan.saturating_add(1)..).unwrap_or_default();
    let chars = inner
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
        .count();
    let open = nan.saturating_add(1).saturating_add(chars);
    Some(if inner.get(chars) == Some(&b')') {
        (open.saturating_add(1), Some(FloatForm::Other))
    } else {
        (open, None)
    })
}

/// A hexadecimal number from `0x`: hexadecimal digits with an optional point, then an optional
/// `p`, sign and decimal digits; whole with a digit and any `p` followed by digits. `None`
/// when `text` does not begin with `0x`.
fn hex_item(text: &[u8]) -> Option<(usize, Option<FloatForm>)> {
    let rest = match text {
        [b'0', b'x' | b'X', rest @ ..] => rest,
        _ => return None,
    };
    let (mantissa, any) = mantissa_length(rest, u8::is_ascii_hexdigit);
    if !any {
        return Some((HEX_PREFIX.saturating_add(mantissa), None));
    }
    let (exponent, whole) = exponent_length(rest.get(mantissa..).unwrap_or_default(), b'p');
    let length = HEX_PREFIX.saturating_add(mantissa).saturating_add(exponent);
    Some((length, whole.then_some(FloatForm::Other)))
}

/// A decimal number: digits with an optional point, then an optional `e`, sign and digits;
/// whole with a digit and any `e` followed by digits.
fn decimal_item(text: &[u8]) -> (usize, Option<FloatForm>) {
    let (mantissa, any) = mantissa_length(text, u8::is_ascii_digit);
    if !any {
        return (mantissa, None);
    }
    let (exponent, whole) = exponent_length(text.get(mantissa..).unwrap_or_default(), b'e');
    (
        mantissa.saturating_add(exponent),
        whole.then_some(FloatForm::Decimal),
    )
}

/// Digits, an optional point and digits: the length, and whether any digit is there.
fn mantissa_length(text: &[u8], digit: fn(&u8) -> bool) -> (usize, bool) {
    let whole = text.iter().take_while(|b| digit(b)).count();
    if text.get(whole) != Some(&b'.') {
        return (whole, whole > 0);
    }
    let after = text.get(whole.saturating_add(1)..).unwrap_or_default();
    let fraction = after.iter().take_while(|b| digit(b)).count();
    (
        whole.saturating_add(1).saturating_add(fraction),
        whole > 0 || fraction > 0,
    )
}

/// An optional exponent, `letter` in any case, an optional sign and decimal digits: its
/// length, and whether it is whole (absent, or with a digit).
fn exponent_length(text: &[u8], letter: u8) -> (usize, bool) {
    if !text
        .first()
        .is_some_and(|b| b.eq_ignore_ascii_case(&letter))
    {
        return (0, true);
    }
    let sign = usize::from(matches!(text.get(1), Some(b'-' | b'+')));
    let start = sign.saturating_add(1);
    let digits = text
        .get(start..)
        .unwrap_or_default()
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    (start.saturating_add(digits), digits > 0)
}

/// The spellings `%f` reads by name.
const INF: &[u8] = b"inf";
const INFINITY: &[u8] = b"infinity";
const NAN: &[u8] = b"nan";
/// The bytes of `0x`.
const HEX_PREFIX: usize = 2;

/// `printf`'s `%f` of a `double`, or of a `float` promoted to one: six decimals, and `inf`,
/// `-inf`, `nan` and `-nan` as glibc and the Microsoft C runtime of id's build spell them.
#[must_use]
pub fn format_f(value: f64) -> String {
    if value.is_nan() {
        return if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_owned();
    }
    format!("{value:.6}")
}

/// An `int` conversion's value: C leaves one out of range undefined; it saturates here.
fn int(value: i128) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// An `unsigned` conversion's value, as `strtoul` reads it: a negative number is negated in
/// the unsigned type, so modulo 2^32 here; C leaves one out of range undefined, and it wraps.
fn unsigned(value: i128) -> u32 {
    let modulus = i128::from(u32::MAX).saturating_add(1);
    u32::try_from(value.rem_euclid(modulus)).unwrap_or(0)
}

/// The `float` nearest a `double`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec H2-15.6: strtof's hexadecimal value, rounded to the nearest float"
)]
const fn nearest_float(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {

    use super::{Conversion, Scan};

    // spec H2-15.6: a white-space directive passes over any white space, none included.
    #[test]
    fn white_space_matches_any_amount() {
        let mut scan = Scan::new(b"Effects:3\n\n  Effect: 7 ");
        assert_eq!(scan.scanf(b"Effects: %d\n"), [Conversion::Int(3)]);
        assert_eq!(scan.scanf(b"Effect: %d "), [Conversion::Int(7)]);
        assert!(scan.rest().is_empty());
    }

    // spec H2-15.6: the first failure ends the call and leaves its byte unread.
    #[test]
    fn a_mismatch_ends_the_call() {
        let mut scan = Scan::new(b"5 x 2.5");
        assert_eq!(scan.scanf(b"%d %f"), [Conversion::Int(5)]);
        assert_eq!(scan.rest(), b"x 2.5");
        assert_eq!(scan.scanf(b"y"), []);
        assert_eq!(scan.rest(), b"x 2.5");
        assert_eq!(scan.scanf(b"x%f"), [Conversion::Float(2.5)]);
        assert!(scan.scanf(b"%d").is_empty());
    }

    // spec H2-15.6: %f takes the longest number strtod reads, so two run together split where
    // the second point starts.
    #[test]
    fn floats_read_the_longest_number() {
        let mut scan = Scan::new(b"3.00000052.000000");
        assert_eq!(scan.scanf(b"%f"), [Conversion::Float(3.000_000_5)]);
        assert_eq!(scan.rest(), b".000000");
        assert!(scan.scanf(b"%d").is_empty());
        let mut scan = Scan::new(b"-1e3 inf -NaN 0x1p-2 1e+5");
        let read = scan.scanf(b"%f %f %f %f %f");
        let floats: Vec<f32> = read
            .iter()
            .filter_map(|c| match c {
                Conversion::Float(f) => Some(*f),
                _ => None,
            })
            .collect();
        assert_eq!(floats.len(), 5);
        assert_eq!(floats.first(), Some(&-1000.0));
        assert_eq!(floats.get(1), Some(&f32::INFINITY));
        assert!(floats.get(2).is_some_and(|f| f.is_nan()));
        assert_eq!(floats.get(3), Some(&0.25));
        assert_eq!(floats.get(4), Some(&100_000.0));
        assert!(scan.rest().is_empty());
        // N1256 7.19.6.2 paragraph 9: the start of a number is read, and is not one.
        for (text, rest) in [
            (&b"1e+x"[..], &b"x"[..]),
            (b"0x.p1", b"p1"),
            (b"infinit!", b"!"),
            (b"nan(ab", b""),
            (b"na", b""),
            (b"-.", b""),
            (b"0x1p", b""),
            (b"0xg", b"g"),
            (b"na()", b"()"),
        ] {
            let mut scan = Scan::new(text);
            assert!(scan.scanf(b"%f").is_empty(), "{text:?}");
            assert_eq!(scan.rest(), rest, "{text:?}");
        }
        for (text, value) in [
            (&b"nan()"[..], None),
            (b"INFINITY", Some(f32::INFINITY)),
            (b".5", Some(0.5)),
        ] {
            let mut scan = Scan::new(text);
            let read = scan.scanf(b"%f");
            assert_eq!(read.len(), 1, "{text:?}");
            if let (Some(Conversion::Float(f)), Some(v)) = (read.first(), value) {
                assert_eq!(*f, v);
            }
            assert!(scan.rest().is_empty());
        }
    }

    // spec H2-15.6: strtod's length covers the white space, the sign and every form it reads.
    #[test]
    fn strtod_takes_each_form_whole() {
        use crate::atof::strtod;
        let length = |text: &[u8]| strtod(text).1;
        assert_eq!(length(b" -Infinity!"), 10);
        assert_eq!(length(b"infinit"), 3);
        assert_eq!(length(b"nan(a_1)x"), 8);
        assert_eq!(length(b"nan(a"), 3);
        assert_eq!(length(b"0x"), 1);
        assert_eq!(length(b"0x1.8p1z"), 7);
        assert_eq!(length(b"0x1p"), 3);
        assert_eq!(length(b"1.5e2x"), 5);
        assert_eq!(length(b".x"), 0);
        assert_eq!(length(b"+"), 0);
        assert_eq!(strtod(b"0x1.8p1").0, 3.0);
    }

    // spec H2-15.6: a decimal %f rounds straight to the nearest float.
    #[test]
    fn floats_round_once() {
        // Halfway between two floats in f32, but a double rounding would go up.
        let text = b"16777217.000000000001";
        let mut scan = Scan::new(text);
        assert_eq!(scan.scanf(b"%f"), [Conversion::Float(16_777_218.0)]);
        let mut scan = Scan::new(b"16777217");
        assert_eq!(scan.scanf(b"%f"), [Conversion::Float(16_777_216.0)]);
    }

    // spec H2-15.6: %i reads a 0x prefix as hexadecimal and a leading 0 as octal; %d and %u
    // read decimal, %u wrapping a negative number; out of range saturates; a sign or a 0x with
    // no digit after it is read and fails.
    #[test]
    fn integers_read_their_bases() {
        let mut scan = Scan::new(b"0x1f 017 08 -1 -2 99999999999 0xg");
        let read = scan.scanf(b"%i %i %d %u %i %d %i");
        assert_eq!(
            read,
            [
                Conversion::Int(31),
                Conversion::Int(15),
                Conversion::Int(8),
                Conversion::Unsigned(u32::MAX),
                Conversion::Int(-2),
                Conversion::Int(i32::MAX),
            ]
        );
        assert_eq!(scan.rest(), b"g");
        let mut scan = Scan::new(b"+5 -99999999999");
        assert_eq!(
            scan.scanf(b"%d %d"),
            [Conversion::Int(5), Conversion::Int(i32::MIN)]
        );
        let mut scan = Scan::new(b"- 5");
        assert!(scan.scanf(b"%d").is_empty());
        assert_eq!(scan.rest(), b" 5");
    }

    // spec H2-15.6: %f writes six decimals, and infinities and NaNs by name.
    #[test]
    fn format_f_writes_six_decimals() {
        use super::format_f;
        assert_eq!(format_f(1.5), "1.500000");
        assert_eq!(format_f(-0.0), "-0.000000");
        assert_eq!(format_f(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_f(f64::NAN), "nan");
        assert_eq!(format_f(-f64::NAN), "-nan");
    }

    // spec H2-15.6: %s reads up to white space; fgetc and ungetc step one byte, ungetc of EOF
    // none.
    #[test]
    fn words_and_single_bytes() {
        let mut scan = Scan::new(b"  e1m1\nx");
        assert_eq!(scan.scanf(b"%s\n"), [Conversion::Word(b"e1m1".to_vec())]);
        let read = scan.getc();
        assert_eq!(read, Some(b'x'));
        scan.ungetc(read);
        assert_eq!(scan.getc(), Some(b'x'));
        let end = scan.getc();
        assert_eq!(end, None);
        scan.ungetc(end);
        assert_eq!(scan.position(), 8);
        assert_eq!(scan.getc(), None);
        assert!(scan.scanf(b"%s").is_empty());
        assert!(scan.scanf(b"%q").is_empty());
    }
}
