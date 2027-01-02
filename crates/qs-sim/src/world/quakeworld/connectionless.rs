// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_ConnectionlessPacket, SVC_Ping, SVC_Status, SVC_Log, SVC_GetChallenge, Rcon_Validate, SVC_RemoteCommand, SV_ReadPackets
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/net_chan.c, Netchan_OutOfBand, Netchan_OutOfBandPrint
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, MSG_ReadStringLine
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_main.c, CL_ConnectionlessPacket, CL_SendConnectPacket, CL_Rcon_f, CL_Packet_f

//! QuakeWorld's out-of-band packets on the server's side (`docs/spec/quakeworld.md`, QW-21):
//! the packets with no link, `-1` for a sequence, that ask for a challenge, connect, ping, ask
//! for the server's status or frag log, or run an operator command with the `rcon` password,
//! the world's own clients' side of the handshake, and their `rcon` and `packet`.

use qc_builtins::info::InfoTable;
use qc_progs::Progs;
use qc_vm::convert::double_to_int;

use super::{World, WorldError};
use crate::clients::connection::{Datagram, NetAdr};
use crate::clients::{ClientId, ClientSlot, Lifecycle, Link, NO_PING, Role};
use crate::console::{ConsoleKind, Flow};
use crate::messages::{Redirect, RedirectTo};
use crate::physics::quakeworld::QuakeWorldServer;
use crate::protocol::quakeworld::{
    A2A_ACK, A2A_PING, A2C_PRINT, OUT_OF_BAND, PROTOCOL_VERSION, S2C_CHALLENGE, S2C_CONNECTION,
};
use crate::settings::QUAKEWORLD_VERSION;
use crate::spawn::ParseRules;
use crate::user_commands::{Words, atoi, tokenize};

/// `MAX_CHALLENGES`, "made large to prevent a denial of service attack that could cycle all
/// of them out before legitimate users connected".
const MAX_CHALLENGES: usize = 1024;
/// `int oldestTime = 0x7fffffff;`.
const NO_TIME: i32 = 0x7fff_ffff;
/// `(rand() << 16) ^ rand()`'s shift.
const CHALLENGE_SHIFT: u32 = 16;
/// `MSG_ReadStringLine`'s `static char string[2048]`, less its 0.
const STRING_LINE: usize = 2047;
/// `SVC_Status`' `(top > 13) ? 13 : top`: the last colour.
const LAST_COLOR: i32 = 13;
/// `(int)(realtime - cl->connection_started)/60`.
const SECONDS_PER_MINUTE: i32 = 60;
/// `char remaining[1024];`, `SVC_RemoteCommand`'s command, less its 0.
const REMAINING: usize = 1023;
/// `rcon <password> <command>`: the first word of the command.
const RCON_COMMAND: usize = 2;
/// `connect <version> <qport> <challenge> <userinfo>`.
const CONNECT_QPORT: usize = 2;
const CONNECT_CHALLENGE: usize = 3;
const CONNECT_USERINFO_ARG: usize = 4;

/// One of `svs.challenges`, `challenge_t` (QW-21.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Challenge {
    /// `adr`, compared by its IP alone.
    adr: NetAdr,
    challenge: i32,
    /// `time`, the `realtime` it was made at, as an `int`.
    time: i32,
}

/// `svs.challenges`, zeroed with `svs`, which no level clears (QW-21.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Challenges(Vec<Challenge>);

impl Default for Challenges {
    fn default() -> Self {
        Self(vec![Challenge::default(); MAX_CHALLENGES])
    }
}

/// Why `SVC_DirectConnect` refuses a challenge (QW-21.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChallengeRefusal {
    /// The address has another challenge.
    Bad,
    /// The address has none.
    Missing,
}

impl ChallengeRefusal {
    /// The `A2C_PRINT` text.
    const fn text(self) -> &'static [u8] {
        match self {
            Self::Bad => b"\nBad challenge.\n",
            Self::Missing => b"\nNo challenge for address.\n",
        }
    }
}

