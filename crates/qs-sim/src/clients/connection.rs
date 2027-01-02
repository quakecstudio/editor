// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_nchan.c, ClientReliableCheckBlock, ClientReliable_FinishWrite
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_CalcPing
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_SendClientMessages
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteClientMessage
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_input.c, CL_SendCmd

//! A QuakeWorld client slot's connection (`docs/spec/quakeworld.md`, QW-12): `client_t`'s
//! `state` as a state machine, and what a slot in use keeps of its link with its client, the
//! two ends of the network channel, the reliable message's backbuffers, the datagram and the
//! frames a ping is measured from.

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use crate::messages::EntityState;
use crate::pmove::MoveCmd;

pub(crate) use self::address::Datagram;
pub use self::address::NetAdr;
pub(crate) use self::netchan::{LOOPBACK_MTU, MAX_MSGLEN, Msg, OnOverflow, SizeBuf, SizeError};
pub use self::netchan::{Netchan, Show, Shown, Side};

mod address;
mod netchan;

/// `UPDATE_BACKUP`, the frames a client keeps, indexed by sequence `& UPDATE_MASK`.
pub(crate) const UPDATE_BACKUP: usize = 64;
/// `UPDATE_MASK`.
const UPDATE_MASK: u32 = 63;
/// `MAX_BACK_BUFFERS`, the backbuffers a reliable message may wait in.
const MAX_BACK_BUFFERS: usize = 4;
/// FTEQW's `MAX_BACK_BUFFERS`.
const LOOPBACK_BACK_BUFFERS: usize = 16;
/// `MAX_CL_STATS`, the stats the server sends a client.
pub(crate) const MAX_CL_STATS: usize = 32;
/// `SV_CalcPing`'s answer for a client none of whose frames has a ping.
pub(crate) const NO_PING: i32 = 9999;
/// Milliseconds in a second, `return ping*1000;`.
const MS_PER_SECOND: f32 = 1000.0;
/// `frames[...].ping_time = -1`: a frame sent and not yet acknowledged.
const PING_UNANSWERED: f32 = -1.0;

/// A client slot's connection, `client_t`'s `state` (QW-12.1): free, or in use with a link
/// to its client.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Connection {
    /// `cs_free`: no client, nothing kept.
    #[default]
    Free,
    /// `cs_connected`, `cs_spawned` or `cs_zombie`.
    InUse {
        /// Which of the three.
        phase: Phase,
        /// The link to its client.
        link: Box<Link>,
    },
}

/// Where a slot in use is (QW-12.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    /// `cs_connected`: signing on, sent its reliable message alone.
    Connected,
    /// `cs_spawned`: in the game, sent datagrams.
    Spawned,
    /// `cs_zombie`: dropped, its slot held until `zombietime` has passed since `since`,
    /// `connection_started`.
    Zombie {
        /// The `realtime` it was dropped.
        since: f64,
    },
}

impl Connection {
    /// `SVC_DirectConnect` (QW-12.1): `cs_connected` at `realtime` with a new link to the
    /// client at `address` with `qport`, both ends of its channel set up, as the client sets up
    /// its own on the server's answer.
    pub(crate) fn connect(address: NetAdr, qport: u16, realtime: f64) -> Self {
        Self::InUse {
            phase: Phase::Connected,
            link: Box::new(Link::setup(address, qport, realtime)),
        }
    }

    /// `SV_Begin_f`'s `host_client->state = cs_spawned;`: a connected slot spawns.
    pub(crate) fn begin(&mut self) {
        if let Self::InUse { phase, .. } = self
            && *phase == Phase::Connected
        {
            *phase = Phase::Spawned;
        }
    }

    /// `SV_SaveSpawnparms`' "needs to reconnect", `host_client->state = cs_connected;`: a
    /// spawned slot signs on again on the next level, its link kept (QW-22.3).
    pub(crate) fn reconnect(&mut self) {
        if let Self::InUse { phase, .. } = self
            && *phase == Phase::Spawned
        {
            *phase = Phase::Connected;
        }
    }

    /// `SV_DropClient`'s `drop->state = cs_zombie; drop->connection_started = realtime;`: the
    /// link is kept, so the `svc_disconnect` written to it is sent.
    pub(crate) fn drop_at(&mut self, realtime: f64) {
        if let Self::InUse { phase, .. } = self {
            *phase = Phase::Zombie { since: realtime };
        }
    }

    /// `SV_CheckTimeouts`' `cl->state = cs_free;` for a zombie dropped `zombietime` or more
    /// before `realtime`.
    pub(crate) fn free_zombie(&mut self, realtime: f64, zombietime: f64) {
        if let Self::InUse {
            phase: Phase::Zombie { since },
            ..
        } = *self
            && realtime - since > zombietime
        {
            *self = Self::Free;
        }
    }

