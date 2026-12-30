// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_WriteEntitiesToClient, SV_WriteClientdataToMessage, SV_SendClientDatagram
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_user.c, SV_SetIdealPitch
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_WriteEntitiesToClient

//! What a client is sent each frame (NET-3, NET-4): the time, its player's health, ammunition and
//! view, and every entity it might see, each as its difference from its baseline.

use qc_builtins::EngineProfile;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::{
    DEFAULT_VIEWHEIGHT, GameKind, ITEM_BITS, Inventory, LERP_FINISH_STEPS, LONG_ENTITY, Message,
    NET_MAX_FORWARD, NET_PACKET_SLACK, ORIGIN_TOLERANCE, Overflow, PacketSize, SERVERFLAGS_SHIFT,
    ThinkInterval,
};
use crate::POINT;
use crate::clients::{ClientId, Lifecycle};
use crate::collision::MoveKind;
use crate::physics::MoveType;
use crate::protocol::{
    EntAlpha, EntScale, FOURTH_BYTE, FOURTH_SHIFT, HIGH_BYTE, HIGH_SHIFT, SU_AMMO2, SU_ARMOR,
    SU_ARMOR2, SU_CELLS2, SU_EXTEND1, SU_EXTEND2, SU_IDEALPITCH, SU_INWATER, SU_ITEMS, SU_NAILS2,
    SU_ONGROUND, SU_PUNCH1, SU_ROCKETS2, SU_SHELLS2, SU_VELOCITY1, SU_VIEWHEIGHT, SU_WEAPON,
    SU_WEAPON2, SU_WEAPONALPHA, SU_WEAPONFRAME, SU_WEAPONFRAME2, SVC_CLIENTDATA, SVC_DAMAGE,
    SVC_SETANGLE, SVC_TIME, THIRD_BYTE, THIRD_SHIFT, U_ALPHA, U_ANGLE1, U_ANGLE2, U_ANGLE3,
    U_COLORMAP, U_EFFECTS, U_EXTEND1, U_EXTEND2, U_FRAME, U_FRAME2, U_LERPFINISH, U_LONGENTITY,
    U_MODEL, U_MODEL2, U_MOREBITS, U_NOLERP, U_ORIGIN1, U_SCALE, U_SIGNAL, U_SKIN, q_rint_f64,
};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;

/// A turn of 360 degrees (NET-4.2).
const FULL_TURN_DEGREES: i32 = 360;
const MORE_BITS: i32 = 256;
const SECOND_BYTE_SHIFT: i32 = 8;
/// `SV_WriteClientdataToMessage`: velocity in sixteenths, `items2` above bit 23, the
/// `serverflags` above bit 28, and the item bits a mission pack's weapon is found in
/// (NET-4.4, NET-4.5).
const VELOCITY_SCALE: f32 = 16.0;
const ITEMS2_SHIFT: i32 = 23;
/// `SV_SetIdealPitch`: the probes' spacing and first step, and how far down each looks
/// (NET-4.2).
const PROBE_SPACING: f32 = 12.0;
const PROBE_FIRST: i32 = 3;
const PROBE_DEPTH: f32 = 160.0;
/// What an entity update can take at most, QuakeSpasm's "For float coords and angles the
/// limit is 40" (NET-6.3).
const FITZ_PACKET_SLACK: usize = 40;

