// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_precache_sound, PF_precache_model, PF_precache_file

//! Naming the sounds, models and files that a map needs before it starts.

use qc_vm::Context;

use super::BaseBuiltins;
use super::parms::{PARM0, read_parm_raw, write_return_string};
use crate::engine_state::{Overflow, Precache};
use crate::error::{BuiltinError, RuntimeError};

impl BaseBuiltins {
    /// Whether the first byte of `text`, read as a signed char, is a space or below (BUILTIN-10.2).
    #[must_use]
    pub fn bad_precache_string(text: &[u8]) -> bool {
        match text.first() {
            None => true,
            Some(&byte) => byte >= 0x80 || byte <= b' ',
        }
    }

    /// `precache_sound(s)` and `precache_model(s)` (BUILTIN-10.1 to BUILTIN-10.4):
    /// loading-only, returns `s`, adds it to the list. No model is
    /// loaded here, so none fails to load (DIFF-6.3).
    pub(super) fn b_precache(
        &mut self,
        context: &mut Context<'_, '_>,
        kind: Precache,
    ) -> Result<(), BuiltinError> {
        if !matches!(context.server(), qc_vm::ServerState::Loading) {
            return Err(BuiltinError::from(RuntimeError::PrecacheOutsideSpawn));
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

    /// `precache_file(s)` (BUILTIN-10.5): returns `s` and does nothing else, at any time.
    pub(super) fn b_precache_file(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: precache_file reads no string, so a bad value returns without an error.
        let value = read_parm_raw(context, PARM0)?;
        write_return_string(context, value)
    }
}
