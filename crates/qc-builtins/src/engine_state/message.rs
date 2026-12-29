// SPDX-License-Identifier: GPL-3.0-or-later

//! The network messages: how many bytes each one holds so far.

use super::EngineState;
use crate::error::FatalError;

/// `LIMIT_MAX_DATAGRAM`, the datagram size (BUILTIN-13.3).
pub const LIMIT_MAX_DATAGRAM: usize = 1024;

/// `BUILTIN_SIGNON_SIZE`, the signon buffer size (BUILTIN-13.3).
pub const BUILTIN_SIGNON_SIZE: usize = 8192;

/// Hexen II's `NET_MAXMESSAGE`, the size of its datagram, reliable datagram and signon
/// buffer (H2-4.12).
pub const H2_NET_MAXMESSAGE: usize = 16_384;

/// vkQuake's `MAX_DATAGRAM`, the size of its datagrams and multicast buffer (BUILTIN-18.40).
pub const VKQUAKE_MAX_DATAGRAM: usize = 64_000;

/// vkQuake's `SIGNON_SIZE`, the size of each of its signon buffers (BUILTIN-18.40).
pub(super) const VKQUAKE_SIGNON_SIZE: usize = 31_500;

/// vkQuake's `MAX_SIGNON_BUFFERS` (BUILTIN-18.40).
pub(super) const VKQUAKE_MAX_SIGNON_BUFFERS: usize = 256;

/// QuakeWorld's `MAX_MSGLEN` and `MAX_DATAGRAM`, 1450 each: the size of every server message
/// buffer (QW-3.10).
pub const QW_MAX_MSGLEN: usize = 1450;

/// `SV_FlushSignon`'s `sv.signon.maxsize - 512`: the bytes at which QuakeWorld moves to a new
/// signon buffer (QW-3.10).
pub const QW_SIGNON_FLUSH: usize = QW_MAX_MSGLEN - 512;

/// QuakeWorld's `MAX_SIGNON_BUFFERS` (QW-3.10).
pub const QW_MAX_SIGNON_BUFFERS: usize = 8;

/// How full each output buffer is (DIFF-6.5).
///
/// Only the byte count of each is kept: the unreliable datagram and the reliable
/// datagram (`LIMIT_MAX_DATAGRAM`, 1024) and the signon buffer (`BUILTIN_SIGNON_SIZE`, 8192).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buffers {
    /// Bytes in the unreliable datagram (`MSG_BROADCAST`).
    pub unreliable: usize,
    /// Bytes in the reliable datagram (`MSG_ALL`).
    pub reliable: usize,
    /// Bytes in the signon buffer (`MSG_INIT`); under vkQuake's profile, in its last signon
    /// buffer (BUILTIN-18.40).
    pub signon: usize,
    /// Signon buffers vkQuake has added past its first (BUILTIN-18.40).
    pub extra_signon_buffers: usize,
    /// Bytes in vkQuake's multicast buffer (`MSG_MULTICAST`, BUILTIN-18.40).
    pub multicast: usize,
    /// QuakeWorld's `sv.datagram.overflowed`: a write emptied the unreliable datagram since
    /// it was last cleared (QW-3.10).
    pub unreliable_overflowed: bool,
    /// QuakeWorld's `sv.signon_buffer_size` of each signon buffer `SV_FlushSignon` has moved
    /// past (QW-3.10).
    pub quake_world_signon_sizes: [usize; QW_MAX_SIGNON_BUFFERS],
}

/// An append that did not fit: a full precache list (LIMIT-6.2), message buffer
/// (BUILTIN-13.3) or command buffer (BUILTIN-11.5). Nothing was appended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow;

/// What a QuakeWorld message buffer does with bytes that do not fit, its `allowoverflow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AllowOverflow {
    /// Set: the buffer is cleared and takes them.
    Cleared,
    /// Not set: `Sys_Error`.
    Error,
}

/// A QuakeWorld message write that did not fit (QW-3.10), id's `SZ_GetSpace` errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuakeWorldOverflow {
    /// `overflow without allowoverflow set`.
    Full,
    /// `%i is > full buffer size`, of a buffer with `allowoverflow`.
    Larger,
}

impl QuakeWorldOverflow {
    /// The `Sys_Error` of a write of `length` bytes that did not fit.
    #[must_use]
    pub const fn fatal(self, length: usize) -> FatalError {
        match self {
            Self::Full => FatalError::QuakeWorldOverflow,
            Self::Larger => FatalError::QuakeWorldLarger { length },
        }
    }
}

/// A network message destination id's `WriteDest` resolves `to` to (BUILTIN-13.1).
///
/// A client slot's reliable message ([`MessageDest::One`]) is not counted and never
/// overflows (DIFF-6.5); the other three are counted in [`Buffers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageDest {
    /// 0 `MSG_BROADCAST`: the unreliable datagram (BUILTIN-13.1).
    Broadcast,
    /// 1 `MSG_ONE`: the reliable message of `msg_entity`'s client slot (BUILTIN-13.1).
    One,
    /// 2 `MSG_ALL`: the reliable datagram (BUILTIN-13.1).
    All,
    /// 3 `MSG_INIT`: the signon buffer (BUILTIN-13.1).
    Init,
    /// 4 `MSG_EXT_MULTICAST` or 5 `MSG_EXT_ENTITY` under vkQuake's profile: the multicast
    /// buffer (BUILTIN-18.40).
    Multicast,
}