    /// `state >= cs_connected`: connected or spawned, not a zombie.
    pub(crate) const fn is_active(&self) -> bool {
        matches!(
            self,
            Self::InUse {
                phase: Phase::Connected | Phase::Spawned,
                ..
            }
        )
    }

    /// `state == cs_spawned`.
    pub(crate) const fn is_spawned(&self) -> bool {
        matches!(
            self,
            Self::InUse {
                phase: Phase::Spawned,
                ..
            }
        )
    }

    /// `state != cs_free`: zombies included.
    pub(crate) const fn is_in_use(&self) -> bool {
        matches!(self, Self::InUse { .. })
    }

    /// The phase of a slot in use.
    pub(crate) const fn phase(&self) -> Option<Phase> {
        match self {
            Self::Free => None,
            Self::InUse { phase, .. } => Some(*phase),
        }
    }

    /// The link of a slot in use.
    pub(crate) fn link(&self) -> Option<&Link> {
        match self {
            Self::Free => None,
            Self::InUse { link, .. } => Some(link),
        }
    }

    /// The link of a slot in use, to change.
    pub(crate) fn link_mut(&mut self) -> Option<&mut Link> {
        match self {
            Self::Free => None,
            Self::InUse { link, .. } => Some(link),
        }
    }
}

/// `client_frame_t` (QW-12.7, QW-13.6): when the packet of a sequence was sent, how long it
/// took to be acknowledged, and the entities it carried.
#[derive(Clone, Debug, Default, PartialEq)]
struct Frame {
    /// `senttime`, a double.
    senttime: f64,
    /// `ping_time`, a float: -1 until acknowledged.
    ping_time: f32,
    /// `entities`, the packet entities sent with it.
    entities: Vec<EntityState>,
}

/// What a slot in use keeps of the link with its client (QW-12).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    /// `netchan`, the server's end.
    pub(crate) netchan: Netchan,
    /// The client's end, the client the simulation plays as the oracle's client does: it sends
    /// a packet every frame and reads the server's at the end of it.
    pub(crate) client: Netchan,
    /// `backbuf` and `backbuf_size`: the reliable writes that did not fit in the message, oldest
    /// first, the last the one written to.
    backbufs: Vec<SizeBuf>,
    /// How many backbuffers there may be.
    most_backbufs: usize,
    /// `datagram`, the unreliable messages for the next datagram.
    pub(crate) datagram: SizeBuf,
    frames: [Frame; UPDATE_BACKUP],
    /// `send_message`: a packet was read this frame, so one is sent back.
    pub(crate) send_message: bool,
    /// `chokecount`, the packets the rate choke held back since the last datagram.
    pub(crate) chokecount: i32,
    /// `stats`, as last sent.
    pub(crate) stats: [i32; MAX_CL_STATS],
    /// `sendinfo`: the client's details go to everyone with the next messages.
    pub(crate) sendinfo: bool,
    /// `localtime`, `sv.time` when its last packet was read.
    pub(crate) localtime: f64,
    /// `delta_sequence`, the frame the client's last packet asked the entities as a delta
    /// from, `clc_delta`'s byte; `None` for `-1` (QW-13.6).
    pub(crate) delta_sequence: Option<u8>,
    /// The client's `cmds`, its command of each of its last sequences, indexed by sequence `&
    /// UPDATE_MASK` (QW-11.5).
    client_cmds: [MoveCmd; UPDATE_BACKUP],
    /// Whose packets the link carries.
    pub(crate) driver: Driver,
    /// `netchan.qport`, the qport the client connected with (QW-21.4).
    pub(crate) qport: u16,
}

/// Who sends a link's client packets (QW-14.9).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Driver {
    /// The world's own client, [`Link::client`], which plays the oracle's (QW-11.1, QW-13.1):
    /// the differential's routes and the bots the host drives.
    Modelled,
    /// A client outside the world, the preview host's own: the packets it sent, which the next
    /// frame reads, oldest first; the packets it is sent go to it as they are.
    Outside {
        /// The packets not yet read.
        packets: Vec<Vec<u8>>,
    },
    /// No one, in a copy of the game to try moves in (NAV-3.6): the slot's own commands are run as the
    /// packets that bring them would be, and nothing is sent back.
    Tried(Pace),
}

/// When the commands of a client in a copy to try moves in are run (NAV-3.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pace {
    /// Each in the frame that it is made for.
    EachFrame,
    /// As a client outside the world sends them: one lasts for several frames, by the `rate` that it keeps
    /// to, and the server reads it in the frame after.
    AsSent {
        /// The command sent and not read yet.
        sent: Option<MoveCmd>,
        /// How long ago the last was sent, and how long each lasts, in seconds.
        ago: f64,
        lasts: f64,
    },
}

