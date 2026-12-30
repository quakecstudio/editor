// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_ConnectionlessPacket, CL_ReadPackets, CL_CheckForResend, CL_SendConnectPacket, CL_BeginServerConnect, CL_Disconnect

//! The QuakeWorld client's out-of-band packets (`docs/spec/quakeworld.md`, QW-21.10 to
//! QW-21.13): what it reads from any address, how it connects, asking for a challenge every
//! five seconds until the server answers, and its connection timing out.

use qc_builtins::info::{HighChars, InfoString, MAX_INFO_STRING};
use qs_sim::atoi;
use qs_sim::protocol::quakeworld::{
    A2A_ACK, A2A_PING, A2C_CLIENT_COMMAND, A2C_PRINT, CLC_STRINGCMD, OUT_OF_BAND, PROTOCOL_VERSION,
    S2C_CHALLENGE, S2C_CONNECTION,
};
use qs_sim::quakeworld_client::{NetAdr, Netchan, Side};

use super::{Client, Event, QuakeWorld, Stage};
use crate::client::{GameState, GameStateError};
use crate::message::Reader;

/// `if (connect_time && realtime - connect_time < 5.0) return;`: how long the client waits
/// for an answer before it asks for a challenge again.
const RESEND_SECONDS: f64 = 5.0;
/// `char cmdtext[2048]; strncpy(cmdtext, s, sizeof(cmdtext) - 1);`.
const CMDTEXT_LIMIT: usize = 2047;
/// `final[0] = clc_stringcmd; strcpy (final+1, "drop");`, sent three times.
const DROP_SENDS: usize = 3;
/// `if (net_message.cursize < 8)`: a packet shorter than a netchan's two sequences.
const RUNT_BYTES: usize = 8;
/// The rule `CL_ConnectionlessPacket` prints around a refused client command.
const RULE: &[u8] = b"===========================\n";

/// `connect_time`: when the client last asked for a challenge or sent its `connect`, "for
/// connection retransmits".
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum ConnectTime {
    /// `-1`: not connecting.
    #[default]
    Idle,
    /// `0`: `CL_BeginServerConnect`, which asks at once.
    Begun,
    /// The `realtime` it last asked.
    At(f64),
}

/// `allowremotecmd`: whether a client command packet from this machine runs without the
/// `localid` (QW-21.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RemoteCommands {
    /// `true`: until the client first connects.
    #[default]
    Allowed,
    /// `false`: "localid required now for remote cmds".
    NeedLocalId,
}

/// The client's out-of-band state, `cls`'s and `cl_main.c`'s statics (QW-21.10).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Connecting {
    /// `cls.servername`'s address, the server's.
    server: NetAdr,
    connect_time: ConnectTime,
    /// `cls.challenge`, from the server's last `S2C_CHALLENGE`.
    challenge: i32,
    /// `cls.userinfo`, which the `connect` packet carries.
    userinfo: InfoString,
    remote_commands: RemoteCommands,
    /// The `localid` setting, which a client command packet must give once connected.
    localid: Vec<u8>,
    /// The out-of-band packets the client sent and where to, for the host to carry.
    sent: Vec<(NetAdr, Vec<u8>)>,
}

impl Connecting {
    /// `cls.challenge`.
    pub(super) const fn challenge(&self) -> i32 {
        self.challenge
    }
}

impl Default for Connecting {
    fn default() -> Self {
        Self {
            server: NetAdr::SERVER,
            connect_time: ConnectTime::Idle,
            challenge: 0,
            userinfo: InfoString::new(MAX_INFO_STRING),
            remote_commands: RemoteCommands::Allowed,
            localid: Vec::new(),
            sent: Vec::new(),
        }
    }
}

/// C's `isspace` in the C locale.
const fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t'..=b'\r')
}

impl QuakeWorld {
    /// `NET_SendPacket` of `data` to `to` after `Netchan_OutOfBand`'s `-1` header.
    fn send_out_of_band(&mut self, to: NetAdr, data: &[u8]) {
        // QW-26.5: "`zoid, no input in demo playback mode`".
        if self.demos.playing() {
            return;
        }
        let mut packet = OUT_OF_BAND.to_vec();
        packet.extend_from_slice(data);
        self.connection.connecting.sent.push((to, packet));
    }

