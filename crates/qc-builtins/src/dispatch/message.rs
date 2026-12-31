// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteCoord, PF_WriteAngle, PF_WriteString, PF_WriteEntity

//! Writing a network message a piece at a time.

use qc_edict::system::SysGlobal;
use qc_progs::Game;
use qc_vm::Context;

use super::BaseBuiltins;
use super::engine_vars::read_system_global_entity;
use super::parms::{PARM0, PARM1, entity_num_for, read_parm, read_parm_int, read_parm_raw};
use crate::engine_state::{BuiltinSet, MessageDest, Overflow};
use crate::error::{BuiltinError, FatalError, RuntimeError};

/// The bytes `WriteLong` puts in a message, `MSG_WriteLong`'s 32 bits (BUILTIN-13.2).
pub(super) const LONG_BYTES: usize = 4;

impl BaseBuiltins {
    /// Resolves the `Write*` destination `to` (BUILTIN-13.1): a bad destination or a non-client
    /// `MSG_ONE` is a runtime error.
    pub(super) fn write_dest(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<MessageDest, BuiltinError> {
        let to = read_parm_int(context, PARM0)?;
        match to {
            0 => Ok(MessageDest::Broadcast),
            1 => {
                let value = read_system_global_entity(context, SysGlobal::MsgEntity)?;
                let number = entity_num_for(context, value)?;
                if !context.machine().edicts().is_client(number) {
                    return Err(BuiltinError::from(RuntimeError::WriteDestNotClient));
                }
                Ok(MessageDest::One)
            }
            2 => Ok(MessageDest::All),
            3 => Ok(MessageDest::Init),
            4 | 5 => match BuiltinSet::from(self.engine.profile) {
                BuiltinSet::VkQuake => Ok(MessageDest::Multicast),
                BuiltinSet::Id | BuiltinSet::QuakeWorld | BuiltinSet::Hexen2 => {
                    Err(BuiltinError::from(RuntimeError::WriteDestBad))
                }
            },
            _ => Err(BuiltinError::from(RuntimeError::WriteDestBad)),
        }
    }

    /// Appends `len` bytes of a message to the destination, failing on overflow: by
    /// QuakeWorld's buffers under its progs (QW-3.10), Hexen II's under its (H2-4.12), else by
    /// the profile's (BUILTIN-13.3).
    pub(super) fn write_bytes(
        &mut self,
        context: &Context<'_, '_>,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), BuiltinError> {
        let appended = match context.machine_view().edicts().layout().game() {
            Game::QuakeWorld => {
                return self
                    .engine
                    .append_quake_world_message(dest, len)
                    .map_err(|overflow| BuiltinError::from(overflow.fatal(len)));
            }
            Game::Quake | Game::Hexen2 => self.engine.append_message(dest, len),
        };
        appended.map_err(|Overflow| BuiltinError::from(FatalError::MessageOverflow))
    }

    /// `WriteByte`, `WriteChar`, `WriteShort`, `WriteLong`, `WriteCoord` and `WriteAngle`
    /// (BUILTIN-13.1, BUILTIN-13.2): the destination, then the value, then `len` bytes.
    pub(super) fn b_write(
        &mut self,
        context: &mut Context<'_, '_>,
        len: usize,
    ) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let _value = read_parm(context, 1)?;
        self.write_bytes(context, dest, len)
    }

    /// `WriteString(to, s)` (BUILTIN-13.2, BUILTIN-2.10): the destination is read before the
    /// string, so a bad destination and a bad string give the destination's error.
    pub(super) fn b_write_string(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let text = self.engine.read_parm_string(context, PARM1)?;
        // RRE-1.9: `MSG_WriteString (WriteDest(), LOC_GetString (G_STRING (OFS_PARM1)))`.
        let text = if self.engine.localization.is_empty() {
            text
        } else {
            self.engine.localization.loc_get_string(&text).to_vec()
        };
        self.write_bytes(context, dest, text.len().saturating_add(1))
    }

    /// `WriteEntity(to, e)` (BUILTIN-13.2, BUILTIN-2.10): the destination first, then `e`
    /// through `NUM_FOR_EDICT`.
    pub(super) fn b_write_entity(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let dest = self.write_dest(context)?;
        let value = read_parm_raw(context, PARM1)?;
        let _number = entity_num_for(context, value)?;
        self.write_bytes(context, dest, 2)
    }
}
