// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_WriteClientdataToMessage

//! Hexen II's client data: the view bits against what the client was last sent, and the
//! inventory, `svc_update_inv`, on its reliable message (H2-13.14).

use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;

use super::super::{
    Message, SU_ARMOR, SU_IDEALPITCH, SU_ONGROUND, SU_PUNCH1, SU_VELOCITY1, SU_VIEWHEIGHT,
    SU_WEAPON, SU_WEAPONFRAME, SVC_CLIENTDATA,
};
use crate::ClientId;
use crate::builtins::{FL_ONGROUND, SimCall, field_slot};

/// Hexen II's `SU_IDEALROLL`, "I'll take that available bit" (H2-13.14).
const H2_SU_IDEALROLL: i32 = 1 << 8;
/// `svc_update_inv`: the inventory, on the reliable message (H2-13.14).
const H2_SVC_UPDATE_INV: i32 = 49;
/// `velocity[i]/16`: a velocity's char is sixteenths.
const VELOCITY_STEP: f32 = 16.0;

/// The view bits `send_all_v` sends: all but the ground, the water and the inventory's.
const SEND_ALL_BITS: i32 = SU_VIEWHEIGHT
    | SU_IDEALPITCH
    | H2_SU_IDEALROLL
    | SU_VELOCITY1
    | (SU_VELOCITY1 << 1)
    | (SU_VELOCITY1 << 2)
    | SU_PUNCH1
    | (SU_PUNCH1 << 1)
    | (SU_PUNCH1 << 2)
    | SU_WEAPONFRAME
    | SU_ARMOR
    | SU_WEAPON;

/// The bit `next_update` adds, each third client data (H2-13.14).
const ROTATION: [i32; 12] = [
    SU_VIEWHEIGHT,
    SU_IDEALPITCH,
    H2_SU_IDEALROLL,
    SU_VELOCITY1,
    SU_VELOCITY1 << 1,
    SU_VELOCITY1 << 2,
    SU_PUNCH1,
    SU_PUNCH1 << 1,
    SU_PUNCH1 << 2,
    SU_WEAPONFRAME,
    SU_ARMOR,
    SU_WEAPON,
];
/// `if (next_count >= 3)`: the client data between two rotations.
const ROTATION_EVERY: u8 = 3;

/// How `svc_update_inv` writes a field, and so how the field is compared with the one last
/// sent: a float by value, a string or an entity by its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    Byte,
    Short,
    Long,
    Float,
    Text,
    EntityByte,
}

/// `SC1_*`, bit by bit from bit 0 (H2-13.14).
const SC1_FIELDS: [(&str, Wire); 32] = [
    ("health", Wire::Short),
    ("level", Wire::Byte),
    ("intelligence", Wire::Byte),
    ("wisdom", Wire::Byte),
    ("strength", Wire::Byte),
    ("dexterity", Wire::Byte),
    ("weapon", Wire::Byte),
    ("bluemana", Wire::Byte),
    ("greenmana", Wire::Byte),
    ("experience", Wire::Long),
    ("cnt_torch", Wire::Byte),
    ("cnt_h_boost", Wire::Byte),
    ("cnt_sh_boost", Wire::Byte),
    ("cnt_mana_boost", Wire::Byte),
    ("cnt_teleport", Wire::Byte),
    ("cnt_tome", Wire::Byte),
    ("cnt_summon", Wire::Byte),
    ("cnt_invisibility", Wire::Byte),
    ("cnt_glyph", Wire::Byte),
    ("cnt_haste", Wire::Byte),
    ("cnt_blast", Wire::Byte),
    ("cnt_polymorph", Wire::Byte),
    ("cnt_flight", Wire::Byte),
    ("cnt_cubeofforce", Wire::Byte),
    ("cnt_invincibility", Wire::Byte),
    ("artifact_active", Wire::Float),
    ("artifact_low", Wire::Float),
    ("movetype", Wire::Byte),
    ("cameramode", Wire::EntityByte),
    ("hasted", Wire::Float),
    ("inventory", Wire::Byte),
    ("rings_active", Wire::Float),
];

