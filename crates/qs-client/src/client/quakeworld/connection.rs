// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The client's end of the connection, which is `cls`'s and so outlasts a level.

use qs_sim::quakeworld_client::{NetAdr, Netchan, Side};

use super::{NET_TIMINGS, Stage, connectionless};

/// The connection to the server, and what waits to be sent on it.
#[derive(Clone, Debug)]
pub(super) struct Connection {
    pub(super) stage: Stage,
    /// `cls.netchan`, the client's end of the connection (QW-14.9).
    pub(super) netchan: Netchan,
    /// `cls.latency`.
    pub(super) latency: f64,
    /// `realtime`, the client's clock (QW-14.9).
    pub(super) realtime: f64,
    /// `oldrealtime`, when its last frame ran.
    pub(super) oldrealtime: f64,
    /// `packet_latency`, `CL_CalcNet`'s record of the last `NET_TIMINGS` sequences.
    pub(super) packet_latency: Vec<i32>,
    /// The move the input made for the next command, `CL_BaseMove`'s, with the impulse not
    /// yet sent.
    pub(super) pending: qs_sim::UserCmd,
    /// The packets the client sent this frame, for the host to carry.
    pub(super) sent: Vec<Vec<u8>>,
    /// The out-of-band state of `cls`, connecting and after (QW-21.10).
    pub(super) connecting: connectionless::Connecting,
}

impl Connection {
    /// A connection to no server yet, `qport` its `cls.qport` (QW-21.1).
    pub(super) fn new(qport: u16) -> Self {
        Self {
            stage: Stage::Connected,
            // `memset`'s channel, to no address, until the server's connection.
            netchan: Netchan::setup(
                Side::Client {
                    qport: i32::from(qport),
                },
                NetAdr::default(),
                0.0,
            ),
            latency: 0.0,
            realtime: 0.0,
            oldrealtime: 0.0,
            packet_latency: vec![0; NET_TIMINGS],
            pending: qs_sim::UserCmd::default(),
            sent: Vec::new(),
            connecting: connectionless::Connecting::default(),
        }
    }
}
