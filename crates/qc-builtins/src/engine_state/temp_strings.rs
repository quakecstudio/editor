// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_AllocTempStringLen, PR_AllocTempString, PR_RunGC, PR_QCGC_Sweep

//! FTEQW's temporary strings, which it frees when no word of the program names them (FTEVM-20).

use qc_vm::{Machine, StringValue};

/// The multiple of bytes a temporary string's size is (FTEVM-11.3).
const ALIGN: usize = 4;

/// What `PR_AllocTempStringLen` adds when there is no room, `prinst.maxtempstrings*2 + 1024`.
const ROOM_ADDED: usize = 1024;

/// The temporary strings of a program FTEQW runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TempStrings {
    /// `prinst.tempstrings`: each string's bytes and the zeros after them, by its number. Its
    /// length is `prinst.maxtempstrings`.
    strings: Vec<Option<Vec<u8>>>,
    /// `prinst.nexttempstring`: where the search for a free number starts.
    next: usize,
    /// `prinst.livetemps`: how many numbers have a string.
    live: usize,
}

impl TempStrings {
    /// `PR_AllocTempString`: a new string with the text `text`, and its value (FTEVM-20.1).
    pub(super) fn add(&mut self, mut text: Vec<u8>) -> i32 {
        if self.live == self.strings.len() {
            let room = self
                .strings
                .len()
                .saturating_mul(2)
                .saturating_add(ROOM_ADDED);
            self.strings.resize(room, None);
        }
        let free = |strings: &[Option<Vec<u8>>]| strings.iter().position(Option::is_none);
        let after = self.strings.get(self.next..).and_then(free);
        let number = after
            .map(|n| n.saturating_add(self.next))
            .or_else(|| free(&self.strings))
            .unwrap_or(0);
        let size = text.len().saturating_add(1);
        text.resize(size.next_multiple_of(ALIGN), 0);
        if let Some(slot) = self.strings.get_mut(number) {
            *slot = Some(text);
        }
        self.next = number;
        self.live = self.live.saturating_add(1);
        StringValue::Temporary.value(u32::try_from(number).unwrap_or(u32::MAX))
    }

    /// The bytes of the string `value` and the zeros after them.
    pub(super) fn buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        let number = usize::try_from(StringValue::number(value)?).ok()?;
        self.strings.get_mut(number)?.as_mut()
    }

    /// The text of the string `value`.
    pub(super) fn text(&self, value: i32) -> Option<&[u8]> {
        let number = usize::try_from(StringValue::number(value)?).ok()?;
        let bytes = self.strings.get(number)?.as_ref()?;
        bytes.split(|byte| *byte == 0).next()
    }

    /// `PR_RunGC`: frees the strings that no word of `machine`'s memory names, once at least half
    /// the numbers are used (FTEVM-20.2).
    pub(super) fn collect(&mut self, machine: &Machine) {
        let half = self.strings.len().midpoint(0);
        if self.live < half || self.next < half {
            return;
        }
        let mut marked = vec![false; self.strings.len()];
        machine.mark_temporaries(|number| {
            if let Some(mark) = usize::try_from(number).ok().and_then(|n| marked.get_mut(n)) {
                *mark = true;
            }
        });
        for (string, marked) in self.strings.iter_mut().zip(marked) {
            if !marked && string.take().is_some() {
                self.live = self.live.saturating_sub(1);
            }
        }
        if self.live >= half {
            self.strings
                .resize(self.strings.len().saturating_mul(2), None);
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use qc_edict::EdictCapacity;
    use qc_progs::{Engine, Function, Game, GameProfile, Progs, ProgsFile, write};
    use qc_types::Slot;
    use qc_vm::Machine;

    use super::{ROOM_ADDED, TempStrings};

    /// Half of the room that the first string makes, [`ROOM_ADDED`].
    const HALF: usize = 512;

    /// The first global that the engine writes nothing to.
    const FIRST_KEPT: usize = 100;

    /// The machine of a program with room in its globals for more than half of the strings.
    fn machine() -> Machine {
        let file = ProgsFile {
            entityfields: 105,
            functions: vec![Function::default()],
            globals: vec![Slot::ZERO; FIRST_KEPT + ROOM_ADDED],
            strings: vec![0; 4],
            ..ProgsFile::default()
        };
        let bytes = write(&file).unwrap();
        let progs = Progs::read(&bytes).unwrap();
        let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
        Machine::with_profile(&progs, 1, EdictCapacity::ID, profile).unwrap()
    }

    /// `count` more strings, and their values.
    fn add(strings: &mut TempStrings, count: usize) -> Vec<i32> {
        (0..count).map(|_| strings.add(b"text".to_vec())).collect()
    }

    /// Has a global of the program name each of `values`.
    fn keep(machine: &mut Machine, values: &[i32]) {
        for (global, value) in (FIRST_KEPT..).zip(values) {
            machine
                .set_global(i32::try_from(global).unwrap(), Slot::from_i32(*value))
                .unwrap();
        }
    }

    /// How many of `values` still have their text.
    fn alive(strings: &TempStrings, values: &[i32]) -> usize {
        values
            .iter()
            .filter(|value| strings.text(**value).is_some())
            .count()
    }

    // spec FTEVM-20.2: nothing is freed until half the numbers have a string and the last one given
    // is in the second half; then the ones that the program does not name are
    #[test]
    fn strings_the_program_forgot_are_freed() {
        let mut machine = machine();
        let mut strings = TempStrings::default();
        let first = add(&mut strings, HALF);
        strings.collect(&machine);
        assert_eq!(
            alive(&strings, &first),
            HALF,
            "the last is in the first half"
        );

        keep(&mut machine, &first[3..4]);
        let next = add(&mut strings, 1);
        strings.collect(&machine);
        assert_eq!(alive(&strings, &first), 1);
        assert!(strings.text(first[3]).is_some());
        assert_eq!(alive(&strings, &next), 0);

        let second = add(&mut strings, HALF - 2);
        strings.collect(&machine);
        assert_eq!(alive(&strings, &second), HALF - 2, "one fewer than half");
        add(&mut strings, 1);
        strings.collect(&machine);
        assert_eq!(alive(&strings, &second), 0);
        assert_eq!(strings.strings.len(), ROOM_ADDED);
    }

    // spec FTEVM-20.2: when half the numbers still have a string the room doubles
    #[test]
    fn room_doubles_when_the_program_keeps_half() {
        for (kept, room) in [(HALF - 1, ROOM_ADDED), (HALF, 2 * ROOM_ADDED)] {
            let mut machine = machine();
            let mut strings = TempStrings::default();
            let values = add(&mut strings, HALF + 1);
            keep(&mut machine, &values[..kept]);
            strings.collect(&machine);
            assert_eq!(alive(&strings, &values), kept);
            assert_eq!(strings.strings.len(), room, "{kept}");
        }
    }
}
