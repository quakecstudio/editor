// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, KeyModifier, Key_GetBindMap, Key_SetBindMap, Key_GetBinding, Key_StringToKeynum, Key_KeynumToStringRaw, Key_KeynumToString, Key_SetBinding, Key_Unbind_f, Key_Unbindall_f, Key_Bind_f, Key_WriteBindings, Key_Event
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/menu.c, M_FindKeysForBind
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, MP_TranslateFTEtoQCCodes, MP_TranslateQCtoFTECodes

//! FTEQW's keys (CSM-23): their numbers and names, and the command that each runs, alone or with
//! shift, alt and ctrl.

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::fte::parse::{Escapes, Quotes, Words, quoted};

use crate::user_commands::atoi;

/// A key, by FTEQW's own number for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyNumber(i32);

/// The first number that no key has, `K_MAX`.
const KEYS: i32 = 299;
/// The numbers below this one are characters.
const CHARACTERS: i32 = 128;
/// The bytes that the name of a key and its command are written in.
const NAME_ROOM: usize = 256;
const COMMAND_ROOM: usize = 2048;

/// The keys that have a sibling on the other side of the keyboard: a right key without a command
/// runs the left one's.
const SIDES: [(KeyNumber, KeyNumber); 4] = [
    (KeyNumber::RIGHT_ALT, KeyNumber::LEFT_ALT),
    (KeyNumber::RIGHT_CTRL, KeyNumber::LEFT_CTRL),
    (KeyNumber::RIGHT_SHIFT, KeyNumber::LEFT_SHIFT),
    (KeyNumber(275), KeyNumber(274)),
];

/// What the buttons of a gamepad do that have no command.
const GAMEPAD: [(i32, &[u8]); 17] = [
    (242, b"+jump"),
    (243, b"+weaponwheel"),
    (254, b"+button3"),
    (255, b"+attack"),
    (239, b"togglemenu"),
    (233, b"impulse 10"),
    (234, b"+button4"),
    (235, b"+button5"),
    (236, b"+button6"),
    (237, b"+showscores"),
    (264, b"+button8"),
    (244, b"+forward"),
    (245, b"+back"),
    (246, b"+moveleft"),
    (247, b"+moveright"),
    (238, b"togglemenu"),
    (240, b"+movedown"),
];

impl KeyNumber {
    pub const ESCAPE: Self = Self(27);
    pub const LEFT_ALT: Self = Self(136);
    pub const LEFT_CTRL: Self = Self(137);
    pub const LEFT_SHIFT: Self = Self(138);
    pub const RIGHT_ALT: Self = Self(280);
    pub const RIGHT_CTRL: Self = Self(281);
    pub const RIGHT_SHIFT: Self = Self(282);
    /// The left button of the mouse.
    pub const MOUSE: Self = Self(178);
    /// A finger on the screen.
    pub const TOUCH: Self = Self(295);

    #[must_use]
    pub const fn new(number: i32) -> Self {
        Self(number)
    }

    #[must_use]
    pub const fn number(self) -> i32 {
        self.0
    }

    /// The key that a program has the number `code` for (CSM-23.1).
    #[must_use]
    pub fn from_program(code: i32) -> Self {
        let mut runs = PROGRAM_KEYS.iter();
        let run = runs.find(|(first, _, count)| (0..*count).contains(&code.wrapping_sub(*first)));
        Self(run.map_or_else(
            || Self::unlisted(code),
            |(programs, ours, _)| ours.wrapping_add(code.wrapping_sub(*programs)),
        ))
    }

    /// The number that a program has for the key.
    #[must_use]
    pub fn for_program(self) -> i32 {
        let mut runs = PROGRAM_KEYS.iter();
        let run = runs.find(|(_, first, count)| (0..*count).contains(&self.0.wrapping_sub(*first)));
        run.map_or_else(
            || Self::unlisted(self.0),
            |(programs, ours, _)| programs.wrapping_add(self.0.wrapping_sub(*ours)),
        )
    }

    /// A number that only one of the two has is told by its negative.
    fn unlisted(number: i32) -> i32 {
        if (-1..CHARACTERS).contains(&number) {
            // A program that has not found a key asks for -1.
            number
        } else {
            number.wrapping_neg()
        }
    }

