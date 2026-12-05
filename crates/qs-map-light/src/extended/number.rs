// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! `std::stod` and `std::stoull` as ericw-tools' settings and surface lights files read
//! numbers with them (LIGHT-9.17, LIGHT-16.6): C99's `strtod`, with its infinities, NaNs and
//! hexadecimal numbers, and an error for no number or one out of range.

use qs_map::cnum::c_strtod;

use crate::extended::keys::Value;
use crate::to_f32;

/// The base of a hexadecimal number's digits.
const HEX: u32 = 16;
/// The power of two a hexadecimal digit is.
const HEX_DIGIT_BITS: i32 = 4;
/// The most hexadecimal digits kept: the rest only move the point.
const HEX_DIGITS_KEPT: usize = 15;
/// The base of a decimal exponent's digits, and of `stoull`'s.
const DECIMAL: u64 = 10;
/// The base of `strtol`'s digits.
const TEN: i64 = 10;
/// The base of a decimal mantissa's digits.
const DECIMAL_RADIX: u32 = 10;

impl Value<'_> {
    /// `std::stod` of a token, made a `float`: the number its start converts to, none when
    /// no start does or the number is past what a `double` holds, either way (`ERANGE`).
    pub(crate) fn number(token: &[u8]) -> Option<f32> {
        Self::stod(token).map(to_f32)
    }

    /// `std::stod`: C99 `strtod` of `token`, which throws on no number and on `ERANGE`.
    fn stod(token: &[u8]) -> Option<f64> {
        let start = token.iter().take_while(|&&b| Self::c_space(b)).count();
        let rest = token.get(start..).unwrap_or_default();
        let (negative, body) = match rest {
            [b'-', body @ ..] => (true, body),
            [b'+', body @ ..] => (false, body),
            _ => (false, rest),
        };
        let starts = |word: &[u8]| {
            body.get(..word.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(word))
        };
        let magnitude = if starts(b"inf") {
            f64::INFINITY
        } else if starts(b"nan") {
            f64::NAN
        } else if let Some(hex) = Self::hex(body) {
            hex?
        } else {
            let (value, used) = c_strtod(rest);
            if used == 0 {
                return None;
            }
            let mantissa = rest
                .get(..used)
                .unwrap_or_default()
                .iter()
                .take_while(|b| !matches!(b, b'e' | b'E'));
            let digits = mantissa.filter_map(|&b| char::from(b).to_digit(DECIMAL_RADIX));
            Self::in_range(value.abs(), Self::least(digits))?
        };
        Some(if negative { -magnitude } else { magnitude })
    }

    /// `strtod`'s `ERANGE`: a number too large for a `double`, or one under `least`, the
    /// least normal `double` for digits that are not all 0.
    fn in_range(magnitude: f64, least: f64) -> Option<f64> {
        (magnitude.is_finite() && magnitude >= least).then_some(magnitude)
    }

    /// The least a number of `digits` may come to: the least normal `double` when one of
    /// them is not 0, else 0.
    fn least(digits: impl IntoIterator<Item = u32>) -> f64 {
        if digits.into_iter().any(|digit| digit != 0) {
            f64::MIN_POSITIVE
        } else {
            0.0
        }
    }

    /// A hexadecimal number after its sign, `0x` then digits with a point among them and a
    /// `p` exponent of two after: none when `body` is not one, so it is read as decimal (its
    /// `0`), and an inner none when it is out of range.
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec LIGHT-16.6: the kept digits are at most 60 bits, rounded to a double \
                  as strtod rounds them"
    )]
    fn hex(body: &[u8]) -> Option<Option<f64>> {
        let digits = match body {
            [b'0', b'x' | b'X', digits @ ..] => digits,
            _ => return None,
        };
        let mut mantissa: u64 = 0;
        let mut kept = 0_usize;
        let mut shift: i32 = 0;
        let mut seen = false;
        let mut point = false;
        let mut least = 0.0;
        let mut used = 0_usize;
        for &byte in digits {
            if byte == b'.' && !point {
                point = true;
            } else if let Some(digit) = char::from(byte).to_digit(HEX) {
                seen = true;
                least = Self::least([digit]).max(least);
                if kept < HEX_DIGITS_KEPT {
                    if mantissa != 0 || digit != 0 {
                        kept = kept.saturating_add(1);
                    }
                    mantissa = mantissa
                        .wrapping_mul(u64::from(HEX))
                        .wrapping_add(u64::from(digit));
                    if point {
                        shift = shift.saturating_sub(HEX_DIGIT_BITS);
                    }
                } else if !point {
                    shift = shift.saturating_add(HEX_DIGIT_BITS);
                }
            } else {
                break;
            }
            used = used.saturating_add(1);
        }
        if !seen {
            return None;
        }
        let after = digits.get(used..).unwrap_or_default();
        if let [b'p' | b'P', exponent @ ..] = after {
            let (sign, numerals) = match exponent {
                [b'-', numerals @ ..] => (-1_i32, numerals),
                [b'+', numerals @ ..] => (1, numerals),
                _ => (1, exponent),
            };
            let mut power: i32 = 0;
            let mut any = false;
            for numeral in numerals.iter().take_while(|b| b.is_ascii_digit()) {
                any = true;
                power = power
                    .saturating_mul(i32::try_from(DECIMAL).unwrap_or(i32::MAX))
                    .saturating_add(i32::from(numeral.wrapping_sub(b'0')));
            }
            if any {
                shift = shift.saturating_add(power.saturating_mul(sign));
            }
        }
        let value = (mantissa as f64) * 2.0_f64.powi(shift);
        Some(Self::in_range(value, least))
    }

    /// `atoi`, as glibc's `(int) strtol(s, NULL, 10)` on a 64-bit `long`: the digits after
    /// white space and a sign, 0 with none, past `long`'s range held to its bound, then cut to
    /// `int`'s low 32 bits.
    pub(crate) fn atoi(self) -> i32 {
        let start = self.0.iter().take_while(|&&b| Self::c_space(b)).count();
        let rest = self.0.get(start..).unwrap_or_default();
        let (negative, digits) = match rest {
            [b'-', digits @ ..] => (true, digits),
            [b'+', digits @ ..] => (false, digits),
            _ => (false, rest),
        };
        let mut total: i64 = 0;
        for digit in digits.iter().take_while(|b| b.is_ascii_digit()) {
            let digit = i64::from(digit.wrapping_sub(b'0'));
            let next = total.checked_mul(TEN).and_then(|tens| {
                if negative {
                    tens.checked_sub(digit)
                } else {
                    tens.checked_add(digit)
                }
            });
            let Some(next) = next else {
                total = if negative { i64::MIN } else { i64::MAX };
                break;
            };
            total = next;
        }
        let [a, b, c, d, ..] = total.to_le_bytes();
        i32::from_le_bytes([a, b, c, d])
    }

    /// `std::isspace` in the C locale.
    pub(crate) const fn c_space(byte: u8) -> bool {
        matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
    }

    /// `std::stoull` of `digits` after a sign: the number, none past 64 bits, which throws.
    pub(crate) fn stoull(digits: &[u8]) -> Option<u64> {
        let mut total: u64 = 0;
        for digit in digits {
            total = total
                .checked_mul(DECIMAL)?
                .checked_add(u64::from(digit.wrapping_sub(b'0')))?;
        }
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec LIGHT-9.17: std::stod reads C99 strtod's numbers, infinities, NaNs and hexadecimal
    // ones among them, and throws on no number and on one out of a double's range.
    #[test]
    fn stod_reads_what_c99_strtod_reads() {
        assert_eq!(Value::stod(b"1.5x"), Some(1.5));
        assert_eq!(Value::stod(b" -2e2"), Some(-200.0));
        assert_eq!(Value::stod(b"inf"), Some(f64::INFINITY));
        assert_eq!(Value::stod(b"-Infinity"), Some(f64::NEG_INFINITY));
        assert!(Value::stod(b"nan(1)").is_some_and(f64::is_nan));
        assert_eq!(Value::stod(b"0x1p3"), Some(8.0));
        assert_eq!(Value::stod(b"0X.8"), Some(0.5));
        assert_eq!(Value::stod(b"-0x1.8p1"), Some(-3.0));
        assert_eq!(Value::stod(b"0x1P-2"), Some(0.25));
        assert_eq!(Value::stod(b"0xg"), Some(0.0), "the 0 before the x");
        assert_eq!(Value::stod(b"0x1p99999"), None);
        assert_eq!(Value::stod(b"1e400"), None);
        assert_eq!(Value::stod(b"1e-400"), None);
        assert_eq!(Value::stod(b"0e-400"), Some(0.0));
        assert_eq!(Value::stod(b"x"), None);
        assert_eq!(Value::stod(b""), None);
        assert_eq!(Value::number(b"0.1"), Some(0.1));
    }

    // spec LIGHT-9.17: std::stoull throws past 64 bits.
    #[test]
    fn stoull_stops_past_sixty_four_bits() {
        assert_eq!(Value::stoull(b"18446744073709551615"), Some(u64::MAX));
        assert_eq!(Value::stoull(b"18446744073709551616"), None);
        assert_eq!(Value(b"-1").int(), Some(-1));
        assert_eq!(Value(b"99999999999999999999").int(), None);
    }

    // spec LIGHT-9.17: atoi is glibc's strtol on a 64-bit long, held to its bounds and cut to
    // an int.
    #[test]
    fn atoi_is_strtol_cut_to_an_int() {
        assert_eq!(Value(b"  -12x").atoi(), -12);
        assert_eq!(Value(b"+7").atoi(), 7);
        assert_eq!(Value(b"none").atoi(), 0);
        assert_eq!(Value(b"4294967297").atoi(), 1);
        assert_eq!(Value(b"99999999999999999999").atoi(), -1);
        assert_eq!(Value(b"-99999999999999999999").atoi(), 0);
    }
}
