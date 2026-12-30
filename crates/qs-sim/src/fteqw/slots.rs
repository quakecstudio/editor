// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_newcheckclient, PF_checkclient_Internal, PF_checkclient, PF_dropclient, PF_spawnclient, PF_clienttype, PF_aim, PF_setspawnparms, PF_changelevel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_ExtractFromUserinfo, SV_DropClient
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_DespawnClient
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnParmsToQC

//! The builtins about the server's client slots, and which level the clients go to next
//! (FTEBI-33).

use qc_builtins::engine_state::{BUILTIN_CHECKCLIENT_INTERVAL, BUILTIN_FL_NOTARGET};
use qc_builtins::fte::Function;
use qc_builtins::fte::parse::{Escapes, Quotes, quoted};
use qc_builtins::userinfo::atoi;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_units::{Axis, Vec3};

use super::map::MapCall;
use super::world::MoveFlags;
use crate::clients::connection::{Connection, NetAdr};
use crate::clients::{
    ClientId, ClientSlot, Hexen2Client, Lifecycle, QuakeFlags, QuakeWorldClient, Role, SlotKind,
};
use crate::server::ServerCall;
use crate::spawn::c_atof;
use crate::{HALF, POINT};

/// The furthest that `checkclient` sees.
const SIGHT: f32 = 2048.0;
/// How far `aim` looks.
const AIM: f32 = 2048.0;
/// `DAMAGE_AIM`.
const DAMAGE_AIM: f32 = 2.0;
/// `sv_aim`, where it is not set, and `autoaimdot` of a client that wants no aim.
const NO_AIM: f32 = 2.0;
/// `CLIENTTYPE_*`.
const DISCONNECTED: f32 = 0.0;
const REAL: f32 = 1.0;
const BOT: f32 = 2.0;
const NOT_A_CLIENT: f32 = 3.0;
/// `MAX_QPATH`.
const NAME: usize = 128;
/// `SFL_NEW_UNIT` and `SFL_NEW_EPISODE` of `serverflags`: Hexen II keeps no level it has left.
const FORGETS_LEVELS: i32 = 16 | 32;
const BYTE_BITS: u32 = 3;
const BIT: usize = 7;

