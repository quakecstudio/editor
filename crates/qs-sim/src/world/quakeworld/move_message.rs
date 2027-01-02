// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, COM_BlockSequenceCRCByte, MSG_WriteDeltaUsercmd, MSG_ReadDeltaUsercmd, MSG_WriteAngle16, MSG_ReadAngle16
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_input.c, CL_SendCmd
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteClientMessage

//! A QuakeWorld client's `clc_move` (`docs/spec/quakeworld.md`, QW-11.5): its last three
//! commands, each written as its difference from the one before, after a check byte over them
//! that the server takes again and compares.

use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_bytes::crc::crc_block;

use crate::clients::ClientId;
use crate::pmove::MoveCmd;
use crate::protocol::quakeworld::{
    CLC_DELTA, CLC_MOVE, CM_ANGLES, CM_BUTTONS, CM_IMPULSE, CM_MOVES,
};
use crate::server::ServerCall;

/// `CL_CalcNet`'s loss, which the oracle's client sends as 0: no packet is lost on the
/// loopback.
pub(crate) const NO_LOSS: u8 = 0;
/// `cl.validsequence&255`, the byte of the sequence `clc_delta` names (QW-14.10).
const DELTA_BYTE: u32 = 255;
/// Where the check byte goes, `checksumIndex`, after `clc_move`.
const CHECKSUM_INDEX: usize = 1;
/// `if (length > 60) length = 60;`: the most of the commands the check byte covers.
const CHECKED_BYTES: usize = 60;
/// `sizeof(chktbl) - 8`, the places in the table a sequence starts at: `byte chktbl[1024 +
/// 4]`.
const CHKTBL_STARTS: u32 = 1024 + 4 - 8;
/// `MSG_WriteAngle16`'s `f*65536/360`, in float, and `MSG_ReadAngle16`'s `360.0/65536`.
const ANGLE16_STEPS_F32: f32 = 65536.0;
const DEGREES_F32: f32 = 360.0;
const ANGLE16_STEP: f64 = 360.0 / 65536.0;
/// `MSG_ReadCoord`'s `(1.0/8)`.
const COORD_STEP: f64 = 1.0 / 8.0;
/// `MSG_ReadString`'s `static char string[2048];`, less its NUL.
const MAX_STRING: usize = 2047;

