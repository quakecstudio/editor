// SPDX-License-Identifier: GPL-3.0-or-later

//! What the game has in the fields of its edicts.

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

impl<'a> Edicts<'a> {
    pub(crate) const fn of(world: &'a World, progs: &'a Progs<'a>) -> Self {
        Self { world, progs }
    }

    /// The field `name` of `edict`, `None` when it has none.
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

    /// Whether the float field `name` of `edict`, which holds whole numbers, is 0.
    pub(crate) fn is_zero(self, edict: EdictNumber, name: &str) -> bool {
        self.float(edict, name)
            .is_some_and(|value| value.abs() < 1.0)
    }

    /// The bits of the `items` of `edict`.
    pub(crate) fn items(self, edict: EdictNumber) -> u32 {
        self.float(edict, "items")
            .map_or(0, |items| float_to_int(items).cast_unsigned())
    }

    /// The bit of the weapon that `edict` has in hand.
    pub(crate) fn weapon(self, edict: EdictNumber) -> u32 {
        self.float(edict, "weapon")
            .map_or(0, |weapon| float_to_int(weapon).cast_unsigned())
    }

    /// Whether `edict` is moving now.
    pub(crate) fn is_moving(self, edict: EdictNumber) -> bool {
        self.vector(edict, "velocity")
            .is_some_and(|velocity| !velocity.is_zero())
    }

    /// Whether `edict` is moving now, or the game is to have it think.
    pub(crate) fn is_active(self, edict: EdictNumber) -> bool {
        let thinks = self.float(edict, "nextthink");
        self.is_moving(edict) || thinks.is_some_and(|due| due > 0.0)
    }

    /// The box of `edict`, as `SV_LinkEdict` made it.
    pub(crate) fn bounds(self, edict: EdictNumber) -> Option<Bounds> {
        let low = self.vector(edict, "absmin")?;
        Some(Bounds::new(low, self.vector(edict, "absmax")?))
    }
}
