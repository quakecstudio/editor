// SPDX-License-Identifier: GPL-3.0-or-later

//! What the bridge's `inspect` reads (BRIDGE-4.9, BRIDGE-5): an edict's fields and the globals,
//! each a typed QuakeC value, between two server frames.

use qc_edict::EdictNumber;
use qc_progs::{Def, Progs};
use qc_types::{EntityRef, Number, Slot, ValueType};
use qc_vm::convert::float_to_int;
use qc_vm::{InProgram, ProgramNumber};

use super::World;
use super::state::{RawState, State, read_globals, read_state, typed_value};
use crate::debug::Location;
use crate::messages::ServerCounts;
use crate::offsets::{FieldOffset, GlobalOffset};
use crate::server::FL_ONGROUND;

/// A QuakeC value with its type (BRIDGE-5.1).
#[derive(Clone, Debug, PartialEq)]
pub enum QcValue {
    /// A float.
    Float(f32),
    /// A vector.
    Vector([f32; 3]),
    /// A string's bytes; one that names no string is empty.
    String(Vec<u8>),
    /// An edict's number; a value naming no edict is 0, the world.
    Entity(usize),
    /// A field's name; one naming no field is empty.
    Field(String),
    /// A function's name; one naming no function is empty.
    Function(String),
    /// A number of one of FTE's number types (FTEVM-19.1).
    Number(Number),
    /// Nothing.
    Void,
}

/// A field's or a global's name and value.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedValue {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: QcValue,
}

impl World {
    /// Whether edict `n` is in use: below `num_edicts` and not free (BRIDGE-4.5).
    #[must_use]
    pub fn in_use(&self, n: usize) -> bool {
        let edicts = self.machine.edicts();
        n < edicts.num_edicts() && edicts.is_free(EdictNumber::new(n)) == Some(false)
    }

    /// Whether edict `n` stands on the ground: `FL_ONGROUND` in its `flags`, which the
    /// movement sets and clears (AGPLAY-2.5).
    #[must_use]
    pub fn on_ground(&self, n: usize) -> bool {
        float_to_int(self.field(n, "flags").as_f32()) & FL_ONGROUND != 0
    }

    /// What the last server frame gave QuakeSpasm's developer statistics (VIEW-7.11).
    #[must_use]
    pub const fn server_counts(&self) -> &ServerCounts {
        &self.server.messages.counts
    }

    /// `sv.num_edicts`: every edict below it has been used on this map (EDICT-1.4).
    #[must_use]
    pub fn num_edicts(&self) -> usize {
        self.machine.edicts().num_edicts()
    }

    /// Every field of edict `n` with its value, `None` when it is not in use: each field
    /// definition after the first, but a vector's `_x`, `_y` and `_z`, as `ED_Print` lists
    /// them.
    #[must_use]
    pub fn edict_fields(&self, progs: &Progs<'_>, n: usize) -> Option<Vec<NamedValue>> {
        if !self.in_use(n) {
            return None;
        }
        Some(
            self.machine
                .field_defs(progs)
                .into_iter()
                .skip(1)
                .filter_map(|def| self.field_value(progs, n, def))
                .collect(),
        )
    }

    /// Edict `n`'s field `name`, a progs' field or a system one, `None` when the edict is not
    /// in use or the progs have no such field (AGPLAY-2.6).
    #[must_use]
    pub fn edict_field(&self, progs: &Progs<'_>, n: usize, name: &str) -> Option<QcValue> {
        if !self.in_use(n) {
            return None;
        }
        // A system field is found by its name at once, and has the same slot in the progs' own list.
        let own = || {
            let def = self.machine.find_field(progs, name.as_bytes())?;
            let (_, kind, first) = named(progs, self, def)?;
            Some((kind, first))
        };
        let system = self.defs().field_by_name(name);
        let (kind, first) = system
            .map(|var| (ValueType::from(var.etype), var.slot))
            .or_else(own)?;
        let slot = |i| self.slot_of(n, FieldOffset::new(first.saturating_add(i)));
        let slots = [slot(0), slot(1), slot(2)];
        let held = slots.get(..kind.slot_count())?;
        Some(self.value(progs, kind, held))
    }

    /// Field `def` of edict `n` with its value, `None` for a definition [`named`] skips.
    pub(super) fn field_value(&self, progs: &Progs<'_>, n: usize, def: Def) -> Option<NamedValue> {
        let (name, kind, first) = named(progs, self, def)?;
        let slots: Vec<Slot> = (0..kind.slot_count())
            .map(|i| self.slot_of(n, FieldOffset::new(first.saturating_add(i))))
            .collect();
        Some(NamedValue {
            name,
            value: self.value(progs, kind, &slots),
        })
    }