/// `SC2_*` up to `SC2_FLAGS`, bit by bit from bit 0; `SC2_OBJ` and `SC2_OBJ2` follow (H2-13.14).
const SC2_FIELDS: [(&str, Wire); 22] = [
    ("rings_low", Wire::Float),
    ("armor_amulet", Wire::Byte),
    ("armor_bracer", Wire::Byte),
    ("armor_breastplate", Wire::Byte),
    ("armor_helmet", Wire::Byte),
    ("ring_flight", Wire::Byte),
    ("ring_water", Wire::Byte),
    ("ring_turning", Wire::Byte),
    ("ring_regeneration", Wire::Byte),
    ("haste_time", Wire::Float),
    ("tome_time", Wire::Float),
    ("puzzle_inv1", Wire::Text),
    ("puzzle_inv2", Wire::Text),
    ("puzzle_inv3", Wire::Text),
    ("puzzle_inv4", Wire::Text),
    ("puzzle_inv5", Wire::Text),
    ("puzzle_inv6", Wire::Text),
    ("puzzle_inv7", Wire::Text),
    ("puzzle_inv8", Wire::Text),
    ("max_health", Wire::Short),
    ("max_mana", Wire::Byte),
    ("flags", Wire::Float),
];
/// `SC2_OBJ` and `SC2_OBJ2`: the objectives' masks (H2-13.14).
const SC2_OBJECTIVES: [u32; 2] = [1 << 22, 1 << 23];

/// Where Hexen II's `svc_update_inv` goes: `host_client->message`, which is the message the
/// client data is written to when `Host_Spawn_f` writes it (H2-13.14). Quake's has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Inventory {
    /// The client data is a datagram's, and the inventory goes to the client's message.
    ClientMessage,
    /// The client data is in the client's message already, and the inventory follows it.
    InMessage,
}

/// `send_all_v`: whether the next client data sends everything (H2-13.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SendAll {
    /// `SV_ConnectClient`'s `send_all_v = true`, and a new map's.
    #[default]
    Everything,
    /// What changed from `old_v`.
    Changes,
}

/// What Hexen II's `client_t` keeps of what its client was sent: `old_v`, `send_all_v`, and
/// `info_mask` and `info_mask2` (H2-13.14).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SentView {
    old_v: Vec<Slot>,
    send_all: SendAll,
    info_masks: [u32; 2],
}

/// `SV_WriteClientdataToMessage`'s `static` `next_update` and `next_count`, which every
/// client's client data moves on (H2-13.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UpdateRotation {
    next_update: usize,
    next_count: u8,
}

impl UpdateRotation {
    /// The bit this client data adds: one each third time, in turn.
    fn advance(&mut self) -> i32 {
        self.next_count = self.next_count.saturating_add(1);
        if self.next_count < ROTATION_EVERY {
            return 0;
        }
        self.next_count = 0;
        self.next_update = self.next_update.saturating_add(1);
        if self.next_update >= ROTATION.len() {
            self.next_update = 0;
        }
        ROTATION.get(self.next_update).copied().unwrap_or(0)
    }
}

impl SentView {
    /// Field `name` as the client was last sent it, 0 before anything was.
    fn old(&self, defs: SystemDefs, name: &str) -> Slot {
        field_slot(defs, name)
            .and_then(|slot| self.old_v.get(slot))
            .copied()
            .unwrap_or(Slot::ZERO)
    }

    /// Vector field `name` as the client was last sent it.
    fn old_vector(&self, defs: SystemDefs, name: &str) -> [f32; 3] {
        let start = field_slot(defs, name);
        [0, 1, 2].map(|i| {
            start
                .and_then(|slot| self.old_v.get(slot.saturating_add(i)))
                .map_or(0.0, |value| value.as_f32())
        })
    }
}