    /// `Key_StringToKeynum`: the key that `text` names, and what is held with it: every slot when
    /// the text names nothing (CSM-23.2).
    #[must_use]
    pub fn named(text: &[u8]) -> Option<(Self, Slots)> {
        const PREFIXES: [(&[u8], Modifiers); 3] = [
            (b"shift", Modifiers::SHIFT),
            (b"ctrl", Modifiers::CTRL),
            (b"alt", Modifiers::ALT),
        ];
        let mut name = text;
        let mut held = Modifiers::NONE;
        while let Some((rest, modifier)) = PREFIXES.iter().find_map(|(prefix, modifier)| {
            let (start, rest) = name.split_at_checked(prefix.len())?;
            let [b'+' | b' ', rest @ ..] = rest else {
                return None;
            };
            (start.eq_ignore_ascii_case(prefix) && !rest.is_empty()).then_some((rest, *modifier))
        }) {
            name = rest;
            held = held.with(modifier);
        }
        let slots = if held == Modifiers::NONE {
            Slots::All
        } else {
            Slots::One(BindSlot::held(held))
        };
        let number = match name {
            [] => return None,
            [character] if character.is_ascii() => i32::from(character.to_ascii_lowercase()),
            [_] => return None,
            _ => {
                let name = name.strip_prefix(b"K_").unwrap_or(name);
                let mut known = NAMES.iter();
                match known.find(|(known, _)| known.as_bytes().eq_ignore_ascii_case(name)) {
                    Some((_, number)) => *number,
                    None => Self::lowered(atoi(name)),
                }
            }
        };
        (number > 0).then_some((Self(number), slots))
    }

    /// A key that is named by its number: a letter's is that of the small one.
    fn lowered(number: i32) -> i32 {
        match u8::try_from(number) {
            Ok(character) => i32::from(character.to_ascii_lowercase()),
            Err(_) => number,
        }
    }

    /// `Key_KeynumToString`: the name of the key, after what is held with it (CSM-23.2).
    #[must_use]
    pub fn name(self, slot: BindSlot) -> String {
        if self.0 < 0 {
            return "<KEY NOT FOUND>".to_owned();
        }
        let printable = u8::try_from(self.0)
            .ok()
            .filter(|key| key.is_ascii_graphic() && !matches!(key, b'\'' | b'"' | b'\\'));
        let name = match printable {
            None => self.long_name(),
            Some(key) => char::from(key).to_string(),
        };
        format!("{}{name}", slot.prefix())
    }

    fn long_name(self) -> String {
        let known = NAMES.iter().find(|(_, number)| *number == self.0);
        // A name of one digit would be the digit's own key.
        known.map_or_else(|| format!("{:02}", self.0), |(name, _)| (*name).to_owned())
    }

    /// Whether the key is the shift, the alt or the ctrl of either side.
    fn modifier(self) -> Modifiers {
        match self {
            Self::LEFT_SHIFT | Self::RIGHT_SHIFT => Modifiers::SHIFT,
            Self::LEFT_ALT | Self::RIGHT_ALT => Modifiers::ALT,
            Self::LEFT_CTRL | Self::RIGHT_CTRL => Modifiers::CTRL,
            _ => Modifiers::NONE,
        }
    }
}

/// Which of shift, alt and ctrl are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const CTRL: Self = Self(4);
    /// How many ways there are to hold them.
    const WAYS: u8 = 8;

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// One of the places that a key has for a command: a place for each way to hold the modifiers,
/// then one for each map of keys that a program may choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct BindSlot(u8);

impl BindSlot {
    /// `KEY_MODIFIERSTATES`.
    const COUNT: u8 = 16;

    #[must_use]
    pub const fn held(modifiers: Modifiers) -> Self {
        Self(modifiers.0)
    }

    /// The place of map `map`, which is from 1 to 8.
    #[must_use]
    pub fn of_map(map: i32) -> Option<Self> {
        let map = u8::try_from(map).ok()?.checked_sub(1)?;
        (map < Modifiers::WAYS).then_some(Self(Modifiers::WAYS | map))
    }

