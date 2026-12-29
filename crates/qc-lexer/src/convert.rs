// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversions between the number types, each as C does it on id's machine.

/// `(float)atof("0x<whole>.<fraction>")` for an FTEQCC hex number with a fraction (FTE-23.2):
/// C's `atof` reads `0x` as a hexadecimal float, so each decimal digit `QCC_PR_LexNumber` took
/// after the `.` is a hex digit worth a sixteenth of the one before; `whole` is the hex digits
/// before the `.`, read in full, as `atof` reads them. The value is exact up to 2^53, where
/// `atof` rounds once and this rounds at each digit; no builtin number is that large.
pub(super) fn hex_float(whole: &[u8], fraction: &[u8]) -> f32 {
    let mut value = 0.0_f64;
    for digit in whole.iter().filter_map(|&b| char::from(b).to_digit(16)) {
        value = value * 16.0 + f64::from(digit);
    }
    let mut scale = 1.0_f64;
    for digit in fraction {
        scale /= 16.0;
        value += f64::from(digit.wrapping_sub(b'0')) * scale;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec FTE-23.2: `(float)atof(...)` rounds the double to a float"
    )]
    let value = value as f32;
    value
}

/// C's `(float)` of an integer: the nearest float, ties to even (FTEF-13.19), as a number,
/// a character constant's code and a frame number are made floats.
#[must_use]
pub fn int_to_f32(value: i64) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec FTEF-13.19: `(float)(num*sign)` rounds to the nearest float"
    )]
    let value = value as f32;
    value
}

/// C's `(double)` of a `long long`: the nearest double (FTEF-13.19).
pub(super) fn i64_to_f64(value: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec FTEF-13.19: `pr_immediate._double = num*sign` rounds to the nearest double"
    )]
    let value = value as f64;
    value
}

/// C's `(longlong)` of a float that holds a whole number: exact inside `long long`; outside it
/// C's conversion is undefined, and this saturates (FTEF-13.19).
pub(super) fn f32_to_i64(value: f32) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec FTEF-13.19: `(longlong)pr_immediate._float`, saturating outside `long long`"
    )]
    let value = value as i64;
    value
}

/// C's `(longlong)` of a double that holds a whole number, as [`f32_to_i64`] (FTEF-13.19).
pub(super) fn f64_to_i64(value: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec FTEF-13.19: `(longlong)pr_immediate._double`, saturating outside `long long`"
    )]
    let value = value as i64;
    value
}

/// C's `atoi` as an LP64 host reads it (FTEF-14.55): white space, a sign and decimal digits,
/// held at `long`'s range, the low 32 bits kept.
pub(super) fn c_atoi(text: &[u8]) -> i32 {
    let mut at = text
        .iter()
        .take_while(|&&b| qs_bytes::is_c_space(b))
        .count();
    let negative = match text.get(at) {
        Some(b'-') => {
            at = at.saturating_add(1);
            true
        }
        Some(b'+') => {
            at = at.saturating_add(1);
            false
        }
        _ => false,
    };
    let mut value = 0_i64;
    for &b in text
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|b| b.is_ascii_digit())
    {
        let digit = i64::from(b.wrapping_sub(b'0'));
        value = value.saturating_mul(10).saturating_add(if negative {
            digit.wrapping_neg()
        } else {
            digit
        });
    }
    let [a, b, c, d, ..] = value.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}