impl Challenges {
    /// `SVC_GetChallenge`'s search (QW-21.5): the first challenge of `from`'s IP; else the
    /// oldest one, the first whose `time` is least below `0x7fffffff`, given `make`'s challenge,
    /// `from` and `realtime`.
    fn get(&mut self, from: NetAdr, realtime: f64, make: impl FnOnce() -> i32) -> i32 {
        let mut oldest = 0;
        let mut oldest_time = NO_TIME;
        for (i, challenge) in self.0.iter().enumerate() {
            if from.same_base(challenge.adr) {
                return challenge.challenge;
            }
            if challenge.time < oldest_time {
                oldest_time = challenge.time;
                oldest = i;
            }
        }
        let challenge = make();
        if let Some(slot) = self.0.get_mut(oldest) {
            *slot = Challenge {
                adr: from,
                challenge,
                time: double_to_int(realtime),
            };
        }
        challenge
    }

    /// `SVC_DirectConnect`'s check (QW-21.6): the first challenge of `from`'s IP decides.
    fn check(&self, from: NetAdr, challenge: i32) -> Result<(), ChallengeRefusal> {
        match self.0.iter().find(|c| from.same_base(c.adr)) {
            Some(c) if c.challenge == challenge => Ok(()),
            Some(_) => Err(ChallengeRefusal::Bad),
            None => Err(ChallengeRefusal::Missing),
        }
    }
}

impl QuakeWorldServer {
    /// `Netchan_OutOfBand (to, length, data)` (QW-21.2): the `-1` header and `data` to `to`.
    fn out_of_band(&mut self, to: NetAdr, data: &[u8]) {
        let mut packet = OUT_OF_BAND.to_vec();
        packet.extend_from_slice(data);
        self.send_packet(to, packet);
    }

    /// The server's `NET_SendPacket (length, data, to)`: `data` alone, no header.
    pub(crate) fn send_packet(&mut self, to: NetAdr, data: Vec<u8>) {
        self.out_of_band.push(Datagram {
            from: NetAdr::SERVER,
            to,
            data,
        });
    }
}

/// `MSG_BeginReading (); MSG_ReadLong (); s = MSG_ReadStringLine ();` (QW-21.2): the text after
/// the header up to a 0, a new line or the end, at most 2047 bytes.
fn read_string_line(packet: &[u8]) -> &[u8] {
    let rest = packet.get(OUT_OF_BAND.len()..).unwrap_or_default();
    let end = rest
        .iter()
        .take(STRING_LINE)
        .position(|&c| c == 0 || c == b'\n')
        .unwrap_or_else(|| rest.len().min(STRING_LINE));
    rest.get(..end).unwrap_or_default()
}

/// The packet's text after the header as a C string, `net_message.data+4`.
fn after_header(packet: &[u8]) -> &[u8] {
    let rest = packet.get(OUT_OF_BAND.len()..).unwrap_or_default();
    let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
    rest.get(..end).unwrap_or_default()
}

/// Whether `word` is the one-byte message `byte`, `c[0] == byte && (c[1] == 0 || c[1] ==
/// '\n')`.
fn is_message(word: &[u8], byte: u8) -> bool {
    matches!(word, [first] | [first, b'\n'] if *first == byte)
}

impl World {
    /// A packet sent to the server from `from` outside any link: the next frame reads it
    /// (QW-21.2).
    pub fn send_connectionless(&mut self, from: NetAdr, packet: Vec<u8>) {
        self.server.quakeworld.connectionless.push((from, packet));
    }

    /// `NET_SendPacket` of `data` from `from` to `to` over the loopback (QW-21.14): to the
    /// server's address, read by its next frame; to one of the world's own clients', kept for
    /// it; to any other address, lost, as no one there reads it.
    pub fn send_datagram(&mut self, from: NetAdr, to: NetAdr, data: Vec<u8>) {
        if to == NetAdr::SERVER {
            self.send_connectionless(from, data);
        } else if self
            .maxplayers()
            .ids()
            .any(|id| self.local_address(id).0 == to)
        {
            self.server
                .quakeworld
                .out_of_band
                .push(Datagram { from, to, data });
        }
    }

    /// The server reads the out-of-band packets sent to it since its last frame now, as
    /// `SV_ReadPackets` would at the next (QW-21.16).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function the packets run fails.
    pub fn read_out_of_band(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        self.read_connectionless(progs)
    }

