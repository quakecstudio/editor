// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_CreateBaseline, SV_SendServerinfo, SV_GetLevelname, SV_PrepareClientEntities, SV_ModelIndex

//! The messages a Hexen II server writes where they are not Quake's (H2-13).

use qc_edict::{Clearings, EdictNumber};
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};

use super::{BIT_MASK, BYTE_SHIFT, Baseline, Message, ORIGIN_TOLERANCE, Overflow};
use crate::ClientId;
use crate::builtins::PARM0;
use crate::clients::Lifecycle;
use crate::protocol::{
    SVC_SPAWNBASELINE, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_FRAME, U_LONGENTITY, U_MODEL, U_MOREBITS,
    U_NOLERP, U_ORIGIN1, U_SIGNAL,
};
use crate::server::ServerCall;

mod builtins;
mod clientdata;
use crate::physics::MoveType;
use crate::protocol::hexen2::{
    MAX_CLIENT_STATES, SVC_CLEAR_EDICTS, SVC_REFERENCE, U_CLEAR_ENT, U_COLORMAP, U_EFFECTS,
    U_MOREBITS2, U_SCALE, U_SKIN,
};
use crate::protocol::{EntAlpha, EntScale, Protocol};
use crate::spawn::Music;
pub(crate) use builtins::{ChannelSound, Particles};
use clientdata::UpdateRotation;
pub(crate) use clientdata::{Inventory, SentView};
use qs_vfs::MissionPack;

/// `ENGINE_VERSION`, 1.29, as `%4.2f` prints it (H2-13.5).
pub(super) const H2_ENGINE_VERSION: &str = "1.29";
/// `sv_kingofhill`, which only `SV_Init` sets, to 0 (H2-13.5).
pub(super) const H2_KING_OF_HILL: i32 = 0;

/// `NET_MAXMESSAGE`, the size of `sv.datagram`, `sv.reliable_datagram`, `sv.signon` and each
/// client's datagram (H2-13.15).
pub(super) use qc_builtins::engine_state::H2_NET_MAXMESSAGE;
/// `MAX_MSGLEN`, "for mission pack tibet2": a client's reliable message (H2-13.15).
pub(super) const H2_MAX_MSGLEN: usize = 20000;

/// `bits >= 256` needs `U_MOREBITS`, and `bits >= 65536` `U_MOREBITS2` (H2-13.12).
const SECOND_BYTE: i32 = 1 << 8;
const THIRD_BYTE: i32 = 1 << 16;
/// `if (e >= 256) bits |= U_LONGENTITY;` (H2-13.12).
const LONG_ENTITY: usize = 256;

/// `MAX_FRAMES + 1`: the frame past the five a client may acknowledge (H2-13.10).
const FRAME_TOO_LATE: u8 = 6;
/// `client_state2_t`'s `frames[MAX_FRAMES+2]`: the reference, five frames and the late one.
const FRAME_SLOTS: usize = 7;
/// `CLIENT_FRAME_INIT` and `CLIENT_FRAME_RESET` (H2-13.10).
const CLIENT_FRAME_INIT: u8 = 255;
const CLIENT_FRAME_RESET: u8 = 254;
/// `CL_ClearState`'s `cl.reference_frame = 199` (H2-13.13).
const CL_CLEARED_REFERENCE: u8 = 199;
/// `CLEAR_LIMIT`, and the count past it at which an edict is no longer cleared (H2-13.10).
const CLEAR_LIMIT: u8 = 2;
const CLEARED_FOR_GOOD: u8 = 3;
/// `memset (svent->baseline.ClearCount, 99, ...)` (H2-13.11).
const BASELINE_CLEAR_COUNT: u8 = 99;
/// `entity_state2_t`'s `ClearCount[32]`, one per client slot.
const CLEAR_SLOTS: usize = 32;

