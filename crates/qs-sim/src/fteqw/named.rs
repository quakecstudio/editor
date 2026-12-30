// SPDX-License-Identifier: GPL-3.0-or-later

//! The fields, globals and functions that FTEQW looks for by name and a program may not have
//! (FTEBI-21.15).

use std::collections::HashMap;

use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_units::Vec3;

use crate::server::ServerCall;

/// The fields that FTEQW gives every entity, of those that it sets itself and the program does not
/// have.
#[derive(Clone, Debug, Default)]
pub(crate) struct OwnFields(HashMap<usize, Vec<(&'static str, Slot)>>);

impl OwnFields {
    fn get(&self, n: usize, name: &str) -> Slot {
        let fields = self.0.get(&n).map_or_default(Vec::as_slice);
        let found = fields.iter().find(|(field, _)| *field == name);
        found.map_or(Slot::ZERO, |(_, value)| *value)
    }

    fn set(&mut self, n: usize, name: &'static str, value: Slot) {
        let fields = self.0.entry(n).or_default();
        fields.retain(|(field, _)| *field != name);
        fields.push((name, value));
    }

    /// Entity `n` is another one from now on.
    pub(super) fn forget(&mut self, n: usize) {
        self.0.remove(&n);
    }
}

/// A slot of the program's globals, one that it names itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GlobalSlot(i32);

impl GlobalSlot {
    /// Component `part` of the vector here.
    const fn part(self, part: i32) -> i32 {
        self.0.saturating_add(part)
    }
}

impl ServerCall<'_, '_, '_> {
    /// A field of FTEQW's that a program may not have, as a float: 0 when it has none.
    pub(super) fn extra(&self, n: usize, name: &str) -> f32 {
        self.extra_slot(n, name).as_f32()
    }

    fn extra_slot(&self, n: usize, name: &str) -> Slot {
        self.progs_field(n, name)
            .unwrap_or_else(|| self.server.fteqw.fields.get(n, name))
    }

    /// The same as an int: a function, an entity's value or an int.
    pub(super) fn extra_raw(&self, n: usize, name: &str) -> i32 {
        self.extra_slot(n, name).as_i32()
    }

    /// The same as a vector.
    pub(super) fn extra_vector(&self, n: usize, name: &str) -> Vec3 {
        let Some(first) = self.field_named(name) else {
            return Vec3::ZERO;
        };
        let edicts = self.vm.machine_view().edicts();
        Vec3::from(core::array::from_fn(|part| {
            edicts
                .field(EdictNumber::new(n), first.saturating_add(part))
                .map_or(0.0, Slot::as_f32)
        }))
    }

    fn field_named(&self, name: &str) -> Option<usize> {
        let machine = self.vm.machine_view();
        let def = machine.find_field(self.vm.progs(), name.as_bytes())?;
        usize::try_from(def.ofs).ok()
    }

    /// Sets a float field of FTEQW's, which FTEQW keeps itself when the program does not have it.
    pub(super) fn set_extra(&mut self, n: usize, name: &'static str, value: f32) {
        self.set_extra_slot(n, name, Slot::from_f32(value));
    }

    /// The same for a field of any type of one slot.
    pub(super) fn set_extra_slot(&mut self, n: usize, name: &'static str, value: Slot) {
        if self.field_named(name).is_some() {
            self.set_extra_slots(n, name, [value]);
        } else {
            self.server.fteqw.fields.set(n, name, value);
        }
    }

    /// Sets a field of FTEQW's of as many slots as there are `values`, when the program has it.
    pub(super) fn set_extra_slots<const N: usize>(
        &mut self,
        n: usize,
        name: &str,
        values: [Slot; N],
    ) {
        let Some(first) = self.field_named(name) else {
            return;
        };
        let edicts = self.vm.machine().edicts_mut();
        for (part, value) in values.into_iter().enumerate() {
            // A slot past the edict's fields is not written.
            let _written = edicts.set_field(EdictNumber::new(n), first.saturating_add(part), value);
        }
    }

    fn global_slot(&self, name: &str) -> Option<GlobalSlot> {
        let def = self.vm.progs().ed_find_global(name.as_bytes())?;
        i32::try_from(def.ofs).ok().map(GlobalSlot)
    }

    /// The global that the program names `name`, when it names one so.
    pub(crate) fn named_global(&self, name: &str) -> Option<Slot> {
        let slot = self.global_slot(name)?;
        self.vm.machine_view().global(slot.part(0)).ok()
    }

    /// The same for a global of two slots.
    pub(super) fn named_global_wide(&self, name: &str) -> Option<[Slot; 2]> {
        let first = self.global_slot(name)?;
        let globals = self.vm.machine_view();
        let half = |part| globals.global(first.part(part)).ok();
        Some([half(0)?, half(1)?])
    }

    /// The same as a vector.
    pub(super) fn named_global_vector(&self, name: &str) -> Option<Vec3> {
        let first = self.global_slot(name)?;
        let part = |part| {
            let slot = self.vm.machine_view().global(first.part(part)).ok()?;
            Some(slot.as_f32())
        };
        Some(Vec3::new(part(0)?, part(1)?, part(2)?))
    }

    /// Sets the global that the program names `name`, when it names one so.
    pub(crate) fn set_named_global<const N: usize>(&mut self, name: &str, values: [Slot; N]) {
        let Some(first) = self.global_slot(name) else {
            return;
        };
        for (part, value) in (0..).zip(values) {
            // A program's own global is always in range.
            let _written = self.vm.machine().set_global(first.part(part), value);
        }
    }

    /// The function of a global that id's programs have, or the program's function of that name
    /// when it has no such global: 0 for none.
    pub(crate) fn entry_point(&self, name: &str) -> i32 {
        self.named_global(name)
            .map_or_else(|| self.function_named(name.as_bytes()), Slot::as_i32)
    }

    /// Runs the function `name` of the program with `self` as entity `n`, when it has one.
    pub(crate) fn run_named(&mut self, name: &str, n: usize) -> Result<(), RunError> {
        let function = self.entry_point(name);
        if function == 0 {
            return Ok(());
        }
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        self.run(function)
    }

    /// A setting of FTEQW's as a number, or `otherwise` when the console has none of the name or it
    /// is empty.
    pub(super) fn setting_named(&self, name: &str, otherwise: f32) -> f32 {
        if self.is_unset(name) {
            return otherwise;
        }
        let cvars = &self.server.builtins.engine().cvars;
        cvars.value(name).unwrap_or(otherwise)
    }

    /// Whether the console has nothing for a setting of FTEQW's.
    pub(super) fn is_unset(&self, name: &str) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        cvars.text(name).is_none_or(str::is_empty)
    }

    /// Whether a setting of FTEQW's is on: its number, cut to a whole one, is not 0.
    pub(super) fn is_on(&self, name: &str) -> bool {
        float_to_int(self.setting_named(name, 0.0)) != 0
    }
}