/// `lastcheck`, and what that client sees.
#[derive(Clone, Debug, Default)]
pub(super) struct Watched {
    /// The entity of the client.
    client: usize,
    /// `lastchecktime`.
    chosen_at: f64,
    eye: Vec3,
    /// The clusters it sees: `None` when no one asks which.
    sees: Option<Vec<u8>>,
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the slots.
    pub(super) fn slot(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Checkclient => self.checkclient(),
            Function::Aim => self.aim(),
            Function::Dropclient => self.dropclient(),
            Function::Spawnclient => self.spawnclient(),
            Function::Clienttype => self.clienttype(),
            Function::Setspawnparms => self.setspawnparms(),
            Function::Changelevel => self.changelevel(),
            _ => return None,
        })
    }

    pub(super) fn give_entity(&mut self, n: usize) -> Result<(), RunError> {
        self.read(|call| call.call().return_entity(EdictNumber::new(n)))
    }

    /// `PF_checkclient_Internal` (FTEBI-33.1).
    fn checkclient(&mut self) -> Result<(), RunError> {
        let me = self.program_self();
        let mut world = self.world();
        let now = world.clock();
        if now - world.server.fteqw.watched.chosen_at >= BUILTIN_CHECKCLIENT_INTERVAL {
            world.watch_next(now);
        }
        let view = world.vector(me, "origin") + world.vector(me, "view_ofs");
        let watched = &world.server.fteqw.watched;
        let client = watched.client;
        let is_there = !world.is_free(client) && world.float(client, "health") > 0.0;
        let away = view - watched.eye;
        let is_near = away.dot(away) <= SIGHT * SIGHT;
        let is_seen = watched.sees.as_ref().is_none_or(|sees| {
            // A place in the solid leaf is in no cluster, and sees nothing.
            let leaf = world.server.messages.vis.point_in_leaf(view);
            let cluster = leaf.and_then(|leaf| leaf.checked_sub(1));
            cluster.is_some_and(|cluster| {
                let byte = sees.get(cluster.wrapping_shr(BYTE_BITS));
                byte.is_some_and(|byte| byte & 1_u8.wrapping_shl(bit_of(cluster)) != 0)
            })
        });
        self.give_entity(if is_there && is_near && is_seen {
            client
        } else {
            0
        })
    }

    /// `PF_dropclient` (FTEBI-33.4).
    fn dropclient(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let world = self.world();
        let Some(id) = world.client_of(n) else {
            return Ok(());
        };
        let slot = world.server.clients.get(id);
        let is_here = slot.is_some_and(|slot| slot.kind == SlotKind::Local && slot.is_active());
        let engine = self.server.builtins.engine_mut();
        if is_here {
            // A full command buffer drops the text, as FTEQW's does.
            let _kept = engine.append_command(b"disconnect\n");
        } else {
            engine.drops.insert(id.slot());
        }
        Ok(())
    }

    /// `PF_spawnclient` (FTEBI-33.5).
    fn spawnclient(&mut self) -> Result<(), RunError> {
        let mut world = self.world();
        let free = world.server.clients.max().ids().find(|id| {
            let slot = world.server.clients.get(*id);
            slot.is_some_and(|slot| !slot.is_in_use() && slot.name.is_empty())
        });
        let Some(id) = free else {
            return self.give_entity(0);
        };
        world.bring_in_bot(id);
        self.give_entity(id.edict())
    }

    /// `PF_clienttype` (FTEBI-33.6).
    fn clienttype(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let id = self.world().client_of(n);
        let slot = id.and_then(|id| self.server.clients.get(id));
        let kind = match slot {
            None => NOT_A_CLIENT,
            Some(slot) if !slot.is_active() => DISCONNECTED,
            Some(slot) => match slot.kind {
                SlotKind::Bot => BOT,
                // The host's own bots play as people do, and a program that drives its bots
                // itself must not drive them.
                SlotKind::Local | SlotKind::HostBot => REAL,
            },
        };
        self.read(|call| call.call().return_float(kind))
    }

    /// `PF_setspawnparms` (FTEBI-33.7).
    fn setspawnparms(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        let id = world.client_of(n);
        let Some(parms) = id
            .and_then(|id| world.server.clients.get(id))
            .map(|slot| slot.spawn_parms)
        else {
            return self.refuse("Entity is not a client");
        };
        for (part, parm) in (1..).zip(parms) {
            world.set_named_global(&format!("parm{part}"), [parm]);
        }
        Ok(())
    }

    /// `PF_changelevel` (FTEBI-33.8).
    fn changelevel(&mut self) -> Result<(), RunError> {
        let engine = self.server.builtins.engine_mut();
        if core::mem::replace(&mut engine.changelevel_issued, true) {
            return Ok(());
        }
        let map = self.text(0)?;
        let world = self.world();
        let has_spot = match world.game() {
            Game::Quake | Game::QuakeWorld => self.call().argc() == 2,
            Game::Hexen2 => true,
        };
        let world = self.world();
        let forgets = match world.game() {
            Game::Quake | Game::QuakeWorld => false,
            Game::Hexen2 => {
                float_to_int(world.global("serverflags").as_f32()) & FORGETS_LEVELS != 0
            }
        };
        let map = if forgets {
            [b"*".as_slice(), &map].concat()
        } else {
            map
        };
        let word = |text: &[u8]| quoted(text, NAME, Quotes::Written, Escapes::None);
        let mut command = [b"\nchangelevel ".as_slice(), &word(&map)].concat();
        if has_spot {
            command.push(b' ');
            command.extend(word(&self.text(1)?));
        }
        command.push(b'\n');
        // A full command buffer drops the text, as FTEQW's does.
        let _kept = self.server.builtins.engine_mut().append_command(&command);
        Ok(())
    }

    /// `PF_aim` (FTEBI-33.2, FTEBI-33.3).
    #[expect(
        clippy::float_cmp,
        clippy::float_cmp_const,
        reason = "spec FTEBI-33.2: FTEQW compares takedamage and team exactly as floats"
    )]
    fn aim(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        let forward = world.global_vector("v_forward");
        let widest = world.setting_named("sv_aim", NO_AIM);
        let best = if world.allowed_aim(n, widest) >= 1.0 {
            None
        } else {
            let origin = world.vector(n, "origin");
            let mut start = origin;
            start[Axis::Z] += world.vector(n, "view_ofs").z();
            let team = world.float(n, "team");
            let has_teams = world.setting_named("teamplay", 0.0) != 0.0 && team > 0.0;
            let is_target = |world: &ServerCall<'_, '_, '_>, other: usize| {
                world.float(other, "takedamage") == DAMAGE_AIM
                    && !(has_teams && team == world.float(other, "team"))
            };
            let look = |world: &mut ServerCall<'_, '_, '_>, end| {
                let line = (start, POINT, POINT, end);
                Ok::<_, RunError>(world.world_move(line, MoveFlags::NORMAL, n)?.trace.ent)
            };
            let straight = look(&mut world, start.scaled_add(AIM, forward))?;
            if straight.is_some_and(|hit| is_target(&world, hit)) {
                None
            } else {
                let mut nearest = widest;
                let mut best = None;
                for other in 1..world.vm.machine_view().edicts().num_edicts() {
                    if other == n || !is_target(&world, other) {
                        continue;
                    }
                    let size = world.size_of(other);
                    let middle = (size.mins() + size.maxs()) * HALF;
                    let end = world.vector(other, "origin") + middle;
                    let turned = (end - start).normalize().0.dot(forward);
                    if turned >= nearest && look(&mut world, end)? == Some(other) {
                        nearest = turned;
                        best = Some(world.vector(other, "origin") - origin);
                    }
                }
                best
            }
        };
        let way = best.map_or(forward, |to| {
            let mut way = forward * to.dot(forward);
            way[Axis::Z] = to.z();
            way.normalize().0
        });
        self.read(|call| call.call().return_vector(way.get()))
    }
}

