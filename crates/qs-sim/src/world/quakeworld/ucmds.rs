// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_Drop_f, SV_Pings_f, SV_Rate_f, SV_Kill_f, SV_Pause_f, SV_Msg_f, SV_Say, SV_Say_f, SV_Say_Team_f, SV_ShowServerinfo_f, SV_BeginDownload_f, SV_NextDownload_f, SV_PTrack_f, SV_NoSnap_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, fp_messages, fp_persecond, fp_secondsdead

//! The user commands of QuakeWorld's `ucmds` past the signon's and `setinfo`
//! (`docs/spec/quakeworld.md`, QW-13.10 to QW-13.13): the ones a player types at its
//! console, and the scoreboard's, the downloads' and a spectator's tracking.

use qc_builtins::info::InfoTable;
use qc_progs::{Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, double_to_int};

use super::userinfo::{MAX_RATE, MIN_RATE};
use crate::World;
use crate::builtins::SimCall;
use crate::clients::connection::Msg;
use crate::clients::{ClientId, Download, Flood, Lifecycle, QuakeWorldClient, Role, WHENSAID};
use crate::host_commands::atoi;
use crate::messages::PRINT_HIGH;
use crate::protocol::quakeworld::{SVC_DOWNLOAD, SVC_UPDATEPING, SVC_UPDATEPL};
use crate::world::WorldError;

/// `PRINT_CHAT`, the print level of `say`.
pub(crate) const PRINT_CHAT: i32 = 3;
/// `char t1[32]`'s text, `strncpy (t1, ..., 31);`.
const TEAM_TEXT: usize = 31;
/// `say`'s least words, `if (Cmd_Argc () < 2)`.
const SAY_WORDS: usize = 2;
/// `svc_updateping` and `svc_updatepl`, each `ClientReliableWrite_Begin (..., 4)` with a byte
/// and a short, or two bytes, after it.
const UPDATE_PING_BYTES: usize = 4;
/// `ClientReliableWrite_Begin (host_client, svc_download, 4);`, a refusal's room.
const DOWNLOAD_BYTES: usize = 4;
/// `ClientReliableWrite_Begin (host_client, svc_download, 6+r);`, the room a chunk asks for.
const DOWNLOAD_ROOM: usize = 6;
/// `percent = host_client->downloadcount*100/size;`.
const PERCENT: usize = 100;
/// `if (r > 768) r = 768;`, the most of a file one `nextdl` sends.
const DOWNLOAD_CHUNK: usize = 768;
/// `strncmp`'s length in `SV_BeginDownload_f`'s checks, 6, and in its pack check, 5.
const PREFIX_CHECK: usize = 6;
const MAP_PREFIX_CHECK: usize = 5;
/// `(int)(1.0/host_client->netchan.rate + 0.5)`'s rounding.
const ROUNDING: f64 = 0.5;

/// C's `strncmp (a, b, n) == 0` of two strings, each ending at its end or a NUL.
fn c_prefix_eq(a: &[u8], b: &[u8], n: usize) -> bool {
    let c = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    for i in 0..n {
        let (x, y) = (c(a, i), c(b, i));
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
    }
    true
}

impl World {
    /// Client `id`'s QuakeWorld state.
    fn quake_world_client(&self, id: ClientId) -> Option<&QuakeWorldClient> {
        self.builtins
            .messages
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
    }