    /// `CL_Rcon_f` (QW-21.14) of the console's client: `-1`, "`rcon `", `rcon_password`, a
    /// space, each word after the first and a space, and its 0, to the server while the
    /// client is connected, else to `rcon_address`, refused when that is empty.
    pub(crate) fn rcon_quakeworld(&mut self, words: &Words) {
        let id = self.console_client;
        let mut message = OUT_OF_BAND.to_vec();
        message.extend_from_slice(b"rcon ");
        message.extend_from_slice(
            self.setting_text_of(id, "rcon_password")
                .unwrap_or_default()
                .as_bytes(),
        );
        message.push(b' ');
        for word in words.argv.iter().skip(1) {
            message.extend_from_slice(word);
            message.push(b' ');
        }
        // `NET_SendPacket (strlen(message)+1, ...)`.
        message.push(0);
        let connected = self
            .server
            .clients
            .get(id)
            .is_some_and(ClientSlot::is_in_use);
        let to = if connected {
            Some(NetAdr::SERVER)
        } else {
            let address = self.setting_text_of(id, "rcon_address").unwrap_or_default();
            if address.is_empty() {
                self.print(
                    "You must either be connected,\nor set the 'rcon_address' cvar\nto issue \
                     rcon commands\n",
                );
                return;
            }
            NetAdr::from_text(address.as_bytes())
        };
        // A host name `NET_StringToAdr` cannot read leaves `to` unset; nothing is sent.
        if let Some(to) = to {
            let from = self.local_address(id).0;
            self.send_datagram(from, to, message);
        }
    }

    /// `CL_Packet_f` (QW-21.14): `packet <destination> <contents>`, the contents with each
    /// `\n` a new line, sent out of band from the console's client with no 0.
    pub(crate) fn packet_quakeworld(&mut self, words: &Words) {
        let [_, destination, contents] = words.argv.as_slice() else {
            self.print("packet <destination> <contents>\n");
            return;
        };
        let Some(to) = NetAdr::from_text(destination) else {
            self.print("Bad address\n");
            return;
        };
        let mut send = OUT_OF_BAND.to_vec();
        let mut bytes = contents.iter().peekable();
        while let Some(&byte) = bytes.next() {
            if byte == b'\\' && bytes.next_if_eq(&&b'n').is_some() {
                send.push(b'\n');
            } else {
                send.push(byte);
            }
        }
        let from = self.local_address(self.console_client).0;
        self.send_datagram(from, to, send);
    }

    /// The packets sent to `to` outside a link since the last call, oldest first, each with
    /// the address it came from: the server's, or another of the world's own clients'
    /// (QW-21.2, QW-21.14).
    pub fn take_connectionless(&mut self, to: NetAdr) -> Vec<(NetAdr, Vec<u8>)> {
        let sent = core::mem::take(&mut self.server.quakeworld.out_of_band);
        let (taken, kept): (Vec<Datagram>, Vec<Datagram>) =
            sent.into_iter().partition(|datagram| datagram.to == to);
        self.server.quakeworld.out_of_band = kept;
        taken
            .into_iter()
            .map(|datagram| (datagram.from, datagram.data))
            .collect()
    }

    /// `SV_ReadPackets`' out-of-band packets (QW-21.2): each sent since the last frame, in the
    /// order sent; a packet that is not out of band is from no client the server knows, and
    /// is passed over.
    pub(super) fn read_connectionless(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let packets = core::mem::take(&mut self.server.quakeworld.connectionless);
        for (from, packet) in packets {
            // QW-23.3: `if (SV_FilterPacket ()) { SV_SendBan (); continue; }`.
            if self.filtered(from) {
                continue;
            }
            if packet.starts_with(&OUT_OF_BAND) {
                self.connectionless_packet(progs, from, &packet)?;
            }
        }
        Ok(())
    }

