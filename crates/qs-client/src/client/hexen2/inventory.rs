// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What `svc_update_inv` sends of the player's edict, `cl.v` (H2-18.10).

use super::PUZZLE_PIECES;
use crate::client::hexen2::Hexen2;
use crate::message::Reader;
use qc_vm::convert::int_to_float;
use qs_sim::protocol::hexen2::{
    InvWire, PROTOCOL_RAVEN_111, SC1_FIELDS, SC1_INV, SC2_FIELDS, SC2_OBJECTIVES,
};

/// `cl.v`, and the puzzle pieces and objectives beside it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inventory {
    /// `cl.v`'s fields `svc_update_inv` sends, by [`SC1_FIELDS`] and [`SC2_FIELDS`].
    pub(super) sc1: [f32; SC1_FIELDS.len()],
    pub(super) sc2: [f32; SC2_FIELDS.len()],
    /// `cl.puzzle_pieces`.
    pub(super) puzzle_pieces: [Vec<u8>; PUZZLE_PIECES],
    /// `cl.info_mask` and `cl.info_mask2`, the mission pack's objectives.
    pub(super) info_masks: [u32; 2],
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            sc1: [0.0; SC1_FIELDS.len()],
            sc2: [0.0; SC2_FIELDS.len()],
            puzzle_pieces: Default::default(),
            info_masks: [0; 2],
        }
    }
}

/// `"%.9s"`.
const PUZZLE_NAME: usize = 9;
/// Where each byte of an `svc_update_inv` mask goes: "`sc1 |= ((int)MSG_ReadByte())<<8;`".
const MASK_SHIFTS: [u32; 4] = [0, 8, 16, 24];

/// Reads what a player carries.
trait ReadsInventory {
    /// One `svc_update_inv` field as `wire` carries it into `value`, a puzzle piece's name kept to
    /// `"%.9s"` in `piece`.
    fn inventory_field(&mut self, wire: InvWire, value: &mut f32, piece: Option<&mut Vec<u8>>);
}

impl ReadsInventory for Reader<'_> {
    fn inventory_field(&mut self, wire: InvWire, value: &mut f32, piece: Option<&mut Vec<u8>>) {
        let r = self;
        match wire {
            InvWire::Byte | InvWire::EntityByte => *value = int_to_float(r.byte()),
            InvWire::Short => *value = int_to_float(r.short()),
            InvWire::Long => *value = int_to_float(r.long()),
            InvWire::Float => *value = r.float(),
            InvWire::Text => {
                let mut name = r.string();
                name.truncate(PUZZLE_NAME);
                if let Some(piece) = piece {
                    *piece = name;
                }
            }
        }
    }
}

impl Hexen2 {
    /// `svc_update_inv` (H2-18.10): a test byte whose bits say which bytes of the two masks
    /// follow, then each field whose bit is set, then under a protocol above 18 the objectives.
    pub(super) fn read_inventory(&mut self, r: &mut Reader<'_>) {
        let has = |mask: u32, bit: usize| {
            mask & 1_u32.wrapping_shl(u32::try_from(bit).unwrap_or(u32::MAX)) != 0
        };
        let test = u32::from(r.byte_u8());
        let mut masks = [0_u32; 2];
        let mut bit = 0_usize;
        for mask in &mut masks {
            for shift in MASK_SHIFTS {
                if has(test, bit) {
                    *mask |= u32::from(r.byte_u8()).wrapping_shl(shift);
                }
                bit = bit.saturating_add(1);
            }
        }
        let [sc1, sc2] = masks;
        for (bit, ((_, wire), value)) in SC1_FIELDS.iter().zip(&mut self.inventory.sc1).enumerate()
        {
            if has(sc1, bit) {
                r.inventory_field(*wire, value, None);
            }
        }
        let mut pieces = self.inventory.puzzle_pieces.iter_mut();
        for (bit, ((_, wire), value)) in SC2_FIELDS.iter().zip(&mut self.inventory.sc2).enumerate()
        {
            let piece = if *wire == InvWire::Text {
                pieces.next()
            } else {
                None
            };
            if has(sc2, bit) {
                r.inventory_field(*wire, value, piece);
            }
        }
        if self.protocol > PROTOCOL_RAVEN_111 {
            for (mask, info) in SC2_OBJECTIVES
                .into_iter()
                .zip(&mut self.inventory.info_masks)
            {
                if sc2 & mask != 0 {
                    *info = u32::from_le_bytes(r.long().to_le_bytes());
                }
            }
        }
        // H2-23.4: "`if ((sc1 & SC1_INV) || (sc2 & SC2_INV)) SB_InvChanged();`", whose
        // `SC2_INV` is 0.
        if sc1 & SC1_INV != 0 {
            let counts = self.bar_values().counts;
            self.bar.state.inventory_changed(&counts);
            self.send_selection();
        }
    }
}
