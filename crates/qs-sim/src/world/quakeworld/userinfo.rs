// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SVC_DirectConnect, SV_ExtractFromUserinfo, SV_DropClient, SV_CheckTimeouts, SV_CheckVars
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_SetInfo_f

//! QuakeWorld's clients and their info strings (QW-9.5, QW-9.7): what `SVC_DirectConnect` takes
//! from a connecting client's userinfo, `SV_ExtractFromUserinfo`, `setinfo`, `SV_DropClient`,
//! and the frame's `SV_CheckTimeouts` and `SV_CheckVars`.

use qc_builtins::engine_state::{MessageDest, StaticBuffer};
use qc_builtins::info::{
    HighChars, InfoString, InfoTable, InfoValue, MAX_INFO_STRING, QuakeWorldInfo,
};
use qc_progs::{Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::InProgram;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

use crate::World;
use crate::clients::connection::{Msg, NetAdr, Phase};
use crate::clients::{
    ClientId, ClientSlot, Connection, Lifecycle, QuakeWorldClient, Role, SlotKind, Tell,
};
use crate::messages::{FteClient, PRINT_HIGH};
use crate::protocol::quakeworld::{SVC_DISCONNECT, SVC_SETINFO};
use crate::server::ServerCall;
use crate::user_commands::atoi;
use crate::world::WorldError;
use qs_units::Vec3;

/// `SVC_DirectConnect`'s `strncpy (userinfo, Cmd_Argv(4), sizeof(userinfo)-2);`, the most of a
/// connecting client's userinfo it reads.
const CONNECT_USERINFO: usize = 1022;
/// The most of a userinfo the client's slot keeps, `sizeof(newcl->userinfo)-1`.
const SLOT_USERINFO: usize = MAX_INFO_STRING - 1;
/// The bytes `SVC_DirectConnect` keeps with `sv_highchars` 0, `if (*q > 31 && *q <= 127)`.
const LOW_KEPT: core::ops::RangeInclusive<u8> = 32..=127;
/// `newname[80]`'s text, `strncpy(newname, val, sizeof(newname) - 1);`.
const NEW_NAME: usize = 79;
/// `client_t`'s `name[32]`'s text.
const CLIENT_NAME: usize = 31;
/// Where a duplicate name too long for `name` is cut, `val[sizeof(cl->name) - 4] = 0;`.
const DUPLICATE_CUT: usize = 28;
/// `"(%d)%-.40s"`'s most bytes of the name.
const DUPLICATE_NAME: usize = 40;
/// The seconds between name changes that start a new count, `realtime - cl->lastnametime >
/// 5`, and the count past which a client is kicked, `cl->lastnamecount++ > 4`.
const NAME_SPAM_SECONDS: f64 = 5.0;
const NAME_SPAM_COUNT: i32 = 4;
/// Where `)` closes a numbered name's `(n)` of one digit and of two, `if (val[2] == ')')` and
/// `else if (val[3] == ')')`, and the bytes each skips.
const ONE_DIGIT_CLOSE: usize = 2;
const TWO_DIGIT_CLOSE: usize = 3;
const ONE_DIGIT_SKIP: usize = ONE_DIGIT_CLOSE + 1;
const TWO_DIGIT_SKIP: usize = TWO_DIGIT_CLOSE + 1;
/// The least and most `rate` the userinfo may ask for.
pub(super) const MIN_RATE: i32 = 500;
pub(super) const MAX_RATE: i32 = 10000;
/// `SV_SpawnSpectator`'s `sv_player->v.view_ofs[2] = 22;`.
const SPECTATOR_VIEW_HEIGHT: f32 = 22.0;
/// `setinfo <key> <value>`'s words.
const SETINFO_WORDS: usize = 3;
/// `Info_Print`'s key width, `if (l < 20)`.
const INFO_PRINT_KEY: usize = 20;
/// `needpass`'s bits: a password for players, then for spectators.
const NEEDPASS_PLAYERS: i32 = 1;
const NEEDPASS_SPECTATORS: i32 = 2;

/// The bytes `SV_ExtractFromUserinfo` trims from a name's ends.
const fn is_name_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\r' | b'\n')
}

