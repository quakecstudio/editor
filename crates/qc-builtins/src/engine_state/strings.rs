// SPDX-License-Identifier: GPL-3.0-or-later

//! The texts that the engine makes, such as the one that `ftos` gives, and the number that names each.

use qc_progs::GameProfile;
use qc_vm::{Machine, StringValue};

use super::temp_strings::TempStrings;
use crate::userinfo::ClientSlot;

/// Hexen II's `STRINGTEMP_BUFFERS`, the ring of buffers `ftos` and `vtos` write (H2-4.5).
pub(super) const H2_STRINGTEMP_BUFFERS: usize = 16;

/// The strings the engine made, by their value (EDICT-13.1, EDICT-13.3).
///
/// An engine-made string is a value that cannot be a string-table offset; this uses the
/// negative values -1, -2, ... in the order the strings are made, and the differential
/// comparison compares their text, not their numbers (EDICT-13.3, DIFF-9.4). `ftos` and `vtos`
/// share one buffer value, so each call overwrites the previous text (BUILTIN-7.4).
///
/// For a program run with FTE's opcodes each text that a builtin gives is a string of its own
/// ([`TempStrings`], FTEVM-20). The values are those of FTE's temporary and static
/// strings, which a pointer opcode tells apart ([`EngineStrings::new`], FTEVM-5.1).
///
/// It also notes when the buffer's text changes, so the differential host can write a string
/// record for it (TRACE-4.10, DIFF-3.9), as the oracle's `qs_engine_string_touched` marks the
/// buffer for its next change-carrying record ([`EngineStrings::take_temp_change`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineStrings {
    /// What the program the strings are for is run as, which decides their values.
    profile: GameProfile,
    /// The `ftos`/`vtos` buffer value, once allocated (BUILTIN-7.4).
    temp_value: Option<i32>,
    /// Every engine string's text and whether it may be or was freed, in the order made: the
    /// string -1 first, so a value finds its entry without a search. The temp buffer's text is
    /// updated in place.
    entries: Vec<(Zone, Vec<u8>)>,
    /// The temporary strings of a program run with FTE's opcodes.
    temporaries: TempStrings,
    /// Whether the buffer was allocated or given a different text since the last
    /// `take_temp_change` (DIFF-3.9).
    temp_changed: bool,
    /// The other fixed buffers the engine returns strings from, each value once allocated.
    statics: Vec<(StaticBuffer, i32)>,
    /// QuakeWorld's `pr_strtbl` from its entry 1 up to `num_prstr`: the buffer each
    /// `PR_SetString` gave an index (QW-4.2).
    pr_strtbl: Vec<SetString>,
    /// Hexen II's `pr_string_tempindex`, a byte, the ring buffer last written (H2-4.5).
    temp_ring: u8,
}

/// A buffer of id's code QuakeWorld's `PR_SetString` gives an engine string index (QW-4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetString {
    /// `ftos` and `vtos`'s `pr_string_temp`.
    Temp,
    /// One of the buffers [`StaticBuffer`] names.
    Static(StaticBuffer),
    /// `sv.name`, which `mapname` points to.
    MapName,
    /// `sv.worldmodel->name`, the world's `model`.
    WorldModel,
}

/// A fixed buffer of id's code whose text a builtin returns as a string, so a string held
/// from it changes when the buffer does (QW-4.2, QW-9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticBuffer {
    /// One of `Info_ValueForKey`'s four `value` buffers.
    InfoValue(usize),
    /// `PF_infokey`'s own `static char ov[256]`.
    InfoKeyOther,
    /// The constant `""` a missing key returns.
    Empty,
    /// QuakeWorld's `client_t` `name` of a client slot, which the slot's edict's `netname`
    /// points to, `ent->v.netname = PR_SetString(host_client->name);` (QW-4.2).
    ClientName(ClientSlot),
    /// FTE's `client_t` `team` of a client slot, which the field that `teamfield` names points to
    /// (FTEBI-39.6).
    ClientTeam(ClientSlot),
    /// One of Hexen II's [`H2_STRINGTEMP_BUFFERS`] `pr_string_temp` buffers, by its place in
    /// the ring (H2-4.5).
    TempRing(usize),
}

/// Whether `strunzone` may free an engine string (BUILTIN-18.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    /// The engine's own: never freed.
    Kept,
    /// `strzone` made it and `strunzone` has not freed it.
    Zoned,
    /// `strunzone` freed it, so it is no string any more: how many it had freed before, so two
    /// engines that freed the same strings in another order are not equal (DIFF-12.3).
    Freed(usize),
}

