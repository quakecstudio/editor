// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_Spawn_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SaveSpawnparms, SV_ConnectClient
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnParmsToQC, SV_SpawnParmsToClient, SV_SaveSpawnparmsClient, SV_GetNewSpawnParms

//! What a client carries from one level to the next: the program's `parm` globals, 16 of them in
//! id's servers (PHYS-10.4), 64 and a text in FTE's (FTEBI-50).

use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use super::{ClientId, SlotKind};
use crate::server::ServerCall;

/// `NUM_SPAWN_PARMS` (`WinQuake/server.h`): `parm1` to `parm16`.
pub(crate) const NUM_SPAWN_PARMS: usize = 16;
/// `NUM_SPAWN_PARMS` of FTE's `progdefs.h`.
const FTE_SPAWN_PARMS: usize = 64;
/// The global whose text FTE's clients carry too.
const PARM_STRING: &str = "parm_string";
/// The function of a program that keeps its players itself (FTEBI-50.4).
pub(super) const REENTER: &[u8] = b"ClientReEnter";
/// `sizeof(buffer)` of `SV_SaveSpawnparmsClient`: the longest text of a player.
const PLAYER_TEXT: usize = 65536 * 4;

/// A client's `spawn_parms`, with what FTE's server keeps beside them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ClientParms {
    /// `parm1` and on. One past the end is 0.
    values: Vec<Slot>,
    /// `spawn_parmstring`: the text of the global `parm_string`.
    text: Vec<u8>,
    /// What stays of the client itself under FTE, which keeps its clients over a change of level.
    pub(crate) stayed: Option<Stayed>,
    /// `spawninfo`: the player that the client left the last level with.
    pub(crate) player: Option<LeftPlayer>,
}

/// A client of FTE's that goes on to the next level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stayed {
    /// `userid`, its number.
    pub(super) userid: i32,
    pub(crate) kind: SlotKind,
}

/// A player's entity as it left a level (FTEBI-50.4).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LeftPlayer {
    /// The entity's fields, as `generateentitydata` writes them.
    pub(super) text: Vec<u8>,
    /// `spawninfotime`: the level's time then.
    pub(super) time: f32,
}

impl From<[f32; NUM_SPAWN_PARMS]> for ClientParms {
    /// The parms of a saved game.
    fn from(parms: [f32; NUM_SPAWN_PARMS]) -> Self {
        Self {
            values: parms.map(Slot::from_f32).to_vec(),
            ..Self::default()
        }
    }
}

impl ClientParms {
    /// `parm1` to `parm16` as floats, which is all that id's saved games have.
    pub(crate) fn floats(&self) -> [f32; NUM_SPAWN_PARMS] {
        core::array::from_fn(|n| self.values.get(n).map_or(0.0, |slot| slot.as_f32()))
    }
}

/// The name of the global of parm `n`, which counts from 0.
fn parm_name(n: usize) -> String {
    format!("parm{}", n.saturating_add(1))
}

impl ServerCall<'_, '_, '_> {
    /// Whether FTE's server runs the program.
    pub(crate) fn is_ftes(&self) -> bool {
        self.server.builtins.engine().profile.starts_as_fte()
    }

    /// The parms that the program's globals hold.
    fn parms_of_program(&mut self) -> ClientParms {
        if !self.is_ftes() {
            return ClientParms {
                values: (0..NUM_SPAWN_PARMS)
                    .map(|n| self.global(&parm_name(n)))
                    .collect(),
                ..ClientParms::default()
            };
        }
        let text = self.named_global(PARM_STRING).as_i32();
        ClientParms {
            values: (0..FTE_SPAWN_PARMS)
                .map(|n| self.named_global(&parm_name(n)))
                .collect(),
            text: self.string_text(text),
            ..ClientParms::default()
        }
    }

    /// Puts `parms` in the program's globals: as `spawn` does, and `setspawnparms`.
    pub(crate) fn give_parms(&mut self, parms: &ClientParms) {
        let value = |n: usize| parms.values.get(n).copied().unwrap_or(Slot::ZERO);
        if !self.is_ftes() {
            for n in 0..NUM_SPAWN_PARMS {
                self.set_global(&parm_name(n), value(n));
            }
            return;
        }
        for n in 0..FTE_SPAWN_PARMS {
            self.set_named_global(&parm_name(n), [value(n)]);
        }
        let strings = &mut self.server.builtins.engine_mut().strings;
        let text = if parms.text.is_empty() {
            0
        } else {
            strings.set_temp(parms.text.clone())
        };
        self.set_named_global(PARM_STRING, [Slot::from_i32(text)]);
    }

    /// The parms that `SetNewParms` gives a client new to the game.
    pub(crate) fn new_parms(&mut self) -> Result<ClientParms, RunError> {
        let function = self.global("SetNewParms").as_i32();
        if self.is_ftes() {
            self.run_if_there(function)?;
            return Ok(self.parms_of_program());
        }
        match self.game() {
            // H2-13.3: Hexen II's `SV_ConnectClient` leaves the parms the `memset` cleared.
            Game::Hexen2 => Ok(ClientParms::default()),
            Game::Quake | Game::QuakeWorld => {
                self.run(function)?;
                Ok(self.parms_of_program())
            }
        }
    }

    /// The parms that client `id` leaves the level with, after `SetChangeParms`. Its slot keeps
    /// them too.
    pub(crate) fn changed_parms(&mut self, id: ClientId) -> Result<ClientParms, RunError> {
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(ClientParms::default());
        };
        let came_with = slot.spawn_parms.clone();
        let stayed = slot.stayed();
        let change = self.global("SetChangeParms").as_i32();
        let value = Slot::from_i32(self.value_of(id.edict()));
        let parms = if self.is_ftes() {
            self.give_parms(&came_with);
            self.set_global("self", value);
            self.run_if_there(change)?;
            ClientParms {
                player: self.leaving_player(id),
                stayed: Some(stayed),
                ..self.parms_of_program()
            }
        } else {
            match self.game() {
                // H2-13.3: Hexen II's runs no `SetChangeParms`, so each client keeps its parms.
                Game::Hexen2 => came_with,
                Game::Quake | Game::QuakeWorld => {
                    self.set_global("self", value);
                    self.run(change)?;
                    self.parms_of_program()
                }
            }
        };
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.spawn_parms = parms.clone();
        }
        Ok(parms)
    }

    /// Runs the program's function `function`, when it has it.
    pub(crate) fn run_if_there(&mut self, function: i32) -> Result<(), RunError> {
        if function == 0 {
            return Ok(());
        }
        self.run(function)
    }

    /// `client->spawninfo`: the player that client `id` leaves the level with, for a program that
    /// has `ClientReEnter` (FTEBI-50.4). The hub of a Hexen II game keeps its players itself.
    pub(crate) fn leaving_player(&mut self, id: ClientId) -> Option<LeftPlayer> {
        match self.game() {
            Game::Quake | Game::QuakeWorld => {}
            Game::Hexen2 => return None,
        }
        if self.function_named(REENTER) == 0 {
            return None;
        }
        let time = double_to_float(self.clock());
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        let mut text = engine.entity_text(machine, progs, EdictNumber::new(id.edict()));
        text.truncate(PLAYER_TEXT);
        Some(LeftPlayer { text, time })
    }
}