/// Whether a password setting asks for one: `pw[0] && strcmp(pw, "none")`, or for the
/// connect checks `stricmp`.
fn asks(password: &str, none_case: Case) -> bool {
    !password.is_empty()
        && match none_case {
            Case::Exact => password != "none",
            Case::Ignored => !password.eq_ignore_ascii_case("none"),
        }
}

/// How a password is compared with `none`.
#[derive(Clone, Copy)]
enum Case {
    Exact,
    Ignored,
}

impl World {
    /// Runs `op` on the server's info strings with `sv_highchars`, then gives each string
    /// QuakeC holds from an info buffer that buffer's text (QW-9.2).
    pub(super) fn info_op<T>(&mut self, op: impl FnOnce(&mut QuakeWorldInfo, HighChars) -> T) -> T {
        let engine = self.server.builtins.engine_mut();
        let high = engine.cvars.high_chars();
        let result = op(engine.cvars.info_mut(), high);
        engine.sync_info_buffers();
        result
    }

    /// Gives the string `netname` holds of client `id`'s name buffer, once its spawn has made
    /// it, the client's name now (QW-4.2, QW-9.5).
    fn sync_client_name(&mut self, id: ClientId) {
        let name = self
            .server
            .clients
            .get(id)
            .map_or_default(|client| client.name.clone());
        let strings = &mut self.server.builtins.engine_mut().strings;
        let buffer = StaticBuffer::ClientName(id.info_slot());
        if strings.static_value(buffer).is_some() {
            let _value = strings.set_static(buffer, name);
        }
    }

    pub(super) fn setting_value(&self, name: &str) -> f32 {
        self.server
            .builtins
            .engine()
            .cvars
            .value(name)
            .unwrap_or(0.0)
    }