/// `chktbl`'s initialized bytes: its declaration is `byte chktbl[1024 + 4]`, but its
/// initializer has 512 bytes and then the four of `// map checksum goes here`, all 0, so every
/// byte from 512 on is 0.
#[rustfmt::skip]
const CHKTBL: [u8; 512] = [
    0x78, 0xd2, 0x94, 0xe3, 0x41, 0xec, 0xd6, 0xd5, 0xcb, 0xfc, 0xdb, 0x8a, 0x4b, 0xcc, 0x85, 0x01,
    0x23, 0xd2, 0xe5, 0xf2, 0x29, 0xa7, 0x45, 0x94, 0x4a, 0x62, 0xe3, 0xa5, 0x6f, 0x3f, 0xe1, 0x7a,
    0x64, 0xed, 0x5c, 0x99, 0x29, 0x87, 0xa8, 0x78, 0x59, 0x0d, 0xaa, 0x0f, 0x25, 0x0a, 0x5c, 0x58,
    0xfb, 0x00, 0xa7, 0xa8, 0x8a, 0x1d, 0x86, 0x80, 0xc5, 0x1f, 0xd2, 0x28, 0x69, 0x71, 0x58, 0xc3,
    0x51, 0x90, 0xe1, 0xf8, 0x6a, 0xf3, 0x8f, 0xb0, 0x68, 0xdf, 0x95, 0x40, 0x5c, 0xe4, 0x24, 0x6b,
    0x29, 0x19, 0x71, 0x3f, 0x42, 0x63, 0x6c, 0x48, 0xe7, 0xad, 0xa8, 0x4b, 0x91, 0x8f, 0x42, 0x36,
    0x34, 0xe7, 0x32, 0x55, 0x59, 0x2d, 0x36, 0x38, 0x38, 0x59, 0x9b, 0x08, 0x16, 0x4d, 0x8d, 0xf8,
    0x0a, 0xa4, 0x52, 0x01, 0xbb, 0x52, 0xa9, 0xfd, 0x40, 0x18, 0x97, 0x37, 0xff, 0xc9, 0x82, 0x27,
    0xb2, 0x64, 0x60, 0xce, 0x00, 0xd9, 0x04, 0xf0, 0x9e, 0x99, 0xbd, 0xce, 0x8f, 0x90, 0x4a, 0xdd,
    0xe1, 0xec, 0x19, 0x14, 0xb1, 0xfb, 0xca, 0x1e, 0x98, 0x0f, 0xd4, 0xcb, 0x80, 0xd6, 0x05, 0x63,
    0xfd, 0xa0, 0x74, 0xa6, 0x86, 0xf6, 0x19, 0x98, 0x76, 0x27, 0x68, 0xf7, 0xe9, 0x09, 0x9a, 0xf2,
    0x2e, 0x42, 0xe1, 0xbe, 0x64, 0x48, 0x2a, 0x74, 0x30, 0xbb, 0x07, 0xcc, 0x1f, 0xd4, 0x91, 0x9d,
    0xac, 0x55, 0x53, 0x25, 0xb9, 0x64, 0xf7, 0x58, 0x4c, 0x34, 0x16, 0xbc, 0xf6, 0x12, 0x2b, 0x65,
    0x68, 0x25, 0x2e, 0x29, 0x1f, 0xbb, 0xb9, 0xee, 0x6d, 0x0c, 0x8e, 0xbb, 0xd2, 0x5f, 0x1d, 0x8f,
    0xc1, 0x39, 0xf9, 0x8d, 0xc0, 0x39, 0x75, 0xcf, 0x25, 0x17, 0xbe, 0x96, 0xaf, 0x98, 0x9f, 0x5f,
    0x65, 0x15, 0xc4, 0x62, 0xf8, 0x55, 0xfc, 0xab, 0x54, 0xcf, 0xdc, 0x14, 0x06, 0xc8, 0xfc, 0x42,
    0xd3, 0xf0, 0xad, 0x10, 0x08, 0xcd, 0xd4, 0x11, 0xbb, 0xca, 0x67, 0xc6, 0x48, 0x5f, 0x9d, 0x59,
    0xe3, 0xe8, 0x53, 0x67, 0x27, 0x2d, 0x34, 0x9e, 0x9e, 0x24, 0x29, 0xdb, 0x69, 0x99, 0x86, 0xf9,
    0x20, 0xb5, 0xbb, 0x5b, 0xb0, 0xf9, 0xc3, 0x67, 0xad, 0x1c, 0x9c, 0xf7, 0xcc, 0xef, 0xce, 0x69,
    0xe0, 0x26, 0x8f, 0x79, 0xbd, 0xca, 0x10, 0x17, 0xda, 0xa9, 0x88, 0x57, 0x9b, 0x15, 0x24, 0xba,
    0x84, 0xd0, 0xeb, 0x4d, 0x14, 0xf5, 0xfc, 0xe6, 0x51, 0x6c, 0x6f, 0x64, 0x6b, 0x73, 0xec, 0x85,
    0xf1, 0x6f, 0xe1, 0x67, 0x25, 0x10, 0x77, 0x32, 0x9e, 0x85, 0x6e, 0x69, 0xb1, 0x83, 0x00, 0xe4,
    0x13, 0xa4, 0x45, 0x34, 0x3b, 0x40, 0xff, 0x41, 0x82, 0x89, 0x79, 0x57, 0xfd, 0xd2, 0x8e, 0xe8,
    0xfc, 0x1d, 0x19, 0x21, 0x12, 0x00, 0xd7, 0x66, 0xe5, 0xc7, 0x10, 0x1d, 0xcb, 0x75, 0xe8, 0xfa,
    0xb6, 0xee, 0x7b, 0x2f, 0x1a, 0x25, 0x24, 0xb9, 0x9f, 0x1d, 0x78, 0xfb, 0x84, 0xd0, 0x17, 0x05,
    0x71, 0xb3, 0xc8, 0x18, 0xff, 0x62, 0xee, 0xed, 0x53, 0xab, 0x78, 0xd3, 0x65, 0x2d, 0xbb, 0xc7,
    0xc1, 0xe7, 0x70, 0xa2, 0x43, 0x2c, 0x7c, 0xc7, 0x16, 0x04, 0xd2, 0x45, 0xd5, 0x6b, 0x6c, 0x7a,
    0x5e, 0xa1, 0x50, 0x2e, 0x31, 0x5b, 0xcc, 0xe8, 0x65, 0x8b, 0x16, 0x85, 0xbf, 0x82, 0x83, 0xfb,
    0xde, 0x9f, 0x36, 0x48, 0x32, 0x79, 0xd6, 0x9b, 0xfb, 0x52, 0x45, 0xbf, 0x43, 0xf7, 0x0b, 0x0b,
    0x19, 0x19, 0x31, 0xc3, 0x85, 0xec, 0x1d, 0x8c, 0x20, 0xf0, 0x3a, 0xfa, 0x80, 0x4d, 0x2c, 0x7d,
    0xac, 0x60, 0x09, 0xc0, 0x40, 0xee, 0xb9, 0xeb, 0x13, 0x5b, 0xe8, 0x2b, 0xb1, 0x20, 0xf0, 0xce,
    0x4c, 0xbd, 0xc6, 0x04, 0x86, 0x70, 0xc6, 0x33, 0xc3, 0x15, 0x0f, 0x65, 0x19, 0xfd, 0xc2, 0xd3,
];