    /// The number of its map, 0 when it is the place of modifiers.
    fn map(self) -> i32 {
        let map = self.0.checked_sub(Modifiers::WAYS);
        map.map_or(0, |map| i32::from(map).saturating_add(1))
    }

    /// The place of a number from 0 to 15.
    #[must_use]
    pub fn of(number: i32) -> Option<Self> {
        let number = u8::try_from(number).ok()?;
        (number < Self::COUNT).then_some(Self(number))
    }

    /// What stands before the name of the key.
    fn prefix(self) -> &'static str {
        const NAMES: [&str; 8] = [
            "",
            "Shift+",
            "Alt+",
            "Alt+Shift+",
            "Ctrl+",
            "Ctrl+Shift+",
            "Ctrl+Alt+",
            "Ctrl+Alt+Shift+",
        ];
        NAMES.get(usize::from(self.0)).copied().unwrap_or_default()
    }
}

/// The places that a command is put into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slots {
    /// Every place of the modifiers. A command that is taken away goes from the maps' too.
    All,
    One(BindSlot),
}

impl Slots {
    /// The places that a program means by `number`: -1 is all.
    #[must_use]
    pub fn of(number: i32) -> Option<Self> {
        if number == -1 {
            Some(Self::All)
        } else {
            BindSlot::of(number).map(Self::One)
        }
    }
}

/// What a console command about keys prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindReply {
    Nothing,
    Say(String),
    /// Printed only with `cl_warncmd`.
    Warn(String),
}

/// How a key went down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    First(Modifiers),
    /// The key was down already.
    Repeated,
}

/// The commands of the keys, and which keys are down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyBinds {
    commands: BTreeMap<(KeyNumber, BindSlot), Vec<u8>>,
    /// `key_bindmaps`: the maps whose commands come before those of the modifiers.
    maps: [Option<BindSlot>; 2],
    down: BTreeSet<KeyNumber>,
    /// `releasecommand`: what each key runs as it comes up.
    releases: BTreeMap<KeyNumber, Vec<u8>>,
}

impl KeyBinds {
    /// The command of `key` in one place.
    #[must_use]
    pub fn command(&self, key: KeyNumber, slot: BindSlot) -> Option<&[u8]> {
        self.commands.get(&(key, slot)).map(Vec::as_slice)
    }

    /// The command of `key` in the first of the two chosen maps that has one (CSM-23.4).
    #[must_use]
    pub fn chosen_command(&self, key: KeyNumber) -> Option<&[u8]> {
        let mut maps = self.maps.iter();
        maps.find_map(|map| self.command(key, map.unwrap_or_default()))
    }

    /// `Key_SetBinding`: gives `key` a command, or takes it away (CSM-23.3).
    pub fn set(&mut self, key: KeyNumber, slots: Slots, command: Option<&[u8]>) {
        if !(0..KEYS).contains(&key.0) {
            return;
        }
        let (first, count) = match (slots, command) {
            (Slots::One(slot), _) => (slot.0, 1),
            (Slots::All, Some(_)) => (0, Modifiers::WAYS),
            (Slots::All, None) => (0, BindSlot::COUNT),
        };
        for slot in (first..BindSlot::COUNT).take(usize::from(count)) {
            let place = (key, BindSlot(slot));
            match command {
                Some(command) => drop(self.commands.insert(place, command.to_vec())),
                None => drop(self.commands.remove(&place)),
            }
        }
    }

    /// `Key_GetBindMap`: the numbers of the two chosen maps, 0 for none.
    #[must_use]
    pub fn maps(&self) -> [i32; 2] {
        self.maps.map(|map| map.map_or(0, BindSlot::map))
    }

    /// `Key_SetBindMap`.
    pub fn choose_maps(&mut self, maps: [i32; 2]) {
        self.maps = maps.map(BindSlot::of_map);
    }