    /// `SVC_DirectConnect` past the challenge (QW-9.5, QW-8.1, QW-21.6): the userinfo `sent`
    /// read, a spectator's or a player's password checked, a client already at `from` with
    /// `qport` or its port refused while connected and else dropped, the server's limits
    /// applied, and the client set up in the first free slot with its link to `from`, its
    /// userinfo, its name taken from it, and `SetNewParms` run for its parms. The slot, or
    /// `None` with the refusal printed and sent back.
    pub(super) fn connect_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        (from, qport): (NetAdr, u16),
        sent: &[u8],
    ) -> Result<Option<ClientId>, WorldError> {
        let sent = sent.get(..CONNECT_USERINFO).unwrap_or(sent);
        self.info_op(|info, _| {
            info.replace(InfoTable::Connecting, InfoString::of(sent, MAX_INFO_STRING));
        });
        let Some(role) = self.check_passwords(progs, from)? else {
            return Ok(None);
        };
        // "so every client gets a unique id"
        let userid = self.server.quakeworld.userid.wrapping_add(1);
        self.server.quakeworld.userid = userid;
        // "if there is allready a slot for this ip, drop it"
        if let Some((id, phase)) = self.linked_slot(from, qport) {
            if phase == Some(Phase::Connected) {
                self.con_printf(progs, format!("{from}:dup connect\n").as_bytes())?;
                self.server.quakeworld.userid = userid.wrapping_sub(1);
                return Ok(None);
            }
            self.con_printf(progs, format!("{from}:reconnect\n").as_bytes())?;
            self.drop_quakeworld(progs, id)?;
        }
        self.clamp_client_limits(progs)?;
        if self.server_full(role) {
            self.con_printf(progs, format!("{from}:full connect\n").as_bytes())?;
            self.print_back(from, b"\nserver is full\n\n");
            return Ok(None);
        }
        if self.is_refused(progs, from)? {
            return Ok(None);
        }
        let is_free = |id: &ClientId| {
            self.server
                .clients
                .get(*id)
                .and_then(|slot| match slot.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .is_some_and(|state| !state.connection.is_in_use())
        };
        let realtime = self.server.quakeworld.realtime;
        let Some(id) = self.maxplayers().ids().find(is_free) else {
            self.con_printf(progs, b"WARNING: miscounted available clients\n")?;
            return Ok(None);
        };
        self.accept(from);
        self.info_op(|info, high| {
            let connecting = info.table(InfoTable::Connecting).as_bytes();
            let copied: Vec<u8> = match high {
                HighChars::Filtered => connecting
                    .iter()
                    .copied()
                    .filter(|byte| LOW_KEPT.contains(byte))
                    .take(SLOT_USERINFO)
                    .collect(),
                // The server's `sv_highchars` is never the client's build, which filters only
                // as it sets a key.
                HighChars::Kept | HighChars::Client => {
                    connecting.iter().copied().take(SLOT_USERINFO).collect()
                }
            };
            info.replace(
                InfoTable::User(id.info_slot()),
                InfoString::of(&copied, MAX_INFO_STRING),
            );
        });
        let engine = self.server.builtins.engine_mut();
        if let Some(active) = engine.clients_active.get_mut(id.slot()) {
            *active = true;
        }
        // `memset (newcl, 0, sizeof(client_t));`: a mark left on the slot is gone (QW-3.9).
        engine.drops.remove(&id.slot());
        if let Some(client) = self.server.clients.get_mut(id) {
            client.kind = SlotKind::Local;
            client.name.clear();
            client.fte = FteClient::default();
            if let Some(state) = match client.lifecycle_mut() {
                Lifecycle::QuakeWorld(client) => Some(&mut **client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            } {
                *state = QuakeWorldClient {
                    connection: Connection::connect(from, qport, realtime),
                    role,
                    userid,
                    ..QuakeWorldClient::default()
                };
            }
        }
        if self.profile().starts_as_fte()
            && let Some(link) = self.link_mut(id)
        {
            link.loop_back();
        }
        self.sync_client_name(id);
        self.extract_from_userinfo(progs, id)?;
        let mut call = self.call(progs);
        // `newcl->spawn_parms[i] = (&pr_global_struct->parm1)[i];`
        let parms = call.new_parms().map_err(WorldError::Frame)?;
        if let Some(client) = call.server.clients.get_mut(id) {
            client.spawn_parms = parms;
        }
        Ok(Some(id))
    }

    /// Whether the program keeps out the client at `from` that connects, which then reads why
    /// (FTEBI-38.8).
    fn is_refused(&mut self, progs: &Progs<'_>, from: NetAdr) -> Result<bool, WorldError> {
        let info = self.server.builtins.engine().cvars.info();
        let userinfo = info.table(InfoTable::Connecting).as_bytes().to_vec();
        let mut call = self.call(progs);
        let refusal = call.program_refuses(&from.to_string(), &userinfo, None);
        let Some(reason) = refusal.map_err(WorldError::Frame)? else {
            return Ok(false);
        };
        self.con_dprintf(progs, b"* Game rejected a connection.\n")?;
        self.print_back(from, &[b"\n", reason.as_slice()].concat());
        Ok(true)
    }

    /// The slot in use whose client is at `from`'s IP with `qport` or `from`'s port, and its
    /// phase, which `SVC_DirectConnect` tests against `cs_connected` (QW-21.6).
    fn linked_slot(&self, from: NetAdr, qport: u16) -> Option<(ClientId, Option<Phase>)> {
        self.server.clients.iter().find_map(|(id, slot)| {
            let state = match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }?;
            let link = state.connection.link()?;
            let remote = link.netchan.remote_address;
            let same =
                from.same_base(remote) && (link.qport == qport || remote.port() == from.port());
            same.then(|| (id, state.connection.phase()))
        })
    }

    /// `SVC_DirectConnect`'s password checks on the connecting userinfo (QW-9.5): a `spectator`
    /// key not `0` makes a spectator, whose key must match `spectator_password` unless it is
    /// empty or `none`, and is replaced by `*spectator`; any other must match `password` the
    /// same way, and its `password` key is removed. `None` when the password is wrong, printed
    /// and sent back to `from`.
    fn check_passwords(
        &mut self,
        progs: &Progs<'_>,
        from: NetAdr,
    ) -> Result<Option<Role>, WorldError> {
        let spectator = self
            .info_op(|info, _| info.value_for_key(InfoTable::Connecting, b"spectator"))
            .text()
            .to_vec();
        if !spectator.is_empty() && spectator != b"0" {
            let password = self
                .setting_text("spectator_password")
                .unwrap_or_default()
                .to_owned();
            if asks(&password, Case::Ignored) && password.as_bytes() != spectator {
                let text = format!("{from}:spectator password failed\n");
                self.con_printf(progs, text.as_bytes())?;
                self.print_back(from, b"\nrequires a spectator password\n\n");
                return Ok(None);
            }
            self.info_op(|info, high| {
                info.remove_key(InfoTable::Connecting, b"spectator");
                let _refused =
                    info.set_value_for_star_key(InfoTable::Connecting, b"*spectator", b"1", high);
            });
            return Ok(Some(Role::Spectator));
        }
        let given = self
            .info_op(|info, _| info.value_for_key(InfoTable::Connecting, b"password"))
            .text()
            .to_vec();
        let password = self.setting_text("password").unwrap_or_default().to_owned();
        if asks(&password, Case::Ignored) && password.as_bytes() != given {
            self.con_printf(progs, format!("{from}:password failed\n").as_bytes())?;
            self.print_back(from, b"\nserver requires a password\n\n");
            return Ok(None);
        }
        self.info_op(|info, _| info.remove_key(InfoTable::Connecting, b"password"));
        Ok(Some(Role::Player))
    }

    /// `SVC_DirectConnect`'s limits: `maxclients` and `maxspectators` cut to `MAX_CLIENTS`, and
    /// `maxspectators` set to `MAX_CLIENTS - maxspectators.value + maxclients.value` when the
    /// two together are more, as id writes it.
    fn clamp_client_limits(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let most = int_to_float(i32::try_from(QW_LIMIT_MAX_CLIENTS).unwrap_or(i32::MAX));
        if self.setting_value("maxclients") > most {
            self.set_setting(progs, "maxclients", most)?;
        }
        if self.setting_value("maxspectators") > most {
            self.set_setting(progs, "maxspectators", most)?;
        }
        let clients = self.setting_value("maxclients");
        let spectators = self.setting_value("maxspectators");
        if spectators + clients > most {
            self.set_setting(progs, "maxspectators", most - spectators + clients)?;
        }
        Ok(())
    }

    /// Whether the clients or spectators in slots that are not free, as `role` counts, are at
    /// their limit, `(int)maxclients.value` or `(int)maxspectators.value`.
    fn server_full(&self, role: Role) -> bool {
        let (mut players, mut spectators) = (0_i32, 0_i32);
        for id in self.maxplayers().ids() {
            let Some(client) = self.server.clients.get(id) else {
                continue;
            };
            let Some(state) = (match client.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }) else {
                continue;
            };
            if !state.connection.is_in_use() {
                continue;
            }
            match state.role {
                Role::Player => players = players.saturating_add(1),
                Role::Spectator => spectators = spectators.saturating_add(1),
            }
        }
        match role {
            Role::Player => players >= float_to_int(self.setting_value("maxclients")),
            Role::Spectator => spectators >= float_to_int(self.setting_value("maxspectators")),
        }
    }

    /// `SV_ExtractFromUserinfo` (QW-9.5): the client's name from its userinfo, trimmed of
    /// spaces, `unnamed` for none or `console`, and numbered while a spawned client has it; a
    /// client changing its name more than five times in five seconds is dropped. Then its
    /// `rate` and `msg`.
    pub(super) fn extract_from_userinfo(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let table = InfoTable::User(id.info_slot());
        if self.profile().starts_as_fte() {
            self.call(progs)
                .read_userinfo(id, Tell::Everyone)
                .map_err(WorldError::Frame)?;
            self.read_rate_and_level(id);
            return Ok(());
        }
        let mut val = self.info_op(|info, _| info.value_for_key(table, b"name"));
        let newname = trimmed_name(val.text());
        if val.text() != newname.as_slice() {
            val = self.set_and_look_up(table, b"name", &newname);
        }
        if val.text().is_empty() || val.text().eq_ignore_ascii_case(b"console") {
            val = self.set_and_look_up(table, b"name", b"unnamed");
        }
        let mut dupc = 1_i32;
        while self.name_taken(id, val.text()) {
            let mut text = val.text().to_vec();
            if text.len() > CLIENT_NAME {
                text.truncate(DUPLICATE_CUT);
                if let InfoValue::Found { buffer, .. } = val {
                    self.info_op(|info, _| info.truncate_buffer(buffer, DUPLICATE_CUT));
                }
            }
            let skip = match (
                text.first(),
                text.get(ONE_DIGIT_CLOSE),
                text.get(TWO_DIGIT_CLOSE),
            ) {
                (Some(b'('), Some(b')'), _) => ONE_DIGIT_SKIP,
                (Some(b'('), _, Some(b')')) => TWO_DIGIT_SKIP,
                _ => 0,
            };
            let rest = text.get(skip..).unwrap_or_default();
            let mut renamed = format!("({dupc})").into_bytes();
            renamed.extend_from_slice(rest.get(..DUPLICATE_NAME).unwrap_or(rest));
            dupc = dupc.wrapping_add(1);
            val = self.set_and_look_up(table, b"name", &renamed);
        }
        let realtime = self.server.quakeworld.realtime;
        let paused = self.server.paused;
        let Some(client) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        let starts = val.text().starts_with(&client.name);
        let old_name = client.name.clone();
        if !starts {
            let Some(state) = (match client.lifecycle_mut() {
                Lifecycle::QuakeWorld(client) => Some(&mut **client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }) else {
                return Ok(());
            };
            if !paused {
                if state.last_name_time == 0.0
                    || realtime - state.last_name_time > NAME_SPAM_SECONDS
                {
                    state.last_name_count = 0;
                    state.last_name_time = realtime;
                } else {
                    let count = state.last_name_count;
                    state.last_name_count = count.wrapping_add(1);
                    if count > NAME_SPAM_COUNT {
                        let mut kicked = old_name;
                        kicked.extend_from_slice(b" was kicked for name spam\n");
                        let mut call = self.call(progs);
                        call.broadcast_print_quakeworld(PRINT_HIGH, &kicked)
                            .and_then(|()| {
                                call.client_print(
                                    id,
                                    PRINT_HIGH,
                                    b"You were kicked from the game for name spamming\n",
                                )
                            })
                            .map_err(WorldError::Frame)?;
                        return self.drop_quakeworld(progs, id);
                    }
                }
            }
            if state.connection.is_spawned() && state.role == Role::Player {
                let mut changed = old_name;
                changed.extend_from_slice(b" changed name to ");
                changed.extend_from_slice(val.text());
                changed.push(b'\n');
                self.call(progs)
                    .broadcast_print_quakeworld(PRINT_HIGH, &changed)
                    .map_err(WorldError::Frame)?;
            }
        }
        let Some(client) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        client.name = val
            .text()
            .get(..CLIENT_NAME)
            .unwrap_or_else(|| val.text())
            .to_vec();
        self.sync_client_name(id);
        self.read_rate_and_level(id);
        Ok(())
    }

    /// The keys `rate` and `msg` of client `id`, which `SV_ExtractFromUserinfo` reads last.
    fn read_rate_and_level(&mut self, id: ClientId) {
        let table = InfoTable::User(id.info_slot());
        let rate = self
            .info_op(|info, _| info.value_for_key(table, b"rate"))
            .text()
            .to_vec();
        let message_level = self
            .info_op(|info, _| info.value_for_key(table, b"msg"))
            .text()
            .to_vec();
        if let Some(state) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
        {
            if !rate.is_empty()
                && let Some(link) = state.connection.link_mut()
            {
                let rate = atoi(&rate).clamp(MIN_RATE, MAX_RATE);
                // `cl->netchan.rate = 1.0/i;`
                link.netchan.rate = double_to_float(1.0 / f64::from(rate));
            }
            if !message_level.is_empty() {
                state.message_level = atoi(&message_level);
            }
        }
    }

    /// `SV_Begin_f`'s look-ups of the client's `pmodel` and `emodel`, which take two of the
    /// info buffers (QW-9.5).
    pub(super) fn look_up_model_checks(&mut self, id: ClientId) -> (u32, u32) {
        let table = InfoTable::User(id.info_slot());
        // `unsigned pmodel = atoi (...)`: the int as an unsigned.
        let unsigned = |value: InfoValue| u32::from_ne_bytes(atoi(value.text()).to_ne_bytes());
        self.info_op(|info, _| {
            let pmodel = info.value_for_key(table, b"pmodel");
            let emodel = info.value_for_key(table, b"emodel");
            (unsigned(pmodel), unsigned(emodel))
        })
    }

    /// `Info_SetValueForKey (cl->userinfo, "name", newname, MAX_INFO_STRING); val =
    /// Info_ValueForKey (cl->userinfo, "name");`, for any key.
    fn set_and_look_up(&mut self, table: InfoTable, key: &[u8], value: &[u8]) -> InfoValue {
        self.info_op(|info, high| {
            let _refused = info.set_value_for_key(table, key, value, high);
            info.value_for_key(table, key)
        })
    }

    /// Whether a spawned client other than `id` has the name `name`, compared with `stricmp`.
    fn name_taken(&self, id: ClientId, name: &[u8]) -> bool {
        self.maxplayers()
            .ids()
            .filter(|&other| other != id)
            .filter_map(|other| self.server.clients.get(other))
            .any(|client| client.is_spawned() && client.name.eq_ignore_ascii_case(name))
    }

    /// `SV_SetInfo_f` (QW-9.5): `setinfo <key> <value>` sets a key of the client's userinfo
    /// that is not a star key, and a change takes the client's name, rate and print level
    /// from it again.
    pub(super) fn setinfo_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        if argv.len() == 1 {
            self.call(progs)
                .con_printf(b"User info settings:\n")
                .map_err(WorldError::Frame)?;
            return self.info_print(progs, InfoTable::User(id.info_slot()));
        }
        if argv.len() != SETINFO_WORDS {
            return self
                .call(progs)
                .con_printf(b"usage: setinfo [ <key> <value> ]\n")
                .map_err(WorldError::Frame);
        }
        let [_, key, value] = argv else {
            return Ok(());
        };
        if key.first() == Some(&b'*') {
            return Ok(());
        }
        let table = InfoTable::User(id.info_slot());
        let old = self
            .info_op(|info, _| info.value_for_key(table, key))
            .text()
            .to_vec();
        let new = self.set_and_look_up(table, key, value);
        if new.text() == old.as_slice() {
            return Ok(());
        }
        self.extract_from_userinfo(progs, id)?;
        // `svc_setinfo`, the slot, the key and `Info_ValueForKey(host_client->userinfo,
        // Cmd_Argv(1))` to `sv.reliable_datagram`.
        let value = self.info_op(|info, _| info.value_for_key(table, key));
        let msg = Msg::of(SVC_SETINFO)
            .byte(i32::try_from(id.slot()).unwrap_or(0))
            .string(key)
            .string(value.text());
        self.call(progs)
            .write_quake_world(MessageDest::All, msg.bytes())
            .map_err(WorldError::Frame)
    }

    /// `Info_Print (s)` of `table` (QW-13.2): each key padded to 20 bytes and its value on the
    /// same line, or `"MISSING VALUE\n"` for a key the text ends after; `setinfo` with no words
    /// prints the userinfo after `"User info settings:\n"`, and `serverinfo` the serverinfo
    /// (QW-13.10).
    pub(super) fn info_print(
        &mut self,
        progs: &Progs<'_>,
        table: InfoTable,
    ) -> Result<(), WorldError> {
        let text = self
            .server
            .builtins
            .engine()
            .cvars
            .info()
            .table(table)
            .as_bytes()
            .to_vec();
        let mut call = self.call(progs);
        let mut rest = text.strip_prefix(b"\\").unwrap_or(&text);
        while !rest.is_empty() {
            let key_end = rest.iter().position(|&b| b == b'\\').unwrap_or(rest.len());
            let (key, after) = rest.split_at(key_end);
            let mut key = key.to_vec();
            if key.len() < INFO_PRINT_KEY {
                key.resize(INFO_PRINT_KEY, b' ');
            }
            call.con_printf(&key).map_err(WorldError::Frame)?;
            let Some(after) = after.get(1..) else {
                return call
                    .con_printf(b"MISSING VALUE\n")
                    .map_err(WorldError::Frame);
            };
            let value_end = after
                .iter()
                .position(|&b| b == b'\\')
                .unwrap_or(after.len());
            let (value, tail) = after.split_at(value_end);
            let mut line = value.to_vec();
            line.push(b'\n');
            call.con_printf(&line).map_err(WorldError::Frame)?;
            rest = tail.get(1..).unwrap_or_default();
        }
        Ok(())
    }

    /// QuakeWorld's `SV_DropClient` (QW-9.7): a spawned player's `ClientDisconnect`, or a
    /// spawned spectator's `SpectatorDisconnect` when the progs has one, each with `self` the
    /// client's edict; then the client is a zombie, its frags, name and userinfo cleared.
    pub(super) fn drop_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), WorldError> {
        let Some(client) = self.server.clients.get(id) else {
            return Ok(());
        };
        let Some(state) = (match client.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(&**client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        let (spawned, role) = (state.connection.is_spawned(), state.role);
        let kind = client.kind;
        // `MSG_WriteByte (&drop->netchan.message, svc_disconnect);`, which may overflow.
        if let Some(link) = self
            .server
            .clients
            .get_mut(id)
            .and_then(ClientSlot::link_mut)
        {
            let _cleared = link.netchan.message.write(&[SVC_DISCONNECT]);
        }
        let ent = id.edict();
        let mut call = self.call(progs);
        if spawned {
            let function = match role {
                Role::Player => call.global("ClientDisconnect").as_i32(),
                Role::Spectator => call.function_named(b"SpectatorDisconnect"),
            };
            if function != 0 {
                let value = call.value_of(ent);
                call.set_global("self", Slot::from_i32(value));
                call.run(function).map_err(WorldError::Frame)?;
            }
        }
        // `Con_Printf ("Client %s removed\n",drop->name);`, which a user command's redirect
        // sends (QW-13.2).
        let slot = call.server.clients.get(id);
        let name = slot.map_or_default(|slot| slot.name.clone());
        let print = if call.is_ftes() {
            role.removed(&name)
        } else {
            let what = match role {
                Role::Player => b"Client ".as_slice(),
                Role::Spectator => b"Spectator ",
            };
            [what, &name, b" removed\n"].concat()
        };
        call.con_printf(&print).map_err(WorldError::Frame)?;
        call.set_float(ent, "frags", 0.0);
        let realtime = self.server.quakeworld.realtime;
        if let Some(client) = self.server.clients.get_mut(id) {
            client.old_frags = 0;
            client.name.clear();
            if let Some(state) = match client.lifecycle_mut() {
                Lifecycle::QuakeWorld(client) => Some(&mut **client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            } {
                // FTEBI-33.4: a bot of the program's leaves its slot free at once.
                if kind == SlotKind::Bot {
                    state.connection = Connection::Free;
                } else {
                    state.connection.drop_at(realtime);
                }
                state.connection_started = realtime;
                // QW-18.8: `fclose (drop->download)`, `fclose (drop->upload)`, `*drop->uploadfn
                // = 0;`.
                state.download = None;
                state.upload = None;
                state.uploadfn = None;
            }
        }
        self.sync_client_name(id);
        if let Some(active) = self
            .server
            .builtins
            .engine_mut()
            .clients_active
            .get_mut(id.slot())
        {
            *active = false;
        }
        self.info_op(|info, _| info.clear_user(id.info_slot()));
        // "send notification to all remaining clients": `SV_FullClientUpdate (drop,
        // &sv.reliable_datagram);` (QW-13.5).
        self.call(progs)
            .full_client_update_all(id)
            .map_err(WorldError::Frame)
    }

    /// `SV_CheckTimeouts` (QW-9.7): a zombie's slot is free once `zombietime` has passed since
    /// it was dropped, and a paused server with no player connected is unpaused, its slots
    /// told. A local client sends a packet every frame, so none times out.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] with `SZ_GetSpace`'s fatal error.
    pub(super) fn check_timeouts(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let realtime = self.server.quakeworld.realtime;
        let zombietime = f64::from(self.setting_value("zombietime"));
        // `float droptime = realtime - timeout.value;`
        let droptime = double_to_float(realtime - f64::from(self.setting_value("timeout")));
        let mut players = 0_usize;
        for id in self.maxplayers().ids() {
            let slot = self.server.clients.get(id);
            // FTEBI-33.5: a bot of the program's sends nothing to wait for.
            let is_heard = slot.is_some_and(|slot| slot.kind != SlotKind::Bot);
            let Some(state) = slot.and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }) else {
                continue;
            };
            if state.connection.is_active() {
                if state.role == Role::Player {
                    players = players.saturating_add(1);
                }
                // QW-9.10: `if (cl->netchan.last_received < droptime)`, dropped and freed.
                let silent = state
                    .connection
                    .link()
                    .is_some_and(|link| is_heard && link.netchan.last_received < droptime);
                if silent {
                    let mut text = self.client_name(id).unwrap_or_default();
                    text.extend_from_slice(b" timed out\n");
                    self.call(progs)
                        .broadcast_print_quakeworld(PRINT_HIGH, &text)
                        .map_err(WorldError::Frame)?;
                    self.drop_quakeworld(progs, id)?;
                    // "don't bother with zombie state"
                    if let Some(state) = self.quake_world_client_mut(id) {
                        state.connection = Connection::Free;
                    }
                }
            }
            if let Some(state) = self.quake_world_client_mut(id) {
                state.connection.free_zombie(realtime, zombietime);
            }
        }
        if self.server.paused && players == 0 {
            let mut call = self.call(progs);
            if call.may_toggle_pause(None).map_err(WorldError::Frame)? {
                call.toggle_pause_quakeworld(b"Pause released since no players are left.\n")
                    .map_err(WorldError::Frame)?;
            }
        }
        Ok(())
    }

    /// `SV_CheckVars` (QW-9.4): when `password` or `spectator_password` has been set since the
    /// last check, the serverinfo's `needpass` is set again, 1 for a players' password and 2
    /// for a spectators', or removed for neither.
    pub(super) fn check_vars(&mut self) {
        let cvars = &self.server.builtins.engine().cvars;
        let sets = (cvars.sets("password"), cvars.sets("spectator_password"));
        if self.server.quakeworld.checked_passwords == Some(sets) {
            return;
        }
        self.server.quakeworld.checked_passwords = Some(sets);
        let mut needpass = 0;
        if asks(
            self.setting_text("password").unwrap_or_default(),
            Case::Exact,
        ) {
            needpass |= NEEDPASS_PLAYERS;
        }
        if asks(
            self.setting_text("spectator_password").unwrap_or_default(),
            Case::Exact,
        ) {
            needpass |= NEEDPASS_SPECTATORS;
        }
        let value = if needpass == 0 {
            Vec::new()
        } else {
            needpass.to_string().into_bytes()
        };
        self.info_op(|info, high| {
            let _refused = info.set_value_for_key(InfoTable::Server, b"needpass", &value, high);
        });
    }
}