    /// `CL_SendConnectPacket` (QW-21.11): while disconnected, `connect_time` is now, `*ip` in
    /// the userinfo the server's address, and "`connect %i %i %i \"%s\"\n`" of the protocol,
    /// `cls.qport`, the challenge and the userinfo goes to the server.
    fn send_connect_packet(&mut self) {
        if self.connection.stage != Stage::Disconnected {
            return;
        }
        self.connection.connecting.connect_time = ConnectTime::At(self.connection.realtime);
        let server = self.connection.connecting.server;
        let _refused = self.connection.connecting.userinfo.set_value_for_star_key(
            b"*ip",
            server.to_string().as_bytes(),
            HighChars::Client,
        );
        let mut text = format!(
            "connect {PROTOCOL_VERSION} {} {} \"",
            self.qport, self.connection.connecting.challenge
        )
        .into_bytes();
        text.extend_from_slice(self.connection.connecting.userinfo.as_bytes());
        text.extend_from_slice(b"\"\n");
        self.send_out_of_band(server, &text);
    }

    /// `CL_CheckForResend` (QW-21.11): while connecting and disconnected, at once after
    /// `CL_BeginServerConnect` or five seconds after it last asked, "`Connecting to %s...\n`"
    /// and a `getchallenge` to the server.
    fn check_for_resend(&mut self, events: &mut Vec<Event>) {
        if self.connection.stage != Stage::Disconnected {
            return;
        }
        match self.connection.connecting.connect_time {
            ConnectTime::Idle => return,
            ConnectTime::At(when) if self.connection.realtime - when < RESEND_SECONDS => return,
            ConnectTime::Begun | ConnectTime::At(_) => {}
        }
        self.connection.connecting.connect_time = ConnectTime::At(self.connection.realtime);
        let server = self.connection.connecting.server;
        events.push(Event::Print(
            format!("Connecting to {server}...\n").into_bytes(),
        ));
        self.send_out_of_band(server, b"getchallenge\n");
    }

    /// `CL_ConnectionlessPacket`'s `A2C_CLIENT_COMMAND` (QW-21.10): the command of a packet
    /// from this machine runs while remote commands are allowed, or when its `localid`, white
    /// space trimmed, is the client's; else the refusal is printed, and with a `localid` set
    /// it is cleared.
    fn client_command_packet(&mut self, from: NetAdr, r: &mut Reader<'_>) -> Vec<Event> {
        let mut events = vec![Event::Print(b"client command\n".to_vec())];
        // `net_local_adr` is the loopback's: the host and its clients are one machine.
        if !from.is_loopback() {
            events.push(Event::Print(
                b"Command packet from remote host.  Ignored.\n".to_vec(),
            ));
            return events;
        }
        let mut cmdtext = r.string();
        cmdtext.truncate(CMDTEXT_LIMIT);
        let id = r.string();
        let start = id.iter().position(|&b| !is_c_space(b)).unwrap_or(id.len());
        let end = id
            .iter()
            .rposition(|&b| !is_c_space(b))
            .map_or(start, |at| at.saturating_add(1));
        let id = id.get(start..end).unwrap_or_default();
        let localid = &self.connection.connecting.localid;
        if self.connection.connecting.remote_commands == RemoteCommands::NeedLocalId
            && (localid.is_empty() || localid.as_slice() != id)
        {
            events.push(Event::Print(RULE.to_vec()));
            if localid.is_empty() {
                events.push(Event::Print(
                    b"Command packet received from local host, but no localid has been set.  \
                      You may need to upgrade your server browser.\n"
                        .to_vec(),
                ));
                events.push(Event::Print(RULE.to_vec()));
                return events;
            }
            let mut text =
                b"Invalid localid on command packet received from local host. \n|".to_vec();
            text.extend_from_slice(id);
            text.extend_from_slice(b"| != |");
            text.extend_from_slice(localid);
            text.extend_from_slice(
                b"|\nYou may need to reload your server browser and QuakeWorld.\n",
            );
            events.push(Event::Print(text));
            events.push(Event::Print(RULE.to_vec()));
            // `Cvar_Set("localid", "");`
            events.push(Event::StuffText(b"localid \"\"\n".to_vec()));
            return events;
        }
        events.push(Event::StuffText(cmdtext));
        self.connection.connecting.remote_commands = RemoteCommands::NeedLocalId;
        events
    }

