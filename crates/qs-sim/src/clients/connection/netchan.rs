// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/net_chan.c, Netchan_Setup, Netchan_CanPacket, Netchan_CanReliable, Netchan_Transmit, Netchan_Process
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, SZ_GetSpace, MSG_WriteString

//! QuakeWorld's network channel (`docs/spec/quakeworld.md`, QW-12): the sequenced packets
//! between the server and a client, the reliable message each side resends until it is
//! acknowledged, and the rate choke that decides when the server may send. The simulation
//! keeps the sizes of what is written, not the bytes: the choke and the acknowledgements read
//! only those.

/// `MAX_MSGLEN` and `MAX_DATAGRAM`, the size of a message buffer (QW-3.10).
pub(crate) const MAX_MSGLEN: usize = 1450;
/// `PACKET_HEADER`, the two sequence words before a packet's messages.
const PACKET_HEADER: usize = 8;
/// `MAX_BACKUP`, the packets the choke lets wait: `cleartime < realtime + MAX_BACKUP*rate`.
const MAX_BACKUP: f32 = 200.0;
/// `1.0/2500`, `Netchan_Setup`'s rate: the seconds a byte takes.
pub(crate) const SETUP_RATE: f32 = 1.0 / 2500.0;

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

/// A `sizebuf_t` by its size alone: what is written counts, the bytes are not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SizeBuf {
    cursize: usize,
    maxsize: usize,
    on_overflow: OnOverflow,
    overflowed: bool,
}

impl SizeBuf {
    /// An empty buffer of `maxsize` bytes.
    pub(crate) const fn new(maxsize: usize, on_overflow: OnOverflow) -> Self {
        Self {
            cursize: 0,
            maxsize,
            on_overflow,
            overflowed: false,
        }
    }

    /// `cursize`.
    pub(crate) const fn len(&self) -> usize {
        self.cursize
    }

    /// `maxsize`.
    pub(crate) const fn max(&self) -> usize {
        self.maxsize
    }

    /// `overflowed`.
    pub(crate) const fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// `SZ_Clear`: empty and no longer overflowed.
    pub(crate) const fn clear(&mut self) {
        self.cursize = 0;
        self.overflowed = false;
    }

    /// `cursize = 0` alone: empty, `overflowed` and `allowoverflow` kept.
    pub(crate) const fn empty(&mut self) {
        self.cursize = 0;
    }

    /// `overflowed = true`, as a backbuffer's overflow and the last backbuffer mark a client's
    /// message (QW-12.6).
    pub(crate) const fn mark_overflowed(&mut self) {
        self.overflowed = true;
    }

    /// The buffer after `memset (&c->backbuf, 0, sizeof(c->backbuf))` with its size put back:
    /// what it holds kept, no longer overflowed, and no longer allowed to overflow (QW-12.6).
    #[must_use]
    pub(crate) const fn after_memset(self) -> Self {
        Self {
            on_overflow: OnOverflow::Fail,
            overflowed: false,
            ..self
        }
    }

    /// `SZ_GetSpace (buf, length)`: `length` more bytes, or for a buffer that may overflow and
    /// has no room, empty then `length`, marked overflowed.
    pub(crate) fn write(&mut self, length: usize) -> Result<(), SizeError> {
        if self.cursize.saturating_add(length) > self.maxsize {
            if self.on_overflow == OnOverflow::Fail {
                return Err(SizeError::Full);
            }
            if length > self.maxsize {
                return Err(SizeError::Larger);
            }
            self.cursize = 0;
            self.overflowed = true;
        }
        self.cursize = self.cursize.saturating_add(length);
        Ok(())
    }

    /// `MSG_WriteString`: the text and its NUL in one `SZ_Write`.
    pub(crate) fn write_string(&mut self, text: &[u8]) -> Result<(), SizeError> {
        self.write(text.len().saturating_add(1))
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
}

/// A sequenced packet: its two header words, the reliable message it carries, and the size of
/// its unreliable part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Packet {
    /// `w1` without its top bit: the sender's `outgoing_sequence`.
    pub(crate) sequence: u32,
    /// `w2` without its top bit: the last sequence the sender received.
    pub(crate) ack: u32,
    /// `w2`'s top bit: the sender's `incoming_reliable_sequence`.
    pub(crate) reliable_ack: Parity,
    /// The reliable message, when `w1`'s top bit is set: its size and, from a client, the
    /// string commands it holds.
    pub(crate) reliable: Option<Reliable>,
    /// The unreliable part's size.
    pub(crate) unreliable: usize,
}

impl Packet {
    /// `send.cursize`: the header, the reliable message and the unreliable part.
    pub(crate) fn len(&self) -> usize {
        PACKET_HEADER
            .saturating_add(self.reliable.as_ref().map_or(0, |r| r.size))
            .saturating_add(self.unreliable)
    }
}

/// A reliable message: its size and the string commands a client wrote into it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reliable {
    /// `reliable_length`.
    pub(crate) size: usize,
    /// The `clc_stringcmd` texts, in order.
    pub(crate) commands: Vec<Vec<u8>>,
}

/// `netchan_t` (QW-12.1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Netchan {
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
    /// `message`, the reliable message being written.
    pub(crate) message: SizeBuf,
    /// The string commands written to `message`.
    message_commands: Vec<Vec<u8>>,
    /// `reliable_buf` and `reliable_length`, the reliable message sent and not yet
    /// acknowledged; `None` for a `reliable_length` of 0.
    reliable: Option<Reliable>,
    /// `cleartime`, when the choke lets the next packet go.
    pub(crate) cleartime: f64,
    /// `rate`, the seconds a byte takes.
    pub(crate) rate: f32,
}

