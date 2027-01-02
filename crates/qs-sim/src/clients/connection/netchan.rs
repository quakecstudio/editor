// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/net_chan.c, Netchan_Init, Netchan_Setup, Netchan_CanPacket, Netchan_CanReliable, Netchan_Transmit, Netchan_Process
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, SZ_Clear, SZ_GetSpace, SZ_Write, MSG_WriteChar, MSG_WriteByte, MSG_WriteShort, MSG_WriteLong, MSG_WriteFloat, MSG_WriteString, MSG_WriteCoord, MSG_WriteAngle

//! QuakeWorld's network channel (`docs/spec/quakeworld.md`, QW-12): the sequenced packets
//! between the server and a client, the reliable message each side resends until it is
//! acknowledged, and the rate choke that decides when the server may send; and `sizebuf_t`
//! with QuakeWorld's `MSG_Write*`, which every message is written with.

use qc_vm::convert::{double_to_float, float_to_int};

use super::address::NetAdr;

/// `MAX_MSGLEN` and `MAX_DATAGRAM`, the size of a message buffer (QW-3.10).
pub(crate) const MAX_MSGLEN: usize = 1450;
/// `PACKET_HEADER`, the two sequence words before a packet's messages.
const PACKET_HEADER: usize = 8;
/// A client's packet header as the server reads it: the two words and `cls.qport`, a short.
const CLIENT_PACKET_HEADER: usize = PACKET_HEADER + 2;
/// The bytes of a long and a float.
const LONG: usize = 4;
/// `MAX_BACKUP`, the packets the choke lets wait: `cleartime < realtime + MAX_BACKUP*rate`.
const MAX_BACKUP: f32 = 200.0;
/// `1.0/2500`, `Netchan_Setup`'s rate: the seconds a byte takes.
pub(crate) const SETUP_RATE: f32 = 1.0 / 2500.0;
/// A sequence word's top bit, the reliable flag: `send_reliable<<31`.
const RELIABLE_BIT: u32 = 1 << 31;
/// `MSG_WriteCoord`'s steps per unit, `(int)(f*8)`.
const COORD_STEPS: f32 = 8.0;
/// `MSG_WriteAngle`'s steps per turn, `(int)(f*256/360) & 255`.
const ANGLE_STEPS: f32 = 256.0;
/// A turn in degrees.
const FULL_TURN: f32 = 360.0;
/// `& 255`.
const BYTE_MASK: i32 = 0xff;
/// `OLD_AVG`, the weight of a rolling average's old total: "`total = oldtotal*OLD_AVG +
/// new*(1-OLD_AVG)`".
const OLD_AVG: f64 = 0.99;

/// Why a write to a [`SizeBuf`] failed, as `SZ_GetSpace` fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeError {
    /// `Sys_Error ("SZ_GetSpace: overflow without allowoverflow set (%d)", buf->maxsize);`.
    Full,
    /// `Sys_Error ("SZ_GetSpace: %i is > full buffer size", length);`.
    Larger,
}

/// Whether a buffer may overflow: `allowoverflow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnOverflow {
    /// It empties and is marked `overflowed`.
    Clear,
    /// The write fails.
    Fail,
}

/// A `sizebuf_t` (QW-12.5): the bytes written, up to its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SizeBuf {
    data: Vec<u8>,
    maxsize: usize,
    on_overflow: OnOverflow,
    overflowed: bool,
}

impl SizeBuf {
    /// An empty buffer of `maxsize` bytes.
    pub(crate) const fn new(maxsize: usize, on_overflow: OnOverflow) -> Self {
        Self {
            data: Vec::new(),
            maxsize,
            on_overflow,
            overflowed: false,
        }
    }

    /// `cursize`.
    pub(crate) const fn len(&self) -> usize {
        self.data.len()
    }

    /// `maxsize`.
    pub(crate) const fn max(&self) -> usize {
        self.maxsize
    }

