// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_InitOperatorCommands, SV_SetPlayer, SV_God_f, SV_Noclip_f, SV_Give_f, SV_Kick_f, SV_Status_f, SV_ConSay_f, SV_Quit_f, SV_Floodprot_f, SV_Floodprotmsg_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_FinalMessage, SV_Shutdown

//! The rest of QuakeWorld's operator commands (`docs/spec/quakeworld.md`, QW-23.4 to
//! QW-23.8): `kick` and `status`, the console's `say`, `quit`, the cheats `god`, `give` and
//! `noclip` a server started with `-cheats` allows, and the chat flood protection's settings.

use qc_progs::Progs;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use super::stats::STATFRAMES;
use super::{World, WorldError};
use crate::clients::connection::Shown;
use crate::clients::connection::{Msg, NetAdr};
use crate::clients::{ClientId, ClientSlot, Lifecycle, Phase, Role};
use crate::messages::PRINT_HIGH;
use crate::physics::MoveType;
use crate::protocol::quakeworld::{SVC_DISCONNECT, SVC_PRINT};
use crate::server::ServerCall;
use crate::user_commands::{FL_GODMODE, Words, atoi};
use crate::world::quakeworld::ucmds::PRINT_CHAT;

/// `SV_Give_f`'s item word, `Cmd_Argv(2)`, after the user id.
const GIVE_ITEM: usize = 2;
/// `SV_Floodprot_f`'s words, `if (Cmd_Argc() != 4)`.
const FLOODPROT_WORDS: usize = 4;
/// `floodprotmsg`'s words, `else if (Cmd_Argc() != 2)`.
const FLOODPROTMSG_WORDS: usize = 2;
/// `say`'s least words, `if (Cmd_Argc () < 2)`.
const SAY_WORDS: usize = 2;
/// `int fp_messages=4, fp_persecond=4, fp_secondsdead=10;`, the defaults.
const FP_MESSAGES: i32 = 4;
/// `fp_persecond`'s default.
const FP_PERSECOND: i32 = 4;
/// `fp_secondsdead`'s default.
const FP_SECONDSDEAD: i32 = 10;
/// `fp_messages`' most, "Can only track up to 10 messages.", `whensaid`'s entries.
const MOST_TRACKED: i32 = 10;
/// `char fp_msg[255]`: `sprintf` past its 254 bytes writes beyond it, which is not modelled.
const FP_MSG_TEXT: usize = 254;
/// `%-16.16s` and `l = 16 - strlen(s)`, `status`' column.
const COLUMN: usize = 16;
/// A percentage, `100*`.
const PERCENT: f64 = 100.0;
/// Milliseconds in a second, `1000*`, worked in double for the load.
const MILLISECONDS: f64 = 1000.0;
/// `1000*cl->netchan.frame_rate`'s 1000, an int a float multiplies.
const MILLISECONDS_FLOAT: f32 = 1000.0;

/// Whether the server allows `god`, `give` and `noclip`, `sv_allow_cheats`, which `-cheats`
/// sets as the server starts (QW-23.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cheats {
    /// Without `-cheats`.
    #[default]
    Refused,
    /// `-cheats`: allowed, and the serverinfo's `*cheats` is `ON`.
    Allowed,
}

/// `fp_messages`, `fp_persecond`, `fp_secondsdead` and `fp_msg`: `say`'s flood protection,
/// which the console's `floodprot` and `floodprotmsg` set (QW-13.11, QW-23.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FloodProt {
    /// `fp_messages`, the messages counted, 0 for no protection.
    pub(crate) messages: i32,
    /// `fp_persecond`, the seconds they may not be said within.
    pub(crate) per_second: i32,
    /// `fp_secondsdead`, the seconds a flooder may not talk.
    pub(crate) seconds_dead: i32,
    /// `fp_msg`, what a flooder is told, empty for the seconds.
    pub(crate) message: Vec<u8>,
}

impl Default for FloodProt {
    /// `int fp_messages=4, fp_persecond=4, fp_secondsdead=10; char fp_msg[255] = { 0 };`.
    fn default() -> Self {
        Self {
            messages: FP_MESSAGES,
            per_second: FP_PERSECOND,
            seconds_dead: FP_SECONDSDEAD,
            message: Vec::new(),
        }
    }
}

