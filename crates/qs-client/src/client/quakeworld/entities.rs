// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_ParseDelta, FlushEntityPacket, CL_ParsePacketEntities, CL_ParseProjectiles, CL_LinkProjectiles, CL_ParsePlayerinfo, CL_LinkPlayers, CL_LinkPacketEntities

//! The players and the entities of each packet, `cl_ents.c`: read against an earlier packet, and
//! placed where the client's relink finds them (QW-14).

use crate::client::quakeworld::{EXPLOSION_SPRITE, PLAYER_MODEL, QuakeWorld, Reply, too_old};
use crate::client::{Client, GameState, ParseError, stat};
use crate::entity::Baseline;
use crate::message::{Reader, SHORT_BITS};
use crate::models::ModelKind;
use crate::scene::{EntitySlot, PoseBlend, SceneEntity};
use crate::view::{AXES, Footing};
use qc_vm::convert::float_to_int;
use qs_sim::protocol::quakeworld::{
    CM_ANGLES, CM_BUTTONS, CM_IMPULSE, CM_MOVES, MAX_CLIENTS, MAX_PACKET_ENTITIES, PF_COMMAND,
    PF_EFFECTS, PF_MODEL, PF_MSEC, PF_SKINNUM, PF_VELOCITY1, PF_WEAPONFRAME, U_ANGLE1, U_ANGLE2,
    U_ANGLE3, U_COLORMAP, U_EFFECTS, U_FRAME, U_MODEL, U_MOREBITS, U_NUMBER_MASK, U_ORIGIN1,
    U_ORIGIN2, U_ORIGIN3, U_REMOVE, U_SKIN,
};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_sim::quakeworld_client::MoveCmd;
use qs_units::{Axis, Vec3};

/// `MAX_PROJECTILES`, the nails a packet's `svc_nails` places.
const MAX_PROJECTILES: usize = 32;
/// `progs/spike.mdl`, `cl_spikeindex`: what a nail is drawn with.
const SPIKE_MODEL: &str = "progs/spike.mdl";
/// `cl.punchangle -= 10*host_frametime;`.
const PUNCH_RETURN: f32 = 10.0;
/// `f = 10*(cl.time - ex->start)`: an explosion sprite's frames per second.
const EXPLOSION_FRAME_RATE: f32 = 10.0;
/// A nail's 48 bits, six bytes: `byte bits[6]`.
const NAIL_BYTES: usize = 6;
/// A nail's coordinate: 12 bits of 2 units from -4096, `((x<<1) - 4096)`.
const NAIL_ORIGIN: i32 = 4096;
/// A nail's 12-bit coordinate's high nibble, `(bits[1]&15)<<8`.
const NIBBLE: i32 = 15;
/// The shift of a nibble.
const NIBBLE_SHIFT: i32 = 4;
/// The shift of a byte.
const BYTE_SHIFT: i32 = 8;
/// A nail's pitch, 16 steps of a turn, `360*(bits[4]>>4)/16`, and yaw, 256 steps.
const NAIL_PITCH_STEPS: i32 = 16;
/// See [`NAIL_PITCH_STEPS`].
const NAIL_YAW_STEPS: i32 = 256;
/// A full turn in whole degrees, as the nail's angles are counted in `int`.
const TURN_DEGREES: i32 = 360;
/// `oldnum = ... 9999`: the number past the old frame's last entity.
const NO_OLD_ENTITY: usize = 9999;
/// `msec*0.001`, a millisecond in seconds.
const MSEC: f64 = 0.001;

/// One entity of a packet, `entity_state_t` (QW-14.12).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct EntityState {
    pub(super) number: usize,
    pub(super) modelindex: usize,
    pub(super) frame: i32,
    pub(super) colormap: i32,
    pub(super) skin: i32,
    pub(super) effects: i32,
    pub(super) origin: Vec3,
    pub(super) angles: [f32; 3],
}

impl EntityState {
    /// The state an entity's baseline gives, before its delta.
    fn of_baseline(number: usize, base: &Baseline) -> Self {
        Self {
            number,
            modelindex: base.modelindex,
            frame: base.frame,
            colormap: base.colormap,
            skin: base.skin,
            effects: base.effects,
            origin: base.origin,
            angles: base.angles,
        }
    }

