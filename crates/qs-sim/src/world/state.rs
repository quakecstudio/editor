// SPDX-License-Identifier: GPL-3.0-or-later

//! A server's whole state as typed values, read the same way from this world and from any other
//! source of id's raw slots, such as the engine oracle's trace (P3-25): every named global and
//! every field of every edict below `num_edicts`, each by its definition's type (DIFF-16.2).

use crate::offsets::{FieldOffset, GlobalOffset};
use qc_edict::EdictNumber;
use qc_progs::{Def, Progs};
use qc_types::PROGS_VECTOR_SLOTS;
use qc_types::{Etype, Number, Slot, ValueType};

use super::inspect::{NamedValue, QcValue, named};

/// What a state is read from: id's raw global and field slots, and the two readings that depend
/// on where they live, an entity value's edict and a string value's text.
pub trait RawState {
    /// Global slot `slot`'s bits.
    fn global(&self, slot: GlobalOffset) -> Slot;
    /// Field slot `slot` of edict `edict`.
    fn field(&self, edict: EdictNumber, slot: FieldOffset) -> Slot;
    /// The edicts below `sv.num_edicts`.
    fn num_edicts(&self) -> usize;
    /// The edict an entity value names, 0 (the world) when it names none.
    fn entity(&self, value: Slot) -> usize;
    /// A string value's text, empty when it names none.
    fn string(&self, progs: &Progs<'_>, value: Slot) -> Vec<u8>;
    /// The name of a definition; `None` when it has none.
    fn def_name(&self, progs: &Progs<'_>, def: Def) -> Option<Vec<u8>> {
        progs.string(def.s_name).map(<[u8]>::to_vec)
    }
    /// The definition of every global of the program.
    fn global_defs(&self, progs: &Progs<'_>) -> Vec<Def> {
        progs.global_defs().iter().collect()
    }
    /// The definition of every field that an edict has.
    fn field_defs(&self, progs: &Progs<'_>) -> Vec<Def> {
        progs.field_defs().iter().collect()
    }
    /// The definition of the field that a field value names.
    fn field_at(&self, progs: &Progs<'_>, value: Slot) -> Option<Def> {
        progs.ed_field_at_ofs(value.bits())
    }
    /// The name of the function that a function value names, `None` when it names none.
    fn function_name(&self, progs: &Progs<'_>, value: Slot) -> Option<Vec<u8>> {
        let index = usize::try_from(value.as_i32()).ok()?;
        let function = progs.functions().get(index)?;
        progs.string(function.s_name).map(<[u8]>::to_vec)
    }
}

/// A server's state: its named globals and each edict's fields, in definition order.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Every named global, but a vector's components and the functions' and fields' own
    /// definitions.
    pub globals: Vec<NamedValue>,
    /// For each edict below `num_edicts`, every named field, but a vector's components.
    pub edicts: Vec<Vec<NamedValue>>,
}

/// The state `raw` holds, read through `progs`' definitions.
#[must_use]
pub fn read_state(progs: &Progs<'_>, raw: &impl RawState) -> State {
    let globals = read_globals(progs, raw);
    let edicts = (0..raw.num_edicts())
        .map(|n| read_fields(progs, raw, n))
        .collect();
    State { globals, edicts }
}

/// Every named global `raw` holds, as [`State::globals`] lists them.
pub(super) fn read_globals(progs: &Progs<'_>, raw: &impl RawState) -> Vec<NamedValue> {
    raw.global_defs(progs)
        .into_iter()
        .filter_map(|def| {
            let (name, kind, first) = named(progs, raw, def)?;
            if matches!(kind, ValueType::Id(Etype::Function | Etype::Field)) {
                return None;
            }
            let slots: Vec<Slot> = (0..kind.slot_count())
                .map(|i| raw.global(GlobalOffset::new(first.saturating_add(i))))
                .collect();
            Some(NamedValue {
                name,
                value: typed_value(progs, raw, kind, &slots),
            })
        })
        .collect()
}

/// Every named field of edict `n` in `raw`, as [`State::edicts`] lists them.
fn read_fields(progs: &Progs<'_>, raw: &impl RawState, n: usize) -> Vec<NamedValue> {
    raw.field_defs(progs)
        .into_iter()
        .skip(1)
        .filter_map(|def| {
            let (name, kind, first) = named(progs, raw, def)?;
            let slots: Vec<Slot> = (0..kind.slot_count())
                .map(|i| {
                    raw.field(
                        EdictNumber::new(n),
                        FieldOffset::new(first.saturating_add(i)),
                    )
                })
                .collect();
            Some(NamedValue {
                name,
                value: typed_value(progs, raw, kind, &slots),
            })
        })
        .collect()
}

/// The value `slots` hold as `kind`, read through `raw` for entities and strings.
pub(super) fn typed_value(
    progs: &Progs<'_>,
    raw: &impl RawState,
    kind: ValueType,
    slots: &[Slot],
) -> QcValue {
    let first = slots.first().copied().unwrap_or(Slot::ZERO);
    let text = |name: Option<Vec<u8>>| {
        name.map_or_default(|name| String::from_utf8_lossy(&name).into_owned())
    };
    let etype = match kind {
        ValueType::Id(etype) => etype,
        ValueType::Number(kind) => return QcValue::Number(Number::from_slots(kind, slots)),
        ValueType::Other(_) => return QcValue::Float(first.as_f32()),
    };
    match etype {
        Etype::Float => QcValue::Float(first.as_f32()),
        Etype::Vector => {
            let mut vector = [0.0; PROGS_VECTOR_SLOTS];
            for (out, slot) in vector.iter_mut().zip(slots) {
                *out = slot.as_f32();
            }
            QcValue::Vector(vector)
        }
        Etype::String => QcValue::String(raw.string(progs, first)),
        Etype::Entity => QcValue::Entity(raw.entity(first)),
        Etype::Field => {
            let def = raw.field_at(progs, first);
            QcValue::Field(text(def.and_then(|def| raw.def_name(progs, def))))
        }
        Etype::Function => QcValue::Function(text(raw.function_name(progs, first))),
        Etype::Void | Etype::Pointer => QcValue::Void,
    }
}

#[cfg(test)]
mod tests;