    /// `M_FindKeysForBind`: the first `most` keys whose command starts with the whole of
    /// `command`, in map `map` or with any modifiers (CSM-23.5).
    #[must_use]
    pub fn keys_for(&self, map: i32, command: &[u8], most: usize) -> Vec<(KeyNumber, BindSlot)> {
        let of_map = BindSlot::of_map(map);
        let is_looked_at = |slot: BindSlot| match of_map {
            Some(map) => slot == map,
            None => slot.map() == 0,
        };
        let runs = |bound: &[u8]| {
            let rest = bound.strip_prefix(command);
            rest.is_some_and(|rest| matches!(rest, [] | [b' ' | b';', ..]))
        };
        let is_told_with_fewer = |key: KeyNumber, slot: BindSlot, bound: &[u8]| {
            let modifiers = Modifiers(slot.0);
            (0..slot.0).any(|fewer| {
                of_map.is_none()
                    && modifiers.has(Modifiers(fewer))
                    && self.command(key, BindSlot(fewer)) == Some(bound)
            })
        };
        self.commands
            .iter()
            .filter(|((_, slot), bound)| is_looked_at(*slot) && runs(bound))
            .filter(|((key, slot), bound)| !is_told_with_fewer(*key, *slot, bound))
            .map(|(place, _)| *place)
            .take(most)
            .collect()
    }

    /// `Key_Bind_f`: runs the line of a `bind`, an `in_bind` or a `bindlevel` command.
    /// `alias_of` gives what an alias stands for (CSM-23.6).
    pub fn bind(&mut self, line: &[u8], alias_of: impl Fn(&[u8]) -> Option<Vec<u8>>) -> BindReply {
        let mut line = Line { text: line, at: 0 };
        let command = line.next().unwrap_or_default();
        let (map, has_level) = match command.as_slice() {
            b"in_bind" => (atoi(&line.next().unwrap_or_default()), false),
            b"bindlevel" => (0, true),
            _ => (0, false),
        };
        let name = line.next();
        let level = has_level.then(|| line.next());
        let (Some(name), None | Some(Some(_))) = (name, level) else {
            let shown = String::from_utf8_lossy(&command);
            let level = if has_level { "<level> " } else { "" };
            return BindReply::Say(format!(
                "{shown} <key> {level}[command] : attach a command to a key\n"
            ));
        };
        let shown = String::from_utf8_lossy(&name);
        let Some((key, mut slots)) = KeyNumber::named(&name) else {
            return BindReply::Warn(format!("\"{shown}\" isn't a valid key\n"));
        };
        if map != 0 {
            let Some(slot) = BindSlot::of_map(map) else {
                return BindReply::Warn(format!("unsupported bindmap {map}\n"));
            };
            match slots {
                Slots::All => slots = Slots::One(slot),
                Slots::One(_) => {
                    return BindReply::Warn(
                        "modifiers cannot be combined with bindmaps\n".to_owned(),
                    );
                }
            }
        }
        let rest = line.rest();
        let words = line.count();
        match words {
            0 => {
                let slot = match slots {
                    Slots::All => BindSlot::default(),
                    Slots::One(slot) => slot,
                };
                BindReply::Say(self.describe(key, slot, &name, alias_of))
            }
            1 => {
                let word = Line { text: rest, at: 0 }.next();
                self.set(key, slots, word.as_deref());
                BindReply::Nothing
            }
            _ => {
                self.set(key, slots, Some(rest));
                BindReply::Nothing
            }
        }
    }

    /// What `bind` prints of a key that it is given no command for.
    fn describe(
        &self,
        key: KeyNumber,
        slot: BindSlot,
        typed: &[u8],
        alias_of: impl Fn(&[u8]) -> Option<Vec<u8>>,
    ) -> String {
        let name = key.name(slot);
        let Some(command) = self.command(key, slot) else {
            return format!("\"{name}\" is not bound\n");
        };
        let quote = |text: &[u8]| {
            let text = quoted(text, COMMAND_ROOM, Quotes::Written, Escapes::None);
            String::from_utf8_lossy(&text).into_owned()
        };
        let typed = String::from_utf8_lossy(typed);
        let shown = String::from_utf8_lossy(command);
        match alias_of(command) {
            Some(alias) => format!(
                "^[\"{name}\"\\type\\bind {typed} {}^] = ^[\"{shown}\"\\type\\alias {shown} {}^]\n",
                quote(command),
                quote(&alias)
            ),
            // The link has the command and the key the other way round in FTE too.
            None => {
                format!("^[\"{name}\"\\type\\bind {shown} {typed}^] = \"{shown}\"\n")
            }
        }
    }