    /// Client `id`'s QuakeWorld state, to change.
    pub(super) fn quake_world_client_mut(&mut self, id: ClientId) -> Option<&mut QuakeWorldClient> {
        self.builtins
            .messages
            .clients
            .get_mut(id)
            .and_then(|slot| match slot.lifecycle_mut() {
                Lifecycle::QuakeWorld(client) => Some(&mut **client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
    }

    /// Whether client `id` is a spectator, `host_client->spectator`.
    pub(super) fn is_spectator(&self, id: ClientId) -> bool {
        self.quake_world_client(id)
            .is_some_and(|state| state.role == Role::Spectator)
    }

    /// `SV_ClientPrintf (host_client, level, ...)` of `text` to client `id`.
    pub(super) fn print_to(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        level: i32,
        text: &[u8],
    ) -> Result<(), WorldError> {
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .client_print(id, level, text)
            .map_err(WorldError::Frame)
    }

    /// `SV_Drop_f` (QW-13.10): the redirect ended, `"<name> dropped\n"` to everyone for a
    /// player, and the client dropped, whose own prints then go to the console.
    pub(super) fn drop_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let spectator = self.is_spectator(id);
        let mut text = self.client_name(id).unwrap_or_default();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        call.end_redirect().map_err(WorldError::Frame)?;
        if !spectator {
            text.extend_from_slice(b" dropped\n");
            call.broadcast_print_quakeworld(PRINT_HIGH, &text)
                .map_err(WorldError::Frame)?;
        }
        self.drop_quakeworld(progs, id)
    }

    /// `SV_Pings_f` (QW-13.10): for each spawned client, its ping and its loss to client `id`.
    pub(super) fn pings_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let mut sends = Vec::new();
        for other in self.builtins.messages.clients.max().ids() {
            let Some(state) = self
                .builtins
                .messages
                .clients
                .get(other)
                .and_then(|slot| match slot.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
            else {
                continue;
            };
            let Some(link) = state
                .connection
                .link()
                .filter(|_| state.connection.is_spawned())
            else {
                continue;
            };
            let j = i32::try_from(other.slot()).unwrap_or(0);
            sends.push(Msg::of(SVC_UPDATEPING).byte(j).short(link.ping()));
            sends.push(Msg::of(SVC_UPDATEPL).byte(j).byte(i32::from(state.lossage)));
        }
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        for msg in sends {
            call.reliable_block(id, UPDATE_PING_BYTES, msg.bytes())
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// `SV_Rate_f` (QW-13.10): with no rate, the client's rate printed, `"Current rate is
    /// %i\n"`, `(int)(1.0/host_client->netchan.rate + 0.5)`; else the rate kept to 500 to
    /// 10000, printed, `"Net rate set to %i\n"`, and set, `host_client->netchan.rate =
    /// 1.0/rate;`.
    pub(super) fn rate_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        let Some(link) = self.link_mut(id) else {
            return Ok(());
        };
        let [_, rate] = argv else {
            let shown = double_to_int(1.0 / f64::from(link.netchan.rate) + ROUNDING);
            let text = format!("Current rate is {shown}\n");
            return self.print_to(progs, id, PRINT_HIGH, text.as_bytes());
        };
        let rate = atoi(rate).clamp(MIN_RATE, MAX_RATE);
        let text = format!("Net rate set to {rate}\n");
        self.print_to(progs, id, PRINT_HIGH, text.as_bytes())?;
        if let Some(link) = self.link_mut(id) {
            link.netchan.rate = double_to_float(1.0 / f64::from(rate));
        }
        Ok(())
    }

    /// `SV_Kill_f` (QW-13.10): a dead player is told `"Can't suicide -- allready dead!\n"`;
    /// else `ClientKill` runs with `time` the server's and `self` the player.
    pub(super) fn kill_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let ent = id.edict();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        if call.float(ent, "health") <= 0.0 {
            return call
                .client_print(id, PRINT_HIGH, b"Can't suicide -- allready dead!\n")
                .map_err(WorldError::Frame);
        }
        call.set_time(call.clock());
        let value = call.value_of(ent);
        call.set_global("self", Slot::from_i32(value));
        call.sim.killed.insert(ent);
        let function = call.global("ClientKill").as_i32();
        call.run(function).map_err(WorldError::Frame)
    }

    /// `SV_Pause_f` (QW-13.10): with `pausable` 0, `"Pause not allowed.\n"`; for a spectator,
    /// `"Spectators can not pause.\n"`; else the server paused or unpaused with the message
    /// id's code chooses before it toggles, `"%s paused the game\n"` when the server is paused
    /// already and `"%s unpaused the game\n"` when it is not.
    pub(super) fn pause_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        if self.setting_value("pausable") == 0.0 {
            return self.print_to(progs, id, PRINT_HIGH, b"Pause not allowed.\n");
        }
        if self.is_spectator(id) {
            return self.print_to(progs, id, PRINT_HIGH, b"Spectators can not pause.\n");
        }
        let mut text = self.client_name(id).unwrap_or_default();
        text.extend_from_slice(if self.builtins.paused {
            b" paused the game\n"
        } else {
            b" unpaused the game\n"
        });
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .toggle_pause_quakeworld(&text)
            .map_err(WorldError::Frame)
    }

    /// `SV_Msg_f` (QW-13.10): with no level, `"Current msg level is %i\n"`; else the client's
    /// print level set and `"Msg level set to %i\n"` printed at `PRINT_HIGH`, which a level
    /// above it no longer lets through.
    pub(super) fn msg_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        let Some(state) = self.quake_world_client_mut(id) else {
            return Ok(());
        };
        let text = if let [_, level] = argv {
            state.message_level = atoi(level);
            format!("Msg level set to {}\n", state.message_level)
        } else {
            format!("Current msg level is {}\n", state.message_level)
        };
        self.print_to(progs, id, PRINT_HIGH, text.as_bytes())
    }