    /// `CL_ConnectionlessPacket` (QW-21.10): `packet`, out of band from `from`, its address
    /// printed first, then by its first byte after the header: a connection, a client command
    /// from this machine, a print, a ping, a challenge, or unknown.
    fn connectionless_packet(&mut self, from: NetAdr, packet: &[u8]) -> Vec<Event> {
        let mut r = Reader::new(packet);
        // "skip the -1"
        let _header = r.long();
        // `MSG_ReadByte`, -1 past the end, which `%c` prints as its low byte.
        let c = u8::try_from(r.byte()).unwrap_or(u8::MAX);
        // QW-26.5: "`if (!cls.demoplayback) Con_Printf ("%s: ", NET_AdrToString (net_from));`".
        let playing = self.demos.playing();
        let mut events = Vec::new();
        if !playing {
            events.push(Event::Print(format!("{from}: ").into_bytes()));
        }
        match c {
            S2C_CONNECTION => {
                events.push(Event::Print(b"connection\n".to_vec()));
                if self.connection.stage.connected() {
                    if !playing {
                        events.push(Event::Print(b"Dup connect received.  Ignored.\n".to_vec()));
                    }
                    return events;
                }
                self.connection.netchan = Netchan::setup(
                    Side::Client {
                        qport: i32::from(self.qport),
                    },
                    from,
                    self.connection.realtime,
                );
                self.connection.connecting.server = from;
                self.forward(b"new");
                self.connection.stage = Stage::Connected;
                events.push(Event::Print(b"Connected.\n".to_vec()));
                // "localid required now for remote cmds"
                self.connection.connecting.remote_commands = RemoteCommands::NeedLocalId;
            }
            A2C_CLIENT_COMMAND => events.extend(self.client_command_packet(from, &mut r)),
            A2C_PRINT => {
                events.push(Event::Print(b"print\n".to_vec()));
                // `Con_Print (s);`
                events.push(Event::Print(r.string()));
            }
            A2A_PING => {
                events.push(Event::Print(b"ping\n".to_vec()));
                self.send_out_of_band(from, &[A2A_ACK, 0]);
            }
            S2C_CHALLENGE => {
                events.push(Event::Print(b"challenge\n".to_vec()));
                self.connection.connecting.challenge = atoi(&r.string());
                self.send_connect_packet();
            }
            other => {
                let mut text = b"unknown:  ".to_vec();
                text.extend_from_slice(&[other, b'\n']);
                events.push(Event::Print(text));
            }
        }
        events
    }

    /// `CL_BeginServerConnect` (QW-21.11): `connect_time = 0`, then `CL_CheckForResend`.
    pub(super) fn begin_server_connect(&mut self, events: &mut Vec<Event>) {
        self.connection.connecting.connect_time = ConnectTime::Begun;
        self.check_for_resend(events);
    }

    /// `CL_ReadPackets`' timeout (QW-21.12): a client not disconnected that has accepted no
    /// packet for longer than `cl_timeout` seconds.
    fn timed_out(&self) -> bool {
        self.connection.stage.connected()
            && self.connection.realtime - f64::from(self.connection.netchan.last_received())
                > f64::from(self.settings.timeout)
    }
}

impl Client {
    /// `CL_BeginServerConnect` (QW-21.11): the client, disconnected, connects to `server` with
    /// `userinfo`, `connect_time = 0`, and asks it for a challenge at once. What it printed.
    ///
    /// # Errors
    ///
    /// [`GameStateError::NotQuakeWorld`] for a client of another game.
    pub fn begin_server_connect(
        &mut self,
        server: NetAdr,
        userinfo: InfoString,
    ) -> Result<Vec<Event>, GameStateError> {
        let qw = self.qw_mut().ok_or(GameStateError::NotQuakeWorld)?;
        qw.connection.stage = Stage::Disconnected;
        qw.missing_model = None;
        qw.connection.connecting.server = server;
        qw.connection.connecting.userinfo = userinfo;
        let mut events = Vec::new();
        qw.begin_server_connect(&mut events);
        Ok(events)
    }

    /// `CL_Reconnect_f` (QW-22.6): every sound stopped; a client connected prints
    /// "`reconnecting...\n`" and writes `new` on its link, and any other disconnects and
    /// connects to its server again.
    pub(super) fn reconnect_quake_world(&mut self, events: &mut Vec<Event>) {
        events.push(Event::StopAllSounds);
        if let Some(qw) = self.qw_mut()
            && qw.connection.stage == Stage::Connected
        {
            events.push(Event::Print(b"reconnecting...\n".to_vec()));
            qw.forward(b"new");
            return;
        }
        self.disconnect_quake_world(events);
        if let Some(qw) = self.qw_mut() {
            qw.begin_server_connect(events);
        }
    }

