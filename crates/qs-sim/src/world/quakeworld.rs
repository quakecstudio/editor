// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_Frame, SVC_DirectConnect
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteUserCommand, SV_Spawn_f, SV_Begin_f

//! QuakeWorld's server frame and its clients' commands (`docs/spec/quakeworld.md`, QW-5.1 and
//! QW-8): the server runs its physics on its own clock, then reads each client's packet, its
//! string commands first.

use qc_builtins::engine_state::{SetString, StaticBuffer};
use qc_builtins::info::{InfoString, MAX_INFO_STRING};
use qc_progs::{Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;
use qs_units::Vec3;

use super::{World, WorldError};
use crate::clients::connection::{Msg, NetAdr, Pace, Shown};
use crate::clients::{
    ClientId, ClientSlot, Driver, Lifecycle, Link, NO_PING, Phase, Role, SlotKind,
};
use crate::messages::PRINT_HIGH;
use crate::player::CommandTimes;
use crate::pmove::MoveCmd;
use crate::protocol::quakeworld::PrecacheList;
use crate::protocol::quakeworld::{
    CLC_DELTA, CLC_MOVE, CLC_NOP, CLC_STRINGCMD, CLC_TMOVE, CLC_UPLOAD,
};
use crate::server::{Handler, Sender, ServerCall};
use crate::settings::Setting;
use crate::spawn::ParseRules;
use crate::user_commands::{SayTo, atoi, tokenize};

use self::move_message::{ClientMove, ClientReader, MoveMessage, NO_LOSS};

/// `prespawn`'s map checksum word, `check = atoi(Cmd_Argv(3))` (QW-13.8).
const PRESPAWN_CHECK_ARG: usize = 3;
/// `ClientReliableWrite_Begin (host_client, svc_stufftext, 8);` for `stopul`.
const STOPUL_BYTES: usize = 8;

pub(crate) mod admin;
mod connectionless;
mod files;
mod filter;
mod level;
mod log;
mod master;
pub(crate) mod move_message;
pub(crate) mod operator;
mod snap;
mod stats;
#[cfg(test)]
pub(crate) mod tests;
mod ucmds;

pub use self::admin::Cheats;
pub(crate) use self::admin::FloodProt;
pub(crate) use self::connectionless::Challenges;
pub use self::files::{FileRefused, Files, MemoryFiles, ServerFiles};
pub(crate) use self::filter::IpFilters;
pub(crate) use self::level::{KeptClients, Reconnect};
pub(crate) use self::log::ServerLog;
pub(crate) use self::master::Masters;
pub(crate) use self::stats::FrameStats;
mod userinfo;

/// Whether a signon command goes on past the checks it shares with the others (QW-13.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SignonCheck {
    Passed,
    Refused,
}

impl World {
    /// QuakeWorld's `SV_Frame` (QW-5.1): `rand ()`, the clocks moved on by the frame's time as a
    /// float and the physics run unless paused, then each client's packet in slot order, the
    /// console's buffer, and the datagrams emptied as `SV_SendClientMessages` sends them.
    pub(super) fn frame_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<(), WorldError> {
        let start = self.server.quakeworld.stats.begin_frame();
        // "keep the random time dependent"
        let _discarded = self.server.builtins.engine_mut().rng.next_rand();
        if let Some(debugger) = &mut self.server.debugger {
            debugger.begin_frame();
        }
        if !self.server.paused {
            // `void SV_Frame (float time)`: `realtime += time; sv.time += time;`.
            let time = f64::from(double_to_float(frametime));
            self.server.quakeworld.realtime += time;
            self.server.builtins.engine_mut().clock += time;
            self.server.frames.now = self.server.builtins.engine().clock;
        }
        // QW-9.7: `SV_CheckTimeouts ();`.
        self.check_timeouts(progs)?;
        // QW-20.3: `SV_CheckLog ();`, "toggle the log buffer if full".
        self.check_log();
        if !self.server.paused {
            self.call(progs)
                .physics(frametime, &[])
                .map_err(WorldError::Frame)?;
        } else {
            self.call(progs)
                .stand_still(frametime)
                .map_err(WorldError::Frame)?;
        }
        self.do_waiting(progs)?;
        // SV_ReadPackets: the packets sent from outside the world's links, then each client's
        // packet, as the clients send in slot order (QW-21.2).
        self.read_connectionless(progs)?;
        for id in self.maxplayers().ids() {
            self.read_packet_quakeworld(progs, id, frametime)?;
        }
        // SV_GetConsoleCommands and Cbuf_Execute, and each local client's console (NET-7.12).
        self.execute_consoles(progs);
        // QW-9.4: `SV_CheckVars ();`.
        self.check_vars();
        self.do_waiting(progs)?;
        // QW-13.9: SV_SendClientMessages.
        self.send_client_messages(progs)?;
        // QW-23.2: "send a heartbeat to the master if needed".
        self.master_heartbeat(progs)?;
        // QW-23.1: "collect timing statistics".
        self.server.quakeworld.stats.end_frame(start);
        Ok(())
    }

