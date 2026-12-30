// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, utf_specialchevron, utf_left, utf_right, Key_EntryInsert, Key_EntryLine, Key_ConsoleInsert, Key_ConsoleReplace, Key_Demoji, Key_Console
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/console.c, Key_ClearTyping, Con_History_Load, Con_History_Save

//! The line that a player types at the main console, and the lines typed before it (CSM-28.8).

use std::collections::BTreeMap;

use qs_bytes::unicode::{Encoding, utf8_encode};

use super::client_program::Clipboard;
use super::keys::{KeyBinds, KeyNumber};

/// The keys that a line is edited with, each with its fellow on the number pad and the gamepad.
pub(super) const LEFT: [KeyNumber; 3] = keys([134, 163, 246]);
pub(super) const RIGHT: [KeyNumber; 3] = keys([135, 165, 247]);
pub(super) const UP: [KeyNumber; 3] = keys([132, 161, 244]);
pub(super) const DOWN: [KeyNumber; 3] = keys([133, 167, 245]);
pub(super) const DELETE: [KeyNumber; 2] = keys([140, 171]);
pub(super) const HOME: [KeyNumber; 2] = keys([143, 160]);
pub(super) const END: [KeyNumber; 2] = keys([144, 166]);
pub(super) const BACKSPACE: KeyNumber = KeyNumber::new(127);
const INSERT: KeyNumber = KeyNumber::new(139);
const MIDDLE_BUTTON: KeyNumber = KeyNumber::new(180);

const fn keys<const N: usize>(numbers: [i32; N]) -> [KeyNumber; N] {
    let mut keys = [KeyNumber::ESCAPE; N];
    let mut rest: &[i32] = &numbers;
    let mut to: &mut [KeyNumber] = &mut keys;
    while let ([number, more @ ..], [key, others @ ..]) = (rest, to) {
        *key = KeyNumber::new(*number);
        rest = more;
        to = others;
    }
    keys
}

/// What stands for a control character, when the system gives those.
const CONTROLS: [(u32, u32); 18] = [
    (27, 0xe010),
    (29, 0xe011),
    (7, 0xe086),
    (18, 0xe087),
    (25, 0xe088),
    (2, 0xe089),
    (19, 0xe080),
    (4, 0xe081),
    (6, 0xe082),
    (1, 0xe083),
    (21, 0xe01d),
    (9, 0xe01e),
    (15, 0xe01f),
    (10, 0xe01c),
    (16, 0xe09c),
    (13, 0xe08b),
    (11, 0xe08d),
    (14, 0x0d),
];
/// Quake's own characters, by what is typed with ctrl.
const WITH_CTRL: [(u8, u32); 18] = [
    (b'[', 0xe010),
    (b']', 0xe011),
    (b'g', 0xe086),
    (b'r', 0xe087),
    (b'y', 0xe088),
    (b'b', 0xe089),
    (b'(', 0xe080),
    (b'=', 0xe081),
    (b')', 0xe082),
    (b'a', 0xe083),
    (b'<', 0xe01d),
    (b'-', 0xe01e),
    (b'>', 0xe01f),
    (b',', 0xe01c),
    (b'.', 0xe09c),
    (b'B', 0xe08b),
    (b'C', 0xe08d),
    (b'n', 0x0d),
];
/// Quake's yellow digits, and what makes a character red.
const YELLOW_DIGITS: u32 = 0xe012;
const RED: u32 = 0xe080;
/// The longest line once its short names for pictures are replaced.
const LONGEST: usize = 8191;

/// What a key did to the line, beside changing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Edited {
    Taken,
    /// A character before the cursor went.
    Deleted,
    Copy,
    Cut(Vec<u8>),
    Paste(Clipboard),
}