impl World {
    /// The rest of `SV_InitOperatorCommands`' commands (QW-23.4 to QW-23.8), run as
    /// [`World::quake_world_operator`] runs its; false for any other.
    ///
    /// # Errors
    ///
    /// A `ClientDisconnect` that stops, or `SZ_GetSpace`'s fatal error.
    pub(crate) fn admin_operator(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        words: &Words,
    ) -> Result<bool, WorldError> {
        match name {
            "kick" => self.kick_operator(progs, words)?,
            "status" => self.status_operator(progs),
            "say" => self.say_operator(progs, words)?,
            "god" => self.god_operator(progs, words)?,
            "noclip" => self.noclip_operator(progs, words)?,
            "give" => self.give_operator(progs, words),
            "floodprot" => self.floodprot_operator(words),
            "floodprotmsg" => self.floodprotmsg_operator(words),
            "setmaster" => self.setmaster_operator(words),
            "heartbeat" => self.heartbeat_operator(),
            "addip" => self.addip_operator(words),
            "removeip" => self.removeip_operator(words),
            "listip" => self.listip_operator(),
            "writeip" => self.writeip_operator(),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The slot in use whose `userid` is `idnum`, as `SV_SetPlayer` and `SV_Kick_f` find it.
    pub(super) fn client_with_userid(&self, idnum: i32) -> Option<ClientId> {
        self.server.clients.iter().find_map(|(id, slot)| {
            match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }
            .filter(|state| state.connection.is_in_use() && state.userid == idnum)
            .map(|_| id)
        })
    }

    /// `SV_SetPlayer` (QW-15.7): the client in use whose `userid` is the first argument's
    /// `atoi`, else `"Userid %i is not on the server\n"` printed.
    pub(super) fn set_player(&mut self, words: &Words) -> Option<ClientId> {
        let idnum = words.argv.get(1).map_or(0, |word| atoi(word));
        let found = self.client_with_userid(idnum);
        if found.is_none() {
            self.print(format!("Userid {idnum} is not on the server\n"));
        }
        found
    }

    /// `SV_Kick_f` (QW-23.5): the client in use with the argument's `userid` told everyone
    /// was kicked, told itself, and dropped; else `"Couldn't find user number %i\n"`.
    fn kick_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        let uid = words.argv.get(1).map_or(0, |word| atoi(word));
        let Some(id) = self.client_with_userid(uid) else {
            self.print(format!("Couldn't find user number {uid}\n"));
            return Ok(());
        };
        let mut text = self.client_name(id).unwrap_or_default();
        text.extend_from_slice(b" was kicked\n");
        let mut call = self.call(progs);
        call.broadcast_print_quakeworld(PRINT_HIGH, &text)
            .map_err(WorldError::Frame)?;
        // "print directly, because the dropped client won't get the SV_BroadcastPrintf
        // message"
        call.client_print(id, PRINT_HIGH, b"You were kicked from the game\n")
            .map_err(WorldError::Frame)?;
        self.drop_quakeworld(progs, id)
    }

    /// `SV_Status_f` (QW-23.6) on the server's console, whose text may be going to a client or an
    /// `rcon`.
    fn status_operator(&mut self, progs: &Progs<'_>) {
        let is_redirected =
            self.server.quakeworld.redirect.is_some() || self.server.fte.reader.is_some();
        let columns = if is_redirected {
            Columns::Narrow
        } else {
            Columns::Wide
        };
        for line in self.call(progs).quakeworld_status(columns) {
            self.print(line);
        }
    }

