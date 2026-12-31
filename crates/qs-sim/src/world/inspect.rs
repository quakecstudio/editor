// SPDX-License-Identifier: GPL-3.0-or-later

//! What the bridge's `inspect` reads (BRIDGE-4.9, BRIDGE-5): an edict's fields and the globals,
//! each a typed QuakeC value, between two server frames.

use qc_edict::EdictNumber;
use qc_progs::{Def, Progs};
use qc_types::{EntityRef, Number, Slot, ValueType};
use qc_vm::convert::float_to_int;

use super::World;
use super::state::{RawState, State, read_globals, read_state, typed_value};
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
            progs
                .field_defs()
                .iter()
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
            let mut defs = progs.field_defs().iter().skip(1);
            let def = defs.find(|def| progs.string(def.s_name) == Some(name.as_bytes()))?;
            let (_, kind, first) = named(progs, def)?;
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
        let (name, kind, first) = named(progs, def)?;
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
}

/// A definition's name, type and first slot, `None` for one with no name or a vector's
/// component.
pub(super) fn named(progs: &Progs<'_>, def: Def) -> Option<(String, ValueType, usize)> {
    let name = progs.string(def.s_name).filter(|n| !n.is_empty())?;
    let components = [&b"_x"[..], b"_y", b"_z"];
    if components.iter().any(|c| name.ends_with(c)) {
        return None;
    }
    let first = usize::try_from(def.ofs).ok()?;
    Some((
        String::from_utf8_lossy(name).into_owned(),
        def.def_type().into(),
        first,
    ))
}

#[cfg(test)]
mod tests;
