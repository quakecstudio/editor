// SPDX-License-Identifier: GPL-3.0-or-later

//! A mod's menu as a bot reads it (BOT-7.3): a `centerprint` that lists numbered choices, as
//! Team Fortress's team and class menus do, each taken with its number's key.

use qs_sim::plain_text;

/// The fewest numbered lines that make a text a menu.
const FEWEST: usize = 2;

/// The impulses of the numbers `text` lists, each the key's that takes the choice (`default.cfg`'s
/// `bind 1 "impulse 1"` to `bind 9 "impulse 9"`); none when it lists fewer than [`FEWEST`].
pub(crate) fn choices(text: &[u8]) -> Vec<u8> {
    let mut found = Vec::new();
    for line in plain_text(text).lines() {
        if let Some(number) = numbered(line)
            && !found.contains(&number)
        {
            found.push(number);
        }
    }
    if found.len() < FEWEST {
        found.clear();
    }
    found
}

/// A choice's number is written in base ten.
const DECIMAL: u32 = 10;

/// The number, 1 to 9, `line` starts with: one digit, in brackets or not, and then a space, a
/// point, a colon or a bracket, and the choice's words.
fn numbered(line: &str) -> Option<u8> {
    let line = line.trim_start();
    let line = line.strip_prefix(['[', '(']).unwrap_or(line);
    let mut characters = line.chars();
    let number = characters
        .next()
        .and_then(|digit| digit.to_digit(DECIMAL))
        .and_then(|digit| u8::try_from(digit).ok())
        .filter(|&digit| digit != 0)?;
    let rest = characters.as_str();
    let words = rest.strip_prefix([' ', '.', ':', ']', ')', '-'])?;
    words
        .contains(|c: char| c.is_alphabetic())
        .then_some(number)
}

#[cfg(test)]
mod tests {
    use super::choices;

    // spec BOT-7.3: a text that lists numbered choices is a menu, its numbers in the font's
    // yellow digits or plain, in brackets or before a point
    #[test]
    fn a_numbered_list_is_a_menu() {
        let team = b"=== Choose Your Team ===\n\n\x90\x93\x91 Team One  \n\x90\x94\x91 Team Two  \n\x90\x97\x91 Auto Team \n";
        assert_eq!(choices(team), [1, 2, 5]);
        assert_eq!(choices(b"1. Red\n 2. Blue\n"), [1, 2]);
        assert_eq!(choices(b"3) Nails\n4: Cells\n0 Nothing"), [3, 4]);
    }

    // spec BOT-7.3: one numbered line, a line that starts with a longer number or a number
    // alone, and a text with none are no menu
    #[test]
    fn other_texts_are_no_menu() {
        for text in [
            b"".as_slice(),
            b"You need the gold key",
            b"1 more to go...",
            b"12 frags\n13 frags\n",
            b"1\n2\n",
            b"3 - 4\n4 - 5",
        ] {
            assert!(choices(text).is_empty(), "{text:?}");
        }
    }
}