/// `COM_BlockSequenceCRCByte (base, length, sequence)` (QW-11.5): the low byte of the CRC of
/// at most 60 bytes of `base` and four from `chktbl` at `sequence % 1020`, the first and third
/// exclusive-ored with the sequence's low two bytes.
fn block_sequence_crc_byte(base: &[u8], sequence: u32) -> u8 {
    let start = usize::try_from(sequence % CHKTBL_STARTS).unwrap_or(0);
    let [p0, p1, p2, p3]: [u8; 4] =
        core::array::from_fn(|i| CHKTBL.get(start.saturating_add(i)).copied().unwrap_or(0));
    let [low, high, ..] = sequence.to_le_bytes();
    let mut chkb = base.get(..CHECKED_BYTES).unwrap_or(base).to_vec();
    chkb.extend([low ^ p0, p1, high ^ p2, p3]);
    let [crc, _] = crc_block(&chkb).to_le_bytes();
    crc
}

impl MoveCmd {
    /// `MSG_WriteDeltaUsercmd (buf, from, cmd)`: a byte of the bits of what differs from
    /// `from`, each angle that does in 16 bits, each move a short, the buttons and the impulse
    /// a byte, then `msec`.
    pub(crate) fn write_delta(&self, from: &Self, buf: &mut Vec<u8>) {
        let mut bits = 0;
        for ((to, from), bit) in self.angles.iter().zip(from.angles).zip(CM_ANGLES) {
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-11.5: an angle is sent when it differs exactly"
            )]
            let differs = *to != from;
            if differs {
                bits |= bit;
            }
        }
        for ((to, from), bit) in self.moves.iter().zip(from.moves).zip(CM_MOVES) {
            if *to != from {
                bits |= bit;
            }
        }
        if self.buttons != from.buttons {
            bits |= CM_BUTTONS;
        }
        if self.impulse != from.impulse {
            bits |= CM_IMPULSE;
        }
        buf.push(bits);
        for (angle, bit) in self.angles.iter().zip(CM_ANGLES) {
            if bits & bit != 0 {
                // `MSG_WriteShort (sb, (int)(f*65536/360) & 65535);`
                let [low, high, ..] =
                    float_to_int(angle * ANGLE16_STEPS_F32 / DEGREES_F32).to_le_bytes();
                buf.extend([low, high]);
            }
        }
        for (axis, bit) in self.moves.iter().zip(CM_MOVES) {
            if bits & bit != 0 {
                buf.extend(axis.to_le_bytes());
            }
        }
        for (byte, bit) in [(self.buttons, CM_BUTTONS), (self.impulse, CM_IMPULSE)] {
            if bits & bit != 0 {
                buf.push(byte);
            }
        }
        buf.push(self.msec);
    }

    /// `MSG_ReadDeltaUsercmd (from, move)`: `from` with what the bits say differs read over
    /// it, an angle as its signed short times `360.0/65536`; `None` past the end of `bytes`.
    pub(crate) fn read_delta(from: Self, bytes: &mut impl Iterator<Item = u8>) -> Option<Self> {
        let mut read = from;
        let bits = bytes.next()?;
        let mut short = || Some(i16::from_le_bytes([bytes.next()?, bytes.next()?]));
        for (angle, bit) in read.angles.iter_mut().zip(CM_ANGLES) {
            if bits & bit != 0 {
                *angle = double_to_float(f64::from(short()?) * ANGLE16_STEP);
            }
        }
        for (axis, bit) in read.moves.iter_mut().zip(CM_MOVES) {
            if bits & bit != 0 {
                *axis = short()?;
            }
        }
        if bits & CM_BUTTONS != 0 {
            read.buttons = bytes.next()?;
        }
        if bits & CM_IMPULSE != 0 {
            read.impulse = bytes.next()?;
        }
        read.msec = bytes.next()?;
        Some(read)
    }
}

