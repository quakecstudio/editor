// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnParmsToQC, SV_SpawnParmsToClient, SV_SaveSpawnparmsClient, SV_GetNewSpawnParms

//! What a client carries from one level to the next: the program's `parm` globals, 16 of them in
//! id's servers (PHYS-10.4), 64 and a text in FTE's (FTEBI-50).

use qc_builtins::EngineProfile;
use qc_types::Slot;
use qc_vm::RunError;

use crate::clients::ClientId;
use crate::server::ServerCall;

/// `NUM_SPAWN_PARMS` (`WinQuake/server.h`): `parm1` to `parm16`.
pub(crate) const NUM_SPAWN_PARMS: usize = 16;
/// `NUM_SPAWN_PARMS` of FTE's `progdefs.h`.
const FTE_SPAWN_PARMS: usize = 64;

/// A client's `spawn_parms`, with what FTE's server keeps beside them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ClientParms {
    /// `parm1` and on. One past the end is 0.
    values: Vec<Slot>,
    /// `spawn_parmstring`: the text of the global `parm_string`.
    text: Option<Vec<u8>>,
    /// `spawninfo`: the player that the client left the last level with.
    pub(crate) player: Option<LeftPlayer>,
}

/// A player's entity as it left a level (FTEBI-50.4).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LeftPlayer {
    /// The entity's fields, as `generateentitydata` writes them.
    pub(crate) text: Vec<u8>,
    /// `spawninfotime`: the level's time then.
    pub(crate) time: f32,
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
    /// The parms that the program's globals hold.
    pub(crate) fn parms_of_program(&mut self) -> ClientParms {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => ClientParms {
                values: (0..NUM_SPAWN_PARMS)
                    .map(|n| self.global(&parm_name(n)))
                    .collect(),
                ..ClientParms::default()
            },
            EngineProfile::Fteqw => ClientParms {
                values: (0..FTE_SPAWN_PARMS)
                    .map(|n| self.named_global(&parm_name(n)).unwrap_or(Slot::ZERO))
                    .collect(),
                text: self
                    .named_global("parm_string")
                    .map(|text| self.string_text(text.as_i32())),
                player: None,
            },
        }
    }

    /// Puts `parms` in the program's globals.
    pub(crate) fn give_parms(&mut self, parms: &ClientParms) {
        let value = |n: usize| parms.values.get(n).copied().unwrap_or(Slot::ZERO);
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                for n in 0..NUM_SPAWN_PARMS {
                    self.set_global(&parm_name(n), value(n));
                }
            }
            EngineProfile::Fteqw => {
                for n in 0..FTE_SPAWN_PARMS {
                    self.set_named_global(&parm_name(n), [value(n)]);
                }
                let text = parms.text.clone().map_or(0, |text| {
                    self.server.builtins.engine_mut().strings.set_temp(text)
                });
                self.set_named_global("parm_string", [Slot::from_i32(text)]);
            }
        }
    }

    /// The parms that `SetNewParms` gives a client new to the game.
    pub(crate) fn new_parms(&mut self) -> Result<ClientParms, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                let function = self.global("SetNewParms").as_i32();
                self.run(function)?;
            }
            EngineProfile::Fteqw => {
                let function = self.entry_point("SetNewParms");
                if function != 0 {
                    self.run(function)?;
                }
            }
        }
        Ok(self.parms_of_program())
    }

    /// The parms that client `id` leaves the level with, after `SetChangeParms`. The client's slot
    /// keeps them too.
    pub(crate) fn changed_parms(&mut self, id: ClientId) -> Result<ClientParms, RunError> {
        let n = id.edict();
        let parms = match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                let value = self.value_of(n);
                self.set_global("self", Slot::from_i32(value));
                let change = self.global("SetChangeParms").as_i32();
                self.run(change)?;
                self.parms_of_program()
            }
            EngineProfile::Fteqw => {
                let slot = self.server.clients.get(id);
                let came_with = slot.map(|slot| slot.spawn_parms.clone());
                self.give_parms(&came_with.unwrap_or_default());
                self.run_named("SetChangeParms", n)?;
                let parms = self.parms_of_program();
                ClientParms {
                    player: self.leaving_player(id),
                    ..parms
                }
            }
        };
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.spawn_parms = parms.clone();
        }
        Ok(parms)
    }
}