    /// `SV_Say (team)` (QW-13.11): the words after the command, a quoted one without its
    /// quotes, after the speaker's name, to every spawned client at `PRINT_CHAT`: from a
    /// spectator with `sv_spectalk` 0 only to spectators, and to a team only to the players
    /// whose userinfo `team` is the speaker's, or from a spectator to the spectators. A client
    /// that said four things within four seconds is locked out for ten, unless the server is
    /// paused.
    pub(super) fn say_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
        args: &[u8],
        team: SayTo,
    ) -> Result<(), WorldError> {
        if argv.len() < SAY_WORDS {
            return Ok(());
        }
        // `Info_ValueForKey`, whose rotating buffers each lookup moves on (QW-9.2).
        let team_of = |world: &mut Self, other: ClientId| {
            let table = InfoTable::User(other.info_slot());
            world
                .info_op(|info, _| info.value_for_key(table, b"team"))
                .text()
                .to_vec()
        };
        let t1 = match team {
            SayTo::Team => {
                let team = team_of(self, id);
                team.get(..TEAM_TEXT).unwrap_or(&team).to_vec()
            }
            SayTo::All => Vec::new(),
        };
        let spectator = self.is_spectator(id);
        let spectalk = self.setting_value("sv_spectalk") != 0.0;
        let name = self.client_name(id).unwrap_or_default();
        let mut text = if spectator && (!spectalk || team == SayTo::Team) {
            [b"[SPEC] ".as_slice(), &name, b": "].concat()
        } else if team == SayTo::Team {
            [b"(".as_slice(), &name, b"): "].concat()
        } else {
            [name.as_slice(), b": "].concat()
        };
        if let Some(refusal) = self.flood_check(id) {
            return self.print_to(progs, id, PRINT_CHAT, &refusal);
        }
        // `if (*p == '"') { p++; p[Q_strlen(p)-1] = 0; }`
        let said = match args.strip_prefix(b"\"") {
            Some(quoted) => quoted.split_last().map_or(&[][..], |(_, rest)| rest),
            None => args,
        };
        text.extend_from_slice(said);
        text.push(b'\n');
        let ids: Vec<ClientId> = self.builtins.messages.clients.max().ids().collect();
        for other in ids {
            let Some(state) = self.quake_world_client(other) else {
                continue;
            };
            if !state.connection.is_spawned() {
                continue;
            }
            let other_spectator = state.role == Role::Spectator;
            if spectator && !spectalk && !other_spectator {
                continue;
            }
            if team == SayTo::Team {
                let same_team = if spectator {
                    other_spectator
                } else {
                    let t2 = team_of(self, other);
                    t1.as_slice() == t2.as_slice() && !other_spectator
                };
                if !same_team {
                    continue;
                }
            }
            self.print_to(progs, other, PRINT_CHAT, &text)?;
        }
        Ok(())
    }

    /// `SV_Say`'s flood check of client `id` (QW-13.11, QW-23.8): the refusal it prints, or
    /// `None` with the message's time kept. A locked client is told how many whole seconds
    /// remain; a client whose `fp_messages`th message back was said less than `fp_persecond`
    /// seconds ago is locked for `fp_secondsdead` and told `fp_msg`, or the seconds when it is
    /// empty. A paused server checks neither, and with `fp_messages` 0 nothing is checked or
    /// kept.
    fn flood_check(&mut self, id: ClientId) -> Option<Vec<u8>> {
        let realtime = self.builtins.quakeworld.realtime;
        let paused = self.builtins.paused;
        let fp = self.builtins.quakeworld.floodprot.clone();
        // `if (fp_messages)`: `floodprot` sets only 1 to 10.
        let messages = usize::try_from(fp.messages).ok().filter(|&m| m != 0)?;
        let state = self.quake_world_client_mut(id)?;
        let flood: &mut Flood = &mut state.flood;
        if !paused && realtime < flood.locked_till {
            let left = double_to_int(flood.locked_till - realtime);
            return Some(format!("You can't talk for {left} more seconds\n").into_bytes());
        }
        // `tmp = host_client->whensaidhead - fp_messages + 1; if (tmp < 0) tmp = 10+tmp;`
        let back = flood
            .head
            .wrapping_add((WHENSAID + 1).saturating_sub(messages))
            .checked_rem(WHENSAID)
            .unwrap_or(0);
        let said = flood.when_said.get(back).copied().unwrap_or(0.0);
        if !paused && said != 0.0 && realtime - said < f64::from(fp.per_second) {
            flood.locked_till = realtime + f64::from(fp.seconds_dead);
            if fp.message.is_empty() {
                return Some(
                    format!(
                        "FloodProt: You can't talk for {} seconds.\n",
                        fp.seconds_dead
                    )
                    .into_bytes(),
                );
            }
            let mut text = b"FloodProt: ".to_vec();
            text.extend_from_slice(&fp.message);
            text.push(b'\n');
            return Some(text);
        }
        flood.head = flood
            .head
            .wrapping_add(1)
            .checked_rem(WHENSAID)
            .unwrap_or(0);
        if let Some(entry) = flood.when_said.get_mut(flood.head) {
            *entry = realtime;
        }
        None
    }

    /// `SV_ShowServerinfo_f` (QW-13.10): `Info_Print (svs.info);`.
    pub(super) fn serverinfo_command(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        self.info_print(progs, InfoTable::Server)
    }

    /// `SV_BeginDownload_f` (QW-13.12): a name with `..`, with `allow_download` 0, starting
    /// with `.` or `/`, of a kind whose `allow_download_*` is 0, or not in a directory is
    /// refused, `svc_download` with `-1` and 0; else the name is lowercased and its file
    /// opened, and one missing, or a map the search path finds in a pack, is refused the same;
    /// else the first chunk goes, `SV_NextDownload_f`.
    pub(super) fn download_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        let name = argv.get(1).cloned().unwrap_or_default();
        let refused_kind = [
            (&b"skins/"[..], "allow_download_skins"),
            (b"progs/", "allow_download_models"),
            (b"sound/", "allow_download_sounds"),
            // `strncmp(name, "maps/", 6)` reaches the NUL: only the name `maps/` itself.
            (b"maps/", "allow_download_maps"),
        ]
        .into_iter()
        .any(|(prefix, setting)| {
            c_prefix_eq(&name, prefix, PREFIX_CHECK) && self.setting_value(setting) == 0.0
        });
        let refused = name.windows(2).any(|pair| pair == b"..")
            || self.setting_value("allow_download") == 0.0
            || name.first() == Some(&b'.')
            || name.first() == Some(&b'/')
            || refused_kind
            || !name.contains(&b'/');
        if refused {
            return self.refuse_download(progs, id);
        }
        if let Some(state) = self.quake_world_client_mut(id) {
            state.download = None;
        }
        let name = name.to_ascii_lowercase();
        let text = String::from_utf8_lossy(&name).into_owned();
        let file = (self.builtins.files)(&text);
        let packed_map =
            c_prefix_eq(&name, b"maps/", MAP_PREFIX_CHECK) && self.packed_files.contains(&text);
        let Some(file) = file.filter(|_| !packed_map) else {
            return self.refuse_download(progs, id);
        };
        if let Some(state) = self.quake_world_client_mut(id) {
            state.download = Some(Download { file, count: 0 });
        }
        self.next_download_command(progs, id)
    }

    /// `SV_BeginDownload_f`'s refusal: `svc_download`, `-1` and 0.
    fn refuse_download(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        let msg = Msg::of(SVC_DOWNLOAD).short(-1).byte(0);
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .reliable_block(id, DOWNLOAD_BYTES, msg.bytes())
            .map_err(WorldError::Frame)
    }

    /// `SV_NextDownload_f` (QW-13.12): for a client being sent a file, `svc_download` with
    /// the next at most 768 bytes, their count and the percent sent, and the file closed once
    /// all of it went.
    pub(super) fn next_download_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let Some(state) = self.quake_world_client_mut(id) else {
            return Ok(());
        };
        let Some(download) = &mut state.download else {
            return Ok(());
        };
        let size = download.file.len();
        let r = size.saturating_sub(download.count).min(DOWNLOAD_CHUNK);
        let chunk = download
            .file
            .get(download.count..download.count.saturating_add(r))
            .unwrap_or_default()
            .to_vec();
        download.count = download.count.saturating_add(r);
        // `if (!size) size = 1;`
        let percent = download
            .count
            .saturating_mul(PERCENT)
            .checked_div(size.max(1))
            .unwrap_or(0);
        if download.count == size {
            state.download = None;
        }
        let msg = Msg::of(SVC_DOWNLOAD)
            .short(i32::try_from(r).unwrap_or(0))
            .byte(i32::try_from(percent).unwrap_or(0))
            .raw(&chunk);
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .reliable_block(id, DOWNLOAD_ROOM.saturating_add(r), msg.bytes())
            .map_err(WorldError::Frame)
    }

    /// `SV_PTrack_f` (QW-13.13): for a spectator, `ptrack <n>` follows client `n` when it is a
    /// spawned player, its `goalentity` that player's edict; `ptrack` alone, or any other `n`
    /// after `"Invalid client to track\n"`, follows no one, its `goalentity` the world.
    pub(super) fn ptrack_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        if !self.is_spectator(id) {
            return Ok(());
        }
        let tracked = match argv {
            [_, n] => {
                let n = atoi(n);
                let target = usize::try_from(n)
                    .ok()
                    .filter(|&n| n < QW_LIMIT_MAX_CLIENTS)
                    .and_then(ClientId::new)
                    .filter(|&target| {
                        self.quake_world_client(target).is_some_and(|state| {
                            state.connection.is_spawned() && state.role == Role::Player
                        })
                    });
                if target.is_none() {
                    self.print_to(progs, id, PRINT_HIGH, b"Invalid client to track\n")?;
                }
                target
            }
            _ => None,
        };
        if let Some(state) = self.quake_world_client_mut(id) {
            state.spec_track = tracked;
        }
        let goal = tracked.map_or(0, ClientId::edict);
        SimCall::frame(&mut self.machine, progs, &mut self.builtins).set_entity(
            id.edict(),
            "goalentity",
            goal,
        );
        Ok(())
    }
}

/// Whom `say` speaks to, `SV_Say (team)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SayTo {
    /// `say`.
    All,
    /// `say_team`.
    Team,
}

#[cfg(test)]
mod tests;
