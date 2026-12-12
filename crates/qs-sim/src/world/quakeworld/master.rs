// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, Master_Heartbeat, Master_Shutdown
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_SetMaster_f, SV_Heartbeat_f

//! QuakeWorld's master servers (`docs/spec/quakeworld.md`, QW-23.2): the addresses the
//! operator's `setmaster` names, the heartbeat the server sends them every five minutes, and
//! the word it sends them when it shuts down.

use qc_progs::Progs;

use super::{World, WorldError};
use crate::clients::Lifecycle;
use crate::clients::connection::NetAdr;
use crate::host_commands::Words;
use crate::protocol::quakeworld::A2A_PING;

/// `MAX_MASTERS`, "max recipients for heartbeat packets".
const MAX_MASTERS: usize = 8;
/// `HEARTBEAT_SECONDS`, the time between heartbeats.
const HEARTBEAT_SECONDS: f64 = 300.0;
/// `PORT_MASTER`, `BigShort (27000)`, the port of a master named without one.
const PORT_MASTER: u16 = 27000;
/// `S2M_HEARTBEAT`, "+ serverinfo + userlist + fraglist".
const S2M_HEARTBEAT: u8 = b'a';
/// `S2M_SHUTDOWN`.
const S2M_SHUTDOWN: u8 = b'C';
/// `SV_Heartbeat_f`'s `svs.last_heartbeat = -9999;`: the next frame sends one.
const HEARTBEAT_NOW: f64 = -9999.0;
/// `SV_SetMaster_f`'s `svs.last_heartbeat = -99999;`.
const HEARTBEAT_AFTER_SETMASTER: f64 = -99999.0;

/// `master_adr`, `svs.last_heartbeat` and `svs.heartbeat_sequence`, which no level clears.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Masters {
    /// `master_adr[MAX_MASTERS]`, a master for each port not 0.
    adr: [NetAdr; MAX_MASTERS],
    /// `svs.last_heartbeat`, the `realtime` of the last heartbeat.
    last_heartbeat: f64,
    /// `svs.heartbeat_sequence`, the heartbeats sent.
    heartbeat_sequence: i32,
}

impl Masters {
    /// The masters with a port, `if (master_adr[i].port)`.
    fn named(&self) -> impl Iterator<Item = NetAdr> + '_ {
        self.adr.iter().copied().filter(|adr| adr.port() != 0)
    }
}

impl World {
    /// `SV_SetMaster_f` (QW-23.2): the masters forgotten, then each argument read as an
    /// address, `none` or one that cannot be read printing `Setting nomaster mode.` and
    /// stopping, port 27000 for none, and each sent a ping; then a heartbeat is due.
    pub(super) fn setmaster_operator(&mut self, words: &Words) {
        let masters = &mut self.builtins.quakeworld.masters;
        masters.adr = Default::default();
        // id's `master_adr[i-1]` past the eighth writes past the array: not modelled, the
        // rest are not read (QW-23.2).
        for (slot, word) in words.argv.iter().skip(1).take(MAX_MASTERS).enumerate() {
            let adr = (word.as_slice() != b"none")
                .then(|| NetAdr::from_text(word))
                .flatten();
            let Some(mut adr) = adr else {
                self.print("Setting nomaster mode.\n");
                return;
            };
            if adr.port() == 0 {
                adr = adr.with_port(PORT_MASTER);
            }
            if let Some(master) = self.builtins.quakeworld.masters.adr.get_mut(slot) {
                *master = adr;
            }
            self.print(format!("Master server at {adr}\n"));
            self.print("Sending a ping.\n");
            self.builtins.quakeworld.send_packet(adr, vec![A2A_PING, 0]);
        }
        self.builtins.quakeworld.masters.last_heartbeat = HEARTBEAT_AFTER_SETMASTER;
    }

    /// `SV_Heartbeat_f` (QW-23.2): a heartbeat due at the next frame.
    pub(super) fn heartbeat_operator(&mut self) {
        self.builtins.quakeworld.masters.last_heartbeat = HEARTBEAT_NOW;
    }

    /// `Master_Heartbeat` (QW-23.2), at the end of each frame: once five minutes have passed
    /// since the last, the next heartbeat, its count and the clients connected or spawned,
    /// `"%c\n%i\n%i\n"`, sent to each master.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error, from a print redirected.
    pub(super) fn master_heartbeat(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let realtime = self.builtins.quakeworld.realtime;
        let masters = &mut self.builtins.quakeworld.masters;
        if realtime - masters.last_heartbeat < HEARTBEAT_SECONDS {
            return Ok(());
        }
        masters.last_heartbeat = realtime;
        let active = self
            .maxplayers()
            .ids()
            .filter(|&id| {
                self.builtins
                    .messages
                    .clients
                    .get(id)
                    .and_then(|slot| match slot.lifecycle() {
                        Lifecycle::QuakeWorld(client) => Some(&**client),
                        Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                    })
                    .is_some_and(|state| state.connection.is_active())
            })
            .count();
        let masters = &mut self.builtins.quakeworld.masters;
        masters.heartbeat_sequence = masters.heartbeat_sequence.wrapping_add(1);
        let text = format!(
            "{}\n{}\n{active}\n",
            char::from(S2M_HEARTBEAT),
            masters.heartbeat_sequence
        );
        self.send_to_masters(progs, text.as_bytes())
    }

    /// `Master_Shutdown` (QW-23.2): `"%c\n"` of `S2M_SHUTDOWN` sent to each master, each
    /// printed as a heartbeat is.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error, from a print redirected.
    pub(super) fn master_shutdown(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        self.send_to_masters(progs, &[S2M_SHUTDOWN, b'\n'])
    }

    /// `data` sent to each master, `"Sending heartbeat to %s\n"` printed for each.
    fn send_to_masters(&mut self, progs: &Progs<'_>, data: &[u8]) -> Result<(), WorldError> {
        let named: Vec<NetAdr> = self.builtins.quakeworld.masters.named().collect();
        for adr in named {
            self.con_printf(progs, format!("Sending heartbeat to {adr}\n").as_bytes())?;
            self.builtins.quakeworld.send_packet(adr, data.to_vec());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