impl EngineStrings {
    /// The strings of the engine that runs a program as `profile`: none yet.
    #[must_use]
    pub fn new(profile: GameProfile) -> Self {
        Self {
            profile,
            ..Self::default()
        }
    }

    /// QuakeWorld's `PR_SetString (s)` of the buffer `set` (QW-4.2): its index found again,
    /// `for (i = 0; i <= num_prstr; i++) if (pr_strtbl[i] == s) break; if (i < num_prstr)
    /// return -i;`, which misses the newest entry, else the next entry given to it.
    pub fn pr_set_string(&mut self, set: SetString) {
        let found = self.pr_strtbl.iter().position(|entry| *entry == set);
        // Entry `n` is `pr_strtbl[n + 1]`; `pr_strtbl[0]` is never set.
        let reused = found.is_some_and(|n| n.saturating_add(1) < self.pr_strtbl.len());
        if !reused {
            self.pr_strtbl.push(set);
        }
    }

    /// `num_prstr`, the entries QuakeWorld's `PR_SetString` has given since the progs loaded
    /// (QW-4.2), which `status` prints (QW-23.6).
    #[must_use]
    pub fn num_prstr(&self) -> usize {
        self.pr_strtbl.len()
    }

    /// Sets the one `ftos`/`vtos` temporary buffer to `text` and returns its value (BUILTIN-7.4).
    ///
    /// The first call allocates the value -1; later calls overwrite its text and return the
    /// same value, so an earlier result's text changes (BUILTIN-7.4).
    ///
    /// Under FTE's opcodes each call gives a new string (FTEVM-20.1).
    pub fn set_temp(&mut self, text: Vec<u8>) -> i32 {
        if self.profile.runs_fte_vm() {
            return self.temporaries.add(text);
        }
        let value = match self.temp_value {
            Some(value) => value,
            None => {
                let value = self.next_value();
                self.temp_value = Some(value);
                self.entries.push((Zone::Kept, Vec::new()));
                self.temp_changed = true;
                value
            }
        };
        if let Some(entry) = self.entry_mut(value)
            && entry.1 != text
        {
            entry.1 = text;
            self.temp_changed = true;
        }
        self.pr_set_string(SetString::Temp);
        value
    }

    /// Sets the fixed buffer `buffer` to `text` and returns its value: allocated the first time,
    /// its text overwritten after, so a string taken from it earlier changes too (QW-9.6).
    pub fn set_static(&mut self, buffer: StaticBuffer, text: Vec<u8>) -> i32 {
        let value = match self.static_value(buffer) {
            Some(value) => value,
            None => {
                let value = self.next_value();
                self.entries.push((Zone::Kept, Vec::new()));
                self.statics.push((buffer, value));
                value
            }
        };
        if let Some(entry) = self.entry_mut(value) {
            entry.1 = text;
        }
        value
    }

    /// `text` as a string that a builtin returns from the fixed buffer `buffer` of the game's own
    /// engine. FTE returns a new string from the same builtin (FTEVM-20.1).
    pub fn set_returned(&mut self, buffer: StaticBuffer, text: Vec<u8>) -> i32 {
        if self.profile.runs_fte_vm() {
            return self.temporaries.add(text);
        }
        self.set_static(buffer, text)
    }

    /// Writes `text` to the next of Hexen II's [`H2_STRINGTEMP_BUFFERS`] buffers and returns
    /// its value, `PR_GetTempString`'s `pr_string_temp[(STRINGTEMP_BUFFERS-1) &
    /// ++pr_string_tempindex]` (H2-4.5): buffer 1 first, the byte index wrapping, so the
    /// sixteenth call after one overwrites its text.
    pub fn set_temp_ring(&mut self, text: Vec<u8>) -> i32 {
        self.temp_ring = self.temp_ring.wrapping_add(1);
        let mask = H2_STRINGTEMP_BUFFERS.saturating_sub(1);
        self.set_returned(
            StaticBuffer::TempRing(usize::from(self.temp_ring) & mask),
            text,
        )
    }

    /// The value of the fixed buffer `buffer`, when a builtin has returned a string from it.
    #[must_use]
    pub fn static_value(&self, buffer: StaticBuffer) -> Option<i32> {
        self.statics
            .iter()
            .find(|(named, _)| *named == buffer)
            .map(|&(_, value)| value)
    }