    /// `Key_Unbind_f`, for the line of the command.
    pub fn unbind(&mut self, line: &[u8]) -> BindReply {
        let mut line = Line { text: line, at: 0 };
        line.next();
        let name = line.next();
        let (Some(name), None) = (name, line.next()) else {
            return BindReply::Say("unbind <key> : remove commands from a key\n".to_owned());
        };
        match KeyNumber::named(&name) {
            Some((key, slots)) => {
                self.set(key, slots, None);
                BindReply::Nothing
            }
            None => {
                let shown = String::from_utf8_lossy(&name);
                BindReply::Warn(format!("\"{shown}\" isn't a valid key\n"))
            }
        }
    }

    /// `Key_Unbindall_f`.
    pub fn unbind_all(&mut self) {
        self.commands.clear();
    }

    /// `Key_WriteBindings`: the commands that bind the keys as they are now (CSM-23.7).
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let command = |key, slot| self.command(key, BindSlot(slot)).unwrap_or_default();
        let quote = |text: &[u8], room| quoted(text, room, Quotes::Written, Escapes::None);
        let mut text = Vec::new();
        let keys: BTreeSet<KeyNumber> = self.commands.keys().map(|(key, _)| *key).collect();
        for key in keys {
            let needs_quotes = key.0 == i32::from(b';') || key.0 <= i32::from(b' ');
            let mut write = |start: &str, slot: BindSlot, bound: &[u8]| {
                let mut name = key.name(slot).into_bytes();
                if needs_quotes || slot != BindSlot::default() || name == b"+" {
                    name = quote(&name, NAME_ROOM);
                }
                text.extend_from_slice(start.as_bytes());
                text.extend_from_slice(&name);
                text.push(b' ');
                text.extend_from_slice(&quote(bound, COMMAND_ROOM));
                text.push(b'\n');
            };
            // The first line binds the key whatever is held, and the others change that.
            let base = command(key, 0);
            for slot in 0..Modifiers::WAYS {
                let bound = command(key, slot);
                let is_first = slot == 0 && self.command(key, BindSlot(slot)).is_some();
                if bound != base || is_first {
                    write("bind ", BindSlot(slot), bound);
                }
            }
            for map in Modifiers::WAYS..BindSlot::COUNT {
                let bound = command(key, map);
                if !bound.is_empty() {
                    let start = format!("in_bind {} ", BindSlot(map).map());
                    write(&start, BindSlot::default(), bound);
                }
            }
        }
        text
    }

    /// The other shift, when `key` is a shift that goes down while the other is still down. Some
    /// keyboards do not tell that the other came up, so it is to be let go first.
    #[must_use]
    pub fn forgotten_shift(&self, key: KeyNumber) -> Option<KeyNumber> {
        let other = match key {
            KeyNumber::LEFT_SHIFT => KeyNumber::RIGHT_SHIFT,
            KeyNumber::RIGHT_SHIFT => KeyNumber::LEFT_SHIFT,
            _ => return None,
        };
        (!self.down.contains(&key) && self.down.contains(&other)).then_some(other)
    }

    /// `key` goes down, whatever then has it.
    pub fn press(&mut self, key: KeyNumber) -> Press {
        let held = self.down.iter().map(|key| key.modifier());
        let held = held.fold(Modifiers::NONE, Modifiers::with);
        if self.down.insert(key) {
            Press::First(held)
        } else {
            Press::Repeated
        }
    }

    /// `key` comes up.
    pub fn let_go(&mut self, key: KeyNumber) {
        self.down.remove(&key);
    }

    #[must_use]
    pub fn is_down(&self, key: KeyNumber) -> bool {
        self.down.contains(&key)
    }

    /// The text for the console when the game has `key`, which went down (CSM-23.8).
    pub fn run(&mut self, key: KeyNumber, press: Press) -> Vec<u8> {
        let Press::First(held) = press else {
            return Vec::new();
        };
        let slot = BindSlot::held(held);
        let of_maps = self.maps.iter().flatten().map(|map| (key, *map));
        let bound = of_maps
            .chain([(key, slot)])
            .find_map(|(key, slot)| self.command(key, slot).filter(|bound| !bound.is_empty()));
        let (key_of_it, bound) = match bound {
            Some(bound) => (key, Some(bound)),
            None => self.fallback(key, slot),
        };
        let mut text = Vec::new();
        let mut release = None;
        if let Some(bound) = bound {
            let with_key = |start: &[u8], rest: &[u8]| {
                let number = format!(" {}\n", key_of_it.0);
                [start, rest, number.as_bytes()].concat()
            };
            match bound {
                [b'+', rest @ ..] => {
                    text = with_key(b"+", rest);
                    release = Some(with_key(b"-", rest));
                }
                _ => text = [bound, b"\n"].concat(),
            }
        }
        // What the key has not let go of yet comes first.
        let before = self.releases.remove(&key);
        let before = before.filter(|before| Some(before) != release.as_ref());
        if let Some(release) = release {
            self.releases.insert(key, release);
        }
        [before.unwrap_or_default(), text].concat()
    }

    /// What a key without a command does.
    fn fallback(&self, key: KeyNumber, slot: BindSlot) -> (KeyNumber, Option<&[u8]>) {
        if let Some((_, command)) = GAMEPAD.iter().find(|(button, _)| *button == key.0) {
            return (key, Some(command));
        }
        let left = SIDES.iter().find(|(right, _)| *right == key);
        let key = left.map_or(key, |(_, left)| *left);
        (key, self.command(key, slot))
    }

    /// The text for the console once `key` has come up, whatever has the keys now.
    pub fn release(&mut self, key: KeyNumber) -> Vec<u8> {
        self.releases.remove(&key).unwrap_or_default()
    }
}