    /// Every named global with its value, but a vector's `_x`, `_y` and `_z` and the
    /// functions' and fields' own definitions, whose values are their code and offsets.
    #[must_use]
    pub fn named_globals(&self, progs: &Progs<'_>) -> Vec<NamedValue> {
        read_globals(progs, self)
    }

    /// Edict `n`'s `classname`, empty when it has none.
    #[must_use]
    pub fn classname(&self, progs: &Progs<'_>, n: usize) -> String {
        let value = self.field(n, "classname");
        String::from_utf8_lossy(&self.string_value(progs, value).unwrap_or_default()).into_owned()
    }

    /// The value `slots` hold as `kind`.
    fn value(&self, progs: &Progs<'_>, kind: ValueType, slots: &[Slot]) -> QcValue {
        typed_value(progs, self, kind, slots)
    }

    /// The files of the programs that the program has added, in order.
    pub(super) fn added_programs(&self) -> Vec<String> {
        let added = self.machine.added_programs();
        added.map(|(_, name, _)| name.to_owned()).collect()
    }

    /// The function `name` of the program, or else of one that it has added, as a function value
    /// names it. In the program alone, function 0 is found too, by the empty name it has.
    pub(super) fn function_index(&self, progs: &Progs<'_>, name: &[u8]) -> Option<i32> {
        match progs.find_function_index(name) {
            Some(index) => i32::try_from(index).ok(),
            None => self.machine.function_index(progs, name, InProgram::First),
        }
    }

    /// The location of `statement` of `function`, with the first program's `lines` (BRIDGE-3.4,
    /// WORLD-9.4).
    #[must_use]
    pub fn locate(
        &self,
        progs: &Progs<'_>,
        lines: &[i32],
        function: i32,
        statement: i32,
    ) -> Location {
        Location::of(&self.machine.stack_entry(progs, function, statement), lines)
    }

    /// The whole state, every edict below `num_edicts` included, free or not (P3-25).
    #[must_use]
    pub fn state(&self, progs: &Progs<'_>) -> State {
        read_state(progs, self)
    }
}

impl RawState for World {
    fn global(&self, slot: GlobalOffset) -> Slot {
        i32::try_from(slot.index())
            .ok()
            .and_then(|slot| self.machine.global(slot).ok())
            .unwrap_or(Slot::ZERO)
    }

    fn field(&self, edict: EdictNumber, slot: FieldOffset) -> Slot {
        self.slot_of(edict.index(), slot)
    }

    fn num_edicts(&self) -> usize {
        self.machine.edicts().num_edicts()
    }

    fn entity(&self, value: Slot) -> usize {
        self.machine
            .edicts()
            .num_for_edict(EntityRef::from(value))
            .map_or(0, EdictNumber::index)
    }

    fn string(&self, progs: &Progs<'_>, value: Slot) -> Vec<u8> {
        self.string_value(progs, value).unwrap_or_default()
    }

    fn def_name(&self, progs: &Progs<'_>, def: Def) -> Option<Vec<u8>> {
        let name = self.machine.string(progs, def.s_name)?;
        Some(name.into_owned())
    }

    fn global_defs(&self, progs: &Progs<'_>) -> Vec<Def> {
        self.machine.global_defs(progs, ProgramNumber::FIRST)
    }

    fn field_defs(&self, progs: &Progs<'_>) -> Vec<Def> {
        self.machine.field_defs(progs)
    }

    fn field_at(&self, progs: &Progs<'_>, value: Slot) -> Option<Def> {
        self.machine.field_at(progs, value.bits())
    }

    fn function_name(&self, progs: &Progs<'_>, value: Slot) -> Option<Vec<u8>> {
        self.machine.function_name(progs, value.as_i32())
    }
}

/// A definition's name, type and first slot, `None` for one with no name or a vector's
/// component.
pub(super) fn named(
    progs: &Progs<'_>,
    raw: &impl RawState,
    def: Def,
) -> Option<(String, ValueType, usize)> {
    let name = raw.def_name(progs, def).filter(|n| !n.is_empty())?;
    let components = [&b"_x"[..], b"_y", b"_z"];
    if components.iter().any(|c| name.ends_with(c)) {
        return None;
    }
    let first = usize::try_from(def.ofs).ok()?;
    Some((
        String::from_utf8_lossy(&name).into_owned(),
        def.def_type().into(),
        first,
    ))
}

#[cfg(test)]
mod tests;