/// `key_lines`, `edit_line`, `history_line` and `key_linepos`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputLine {
    /// The lines that were typed before, 256 at most, by their places.
    before: BTreeMap<u8, Vec<u8>>,
    /// The place of the line that is typed, and of the one that was last looked at.
    place: u8,
    shown: u8,
    text: Vec<u8>,
    cursor: usize,
    /// `con_commandmatch`: which of the commands that the text may become is meant, from 1, and 0
    /// when none is.
    pub(super) matched: usize,
}

/// Whether the `^` at `at` is one that marks something, and not the second of two.
fn is_mark(text: &[u8], at: usize) -> bool {
    let upto = text.get(..=at).unwrap_or_default();
    upto.iter().rev().take_while(|byte| **byte == b'^').count() & 1 == 1
}

fn is_marked(text: &[u8], at: usize, bracket: u8) -> bool {
    text.get(at.saturating_add(1)) == Some(&bracket) && is_mark(text, at)
}

/// Whether the cursor passes a link as one character.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Links {
    Whole,
    Inside,
}

/// `utf_left`: the place before `cursor`.
fn left_of(text: &[u8], cursor: usize, links: Links) -> usize {
    let is_follower = |at: usize| text.get(at).is_some_and(|byte| byte.leading_ones() == 1);
    let mut at = cursor.saturating_sub(1);
    while at > 0 && is_follower(at) {
        at = at.saturating_sub(1);
    }
    let link_ends = at
        .checked_sub(1)
        .is_some_and(|mark| is_marked(text, mark, b']'));
    match links {
        Links::Whole if link_ends => {
            let start = (0..at).rev().find(|start| is_marked(text, *start, b'['));
            start.unwrap_or(at)
        }
        Links::Whole | Links::Inside => at,
    }
}

/// `utf_right`: the place after the character at `cursor`.
fn right_of(text: &[u8], cursor: usize, links: Links) -> usize {
    const LONGEST_CHARACTER: usize = 7;
    match links {
        Links::Whole if is_marked(text, cursor, b'[') => {
            let end = (cursor..text.len()).find(|end| is_marked(text, *end, b']'));
            return end.map_or(text.len(), |end| end.saturating_add(2));
        }
        Links::Whole | Links::Inside => {}
    }
    let first = text.get(cursor).copied().unwrap_or(0);
    let length = usize::try_from(first.leading_ones()).unwrap_or(1);
    let length = if (2..=LONGEST_CHARACTER).contains(&length) {
        length
    } else {
        1
    };
    cursor.saturating_add(length).min(text.len())
}

impl InputLine {
    #[must_use]
    pub fn text(&self) -> &[u8] {
        &self.text
    }

    /// How many bytes are before the cursor.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// `Key_ClearTyping`.
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    /// `Key_EntryInsert`: puts `text` at the cursor, as one line.
    pub fn insert(&mut self, text: &[u8]) {
        let one_line = text.iter().map(|byte| match byte {
            b'\r' => b' ',
            b'\n' => b';',
            _ => *byte,
        });
        let at = self.cursor.min(self.text.len());
        self.text.splice(at..at, one_line);
        self.cursor = at.saturating_add(text.len());
    }

    /// `Key_ConsoleReplace`.
    pub(super) fn replace(&mut self, text: &[u8]) {
        if !text.is_empty() {
            self.clear();
            self.insert(text);
        }
    }

    /// The line is entered: it is kept with those before it, and an empty one starts.
    pub(super) fn enter(&mut self) {
        let text = core::mem::take(&mut self.text);
        if text.is_empty() {
            self.before.remove(&self.place);
        } else {
            self.before.insert(self.place, text);
        }
        self.place = self.place.wrapping_add(1);
        self.before.remove(&self.place);
        self.shown = self.place;
        self.cursor = 0;
        self.matched = 0;
    }

    /// The nearest place with a line longer than `shorter`, from the last shown one on; the place
    /// of the typed line when there is none.
    fn sought(&self, shorter: usize, next: fn(u8) -> u8) -> u8 {
        let mut place = next(self.shown);
        while place != self.place
            && self
                .before
                .get(&place)
                .is_none_or(|line| line.len() <= shorter)
        {
            place = next(place);
        }
        place
    }