impl ServerCall<'_, '_, '_> {
    /// `SV_SpawnSpectator` (QW-9.8): the spectator's edict at the origin with a `view_ofs` of
    /// 22 up, then at the first `info_player_start` from edict `MAX_CLIENTS - 1` on.
    pub(crate) fn spawn_spectator(&mut self, ent: usize) {
        self.set_vector(ent, "origin", Vec3::ZERO);
        self.set_vector(ent, "view_ofs", Vec3::new(0.0, 0.0, SPECTATOR_VIEW_HEIGHT));
        let first = QW_LIMIT_MAX_CLIENTS.saturating_sub(1);
        let num_edicts = self.vm.machine_view().edicts().num_edicts();
        for n in first..num_edicts {
            let classname = self.entity_raw(n, "classname");
            if self.string_text(classname) == b"info_player_start" {
                let origin = self.vector(n, "origin");
                self.set_vector(ent, "origin", origin);
                return;
            }
        }
    }

    /// The function named `name`, `ED_FindFunction`'s index, as `PR_LoadProgs` finds
    /// `SpectatorConnect`, `SpectatorThink` and `SpectatorDisconnect`; 0 for none. Of FTE's
    /// programs it is the first one's that has it (FTEBI-19.1).
    pub(crate) fn function_named(&self, name: &[u8]) -> i32 {
        let (machine, progs) = (self.vm.machine_view(), self.vm.progs());
        let found = if self.server.builtins.engine().profile.runs_fte_vm() {
            machine.find_function(progs, name, InProgram::First)
        } else {
            machine.function_index(progs, name, InProgram::First)
        };
        found.unwrap_or(0)
    }
}

/// `SV_ExtractFromUserinfo`'s trim of `name`: its first 79 bytes, without the spaces, carriage
/// returns and line feeds before it, `unnamed` when it is only those, and without those after
/// it, the first byte always kept.
fn trimmed_name(name: &[u8]) -> Vec<u8> {
    let mut newname = name.get(..NEW_NAME).unwrap_or(name).to_vec();
    let leading = newname
        .iter()
        .take_while(|&&byte| is_name_space(byte))
        .count();
    if leading > 0 {
        if leading == newname.len() {
            newname = b"unnamed".to_vec();
        } else {
            newname.drain(..leading);
        }
    }
    while newname.len() > 1 && newname.last().is_some_and(|&byte| is_name_space(byte)) {
        newname.pop();
    }
    newname
}

#[cfg(test)]
mod tests;