impl Role {
    /// What the console says of a client that has left (FTEBI-33.4).
    pub(crate) fn removed(self, name: &[u8]) -> Vec<u8> {
        let what = match self {
            Self::Player => b"Client \"".as_slice(),
            Self::Spectator => b"Spectator \"",
        };
        [what, name, b"\" removed\n"].concat()
    }
}

/// The bit of its byte that a cluster is.
fn bit_of(cluster: usize) -> u32 {
    u32::try_from(cluster & BIT).unwrap_or(0)
}

impl ServerCall<'_, '_, '_> {
    /// `PF_newcheckclient`: the next client that may be seen, or the last one again when there is no
    /// other.
    fn watch_next(&mut self, now: f64) {
        let slots = self.server.clients.max().get();
        let last = self.server.fteqw.watched.client.clamp(1, slots);
        let after = last.saturating_add(1)..=slots;
        let is_target = |n: &usize| {
            !self.is_free(*n)
                && self.float(*n, "health") > 0.0
                && self.flags(*n) & BUILTIN_FL_NOTARGET == 0
        };
        let client = after.chain(1..last).find(is_target).unwrap_or(last);
        let eye = self.vector(client, "origin") + self.vector(client, "view_ofs");
        let vis = &self.server.messages.vis;
        let sees = if self.is_on("sv_nopvs") {
            None
        } else {
            vis.point_in_leaf(eye).and_then(|leaf| vis.leaf_row(leaf))
        };
        self.server.fteqw.watched = Watched {
            client,
            chosen_at: now,
            eye,
            sees,
        };
    }

    /// `autoaimdot`, which is a whole number: how far entity `n` may turn to aim (FTEBI-33.2).
    fn allowed_aim(&self, n: usize, widest: f32) -> f32 {
        // The last slot has none of its own.
        let id = self
            .client_of(n)
            .filter(|_| n < self.server.clients.max().get());
        let Some(id) = id else {
            return widest;
        };
        let wants = |key: &[u8]| self.userinfo(id.info_slot()).value_for_key(key);
        if atoi(&wants(b"noaim")) > 0 {
            return NO_AIM;
        }
        let own = wants(b"aim");
        if own.is_empty() {
            return int_to_float(float_to_int(widest));
        }
        let own = float_to_int(c_atof(&own));
        // The cosine of an angle of 2 degrees or more, cut to a whole number.
        if own > 1 {
            let turn = f64::from(own).to_radians().cos();
            return int_to_float(double_to_int(turn));
        }
        int_to_float(own)
    }

    /// A client of the program's own, which is in the game at once: no function of the program's is
    /// told of it.
    fn bring_in_bot(&mut self, id: ClientId) {
        let realtime = self.server.quakeworld.realtime;
        let game = self.game();
        let quakeworld = &mut self.server.quakeworld;
        quakeworld.userid = quakeworld.userid.wrapping_add(1);
        let userid = quakeworld.userid;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return;
        };
        let flags = QuakeFlags {
            active: true,
            spawned: true,
        };
        let lifecycle = match game {
            Game::Quake => Lifecycle::Quake(flags),
            Game::Hexen2 => Lifecycle::Hexen2(Box::new(Hexen2Client {
                flags,
                ..Default::default()
            })),
            Game::QuakeWorld => {
                let mut connection = Connection::connect(NetAdr::default(), 0, realtime);
                connection.begin();
                Lifecycle::QuakeWorld(Box::new(QuakeWorldClient {
                    connection,
                    userid,
                    connection_started: realtime,
                    ..QuakeWorldClient::default()
                }))
            }
        };
        *slot = ClientSlot::default();
        slot.kind = SlotKind::Bot;
        *slot.lifecycle_mut() = lifecycle;
        let engine = self.server.builtins.engine_mut();
        engine.drops.remove(&id.slot());
        if let Some(active) = engine.clients_active.get_mut(id.slot()) {
            *active = true;
        }
        self.set_up_client_fteqw(id, 0);
    }
}