    /// `SV_ConSay_f` (QW-23.7): `"console: "` and the words after `say`, without the quotes
    /// around them, to each spawned client at `PRINT_CHAT`.
    fn say_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        if words.argv.len() < SAY_WORDS {
            return Ok(());
        }
        let mut text = b"console: ".to_vec();
        // `if (*p == '"') { p++; p[Q_strlen(p)-1] = 0; }`
        let said = match words.args.strip_prefix(b"\"") {
            Some(quoted) => quoted.split_last().map_or(&[][..], |(_, rest)| rest),
            None => &words.args,
        };
        text.extend_from_slice(said);
        text.push(b'\n');
        for id in self.maxplayers().ids() {
            let spawned = self
                .server
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned);
            if !spawned {
                continue;
            }
            self.call(progs)
                .client_print(id, PRINT_CHAT, &text)
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// `SV_Quit_f`'s work before `Sys_Quit` (QW-23.7): `SV_FinalMessage ("server
    /// shutdown\n")`, `"Shutting down.\n"`, and `SV_Shutdown`'s `Master_Shutdown` and logs
    /// closed; the host then quits.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error, from a print redirected.
    pub(crate) fn quit_quake_world(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        self.final_message(b"server shutdown\n");
        self.print("Shutting down.\n");
        self.master_shutdown(progs)?;
        self.server.quakeworld.log.close();
        Ok(())
    }

    /// `SV_FinalMessage (message)` (QW-23.7): `svc_print` at `PRINT_HIGH` of `message` and
    /// `svc_disconnect`, sent unreliably to each spawned client.
    fn final_message(&mut self, message: &[u8]) {
        let data = Msg::of(SVC_PRINT)
            .byte(PRINT_HIGH)
            .string(message)
            .byte(i32::from(SVC_DISCONNECT));
        let realtime = self.server.quakeworld.realtime;
        let shown = Shown::read(&|name| self.server.builtins.engine().cvars.value(name));
        for id in self.maxplayers().ids() {
            let Some(slot) = self.server.clients.get_mut(id) else {
                continue;
            };
            if !slot.is_spawned() {
                continue;
            }
            let Some(link) = slot.link_mut() else {
                continue;
            };
            let packet = link.netchan.transmit(data.bytes(), realtime, shown);
            let printed = link.netchan.take_printed();
            self.print(printed);
            if let Some(packet) = packet {
                self.deliver(id, packet);
            }
        }
    }

    /// The cheats' check: `"You must run the server with -cheats to enable this
    /// command.\n"` without `-cheats`; then `SV_SetPlayer`'s client (QW-23.4).
    fn cheat_player(&mut self, words: &Words) -> Option<ClientId> {
        if self.server.quakeworld.cheats == Cheats::Refused {
            self.print("You must run the server with -cheats to enable this command.\n");
            return None;
        }
        self.set_player(words)
    }

    /// `SV_God_f` (QW-23.4): the player's `FL_GODMODE` toggled and `godmode ON` or `OFF`
    /// printed to it.
    fn god_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        let Some(id) = self.cheat_player(words) else {
            return Ok(());
        };
        let mut call = self.call(progs);
        let state = call.toggle_flag(id.edict(), FL_GODMODE);
        call.client_print(id, PRINT_HIGH, &state.line("godmode"))
            .map_err(WorldError::Frame)
    }

    /// `SV_Noclip_f` (QW-23.4): the player's `movetype` `MOVETYPE_NOCLIP`, or `MOVETYPE_WALK`
    /// when it is, and `noclip ON` or `OFF` printed to it.
    fn noclip_operator(&mut self, progs: &Progs<'_>, words: &Words) -> Result<(), WorldError> {
        let Some(id) = self.cheat_player(words) else {
            return Ok(());
        };
        let mut call = self.call(progs);
        let state = call.toggle_movetype(id.edict(), MoveType::Noclip);
        call.client_print(id, PRINT_HIGH, &state.line("noclip"))
            .map_err(WorldError::Frame)
    }

    /// `SV_Give_f` (QW-23.4): `give <userid> <item> <value>`, as Quake's `give` with its words
    /// one on (PHYS-11.6).
    fn give_operator(&mut self, progs: &Progs<'_>, words: &Words) {
        let Some(id) = self.cheat_player(words) else {
            return;
        };
        self.call(progs).give(id.edict(), &words.argv, GIVE_ITEM);
    }

    /// `SV_Floodprot_f` (QW-23.8): the settings printed, or set from three positive numbers,
    /// the first at most 10.
    fn floodprot_operator(&mut self, words: &Words) {
        let fp = &self.server.quakeworld.floodprot;
        if words.argv.len() == 1 {
            if fp.messages != 0 {
                self.print(format!(
                    "Current floodprot settings: \nAfter {} msgs per {} seconds, silence for {} \
                     seconds\n",
                    fp.messages, fp.per_second, fp.seconds_dead
                ));
                return;
            }
            self.print("No floodprots enabled.\n");
        }
        if words.argv.len() != FLOODPROT_WORDS {
            self.print(
                "Usage: floodprot <# of messages> <per # of seconds> <seconds to silence>\n",
            );
            self.print("Use floodprotmsg to set a custom message to say to the flooder.\n");
            return;
        }
        let mut args = words.argv.iter().skip(1).map(|word| atoi(word));
        let mut arg = || args.next().unwrap_or(0);
        let (messages, per_second, seconds_dead) = (arg(), arg(), arg());
        if messages <= 0 || per_second <= 0 || seconds_dead <= 0 {
            self.print("All values must be positive numbers\n");
            return;
        }
        if messages > MOST_TRACKED {
            self.print("Can only track up to 10 messages.\n");
            return;
        }
        let fp = &mut self.server.quakeworld.floodprot;
        fp.messages = messages;
        fp.per_second = per_second;
        fp.seconds_dead = seconds_dead;
    }

    /// `SV_Floodprotmsg_f` (QW-23.8): the message printed, or set to the one argument.
    fn floodprotmsg_operator(&mut self, words: &Words) {
        match words.argv.as_slice() {
            [_] => {
                let mut line = b"Current msg: ".to_vec();
                line.extend_from_slice(&self.server.quakeworld.floodprot.message);
                line.push(b'\n');
                self.print(line);
            }
            [_, message] if words.argv.len() == FLOODPROTMSG_WORDS => {
                let mut message = message.clone();
                message.truncate(FP_MSG_TEXT);
                self.server.quakeworld.floodprot.message = message;
            }
            _ => self.print("Usage: floodprotmsg \"<message>\"\n"),
        }
    }
}