    /// Makes a new engine string holding `text`, with a fresh value (EDICT-13.1).
    ///
    /// Used for `mapname`, `netname` and the world's `model`; its value never changes.
    pub fn make(&mut self, text: Vec<u8>) -> i32 {
        let value = self.next_value();
        self.entries.push((Zone::Kept, text));
        value
    }

    /// Makes a new string holding `text` of a map's or a tool's, id's `ED_NewString`. FTE gives
    /// one a temporary string, which a pointer reads and writes (FTEVM-5.3).
    pub fn make_entity_text(&mut self, text: Vec<u8>) -> i32 {
        if self.profile.runs_fte_vm() {
            return self.temporaries.add(text);
        }
        self.make(text)
    }

    /// Makes a new engine string holding `text` that [`Self::unzone`] may free, `strzone`'s
    /// (BUILTIN-18.9).
    pub fn zone(&mut self, text: Vec<u8>) -> i32 {
        if self.profile.runs_fte_vm() {
            return self.temporaries.add(text);
        }
        let value = self.next_value();
        self.entries.push((Zone::Zoned, text));
        value
    }

    /// Frees the string `value` when [`Self::zone`] made it and it is not freed yet; returns
    /// whether it did (BUILTIN-18.9).
    pub fn unzone(&mut self, value: i32) -> bool {
        let freed = self
            .entries
            .iter()
            .filter(|(zone, _)| matches!(zone, Zone::Freed(_)))
            .count();
        match self.entry_mut(value) {
            Some(entry) if entry.0 == Zone::Zoned => {
                entry.0 = Zone::Freed(freed);
                true
            }
            Some(_) | None => false,
        }
    }

    /// The temp buffer's value and text when it was allocated or given a different text since
    /// the last call, else `None`; the note is then cleared (DIFF-3.9).
    pub fn take_temp_change(&mut self) -> Option<(i32, Vec<u8>)> {
        if !core::mem::take(&mut self.temp_changed) {
            return None;
        }
        let value = self.temp_value?;
        Some((value, self.text(value)?.to_vec()))
    }

    /// The text of the engine string `value`, which ends at its first zero as C's do, or `None`
    /// when no engine string has it.
    #[must_use]
    pub fn text(&self, value: i32) -> Option<&[u8]> {
        if self.is_temporary(value) {
            return self.temporaries.text(value);
        }
        let (zone, text) = self.entries.get(self.index(value)?)?;
        match zone {
            Zone::Freed(_) => None,
            Zone::Kept | Zone::Zoned => text.split(|byte| *byte == 0).next(),
        }
    }

    /// The bytes of the temporary string `value` and the zeros after them, for a pointer of FTE's
    /// to read, write and lengthen (FTEVM-11.3, FTEVM-12.4); `None` for any other string.
    pub fn buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        if self.is_temporary(value) {
            self.temporaries.buffer(value)
        } else {
            None
        }
    }

    /// Frees the temporary strings of FTE's that `machine`'s program no longer names
    /// (FTEVM-20.2).
    pub fn collect(&mut self, machine: &Machine) {
        self.temporaries.collect(machine);
    }

    /// Whether `value` is one of the values of FTE's temporary strings.
    fn is_temporary(&self, value: i32) -> bool {
        self.profile.runs_fte_vm() && StringValue::of(value) == StringValue::Temporary
    }

    /// Where the entry of the engine string `value` is: -1's first (EDICT-13.3), or number 0's
    /// under FTE's opcodes, whose temporary strings are kept apart.
    fn index(&self, value: i32) -> Option<usize> {
        if self.profile.runs_fte_vm() {
            match StringValue::of(value) {
                StringValue::Static => usize::try_from(StringValue::number(value)?).ok(),
                StringValue::Address | StringValue::Temporary => None,
            }
        } else {
            usize::try_from(value.checked_neg()?.checked_sub(1)?).ok()
        }
    }

    /// The entry of the engine string `value`, freed or not.
    fn entry_mut(&mut self, value: i32) -> Option<&mut (Zone, Vec<u8>)> {
        let index = self.index(value)?;
        self.entries.get_mut(index)
    }

    /// The next free engine-string value: -1, then -2, and so on (EDICT-13.3), or the next
    /// number of a string the engine keeps under FTE's opcodes (FTEVM-5.1).
    fn next_value(&self) -> i32 {
        if self.profile.runs_fte_vm() {
            return StringValue::Static
                .value(u32::try_from(self.entries.len()).unwrap_or(u32::MAX));
        }
        let next = self
            .entries
            .len()
            .checked_add(1)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(1);
        next.checked_neg().unwrap_or(i32::MIN)
    }
}