    /// `CL_ParseDelta (from, to, bits)`: the low bits read when `U_MOREBITS` is set, then each
    /// field its bit names, in the order the server writes them.
    fn read_delta(from: Self, word: i32, r: &mut Reader<'_>) -> Self {
        let mut to = from;
        to.number = usize::try_from(word & U_NUMBER_MASK).unwrap_or(0);
        let mut bits = word & !U_NUMBER_MASK;
        if bits & U_MOREBITS != 0 {
            bits |= r.byte();
        }
        if bits & U_MODEL != 0 {
            to.modelindex = usize::try_from(r.byte()).unwrap_or(0);
        }
        if bits & U_FRAME != 0 {
            to.frame = r.byte();
        }
        if bits & U_COLORMAP != 0 {
            to.colormap = r.byte();
        }
        if bits & U_SKIN != 0 {
            to.skin = r.byte();
        }
        if bits & U_EFFECTS != 0 {
            to.effects = r.byte();
        }
        for (i, (axis, origin_bit, angle_bit)) in [
            (Axis::X, U_ORIGIN1, U_ANGLE1),
            (Axis::Y, U_ORIGIN2, U_ANGLE2),
            (Axis::Z, U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            if bits & origin_bit != 0 {
                to.origin[axis] = r.coord();
            }
            if bits & angle_bit != 0
                && let Some(angle) = to.angles.get_mut(i)
            {
                *angle = r.angle();
            }
        }
        to
    }
}

/// A player in a frame, `player_state_t`: as `CL_ParsePlayerinfo` reads it (QW-14.12), and as
/// the prediction moves it (QW-14.14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PlayerState {
    /// `messagenum`, the `cl.parsecount` of the packet that held it.
    pub(super) messagenum: u32,
    /// `state_time`, when its last move was valid.
    pub(super) state_time: f64,
    /// `command`, its last command, for the prediction.
    pub(super) command: MoveCmd,
    /// `waterjumptime`.
    pub(super) waterjumptime: f32,
    /// `onground`, the physent it stands on, `None` for `-1`.
    pub(super) onground: Option<usize>,
    /// `oldbuttons`.
    pub(super) oldbuttons: u8,
    pub(super) flags: i32,
    pub(super) origin: Vec3,
    pub(super) frame: i32,
    pub(super) viewangles: [f32; 3],
    pub(super) velocity: Vec3,
    pub(super) modelindex: usize,
    pub(super) skin: i32,
    pub(super) effects: i32,
    pub(super) weaponframe: i32,
}

impl Default for PlayerState {
    /// `memset`'s: every field 0, so on physent 0.
    fn default() -> Self {
        Self {
            messagenum: 0,
            state_time: 0.0,
            command: MoveCmd::default(),
            waterjumptime: 0.0,
            onground: Some(0),
            oldbuttons: 0,
            flags: 0,
            origin: Vec3::from([0.0; AXES]),
            frame: 0,
            viewangles: [0.0; AXES],
            velocity: Vec3::from([0.0; AXES]),
            modelindex: 0,
            skin: 0,
            effects: 0,
            weaponframe: 0,
        }
    }
}

/// Whether a frame's packet entities were read whole, `frame_t`'s `invalid` (QW-14.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Entities {
    /// Read.
    #[default]
    Read,
    /// Passed over, `FlushEntityPacket`.
    Flushed,
}

/// `frame_t` (QW-14.10): one sequence's command, when it was sent and answered, and the
/// players and packet entities read for it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Frame {
    /// `cmd`, the command sent with the sequence.
    pub(super) cmd: MoveCmd,
    /// `senttime`.
    pub(super) senttime: f64,
    /// `delta_sequence`, the frame the server was asked to send its entities from; `None` for
    /// `-1`.
    pub(super) delta_sequence: Option<u32>,
    /// `receivedtime`.
    pub(super) reply: Reply,
    /// `invalid`.
    pub(super) entities: Entities,
    /// `playerstate`, each player's.
    pub(super) playerstate: Vec<PlayerState>,
    /// `packet_entities`.
    pub(super) packet_entities: Vec<EntityState>,
}

