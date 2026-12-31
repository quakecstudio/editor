// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's builtins for players: what each one sends about itself, and dropping one.

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_types::Slot;
use qc_vm::Context;

use super::BaseBuiltins;
use crate::dispatch::engine_vars::{
    read_system_global, read_system_global_entity, write_field_float, write_field_int,
    write_system_global,
};
use crate::dispatch::parms::{
    PARM0, PARM1, PARM2, cstr, invalid_entity, read_parm_edictnum, write_return_float,
    write_return_string,
};
use crate::engine_state::PlayedProtocol;
use crate::error::BuiltinError;
use crate::userinfo::{ClientCommand, ClientSlot};

/// The cvars vkQuake registers with `CVAR_SERVERINFO` (`Quake/host.c`), which `forceinfokey`
/// on the world sets (BUILTIN-18.29).
const VKQUAKE_SERVERINFO_CVARS: [&str; 4] = ["fraglimit", "timelimit", "teamplay", "noexit"];

/// `clienttype`'s value for an edict that is no client slot (BUILTIN-18.20).
const CLIENTTYPE_NONE: f32 = 3.0;

impl BaseBuiltins {
    /// `infokey(e, key)`, vkQuake's `PF_infokey_s` (BUILTIN-18.30): the world's `*version`, an
    /// active client's fixed keys, and 0 for any other.
    pub(super) fn b_infokey(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let ent = read_parm_edictnum(context, PARM0)?.index();
        let key = self.engine.read_parm_string(context, PARM1)?;
        let active = ent
            .checked_sub(1)
            .is_some_and(|slot| self.engine.clients_active.get(slot) == Some(&true));
        let client = self
            .engine
            .clients
            .get(ClientSlot::new(ent.saturating_sub(1)));
        let colors = client.colors();
        let text: Option<Vec<u8>> = if ent == 0 {
            (cstr(&key) == b"*version").then(|| b"vkQuake 1.37.1".to_vec())
        } else if active {
            match cstr(&key) {
                b"ip" => Some(b"LOCAL".to_vec()),
                b"ping" => Some(format!("{:.6}", client.ping()).into_bytes()),
                b"protocol" => Some(
                    self.engine
                        .played
                        .as_ref()
                        .map_or(PlayedProtocol::Rmq, |server| server.protocol)
                        .name()
                        .into(),
                ),
                b"name" => Some(client.name().to_vec()),
                b"topcolor" => Some(format!("{}", colors >> 4).into_bytes()),
                b"bottomcolor" => Some(format!("{}", colors & 15).into_bytes()),
                b"team" => Some(format!("t{}", (colors & 15).saturating_add(1)).into_bytes()),
                b"*VIP" | b"*spectator" => Some(Vec::new()),
                b"csqcactive" => Some(b"0".to_vec()),
                _ => None,
            }
        } else {
            None
        };
        let value = match text {
            Some(text) => self.engine.strings.make(text),
            None => 0,
        };
        write_return_string(context, value)
    }

    /// `clienttype(e)`, vkQuake's `PF_clienttype` (BUILTIN-18.20): 3 for no client slot, 1 for
    /// an active client, taken as a real one, 0 for an empty slot.
    pub(super) fn b_clienttype(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?.index();
        let value = match number.checked_sub(1) {
            Some(slot) if slot < self.engine.clients_active.len() => {
                if self.engine.clients_active.get(slot) == Some(&true) {
                    1.0
                } else {
                    0.0
                }
            }
            Some(_) | None => CLIENTTYPE_NONE,
        };
        write_return_float(context, value)
    }

    /// `forceinfokey(player, key, value)`, vkQuake's `PF_sv_forceinfokey` and `SV_UpdateInfo`
    /// (BUILTIN-18.29): the player through `G_EDICTNUM`, then the two strings; on the world a
    /// serverinfo cvar is set as `cvar_set` sets it.
    pub(super) fn b_forceinfokey(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        let key = self.engine.read_parm_string(context, PARM1)?;
        let value = self.engine.read_parm_string(context, PARM2)?;
        let key = cstr(&key);
        let value = cstr(&value);
        let maxclients = self.engine.clients_active.len();
        match edict.index() {
            0 => {
                let name = String::from_utf8_lossy(key);
                if VKQUAKE_SERVERINFO_CVARS.contains(&name.as_ref()) {
                    let _existed = self
                        .engine
                        .cvars
                        .set(&name, &String::from_utf8_lossy(value));
                }
                Ok(())
            }
            number if number <= maxclients => self.update_info(context, edict, key, value),
            _ => Ok(()),
        }
    }

    /// `SV_UpdateInfo` of player `edict`'s userinfo (BUILTIN-18.27): a changed value is set and
    /// decoded, its `team` and, for a new name, its `netname` written to the edict.
    fn update_info(
        &mut self,
        context: &mut Context<'_, '_>,
        edict: EdictNumber,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), BuiltinError> {
        let slot = edict.index().saturating_sub(1);
        let Some(decoded) = self
            .engine
            .clients
            .get_mut(ClientSlot::new(slot))
            .update(key, value)
        else {
            return Ok(());
        };
        write_field_float(context, edict, SysField::Team, decoded.team)?;
        if let Some(name) = decoded.netname {
            let netname = self.engine.strings.make(name);
            write_field_int(context, edict, SysField::Netname, netname)?;
        }
        Ok(())
    }

    /// `dropclient(e)`, vkQuake's `PF_dropclient` and `SV_DropClient (false)` (BUILTIN-18.43):
    /// for an active client, `ClientDisconnect` runs with `self` the client, `self` is put back,
    /// and the slot is no longer active, its name emptied.
    pub(super) fn b_dropclient(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        if !self.engine.client_active(edict.index()) {
            return Ok(());
        }
        let saved = read_system_global_entity(context, SysGlobal::SelfEntity)?;
        let client = context
            .machine()
            .edicts()
            .edict_num(i32::try_from(edict.index()).unwrap_or(0))
            .map_err(|_| invalid_entity())?;
        write_system_global(context, SysGlobal::SelfEntity, Slot::from(client))?;
        let disconnect = read_system_global(context, SysGlobal::Clientdisconnect)?.as_i32();
        context
            .execute_program(self, disconnect)
            .map_err(BuiltinError::Nested)?;
        write_system_global(context, SysGlobal::SelfEntity, Slot::from_i32(saved))?;
        let slot = edict.index().saturating_sub(1);
        if let Some(active) = self.engine.clients_active.get_mut(slot) {
            *active = false;
        }
        self.engine
            .clients
            .get_mut(ClientSlot::new(slot))
            .clear_name();
        Ok(())
    }

    /// `clientcommand(e, s)`, vkQuake's `PF_clientcommand` (BUILTIN-18.28): `e` through
    /// `G_EDICT` and `NUM_FOR_EDICT`, then `s` run as an active client's command by
    /// `Cmd_ExecuteString (s, src_client)`; nothing for an edict that is no active client.
    pub(super) fn b_clientcommand(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let edict = read_parm_edictnum(context, PARM0)?;
        let text = self.engine.read_parm_string(context, PARM1)?;
        if !self.engine.client_active(edict.index()) {
            return Ok(());
        }
        match ClientCommand::parse(cstr(&text)) {
            ClientCommand::Setinfo { key, value } => self.update_info(context, edict, &key, &value),
            ClientCommand::Nothing => Ok(()),
        }
    }
}