/// `EF_NODRAW`, compared with the float `effects` exactly (H2-13.11).
const EF_NODRAW: f32 = 128.0;
/// The `flags` bits that choose how often an edict is sent, and `FL_CLASS_DEPENDENT`
/// (H2-13.11, H2-13.12).
const FL_CLIENT: i32 = 8;
const FL_MONSTER: i32 = 32;
const FL_CLASS_DEPENDENT: i32 = 2_097_152;
/// `flagtest & 0xff000000`: the bits no class may set (H2-13.12).
const INVALID_FLAGS: i32 = !0x00ff_ffff;
/// `client->playerclass + 48`, the class as a digit, and `strlen(NewName)-5`, where it goes.
const CLASS_DIGIT: f32 = 48.0;
const CLASS_DIGIT_FROM_END: usize = 5;

/// The low byte, what a `byte` field of `entity_state_t` keeps (H2-13.2).
const BYTE: i32 = 0xff;
/// The bits in a byte: `bits >> 8` and `bits >> 16` (H2-13.12).
const BYTE_BITS: i32 = 8;
/// `scale*100.0`: the byte's hundredths (H2-13.2).
const SCALE_STEPS: f64 = 100.0;
/// `abslight*255.0` (H2-13.2).
const ABSLIGHT_STEPS: f64 = 255.0;

/// Hexen II's `scale`, `drawflags` and `abslight` bytes of an `entity_state_t` (H2-13.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hexen2Look {
    scale: i32,
    drawflags: i32,
    abslight: i32,
}

/// What a Hexen II server keeps beside Quake's (H2-13).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hexen2Server {
    /// `sv.midi_name` and `sv.cd_track` (H2-13.4).
    pub(crate) music: Music,
    /// Whether the host's search path holds the mission pack, `gameflags & GAME_PORTALS`
    /// (H2-13.6).
    pub(crate) mission_pack: MissionPack,
    /// Each edict's `baseline`, by edict number (H2-13.11).
    baselines: Vec<Hexen2Baseline>,
    /// The view bit each third client data adds (H2-13.14).
    rotation: UpdateRotation,
}

impl Hexen2Server {
    /// Edict `n`'s baseline when the edict has been cleared `clearings` times: one cleared
    /// since it was kept is all zeros, as `ED_ClearEdict` left it (H2-5.4).
    fn baseline(&mut self, n: usize, clearings: Clearings) -> Option<&mut Hexen2Baseline> {
        if self.baselines.len() <= n {
            self.baselines
                .resize(n.saturating_add(1), Hexen2Baseline::default());
        }
        let baseline = self.baselines.get_mut(n)?;
        if baseline.clearings != clearings {
            *baseline = Hexen2Baseline {
                clearings,
                ..Hexen2Baseline::default()
            };
        }
        Some(baseline)
    }
}

/// Hexen II's `entity_state_t` baseline of an edict, with its `ClearCount` for each client
/// (H2-13.11), and the clearing of the edict it belongs to (H2-5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hexen2Baseline {
    clearings: Clearings,
    state: Baseline,
    clear_counts: [u8; CLEAR_SLOTS],
}

/// An `entity_state2_t`: what a client was sent of an edict, and whether the edict was sent
/// cleared, `ENT_CLEARED` (H2-13.11).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct EntityState2 {
    index: usize,
    cleared: bool,
    state: Baseline,
}

/// A client's `client_state2_t`, its `current_frame`, `last_frame`, `current_sequence` and
/// `last_sequence` (H2-13.10), and what the local client acknowledges (H2-13.13).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EntityFrames {
    /// `frames[0]`, the reference, then the five frames a client may acknowledge and the one
    /// too late; each holds the entries in edict order.
    frames: [Vec<EntityState2>; FRAME_SLOTS],
    pub(super) current_frame: u8,
    pub(super) last_frame: u8,
    pub(super) current_sequence: u8,
    pub(super) last_sequence: u8,
    client: ClientFrames,
}

impl Default for EntityFrames {
    /// `SV_ConnectClient`'s `memset`s, and a client that has just run `CL_ClearState`.
    fn default() -> Self {
        Self {
            frames: Default::default(),
            current_frame: 0,
            last_frame: 0,
            current_sequence: 0,
            last_sequence: 0,
            client: ClientFrames::default(),
        }
    }
}