impl Default for Frame {
    /// `CL_ClearState`'s `memset`.
    fn default() -> Self {
        Self {
            cmd: MoveCmd::default(),
            senttime: 0.0,
            delta_sequence: Some(0),
            reply: Reply::At(0.0),
            entities: Entities::Read,
            playerstate: vec![PlayerState::default(); MAX_CLIENTS],
            packet_entities: Vec::new(),
        }
    }
}

/// A nail, `projectile_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Projectile {
    pub(super) origin: Vec3,
    pub(super) angles: [f32; 3],
}

/// Whether `svc_packetentities` or `svc_deltapacketentities` was read, `CL_ParsePacketEntities`'
/// `delta`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Update {
    /// `svc_packetentities`, every entity.
    Full,
    /// `svc_deltapacketentities`, the differences from an earlier frame.
    Delta,
}

/// A drawn entity with no slot of its own: a nail or an explosion's sprite.
pub(super) fn scene_entity(
    model: usize,
    origin: Vec3,
    angles: [f32; 3],
    frame: i32,
) -> SceneEntity {
    SceneEntity {
        entity: EntitySlot::NONE,
        model: super::ModelIndex::new(model),
        origin,
        angles,
        frame,
        colormap: 0,
        skin: 0,
        syncbase: 0.0,
        poses: Some(PoseBlend {
            previous: 0,
            current: 0,
            blend: 1.0,
        }),
        alpha: EntAlpha::DEFAULT,
        scale: EntScale::DEFAULT,
        looks: None,
    }
}

/// Reads another player's move.
trait ReadsMove {
    /// `MSG_ReadDeltaUsercmd (&nullcmd, &state->command)`: the bits, each angle that differs
    /// as 16 bits, the moves as shorts, the buttons and impulse as bytes, then `msec`.
    fn delta_usercmd(&mut self) -> MoveCmd;
}

impl ReadsMove for Reader<'_> {
    fn delta_usercmd(&mut self) -> MoveCmd {
        let bits = self.byte();
        let mut cmd = MoveCmd::default();
        for (angle, bit) in cmd.angles.iter_mut().zip(CM_ANGLES) {
            if bits & i32::from(bit) != 0 {
                *angle = self.angle16();
            }
        }
        for (axis, bit) in cmd.moves.iter_mut().zip(CM_MOVES) {
            if bits & i32::from(bit) != 0 {
                let [low, high, ..] = self.short().to_le_bytes();
                *axis = i16::from_le_bytes([low, high]);
            }
        }
        let byte = |r: &mut Self| {
            let [low, ..] = r.byte().to_le_bytes();
            low
        };
        if bits & i32::from(CM_BUTTONS) != 0 {
            cmd.buttons = byte(self);
        }
        if bits & i32::from(CM_IMPULSE) != 0 {
            cmd.impulse = byte(self);
        }
        cmd.msec = byte(self);
        cmd
    }
}

impl QuakeWorld {
    /// `FlushEntityPacket` (QW-14.12): "can't render a frame", `cl.validsequence = 0;`, the
    /// packet's frame marked invalid, and its entities read to the short 0 and passed over.
    fn flush_entity_packet(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        self.packets.validsequence = 0;
        let incoming = self.connection.netchan.incoming();
        if let Some(frame) = self.frame_mut(incoming) {
            frame.entities = Entities::Flushed;
        }
        loop {
            let word = r.short() & SHORT_BITS;
            if r.bad() {
                // "something didn't parse right..."
                return Err(ParseError::BadMessage);
            }
            if word == 0 {
                return Ok(());
            }
            let _passed = EntityState::read_delta(EntityState::default(), word, r);
        }
    }
}

