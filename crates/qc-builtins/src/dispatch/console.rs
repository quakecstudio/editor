// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_bprint, PF_sprint, PF_centerprint, PF_dprint, PF_stuffcmd, PF_localcmd, PF_changelevel, PF_cvar, PF_cvar_set

//! Printing, console commands and settings.

use qc_vm::Context;

use super::BaseBuiltins;
use super::parms::{PARM0, PARM1, read_parm_edictnum, write_return_float};
use crate::error::{BuiltinError, RuntimeError};
use crate::math;

impl BaseBuiltins {
    /// `bprint(s)` (BUILTIN-11.1): `svc_print` and the joined text with its NUL to every active
    /// spawned client's reliable message, which `EngineState` does not keep (DIFF-6.5).
    pub(super) fn b_bprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // The joined text is read (and checked) even though the reliable message is not kept.
        let _text = self.engine.var_string(context, 0)?;
        Ok(())
    }

    /// `sprint(client, s)` (BUILTIN-11.2): to one client's reliable message, not kept; a
    /// non-client prints a console message and returns.
    pub(super) fn b_sprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        self.print_to_client(context)
    }

    /// `centerprint(client, s)` (BUILTIN-11.2): as `sprint` with `svc_centerprint`.
    pub(super) fn b_centerprint(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        self.print_to_client(context)
    }

    /// The shared body of `sprint` and `centerprint` (BUILTIN-11.2).
    fn print_to_client(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let client = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(client) {
            // BUILTIN-11.2: a console message, then return; not an error.
            return Ok(());
        }
        // The joined text from PARM1 is read and checked; the reliable message is not kept.
        let _text = self.engine.var_string(context, 1)?;
        Ok(())
    }

    /// `dprint(s)` (BUILTIN-11.3): console only when `developer` is set. This reads and checks
    /// the text; `qs-sim`, which has the console, prints it.
    pub(super) fn b_dprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let _text = self.engine.var_string(context, 0)?;
        Ok(())
    }

    /// `stuffcmd(client, s)` (BUILTIN-11.4): a non-client is the runtime error `Parm 0 not a
    /// client`; otherwise the reliable message gets `svc_stufftext` and `s`, not kept.
    pub(super) fn b_stuffcmd(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let client = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(client) {
            return Err(BuiltinError::from(RuntimeError::ParmNotClient));
        }
        let _text = self.engine.read_parm_string(context, PARM1)?;
        Ok(())
    }

    /// `localcmd(s)` (BUILTIN-11.5): append `s` (no NUL) to the command buffer; an overflow is
    /// a console message and `s` is dropped, no error.
    pub(super) fn b_localcmd(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.read_parm_string(context, PARM0)?;
        // The overflow is silent (BUILTIN-11.5): the text is dropped and the call succeeds.
        self.engine.append_command(&text).or(Ok(()))
    }

    /// `changelevel(s)` (BUILTIN-11.6): once per map; records it and appends `changelevel <s>`
    /// and a newline to the command buffer.
    pub(super) fn b_changelevel(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: once a changelevel was issued it reads no string, so no string check.
        if self.engine.changelevel_issued {
            return Ok(());
        }
        let text = self.engine.read_parm_string(context, PARM0)?;
        self.engine.changelevel_issued = true;
        let mut command = b"changelevel ".to_vec();
        command.extend_from_slice(&text);
        command.push(b'\n');
        // As localcmd, an overflow drops the command silently (BUILTIN-11.5).
        self.engine.append_command(&command).or(Ok(()))
    }

    /// `cvar(s)` (BUILTIN-11.7): the value of setting `s`, or 0 when there is none.
    pub(super) fn b_cvar(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let name_bytes = self.engine.read_parm_string(context, PARM0)?;
        let name = String::from_utf8_lossy(&name_bytes).into_owned();
        let value = self.engine.cvars.text(&name).map_or(0.0, math::q_atof);
        write_return_float(context, value)
    }

    /// `cvar_set(var, val)` (BUILTIN-11.8): set the setting; an unknown name is a console
    /// message and changes nothing.
    pub(super) fn b_cvar_set(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let var_bytes = self.engine.read_parm_string(context, PARM0)?;
        let val_bytes = self.engine.read_parm_string(context, PARM1)?;
        let var = String::from_utf8_lossy(&var_bytes).into_owned();
        let val = String::from_utf8_lossy(&val_bytes).into_owned();
        // An unknown name is a console message, not an error (BUILTIN-11.8); QW-9.4: a
        // serverinfo setting's set looks its key up in a buffer QuakeC may hold and is sent.
        let _existed = self
            .engine
            .cvar_set(&var, &val)
            .map_err(BuiltinError::from)?;
        Ok(())
    }
}