impl Pace {
    /// The command that a frame of `frametime` runs, when `made` is the one that the client asks for in it.
    pub(crate) fn runs(
        &mut self,
        frametime: f64,
        made: impl Fn(f64) -> MoveCmd,
    ) -> Option<MoveCmd> {
        match self {
            Self::EachFrame => Some(made(frametime)),
            Self::AsSent { sent, ago, lasts } => {
                let read = sent.take();
                *ago += frametime;
                // Half a frame early or late is the same frame, as a command's time is in whole milliseconds.
                if *ago + frametime / 2.0 >= *lasts {
                    *sent = Some(made(*ago));
                    *ago = 0.0;
                }
                read
            }
        }
    }
}

impl Link {
    /// The link `SVC_DirectConnect` makes: `memset (newcl, 0, sizeof(client_t));`, each end's
    /// `Netchan_Setup`, a datagram that may overflow and `sendinfo` set.
    fn setup(remote_address: NetAdr, qport: u16, realtime: f64) -> Self {
        Self {
            netchan: Netchan::setup(Side::Server, remote_address, realtime),
            client: Netchan::setup(
                Side::Client {
                    qport: i32::from(qport),
                },
                NetAdr::SERVER,
                realtime,
            ),
            backbufs: Vec::new(),
            most_backbufs: MAX_BACK_BUFFERS,
            datagram: SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear),
            frames: core::array::from_fn(|_| Frame::default()),
            send_message: false,
            chokecount: 0,
            stats: [0; MAX_CL_STATS],
            sendinfo: true,
            localtime: 0.0,
            delta_sequence: None,
            client_cmds: [MoveCmd::default(); UPDATE_BACKUP],
            driver: Driver::Modelled,
            qport,
        }
    }

    /// Has the link go over FTEQW's loopback (FTENET-6.1).
    pub(crate) fn loop_back(&mut self) {
        self.netchan.loop_back();
        self.client.loop_back();
        self.datagram = SizeBuf::new(LOOPBACK_MTU, OnOverflow::Clear);
        self.most_backbufs = LOOPBACK_BACK_BUFFERS;
    }

    /// `CL_SendCmd`'s commands (QW-11.5): `cmd` kept as the client's command of its next
    /// sequence, then the commands of the sequences two and one before it and its own, with that
    /// sequence, `seq_hash = cls.netchan.outgoing_sequence;`.
    pub(crate) fn send_cmd(&mut self, cmd: MoveCmd) -> ([MoveCmd; 3], u32) {
        let sequence = self.client.outgoing_sequence;
        let at =
            |back: u32| usize::try_from(sequence.wrapping_sub(back) & UPDATE_MASK).unwrap_or(0);
        if let Some(slot) = self.client_cmds.get_mut(at(0)) {
            *slot = cmd;
        }
        let cmd = |back| self.client_cmds.get(at(back)).copied().unwrap_or_default();
        ([cmd(2), cmd(1), cmd(0)], sequence)
    }

    /// Whether reliable messages wait in a backbuffer, `num_backbuf>0`.
    pub(crate) const fn is_backed_up(&self) -> bool {
        !self.backbufs.is_empty()
    }

    /// `ClientReliableCheckBlock (cl, maxsize)` (QW-12.6): a write of up to `maxsize` bytes
    /// that might not fit in the message goes to a backbuffer, a new one when the last might
    /// not take it; past the last there may be the message is marked overflowed, which drops the
    /// client.
    pub(crate) fn check_block(&mut self, maxsize: usize) {
        let message = &self.netchan.message;
        // `cursize > maxsize - size - 1`, without the int going below 0.
        let might_overflow =
            |buf: &SizeBuf| buf.len().saturating_add(maxsize).saturating_add(1) > buf.max();
        if self.backbufs.is_empty() && !might_overflow(message) {
            return;
        }
        if self.backbufs.is_empty() {
            self.backbufs
                .push(SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear));
        }
        let full = self.backbufs.len() == self.most_backbufs;
        let Some(last) = self.backbufs.last_mut() else {
            return;
        };
        if !might_overflow(last) {
            return;
        }
        if full {
            // "don't overflow without allowoverflow set": `backbuf.cursize = 0;`.
            last.empty();
            self.netchan.message.mark_overflowed();
            return;
        }
        self.backbufs
            .push(SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear));
    }

    /// `ClientReliableWrite_*` of `bytes` (QW-12.6): to the last backbuffer when there is
    /// one, whose overflow marks the message overflowed, `ClientReliable_FinishWrite`; else to
    /// the message.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s, for a backbuffer a move left unable to overflow.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), SizeError> {
        match self.backbufs.last_mut() {
            Some(last) => {
                last.write(bytes)?;
                if last.overflowed() {
                    self.netchan.message.mark_overflowed();
                }
                Ok(())
            }
            None => self.netchan.message.write(bytes),
        }
    }

    /// `ClientReliableWrite_Begin (cl, c, maxsize)` and the writes after it, `bytes` in all.
    ///
    /// # Errors
    ///
    /// As [`Link::write`].
    pub(crate) fn block(&mut self, maxsize: usize, bytes: &[u8]) -> Result<(), SizeError> {
        self.check_block(maxsize);
        self.write(bytes)
    }

    /// The signon replies' `if (host_client->num_backbuf) { ... host_client->num_backbuf = 0;
    /// SZ_Clear(&host_client->netchan.message); }`.
    pub(crate) fn drop_backbufs(&mut self) {
        if !self.backbufs.is_empty() {
            self.backbufs.clear();
            self.netchan.message.clear();
        }
    }

    /// `SV_SendClientMessages`' backbuffer move (QW-12.6): the oldest goes into the message
    /// when it fits, `cursize + backbuf_size[0] < maxsize`, and the last left is written to
    /// again as `memset` leaves it.
    pub(crate) fn move_backbuf(&mut self) {
        let Some(first) = self.backbufs.first() else {
            return;
        };
        let message = &mut self.netchan.message;
        if message.len().saturating_add(first.len()) >= message.max() {
            return;
        }
        // It fits, so the write cannot fail.
        let _fits = message.write(first.data());
        self.backbufs.remove(0);
        if let Some(last) = self.backbufs.pop() {
            self.backbufs.push(last.after_memset());
        }
    }

    /// `SV_ExecuteClientMessage`'s start (QW-12.7) at `realtime` and `sv_time`: the ping of the
    /// frame the client acknowledged, the reply's sequence the client's, or no reply when the
    /// sequences have slipped, then the reply's frame stamped and no delta asked for yet.
    pub(crate) fn read_packet(&mut self, realtime: f64, sv_time: f64) {
        let acknowledged = self.netchan.incoming_acknowledged;
        if let Some(frame) = self.frame_mut(acknowledged) {
            frame.ping_time = double_to_float(realtime - frame.senttime);
        }
        if self.netchan.incoming_sequence >= self.netchan.outgoing_sequence {
            self.netchan.outgoing_sequence = self.netchan.incoming_sequence;
        } else {
            // "don't reply, sequences have slipped"
            self.send_message = false;
        }
        let outgoing = self.netchan.outgoing_sequence;
        if let Some(frame) = self.frame_mut(outgoing) {
            frame.senttime = realtime;
            frame.ping_time = PING_UNANSWERED;
        }
        self.localtime = sv_time;
        // "no delta unless requested"
        self.delta_sequence = None;
    }

    /// `SV_CalcPing` (QW-12.7): the mean of the frames' ping times above 0, in milliseconds,
    /// truncated; [`NO_PING`] when none is.
    pub(crate) fn ping(&self) -> i32 {
        let mut ping = 0.0_f32;
        let mut count = 0_i32;
        for frame in &self.frames {
            if frame.ping_time > 0.0 {
                ping += frame.ping_time;
                count = count.saturating_add(1);
            }
        }
        if count == 0 {
            return NO_PING;
        }
        ping /= int_to_float(count);
        float_to_int(ping * MS_PER_SECOND)
    }

    /// The pace at which the link's commands are run at `sv_time`, when `last` is the one run last
    /// (NAV-3.6).
    pub(crate) fn pace(&self, last: MoveCmd, sv_time: f64) -> Pace {
        match &self.driver {
            Driver::Modelled => Pace::EachFrame,
            Driver::Outside { packets } => Pace::AsSent {
                sent: (!packets.is_empty()).then_some(last),
                ago: if packets.is_empty() {
                    sv_time - self.localtime
                } else {
                    0.0
                },
                lasts: f64::from(last.lasts()),
            },
            Driver::Tried(pace) => *pace,
        }
    }

    /// The entities sent with the packet of `sequence`'s frame (QW-13.6).
    pub(crate) fn frame_entities(&self, sequence: u32) -> &[EntityState] {
        usize::try_from(sequence & UPDATE_MASK)
            .ok()
            .and_then(|n| self.frames.get(n))
            .map_or(&[], |frame| frame.entities.as_slice())
    }

    /// `SV_WriteEntitiesToClient`'s `pack = &frame->entities;`: the entities of `sequence`'s
    /// frame (QW-13.6).
    pub(crate) fn set_frame_entities(&mut self, sequence: u32, entities: Vec<EntityState>) {
        if let Some(frame) = self.frame_mut(sequence) {
            frame.entities = entities;
        }
    }

    fn frame_mut(&mut self, sequence: u32) -> Option<&mut Frame> {
        usize::try_from(sequence & UPDATE_MASK)
            .ok()
            .and_then(|n| self.frames.get_mut(n))
    }
}

#[cfg(test)]
mod tests;