/// What a client reads of `svc_reference`: `cl.reference_frame`, `cl.current_sequence` and
/// `cl.need_build`, and whether it is signed on, sending its moves (H2-13.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClientFrames {
    reference_frame: u8,
    sequence: u8,
    build: NeedBuild,
    signon: ClientSignon,
}

impl Default for ClientFrames {
    fn default() -> Self {
        Self {
            reference_frame: CL_CLEARED_REFERENCE,
            sequence: 0,
            build: NeedBuild::Cleared,
            signon: ClientSignon::Loading,
        }
    }
}

/// `cl.need_build`: 2 after `CL_ClearState`, 1 in a sequence's first frame, else 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NeedBuild {
    Cleared,
    NewSequence,
    Same,
}

/// Whether the client has read an entity update, `cls.signon == SIGNONS`, and so sends
/// `clc_frame` with each move (H2-13.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClientSignon {
    Loading,
    SignedOn,
}

/// A Hexen II client's own datagram, `client->datagram`, `NET_MAXMESSAGE` bytes that may not
/// overflow, which `SV_SendEffect` fills and `SV_SendClientDatagram` sends and empties
/// (H2-13.15, H2-13.17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientDatagram(Message);

impl Default for ClientDatagram {
    fn default() -> Self {
        Self(Message::new(H2_NET_MAXMESSAGE, Overflow::Fatal).with_protocol(Protocol::HEXEN2))
    }
}

impl ClientDatagram {
    /// Its bytes, `cursize` of them.
    pub(crate) fn bytes(&self) -> &[u8] {
        self.0.bytes()
    }

    /// Appends `bytes`, `SZ_Write`.
    pub(super) fn write_bytes(&mut self, bytes: &[u8]) {
        self.0.write_bytes(bytes);
    }

    /// `SZ_Clear`.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

impl EntityFrames {
    /// The client's `svc_reference` with `frame` and `sequence`, as `CL_ParseServerMessage`
    /// reads it (H2-13.13).
    fn client_reads_reference(&mut self, frame: u8, sequence: u8) {
        let client = &mut self.client;
        let last_sequence = client.sequence;
        client.sequence = sequence;
        if client.build == NeedBuild::Cleared || last_sequence != sequence {
            client.reference_frame = frame;
            client.build = NeedBuild::NewSequence;
        } else {
            client.build = NeedBuild::Same;
        }
    }