impl Client {
    /// `CL_ParsePlayerinfo` (QW-14.12): player `num`'s state in the frame of `cl.parsecount`,
    /// its fields as its flags name them, the time its move was valid and its last command;
    /// a number past `MAX_CLIENTS` stops the client.
    pub(super) fn parse_playerinfo(&mut self, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let num = r.byte();
        let flags = r.short();
        let origin = r.coords();
        let frame = r.byte();
        let (parsecount, parsecounttime) = {
            let qw = self.qw_reading()?;
            (qw.packets.parsecount, qw.packets.parsecounttime)
        };
        // "the other player's last move was likely some time before the packet was sent out,
        // so accurately track the exact time it was valid at"
        let state_time = if flags & PF_MSEC == 0 {
            parsecounttime
        } else {
            parsecounttime - f64::from(r.byte()) * MSEC
        };
        let slot = usize::try_from(num)
            .ok()
            .filter(|&n| n < MAX_CLIENTS)
            .ok_or(ParseError::Scoreboard(num))?;
        let qw = self.qw_reading()?;
        let earlier = qw
            .frame(parsecount)
            .and_then(|f| f.playerstate.get(slot))
            .copied()
            .unwrap_or_default();
        let command = if flags & PF_COMMAND == 0 {
            earlier.command
        } else {
            r.delta_usercmd()
        };
        let mut velocity = [0.0; AXES];
        for (axis, v) in velocity.iter_mut().enumerate() {
            let bit = PF_VELOCITY1
                .checked_shl(u32::try_from(axis).unwrap_or(0))
                .unwrap_or(0);
            if flags & bit != 0 {
                *v = f32::from(i16::try_from(r.short()).unwrap_or(0));
            }
        }
        let playerindex = self.model_index(PLAYER_MODEL);
        let modelindex = if flags & PF_MODEL != 0 {
            usize::try_from(r.byte()).unwrap_or(0)
        } else {
            playerindex
        };
        let skin = if flags & PF_SKINNUM != 0 { r.byte() } else { 0 };
        let effects = if flags & PF_EFFECTS != 0 { r.byte() } else { 0 };
        let weaponframe = if flags & PF_WEAPONFRAME != 0 {
            r.byte()
        } else {
            0
        };
        let qw = self.qw_reading()?;
        if let Some(state) = qw
            .frame_mut(parsecount)
            .and_then(|f| f.playerstate.get_mut(slot))
        {
            *state = PlayerState {
                messagenum: parsecount,
                state_time,
                command,
                flags,
                origin,
                frame,
                viewangles: command.angles,
                velocity: Vec3::from(velocity),
                modelindex,
                skin,
                effects,
                weaponframe,
                ..earlier
            };
        }
        Ok(())
    }