    /// The bytes written, `data` up to `cursize`.
    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }

    /// `overflowed`.
    pub(crate) const fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// `SZ_Clear`: empty and no longer overflowed.
    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.overflowed = false;
    }

    /// `cursize = 0` alone: empty, `overflowed` and `allowoverflow` kept.
    pub(crate) fn empty(&mut self) {
        self.data.clear();
    }

    /// `overflowed = true`, as a backbuffer's overflow and the last backbuffer mark a client's
    /// message (QW-12.6).
    pub(crate) const fn mark_overflowed(&mut self) {
        self.overflowed = true;
    }

    /// The buffer after `memset (&c->backbuf, 0, sizeof(c->backbuf))` with its data and size
    /// put back: what it holds kept, no longer overflowed, and no longer allowed to overflow
    /// (QW-12.6).
    #[must_use]
    pub(crate) fn after_memset(self) -> Self {
        Self {
            on_overflow: OnOverflow::Fail,
            overflowed: false,
            ..self
        }
    }

    /// `SZ_Write (buf, data, length)`, `SZ_GetSpace` then the copy: `bytes` appended, or for
    /// a buffer that may overflow and has no room, emptied, marked overflowed, then `bytes`.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s two `Sys_Error`s, with nothing written.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<(), SizeError> {
        if self.data.len().saturating_add(bytes.len()) > self.maxsize {
            if self.on_overflow == OnOverflow::Fail {
                return Err(SizeError::Full);
            }
            if bytes.len() > self.maxsize {
                return Err(SizeError::Larger);
            }
            self.clear();
            self.overflowed = true;
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }
}

/// A message being written, the `MSG_Write*` of one message before it goes into a buffer with
/// one `SZ_Write`: each message the server sends is written whole, which only changes what an
/// overflowed buffer holds, and that is never sent (QW-12.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Msg(Vec<u8>);

impl Msg {
    /// A message starting with the byte `svc`.
    #[must_use]
    pub(crate) fn of(svc: u8) -> Self {
        Self(vec![svc])
    }

    /// The bytes written.
    #[must_use]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The bytes written, the message used up.
    #[must_use]
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// `cursize`.
    #[must_use]
    pub(crate) const fn len(&self) -> usize {
        self.0.len()
    }

    /// `SZ_Write` of `bytes` as they are.
    #[must_use]
    pub(crate) fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// `MSG_WriteByte` and `MSG_WriteChar`: the low 8 bits.
    #[must_use]
    pub(crate) fn byte(mut self, c: i32) -> Self {
        let [low, ..] = c.to_le_bytes();
        self.0.push(low);
        self
    }

    /// `MSG_WriteShort`: `c&0xff` then `c>>8`, the low 16 bits.
    #[must_use]
    pub(crate) fn short(mut self, c: i32) -> Self {
        let [a, b, ..] = c.to_le_bytes();
        self.0.extend([a, b]);
        self
    }

    /// `MSG_WriteLong`: all 32 bits, little-endian.
    #[must_use]
    pub(crate) fn long(mut self, c: i32) -> Self {
        self.0.extend(c.to_le_bytes());
        self
    }

    /// `MSG_WriteFloat`: the float's bytes, little-endian.
    #[must_use]
    pub(crate) fn float(mut self, f: f32) -> Self {
        self.0.extend(f.to_le_bytes());
        self
    }

    /// `MSG_WriteString`: the text up to its first NUL, and the NUL.
    #[must_use]
    pub(crate) fn string(mut self, text: &[u8]) -> Self {
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        self.0
            .extend_from_slice(text.get(..end).unwrap_or_default());
        self.0.push(0);
        self
    }

    /// QuakeWorld's `MSG_WriteCoord`, `MSG_WriteShort (sb, (int)(f*8));`.
    #[must_use]
    pub(crate) fn coord(self, f: f32) -> Self {
        self.short(float_to_int(f * COORD_STEPS))
    }

