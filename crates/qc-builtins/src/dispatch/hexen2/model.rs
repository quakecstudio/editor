// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's models: naming them before the map starts, and giving one to an entity.

use qc_edict::system::SysField;
use qc_vm::Context;
use qc_vm::convert::int_to_float;
use qs_units::{Bounds, Vec3};

use crate::dispatch::BaseBuiltins;
use crate::dispatch::engine_vars::{write_field_float, write_field_int};
use crate::dispatch::parms::{
    PARM0, PARM1, cstr, read_parm_edict, read_parm_raw, write_return_string,
};
use crate::dispatch::placing::set_size;
use crate::engine_state::{Overflow, Precache};
use crate::error::{BuiltinError, Puzzle, RuntimeError};

/// Who may run a Hexen II precache of the second, third or fourth set (H2-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edition {
    /// `precache_sound` and `precache_model`: every copy.
    Any,
    /// `precache_*2` and `precache_*4`: `registered` set.
    Registered,
    /// `precache_*3`: `registered` or `oem` set.
    RegisteredOrOem,
}

impl BaseBuiltins {
    /// `setmodel(e, m)`, `PF_setmodel` (H2-4.9): id's, but a model not precached is `no
    /// precache: m` with no newline.
    pub(super) fn h2_setmodel(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        self.b_setmodel(context).map_err(|error| match error {
            BuiltinError::Runtime(RuntimeError::NoPrecache { name }) => {
                BuiltinError::from(RuntimeError::Hexen2NoPrecache { name })
            }
            other => other,
        })
    }

    /// `setpuzzlemodel(e, name)`, `PF_setpuzzlemodel` (H2-4.27): `models/puzzle/name.mdl` as
    /// `setmodel` sets a model, added to the precache list when it is not there.
    pub(super) fn h2_setpuzzlemodel(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let name = self.engine.read_parm_string(context, PARM1)?;
        let path = puzzle_path(&name);
        if self.engine.precache_index(Precache::Model, &path).is_none() {
            self.engine
                .precache(Precache::Model, &path)
                .map_err(|Overflow| {
                    BuiltinError::from(RuntimeError::Hexen2PuzzleOverflow(Puzzle::Set))
                })?;
            self.engine
                .print(format!("NO PRECACHE FOR PUZZLE PIECE: {path}\n"));
        }
        let index = self
            .engine
            .precache_index(Precache::Model, &path)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0);
        let model = self.engine.strings.make(path.clone().into_bytes());
        write_field_int(context, number, SysField::Model, model)?;
        write_field_float(context, number, SysField::Modelindex, int_to_float(index))?;
        let bounds = self.engine.model_bounds_for(&path);
        set_size(
            context,
            number,
            Bounds::new(Vec3::from(bounds.mins), Vec3::from(bounds.maxs)),
        )?;
        self.link_edict(context, number)
    }

    /// The model a call of `setpuzzlemodel(e, name)` (87) names, `models/puzzle/name.mdl`
    /// (H2-4.27): a host that loads models reads its bounds before the call sizes the entity
    /// (H2-10.5).
    ///
    /// # Errors
    ///
    /// Parameter 1 is not a valid string (BUILTIN-2.5).
    pub fn hexen2_puzzle_model(
        &self,
        context: &mut Context<'_, '_>,
    ) -> Result<String, BuiltinError> {
        let name = self.engine.read_parm_string(context, PARM1)?;
        Ok(puzzle_path(&name))
    }

    /// `precache_puzzle_model(name)`, `PF_precache_puzzle_model` (H2-4.27): loading only,
    /// returns `name`, and adds `models/puzzle/name.mdl` to the model list.
    pub(super) fn h2_precache_puzzle_model(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(RuntimeError::Hexen2PuzzleOutsideSpawn));
        }
        let value = read_parm_raw(context, PARM0)?;
        let text = self.engine.resolve_string(context, value)?;
        write_return_string(context, value)?;
        if Self::bad_precache_string(&text) {
            return Err(BuiltinError::from(RuntimeError::BadString));
        }
        let path = puzzle_path(&text);
        self.engine
            .precache(Precache::Model, &path)
            .map_err(|Overflow| {
                BuiltinError::from(RuntimeError::Hexen2PuzzleOverflow(Puzzle::Precache))
            })
    }

    /// `precache_sound(s)`, `precache_model(s)` and their numbered sets (H2-4.8): nothing for
    /// a set the copy does not have, else id's checks with Hexen II's messages and lists.
    pub(super) fn h2_precache(
        &mut self,
        context: &mut Context<'_, '_>,
        kind: Precache,
        edition: Edition,
    ) -> Result<(), BuiltinError> {
        let set = |name: &str| self.engine.cvars.value(name).is_some_and(|v| v != 0.0);
        let runs = match edition {
            Edition::Any => true,
            Edition::Registered => set("registered"),
            Edition::RegisteredOrOem => set("registered") || set("oem"),
        };
        if !runs {
            return Ok(());
        }
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(
                RuntimeError::Hexen2PrecacheOutsideSpawn(kind),
            ));
        }
        let value = read_parm_raw(context, PARM0)?;
        let text = self.engine.resolve_string(context, value)?;
        write_return_string(context, value)?;
        if Self::bad_precache_string(&text) {
            return Err(BuiltinError::from(RuntimeError::BadString));
        }
        let name = String::from_utf8_lossy(&text).into_owned();
        self.engine.precache(kind, &name).map_err(|Overflow| {
            BuiltinError::from(match kind {
                Precache::Sound => RuntimeError::SoundPrecacheOverflow,
                Precache::Model => RuntimeError::ModelPrecacheOverflow,
            })
        })
    }
}

/// `models/puzzle/<name>.mdl`, the path a puzzle piece's name stands for (H2-4.27).
fn puzzle_path(name: &[u8]) -> String {
    format!("models/puzzle/{}.mdl", String::from_utf8_lossy(cstr(name)))
}
