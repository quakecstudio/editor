// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The packets read, which later ones are read against.

use qs_sim::protocol::quakeworld::UPDATE_BACKUP;

use crate::client::quakeworld::entities::Frame;

/// `cl.frames` and where in them the client stands.
#[derive(Clone, Debug)]
pub(super) struct Packets {
    /// `cl.frames`, indexed by sequence `& UPDATE_MASK`.
    pub(super) frames: Vec<Frame>,
    /// `cl.parsecount`, the client's sequence the last packet read answered.
    pub(super) parsecount: u32,
    /// `parsecounttime`, when that sequence was sent.
    pub(super) parsecounttime: f64,
    /// `cl.validsequence`: the sequence whose packet entities were last read whole, 0 for
    /// none.
    pub(super) validsequence: u32,
}

impl Default for Packets {
    fn default() -> Self {
        Self {
            frames: vec![Frame::default(); UPDATE_BACKUP],
            parsecount: 0,
            parsecounttime: 0.0,
            validsequence: 0,
        }
    }
}