/// A client's `clc_move`, the unreliable part of its packet (QW-11.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveMessage(Vec<u8>);

/// A `clc_move` as `SV_ExecuteClientMessage` reads it (QW-11.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClientMove {
    /// `checksum`, the check byte the client sent.
    pub(crate) checksum: u8,
    /// `lossage`, the loss the client reported, in percent.
    pub(crate) lossage: u8,
    /// `oldest`, `oldcmd` and `newcmd`.
    pub(crate) cmds: [MoveCmd; 3],
    /// `calculatedChecksum`, the check byte the server takes of the commands it read.
    pub(crate) calculated: u8,
}

impl MoveMessage {
    /// `CL_SendCmd` (QW-11.5): `clc_move`, the check byte, `lost`, `CL_CalcNet`'s loss in
    /// percent, and `cmds`, the commands of the client's sequences `sequence - 2` to
    /// `sequence`, the first from `nullcmd` and each other from the one before; the check byte
    /// is over the bytes after it, with `seq_hash = cls.netchan.outgoing_sequence;`.
    pub fn write(cmds: [MoveCmd; 3], sequence: u32, lost: u8) -> Self {
        let mut buf = vec![CLC_MOVE, 0, lost];
        let mut from = MoveCmd::default();
        for cmd in cmds {
            cmd.write_delta(&from, &mut buf);
            from = cmd;
        }
        let check = block_sequence_crc_byte(
            buf.get(CHECKSUM_INDEX.saturating_add(1)..)
                .unwrap_or_default(),
            sequence,
        );
        if let Some(byte) = buf.get_mut(CHECKSUM_INDEX) {
            *byte = check;
        }
        Self(buf)
    }

    /// `clc_delta` after the move (QW-14.10), asking for the packet entities as differences
    /// from the frame of sequence `validsequence`: `MSG_WriteByte (&buf,
    /// cl.validsequence&255);`.
    pub fn ask_delta(&mut self, validsequence: u32) {
        let low = u8::try_from(validsequence & DELTA_BYTE).unwrap_or(0);
        self.0.extend([CLC_DELTA, low]);
    }

    /// The message's bytes, `buf.data` up to `buf.cursize`.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The move as `SV_ExecuteClientMessage` reads it (QW-11.5), `None` for a message that
    /// does not start with `clc_move`.
    #[cfg(test)]
    pub(crate) fn read(&self, sequence: u32) -> Option<ClientMove> {
        let mut reader = ClientReader::new(&self.0);
        (reader.byte() == Some(CLC_MOVE)).then(|| ClientMove::read(&mut reader, sequence))
    }
}

impl ClientMove {
    /// `SV_ExecuteClientMessage`'s `clc_move` after its command byte (QW-11.5): the check byte,
    /// the loss, and the three commands, each read over the one before; then the check byte of
    /// the bytes read after the sent one, `seq_hash = cl->netchan.incoming_sequence;`. A
    /// message cut short reads `-1` for each byte past its end, as `MSG_ReadByte` returns,
    /// and the check byte covers only the bytes there were.
    pub(crate) fn read(reader: &mut ClientReader<'_>, sequence: u32) -> Self {
        let checksum_index = reader.count();
        let checksum = reader.next_byte();
        let lossage = reader.next_byte();
        let cmds = {
            let mut bytes = core::iter::from_fn(|| Some(reader.next_byte()));
            let oldest = MoveCmd::read_delta(MoveCmd::default(), &mut bytes).unwrap_or_default();
            let oldcmd = MoveCmd::read_delta(oldest, &mut bytes).unwrap_or_default();
            let newcmd = MoveCmd::read_delta(oldcmd, &mut bytes).unwrap_or_default();
            [oldest, oldcmd, newcmd]
        };
        let checked = reader.read_since(checksum_index.saturating_add(1));
        Self {
            checksum,
            lossage,
            cmds,
            calculated: block_sequence_crc_byte(checked, sequence),
        }
    }
}