impl SimCall<'_, '_, '_> {
    /// Hexen II's `SV_WriteClientdataToMessage` after the damage, the ideal pitch and the
    /// fixangle (H2-13.14): `svc_clientdata` with the view fields that differ from what client
    /// `id` was last sent, or all of them, the ground and a rotating one; then the inventory
    /// that differs, as `svc_update_inv` on the client's reliable message; then `old_v` takes
    /// the edict's fields.
    ///
    /// # Errors
    ///
    /// None in Hexen II, whose `SV_ModelIndex` is no error (H2-13.9).
    pub(in crate::messages) fn hexen2_clientdata(
        &mut self,
        id: ClientId,
        msg: &mut Message,
        inventory: Inventory,
    ) -> Result<(), RunError> {
        let ent = id.edict();
        let mut sent = self
            .sim
            .messages
            .clients
            .get_mut(id)
            .and_then(|slot| slot.hexen2_mut())
            .map_or_default(|client| core::mem::take(&mut client.view));
        let masks = self.sim.mock.engine().objectives.masks();
        let (mut bits, sc) = self.hexen2_changes(ent, &sent, masks);
        if sent.send_all == SendAll::Everything {
            sent.send_all = SendAll::Changes;
        }
        if self.flags(ent) & FL_ONGROUND != 0 {
            bits |= SU_ONGROUND;
        }
        bits |= self.sim.messages.hexen2.rotation.advance();
        msg.write_byte(SVC_CLIENTDATA);
        msg.write_short(bits);
        let [_, _, viewheight] = self.vector(ent, "view_ofs");
        if bits & SU_VIEWHEIGHT != 0 {
            msg.write_byte(float_to_int(viewheight));
        }
        if bits & SU_IDEALPITCH != 0 {
            msg.write_byte(float_to_int(self.float(ent, "idealpitch")));
        }
        if bits & H2_SU_IDEALROLL != 0 {
            msg.write_byte(float_to_int(self.float(ent, "idealroll")));
        }
        let punch = self.vector(ent, "punchangle");
        let velocity = self.vector(ent, "velocity");
        for (i, (p, v)) in punch.into_iter().zip(velocity).enumerate() {
            if bits & (SU_PUNCH1 << i) != 0 {
                msg.write_byte(float_to_int(p));
            }
            if bits & (SU_VELOCITY1 << i) != 0 {
                msg.write_byte(float_to_int(v / VELOCITY_STEP));
            }
        }
        if bits & SU_WEAPONFRAME != 0 {
            msg.write_byte(float_to_int(self.float(ent, "weaponframe")));
        }
        if bits & SU_ARMOR != 0 {
            msg.write_byte(float_to_int(self.float(ent, "armorvalue")));
        }
        if bits & SU_WEAPON != 0 {
            let model = self.string_text(self.entity_raw(ent, "weaponmodel"));
            let index = self.model_index(&model)?;
            msg.write_short(index);
        }
        if sc != (0, 0) && inventory == Inventory::InMessage {
            self.write_inventory(ent, sc, masks, &mut sent, msg);
        } else if sc != (0, 0) {
            let mut message = self
                .sim
                .messages
                .clients
                .get_mut(id)
                .map_or_default(|slot| core::mem::take(&mut slot.message));
            self.write_inventory(ent, sc, masks, &mut sent, &mut message);
            if let Some(slot) = self.sim.messages.clients.get_mut(id) {
                slot.message = message;
            }
        }
        sent.old_v = self
            .context
            .machine_view()
            .edicts()
            .fields(EdictNumber::new(ent))
            .map_or_default(<[Slot]>::to_vec);
        if let Some(client) = self
            .sim
            .messages
            .clients
            .get_mut(id)
            .and_then(|slot| slot.hexen2_mut())
        {
            client.view = sent;
        }
        Ok(())
    }

    /// The view bits and the inventory's `sc1` and `sc2` for edict `ent` against what `sent`
    /// holds: everything with `send_all_v`, else what differs (H2-13.14).
    #[expect(
        clippy::float_cmp,
        reason = "spec H2-13.14: a field is sent when it differs from old_v's exactly"
    )]
    fn hexen2_changes(&self, ent: usize, sent: &SentView, masks: [u32; 2]) -> (i32, (u32, u32)) {
        if sent.send_all == SendAll::Everything {
            return (SEND_ALL_BITS, (u32::MAX, u32::MAX));
        }
        let defs = self.context.machine_view().edicts().layout().system_defs();
        let differs = |name: &str, wire: Wire| match wire {
            Wire::Text | Wire::EntityByte => {
                self.entity_raw(ent, name) != sent.old(defs, name).as_i32()
            }
            Wire::Byte | Wire::Short | Wire::Long | Wire::Float => {
                self.float(ent, name) != sent.old(defs, name).as_f32()
            }
        };
        let mut bits = 0;
        let [_, _, viewheight] = self.vector(ent, "view_ofs");
        let [_, _, old_viewheight] = sent.old_vector(defs, "view_ofs");
        if viewheight != old_viewheight {
            bits |= SU_VIEWHEIGHT;
        }
        if differs("idealpitch", Wire::Float) {
            bits |= SU_IDEALPITCH;
        }
        if differs("idealroll", Wire::Float) {
            bits |= H2_SU_IDEALROLL;
        }
        let punch = self.vector(ent, "punchangle");
        let velocity = self.vector(ent, "velocity");
        let old_punch = sent.old_vector(defs, "punchangle");
        let old_velocity = sent.old_vector(defs, "velocity");
        for (i, ((p, old_p), (v, old_v))) in punch
            .into_iter()
            .zip(old_punch)
            .zip(velocity.into_iter().zip(old_velocity))
            .enumerate()
        {
            if p != old_p {
                bits |= SU_PUNCH1 << i;
            }
            if v != old_v {
                bits |= SU_VELOCITY1 << i;
            }
        }
        if differs("weaponframe", Wire::Float) {
            bits |= SU_WEAPONFRAME;
        }
        if differs("armorvalue", Wire::Float) {
            bits |= SU_ARMOR;
        }
        if differs("weaponmodel", Wire::Text) {
            bits |= SU_WEAPON;
        }
        let mask_of = |fields: &[(&str, Wire)]| {
            fields
                .iter()
                .zip(0_u32..)
                .filter(|&(&(name, wire), _)| differs(name, wire))
                .fold(0_u32, |mask, (_, bit)| mask | 1_u32.wrapping_shl(bit))
        };
        let sc1 = mask_of(&SC1_FIELDS);
        let mut sc2 = mask_of(&SC2_FIELDS);
        // `if (sv_protocol > PROTOCOL_RAVEN_111)`, which Hexen II's 19 always is.
        for ((mask, kept), bit) in masks.iter().zip(sent.info_masks).zip(SC2_OBJECTIVES) {
            if *mask != kept {
                sc2 |= bit;
            }
        }
        (bits, (sc1, sc2))
    }

    /// `svc_update_inv` (H2-13.14): which of the eight bytes of `sc1` and `sc2` follow, those
    /// bytes, then each field whose bit is set, and the objectives' masks, which `sent` keeps.
    fn write_inventory(
        &self,
        ent: usize,
        (sc1, sc2): (u32, u32),
        masks: [u32; 2],
        sent: &mut SentView,
        msg: &mut Message,
    ) {
        msg.write_byte(H2_SVC_UPDATE_INV);
        let bytes: Vec<u8> = sc1
            .to_le_bytes()
            .into_iter()
            .chain(sc2.to_le_bytes())
            .collect();
        let test = bytes
            .iter()
            .zip(0_u32..)
            .filter(|&(&b, _)| b != 0)
            .fold(0, |test, (_, i)| test | 1_i32.wrapping_shl(i));
        msg.write_byte(test);
        for b in bytes.into_iter().filter(|&b| b != 0) {
            msg.write_byte(i32::from(b));
        }
        let fields = SC1_FIELDS
            .iter()
            .zip(0_u32..)
            .map(|(field, bit)| (sc1, field, bit))
            .chain(
                SC2_FIELDS
                    .iter()
                    .zip(0_u32..)
                    .map(|(field, bit)| (sc2, field, bit)),
            );
        for (set, &(name, wire), bit) in fields {
            if set & 1_u32.wrapping_shl(bit) == 0 {
                continue;
            }
            let value = self.float(ent, name);
            match wire {
                Wire::Byte => msg.write_byte(float_to_int(value)),
                Wire::Short => msg.write_short(float_to_int(value)),
                Wire::Long => msg.write_long(float_to_int(value)),
                Wire::Float => msg.write_float(value),
                Wire::Text => msg.write_string(&self.string_text(self.entity_raw(ent, name))),
                Wire::EntityByte => msg.write_byte(self.entity_raw(ent, name)),
            }
        }
        for ((mask, kept), bit) in masks.iter().zip(&mut sent.info_masks).zip(SC2_OBJECTIVES) {
            if sc2 & bit != 0 {
                msg.write_long(i32::from_le_bytes(mask.to_le_bytes()));
                *kept = *mask;
            }
        }
    }
}
