// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! C's `strtoll` and `strtoull` with base 0, which FTEQW reads a whole number with (FTEBI-16.4).

const DECIMAL: u32 = 10;
const HEXADECIMAL: u32 = 16;
const OCTAL: u32 = 8;

/// A whole number at the start of a text, as C reads one with base 0.
struct Integer {
    is_negative: bool,
    /// `None` for one that does not fit in 64 bits.
    magnitude: Option<u64>,
    /// The bytes it took.
    length: usize,
}

impl Integer {
    /// Leading white space, an optional sign, and the digits: hexadecimal after `0x`, octal after
    /// `0`, else decimal. `None` when there is no digit.
    fn read(text: &[u8]) -> Option<Self> {
        let start = text.iter().position(|&b| !crate::is_c_space(b))?;
        let signed = text.get(start..)?;
        let (is_negative, sign) = match signed.first() {
            Some(b'-') => (true, 1),
            Some(b'+') => (false, 1),
            _ => (false, 0),
        };
        let body = signed.get(sign..)?;
        let (base, prefix) = match body {
            [b'0', b'x' | b'X', digit, ..] if digit.is_ascii_hexdigit() => (HEXADECIMAL, 2),
            [b'0', ..] => (OCTAL, 0),
            _ => (DECIMAL, 0),
        };
        let digits: Vec<u32> = body
            .get(prefix..)?
            .iter()
            .map_while(|b| char::from(*b).to_digit(base))
            .collect();
        if digits.is_empty() {
            return None;
        }
        let magnitude = digits.iter().try_fold(0_u64, |number, digit| {
            number
                .checked_mul(u64::from(base))?
                .checked_add(u64::from(*digit))
        });
        let length = start
            .saturating_add(sign)
            .saturating_add(prefix)
            .saturating_add(digits.len());
        Some(Self {
            is_negative,
            magnitude,
            length,
        })
    }
}

/// `strtoll(text, &end, 0)`: the number at the start of `text` and the bytes it took, `(0, 0)`
/// when there is none. A number that does not fit is the nearest that does.
#[must_use]
pub fn strtoll(text: &[u8]) -> (i64, usize) {
    let Some(number) = Integer::read(text) else {
        return (0, 0);
    };
    let value = if number.is_negative {
        number
            .magnitude
            .and_then(|magnitude| 0_i64.checked_sub_unsigned(magnitude))
            .unwrap_or(i64::MIN)
    } else {
        number
            .magnitude
            .and_then(|magnitude| i64::try_from(magnitude).ok())
            .unwrap_or(i64::MAX)
    };
    (value, number.length)
}

/// `strtoull(text, &end, 0)`: as [`strtoll`], but a number with a `-` is counted down from 2 to
/// the 64th, and one that does not fit is the greatest.
#[must_use]
pub fn strtoull(text: &[u8]) -> (u64, usize) {
    let Some(number) = Integer::read(text) else {
        return (0, 0);
    };
    let value = match number.magnitude {
        Some(magnitude) if number.is_negative => magnitude.wrapping_neg(),
        Some(magnitude) => magnitude,
        None => u64::MAX,
    };
    (value, number.length)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec FTEBI-16.4: C's base 0
    #[test]
    fn strtoll_reads_each_base() {
        for (text, value) in [
            ("12", (12, 2)),
            ("  -0x1Fg", (-31, 7)),
            ("+017", (15, 4)),
            ("089", (0, 1)),
            ("0x", (0, 1)),
            ("0xg", (0, 1)),
            ("", (0, 0)),
            ("  ", (0, 0)),
            ("- 1", (0, 0)),
            ("x", (0, 0)),
            ("9223372036854775807", (i64::MAX, 19)),
            ("9223372036854775808", (i64::MAX, 19)),
            ("-9223372036854775808", (i64::MIN, 20)),
            ("-9223372036854775809", (i64::MIN, 20)),
            ("99999999999999999999", (i64::MAX, 20)),
            ("-99999999999999999999", (i64::MIN, 21)),
        ] {
            assert_eq!(strtoll(text.as_bytes()), value, "{text}");
        }
    }

    // spec FTEBI-16.4: a negative number wraps, and one that is too great is the greatest
    #[test]
    fn strtoull_wraps_a_negative_number() {
        assert_eq!(strtoull(b"-1"), (u64::MAX, 2));
        assert_eq!(strtoull(b"0x10"), (16, 4));
        assert_eq!(strtoull(b"18446744073709551615"), (u64::MAX, 20));
        assert_eq!(strtoull(b"-18446744073709551616"), (u64::MAX, 21));
        assert_eq!(strtoull(b"?"), (0, 0));
    }
}