/// How wide the lines of `status` are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Columns {
    /// For the server's own console.
    Wide,
    /// "most remote clients are 40 columns".
    Narrow,
}

impl ServerCall<'_, '_, '_> {
    /// `SV_Status_f`'s text (QW-23.6): the server's address, its load over the last hundred frames
    /// and the engine strings, then a line for each slot in use, and a blank line.
    pub(crate) fn quakeworld_status(&self, columns: Columns) -> Vec<Vec<u8>> {
        let stats = &self.server.quakeworld.stats;
        let (active, idle) = (
            stats.latched_active.as_secs_f64(),
            stats.latched_idle.as_secs_f64(),
        );
        // `float cpu, avg, pak;`, each worked in double and stored.
        let mut cpu = double_to_float(active + idle);
        if cpu != 0.0 {
            cpu = double_to_float(PERCENT * active / f64::from(cpu));
        }
        let avg = double_to_float(MILLISECONDS * active / f64::from(STATFRAMES));
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec QW-23.6: (float)svs.stats.latched_packets, an int made a float"
        )]
        let pak = stats.latched_packets as f32 / int_to_float(STATFRAMES);
        let strings = self.server.builtins.engine().strings.num_prstr();
        let mut lines = vec![
            format!("net address      : {}\n", NetAdr::SERVER).into_bytes(),
            format!("cpu utilization  : {:3}%\n", float_to_int(cpu)).into_bytes(),
            format!("avg response time: {} ms\n", float_to_int(avg)).into_bytes(),
            format!("packets/frame    : {pak:5.2} ({strings})\n").into_bytes(),
        ];
        let heads: &[&[u8]] = match columns {
            Columns::Narrow => &[
                b"name               userid frags\n",
                b"  address          rate ping drop\n",
                b"  ---------------- ---- ---- -----\n",
            ],
            Columns::Wide => &[
                b"frags userid address         name            rate ping drop  qport\n",
                b"----- ------ --------------- --------------- ---- ---- ----- -----\n",
            ],
        };
        lines.extend(heads.iter().map(|head| head.to_vec()));
        let ids = self.server.clients.max().ids();
        let rows = ids.filter_map(|id| self.status_row(id));
        lines.extend(rows.map(|row| match columns {
            Columns::Narrow => row.narrow(),
            Columns::Wide => row.wide(),
        }));
        lines.push(b"\n".to_vec());
        lines
    }

    /// What `status` prints of slot `id`, `None` for a slot free.
    fn status_row(&self, id: ClientId) -> Option<StatusRow> {
        let frags = self.float(id.edict(), "frags");
        let slot = self.server.clients.get(id)?;
        let state = match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }?;
        let phase = state.connection.phase()?;
        let link = state.connection.link()?;
        let chan = &link.netchan;
        Some(StatusRow {
            name: slot.name.clone(),
            userid: state.userid,
            frags: float_to_int(frags),
            role: state.role,
            address: chan.remote_address.base_text(),
            phase,
            rate: float_to_int(MILLISECONDS_FLOAT * chan.frame_rate),
            ping: link.ping(),
            drop: PERCENT * f64::from(chan.drop_count) / f64::from(chan.incoming_sequence),
            qport: link.qport,
        })
    }
}