    /// `SV_ConnectionlessPacket` (QW-21.2): the packet's first line, tokenized, names what it
    /// asks for.
    pub(super) fn connectionless_packet(
        &mut self,
        progs: &Progs<'_>,
        from: NetAdr,
        packet: &[u8],
    ) -> Result<(), WorldError> {
        let line = read_string_line(packet);
        let words = tokenize(line, ParseRules::QuakeWorld);
        let c = words.argv.first().map_or(&b""[..], Vec::as_slice);
        if c == b"ping" || is_message(c, A2A_PING) {
            // `SVC_Ping`: `A2A_ACK` alone, with no header.
            self.server.quakeworld.send_packet(from, vec![A2A_ACK]);
            return Ok(());
        }
        if is_message(c, A2A_ACK) {
            return self.con_printf(progs, format!("A2A_ACK from {from}\n").as_bytes());
        }
        match c {
            b"status" => self.svc_status(progs, from),
            b"log" => {
                // `if (Cmd_Argc() == 2) seq = atoi(Cmd_Argv(1)); else seq = -1;`
                let seq = match words.argv.as_slice() {
                    [_, seq] => atoi(seq),
                    _ => -1,
                };
                let (data, sent) = self.server.quakeworld.log.svc_log(seq);
                if let Some(sent) = sent {
                    self.con_dprintf(progs, format!("sending log {sent} to {from}\n").as_bytes())?;
                }
                self.server.quakeworld.send_packet(from, data);
                Ok(())
            }
            b"connect" => {
                // QW-21.16: a client that connected with a packet drives its link itself.
                if let Some(id) = self.direct_connect(progs, from, &words)? {
                    self.drive_from_outside(id);
                }
                Ok(())
            }
            b"getchallenge" => {
                self.svc_get_challenge(from);
                Ok(())
            }
            b"rcon" => self.svc_remote_command(progs, from, &words, packet),
            _ => {
                let sender = self.client_at(from);
                let asked = after_header(packet);
                let mut call = self.call(progs);
                let is_read = call.program_reads_packet(&from.to_string(), sender, asked);
                if is_read.map_err(WorldError::Frame)? {
                    return Ok(());
                }
                let mut text = format!("bad connectionless packet from {from}:\n").into_bytes();
                text.extend_from_slice(line);
                text.push(b'\n');
                self.con_printf(progs, &text)
            }
        }
    }