    /// QuakeWorld's `MSG_WriteAngle`, `MSG_WriteByte (sb, (int)(f*256/360) & 255);`: the
    /// angle is scaled before it is made an int, unlike WinQuake's (QW-12.8).
    #[must_use]
    pub(crate) fn angle(self, f: f32) -> Self {
        self.byte(float_to_int(f * ANGLE_STEPS / FULL_TURN) & BYTE_MASK)
    }
}

/// A reliable sequence bit, `reliable_sequence` and its kin, toggled by `^= 1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Parity {
    /// 0.
    #[default]
    Even,
    /// 1.
    Odd,
}

impl Parity {
    /// `^= 1`.
    #[must_use]
    pub(crate) const fn flipped(self) -> Self {
        match self {
            Self::Even => Self::Odd,
            Self::Odd => Self::Even,
        }
    }

    /// The bit, 0 or 1, as `%i` prints it.
    const fn bit(self) -> u8 {
        match self {
            Self::Even => 0,
            Self::Odd => 1,
        }
    }

    /// The bit as a sequence word's top bit.
    const fn top_bit(self) -> u32 {
        match self {
            Self::Even => 0,
            Self::Odd => RELIABLE_BIT,
        }
    }

    /// The top bit of a sequence word.
    const fn of_word(word: u32) -> Self {
        if word & RELIABLE_BIT == 0 {
            Self::Even
        } else {
            Self::Odd
        }
    }
}

/// Which end of the link a channel is, which decides whether its packets carry the qport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The server's end, built `SERVERONLY`: it reads a qport after the header.
    Server,
    /// A client's end: it writes `cls.qport` after the header, `MSG_WriteShort (&send,
    /// cls.qport);`.
    Client {
        /// `cls.qport`.
        qport: i32,
    },
}

impl Side {
    /// The bytes before a packet's messages, the header and a client's qport.
    const fn header(self) -> usize {
        match self {
            Self::Server => CLIENT_PACKET_HEADER,
            Self::Client { .. } => PACKET_HEADER,
        }
    }
}

/// What the packets of a channel go over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Network,
    /// The same computer, under FTEQW: packets are long, and none waits (FTENET-6.1).
    Loopback,
}

/// How much of a packet over FTEQW's loopback is messages: `MAX_UDP_PACKET`, 8192, without the
/// header and the two bytes that say which part of a packet it is.
pub(crate) const LOOPBACK_MTU: usize = 8182;

/// `netchan_t` (QW-12.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Netchan {
    side: Side,
    route: Route,
    /// `incoming_sequence`, the last sequence read.
    pub(crate) incoming_sequence: u32,
    /// `incoming_acknowledged`, the last of ours the other side read.
    pub(crate) incoming_acknowledged: u32,
    incoming_reliable_acknowledged: Parity,
    incoming_reliable_sequence: Parity,
    /// `outgoing_sequence`, the next sequence sent.
    pub(crate) outgoing_sequence: u32,
    reliable_sequence: Parity,
    last_reliable_sequence: u32,
    /// `net_drop`, the packets missed before the last one read.
    pub(crate) drop: u32,
    /// `message`, the reliable message being written.
    pub(crate) message: SizeBuf,
    /// `reliable_buf` up to `reliable_length`, the reliable message sent and not yet
    /// acknowledged; empty for a `reliable_length` of 0.
    reliable: Vec<u8>,
    /// `cleartime`, when the choke lets the next packet go.
    pub(crate) cleartime: f64,
    /// `rate`, the seconds a byte takes.
    pub(crate) rate: f32,
    /// `remote_address`, where its packets go and come from.
    pub(crate) remote_address: NetAdr,
    /// `last_received`, the `realtime` it was set up or last read a packet, a float (QW-12.9).
    pub(crate) last_received: f32,
    /// `frame_latency`, the rolling average of the packets sent and not yet acknowledged.
    frame_latency: f32,
    /// `frame_rate`, the rolling average of the seconds between packets read.
    pub(crate) frame_rate: f32,
    /// `drop_count`, the packets read after a gap.
    pub(crate) drop_count: i32,
    /// `good_count`, the packets read.
    good_count: i32,
    /// What `showpackets`, `showdrop` and an overflow printed since [`Netchan::take_printed`],
    /// the program's `Con_Printf`s.
    printed: Vec<u8>,
}

