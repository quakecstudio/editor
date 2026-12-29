// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the fields of the game's edicts.
//!
//! Implements NAV-4.23.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qc_vm::convert::float_to_int;
use qs_sim::{EdictNumber, QcValue, World};
use qs_units::{Bounds, Vec3};

/// The edicts of a game, to read their fields.
#[derive(Clone, Copy)]
pub(crate) struct Edicts<'a> {
    world: &'a World,
    progs: &'a Progs<'a>,
}

/// What the things of a game can set off (NAV-4.23).
#[derive(Clone, Debug, Default)]
pub(crate) struct Triggerable {
    /// The names that the things have as their `target`.
    names: BTreeSet<Vec<u8>>,
    /// The edicts that another has as its `owner` or its `enemy`, as the field round a door has the
    /// door.
    linked: BTreeSet<usize>,
}

impl<'a> Edicts<'a> {
    pub(crate) const fn of(world: &'a World, progs: &'a Progs<'a>) -> Self {
        Self { world, progs }
    }

    /// The field `name` of `edict`, `None` when the game has no such field.
    pub(crate) fn field(self, edict: EdictNumber, name: &str) -> Option<QcValue> {
        self.world.edict_field(self.progs, edict.index(), name)
    }

    /// The vector field `name` of `edict`.
    pub(crate) fn vector(self, edict: EdictNumber, name: &str) -> Option<Vec3> {
        match self.field(edict, name) {
            Some(QcValue::Vector(value)) => Some(Vec3::from_array(value)),
            Some(_) | None => None,
        }
    }

    /// The float field `name` of `edict`.
    pub(crate) fn float(self, edict: EdictNumber, name: &str) -> Option<f32> {
        match self.field(edict, name) {
            Some(QcValue::Float(value)) => Some(value),
            Some(_) | None => None,
        }
    }

    /// Whether the float field `name` of `edict` is 0. The field holds whole numbers.
    pub(crate) fn is_zero(self, edict: EdictNumber, name: &str) -> bool {
        self.float(edict, name)
            .is_some_and(|value| value.abs() < 1.0)
    }

    /// The bits of the field `items` of `edict`.
    pub(crate) fn items(self, edict: EdictNumber) -> u32 {
        self.float(edict, "items")
            .map_or(0, |items| float_to_int(items).cast_unsigned())
    }

    /// Whether `edict` is moving now.
    pub(crate) fn is_moving(self, edict: EdictNumber) -> bool {
        self.vector(edict, "velocity")
            .is_some_and(|velocity| !velocity.is_zero())
    }

    /// The way that the moving `edict` still has to go. `SUB_CalcMove` of `subs.qc` has a thing stop
    /// at its `nextthink`.
    pub(crate) fn remaining_way(self, edict: EdictNumber) -> Option<Vec3> {
        let velocity = self.vector(edict, "velocity")?;
        let left = self.float(edict, "nextthink")? - self.float(edict, "ltime")?;
        (left > 0.0).then(|| velocity * left)
    }

    /// Whether `edict` moves now, or the game will call its `think` later.
    pub(crate) fn is_active(self, edict: EdictNumber) -> bool {
        let thinks = self.float(edict, "nextthink");
        self.is_moving(edict) || thinks.is_some_and(|due| due > 0.0)
    }

    /// The box of `edict`, as `SV_LinkEdict` set it.
    pub(crate) fn bounds(self, edict: EdictNumber) -> Option<Bounds> {
        let low = self.vector(edict, "absmin")?;
        Some(Bounds::new(low, self.vector(edict, "absmax")?))
    }

    /// What all the things that are in the game now can set off (NAV-4.23).
    pub(crate) fn triggerable(self) -> Triggerable {
        let mut found = Triggerable::default();
        for edict in (0..self.world.num_edicts()).map(EdictNumber::new) {
            found.names.extend(self.name(edict, "target"));
            let linked = ["owner", "enemy"].map(|field| self.linked(edict, field));
            let others = linked.into_iter().flatten();
            found
                .linked
                .extend(others.filter(|&other| other != edict.index()));
        }
        found
    }

    /// Whether `edict` rests for good, because nothing is left that could set it off (NAV-4.23).
    /// `triggerable` is what the things in the game can set off.
    pub(crate) fn is_spent(self, edict: EdictNumber, triggerable: &Triggerable) -> bool {
        let is_its_own = self
            .linked(edict, "owner")
            .is_none_or(|owner| owner == edict.index());
        let name = self.name(edict, "targetname");
        name.is_some_and(|name| !triggerable.names.contains(&name))
            && is_its_own
            && !triggerable.linked.contains(&edict.index())
            && !self.is_active(edict)
            && self.is_zero(edict, "health")
            && self.is_zero(edict, "items")
    }

    /// The string field `name` of `edict`, `None` when it is empty.
    pub(crate) fn name(self, edict: EdictNumber, name: &str) -> Option<Vec<u8>> {
        match self.field(edict, name) {
            Some(QcValue::String(value)) if !value.is_empty() => Some(value),
            Some(_) | None => None,
        }
    }

    /// The edict in the field `name` of `edict`, `None` when that is the world.
    fn linked(self, edict: EdictNumber, name: &str) -> Option<usize> {
        match self.field(edict, name) {
            Some(QcValue::Entity(other)) if other != 0 => Some(other),
            Some(_) | None => None,
        }
    }
}