/// What `status` prints of a slot in use (QW-23.6).
struct StatusRow {
    name: Vec<u8>,
    userid: i32,
    frags: i32,
    role: Role,
    /// `NET_BaseAdrToString (cl->netchan.remote_address)`.
    address: String,
    phase: Phase,
    /// `(int)(1000*cl->netchan.frame_rate)`.
    rate: i32,
    /// `(int)SV_CalcPing (cl)`.
    ping: i32,
    /// `100.0*cl->netchan.drop_count / cl->netchan.incoming_sequence`.
    drop: f64,
    qport: u16,
}

impl StatusRow {
    /// `CONNECTING` or `ZOMBIE` for a client in those states, `None` for a spawned one.
    fn waiting(&self) -> Option<&'static str> {
        match self.phase {
            Phase::Connected => Some("CONNECTING\n"),
            Phase::Zombie { .. } => Some("ZOMBIE\n"),
            Phase::Spawned => None,
        }
    }

    /// `" (s)\n"` for a spectator, else `"\n"`.
    fn end(&self) -> &'static str {
        match self.role {
            Role::Spectator => " (s)\n",
            Role::Player => "\n",
        }
    }

    /// The redirected form: `"%-16.16s  "` of the name, `"%6i %5i"` and the end, then
    /// `"  %-16.16s"` of the address and the rest.
    fn narrow(&self) -> Vec<u8> {
        let mut text = column(&self.name, COLUMN);
        text.extend_from_slice(b"  ");
        text.extend_from_slice(
            format!("{:6} {:5}{}", self.userid, self.frags, self.end()).as_bytes(),
        );
        text.extend_from_slice(b"  ");
        text.extend_from_slice(&column(self.address.as_bytes(), COLUMN));
        match self.waiting() {
            Some(waiting) => text.extend_from_slice(waiting.as_bytes()),
            None => text.extend_from_slice(
                format!("{:4} {:4} {:5.2}\n", self.rate, self.ping, self.drop).as_bytes(),
            ),
        }
        text
    }

    /// The console's form: `"%5i %6i "`, the address and the name each padded to 16, then the
    /// rest and the end.
    fn wide(&self) -> Vec<u8> {
        let mut text = format!("{:5} {:6} ", self.frags, self.userid).into_bytes();
        text.extend_from_slice(&padded(self.address.as_bytes()));
        text.extend_from_slice(&padded(&self.name));
        match self.waiting() {
            Some(waiting) => text.extend_from_slice(waiting.as_bytes()),
            None => {
                text.extend_from_slice(
                    format!(
                        "{:4} {:4} {:3.1} {:4}",
                        self.rate, self.ping, self.drop, self.qport
                    )
                    .as_bytes(),
                );
                text.extend_from_slice(self.end().as_bytes());
            }
        }
        text
    }
}

/// `%-<width>.<width>s`: `text` cut to `width` bytes and padded with spaces to it.
fn column(text: &[u8], width: usize) -> Vec<u8> {
    let mut out: Vec<u8> = text.iter().copied().take(width).collect();
    out.resize(width, b' ');
    out
}

/// `"%s"` then `l = 16 - strlen(s)` spaces: `text` whole, padded to 16 bytes.
fn padded(text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    if out.len() < COLUMN {
        out.resize(COLUMN, b' ');
    }
    out
}

#[cfg(test)]
mod tests;