/// Whether a channel prints a kind of its packets: a setting's value other than 0, as `if
/// (showpackets.value)` reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    /// 0.
    #[default]
    Off,
    /// Any other value.
    On,
}

impl Show {
    /// `if (cvar.value)` of a setting's `value`.
    #[must_use]
    pub fn of(value: f32) -> Self {
        if value == 0.0 { Self::Off } else { Self::On }
    }
}

/// `showpackets` and `showdrop`, `Netchan_Init`'s settings, as a channel reads them (QW-12.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// `showpackets`: each packet sent and read.
    pub packets: Show,
    /// `showdrop`: each packet discarded or read after a gap.
    pub drops: Show,
}

impl Shown {
    /// The two settings as `setting` reads each, 0 for one there is none of.
    #[must_use]
    pub fn read(setting: &dyn Fn(&str) -> Option<f32>) -> Self {
        let show = |name: &str| Show::of(setting(name).unwrap_or(0.0));
        Self {
            packets: show("showpackets"),
            drops: show("showdrop"),
        }
    }
}

impl Netchan {
    /// `Netchan_Setup` for `side` with `remote_address` at `realtime`: every sequence 0, an
    /// empty message that may overflow, the rate `1.0/2500` and `chan->last_received =
    /// realtime;`.
    #[must_use]
    pub fn setup(side: Side, remote_address: NetAdr, realtime: f64) -> Self {
        Self {
            side,
            route: Route::Network,
            incoming_sequence: 0,
            incoming_acknowledged: 0,
            incoming_reliable_acknowledged: Parity::Even,
            incoming_reliable_sequence: Parity::Even,
            outgoing_sequence: 0,
            reliable_sequence: Parity::Even,
            last_reliable_sequence: 0,
            drop: 0,
            message: SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear),
            reliable: Vec::new(),
            cleartime: 0.0,
            rate: SETUP_RATE,
            remote_address,
            last_received: double_to_float(realtime),
            frame_latency: 0.0,
            frame_rate: 0.0,
            drop_count: 0,
            good_count: 0,
            printed: Vec::new(),
        }
    }

    /// Has the channel go over FTEQW's loopback.
    pub(crate) fn loop_back(&mut self) {
        self.route = Route::Loopback;
        self.message = SizeBuf::new(LOOPBACK_MTU, OnOverflow::Clear);
    }

    /// How many bytes of messages a packet has room for; FTEQW's `Netchan_GetMaxUnreliable`.
    pub(crate) const fn packet_room(&self) -> usize {
        match self.route {
            Route::Network => MAX_MSGLEN,
            Route::Loopback => LOOPBACK_MTU,
        }
    }

    /// What the channel printed since the last call: `showpackets`' and `showdrop`'s lines and
    /// an overflow's, for its program's console (QW-12.9).
    pub fn take_printed(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.printed)
    }

    /// `incoming_sequence`, the last sequence read.
    #[must_use]
    pub const fn incoming(&self) -> u32 {
        self.incoming_sequence
    }

    /// `incoming_acknowledged`, the last of this end's sequences the other end read.
    #[must_use]
    pub const fn acknowledged(&self) -> u32 {
        self.incoming_acknowledged
    }

    /// `outgoing_sequence`, the sequence the next packet is sent with.
    #[must_use]
    pub const fn outgoing(&self) -> u32 {
        self.outgoing_sequence
    }

    /// A QuakeWorld demo's `dem_cmd` and `dem_set` (QW-26.5): `cls.netchan.outgoing_sequence`
    /// and `incoming_sequence` as the demo says.
    pub const fn set_sequences(&mut self, outgoing: u32, incoming: u32) {
        self.outgoing_sequence = outgoing;
        self.incoming_sequence = incoming;
    }

    /// `last_received`, the `realtime` the channel was set up or last read a packet, a float
    /// (QW-12.9).
    #[must_use]
    pub const fn last_received(&self) -> f32 {
        self.last_received
    }

    /// Writes `bytes` on the reliable message, as `MSG_WriteByte (&cls.netchan.message, ...)`
    /// does; a write that does not fit empties the message and marks it overflowed, and the
    /// next transmit sends nothing, `fatal_error`. A write longer than the whole message, which
    /// is `SZ_GetSpace`'s `Sys_Error`, writes nothing.
    pub fn write_reliable(&mut self, bytes: &[u8]) {
        let _written = self.message.write(bytes);
    }

    /// `Netchan_CanPacket`: the choke lets a packet go, `chan->cleartime < realtime +
    /// MAX_BACKUP*chan->rate`.
    pub(crate) fn can_packet(&self, realtime: f64) -> bool {
        match self.route {
            Route::Loopback => true,
            // An int times a float, then added to a double.
            Route::Network => self.cleartime < realtime + f64::from(MAX_BACKUP * self.rate),
        }
    }

    /// `Netchan_CanReliable`: no reliable message waits for its acknowledgement and the choke
    /// lets a packet go.
    pub(crate) fn can_reliable(&self, realtime: f64) -> bool {
        self.reliable.is_empty() && self.can_packet(realtime)
    }

    /// `reliable_length`, the reliable message sent and not yet acknowledged.
    #[cfg(test)]
    pub(crate) fn reliable_length(&self) -> usize {
        self.reliable.len()
    }

    /// `Netchan_Transmit (chan, length, data)` at `realtime`: the packet, its header, the
    /// reliable message again when the other side missed it or the message written since when
    /// none waits, and `data` when it fits, with `showpackets`' line; `None` with an
    /// overflowed message, `fatal_error`, printed (QW-12.9).
    pub fn transmit(&mut self, data: &[u8], realtime: f64, shown: Shown) -> Option<Vec<u8>> {
        if self.message.overflowed() {
            self.printed.extend_from_slice(
                format!("{}:Outgoing message overflow\n", self.remote_address).as_bytes(),
            );
            return None;
        }
        // "if the remote side dropped the last reliable message, resend it"
        let mut send_reliable = self.incoming_acknowledged > self.last_reliable_sequence
            && self.incoming_reliable_acknowledged != self.reliable_sequence;
        // "if the reliable transmit buffer is empty, copy the current message out"
        if self.reliable.is_empty() && self.message.len() > 0 {
            self.reliable = self.message.data().to_vec();
            // `chan->message.cursize = 0;`: the message is not overflowed, or nothing is sent.
            self.message.clear();
            self.reliable_sequence = self.reliable_sequence.flipped();
            send_reliable = true;
        }
        let w1 = self.outgoing_sequence | if send_reliable { RELIABLE_BIT } else { 0 };
        let w2 = self.incoming_sequence | self.incoming_reliable_sequence.top_bit();
        self.outgoing_sequence = self.outgoing_sequence.wrapping_add(1);
        let mut send = Msg::default().raw(&w1.to_le_bytes()).raw(&w2.to_le_bytes());
        if let Side::Client { qport } = self.side {
            send = send.short(qport);
        }
        if send_reliable {
            // A resend with nothing waiting sends the flag and no bytes, as id's does.
            send = send.raw(&self.reliable);
            self.last_reliable_sequence = self.outgoing_sequence;
        }
        // "add the unreliable part if space is available": `send_buf` holds `MAX_MSGLEN +
        // PACKET_HEADER`.
        let room = self
            .packet_room()
            .saturating_add(PACKET_HEADER)
            .saturating_sub(send.len());
        if room >= data.len() {
            send = send.raw(data);
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec QW-12.3: send.cursize*chan->rate, an int a float multiplies"
        )]
        let took = f64::from(self.rate * send.len() as f32);
        if self.cleartime < realtime {
            self.cleartime = realtime + took;
        } else {
            self.cleartime += took;
        }
        if shown.packets == Show::On {
            self.printed.extend_from_slice(
                format!(
                    "--> s={}({}) a={}({}) {}\n",
                    self.outgoing_sequence,
                    u8::from(send_reliable),
                    self.incoming_sequence,
                    self.incoming_reliable_sequence.bit(),
                    send.len()
                )
                .as_bytes(),
            );
        }
        Some(send.into_bytes())
    }

    /// `Netchan_Process`: the messages of `packet` after its header when it is read, a later
    /// sequence than any before; then the reliable message acknowledged frees the buffer, and a
    /// reliable message in it flips the sequence the other side is told. `None` for a packet
    /// discarded, stale, a duplicate or shorter than its header.
    ///
    /// A packet read is counted, `good_count`, and one after a gap too, `drop_count`; the
    /// rolling averages of the packets not acknowledged and of the time between packets move
    /// on, and `last_received` is `realtime`. `showpackets` prints each packet and `showdrop`
    /// each discarded or after a gap (QW-12.9).
    pub fn process<'a>(
        &mut self,
        packet: &'a [u8],
        realtime: f64,
        shown: Shown,
    ) -> Option<&'a [u8]> {
        let word = |at: usize| -> Option<u32> {
            let end = at.checked_add(LONG)?;
            let bytes: [u8; LONG] = packet.get(at..end)?.try_into().ok()?;
            Some(u32::from_le_bytes(bytes))
        };
        let sequence = word(0)?;
        let sequence_ack = word(LONG)?;
        let messages = packet.get(self.side.header()..)?;
        let reliable_message = Parity::of_word(sequence) == Parity::Odd;
        let reliable_ack = Parity::of_word(sequence_ack);
        let sequence = sequence & !RELIABLE_BIT;
        let sequence_ack = sequence_ack & !RELIABLE_BIT;
        if shown.packets == Show::On {
            self.printed.extend_from_slice(
                format!(
                    "<-- s={sequence}({}) a={sequence_ack}({}) {}\n",
                    u8::from(reliable_message),
                    reliable_ack.bit(),
                    packet.len()
                )
                .as_bytes(),
            );
        }
        // "discard stale or duplicated packets"
        if sequence <= self.incoming_sequence {
            if shown.drops == Show::On {
                self.printed.extend_from_slice(
                    format!(
                        "{}:Out of order packet {sequence} at {}\n",
                        self.remote_address, self.incoming_sequence
                    )
                    .as_bytes(),
                );
            }
            return None;
        }
        // `net_drop = sequence - (chan->incoming_sequence+1);`
        self.drop = sequence.wrapping_sub(self.incoming_sequence.wrapping_add(1));
        // "dropped packets don't keep the message from being used"
        if self.drop > 0 {
            self.drop_count = self.drop_count.wrapping_add(1);
            if shown.drops == Show::On {
                self.printed.extend_from_slice(
                    format!(
                        "{}:Dropped {} packets at {sequence}\n",
                        self.remote_address, self.drop
                    )
                    .as_bytes(),
                );
            }
        }
        // "if the current outgoing reliable message has been acknowledged clear the buffer to
        // make way for the next"
        if reliable_ack == self.reliable_sequence {
            self.reliable.clear();
        }
        self.incoming_sequence = sequence;
        self.incoming_acknowledged = sequence_ack;
        self.incoming_reliable_acknowledged = reliable_ack;
        if reliable_message {
            self.incoming_reliable_sequence = self.incoming_reliable_sequence.flipped();
        }
        // "update statistics counters": each a float, its new total worked in double.
        let latency = f64::from(self.outgoing_sequence.wrapping_sub(sequence_ack));
        self.frame_latency =
            double_to_float(f64::from(self.frame_latency) * OLD_AVG + latency * (1.0 - OLD_AVG));
        let between = realtime - f64::from(self.last_received);
        self.frame_rate =
            double_to_float(f64::from(self.frame_rate) * OLD_AVG + between * (1.0 - OLD_AVG));
        self.good_count = self.good_count.wrapping_add(1);
        self.last_received = double_to_float(realtime);
        Some(messages)
    }
}

#[cfg(test)]
mod tests;