impl EngineState {
    /// Appends `len` bytes to message buffer `dest` (DIFF-6.5).
    ///
    /// `dest` is 0 (`MSG_BROADCAST`, the unreliable datagram), 2 (`MSG_ALL`, the reliable
    /// datagram) or 3 (`MSG_INIT`, the signon buffer); a client's reliable message
    /// (`MSG_ONE`) is not kept and never overflows (DIFF-6.5).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the bytes do not fit, id's `SZ_GetSpace: overflow` (BUILTIN-13.3); the
    /// size is not changed.
    pub fn append_message(&mut self, dest: MessageDest, len: usize) -> Result<(), Overflow> {
        let limit = self.profile.message_limit(dest);
        self.append_message_up_to(dest, len, limit)
    }

    /// Appends `len` bytes to Hexen II's message buffer `dest` as [`Self::append_message`]
    /// does, each buffer [`H2_NET_MAXMESSAGE`] bytes (H2-4.12).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the bytes do not fit; the size is not changed.
    pub fn append_hexen2_message(&mut self, dest: MessageDest, len: usize) -> Result<(), Overflow> {
        let limit = match dest {
            MessageDest::One => None,
            MessageDest::Broadcast
            | MessageDest::All
            | MessageDest::Init
            | MessageDest::Multicast => Some(H2_NET_MAXMESSAGE),
        };
        self.append_message_up_to(dest, len, limit)
    }

    /// Appends `len` bytes to `dest` when they fit in `limit`; `None` keeps no count.
    fn append_message_up_to(
        &mut self,
        dest: MessageDest,
        len: usize,
        limit: Option<usize>,
    ) -> Result<(), Overflow> {
        let Some(limit) = limit else {
            return Ok(());
        };
        let used = match dest {
            MessageDest::Broadcast => &mut self.buffers.unreliable,
            MessageDest::All => &mut self.buffers.reliable,
            MessageDest::Init => &mut self.buffers.signon,
            MessageDest::Multicast => &mut self.buffers.multicast,
            MessageDest::One => return Ok(()),
        };
        match used.checked_add(len) {
            Some(new) if new <= limit => {
                *used = new;
                Ok(())
            }
            _ => Err(Overflow),
        }
    }

    /// Appends `len` bytes to QuakeWorld's message buffer `dest` (QW-3.10), every one
    /// [`QW_MAX_MSGLEN`] bytes: `sv.datagram`, the one with `allowoverflow`, is cleared and
    /// takes the bytes when they do not fit, as `SZ_GetSpace` does; `MSG_ONE` goes to the
    /// client's reliable stream and is not kept.
    ///
    /// # Errors
    ///
    /// [`QuakeWorldOverflow::Full`] when the bytes do not fit a buffer without
    /// `allowoverflow`, [`QuakeWorldOverflow::Larger`] when they are more than a whole buffer;
    /// the size is not changed.
    pub fn append_quake_world_message(
        &mut self,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), QuakeWorldOverflow> {
        let (used, overflow) = match dest {
            MessageDest::Broadcast => (&mut self.buffers.unreliable, AllowOverflow::Cleared),
            MessageDest::All => (&mut self.buffers.reliable, AllowOverflow::Error),
            MessageDest::Init => (&mut self.buffers.signon, AllowOverflow::Error),
            MessageDest::Multicast => (&mut self.buffers.multicast, AllowOverflow::Error),
            MessageDest::One => return Ok(()),
        };
        match used.checked_add(len) {
            Some(new) if new <= QW_MAX_MSGLEN => *used = new,
            _ => match overflow {
                AllowOverflow::Error => return Err(QuakeWorldOverflow::Full),
                AllowOverflow::Cleared if len > QW_MAX_MSGLEN => {
                    return Err(QuakeWorldOverflow::Larger);
                }
                AllowOverflow::Cleared => {
                    *used = len;
                    self.buffers.unreliable_overflowed = true;
                }
            },
        }
        Ok(())
    }

    /// QuakeWorld's `SV_FlushSignon` (QW-3.10), after each spawn function of the map: once
    /// the signon buffer holds [`QW_SIGNON_FLUSH`] bytes or more, a new, empty one; the
    /// eighth is an error.
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the buffer must move on and seven are in use, id's
    /// `sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1`.
    pub fn flush_quake_world_signon(&mut self) -> Result<(), Overflow> {
        if self.buffers.signon < QW_SIGNON_FLUSH {
            return Ok(());
        }
        let next = self.buffers.extra_signon_buffers.saturating_add(1);
        if next >= QW_MAX_SIGNON_BUFFERS.saturating_sub(1) {
            return Err(Overflow);
        }
        // `sv.signon_buffer_size[sv.num_signon_buffers-1] = sv.signon.cursize;`
        if let Some(size) = self
            .buffers
            .quake_world_signon_sizes
            .get_mut(self.buffers.extra_signon_buffers)
        {
            *size = self.buffers.signon;
        }
        self.buffers.extra_signon_buffers = next;
        self.buffers.signon = 0;
        Ok(())
    }

    /// vkQuake's `SV_ReserveSignonSpace (bytes)` (BUILTIN-18.40): a new, empty signon buffer
    /// when the bytes do not fit in the last, at most [`VKQUAKE_MAX_SIGNON_BUFFERS`]; the write
    /// that follows is [`Self::append_message`]'s.
    ///
    /// # Errors
    ///
    /// [`Overflow`] when a new buffer is needed and there are already 256, vkQuake's
    /// `SV_AddSignonBuffer overflow`.
    pub fn reserve_signon(&mut self, bytes: usize) -> Result<(), Overflow> {
        if self.buffers.signon.saturating_add(bytes) > VKQUAKE_SIGNON_SIZE {
            if self.buffers.extra_signon_buffers.saturating_add(1) >= VKQUAKE_MAX_SIGNON_BUFFERS {
                return Err(Overflow);
            }
            self.buffers.extra_signon_buffers = self.buffers.extra_signon_buffers.saturating_add(1);
            self.buffers.signon = 0;
        }
        Ok(())
    }
}