    /// `SV_SendClientMessages` (QW-13.9): the server's messages to the clients' reliable
    /// messages and datagrams, then for each slot in use, a client `stuffcmd` marked dropped,
    /// or a backbuffer moved into its message, a client whose message overflowed dropped,
    /// and, when its packet was read this frame and the rate lets one go, its packet; else the
    /// choke counted. The client reads what it is sent.
    fn send_client_messages(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        self.call(progs)
            .update_to_reliable()
            .map_err(WorldError::Frame)?;
        let realtime = self.server.quakeworld.realtime;
        for id in self.maxplayers().ids() {
            let Some(slot) = self.server.clients.get(id) else {
                continue;
            };
            if !slot.is_in_use() {
                continue;
            }
            let name = slot.name.clone();
            let kind = slot.kind;
            // `if (c->drop) { SV_DropClient(c); c->drop = false; continue; }` (QW-3.9).
            if self.server.builtins.engine_mut().drops.remove(&id.slot()) {
                self.drop_quakeworld(progs, id)?;
                continue;
            }
            let Some(link) = self.link_mut(id) else {
                continue;
            };
            // FTEBI-33.5: a bot of the program's is sent nothing.
            if kind == SlotKind::Bot {
                link.netchan.message.clear();
                link.datagram.clear();
                continue;
            }
            link.move_backbuf();
            if link.netchan.message.overflowed() {
                link.netchan.message.clear();
                link.datagram.clear();
                let mut text = name;
                text.extend_from_slice(b" overflowed\n");
                self.call(progs)
                    .broadcast_print_quakeworld(PRINT_HIGH, &text)
                    .map_err(WorldError::Frame)?;
                self.drop_quakeworld(progs, id)?;
                if let Some(link) = self.link_mut(id) {
                    link.send_message = true;
                    // "don't choke this message"
                    link.netchan.cleartime = 0.0;
                }
            }
            let paused = self.server.paused;
            // `if (c->state == cs_spawned)`, read after an overflow's `SV_DropClient`: a client
            // dropped this frame is sent only its reliable message.
            let spawned = self
                .server
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned);
            let Some(link) = self.link_mut(id) else {
                continue;
            };
            if !core::mem::take(&mut link.send_message) {
                continue;
            }
            if !paused && !link.netchan.can_packet(realtime) {
                // "bandwidth choke"
                link.chokecount = link.chokecount.wrapping_add(1);
                continue;
            }
            let packet = if spawned {
                self.call(progs)
                    .send_client_datagram(id, realtime)
                    .map_err(WorldError::Frame)?
            } else {
                // "just update reliable"
                let shown = self.call(progs).shown();
                let packet = self
                    .link_mut(id)
                    .and_then(|link| link.netchan.transmit(&[], realtime, shown));
                self.call(progs)
                    .print_netchan(id)
                    .map_err(WorldError::Frame)?;
                packet
            };
            let Some(slot) = self.server.clients.get_mut(id) else {
                continue;
            };
            let Some(link) = slot.link_mut() else {
                continue;
            };
            if let Some(packet) = packet {
                // `#ifdef SERVERONLY if (ServerPaused()) chan->cleartime = realtime;`
                if paused {
                    link.netchan.cleartime = realtime;
                }
                self.deliver(id, packet);
            }
        }
        if self.profile().starts_as_fte() {
            self.call(progs).clear_send_flags();
        }
        Ok(())
    }

    /// The server's `packet` reaching client `id`: the client reads it after the frame
    /// (QW-13.9), and what it reads is its modelled client's to parse; a client outside the
    /// world reads the packet itself (QW-14.9).
    pub(super) fn deliver(&mut self, id: ClientId, packet: Vec<u8>) {
        let realtime = self.server.quakeworld.realtime;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return;
        };
        let Some(link) = slot.link_mut() else {
            return;
        };
        let read = match link.driver {
            // The oracle's client prints on its own console, with its settings' defaults.
            Driver::Modelled => link
                .client
                .process(&packet, realtime, Shown::default())
                .map(<[u8]>::to_vec),
            Driver::Outside { .. } => Some(packet),
            Driver::Tried(_) => None,
        };
        // A bot the host drives has no client to read what it is sent.
        if let Some(read) = read.filter(|_| slot.kind != SlotKind::HostBot) {
            slot.outbox.push(read);
        }
    }

    /// A local client of the preview host connects in slot `id` as id's client does (QW-14.9):
    /// it asks for a challenge, sends its `connect` with its own userinfo, the oracle's
    /// client's unless its console set a key (QW-15.9), and once connected writes `new` on its
    /// reliable message; the signon goes on over the frames as the server answers. False when
    /// the server refused it.
    pub(super) fn connect_local_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<bool, WorldError> {
        let sent = self.local_userinfo(id);
        self.connect_with_userinfo(progs, id, sent.as_bytes())
    }

    /// Hands the link of local client `id` to a client outside the world (QW-14.9): from now
    /// on the packets the server sends it are given as they are, the commands written for it
    /// are its client's to send, and the server reads the packets [`World::send_packet`]
    /// gives it. Nothing for a slot with no link.
    pub fn drive_from_outside(&mut self, id: ClientId) {
        if let Some(link) = self.link_mut(id) {
            link.driver = Driver::Outside {
                packets: Vec::new(),
            };
        }
    }

    /// When a command that client `id` makes now is run, for one outside the world (QW-14.9). `None`
    /// for any other, whose commands last a frame each.
    #[must_use]
    pub fn command_times(&self, id: ClientId) -> Option<CommandTimes> {
        let slot = self.server.clients.get(id)?;
        let client = match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => client,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => return None,
        };
        let clock = self.server.builtins.engine().clock;
        let lasts = client.lastcmd.lasts();
        let begins = match client.connection.link()?.pace(client.lastcmd, clock) {
            Pace::EachFrame => return None,
            Pace::AsSent { sent: None, .. } => 0.0,
            Pace::AsSent { sent: Some(_), .. } => lasts,
        };
        Some(CommandTimes { begins, lasts })
    }

    /// A packet the outside client of slot `id` sent, which the next frame reads (QW-14.9);
    /// dropped for a slot whose link is not driven from outside, as a packet from no
    /// connection is.
    pub fn send_packet(&mut self, id: ClientId, packet: Vec<u8>) {
        if let Some(Driver::Outside { packets }) = self.link_mut(id).map(|link| &mut link.driver) {
            packets.push(packet);
        }
    }

    /// The string commands written for the outside client of slot `id` since the last call,
    /// which it sends as `clc_stringcmd` (QW-14.9): the server's `new` as it connects and the
    /// commands its console forwards; none for a slot driven by the world's own client.
    pub fn take_client_text(&mut self, id: ClientId) -> Vec<Vec<u8>> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Vec::new();
        };
        if !matches!(
            slot.link_mut().map(|link| &link.driver),
            Some(Driver::Outside { .. })
        ) {
            return Vec::new();
        }
        core::mem::take(&mut slot.commands)
    }

    /// The value of `key` in local client `id`'s own userinfo, `cls.userinfo` (QW-15.9),
    /// such as its `rate`; empty for a key it has not.
    #[must_use]
    pub fn local_userinfo_value(&self, id: ClientId, key: &[u8]) -> Vec<u8> {
        self.local_userinfo(id).value_for_key(key)
    }

    /// A bot the host drives brought into slot `id` as a local client is (BOT-1.2, QW-14.9):
    /// connected with its name and colours in the userinfo, and the server's own CRCs of
    /// `progs/player.mdl` and `progs/eyes.mdl` as `pmodel` and `emodel`, which a client sends
    /// once it loads them, then every signon command its client would send as the server
    /// answers, in its first packet: the lists, `prespawn` with the map's `checksum2`, `spawn`
    /// and `begin`. Its packets are read by no client.
    /// False when the server refused it.
    pub(super) fn bring_in_bot_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        name: &[u8],
        (top, bottom): (i32, i32),
    ) -> Result<bool, WorldError> {
        let checks = self.server.quakeworld.model_checks;
        let mut userinfo = b"\\name\\".to_vec();
        userinfo.extend_from_slice(name);
        userinfo.extend_from_slice(
            format!(
                concat!(
                    "\\topcolor\\{top}\\bottomcolor\\{bottom}\\rate\\2500\\msg\\1\\noaim\\0",
                    "\\pmodel\\{player}\\emodel\\{eyes}",
                ),
                top = top,
                bottom = bottom,
                player = checks.player,
                eyes = checks.eyes,
            )
            .as_bytes(),
        );
        if !self.connect_with_userinfo(progs, id, &userinfo)? {
            return Ok(false);
        }
        // A bot's own userinfo, which what it is stuffed sets (BOT-1.8).
        drop(
            self.local_userinfo
                .insert(id, InfoString::of(&userinfo, MAX_INFO_STRING)),
        );
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.kind = SlotKind::HostBot;
        }
        self.bot_signon_quakeworld(id);
        Ok(true)
    }

    /// A bot the last level kept in slot `id` signs on to this one (QW-22.8): it has no client
    /// to read the server's `reconnect`, so it sends at once what id's client sends on it,
    /// `new`, and then its signon commands.
    pub(super) fn bot_reconnect_quakeworld(&mut self, id: ClientId) {
        self.client_command(id, "new");
        self.bot_signon_quakeworld(id);
    }

    /// The signon commands a bot's client would send as the server answers (BOT-1.2): the
    /// lists, `prespawn` with the map's `checksum2`, `spawn` and `begin`, at once.
    fn bot_signon_quakeworld(&mut self, id: ClientId) {
        let (signon, begin) = self.signon_commands_quakeworld();
        for text in signon.iter().chain([&begin]) {
            self.client_command(id, text);
        }
    }

    /// The commands id's client sends as the server answers its `new` (QW-14.2): the lists from
    /// their first entry, `prespawn` with the map's `checksum2` and `spawn`, each with the
    /// level's `spawncount` the server sent; then `begin`, once its `spawn` is answered.
    pub(crate) fn signon_commands_quakeworld(&self) -> ([String; 4], String) {
        let spawncount = self.server.quakeworld.spawncount;
        let check = self.server.quakeworld.map_checksums.checksum2.cast_signed();
        (
            [
                format!("soundlist {spawncount} 0"),
                format!("modellist {spawncount} 0"),
                format!("prespawn {spawncount} 0 {check}"),
                format!("spawn {spawncount} 0"),
            ],
            format!("begin {spawncount}"),
        )
    }

    /// Slot `id` connected with `userinfo` as id's client connects (QW-14.9, QW-21.17): the
    /// world's own client at the slot's address asks for a challenge and sends its `connect`
    /// with it, and writes `new` once connected; false when the server refused it.
    fn connect_with_userinfo(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        userinfo: &[u8],
    ) -> Result<bool, WorldError> {
        let local = self.local_address(id);
        let connected = self.modelled_connect(progs, local, id, userinfo)? == Some(id);
        self.sync_ping(id);
        if connected {
            // `CL_ConnectionlessPacket`'s `S2C_CONNECTION`: `"new"` on the new link. A client
            // that sends its own steps, as the oracle's schedule does, sends its own `new`.
            self.client_command(id, "new");
        }
        Ok(connected)
    }

    /// The address and qport of the world's own client of slot `id` (QW-21.1).
    #[must_use]
    pub fn local_address(&self, id: ClientId) -> (NetAdr, u16) {
        NetAdr::local_client(u16::try_from(id.slot()).unwrap_or(u16::MAX))
    }

    /// Client `id`'s link with the server, for a slot in use.
    fn link_mut(&mut self, id: ClientId) -> Option<&mut Link> {
        self.server
            .clients
            .get_mut(id)
            .and_then(ClientSlot::link_mut)
    }

    /// Gives `infokey`'s `ping` of client `id` `SV_CalcPing`'s answer as its frames now stand
    /// (QW-12.7).
    fn sync_ping(&mut self, id: ClientId) {
        let ping = self
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
            .and_then(|state| state.connection.link())
            .map_or(NO_PING, Link::ping);
        self.server
            .builtins
            .engine_mut()
            .cvars
            .info_mut()
            .set_ping(id.info_slot(), ping);
    }

    /// One client's packet (QW-8, QW-13.1): before it is connected, its `connect`; after, the
    /// packet its client sends each frame, with the string commands it wrote on its reliable
    /// message and its move. The server reads a packet later than the last it read, and for a
    /// client that is not a zombie times its ping, runs the commands of a reliable message in
    /// it, then the move (QW-11.1).
    fn read_packet_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        frametime: f64,
    ) -> Result<(), WorldError> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        // FTEBI-33.5: a bot of the program's sends nothing, and FTEBI-33.12: moves all the same.
        if slot.kind == SlotKind::Bot && slot.is_in_use() {
            slot.commands.clear();
            let mut call = self.call(progs);
            return call.move_bot(id, frametime).map_err(WorldError::Frame);
        }
        // QW-14.9: a client outside the world sent its own packets, read as they came.
        if let Some(Driver::Outside { packets }) = slot.link_mut().map(|link| &mut link.driver) {
            for packet in core::mem::take(packets) {
                self.read_client_packet(progs, id, &packet)?;
            }
            return Ok(());
        }
        // NAV-3.6: a copy to try moves in.
        let made = slot.cmd;
        if let Some(Driver::Tried(pace)) = slot.link_mut().map(|link| &mut link.driver) {
            let sent = |lasts| MoveCmd::sent(&mut made.clone(), lasts, u32::MAX);
            let Some(cmd) = pace.runs(frametime, sent) else {
                return Ok(());
            };
            return self
                .call(progs)
                .client_move(id, [cmd, cmd, cmd], 0)
                .map_err(WorldError::Frame);
        }
        let commands = core::mem::take(&mut slot.commands);
        if slot.link_mut().is_none() {
            // QW-21.17: the world's own client before it connects, as the oracle's sends its
            // out-of-band steps.
            let local = self.local_address(id);
            for text in commands {
                // QW-23.3: each of these is a packet from the client's address.
                if self.filtered(local.0) {
                    continue;
                }
                let words = tokenize(&text, ParseRules::QuakeWorld);
                match words.argv.first().map_or(&b""[..], Vec::as_slice) {
                    b"getchallenge" => self.modelled_get_challenge(progs, local.0, id)?,
                    b"connect" => {
                        let sent = words.argv.get(1).cloned().unwrap_or_default();
                        if let Some(at) = self.modelled_connect(progs, local, id, &sent)? {
                            self.sync_ping(at);
                        }
                    }
                    _ => {}
                }
            }
            return Ok(());
        }
        let realtime = self.server.quakeworld.realtime;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        let mut moves = match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(&**client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
        .and_then(|state| state.movemessages);
        let Some(link) = slot.link_mut() else {
            return Ok(());
        };
        for text in &commands {
            // `MSG_WriteByte (&cls.netchan.message, clc_stringcmd);` and the command: the
            // oracle's client writes a command only when it fits, and one that does not is never
            // sent.
            let msg = Msg::of(CLC_STRINGCMD).string(text);
            let message = &mut link.client.message;
            if message.len().saturating_add(msg.len()) <= message.max() {
                let _written = message.write(msg.bytes());
            }
            // QW-11.1: the oracle's client counts its moves from its first `soundlist`.
            let words = tokenize(text, ParseRules::QuakeWorld);
            if words.argv.first().map(Vec::as_slice) == Some(b"soundlist")
                && words.argv.get(2).is_some_and(|n| atoi(n) == 0)
            {
                moves = Some(0);
            }
        }
        let moves = moves.map(|m| m.saturating_add(1));
        // QW-11.5: the client's command, empty before its moves count, `memset(cmd, 0,
        // sizeof(*cmd));`, sent with the two before it.
        let cmd = moves.map_or_default(|moves| MoveCmd::sent(&mut slot.cmd, frametime, moves));
        let Some(link) = slot.link_mut() else {
            return Ok(());
        };
        let (cmds, sequence) = link.send_cmd(cmd);
        let message = MoveMessage::write(cmds, sequence, NO_LOSS);
        let Some(packet) = link
            .client
            .transmit(message.bytes(), realtime, Shown::default())
        else {
            return Ok(());
        };
        if let Some(state) = match slot.lifecycle_mut() {
            Lifecycle::QuakeWorld(client) => Some(&mut **client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        } {
            state.movemessages = moves;
        }
        self.read_client_packet(progs, id, &packet)
    }

    /// `SV_ReadPackets` for one packet of client `id` (QW-13.1): the server's end of its link
    /// reads it, and one read marks the client to be sent a packet this frame and, for a client
    /// that is not a zombie, times its ping and runs its messages.
    fn read_client_packet(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        packet: &[u8],
    ) -> Result<(), WorldError> {
        // QW-23.3: `if (SV_FilterPacket ()) { SV_SendBan (); continue; }`.
        let from = self.link_mut(id).map(|link| link.netchan.remote_address);
        if from.is_some_and(|from| self.filtered(from)) {
            return Ok(());
        }
        let realtime = self.server.quakeworld.realtime;
        let sv_time = self.server.builtins.engine().clock;
        let shown = self.call(progs).shown();
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        let zombie = match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => {
                matches!(client.connection.phase(), Some(Phase::Zombie { .. }))
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => false,
        };
        let Some(link) = slot.link_mut() else {
            return Ok(());
        };
        let payload = link
            .netchan
            .process(packet, realtime, shown)
            .map(<[u8]>::to_vec);
        self.call(progs)
            .print_netchan(id)
            .map_err(WorldError::Frame)?;
        let Some(payload) = payload else {
            return Ok(());
        };
        // "this is a valid, sequenced packet, so process it"
        self.server.quakeworld.stats.count_packet();
        let Some(link) = self.link_mut(id) else {
            return Ok(());
        };
        link.send_message = true;
        if zombie {
            return Ok(());
        }
        link.read_packet(realtime, sv_time);
        self.sync_ping(id);
        self.execute_client_message(progs, id, &payload)
    }

    /// `SV_ExecuteClientMessage`'s loop (QW-11.5, QW-13.1) over the messages of client `id`'s
    /// packet: a read past the end drops the client before the next, and so does a byte that
    /// is no message; `clc_nop`, `clc_delta`'s frame, one `clc_move`, run once the client has
    /// spawned and its check byte matches, a second ending the packet, `clc_stringcmd`'s user
    /// command, `clc_tmove`'s position for a spectator, and `clc_upload`'s refusal.
    fn execute_client_message(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        payload: &[u8],
    ) -> Result<(), WorldError> {
        // `seq_hash = cl->netchan.incoming_sequence;`
        let Some((seq_hash, net_drop)) = self
            .link_mut(id)
            .map(|link| (link.netchan.incoming_sequence, link.netchan.drop))
        else {
            return Ok(());
        };
        let mut reader = ClientReader::new(payload);
        let mut move_issued = false;
        loop {
            if reader.badread() {
                return self.drop_bad_message(progs, id, b"SV_ReadClientMessage: badread\n");
            }
            let Some(c) = reader.byte() else {
                return Ok(());
            };
            match c {
                CLC_NOP => {}
                CLC_DELTA => {
                    let sequence = reader.byte();
                    if let Some(link) = self.link_mut(id) {
                        link.delta_sequence = sequence;
                    }
                }
                CLC_MOVE => {
                    // "someone is trying to cheat..."
                    if core::mem::replace(&mut move_issued, true) {
                        return Ok(());
                    }
                    let read = ClientMove::read(&mut reader, seq_hash);
                    if let Some(state) = self.quake_world_client_mut(id) {
                        state.lossage = read.lossage;
                    }
                    if !self.is_spawned(id) {
                        continue;
                    }
                    let mut call = self.call(progs);
                    // "if the checksum fails, ignore the rest of the packet"
                    if read.calculated != read.checksum {
                        return call
                            .failed_command_checksum(id, seq_hash, read)
                            .map_err(WorldError::Frame);
                    }
                    call.client_move(id, read.cmds, net_drop)
                        .map_err(WorldError::Frame)?;
                    let [_, _, newcmd] = read.cmds;
                    // `cl->lastcmd = newcmd; cl->lastcmd.buttons = 0;`
                    if let Some(state) = self.quake_world_client_mut(id) {
                        state.lastcmd = MoveCmd {
                            buttons: 0,
                            ..newcmd
                        };
                    }
                }
                CLC_STRINGCMD => {
                    let text = reader.string();
                    self.execute_user_command(progs, id, &text)?;
                    self.do_waiting(progs)?;
                }
                CLC_TMOVE => {
                    let origin = [reader.coord(), reader.coord(), reader.coord()];
                    // "only allowed by spectators"
                    if self.is_spectator(id) {
                        let ent = id.edict();
                        let mut call = self.call(progs);
                        call.set_vector(ent, "origin", Vec3::from(origin));
                        call.link(ent).map_err(WorldError::Frame)?;
                    }
                }
                CLC_UPLOAD => self.next_upload(progs, id, &mut reader)?,
                _ => {
                    return self.drop_bad_message(
                        progs,
                        id,
                        b"SV_ReadClientMessage: unknown command char\n",
                    );
                }
            }
        }
    }

    /// `Con_Printf (text); SV_DropClient (cl);` for a client message the server cannot read.
    fn drop_bad_message(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        text: &[u8],
    ) -> Result<(), WorldError> {
        self.signon_reply(progs, |call| call.con_printf(text))?;
        self.drop_quakeworld(progs, id)
    }

    /// `SV_ExecuteUserCommand` (QW-13.2, QW-8.4): the command of `ucmds` the first word
    /// names, with what it prints gathered and sent to the client after it; any other is
    /// "Bad user command". FTE's server prints to the client instead, and does some of them in its
    /// own way (FTEBI-38).
    fn execute_user_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        text: &[u8],
    ) -> Result<(), WorldError> {
        self.user_command_from(Sender::Client, progs, id, text)
    }

    /// The command of client `id` that `sender` gave.
    pub(super) fn user_command_from(
        &mut self,
        sender: Sender,
        progs: &Progs<'_>,
        id: ClientId,
        text: &[u8],
    ) -> Result<(), WorldError> {
        let is_ftes = self.profile().starts_as_fte();
        if is_ftes {
            let mut call = self.call(progs);
            let handler = call.handler_of(id, text, sender);
            if handler.map_err(WorldError::Frame)? == Handler::Nobody
                || call
                    .does_client_command(id, text)
                    .map_err(WorldError::Frame)?
            {
                return Ok(());
            }
        }
        let words = tokenize(text, ParseRules::QuakeWorld);
        let first = words.argv.first().map_or(&b""[..], Vec::as_slice);
        if !is_ftes {
            self.call(progs).begin_redirect(id);
        }
        match first {
            b"new" => self.signon_reply(progs, |call| call.new_reply(id))?,
            b"soundlist" => self.list_quakeworld(progs, id, &words.argv, PrecacheList::Sounds)?,
            b"modellist" => self.list_quakeworld(progs, id, &words.argv, PrecacheList::Models)?,
            b"prespawn" => self.prespawn_quakeworld(progs, id, &words.argv)?,
            b"spawn" => self.spawn_quakeworld(progs, id, &words.argv)?,
            b"begin" => self.begin_quakeworld(progs, id, &words.argv)?,
            b"setinfo" => self.setinfo_quakeworld(progs, id, &words.argv)?,
            b"drop" => self.drop_command(progs, id)?,
            b"pings" => self.pings_command(progs, id)?,
            b"rate" => self.rate_command(progs, id, &words.argv)?,
            b"kill" => self.kill_command(progs, id)?,
            b"pause" => self.pause_command(progs, id)?,
            b"msg" => self.msg_command(progs, id, &words.argv)?,
            b"say" => self.say_command(progs, id, &words.argv, &words.args, SayTo::All)?,
            b"say_team" => self.say_command(progs, id, &words.argv, &words.args, SayTo::Team)?,
            b"serverinfo" => self.serverinfo_command(progs)?,
            b"download" => self.download_command(progs, id, &words.argv)?,
            b"nextdl" => self.next_download_command(progs, id)?,
            b"ptrack" => self.ptrack_command(progs, id, &words.argv)?,
            b"snap" => self.no_snap_command(progs, id)?,
            // FTE knows it, and our server does not.
            _ if is_ftes => {}
            _ => {
                let mut print = b"Bad user command: ".to_vec();
                print.extend_from_slice(first);
                print.push(b'\n');
                self.signon_reply(progs, |call| call.con_printf(&print))?;
            }
        }
        self.call(progs).end_redirect().map_err(WorldError::Frame)
    }

    /// Runs `reply`, one of the server's replies to a client, on the frame's builtins.
    fn signon_reply(
        &mut self,
        progs: &Progs<'_>,
        reply: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> Result<(), RunError>,
    ) -> Result<(), WorldError> {
        reply(&mut self.call(progs)).map_err(WorldError::Frame)
    }

    /// The checks `SV_Soundlist_f`, `SV_Modellist_f`, `SV_PreSpawn_f` and `SV_Spawn_f` share
    /// (QW-13.8): only a connected client, `"<name> not valid -- allready spawned"`, and only
    /// for this level, else `"SV_<Name>_f from different level"` and `SV_New_f`.
    fn signon_check(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
        names: (&[u8], &[u8]),
    ) -> Result<SignonCheck, WorldError> {
        let (word, function) = names;
        let connected = self
            .server
            .clients
            .get(id)
            .is_some_and(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => {
                    client.connection.phase() == Some(Phase::Connected)
                }
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => false,
            });
        if !connected {
            let mut print = word.to_vec();
            print.extend_from_slice(b" not valid -- allready spawned\n");
            self.signon_reply(progs, |call| call.con_printf(&print))?;
            return Ok(SignonCheck::Refused);
        }
        let spawncount = argv.get(1).map_or(0, |word| atoi(word));
        if spawncount != self.server.quakeworld.spawncount {
            let mut print = function.to_vec();
            print.extend_from_slice(b" from different level\n");
            self.signon_reply(progs, |call| {
                call.con_printf(&print)?;
                call.new_reply(id)
            })?;
            return Ok(SignonCheck::Refused);
        }
        Ok(SignonCheck::Passed)
    }

    /// `SV_Soundlist_f` or `SV_Modellist_f` (QW-13.8).
    fn list_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
        list: PrecacheList,
    ) -> Result<(), WorldError> {
        let names: (&[u8], &[u8]) = match list {
            PrecacheList::Sounds => (b"soundlist", b"SV_Soundlist_f"),
            PrecacheList::Models => (b"modellist", b"SV_Modellist_f"),
        };
        if self.signon_check(progs, id, argv, names)? == SignonCheck::Refused {
            return Ok(());
        }
        // `s = sv.sound_precache+1 + n`: an `n` before the list starts it at its empty entry
        // 0, which ends it.
        let n = argv.get(2).map_or(0, |word| atoi(word));
        let first = usize::try_from(n).unwrap_or(usize::MAX);
        self.signon_reply(progs, |call| call.list_reply(id, list, first))
    }

    /// `SV_PreSpawn_f` (QW-13.8): signon buffer `buf`, the first for one past the last; for
    /// the first, the client's map checksum checked first.
    fn prespawn_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        if self.signon_check(progs, id, argv, (b"prespawn", b"SV_PreSpawn_f"))?
            == SignonCheck::Refused
        {
            return Ok(());
        }
        let spawncount = self.server.quakeworld.spawncount;
        let call = self.call(progs);
        // `buf = atoi(Cmd_Argv(2)); if (buf >= sv.num_signon_buffers) buf = 0;`, unsigned.
        let buf = argv
            .get(2)
            .and_then(|word| usize::try_from(atoi(word)).ok())
            .filter(|&buf| buf < call.signon_buffers())
            .unwrap_or(0);
        if buf == 0 && !self.map_matches(argv) {
            let sums = self.server.quakeworld.map_checksums;
            let check = argv.get(PRESPAWN_CHECK_ARG).map_or(0, |word| atoi(word));
            // `"Map model file does not match (%s), %i != %i/%i.\n..."`, the checksums printed
            // as ints.
            let print = format!(
                "Map model file does not match (maps/{}.bsp), {check} != {}/{}.\n\
                 You may need a new version of the map, or the proper install files.\n",
                self.map,
                sums.checksum.cast_signed(),
                sums.checksum2.cast_signed(),
            );
            self.signon_reply(progs, |call| {
                call.client_print(id, PRINT_HIGH, print.as_bytes())
            })?;
            return self.drop_quakeworld(progs, id);
        }
        self.signon_reply(progs, |call| call.prespawn_reply(id, buf, spawncount))
    }

    /// `SV_PreSpawn_f`'s map check (QW-13.8): with `sv_mapcheck` set, the client's checksum,
    /// `check = atoi(Cmd_Argv(3));` as an unsigned, must be the map's `checksum` or
    /// `checksum2`.
    fn map_matches(&self, argv: &[Vec<u8>]) -> bool {
        if self.setting(Setting::MapCheck.name()).unwrap_or(0.0) == 0.0 {
            return true;
        }
        let check = argv
            .get(PRESPAWN_CHECK_ARG)
            .map_or(0, |word| atoi(word))
            .cast_unsigned();
        let sums = self.server.quakeworld.map_checksums;
        check == sums.checksum || check == sums.checksum2
    }

    /// `SV_Spawn_f` (QW-8.2): a connected client's edict cleared and named, its `gravity` 1 and
    /// `maxspeed` `sv_maxspeed` when the progs has those fields.
    fn spawn_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        if self.signon_check(progs, id, argv, (b"Spawn", b"SV_Spawn_f"))? == SignonCheck::Refused {
            return Ok(());
        }
        // `n`, the first client whose details it sends: `if ( n < 0 || n > MAX_CLIENTS )`.
        let start = argv
            .get(2)
            .and_then(|word| usize::try_from(atoi(word)).ok())
            .filter(|&n| n <= QW_LIMIT_MAX_CLIENTS);
        let Some(start) = start else {
            return self.signon_reply(progs, |call| {
                call.con_printf(b"SV_Spawn_f invalid client start\n")?;
                call.new_reply(id)
            });
        };
        self.signon_reply(progs, |call| call.spawn_reply(id, start))?;
        let Some(name) = self.server.clients.get(id).map(|slot| slot.name.clone()) else {
            return Ok(());
        };
        // `ent->v.netname = PR_SetString(host_client->name);`: the client's name buffer.
        let name = self
            .server
            .builtins
            .engine_mut()
            .strings
            .set_static(StaticBuffer::ClientName(id.info_slot()), name);
        // QW-4.2: `ent->v.netname = PR_SetString(host_client->name);`.
        self.server
            .builtins
            .engine_mut()
            .strings
            .pr_set_string(SetString::Static(StaticBuffer::ClientName(id.info_slot())));
        let is_ftes = self.profile().starts_as_fte();
        let mut call = self.call(progs);
        let maxspeed = call.setting(Setting::MaxSpeed);
        if is_ftes {
            call.set_up_fte_client(id, name);
        } else {
            call.clear_client_edict(id, name, 0);
            let ent = id.edict();
            // `val = GetEdictFieldValue(ent, "gravity"); if (val) val->_float = 1.0;`
            call.set_progs_field(ent, "gravity", Slot::from_f32(1.0));
            call.set_progs_field(ent, "maxspeed", Slot::from_f32(maxspeed));
        }
        // `host_client->entgravity = 1.0;`, `host_client->maxspeed = sv_maxspeed.value;`.
        if let Some(state) =
            call.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
        {
            state.entgravity = 1.0;
            state.maxspeed = maxspeed;
        }
        Ok(())
    }

    /// `SV_Begin_f` (QW-8.3): a client not yet spawned is, then its parms go to `parm1` to
    /// `parm16` and `ClientConnect` and `PutClientInServer` run with `self` its edict.
    fn begin_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        // "don't begin again"
        if slot.is_spawned() {
            return Ok(());
        }
        let parms = slot.spawn_parms.clone();
        let Some(state) = (match slot.lifecycle_mut() {
            Lifecycle::QuakeWorld(client) => Some(&mut **client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        state.connection.begin();
        let role = state.role;
        let spawncount = argv.get(1).map_or(0, |word| atoi(word));
        if spawncount != self.server.quakeworld.spawncount {
            // `SV_New_f`, which returns at once for the client now spawned.
            return self.signon_reply(progs, |call| {
                call.con_printf(b"SV_Begin_f from different level\n")
            });
        }
        if self.profile().starts_as_fte() {
            let mut call = self.call(progs);
            call.bring_in_fte_client(id).map_err(WorldError::Frame)?;
            let models = self.look_up_model_checks(id);
            return self.signon_reply(progs, |call| call.begin_reply(id, models));
        }
        let ent = id.edict();
        let mut call = self.call(progs);
        let entries = match role {
            Role::Player => vec![
                call.global("ClientConnect").as_i32(),
                call.global("PutClientInServer").as_i32(),
            ],
            // QW-9.8: `SV_SpawnSpectator ();`, then `SpectatorConnect` when the progs has it.
            Role::Spectator => {
                call.spawn_spectator(ent);
                let connect = call.function_named(b"SpectatorConnect");
                if connect == 0 {
                    Vec::new()
                } else {
                    vec![connect]
                }
            }
        };
        if !entries.is_empty() {
            call.give_parms(&parms);
        }
        for function in entries {
            call.set_time(call.clock());
            let value = call.value_of(ent);
            call.set_global("self", Slot::from_i32(value));
            call.run_entry(id, function).map_err(WorldError::Frame)?;
        }
        // QW-9.5: the player and eye models' checksums looked up, `pmodel =
        // atoi(Info_ValueForKey (host_client->userinfo, "pmodel"));` and `emodel`'s, for a
        // warning printed to everyone (QW-13.8).
        let models = self.look_up_model_checks(id);
        self.signon_reply(progs, |call| call.begin_reply(id, models))
    }
}

impl ServerCall<'_, '_, '_> {
    /// Writes field `name` of the progs, not of the system set, when the progs has one:
    /// `GetEdictFieldValue`'s `if (val) val->_float = ...` (QW-8.2).
    pub(crate) fn set_progs_field(&mut self, n: usize, name: &str, value: Slot) {
        let Some(slot) = self
            .vm
            .machine_view()
            .find_field(self.vm.progs(), name.as_bytes())
            .and_then(|def| usize::try_from(def.ofs).ok())
        else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written =
            self.vm
                .machine()
                .edicts_mut()
                .set_field(qc_edict::EdictNumber::new(n), slot, value);
    }
}
