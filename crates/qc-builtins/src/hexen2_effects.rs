// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_ClearEffects
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_starteffect, PF_endeffect

//! Hexen II's client effects, `sv.Effects` (H2-7): the slots `starteffect` fills and
//! `endeffect` frees, the size of the message each sends, and their text in a level's saved
//! state (H2-15).

mod effect;
mod saved;
mod shape;

pub use saved::EffectsFileError;
pub use shape::EffectShape;

pub use effect::{EFFECT_ARGUMENTS, Effect, EffectArguments, EffectParams};

use qc_vm::convert::{double_to_float, float_to_int};

use crate::error::RuntimeError;

/// `MAX_EFFECTS`: the slots of `sv.Effects` (H2-7.1).
pub const H2_MAX_EFFECTS: usize = 256;

/// Bytes of `svc_end_effect` and the slot (H2-7.4).
pub const H2_END_EFFECT_BYTES: usize = 2;
/// One slot of `sv.Effects`: its type, 0 when free, when it expires, 0 for never, and what
/// `SV_ParseEffect` stored, `None` for a type it calls bad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    kind: u8,
    expire_time: f32,
    params: Option<EffectParams>,
}

/// A slot of `sv.Effects`, 0 to 255 (H2-7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectSlot(usize);

impl EffectSlot {
    /// The slot's place, the value `starteffect` returns.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Where `starteffect`'s message goes (H2-7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectSend {
    /// `bytes` to the reliable datagram.
    Reliable {
        /// The message's bytes.
        bytes: usize,
    },
    /// To each client near enough, on its own datagram, which `EngineState` does not keep.
    Clients,
}

/// The effect slots, `sv.Effects`, all free at a new map (`SV_ClearEffects`, H2-7.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    slots: Vec<Slot>,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            slots: vec![Slot::default(); H2_MAX_EFFECTS],
        }
    }
}

impl Effects {
    /// `starteffect(type, ...)`, `SV_ParseEffect` (H2-7.2): the first slot that is free or
    /// expired by `now` takes effect type `kind`, expiring as its kind does; the slot, and
    /// where its message goes with `sv_ce_scale` at `ce_scale` (H2-7.3).
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Hexen2EffectsFull`] with no slot free, and
    /// [`RuntimeError::Hexen2BadEffect`] for a type no kind has, after the slot took it.
    pub fn start(
        &mut self,
        kind: u8,
        arguments: &EffectArguments,
        now: f64,
        ce_scale: f32,
    ) -> Result<(EffectSlot, EffectSend), RuntimeError> {
        let index = self
            .slots
            .iter()
            .position(|slot| {
                slot.kind == 0 || (slot.expire_time != 0.0 && f64::from(slot.expire_time) <= now)
            })
            .ok_or(RuntimeError::Hexen2EffectsFull)?;
        let shape = EffectShape::of(kind);
        // expire_time is a float, so sv.time + n rounds to it.
        let expire_time = shape
            .and_then(EffectShape::life)
            .map_or(0.0, |life| double_to_float(now + life));
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = Slot {
                kind,
                expire_time,
                params: shape.map(|shape| EffectParams::parse(shape, arguments)),
            };
        }
        let shape = shape.ok_or(RuntimeError::Hexen2BadEffect { slot: index })?;
        let send = if ce_scale > 0.0 && shape.tested() {
            EffectSend::Clients
        } else {
            EffectSend::Reliable {
                bytes: shape.bytes(),
            }
        };
        Ok((EffectSlot(index), send))
    }

    /// `endeffect(e, slot)`, `PF_endeffect` (H2-7.4): frees slot `argument`, the float
    /// truncated, and says whether it held an effect, whose end is then sent.
    pub fn end(&mut self, argument: i32) -> bool {
        let slot = usize::try_from(argument)
            .ok()
            .and_then(|index| self.slots.get_mut(index));
        match slot {
            Some(slot) if slot.kind != 0 => {
                slot.kind = 0;
                true
            }
            _ => false,
        }
    }

    /// The type in `slot`, 0 when free (H2-7.1).
    #[must_use]
    pub fn kind(&self, slot: EffectSlot) -> Option<u8> {
        self.slots.get(slot.0).map(|held| held.kind)
    }

    /// The slot `starteffect` returned as `value`, `None` for a value no slot has.
    #[must_use]
    pub fn returned(&self, value: f32) -> Option<EffectSlot> {
        usize::try_from(float_to_int(value))
            .ok()
            .filter(|&index| index < self.slots.len())
            .map(EffectSlot)
    }

    /// The effect in `slot`, `None` when it is free (H2-7.1).
    #[must_use]
    pub fn effect(&self, slot: EffectSlot) -> Option<Effect> {
        self.slots
            .get(slot.0)
            .filter(|held| held.kind != 0)
            .map(|held| Effect {
                kind: held.kind,
                params: held.params,
            })
    }

    /// Every slot holding an effect, in order, as `SV_UpdateEffects` sends them (H2-13.17):
    /// one that has expired too, until a new effect takes its slot.
    pub fn held(&self) -> impl Iterator<Item = (EffectSlot, Effect)> + '_ {
        (0..self.slots.len()).filter_map(|index| {
            let slot = EffectSlot(index);
            self.effect(slot).map(|effect| (slot, effect))
        })
    }
}

#[cfg(test)]
mod tests;