impl ServerCall<'_, '_, '_> {
    /// `SV_SendClientDatagram` (NET-1.5): the datagram for the client `id`, whose entities
    /// Hexen II's server prepares as its own (H2-13.10).
    pub(super) fn client_datagram(&mut self, id: ClientId) -> Result<Vec<u8>, RunError> {
        let client = id.edict();
        let profile = self.profile();
        let datagram = match profile {
            EngineProfile::Id | EngineProfile::VkQuake => self.server.messages.sizes().datagram,
            EngineProfile::Fteqw => usize::MAX,
        };
        let mut msg = self.server.messages.message(datagram, Overflow::Fatal);
        msg.write_byte(SVC_TIME);
        msg.write_float(double_to_float(self.clock()));
        self.write_clientdata(client, &mut msg, Inventory::ClientMessage)?;
        match (profile, self.game()) {
            (EngineProfile::Fteqw, _) => {
                msg.write_bytes(&self.stats_message(id)?);
                msg.write_bytes(&self.entities_message(id)?);
            }
            (EngineProfile::Id | EngineProfile::VkQuake, Game::Hexen2) => {
                self.hexen2_entities(id, &mut msg)?;
            }
            (EngineProfile::Id | EngineProfile::VkQuake, Game::Quake | Game::QuakeWorld) => {
                self.write_entities(client, &mut msg);
            }
        }
        // VIEW-7.11: QuakeSpasm's `stats:` label, where the entities end.
        let size = PacketSize {
            size: i32::try_from(msg.len()).unwrap_or(i32::MAX),
            max: i32::try_from(msg.max()).unwrap_or(i32::MAX),
        };
        self.server.messages.counts.packets.push(size);
        // FTEBI-24.7: what FTEQW's server sends this client alone.
        let own = self.take_fteqw_datagram(id);
        if msg.len().saturating_add(own.len()) < msg.max() {
            msg.write_bytes(&own);
        }
        let datagram = &self.server.messages.datagram;
        if msg.len().saturating_add(datagram.len()) < msg.max() {
            msg.write_bytes(datagram.bytes());
        }
        // H2-13.17: then Hexen II's own datagram, if there is room, which is emptied.
        if let Some(hexen2) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::Hexen2(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                })
        {
            let own = hexen2.datagram.bytes();
            if msg.len().saturating_add(own.len()) < msg.max() {
                msg.write_bytes(own);
            }
            hexen2.datagram.clear();
        }
        Ok(msg.take())
    }

    /// `SV_WriteEntitiesToClient` (NET-3.2, NET-3.3), and FitzQuake's bits under 666 and 999
    /// (NET-6.3).
    #[expect(
        clippy::too_many_lines,
        reason = "SV_WriteEntitiesToClient's one loop, the bits then the bytes, reads best whole"
    )]
    fn write_entities(&mut self, client: usize, msg: &mut Message) {
        let eye = self.vector(client, "origin") + self.vector(client, "view_ofs");
        let pvs = self.server.messages.vis.fat_pvs(eye);
        let count = self.vm.machine_view().edicts().num_edicts();
        let protocol = msg.protocol();
        let slack = if protocol.is_netquake() {
            NET_PACKET_SLACK
        } else {
            FITZ_PACKET_SLACK
        };
        for e in 1..count {
            if e != client {
                if !self.has_model(e) {
                    continue;
                }
                // NET-6.3: "don't send model>255 entities if protocol is 15".
                if protocol.is_netquake()
                    && float_to_int(self.float(e, "modelindex")) & HIGH_BYTE != 0
                {
                    continue;
                }
                if !self.server.collision.in_pvs(e, &pvs) {
                    continue;
                }
            }
            if msg.max().saturating_sub(msg.len()) < slack {
                return;
            }
            let baseline = self
                .server
                .messages
                .baselines
                .get(e)
                .copied()
                .unwrap_or_default();
            let origin = self.vector(e, "origin").get();
            let angles = self.angles(e, "angles");
            let mut bits = 0;
            for (i, (o, b)) in origin.into_iter().zip(baseline.origin).enumerate() {
                let miss = o - b;
                if f64::from(miss) < -ORIGIN_TOLERANCE || f64::from(miss) > ORIGIN_TOLERANCE {
                    bits |= U_ORIGIN1 << i;
                }
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec NET-3.3: an angle and a field are sent when they differ from the baseline exactly"
            )]
            {
                if angles[0] != baseline.angles[0] {
                    bits |= U_ANGLE1;
                }
                if angles[1] != baseline.angles[1] {
                    bits |= U_ANGLE2;
                }
                if angles[2] != baseline.angles[2] {
                    bits |= U_ANGLE3;
                }
                if self.movetype(e) == MoveType::Step {
                    bits |= U_NOLERP;
                }
                if int_to_float(baseline.colormap) != self.float(e, "colormap") {
                    bits |= U_COLORMAP;
                }
                if int_to_float(baseline.skin) != self.float(e, "skin") {
                    bits |= U_SKIN;
                }
                if int_to_float(baseline.frame) != self.float(e, "frame") {
                    bits |= U_FRAME;
                }
                if int_to_float(baseline.effects) != self.float(e, "effects") {
                    bits |= U_EFFECTS;
                }
                if int_to_float(baseline.modelindex) != self.float(e, "modelindex") {
                    bits |= U_MODEL;
                }
            }
            let mut alpha = EntAlpha::DEFAULT;
            let mut scale = EntScale::DEFAULT;
            if !protocol.is_netquake() {
                alpha = self.alpha_of(e);
                // "don't send invisible entities unless they have effects"
                if alpha.is_zero() && float_to_int(self.float(e, "effects")) == 0 {
                    continue;
                }
                scale = self.scale_of(e);
                let frame = float_to_int(self.float(e, "frame"));
                let modelindex = float_to_int(self.float(e, "modelindex"));
                if baseline.alpha != alpha {
                    bits |= U_ALPHA;
                }
                if baseline.scale != scale {
                    bits |= U_SCALE;
                }
                if bits & U_FRAME != 0 && frame & HIGH_BYTE != 0 {
                    bits |= U_FRAME2;
                }
                if bits & U_MODEL != 0 && modelindex & HIGH_BYTE != 0 {
                    bits |= U_MODEL2;
                }
                if self.server.messages.send_interval(e) == ThinkInterval::Sent {
                    bits |= U_LERPFINISH;
                }
                if bits >= THIRD_BYTE {
                    bits |= U_EXTEND1;
                }
                if bits >= FOURTH_BYTE {
                    bits |= U_EXTEND2;
                }
            }
            if e >= LONG_ENTITY {
                bits |= U_LONGENTITY;
            }
            if bits >= MORE_BITS {
                bits |= U_MOREBITS;
            }
            msg.write_byte(bits | U_SIGNAL);
            if bits & U_MOREBITS != 0 {
                msg.write_byte(bits >> SECOND_BYTE_SHIFT);
            }
            if bits & U_EXTEND1 != 0 {
                msg.write_byte(bits >> THIRD_SHIFT);
            }
            if bits & U_EXTEND2 != 0 {
                msg.write_byte(bits >> FOURTH_SHIFT);
            }
            let number = i32::try_from(e).unwrap_or(0);
            if bits & U_LONGENTITY != 0 {
                msg.write_short(number);
            } else {
                msg.write_byte(number);
            }
            for (bit, field) in [
                (U_MODEL, "modelindex"),
                (U_FRAME, "frame"),
                (U_COLORMAP, "colormap"),
                (U_SKIN, "skin"),
                (U_EFFECTS, "effects"),
            ] {
                if bits & bit != 0 {
                    msg.write_byte(float_to_int(self.float(e, field)));
                }
            }
            let axes = origin
                .into_iter()
                .zip(angles)
                .zip([U_ANGLE1, U_ANGLE2, U_ANGLE3]);
            for (i, ((o, a), angle_bit)) in axes.enumerate() {
                if bits & (U_ORIGIN1 << i) != 0 {
                    msg.write_coord(o);
                }
                if bits & angle_bit != 0 {
                    msg.write_angle(a);
                }
            }
            if bits & U_ALPHA != 0 {
                msg.write_byte(i32::from(alpha.byte()));
            }
            if bits & U_SCALE != 0 {
                msg.write_byte(i32::from(scale.byte()));
            }
            if bits & U_FRAME2 != 0 {
                msg.write_byte(float_to_int(self.float(e, "frame")) >> HIGH_SHIFT);
            }
            if bits & U_MODEL2 != 0 {
                msg.write_byte(float_to_int(self.float(e, "modelindex")) >> HIGH_SHIFT);
            }
            if bits & U_LERPFINISH != 0 {
                // "`(byte)(Q_rint((ent->v.nextthink-sv.time)*255))`", sv.time this frame's end.
                // The float less the double `sv.time`, times 255, in double.
                let ahead = f64::from(self.float(e, "nextthink")) - self.clock();
                msg.write_byte(q_rint_f64(ahead * f64::from(LERP_FINISH_STEPS)));
            }
        }
    }

    /// `SV_WriteClientdataToMessage` (NET-4), and FitzQuake's bits under 666 and 999
    /// (NET-6.6).
    #[expect(
        clippy::too_many_lines,
        reason = "SV_WriteClientdataToMessage's bits then their bytes, in id's order, read best whole"
    )]
    pub(crate) fn write_clientdata(
        &mut self,
        ent: usize,
        msg: &mut Message,
        inventory: Inventory,
    ) -> Result<(), RunError> {
        // NET-4.1: the damage message.
        let dmg_take = self.float(ent, "dmg_take");
        let dmg_save = self.float(ent, "dmg_save");
        if dmg_take != 0.0 || dmg_save != 0.0 {
            let other = self.edict_of(self.entity_raw(ent, "dmg_inflictor"));
            let centre = self.centre(other);
            msg.write_byte(SVC_DAMAGE);
            msg.write_byte(float_to_int(dmg_save));
            msg.write_byte(float_to_int(dmg_take));
            for c in centre.get() {
                msg.write_coord(c);
            }
            self.set_float(ent, "dmg_take", 0.0);
            self.set_float(ent, "dmg_save", 0.0);
        }
        // NET-4.2.
        self.set_ideal_pitch(ent)?;
        // NET-4.3: a fixangle, once.
        if self.float(ent, "fixangle") != 0.0 {
            msg.write_byte(SVC_SETANGLE);
            let angles = self.angles(ent, "angles");
            for angle in angles {
                msg.write_angle(angle);
            }
            let protocol = msg.protocol();
            if let Some(client) = self.server.clients.of_edict_mut(ent) {
                client.set_angle = Some(angles.map(|a| protocol.wire_angle(a)));
            }
            self.set_float(ent, "fixangle", 0.0);
        }
        // H2-13.14: Hexen II's bits and its inventory.
        match self.game() {
            Game::Hexen2 => {
                return match ClientId::of_edict(ent) {
                    Some(id) => self.hexen2_clientdata(id, msg, inventory),
                    None => Ok(()),
                };
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        // NET-4.4: the bits.
        let view_ofs = self.vector(ent, "view_ofs").get();
        let idealpitch = self.float(ent, "idealpitch");
        let punchangle = self.angles(ent, "punchangle");
        let velocity = self.vector(ent, "velocity").get();
        let weaponframe = self.float(ent, "weaponframe");
        let armorvalue = self.float(ent, "armorvalue");
        let mut bits = 0;
        let [_, _, viewheight] = view_ofs;
        #[expect(
            clippy::float_cmp_const,
            reason = "spec NET-4.4: SU_VIEWHEIGHT is set when view_ofs.z is not exactly 22"
        )]
        if viewheight != DEFAULT_VIEWHEIGHT {
            bits |= SU_VIEWHEIGHT;
        }
        if idealpitch != 0.0 {
            bits |= SU_IDEALPITCH;
        }
        // NET-4.5: the items.
        let items = float_to_int(self.float(ent, "items"));
        let items = match self.progs_field(ent, "items2") {
            Some(items2) => items | (float_to_int(items2.as_f32()) << ITEMS2_SHIFT),
            None => {
                items | (float_to_int(self.global("serverflags").as_f32()) << SERVERFLAGS_SHIFT)
            }
        };
        bits |= SU_ITEMS;
        if self.flags(ent) & FL_ONGROUND != 0 {
            bits |= SU_ONGROUND;
        }
        if self.float(ent, "waterlevel") >= 2.0 {
            bits |= SU_INWATER;
        }
        for (i, (p, v)) in punchangle.into_iter().zip(velocity).enumerate() {
            if p != 0.0 {
                bits |= SU_PUNCH1 << i;
            }
            if v != 0.0 {
                bits |= SU_VELOCITY1 << i;
            }
        }
        if weaponframe != 0.0 {
            bits |= SU_WEAPONFRAME;
        }
        if armorvalue != 0.0 {
            bits |= SU_ARMOR;
        }
        bits |= SU_WEAPON;
        let model = self.string_text(self.entity_raw(ent, "weaponmodel"));
        let weaponmodel = self.model_index(&model)?;
        let seconds = [
            (SU_ARMOR2, "armorvalue"),
            (SU_AMMO2, "currentammo"),
            (SU_SHELLS2, "ammo_shells"),
            (SU_NAILS2, "ammo_nails"),
            (SU_ROCKETS2, "ammo_rockets"),
            (SU_CELLS2, "ammo_cells"),
        ]
        .map(|(bit, field)| (bit, float_to_int(self.float(ent, field))));
        let alpha = self.server.messages.alpha(ent);
        // NET-6.6: FitzQuake's high bytes and the weapon's alpha.
        if !msg.protocol().is_netquake() {
            if bits & SU_WEAPON != 0 && weaponmodel & HIGH_BYTE != 0 {
                bits |= SU_WEAPON2;
            }
            for (bit, value) in seconds {
                if value & HIGH_BYTE != 0 {
                    bits |= bit;
                }
            }
            if bits & SU_WEAPONFRAME != 0 && float_to_int(weaponframe) & HIGH_BYTE != 0 {
                bits |= SU_WEAPONFRAME2;
            }
            if bits & SU_WEAPON != 0 && alpha != EntAlpha::DEFAULT {
                bits |= SU_WEAPONALPHA;
            }
            if bits >= THIRD_BYTE {
                bits |= SU_EXTEND1;
            }
            if bits >= FOURTH_BYTE {
                bits |= SU_EXTEND2;
            }
        }
        msg.write_byte(SVC_CLIENTDATA);
        msg.write_short(bits);
        if bits & SU_EXTEND1 != 0 {
            msg.write_byte(bits >> THIRD_SHIFT);
        }
        if bits & SU_EXTEND2 != 0 {
            msg.write_byte(bits >> FOURTH_SHIFT);
        }
        if bits & SU_VIEWHEIGHT != 0 {
            msg.write_byte(float_to_int(viewheight));
        }
        if bits & SU_IDEALPITCH != 0 {
            msg.write_byte(float_to_int(idealpitch));
        }
        for (i, (p, v)) in punchangle.into_iter().zip(velocity).enumerate() {
            if bits & (SU_PUNCH1 << i) != 0 {
                msg.write_byte(float_to_int(p));
            }
            if bits & (SU_VELOCITY1 << i) != 0 {
                msg.write_byte(float_to_int(v / VELOCITY_SCALE));
            }
        }
        msg.write_long(items);
        if bits & SU_WEAPONFRAME != 0 {
            msg.write_byte(float_to_int(weaponframe));
        }
        if bits & SU_ARMOR != 0 {
            msg.write_byte(float_to_int(armorvalue));
        }
        if bits & SU_WEAPON != 0 {
            msg.write_byte(weaponmodel);
        }
        msg.write_short(float_to_int(self.float(ent, "health")));
        for field in [
            "currentammo",
            "ammo_shells",
            "ammo_nails",
            "ammo_rockets",
            "ammo_cells",
        ] {
            msg.write_byte(float_to_int(self.float(ent, field)));
        }
        let weapon = float_to_int(self.float(ent, "weapon"));
        if self.server.messages.game == GameKind::Standard {
            msg.write_byte(weapon);
        } else if let Some(bit) = (0..ITEM_BITS).find(|&i| weapon & (1 << i) != 0) {
            msg.write_byte(bit);
        }
        if bits & SU_WEAPON2 != 0 {
            msg.write_byte(weaponmodel >> HIGH_SHIFT);
        }
        for (bit, value) in seconds {
            if bits & bit != 0 {
                msg.write_byte(value >> HIGH_SHIFT);
            }
        }
        if bits & SU_WEAPONFRAME2 != 0 {
            msg.write_byte(float_to_int(weaponframe) >> HIGH_SHIFT);
        }
        if bits & SU_WEAPONALPHA != 0 {
            msg.write_byte(i32::from(alpha.byte()));
        }
        Ok(())
    }

    /// `SV_SetIdealPitch` (NET-4.2); Hexen II's leaves a flying player alone, and traces
    /// with the player's `hull` 0, put back after (H2-13.14).
    fn set_ideal_pitch(&mut self, ent: usize) -> Result<(), RunError> {
        if self.flags(ent) & FL_ONGROUND == 0 {
            return Ok(());
        }
        match self.game() {
            Game::Quake | Game::QuakeWorld => {
                return self.ideal_pitch_probes(ent);
            }
            Game::Hexen2 => {}
        }
        if self.movetype(ent) == MoveType::Fly {
            return Ok(());
        }
        self.hull_cleared(ent, |call| call.ideal_pitch_probes(ent))
    }

    /// `SV_SetIdealPitch`'s probes ahead of edict `ent`, and its ideal pitch from them
    /// (NET-4.2).
    fn ideal_pitch_probes(&mut self, ent: usize) -> Result<(), RunError> {
        let [ox, oy, oz] = self.vector(ent, "origin").get();
        let [_, _, view_z] = self.vector(ent, "view_ofs").get();
        let [_, yaw, _] = self.angles(ent, "angles");
        let angleval = double_to_float(
            f64::from(yaw) * core::f64::consts::PI * 2.0 / f64::from(FULL_TURN_DEGREES),
        );
        let sinval = double_to_float(f64::from(angleval).sin());
        let cosval = double_to_float(f64::from(angleval).cos());
        let mut z = [0.0_f32; NET_MAX_FORWARD];
        for (i, zi) in z.iter_mut().enumerate() {
            // `cosval*(i+3)*12`: the float times the int, then times 12, left to right.
            let steps = int_to_float(i32::try_from(i).unwrap_or(0).saturating_add(PROBE_FIRST));
            let top_z = oz + view_z;
            let top = Vec3::new(
                ox + cosval * steps * PROBE_SPACING,
                oy + sinval * steps * PROBE_SPACING,
                top_z,
            );
            let bottom_z = top_z - PROBE_DEPTH;
            let bottom = Vec3::new(
                ox + cosval * steps * PROBE_SPACING,
                oy + sinval * steps * PROBE_SPACING,
                bottom_z,
            );
            let trace = self.trace((top, POINT, POINT, bottom), MoveKind::NoMonsters, ent)?;
            if trace.allsolid {
                return Ok(());
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec NET-4.2: a trace whose fraction is exactly 1 is a dropoff"
            )]
            if trace.fraction == 1.0 {
                return Ok(());
            }
            *zi = top_z + trace.fraction * (bottom_z - top_z);
        }
        let mut dir = 0_i32;
        let mut steps = 0_i32;
        for pair in z.windows(2) {
            let (Some(&previous), Some(&next)) = (pair.first(), pair.get(1)) else {
                break;
            };
            let step = float_to_int(next - previous);
            if step == 0 {
                continue;
            }
            if dir != 0 && step != dir {
                return Ok(());
            }
            steps = steps.saturating_add(1);
            dir = step;
        }
        if dir == 0 {
            self.set_float(ent, "idealpitch", 0.0);
            return Ok(());
        }
        if steps < 2 {
            return Ok(());
        }
        let scale = self.setting(Setting::IdealPitchScale);
        self.set_float(ent, "idealpitch", -int_to_float(dir) * scale);
        Ok(())
    }
}