    /// Shows the line that was typed before.
    pub(super) fn look_back(&mut self) {
        self.shown = self.sought(0, |place| place.wrapping_sub(1));
        if self.shown == self.place {
            self.shown = self.place.wrapping_add(1);
        }
        self.show_kept();
        self.matched = 0;
    }

    /// Shows the line that was typed after, or an empty one.
    pub(super) fn look_forward(&mut self) {
        if self.shown == self.place {
            self.matched = 0;
        } else {
            self.shown = self.sought(1, |place| place.wrapping_add(1));
        }
        self.show_kept();
    }

    fn show_kept(&mut self) {
        self.text = self.before.get(&self.shown).cloned().unwrap_or_default();
        self.cursor = self.text.len();
    }

    /// `Con_History_Load`: takes the lines of the file `conhistory.txt`.
    pub fn load(&mut self, file: &[u8]) {
        *self = Self::default();
        for line in file.split_inclusive(|byte| *byte == b'\n') {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            self.text = line.to_vec();
            self.enter();
        }
    }

    /// `Con_History_Save`: the lines for that file.
    #[must_use]
    pub fn history(&self) -> Vec<u8> {
        let lines = self.before.range(..self.place);
        lines.fold(Vec::new(), |mut out, (_, line)| {
            out.extend_from_slice(line);
            out.push(b'\n');
            out
        })
    }

    /// `Key_EntryLine`: `key` or `character` is typed (CSM-28.9).
    pub(super) fn edit(
        &mut self,
        (mut key, character): (KeyNumber, u32),
        keys: &KeyBinds,
        encoding: Encoding,
    ) -> Edited {
        const COPY: u32 = 3;
        const PASTE: u32 = 22;
        const CUT: u32 = 24;
        const CLEAR: u32 = 21;
        let is_down = |either: [KeyNumber; 2]| either.iter().any(|key| keys.is_down(*key));
        let ctrl = is_down([KeyNumber::LEFT_CTRL, KeyNumber::RIGHT_CTRL]);
        let shift = is_down([KeyNumber::LEFT_SHIFT, KeyNumber::RIGHT_SHIFT]);
        let links = if is_down([KeyNumber::LEFT_ALT, KeyNumber::RIGHT_ALT]) {
            Links::Inside
        } else {
            Links::Whole
        };
        let mut character = character;
        if LEFT.contains(&key) {
            self.move_left(ctrl.into(), links);
            return Edited::Taken;
        }
        if RIGHT.contains(&key) {
            if self.cursor < self.text.len() {
                self.move_right(ctrl.into(), links);
                return Edited::Taken;
            }
            character = u32::from(b' ');
        }
        if DELETE.contains(&key) {
            if self.cursor < self.text.len() {
                let end = right_of(&self.text, self.cursor, links);
                self.text.drain(self.cursor..end);
                return Edited::Taken;
            }
            key = BACKSPACE;
        }
        if key == BACKSPACE {
            if self.cursor > 0 {
                let start = left_of(&self.text, self.cursor, links);
                self.text.drain(start..self.cursor);
                self.cursor = start;
            }
            return Edited::Deleted;
        }
        if HOME.contains(&key) {
            self.cursor = 0;
            return Edited::Taken;
        }
        if END.contains(&key) {
            self.cursor = self.text.len();
            return Edited::Taken;
        }
        let is_letter = |letter: u8, control: u32| {
            let typed = u8::try_from(character).map(|typed| typed.to_ascii_lowercase());
            ctrl && (typed == Ok(letter) || character == control)
        };
        if is_letter(b'c', COPY) || ctrl && key == INSERT {
            return Edited::Copy;
        }
        if key == MIDDLE_BUTTON {
            return Edited::Paste(Clipboard::Selected);
        }
        if is_letter(b'v', PASTE) || shift && key == INSERT {
            return Edited::Paste(Clipboard::Copied);
        }
        if is_letter(b'x', CUT) {
            let text = core::mem::take(&mut self.text);
            self.cursor = 0;
            return Edited::Cut(text);
        }
        if is_letter(b'u', CLEAR) {
            self.clear();
            return Edited::Taken;
        }
        if let Some(character) = Step::from(ctrl).character(character, keys, encoding) {
            self.insert(&utf8_encode(character));
        }
        Edited::Taken
    }