    /// The client whose address is `from`.
    fn client_at(&self, from: NetAdr) -> Option<ClientId> {
        self.server.clients.iter().find_map(|(id, slot)| {
            let client = match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => client,
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => return None,
            };
            let link = client.connection.link()?;
            (link.netchan.remote_address == from).then_some(id)
        })
    }

    /// `Con_Printf (text)` from the server.
    pub(super) fn con_printf(&mut self, progs: &Progs<'_>, text: &[u8]) -> Result<(), WorldError> {
        self.call(progs).con_printf(text).map_err(WorldError::Frame)
    }

    /// `Con_DPrintf (text)` from the server.
    pub(super) fn con_dprintf(&mut self, progs: &Progs<'_>, text: &[u8]) -> Result<(), WorldError> {
        self.call(progs)
            .con_dprintf(text)
            .map_err(WorldError::Frame)
    }

    /// `SVC_GetChallenge` (QW-21.5): `from`'s challenge, made the first time, `(rand() << 16)
    /// ^ rand()`, sent back as `S2C_CHALLENGE` and its number, `"%c%i"`.
    pub(super) fn svc_get_challenge(&mut self, from: NetAdr) {
        let realtime = self.server.quakeworld.realtime;
        let rng = &mut self.server.builtins.engine_mut().rng;
        let challenge = self.server.quakeworld.challenges.get(from, realtime, || {
            let high = rng.next_rand();
            let low = rng.next_rand();
            i32::try_from(high.wrapping_shl(CHALLENGE_SHIFT) ^ low).unwrap_or(0)
        });
        let mut reply = vec![S2C_CHALLENGE];
        reply.extend_from_slice(challenge.to_string().as_bytes());
        self.server.quakeworld.out_of_band(from, &reply);
    }

    /// `SVC_Status` (QW-21.4): the serverinfo, then a line for each player connected or
    /// spawned, printed back to `from` as `A2C_PRINT`.
    fn svc_status(&mut self, progs: &Progs<'_>, from: NetAdr) -> Result<(), WorldError> {
        self.server.quakeworld.redirect = Some(Redirect::begin(RedirectTo::Packet(from)));
        let mut info = self
            .server
            .builtins
            .engine()
            .cvars
            .info()
            .table(InfoTable::Server)
            .as_bytes()
            .to_vec();
        info.push(b'\n');
        self.con_printf(progs, &info)?;
        let realtime = self.server.quakeworld.realtime;
        let lines: Vec<Vec<u8>> = self
            .maxplayers()
            .ids()
            .filter_map(|id| self.status_line(id, realtime))
            .collect();
        for line in lines {
            self.con_printf(progs, &line)?;
        }
        self.server.quakeworld.end_packet_redirect();
        Ok(())
    }

    /// `SVC_Status`' line of client `id`: `"%i %i %i %i \"%s\" \"%s\" %i %i\n"`, its userid,
    /// frags, minutes connected, ping, name, skin and colours held to 0 to 13; `None` for a
    /// slot free or a zombie, or a spectator.
    fn status_line(&mut self, id: ClientId, realtime: f64) -> Option<Vec<u8>> {
        let slot = self.server.clients.get(id)?;
        let state = match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(&**client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }?;
        if !state.connection.is_active() || state.role == Role::Spectator {
            return None;
        }
        let (userid, frags, name) = (state.userid, slot.old_frags, slot.name.clone());
        let minutes = double_to_int(realtime - state.connection_started)
            .checked_div(SECONDS_PER_MINUTE)
            .unwrap_or(0);
        let ping = state.connection.link().map_or(NO_PING, Link::ping);
        let mut value = |key: &[u8]| {
            self.info_op(|info, _| info.value_for_key(InfoTable::User(id.info_slot()), key))
                .text()
                .to_vec()
        };
        let skin = value(b"skin");
        let top = atoi(&value(b"topcolor")).clamp(0, LAST_COLOR);
        let bottom = atoi(&value(b"bottomcolor")).clamp(0, LAST_COLOR);
        let mut line = format!("{userid} {frags} {minutes} {ping} \"").into_bytes();
        line.extend_from_slice(&name);
        line.extend_from_slice(b"\" \"");
        line.extend_from_slice(&skin);
        line.extend_from_slice(format!("\" {top} {bottom}\n").as_bytes());
        Some(line)
    }

    /// `SVC_RemoteCommand` (QW-21.9): with the `rcon_password` given, the words after it run
    /// on the server's console, each followed by a space, what they print sent back to
    /// `from`; else `Bad rcon_password.` sent back.
    fn svc_remote_command(
        &mut self,
        progs: &Progs<'_>,
        from: NetAdr,
        words: &Words,
        packet: &[u8],
    ) -> Result<(), WorldError> {
        // `Rcon_Validate`: a password set, and given.
        let password = self.setting_text("rcon_password").unwrap_or_default();
        let valid = !password.is_empty()
            && words.argv.get(1).map(Vec::as_slice) == Some(password.as_bytes());
        let who = if valid { "Rcon" } else { "Bad rcon" };
        let mut text = format!("{who} from {from}:\n").into_bytes();
        text.extend_from_slice(after_header(packet));
        text.push(b'\n');
        self.con_printf(progs, &text)?;
        self.server.quakeworld.redirect = Some(Redirect::begin(RedirectTo::Packet(from)));
        if valid {
            let mut remaining = Vec::new();
            for word in words.argv.iter().skip(RCON_COMMAND) {
                remaining.extend_from_slice(word);
                remaining.push(b' ');
            }
            remaining.truncate(REMAINING);
            let kind = core::mem::replace(&mut self.console_kind, ConsoleKind::Host);
            let flow = self.execute_line(progs, &remaining);
            self.console_kind = kind;
            // A command the host carries out, `map` or `quit`, runs as the console's would.
            if let Flow::Host(command) = flow {
                self.pending_host = Some(command);
            }
        } else {
            self.con_printf(progs, b"Bad rcon_password.\n")?;
        }
        self.server.quakeworld.end_packet_redirect();
        Ok(())
    }

    /// `SVC_DirectConnect` (QW-21.6, QW-9.5, QW-8.1): a client at `from` connects with the
    /// protocol, qport, challenge and userinfo it gives, to the first free slot, which it
    /// returns; `None`, with the refusal printed and sent back, when it cannot.
    fn direct_connect(
        &mut self,
        progs: &Progs<'_>,
        from: NetAdr,
        words: &Words,
    ) -> Result<Option<ClientId>, WorldError> {
        let arg = |n: usize| words.argv.get(n).map_or(&b""[..], Vec::as_slice);
        let version = atoi(arg(1));
        if version != PROTOCOL_VERSION {
            let text = format!("\nServer is version {QUAKEWORLD_VERSION}.\n");
            self.print_back(from, text.as_bytes());
            let print = format!("* rejected connect from version {version}\n");
            self.con_printf(progs, print.as_bytes())?;
            return Ok(None);
        }
        // `qport = atoi(Cmd_Argv(2));`, kept as `netchan.qport`, an int the server compares
        // with the short its packets carry.
        let qport = u16::try_from(atoi(arg(CONNECT_QPORT)) & i32::from(u16::MAX)).unwrap_or(0);
        let challenge = atoi(arg(CONNECT_CHALLENGE));
        if let Err(refusal) = self.server.quakeworld.challenges.check(from, challenge) {
            self.print_back(from, refusal.text());
            return Ok(None);
        }
        let connected = self.connect_quakeworld(progs, (from, qport), arg(CONNECT_USERINFO_ARG))?;
        if let Some(id) = connected {
            let name = self
                .server
                .clients
                .get(id)
                .map_or_default(|slot| slot.name.clone());
            let spectator = self
                .server
                .clients
                .get(id)
                .and_then(|slot| match slot.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .is_some_and(|state| state.role == Role::Spectator);
            let mut text = if spectator {
                b"Spectator ".to_vec()
            } else {
                b"Client ".to_vec()
            };
            text.extend_from_slice(&name);
            text.extend_from_slice(b" connected\n");
            if spectator {
                self.con_printf(progs, &text)?;
            } else {
                self.con_dprintf(progs, &text)?;
            }
        }
        Ok(connected)
    }

    /// `Netchan_OutOfBandPrint (from, "%c...", A2C_PRINT)`: `text` printed on the client at
    /// `from`.
    pub(super) fn print_back(&mut self, to: NetAdr, text: &[u8]) {
        let mut data = vec![A2C_PRINT];
        data.extend_from_slice(text);
        self.server.quakeworld.out_of_band(to, &data);
    }

    /// `Netchan_OutOfBandPrint (adr, "%c", S2C_CONNECTION)`: the client at `to` told it is
    /// connected.
    pub(super) fn accept(&mut self, to: NetAdr) {
        self.server.quakeworld.out_of_band(to, &[S2C_CONNECTION]);
    }

    /// The world's own client at `from` sends `getchallenge`, then reads what the server sent
    /// back to it (QW-21.17).
    pub(super) fn modelled_get_challenge(
        &mut self,
        progs: &Progs<'_>,
        from: NetAdr,
        at: ClientId,
    ) -> Result<(), WorldError> {
        let mut packet = OUT_OF_BAND.to_vec();
        packet.extend_from_slice(b"getchallenge\n");
        self.connectionless_packet(progs, from, &packet)?;
        self.modelled_read(from, at);
        Ok(())
    }

    /// `CL_SendConnectPacket` of the world's own client at `from` with `qport`, the challenge
    /// slot `at` last read and `userinfo` (QW-21.17): `"connect %i %i %i \"%s\"\n"`, after a
    /// `getchallenge` when it has read none, as `connect` starts with one; then what the
    /// server sent back read. The slot the server put it in, if it did.
    pub(super) fn modelled_connect(
        &mut self,
        progs: &Progs<'_>,
        (from, qport): (NetAdr, u16),
        at: ClientId,
        userinfo: &[u8],
    ) -> Result<Option<ClientId>, WorldError> {
        let challenge = |world: &Self| world.server.clients.get(at).and_then(|slot| slot.challenge);
        if challenge(self).is_none() {
            self.modelled_get_challenge(progs, from, at)?;
        }
        let challenge = challenge(self).unwrap_or(0);
        let mut packet = OUT_OF_BAND.to_vec();
        packet.extend_from_slice(
            format!("connect {PROTOCOL_VERSION} {qport} {challenge} \"").as_bytes(),
        );
        packet.extend_from_slice(userinfo);
        packet.extend_from_slice(b"\"\n");
        let words = tokenize(read_string_line(&packet), ParseRules::QuakeWorld);
        let connected = self.direct_connect(progs, from, &words)?;
        self.modelled_read(from, at);
        Ok(connected)
    }

    /// The world's own client at `from` reads the out-of-band packets the server sent it:
    /// an `S2C_CHALLENGE`'s number kept as slot `at`'s `cls.challenge` (QW-21.17); the rest it
    /// has no use for.
    fn modelled_read(&mut self, from: NetAdr, at: ClientId) {
        for (_, packet) in self.take_connectionless(from) {
            let Some(rest) = packet.strip_prefix(&OUT_OF_BAND) else {
                continue;
            };
            if let Some((&S2C_CHALLENGE, number)) = rest.split_first()
                && let Some(slot) = self.server.clients.get_mut(at)
            {
                slot.challenge = Some(atoi(number));
            }
        }
    }
}

#[cfg(test)]
mod tests;