/// The words of a command's line.
struct Line<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Line<'a> {
    /// The text after the words that have been read.
    fn rest(&self) -> &'a [u8] {
        self.text.get(self.at..).unwrap_or_default().trim_ascii()
    }
}

impl Iterator for Line<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let (word, at) = Words::Console.next(self.text, self.at, Escapes::None)?;
        self.at = at;
        Some(word)
    }
}

/// `MP_TranslateQCtoFTECodes`: runs of keys, each by a program's first number, FTE's first
/// number and how many there are.
const PROGRAM_KEYS: [(i32, i32, i32); 36] = [
    (9, 9, 1),
    (13, 13, 1),
    (27, 27, 1),
    (32, 32, 1),
    (127, 127, 1),
    (128, 132, 7),
    (135, 145, 12),
    (147, 139, 6),
    (153, 131, 1),
    (154, 175, 1),
    (155, 129, 1),
    (156, 128, 1),
    (157, 170, 1),
    (158, 166, 3),
    (161, 163, 3),
    (164, 160, 3),
    (167, 171, 2),
    (169, 176, 1),
    (170, 173, 2),
    (172, 169, 1),
    (173, 177, 1),
    (174, 283, 1),
    (512, 178, 3),
    (515, 184, 1),
    (516, 183, 1),
    (517, 181, 2),
    (519, 265, 5),
    (600, 295, 4),
    (768, 185, 48),
    (816, 244, 4),
    (820, 239, 1),
    (821, 237, 1),
    (822, 240, 4),
    (826, 233, 4),
    (830, 254, 10),
    (840, 270, 4),
];