    /// `CL_ParsePacketEntities (delta)` (QW-14.12): the frame of the packet's sequence
    /// read whole, or as differences from the frame the client asked for, each entity from its
    /// baseline, from the old frame's or copied from it, to the short 0 that ends them.
    /// `FlushEntityPacket` passes over the rest of a full update with an old entity's copy or a
    /// removal in it, and of a delta from a frame too old to use; more than
    /// `MAX_PACKET_ENTITIES` ends the connection.
    pub(super) fn parse_packet_entities(
        &mut self,
        r: &mut Reader<'_>,
        update: Update,
    ) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        let newpacket = qw.connection.netchan.incoming();
        if let Some(frame) = qw.frame_mut(newpacket) {
            frame.entities = Entities::Read;
        }
        let oldpacket = match update {
            Update::Delta => {
                // The sequence the server deltas from; a mismatch is only `Con_DPrintf
                // ("WARNING: from mismatch\n");`.
                let _from = r.byte();
                qw.frame(newpacket).and_then(|f| f.delta_sequence)
            }
            Update::Full => None,
        };
        let full = oldpacket.is_none();
        let old = match oldpacket {
            Some(oldpacket) => {
                if too_old(qw.connection.netchan.outgoing(), oldpacket) {
                    // "we can't use this, it is too old"
                    return qw.flush_entity_packet(r);
                }
                qw.packets.validsequence = newpacket;
                qw.frame(oldpacket)
                    .map_or_default(|f| f.packet_entities.clone())
            }
            // "this is a full update that we can start delta compressing from now"
            None => {
                qw.packets.validsequence = newpacket;
                Vec::new()
            }
        };
        let mut entities = Vec::new();
        let mut oldindex = 0;
        let push = |entities: &mut Vec<EntityState>, state: EntityState| {
            if entities.len() >= MAX_PACKET_ENTITIES {
                return Err(ParseError::PacketEntities);
            }
            entities.push(state);
            Ok(())
        };
        loop {
            let word = r.short() & SHORT_BITS;
            if r.bad() {
                return Err(ParseError::BadMessage);
            }
            if word == 0 {
                // "copy all the rest of the entities from the old packet"
                for state in old.iter().skip(oldindex) {
                    push(&mut entities, *state)?;
                }
                break;
            }
            let newnum = usize::try_from(word & U_NUMBER_MASK).unwrap_or(0);
            let oldnum = |at: usize| old.get(at).map_or(NO_OLD_ENTITY, |e| e.number);
            while newnum > oldnum(oldindex) {
                if full {
                    // "WARNING: oldcopy on full update"
                    return qw.flush_entity_packet(r);
                }
                // "copy one of the old entities over to the new packet unchanged"
                if let Some(state) = old.get(oldindex) {
                    push(&mut entities, *state)?;
                }
                oldindex = oldindex.saturating_add(1);
            }
            if newnum < oldnum(oldindex) {
                // "new from baseline"
                if word & U_REMOVE != 0 {
                    if full {
                        qw.packets.validsequence = 0;
                        // "WARNING: U_REMOVE on full update"
                        return qw.flush_entity_packet(r);
                    }
                    continue;
                }
                let base = qw.baselines.get(newnum).copied().unwrap_or_default();
                let state =
                    EntityState::read_delta(EntityState::of_baseline(newnum, &base), word, r);
                push(&mut entities, state)?;
                continue;
            }
            // `newnum == oldnum`: "delta from previous"
            if full {
                // "WARNING: delta on full update", and the packet read on.
                qw.packets.validsequence = 0;
            }
            if word & U_REMOVE != 0 {
                oldindex = oldindex.saturating_add(1);
                continue;
            }
            let from = old.get(oldindex).copied().unwrap_or_default();
            push(&mut entities, EntityState::read_delta(from, word, r))?;
            oldindex = oldindex.saturating_add(1);
        }
        if let Some(frame) = qw.frame_mut(newpacket) {
            frame.packet_entities = entities;
        }
        Ok(())
    }

    /// `CL_ParseProjectiles` (QW-14.12): each nail's six bytes, 12 bits per coordinate of 2
    /// units from -4096, a pitch of 16 steps and a yaw of 256; past `MAX_PROJECTILES` the
    /// rest are read and dropped.
    pub(super) fn parse_projectiles(&mut self, r: &mut Reader<'_>) {
        let count = r.byte();
        for _ in 0..count {
            let mut bits = [0_i32; NAIL_BYTES];
            for byte in &mut bits {
                *byte = r.byte();
            }
            let Some(qw) = self.qw_mut() else {
                continue;
            };
            if qw.placed.projectiles.len() == MAX_PROJECTILES {
                continue;
            }
            let [b0, b1, b2, b3, b4, b5] = bits;
            let coord = |low: i32, high: i32| {
                let steps = low.wrapping_add(high);
                // `x<<1`: two units a step.
                f32::from(
                    i16::try_from(steps.wrapping_mul(2).wrapping_sub(NAIL_ORIGIN)).unwrap_or(0),
                )
            };
            let origin = [
                coord(b0, (b1 & NIBBLE).wrapping_shl(BYTE_SHIFT.cast_unsigned())),
                coord(
                    b1 >> NIBBLE_SHIFT,
                    b2.wrapping_shl(NIBBLE_SHIFT.cast_unsigned()),
                ),
                coord(b3, (b4 & NIBBLE).wrapping_shl(BYTE_SHIFT.cast_unsigned())),
            ];
            let pitch = TURN_DEGREES
                .wrapping_mul(b4 >> NIBBLE_SHIFT)
                .checked_div(NAIL_PITCH_STEPS)
                .unwrap_or(0);
            let yaw = TURN_DEGREES
                .wrapping_mul(b5)
                .checked_div(NAIL_YAW_STEPS)
                .unwrap_or(0);
            qw.placed.projectiles.push(Projectile {
                origin: Vec3::from(origin),
                angles: [
                    f32::from(i16::try_from(pitch).unwrap_or(0)),
                    f32::from(i16::try_from(yaw).unwrap_or(0)),
                    0.0,
                ],
            });
        }
    }

    /// The view from the client's own player (QW-14.14): `cl.simvel`, `view_message`'s weapon
    /// frame, and its footing, `view_message->onground`; its flags give the view's height
    /// (VIEW-5.1).
    pub(super) fn place_view(&mut self, state: &PlayerState) {
        let simvel = match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or(Vec3::ZERO, |qw| qw.prediction.simvel);
        if self.level.intermission == 0 {
            self.player.mvelocity = [simvel; 2];
        }
        self.player.stats[stat::WEAPONFRAME] = state.weaponframe;
        self.player.onground = match state.onground {
            Some(_) => Footing::OnGround,
            None => Footing::InAir,
        };
    }

    /// Entity slot `n` at `state`, updated in the latest message and drawn where it is.
    pub(super) fn place_entity(&mut self, n: usize, state: &EntityState) {
        let Ok(n) = self.entity_num(i32::try_from(n).unwrap_or(-1)) else {
            return;
        };
        let time = self.clock.messages[0];
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.placed.slots.push(n);
        }
        let Some(ent) = self.entities.get_mut(n) else {
            return;
        };
        if ent.model != state.modelindex {
            ent.lerpflags.reset_anim = true;
        }
        ent.msgtime = time;
        ent.model = state.modelindex;
        ent.frame = state.frame;
        ent.colormap = state.colormap;
        ent.skin = state.skin;
        ent.effects = state.effects;
        ent.msg_origins = [state.origin; 2];
        ent.msg_angles = [state.angles; 2];
        ent.forcelink = true;
    }

    /// The frame's QuakeWorld work after the relink (QW-14.12, QW-14.6): the nails and the
    /// explosion sprites drawn, and the punch angle dropped, `DropPunchAngle`.
    pub(in crate::client) fn finish_quakeworld(&mut self) {
        if match &self.state {
            GameState::QuakeWorld(_) => false,
            GameState::Quake | GameState::Hexen2(_) => true,
        } {
            return;
        }
        let time = self.clock.time;
        let frametime = self.clock.time - self.clock.old_time;
        let spikeindex = self.model_index(SPIKE_MODEL);
        let explosion = self
            .level
            .model_names
            .iter()
            .rposition(|name| name == EXPLOSION_SPRITE)
            .unwrap_or(0);
        let frames = self
            .level
            .models
            .get(explosion)
            .and_then(Option::as_ref)
            .map_or(0, |info| match info.kind {
                ModelKind::Sprite { frames } => frames,
                ModelKind::Alias { .. } | ModelKind::Brush | ModelKind::Animated(_) => 0,
            });
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        // `DropPunchAngle`, which `V_RenderView` runs before `V_CalcRefdef` reads the punch:
        // `cl.punchangle -= 10*host_frametime; if (cl.punchangle < 0) cl.punchangle = 0;`, so
        // a kick, which is negative, is gone before it is drawn (QW-14.14).
        qw.punch = (qw.punch - PUNCH_RETURN * frametime).max(0.0);
        self.player.punchangle = [qw.punch, 0.0, 0.0];
        let mut drawn = core::mem::take(&mut qw.placed.flags);
        if spikeindex != 0 {
            for pr in &qw.placed.projectiles {
                drawn.push(scene_entity(spikeindex, pr.origin, pr.angles, 0));
            }
        }
        for slot in &mut qw.placed.explosions {
            let Some(ex) = slot else {
                continue;
            };
            // `f = 10*(cl.time - ex->start)`, truncated toward 0.
            let f = float_to_int(EXPLOSION_FRAME_RATE * (time - ex.start));
            if usize::try_from(f).is_ok_and(|f| f >= frames) || frames == 0 {
                *slot = None;
                continue;
            }
            drawn.push(scene_entity(explosion, ex.origin, [0.0; AXES], f));
        }
        for entity in drawn {
            if self.drawn.entities.len() >= self.limits.visedicts {
                break;
            }
            self.drawn.entities.push(entity);
        }
    }
}
