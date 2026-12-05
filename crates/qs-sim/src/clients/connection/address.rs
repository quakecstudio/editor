// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/net_udp.c, NET_CompareAdr, NET_CompareBaseAdr, NET_AdrToString

//! QuakeWorld's network addresses (`docs/spec/quakeworld.md`, QW-21.1): `netadr_t`, its
//! comparisons and its text, and the addresses the server and its local clients have.

use core::fmt;

/// The loopback address, `127.0.0.1`, which every local client and the server share.
const LOOPBACK: [u8; 4] = [127, 0, 0, 1];
/// `PORT_SERVER`, 27500: the server's port.
const PORT_SERVER: u16 = 27500;
/// The port of the first local client, 27001, as the oracle's client 0 has (QW-21.1).
const FIRST_CLIENT_PORT: u16 = 27001;
/// The qport of the first local client, 1000, as the oracle's client 0 sends (QW-21.1).
const FIRST_CLIENT_QPORT: u16 = 1000;

/// `netadr_t`: an IPv4 address and a port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetAdr {
    ip: [u8; 4],
    port: u16,
}

impl NetAdr {
    /// The server's address, `127.0.0.1:27500`.
    pub const SERVER: Self = Self {
        ip: LOOPBACK,
        port: PORT_SERVER,
    };

    /// The address `ip` and `port`.
    #[must_use]
    pub const fn new(ip: [u8; 4], port: u16) -> Self {
        Self { ip, port }
    }

    /// The address and qport of local client `n`, from 0: `127.0.0.1:27001` and 1000 for the
    /// first, each next one a port and a qport on (QW-21.1).
    #[must_use]
    pub const fn local_client(n: u16) -> (Self, u16) {
        (
            Self {
                ip: LOOPBACK,
                port: FIRST_CLIENT_PORT.wrapping_add(n),
            },
            FIRST_CLIENT_QPORT.wrapping_add(n),
        )
    }

    /// `NET_CompareBaseAdr`: the same IP, whatever the port.
    #[must_use]
    pub const fn same_base(self, other: Self) -> bool {
        let [a0, a1, a2, a3] = self.ip;
        let [b0, b1, b2, b3] = other.ip;
        a0 == b0 && a1 == b1 && a2 == b2 && a3 == b3
    }

    /// The port.
    #[must_use]
    pub const fn port(self) -> u16 {
        self.port
    }

    /// The same IP with `port`, as `SV_ReadPackets` fixes up a translated port.
    #[must_use]
    pub const fn with_port(self, port: u16) -> Self {
        Self { port, ..self }
    }

    /// Whether the IP is the loopback's, `htonl(INADDR_LOOPBACK)`.
    #[must_use]
    pub const fn is_loopback(self) -> bool {
        self.same_base(Self::SERVER)
    }
}

impl fmt::Display for NetAdr {
    /// `NET_AdrToString`: `"%i.%i.%i.%i:%i"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.ip;
        write!(f, "{a}.{b}.{c}.{d}:{}", self.port)
    }
}

#[cfg(test)]
mod tests;