/// `keynames`, in FTE's order: the first name of a key is the one that it is shown by.
const NAMES: [(&str, i32); 244] = [
    ("TAB", 9),
    ("ENTER", 13),
    ("RETURN", 13),
    ("ESCAPE", 27),
    ("SPACE", 32),
    ("BACKSPACE", 127),
    ("UPARROW", 132),
    ("DOWNARROW", 133),
    ("LEFTARROW", 134),
    ("RIGHTARROW", 135),
    ("LALT", 136),
    ("RALT", 280),
    ("LCTRL", 137),
    ("RCTRL", 281),
    ("LSHIFT", 138),
    ("RSHIFT", 282),
    ("ALT", 136),
    ("CTRL", 137),
    ("SHIFT", 138),
    ("F1", 145),
    ("F2", 146),
    ("F3", 147),
    ("F4", 148),
    ("F5", 149),
    ("F6", 150),
    ("F7", 151),
    ("F8", 152),
    ("F9", 153),
    ("F10", 154),
    ("F11", 155),
    ("F12", 156),
    ("INS", 139),
    ("DEL", 140),
    ("PGDN", 141),
    ("PGUP", 142),
    ("HOME", 143),
    ("END", 144),
    ("KP_HOME", 160),
    ("KP_UPARROW", 161),
    ("KP_PGUP", 162),
    ("KP_LEFTARROW", 163),
    ("KP_5", 164),
    ("KP_RIGHTARROW", 165),
    ("KP_END", 166),
    ("KP_DOWNARROW", 167),
    ("KP_PGDN", 168),
    ("KP_ENTER", 169),
    ("KP_INS", 170),
    ("KP_DEL", 171),
    ("KP_SLASH", 172),
    ("KP_MINUS", 173),
    ("KP_PLUS", 174),
    ("KP_NUMLOCK", 175),
    ("KP_STAR", 176),
    ("KP_MULTIPLY", 176),
    ("KP_EQUALS", 177),
    ("KP_0", 170),
    ("KP_1", 166),
    ("KP_2", 167),
    ("KP_3", 168),
    ("KP_4", 163),
    ("KP_6", 165),
    ("KP_7", 160),
    ("KP_8", 161),
    ("KP_9", 162),
    ("KP_PERIOD", 171),
    ("KP_DIVIDE", 172),
    ("NUMLOCK", 175),
    ("MOUSE1", 178),
    ("MOUSE2", 179),
    ("MOUSE3", 180),
    ("MOUSE4", 181),
    ("MOUSE5", 182),
    ("MOUSE6", 265),
    ("MOUSE7", 266),
    ("MOUSE8", 267),
    ("MOUSE9", 268),
    ("MOUSE10", 269),
    ("MWHEELUP", 184),
    ("MWHEELDOWN", 183),
    ("MWHEELLEFT", 268),
    ("MWHEELRIGHT", 269),
    ("TOUCH", 295),
    ("TOUCHSLIDE", 296),
    ("TOUCHTAP", 297),
    ("TOUCHLONG", 298),
    ("LWIN", 274),
    ("RWIN", 275),
    ("WIN", 274),
    ("RCOMMAND", 275),
    ("LCOMMAND", 274),
    ("COMMAND", 274),
    ("LMETA", 274),
    ("RMETA", 275),
    ("APP", 276),
    ("MENU", 276),
    ("SEARCH", 277),
    ("POWER", 130),
    ("VOLUP", 278),
    ("VOLDOWN", 279),
    ("JOY1", 185),
    ("JOY2", 186),
    ("JOY3", 187),
    ("JOY4", 188),
    ("JOY5", 189),
    ("JOY6", 190),
    ("JOY7", 191),
    ("JOY8", 192),
    ("JOY9", 193),
    ("JOY10", 194),
    ("JOY11", 195),
    ("JOY12", 196),
    ("JOY13", 197),
    ("JOY14", 198),
    ("JOY15", 199),
    ("JOY16", 200),
    ("JOY17", 201),
    ("JOY18", 202),
    ("JOY19", 203),
    ("JOY20", 204),
    ("JOY21", 205),
    ("JOY22", 206),
    ("JOY23", 207),
    ("JOY24", 208),
    ("JOY25", 209),
    ("JOY26", 210),
    ("JOY27", 211),
    ("JOY28", 212),
    ("JOY29", 213),
    ("JOY30", 214),
    ("JOY31", 215),
    ("JOY32", 216),
    ("AUX1", 217),
    ("AUX2", 218),
    ("AUX3", 219),
    ("AUX4", 220),
    ("AUX5", 221),
    ("AUX6", 222),
    ("AUX7", 223),
    ("AUX8", 224),
    ("AUX9", 225),
    ("AUX10", 226),
    ("AUX11", 227),
    ("AUX12", 228),
    ("AUX13", 229),
    ("AUX14", 230),
    ("AUX15", 231),
    ("AUX16", 232),
    ("PAUSE", 131),
    ("PRINTSCREEN", 283),
    ("CAPSLOCK", 129),
    ("SCROLLLOCK", 128),
    ("SEMICOLON", 59),
    ("PLUS", 43),
    ("MINUS", 45),
    ("APOSTROPHE", 39),
    ("QUOTES", 34),
    ("TILDE", 126),
    ("BACKQUOTE", 96),
    ("BACKSLASH", 92),
    ("GP_A", 233),
    ("GP_B", 234),
    ("GP_X", 235),
    ("GP_Y", 236),
    ("GP_LSHOULDER", 242),
    ("GP_RSHOULDER", 243),
    ("GP_LTRIGGER", 254),
    ("GP_RTRIGGER", 255),
    ("GP_VIEW", 237),
    ("GP_MENU", 239),
    ("GP_LTHUMB", 240),
    ("GP_RTHUMB", 241),
    ("GP_DPAD_UP", 244),
    ("GP_DPAD_DOWN", 245),
    ("GP_DPAD_LEFT", 246),
    ("GP_DPAD_RIGHT", 247),
    ("GP_GUIDE", 238),
    ("GP_SHARE", 248),
    ("GP_PADDLE1", 249),
    ("GP_PADDLE2", 250),
    ("GP_PADDLE3", 251),
    ("GP_PADDLE4", 252),
    ("GP_TOUCHPAD", 253),
    ("GP_UNKNOWN", 264),
    ("GP_BACK", 237),
    ("GP_START", 239),
    ("GP_CROSS", 233),
    ("GP_CIRCLE", 234),
    ("GP_SQUARE", 235),
    ("GP_TRIANGLE", 236),
    ("GP_MIC", 248),
    ("GP_SELECT", 237),
    ("GP_SHARE", 237),
    ("GP_OPTIONS", 239),
    ("GP_LTHUMB_UP", 256),
    ("GP_LTHUMB_DOWN", 257),
    ("GP_LTHUMB_LEFT", 258),
    ("GP_LTHUMB_RIGHT", 259),
    ("GP_RTHUMB_UP", 260),
    ("GP_RTHUMB_DOWN", 261),
    ("GP_RTHUMB_LEFT", 262),
    ("GP_RTHUMB_RIGHT", 263),
    ("ESC", 27),
    ("B_SPACE", 127),
    ("U_ARROW", 132),
    ("D_ARROW", 133),
    ("L_ARROW", 134),
    ("R_ARROW", 135),
    ("X360_DPAD_UP", 244),
    ("X360_DPAD_DOWN", 245),
    ("X360_DPAD_LEFT", 246),
    ("X360_DPAD_RIGHT", 247),
    ("X360_START", 239),
    ("X360_BACK", 237),
    ("X360_LEFT_THUMB", 240),
    ("X360_RIGHT_THUMB", 241),
    ("X360_LEFT_SHOULDER", 242),
    ("X360_RIGHT_SHOULDER", 243),
    ("X360_A", 233),
    ("X360_B", 234),
    ("X360_X", 235),
    ("X360_Y", 236),
    ("X360_LEFT_TRIGGER", 254),
    ("X360_RIGHT_TRIGGER", 255),
    ("X360_LEFT_THUMB_UP", 256),
    ("X360_LEFT_THUMB_DOWN", 257),
    ("X360_LEFT_THUMB_LEFT", 258),
    ("X360_LEFT_THUMB_RIGHT", 259),
    ("X360_RIGHT_THUMB_UP", 260),
    ("X360_RIGHT_THUMB_DOWN", 261),
    ("X360_RIGHT_THUMB_LEFT", 262),
    ("X360_RIGHT_THUMB_RIGHT", 263),
    ("LTHUMB", 240),
    ("RTHUMB", 241),
    ("LSHOULDER", 242),
    ("RSHOULDER", 243),
    ("ABUTTON", 233),
    ("BBUTTON", 234),
    ("XBUTTON", 235),
    ("YBUTTON", 236),
    ("LTRIGGER", 254),
    ("RTRIGGER", 255),
    ("SC_LPADDLE", 200),
    ("SC_RPADDLE", 201),
];

#[cfg(test)]
mod tests;