    /// `SV_ReadClientMessage`'s `clc_frame` from the local client: `last_frame` and
    /// `last_sequence` from its reference frame and sequence, once it is signed on (H2-13.13).
    pub(crate) fn read_acknowledgement(&mut self) {
        if self.client.signon == ClientSignon::SignedOn {
            self.last_frame = self.client.reference_frame;
            self.last_sequence = self.client.sequence;
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// Hexen II's `SV_ModelIndex` of `name` not precached (H2-13.9): it prints
    /// `SV_ModelIndex: model %s not precached` and is 0.
    pub(super) fn hexen2_model_not_precached(&mut self, name: &[u8]) -> i32 {
        let mut line = b"SV_ModelIndex: model ".to_vec();
        line.extend_from_slice(name);
        line.extend_from_slice(b" not precached\n");
        self.server.console_out.extend_from_slice(&line);
        0
    }

    /// `dprintf` and `dprintv` (H2-4.15): prints `value` for a developer where the first
    /// parameter, the format, has its `%s`.
    ///
    /// # Errors
    ///
    /// As [`Self::con_dprintf`].
    pub(crate) fn hexen2_dprint_value(&mut self, value: &str) -> Result<(), RunError> {
        let format = self.string_text(self.vm.parm_raw(PARM0));
        let Some(at) = format.windows(2).position(|two| two == b"%s") else {
            return self.con_dprintf(&format);
        };
        let (before, rest) = format.split_at(at);
        let after = rest.get(2..).unwrap_or_default();
        self.con_dprintf(&[before, value.as_bytes(), after].concat())
    }

    /// `SV_GetLevelname` (H2-13.5): `(int)` of the world's float `message`, when it is from 1
    /// to `host_string_count`, names that line of `strings.txt`, counted from 1; otherwise
    /// the world's `netname`.
    pub(crate) fn hexen2_level_name(&self) -> Vec<u8> {
        let index = float_to_int(self.float(0, "message"));
        let strings = &self.server.builtins.engine().host_strings;
        let line = usize::try_from(index)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| strings.lines().nth(n));
        match line {
            Some(line) => line.to_vec(),
            None => self.string_text(self.entity_raw(0, "netname")),
        }
    }

    /// Hexen II's `SV_CreateBaseline` for edict `n` (H2-13.2): a client's slot has model 0 and
    /// its own colormap, another entity its model's index; the frame, skin, scale, drawflags
    /// and abslight are bytes, written to the signon after the colormap.
    pub(super) fn hexen2_baseline(&mut self, n: usize) -> Result<Baseline, RunError> {
        // `entnum > 0 && entnum <= svs.maxclients`
        let client = self
            .vm
            .machine_view()
            .edicts()
            .is_client(EdictNumber::new(n));
        let (colormap, modelindex) = if client {
            (i32::try_from(n).unwrap_or(0) & BYTE, 0)
        } else {
            let model = self.string_text(self.entity_raw(n, "model"));
            (0, self.model_index(&model)?)
        };
        let byte = |v: f32| float_to_int(v) & BYTE;
        let look = Hexen2Look {
            scale: double_to_int(f64::from(self.float(n, "scale")) * SCALE_STEPS) & BYTE,
            drawflags: byte(self.float(n, "drawflags")),
            abslight: double_to_int(f64::from(self.float(n, "abslight")) * ABSLIGHT_STEPS) & BYTE,
        };
        let baseline = Baseline {
            origin: self.vector(n, "origin").get(),
            angles: self.angles(n, "angles"),
            modelindex,
            frame: byte(self.float(n, "frame")),
            colormap,
            skin: byte(self.float(n, "skin")),
            effects: 0,
            alpha: EntAlpha::DEFAULT,
            scale: EntScale::DEFAULT,
            hexen2: look,
        };
        // H2-13.11: `memset (svent->baseline.ClearCount, 99, ...)`.
        let clearings = self.clearings(n);
        if let Some(kept) = self.server.messages.hexen2.baseline(n, clearings) {
            *kept = Hexen2Baseline {
                clearings,
                state: baseline,
                clear_counts: [BASELINE_CLEAR_COUNT; CLEAR_SLOTS],
            };
        }
        let signon = &mut self.server.messages.signon;
        signon.write_byte(SVC_SPAWNBASELINE);
        signon.write_short(i32::try_from(n).unwrap_or(0));
        signon.write_short(baseline.modelindex);
        for value in [
            baseline.frame,
            baseline.colormap,
            baseline.skin,
            look.scale,
            look.drawflags,
            look.abslight,
        ] {
            signon.write_byte(value);
        }
        for (o, a) in baseline.origin.into_iter().zip(baseline.angles) {
            signon.write_coord(o);
            signon.write_angle(a);
        }
        Ok(baseline)
    }

    /// How many times edict `n` has been cleared (H2-5.4).
    fn clearings(&self, n: usize) -> Clearings {
        self.vm
            .machine_view()
            .edicts()
            .clearings(EdictNumber::new(n))
            .unwrap_or_default()
    }

    /// `SV_PrepareClientEntities` (H2-13.10 to H2-13.13): client `id`'s frame and sequence
    /// moved on from what it acknowledged, `svc_reference`, an update of each edict that
    /// changed from the reference frame, or its baseline, and `svc_clear_edicts` with the
    /// edicts it no longer sees, into `msg`.
    ///
    /// # Errors
    ///
    /// `Invalid flags setting for class %s` for an edict sent with a flag in the top byte.
    #[expect(
        clippy::too_many_lines,
        reason = "SV_PrepareClientEntities' one loop, the bits then the bytes, reads best whole"
    )]
    pub(super) fn hexen2_entities(
        &mut self,
        id: ClientId,
        msg: &mut Message,
    ) -> Result<(), RunError> {
        let client = id.edict();
        let slot = id.slot();
        let Some(hexen2) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::Hexen2(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                })
        else {
            return Ok(());
        };
        let playerclass = hexen2.playerclass;
        let mut frames = core::mem::take(&mut hexen2.entities);
        self.advance_frames(&mut frames, slot);
        let sequence = i32::from(frames.current_sequence);
        let every = |name: &str| {
            let n = float_to_int(
                self.server
                    .builtins
                    .engine()
                    .cvars
                    .value(name)
                    .unwrap_or(0.0),
            );
            sequence.checked_rem(n) == Some(0)
        };
        let do_player = every("sv_update_player");
        let do_monsters = every("sv_update_monsters");
        let do_missiles = every("sv_update_missiles");
        let do_misc = every("sv_update_misc");
        let current = usize::from(frames.current_frame);
        let mut build = Vec::new();
        frames.last_frame = CLIENT_FRAME_RESET;
        msg.write_byte(SVC_REFERENCE);
        msg.write_byte(i32::from(frames.current_frame));
        msg.write_byte(sequence);
        frames.client_reads_reference(frames.current_frame, frames.current_sequence);
        let eye = if self.entity_raw(client, "cameramode") == 0 {
            self.vector(client, "origin") + self.vector(client, "view_ofs")
        } else {
            self.vector(self.entity(client, "cameramode"), "origin")
        };
        let pvs = self.server.messages.vis.fat_pvs(eye);
        let count = self.vm.machine_view().edicts().num_edicts();
        let [reference, ..] = &mut frames.frames;
        let mut position = 0;
        let mut removed = Vec::new();
        for e in 1..count {
            #[expect(
                clippy::float_cmp_const,
                reason = "spec H2-13.11: `ent->v.effects == EF_NODRAW` compares the float exactly"
            )]
            let mut remove = self.float(e, "effects") == EF_NODRAW;
            if !remove && e != client {
                remove = self.float(e, "modelindex") == 0.0
                    || self.string_text(self.entity_raw(e, "model")).is_empty()
                    || !self.server.collision.leafs_of(e).iter().any(|&leaf| {
                        usize::try_from(leaf).ok().is_some_and(|leaf| {
                            pvs.get(leaf >> BYTE_SHIFT)
                                .is_some_and(|byte| byte & (1 << (leaf & BIT_MASK)) != 0)
                        })
                    });
            }
            let flagtest = float_to_int(self.float(e, "flags"));
            let ignore = !remove
                && !if flagtest & FL_CLIENT != 0 {
                    do_player
                } else if flagtest & FL_MONSTER != 0 {
                    do_monsters
                } else if matches!(
                    self.movetype(e),
                    MoveType::FlyMissile | MoveType::BounceMissile | MoveType::Bounce
                ) {
                    do_missiles
                } else {
                    do_misc
                };
            while reference.get(position).is_some_and(|entry| e > entry.index) {
                position = position.saturating_add(1);
            }
            let found = reference.get_mut(position).filter(|entry| entry.index == e);
            if found.is_some() && remove {
                removed.push(e);
                continue;
            }
            if found.is_none() && (remove || ignore) {
                continue;
            }
            let clearings = self.clearings(e);
            let (base, clear_count) = self
                .server
                .messages
                .hexen2
                .baseline(e, clearings)
                .map_or_else(
                    || (Baseline::default(), 0),
                    |kept| {
                        (
                            kept.state,
                            kept.clear_counts.get(slot).copied().unwrap_or(0),
                        )
                    },
                );
            let found_in_list = found.is_some();
            let mut reference_entry = found.as_deref().copied().unwrap_or(EntityState2 {
                index: e,
                cleared: false,
                state: base,
            });
            if clear_count < CLEAR_LIMIT {
                // `memset(ref_ent, 0, sizeof(*ref_ent))`, the reference frame's own entry
                // when it is one.
                reference_entry = EntityState2 {
                    index: e,
                    ..EntityState2::default()
                };
                if let Some(entry) = found {
                    *entry = reference_entry;
                }
            }
            let mut set = reference_entry;
            let was = reference_entry.state;
            if ignore {
                build.push(set);
                continue;
            }
            let mut bits = 0;
            let origin = self.vector(e, "origin").get();
            let angles = self.angles(e, "angles");
            for (i, ((o, r), out)) in origin
                .into_iter()
                .zip(was.origin)
                .zip(&mut set.state.origin)
                .enumerate()
            {
                let miss = o - r;
                if f64::from(miss) < -ORIGIN_TOLERANCE || f64::from(miss) > ORIGIN_TOLERANCE {
                    bits |= U_ORIGIN1 << i;
                    *out = o;
                }
            }
            for ((bit, (a, r)), out) in [U_ANGLE1, U_ANGLE2, U_ANGLE3]
                .into_iter()
                .zip(angles.into_iter().zip(was.angles))
                .zip(&mut set.state.angles)
            {
                #[expect(
                    clippy::float_cmp,
                    reason = "spec H2-13.12: an angle is sent when it differs exactly"
                )]
                if a != r {
                    bits |= bit;
                    *out = a;
                }
            }
            if self.movetype(e) == MoveType::Step {
                bits |= U_NOLERP;
            }
            // A byte of the state against the float field, as C compares them.
            #[expect(
                clippy::float_cmp,
                reason = "spec H2-13.12: a byte field is sent when it differs from the float exactly"
            )]
            let differs = |kept: i32, value: f32| int_to_float(kept) != value;
            let byte = |value: f32| float_to_int(value) & BYTE;
            let colormap = self.float(e, "colormap");
            if differs(was.colormap, colormap) {
                bits |= U_COLORMAP;
                set.state.colormap = byte(colormap);
            }
            let skin = self.float(e, "skin");
            let drawflags = self.float(e, "drawflags");
            if differs(was.skin, skin) || differs(was.hexen2.drawflags, drawflags) {
                bits |= U_SKIN;
                set.state.skin = byte(skin);
                set.state.hexen2.drawflags = byte(drawflags);
            }
            let frame = self.float(e, "frame");
            if differs(was.frame, frame) {
                bits |= U_FRAME;
                set.state.frame = byte(frame);
            }
            let effects = self.float(e, "effects");
            if differs(was.effects, effects) {
                bits |= U_EFFECTS;
                set.state.effects = byte(effects);
            }
            if flagtest & INVALID_FLAGS != 0 {
                let class = self.string_text(self.entity_raw(e, "classname"));
                let message = format!(
                    "Invalid flags setting for class {}",
                    String::from_utf8_lossy(&class)
                );
                return Err(self.vm.run_error(qc_vm::ErrorKind::Builtin { message }));
            }
            let mut model = float_to_int(self.float(e, "modelindex"));
            let model_string = self.entity_raw(e, "model");
            if flagtest & FL_CLASS_DEPENDENT != 0 && model_string != 0 {
                let mut name = self.string_text(model_string);
                let digit = float_to_int(playerclass + CLASS_DIGIT) & BYTE;
                if let Some(at) = name
                    .len()
                    .checked_sub(CLASS_DIGIT_FROM_END)
                    .and_then(|at| name.get_mut(at))
                {
                    *at = u8::try_from(digit).unwrap_or(0);
                }
                model = self.model_index(&name)?;
            }
            if was.modelindex != model {
                bits |= U_MODEL;
                set.state.modelindex = i32::from(i16::from_le_bytes([
                    model.to_le_bytes()[0],
                    model.to_le_bytes()[1],
                ]));
            }
            let scale = double_to_int(f64::from(self.float(e, "scale")) * SCALE_STEPS) & BYTE;
            let abslight =
                double_to_int(f64::from(self.float(e, "abslight")) * ABSLIGHT_STEPS) & BYTE;
            if was.hexen2.scale != scale || was.hexen2.abslight != abslight {
                bits |= U_SCALE;
                set.state.hexen2.scale = scale;
                set.state.hexen2.abslight = abslight;
            }
            if clear_count < CLEAR_LIMIT {
                bits |= U_CLEAR_ENT;
                set.cleared = true;
            }
            build.push(set);
            if bits == 0 && found_in_list {
                if build.len() >= MAX_CLIENT_STATES {
                    break;
                }
                continue;
            }
            if e >= LONG_ENTITY {
                bits |= U_LONGENTITY;
            }
            if bits >= SECOND_BYTE {
                bits |= U_MOREBITS;
            }
            if bits >= THIRD_BYTE {
                bits |= U_MOREBITS2;
            }
            frames.client.signon = ClientSignon::SignedOn;
            msg.write_byte(bits | U_SIGNAL);
            if bits & U_MOREBITS != 0 {
                msg.write_byte(bits >> BYTE_BITS);
            }
            if bits & U_MOREBITS2 != 0 {
                msg.write_byte(bits >> (BYTE_BITS * 2));
            }
            let number = i32::try_from(e).unwrap_or(0);
            if bits & U_LONGENTITY != 0 {
                msg.write_short(number);
            } else {
                msg.write_byte(number);
            }
            if bits & U_MODEL != 0 {
                msg.write_short(model);
            }
            if bits & U_FRAME != 0 {
                msg.write_byte(float_to_int(frame));
            }
            if bits & U_COLORMAP != 0 {
                msg.write_byte(float_to_int(colormap));
            }
            if bits & U_SKIN != 0 {
                msg.write_byte(float_to_int(skin));
                msg.write_byte(float_to_int(drawflags));
            }
            if bits & U_EFFECTS != 0 {
                msg.write_byte(float_to_int(effects));
            }
            for (i, (o, a)) in origin.into_iter().zip(angles).enumerate() {
                if bits & (U_ORIGIN1 << i) != 0 {
                    msg.write_coord(o);
                }
                let angle_bit = [U_ANGLE1, U_ANGLE2, U_ANGLE3].get(i).copied().unwrap_or(0);
                if bits & angle_bit != 0 {
                    msg.write_angle(a);
                }
            }
            if bits & U_SCALE != 0 {
                msg.write_byte(scale);
                msg.write_byte(abslight);
            }
            if build.len() >= MAX_CLIENT_STATES {
                break;
            }
        }
        msg.write_byte(SVC_CLEAR_EDICTS);
        msg.write_byte(i32::try_from(removed.len()).unwrap_or(0));
        for e in removed {
            msg.write_short(i32::try_from(e).unwrap_or(0));
        }
        if let Some(kept) = frames.frames.get_mut(current) {
            *kept = build;
        }
        if let Some(hexen2) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::Hexen2(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                })
        {
            hexen2.entities = frames;
        }
        Ok(())
    }

    /// `SV_PrepareClientEntities`' first step (H2-13.10): the client's frame and sequence
    /// moved on from the frame it acknowledged; a valid one becomes the reference, and each
    /// edict it sent cleared counts towards being sent whole for slot `slot`.
    fn advance_frames(&mut self, frames: &mut EntityFrames, slot: usize) {
        let next_frame = frames.current_frame.saturating_add(1).min(FRAME_TOO_LATE);
        if frames.last_sequence != frames.current_sequence {
            frames.current_frame = next_frame;
        } else if matches!(frames.last_frame, CLIENT_FRAME_INIT | 0 | FRAME_TOO_LATE) {
            frames.current_frame = 1;
            frames.current_sequence = frames.current_sequence.wrapping_add(1);
        } else if (1..=frames.current_frame).contains(&frames.last_frame) {
            let acknowledged = frames
                .frames
                .get(usize::from(frames.last_frame))
                .cloned()
                .unwrap_or_default();
            let [reference, ..] = &mut frames.frames;
            *reference = acknowledged;
            for entry in reference.iter_mut().filter(|entry| entry.cleared) {
                let clearings = self.clearings(entry.index);
                let Some(count) = self
                    .server
                    .messages
                    .hexen2
                    .baseline(entry.index, clearings)
                    .and_then(|kept| kept.clear_counts.get_mut(slot))
                else {
                    continue;
                };
                if *count < CLEAR_LIMIT {
                    *count = count.saturating_add(1);
                } else if *count == CLEAR_LIMIT {
                    *count = CLEARED_FOR_GOOD;
                    entry.cleared = false;
                }
            }
            frames.current_frame = 1;
            frames.current_sequence = frames.current_sequence.wrapping_add(1);
        } else {
            frames.current_frame = next_frame;
        }
    }
}
