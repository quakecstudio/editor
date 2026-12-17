// SPDX-License-Identifier: GPL-3.0-or-later

//! What a person reads in the console font's characters (AGPLAY-2.12): id's `conchars` draws
//! each ASCII character twice, the second time in the other colour, and its first 32 places hold
//! a second set of digits, brackets and a rule's parts.

/// The bits of a byte plain text keeps: the top bit, which draws a character in the other
/// colour, is cleared.
const ASCII: u8 = 0x7F;
/// The small yellow digits, `0` to `9`: "character 18 + the digit" (HUD-1.4).
const YELLOW_DIGITS: std::ops::RangeInclusive<u8> = 0x12..=0x1B;
/// The brackets the frags list puts round the player's own (HUD-1.5).
const BRACKET_LEFT: u8 = 0x10;
const BRACKET_RIGHT: u8 = 0x11;
/// The characters that draw a rule across a line: its left end, middle and right end.
const RULE: std::ops::RangeInclusive<u8> = 0x1D..=0x1F;

/// `text` as a person reads it: the yellow digits and brackets as digits and brackets, a rule's
/// characters as `-`, every other byte below a space but a line's end dropped, and the colour of
/// the rest gone.
///
/// Implements AGPLAY-2.12's characters.
#[must_use]
pub fn plain_text(text: &[u8]) -> String {
    let mut plain = String::with_capacity(text.len());
    for byte in text.iter().map(|byte| byte & ASCII) {
        let shown = match byte {
            b'\n' => b'\n',
            BRACKET_LEFT => b'[',
            BRACKET_RIGHT => b']',
            _ if YELLOW_DIGITS.contains(&byte) => {
                byte.wrapping_sub(*YELLOW_DIGITS.start()).wrapping_add(b'0')
            }
            _ if RULE.contains(&byte) => b'-',
            _ if byte < b' ' => continue,
            _ => byte,
        };
        plain.push(char::from(shown));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::plain_text;

    // spec AGPLAY-2.12: the top bit is cleared, the yellow digits and brackets are read as
    // digits and brackets in either colour, a rule's characters as `-`, and what is left below a
    // space is dropped but for a line's end
    #[test]
    fn the_fonts_second_digits_are_digits() {
        assert_eq!(plain_text(b"\x90\x93\x91 Scout\n"), "[1] Scout\n");
        assert_eq!(plain_text(b"\x10\x12\x1b\x11"), "[09]");
        assert_eq!(plain_text(b"\x1d\x1e\x1f\x9e"), "----");
        assert_eq!(plain_text(b"\x01\x0d\x1cgold \xeb\xe5\xf9"), "gold key");
        assert_eq!(plain_text(b""), "");
    }
}
