// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/net_udp.c, NET_CompareAdr, NET_CompareBaseAdr, NET_AdrToString, NET_StringToAdr

//! QuakeWorld's network addresses (`docs/spec/quakeworld.md`, QW-21.1): `netadr_t`, its
//! comparisons, its text read and written, and the addresses the server and its local clients
//! have.

use core::fmt;

use crate::host_commands::atoi;

/// The loopback address, `127.0.0.1`, which every local client and the server share.
const LOOPBACK: [u8; 4] = [127, 0, 0, 1];
/// `INADDR_ANY`, 0.0.0.0, which `NET_StringToAdr`'s address starts as.
const INADDR_ANY: [u8; 4] = [0; 4];
/// `INADDR_NONE`, which `inet_addr` gives for an address it cannot read (QW-21.15).
const INADDR_NONE: [u8; 4] = [u8::MAX; 4];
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

    /// The IP's four bytes, in the order written.
    #[must_use]
    pub const fn ip(self) -> [u8; 4] {
        self.ip
    }

    /// `NET_BaseAdrToString`: `"%i.%i.%i.%i"`, the IP alone.
    #[must_use]
    pub fn base_text(self) -> String {
        let [a, b, c, d] = self.ip;
        format!("{a}.{b}.{c}.{d}")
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

    /// `NET_StringToAdr` (QW-21.15): `text` up to its first `:` is the IP, and the port is
    /// `htons(atoi(...))` of the text after its last, 0 with none. An IP that starts with a
    /// digit is `inet_addr`'s, here four numbers 0 to 255 between dots, `INADDR_NONE`,
    /// 255.255.255.255, for anything else; `None` for a host name, which the host does not
    /// look up.
    #[must_use]
    pub fn from_text(text: &[u8]) -> Option<Self> {
        let host_end = text.iter().position(|&b| b == b':').unwrap_or(text.len());
        let host = text.get(..host_end).unwrap_or_default();
        let port = text.iter().rposition(|&b| b == b':').map_or(0, |colon| {
            // `htons` of an int: its low 16 bits.
            let port = atoi(text.get(colon.saturating_add(1)..).unwrap_or_default());
            u16::try_from(port & i32::from(u16::MAX)).unwrap_or(0)
        });
        if !host.first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let mut ip = INADDR_ANY;
        let mut parts = host.split(|&b| b == b'.');
        let read = ip.iter_mut().all(|byte| {
            parts
                .next()
                .filter(|part| !part.is_empty() && part.iter().all(u8::is_ascii_digit))
                .and_then(|part| core::str::from_utf8(part).ok()?.parse::<u8>().ok())
                .is_some_and(|value| {
                    *byte = value;
                    true
                })
        });
        let ip = if read && parts.next().is_none() {
            ip
        } else {
            INADDR_NONE
        };
        Some(Self { ip, port })
    }

    /// Whether the IP is the loopback's, `htonl(INADDR_LOOPBACK)`.
    #[must_use]
    pub const fn is_loopback(self) -> bool {
        self.same_base(Self::SERVER)
    }
}

/// A packet sent outside a link, `NET_SendPacket`'s, from one address to another (QW-21.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Datagram {
    /// The address it came from.
    pub(crate) from: NetAdr,
    /// The address it went to.
    pub(crate) to: NetAdr,
    /// Its bytes.
    pub(crate) data: Vec<u8>,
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