    /// The `localid` setting, which a client command packet from this machine must give once
    /// the client has connected (QW-21.10).
    pub fn set_local_id(&mut self, localid: &[u8]) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.connection.connecting.localid = localid.to_vec();
        }
    }

    /// `CL_ConnectionlessPacket` (QW-21.10) of `packet`, sent to the client out of band from
    /// `from`, read now: what it printed and asked for. Nothing for a client of Quake's
    /// protocol.
    pub fn connectionless_packet(&mut self, from: NetAdr, packet: &[u8]) -> Vec<Event> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or_else(Vec::new, |qw| {
            // QW-26.2: `CL_GetMessage` writes every packet it reads to a recording.
            let realtime = qw.connection.realtime;
            qw.demos.write_message(realtime, packet);
            qw.connectionless_packet(from, packet)
        })
    }

    /// The out-of-band packets the client sent since the last call and where to, oldest
    /// first, for the host to carry.
    pub fn take_sent_out_of_band(&mut self) -> Vec<(NetAdr, Vec<u8>)> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map_or_else(Vec::new, |qw| {
            core::mem::take(&mut qw.connection.connecting.sent)
        })
    }

    /// `CL_ReadPackets`' packet before `CL_ParseServerMessage` (QW-21.10, QW-21.12): one out
    /// of band is read as such, and a runt printed and passed over; `None` for either, else
    /// the packet's messages when its link accepts it, with the time it did.
    pub(super) fn accept_packet(
        &mut self,
        packet: &[u8],
        events: &mut Vec<Event>,
    ) -> Option<Vec<u8>> {
        let qw = self.qw_mut()?;
        let from = qw.connection.connecting.server;
        if packet.starts_with(&OUT_OF_BAND) {
            events.extend(qw.connectionless_packet(from, packet));
            return None;
        }
        if packet.len() < RUNT_BYTES {
            events.push(Event::Print(format!("{from}: Runt packet\n").into_bytes()));
            return None;
        }
        let payload = qw
            .connection
            .netchan
            .process(packet, qw.connection.realtime, qw.settings.shown)
            .map(<[u8]>::to_vec);
        qw.print_netchan(events);
        payload
    }

    /// `CL_ReadPackets`' timeout (QW-21.12): "`\nServer connection timed out.\n`" and
    /// `CL_Disconnect` once no packet has come for `cl_timeout` seconds.
    pub(super) fn check_timeout(&mut self, events: &mut Vec<Event>) {
        if self.qw_mut().is_some_and(|qw| qw.timed_out()) {
            events.push(Event::Print(b"\nServer connection timed out.\n".to_vec()));
            self.disconnect_quake_world(events);
        }
    }

    /// `Host_Frame`'s `CL_CheckForResend` (QW-21.11), which runs in place of `CL_SendCmd`
    /// while the client is disconnected; whether it was.
    pub(super) fn resend_if_disconnected(&mut self, events: &mut Vec<Event>) -> bool {
        let Some(qw) = self.qw_mut() else {
            return false;
        };
        qw.check_for_resend(events);
        qw.connection.stage == Stage::Disconnected
    }

    /// `CL_Disconnect` (QW-21.13): not connecting any more and every sound stopped; a client
    /// not disconnected sends `drop` three times and is disconnected. `Cam_Reset` and
    /// `CL_StopUpload` either way.
    pub(super) fn disconnect_quake_world(&mut self, events: &mut Vec<Event>) {
        events.push(Event::StopAllSounds);
        let Some(qw) = self.qw_mut() else {
            return;
        };
        qw.connection.connecting.connect_time = ConnectTime::Idle;
        // QW-26.4, QW-26.5: a demo being played stops; a client not disconnected ends the
        // demo it records.
        if qw.demos.playing() {
            qw.stop_playback();
        } else if qw.connection.stage != Stage::Disconnected {
            if qw.demos.recording() {
                events.extend(self.stop_quakeworld_recording());
            }
            let Some(qw) = self.qw_mut() else {
                return;
            };
            let realtime = qw.connection.realtime;
            let mut drop = vec![CLC_STRINGCMD];
            drop.extend_from_slice(b"drop\0");
            for _ in 0..DROP_SENDS {
                if let Some(packet) =
                    qw.connection
                        .netchan
                        .transmit(&drop, realtime, qw.settings.shown)
                {
                    qw.connection.sent.push(packet);
                }
            }
            qw.print_netchan(events);
            qw.connection.stage = Stage::Disconnected;
        }
        let Some(qw) = self.qw_mut() else {
            return;
        };
        qw.cam.reset();
        // QW-24.1: "`if (cls.download) { fclose(cls.download); cls.download = NULL; }`".
        qw.download.close();
        self.stop_upload();
    }
}

#[cfg(test)]
mod tests;