impl Default for Netchan {
    fn default() -> Self {
        Self::setup()
    }
}

impl Netchan {
    /// `Netchan_Setup`: every sequence 0, an empty message that may overflow, the rate
    /// `1.0/2500`.
    pub(crate) const fn setup() -> Self {
        Self {
            incoming_sequence: 0,
            incoming_acknowledged: 0,
            incoming_reliable_acknowledged: Parity::Even,
            incoming_reliable_sequence: Parity::Even,
            outgoing_sequence: 0,
            reliable_sequence: Parity::Even,
            last_reliable_sequence: 0,
            message: SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear),
            message_commands: Vec::new(),
            reliable: None,
            cleartime: 0.0,
            rate: SETUP_RATE,
        }
    }

    /// `Netchan_CanPacket`: the choke lets a packet go, `chan->cleartime < realtime +
    /// MAX_BACKUP*chan->rate`.
    pub(crate) fn can_packet(&self, realtime: f64) -> bool {
        // An int times a float, then added to a double.
        self.cleartime < realtime + f64::from(MAX_BACKUP * self.rate)
    }

    /// `Netchan_CanReliable`: no reliable message waits for its acknowledgement and the choke
    /// lets a packet go.
    pub(crate) fn can_reliable(&self, realtime: f64) -> bool {
        self.reliable.is_none() && self.can_packet(realtime)
    }

    /// `SZ_Clear (&chan->message)`.
    pub(crate) fn clear_message(&mut self) {
        self.message.clear();
        self.message_commands.clear();
    }

    /// A client's `clc_stringcmd`, `MSG_WriteByte (&cls.netchan.message, clc_stringcmd);
    /// MSG_WriteString (&cls.netchan.message, ...)`.
    pub(crate) fn write_command(&mut self, text: &[u8]) -> Result<(), SizeError> {
        self.message.write(1)?;
        self.message.write_string(text)?;
        self.message_commands.push(text.to_vec());
        Ok(())
    }

    /// `Netchan_Transmit (chan, length, data)` at `realtime`: the reliable message again when
    /// the other side missed it, or the message written since when none waits, and the
    /// unreliable part when it fits; `None` with an overflowed message, `fatal_error`.
    pub(crate) fn transmit(&mut self, length: usize, realtime: f64) -> Option<Packet> {
        if self.message.overflowed() {
            return None;
        }
        // "if the remote side dropped the last reliable message, resend it"
        let mut send_reliable = self.incoming_acknowledged > self.last_reliable_sequence
            && self.incoming_reliable_acknowledged != self.reliable_sequence;
        // "if the reliable transmit buffer is empty, copy the current message out"
        if self.reliable.is_none() && self.message.len() > 0 {
            self.reliable = Some(Reliable {
                size: self.message.len(),
                commands: core::mem::take(&mut self.message_commands),
            });
            // `chan->message.cursize = 0;`: the message is not overflowed, or nothing is sent.
            self.message.clear();
            self.reliable_sequence = self.reliable_sequence.flipped();
            send_reliable = true;
        }
        let sequence = self.outgoing_sequence;
        self.outgoing_sequence = self.outgoing_sequence.wrapping_add(1);
        let reliable = if send_reliable {
            self.last_reliable_sequence = self.outgoing_sequence;
            // A resend with nothing waiting sends the flag and no bytes, as id's does.
            Some(self.reliable.clone().unwrap_or_default())
        } else {
            None
        };
        let sent = PACKET_HEADER.saturating_add(reliable.as_ref().map_or(0, |r| r.size));
        // "add the unreliable part if space is available"
        let unreliable = if MAX_MSGLEN
            .saturating_add(PACKET_HEADER)
            .saturating_sub(sent)
            >= length
        {
            length
        } else {
            0
        };
        let packet = Packet {
            sequence,
            ack: self.incoming_sequence,
            reliable_ack: self.incoming_reliable_sequence,
            reliable,
            unreliable,
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec QW-12.3: send.cursize*chan->rate, an int a float multiplies"
        )]
        let took = f64::from(self.rate * packet.len() as f32);
        if self.cleartime < realtime {
            self.cleartime = realtime + took;
        } else {
            self.cleartime += took;
        }
        Some(packet)
    }

    /// `Netchan_Process`: whether `packet` is read, a later sequence than any before; then the
    /// reliable message acknowledged frees the buffer, and a reliable message in it flips the
    /// sequence the other side is told.
    pub(crate) fn process(&mut self, packet: &Packet) -> bool {
        // "discard stale or duplicated packets"
        if packet.sequence <= self.incoming_sequence {
            return false;
        }
        // "if the current outgoing reliable message has been acknowledged clear the buffer to
        // make way for the next"
        if packet.reliable_ack == self.reliable_sequence {
            self.reliable = None;
        }
        self.incoming_sequence = packet.sequence;
        self.incoming_acknowledged = packet.ack;
        self.incoming_reliable_acknowledged = packet.reliable_ack;
        if packet.reliable.is_some() {
            self.incoming_reliable_sequence = self.incoming_reliable_sequence.flipped();
        }
        true
    }
}

#[cfg(test)]
mod tests;
