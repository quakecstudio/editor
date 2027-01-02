// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, Base64_Encode, Base64_Decode, Base64_EncodeBlock, Base64_DecodeBlock
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_uri_escape, PF_uri_unescape

//! Bytes as text, and text as part of an address (FTEBI-13).

/// The digits of base 64.
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Where the four digits of three bytes are in the 24 bits those make.
const PLACES: [u32; 4] = [18, 12, 6, 0];
const DIGIT: u32 = 63;
/// The bytes of a `u32`, which holds a group.
const WORD: usize = 4;
const PAD: u8 = b'=';
/// How many bytes four digits hold.
const GROUP: usize = 3;

/// The longest text that `uri_escape` still adds to.
const LONGEST_ESCAPED: usize = 8192 - 4;
/// The longest that `uri_unescape` does.
const LONGEST_UNESCAPED: usize = 8192 - 2;

/// `bytes` in base 64, with `=` at the end where a group is not full.
pub(crate) fn base64(bytes: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    for group in bytes.chunks(GROUP) {
        let mut padded = [0; WORD];
        for (to, from) in padded.iter_mut().skip(1).zip(group) {
            *to = *from;
        }
        let bits = u32::from_be_bytes(padded);
        text.extend(PLACES.iter().enumerate().map(|(nth, place)| {
            let digit = usize::try_from(bits.wrapping_shr(*place) & DIGIT).ok();
            let digit = digit.filter(|_| nth <= group.len());
            digit
                .and_then(|digit| DIGITS.get(digit))
                .copied()
                .unwrap_or(PAD)
        }));
    }
    text
}

/// The value of a digit of either alphabet; 0 for a byte that is none.
fn value_of(digit: u8) -> u32 {
    let digit = match digit {
        b'-' => b'+',
        b'_' => b'/',
        other => other,
    };
    let place = DIGITS.iter().position(|own| *own == digit);
    place
        .and_then(|place| u32::try_from(place).ok())
        .unwrap_or(0)
}

/// The bytes that the base 64 `text` holds. Bytes below the space are passed over before the first
/// two digits of a group, and `=` in place of one of the other two ends the text.
pub(crate) fn from_base64(text: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = text.iter().copied().peekable();
    loop {
        let mut bits: u32 = 0;
        for (nth, place) in PLACES.into_iter().enumerate() {
            if nth <= 1 {
                while rest.next_if(|byte| *byte < b' ').is_some() {}
            } else if rest.peek() == Some(&PAD) {
                return bytes;
            }
            let Some(digit) = rest.next() else {
                return bytes;
            };
            bits |= value_of(digit).wrapping_shl(place);
            let [_, group @ ..] = bits.to_be_bytes();
            bytes.extend(nth.checked_sub(1).and_then(|done| group.get(done)));
        }
    }
}

/// `text` as part of an address: a `%` and two digits for each byte but letters, digits and `.-_~`.
pub(crate) fn uri_escape(text: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::new();
    for byte in text {
        if escaped.len() >= LONGEST_ESCAPED {
            break;
        }
        if byte.is_ascii_alphanumeric() || b".-_~".contains(byte) {
            escaped.push(*byte);
        } else {
            escaped.extend(format!("%{byte:02X}").into_bytes());
        }
    }
    escaped
}

/// The text that [`uri_escape`] was given. A `%` without two digits stays.
pub(crate) fn uri_unescape(text: &[u8]) -> Vec<u8> {
    let mut plain = Vec::new();
    let mut rest = text;
    while let [first, after @ ..] = rest {
        if plain.len() >= LONGEST_UNESCAPED {
            break;
        }
        if let (b'%', [high, low, end @ ..]) = (first, after)
            && let Some(byte) = from_hex(*high, *low)
        {
            plain.push(byte);
            rest = end;
        } else {
            plain.push(*first);
            rest = after;
        }
    }
    plain
}

fn from_hex(high: u8, low: u8) -> Option<u8> {
    const HEX: u32 = 16;
    const HEX_BITS: u32 = 4;
    let high = char::from(high).to_digit(HEX)?;
    let low = char::from(low).to_digit(HEX)?;
    u8::try_from((high << HEX_BITS) | low).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    // spec FTEBI-13.4: a group that is not full ends in `=`; a byte below the space is passed over
    // only at the start of a group, and one that is no digit is 0
    #[test]
    fn base64_reads_what_it_wrote_and_more() {
        assert_eq!(base64(b""), b"");
        assert_eq!(base64(b"f"), b"Zg==");
        assert_eq!(base64(b"fo"), b"Zm8=");
        assert_eq!(base64(b"foo"), b"Zm9v");
        assert_eq!(from_base64(b"\nZ\r\nm9vZg==Zg"), b"foof");
        assert_eq!(from_base64(b"Zm\n9"), [b'f', b'`', b'\x3d']);
        assert_eq!(from_base64(b"-_8"), from_base64(b"+/8="));
        assert_eq!(from_base64(b"Z"), b"");
    }

    // spec FTEBI-13.5: the longest texts
    #[test]
    fn a_long_address_is_cut() {
        assert_eq!(uri_escape(&[b' '; 8192]).len(), 8190);
        assert_eq!(uri_escape(&[b'a'; 8192]).len(), 8188);
        assert_eq!(uri_unescape(&[b'a'; 8192]).len(), 8190);
        assert_eq!(uri_unescape(b"%4"), b"%4");
    }

    proptest! {
        // spec FTEBI-13.4, FTEBI-13.5: each undoes the other
        #[test]
        fn encodings_undo(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
            prop_assert_eq!(&from_base64(&base64(&bytes)), &bytes);
            prop_assert_eq!(uri_unescape(&uri_escape(&bytes)), bytes);
        }
    }
}