    fn move_left(&mut self, by: Step, links: Links) {
        let is_space = |line: &Self| {
            let before = line.cursor.checked_sub(1);
            before.and_then(|before| line.text.get(before)) == Some(&b' ')
        };
        match by {
            Step::Character => self.cursor = left_of(&self.text, self.cursor, links),
            Step::Word => {
                while self.cursor > 0 && is_space(self) {
                    self.cursor = left_of(&self.text, self.cursor, links);
                }
                while self.cursor > 0 && !is_space(self) {
                    self.cursor = left_of(&self.text, self.cursor, links);
                }
            }
        }
    }

    fn move_right(&mut self, by: Step, links: Links) {
        self.cursor = right_of(&self.text, self.cursor, links);
        match by {
            Step::Character => {}
            Step::Word => {
                while self.text.get(self.cursor).is_some_and(|byte| *byte != b' ') {
                    self.cursor = right_of(&self.text, self.cursor, links);
                }
                while self.text.get(self.cursor) == Some(&b' ') {
                    self.cursor = right_of(&self.text, self.cursor, links);
                }
            }
        }
    }
}

/// How far a key moves the cursor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Character,
    /// With ctrl held.
    Word,
}

impl From<bool> for Step {
    fn from(with_ctrl: bool) -> Self {
        if with_ctrl {
            Self::Word
        } else {
            Self::Character
        }
    }
}

impl Step {
    /// The character that is typed, which ctrl and alt make one of Quake's own.
    fn character(self, typed: u32, keys: &KeyBinds, encoding: Encoding) -> Option<u32> {
        const SPACE: u32 = 32;
        const PRINTED: core::ops::Range<u32> = 33..128;
        if typed < SPACE {
            let mut controls = CONTROLS.iter();
            let found = controls.find(|(control, _)| *control == typed);
            return found.map(|(_, character)| *character);
        }
        match encoding {
            Encoding::Latin => return Some(typed),
            Encoding::Quake | Encoding::Utf8 | Encoding::Utf8Forced => {}
        }
        let ascii = u8::try_from(typed).ok();
        let changed = match self {
            Self::Word if !keys.is_down(KeyNumber::RIGHT_ALT) => match ascii {
                Some(digit @ b'0'..=b'9') => {
                    YELLOW_DIGITS.saturating_add(u32::from(digit.saturating_sub(b'0')))
                }
                _ => {
                    let mut known = WITH_CTRL.iter();
                    let found = known.find(|(key, _)| Some(*key) == ascii);
                    found.map_or(typed, |(_, character)| *character)
                }
            },
            Self::Word | Self::Character => typed,
        };
        if keys.is_down(KeyNumber::LEFT_ALT) && PRINTED.contains(&changed) {
            Some(changed | RED)
        } else {
            Some(changed)
        }
    }
}

/// `Key_Demoji`: `text` with each short name of `table`, such as `:rl:`, as the text that it
/// stands for.
pub(super) fn with_pictures(text: &[u8], table: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let [first, more @ ..] = rest {
        let named = table
            .iter()
            .filter(|_| *first == b':')
            .find_map(|(name, picture)| Some((rest.strip_prefix(&**name)?, picture)));
        if let Some((after, picture)) = named {
            if out.len().saturating_add(picture.len()) >= LONGEST {
                break;
            }
            out.extend_from_slice(picture);
            rest = after;
        } else {
            out.push(*first);
            rest = more;
        }
    }
    out.truncate(LONGEST);
    out
}

#[cfg(test)]
mod tests;