/// `net_message` as `MSG_Read*` reads it (QW-11.5): `msg_readcount` and `msg_badread`. A read
/// past the end sets `msg_badread`, returns `-1` and leaves the count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientReader<'a> {
    data: &'a [u8],
    count: usize,
    badread: bool,
}

impl ServerCall<'_, '_, '_> {
    /// `SV_ExecuteClientMessage`'s check byte that differs (QW-11.5): `Con_DPrintf ("Failed
    /// command checksum for %s(%d) (%d != %d)\n", cl->name, cl->netchan.incoming_sequence,
    /// checksum, calculatedChecksum);`, and the rest of the packet is not read.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn failed_command_checksum(
        &mut self,
        id: ClientId,
        sequence: u32,
        read: ClientMove,
    ) -> Result<(), RunError> {
        let mut text = b"Failed command checksum for ".to_vec();
        if let Some(slot) = self.server.clients.get(id) {
            text.extend_from_slice(&slot.name);
        }
        let numbers = format!("({sequence}) ({} != {})\n", read.checksum, read.calculated);
        text.extend_from_slice(numbers.as_bytes());
        self.con_dprintf(&text)
    }
}

impl<'a> ClientReader<'a> {
    /// `MSG_BeginReading` of `data`.
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            count: 0,
            badread: false,
        }
    }

    /// `MSG_GetReadCount ()`.
    pub(crate) const fn count(&self) -> usize {
        self.count
    }

    /// `msg_badread`.
    pub(crate) const fn badread(&self) -> bool {
        self.badread
    }

    /// `MSG_ReadByte`, `None` for its `-1` past the end.
    pub(crate) fn byte(&mut self) -> Option<u8> {
        let Some(&byte) = self.data.get(self.count) else {
            self.badread = true;
            return None;
        };
        self.count = self.count.saturating_add(1);
        Some(byte)
    }

    /// `(byte)MSG_ReadByte ()`: 255 for its `-1` past the end.
    pub(crate) fn next_byte(&mut self) -> u8 {
        self.byte().unwrap_or(u8::MAX)
    }

    /// `MSG_ReadShort`, `-1` past the end.
    pub(crate) fn short(&mut self) -> i16 {
        let Some(bytes) = self
            .count
            .checked_add(2)
            .and_then(|end| self.data.get(self.count..end))
        else {
            self.badread = true;
            return -1;
        };
        let short = i16::from_le_bytes([
            bytes.first().copied().unwrap_or(0),
            bytes.get(1).copied().unwrap_or(0),
        ]);
        self.count = self.count.saturating_add(2);
        short
    }

    /// `MSG_ReadCoord`, `MSG_ReadShort() * (1.0/8)`.
    pub(crate) fn coord(&mut self) -> f32 {
        double_to_float(f64::from(self.short()) * COORD_STEP)
    }

    /// `MSG_ReadString`: the bytes up to a NUL, a byte 255 (`MSG_ReadChar`'s `-1`) or the end,
    /// which ends it unread, at most 2047.
    pub(crate) fn string(&mut self) -> Vec<u8> {
        let mut string = Vec::new();
        while string.len() < MAX_STRING {
            match self.byte() {
                None | Some(0 | u8::MAX) => break,
                Some(c) => string.push(c),
            }
        }
        string
    }

    /// `msg_readcount += size;`: the count moved on, past the end if it goes there.
    pub(crate) fn skip(&mut self, size: usize) {
        self.count = self.count.saturating_add(size);
    }

    /// `net_message.data + msg_readcount`: the next `size` bytes, as many as there are, not
    /// read.
    pub(crate) fn ahead(&self, size: usize) -> &'a [u8] {
        let end = self.count.saturating_add(size).min(self.data.len());
        self.data.get(self.count..end).unwrap_or_default()
    }

    /// The bytes read from `start` to the count.
    fn read_since(&self, start: usize) -> &'a [u8] {
        self.data.get(start..self.count).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
