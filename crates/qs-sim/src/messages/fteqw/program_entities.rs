// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ents.c, SV_AddCSQCUpdate, SV_EmitCSQCUpdate, SV_ProcessSendFlags, SV_CleanupEnts
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_EnableClientsCSQC, SV_DisableClientsCSQC
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_setsendneeded

//! The entities that the server's program tells a client's own program of (FTENET-4).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use crate::builtins::{PARM0, PARM1, PARM2};
use crate::clients::ClientId;
use crate::protocol::fteqw::changes::Gone;
use crate::protocol::fteqw::{SVC_PROGRAM_ENTITIES, SVC_PROGRAM_ENTITIES_SIZED};
use crate::server::ServerCall;

/// `SENDFLAGS_PRESENT`: the client's program has the entity.
const PRESENT: u64 = 1;
/// `SENDFLAGS_SHIFT`: where the program's own flags begin.
const OWN_AT: u32 = 2;
/// `SENDFLAGS_USABLE`: all the flags that a program may give.
const ALL: u64 = u64::MAX << OWN_AT;
/// What `SendFlags` is when it has them all.
const ALL_FLAGS: f32 = -1.0;
/// How many flags one float holds.
const FLOAT_BITS: u32 = 24;
const FLOAT_FLAGS: u32 = 0xff_ffff;

/// Whether a client has a program that wants to be told of entities, `csqcactive`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Listening {
    #[default]
    No,
    Yes,
}

/// What a client's own program has been told of.
#[derive(Clone, Debug, Default)]
pub(super) struct ProgramEntities {
    listening: Listening,
    /// `pendingcsqcbits`: what of each entity the program has still to be told.
    flags: BTreeMap<usize, u64>,
}

impl ProgramEntities {
    pub(super) const fn is_listening(&self) -> bool {
        matches!(self.listening, Listening::Yes)
    }

    /// `SV_EnableClientsCSQC`: the program has started, and has to be told all again.
    pub(super) fn listen(&mut self) {
        self.listening = Listening::Yes;
        for flags in self.flags.values_mut() {
            if *flags & PRESENT != 0 {
                *flags |= ALL;
            }
        }
    }

    pub(super) const fn ignore(&mut self) {
        self.listening = Listening::No;
    }

    fn need(&mut self, n: usize, flags: u64) {
        *self.flags.entry(n).or_default() |= flags;
    }

    fn has(&self, n: usize) -> bool {
        self.flags.get(&n).is_some_and(|flags| flags & PRESENT != 0)
    }
}

/// The flags that a vector of the program's holds, 24 in each part.
fn flags_of(parts: [f32; 3]) -> u64 {
    parts.into_iter().rev().fold(0, |all: u64, part| {
        let part = float_to_int(part).cast_unsigned() & FLOAT_FLAGS;
        all.wrapping_shl(FLOAT_BITS) | u64::from(part)
    })
}

/// The same the other way.
fn flag_parts(flags: u64) -> Vec3 {
    let mut left = flags;
    Vec3::from([(), (), ()].map(|()| {
        let [a, b, c, ..] = left.to_le_bytes();
        left = left.wrapping_shr(FLOAT_BITS);
        int_to_float(i32::from_le_bytes([a, b, c, 0]))
    }))
}

impl ServerCall<'_, '_, '_> {
    /// `SV_EnableClientsCSQC` and `SV_DisableClientsCSQC`, when `command` is the one that client
    /// `id` says with that its program runs, or that it does not (FTENET-4.1).
    pub(crate) fn note_client_program(&mut self, id: ClientId, command: &[u8]) {
        if command.eq_ignore_ascii_case(b"enablecsqc") {
            self.viewing(id).program.listen();
        } else if command.eq_ignore_ascii_case(b"disablecsqc") {
            self.viewing(id).program.ignore();
        }
    }

    /// `SV_ProcessSendFlags` and `SV_CleanupEnts`: what the program says of its entities in
    /// `SendFlags` is for the clients that listen (FTENET-4.2).
    pub(crate) fn take_send_flags(&mut self) {
        let views = &self.server.fte.views;
        let listeners: Vec<ClientId> = views
            .iter()
            .filter(|(_, view)| view.program.is_listening())
            .map(|(id, _)| *id)
            .collect();
        if listeners.is_empty() {
            return;
        }
        for n in 1..self.vm.machine_view().edicts().num_edicts() {
            let flags = if self.is_free(n) {
                0.0
            } else {
                self.progs_float(n, "SendFlags")
            };
            if flags == 0.0 {
                continue;
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec FTENET-4.2: `(qint64_t)ent->xv->SendFlags`"
            )]
            let whole = flags as i64;
            for id in &listeners {
                let shown = whole.cast_unsigned().wrapping_shl(OWN_AT);
                self.viewing(*id).program.need(n, shown);
            }
            self.server.fte.flagged = self.server.fte.flagged.max(n);
        }
    }

    /// The end of the messages of a frame: the flags are taken, and an entity whose `Version` the
    /// program has changed is told whole in the next (FTENET-4.2).
    pub(crate) fn clear_send_flags(&mut self) {
        let flagged = core::mem::take(&mut self.server.fte.flagged);
        if flagged >= self.vm.machine_view().edicts().num_edicts() {
            return;
        }
        for n in 1..=flagged {
            self.set_progs_field(n, "SendFlags", Slot::ZERO);
            let entity = EdictNumber::new(n);
            let version = float_to_int(self.progs_float(n, "Version"));
            let versions = &mut self.server.builtins.engine_mut().fte.versions;
            if self
                .vm
                .machine_view()
                .find_field(self.vm.progs(), b"Version")
                .is_some()
                && version != versions.of(entity)
            {
                versions.set(entity, version);
                self.set_progs_field(n, "SendFlags", Slot::from_f32(ALL_FLAGS));
            }
        }
    }

    /// `SV_EmitCSQCUpdate`: tells the program of client `id` of the entities `seen` (FTENET-4.3).
    pub(super) fn program_entities_message(
        &mut self,
        id: ClientId,
        seen: &[usize],
    ) -> Result<Vec<u8>, RunError> {
        if !self.viewing(id).program.is_listening() {
            return Ok(Vec::new());
        }
        let is_sized = self.is_on("sv_csqcdebug");
        let mut parts = self.part_of_message();
        let count = self.vm.machine_view().edicts().num_edicts();
        let mut left = seen.iter().copied().peekable();
        for n in 0..count {
            if left.next_if_eq(&n).is_none() {
                if self.viewing(id).program.has(n) && !self.is_kept(n) {
                    self.viewing(id).program.flags.remove(&n);
                    parts.write_delta_entity(EdictNumber::new(n), Gone::Yes);
                }
                continue;
            }
            let flags = self.viewing(id).program.flags.get(&n).copied();
            let flags = match flags.unwrap_or(0) {
                PRESENT => continue,
                flags if flags & PRESENT == 0 => ALL,
                flags => flags,
            };
            self.viewing(id).program.flags.remove(&n);
            let told = self.send_entity(n, id, flags)?;
            match told {
                Some(bytes) => {
                    parts.write_delta_entity(EdictNumber::new(n), Gone::No);
                    if is_sized {
                        if bytes.is_empty() {
                            let class = self.string_text(self.entity_raw(n, "classname"));
                            let text = [b"Warning: empty csqc packet on ", &*class, b"\n"];
                            self.con_printf(&text.concat())?;
                        }
                        parts.write_short(i32::try_from(bytes.len()).unwrap_or(0));
                    }
                    parts.write_bytes(&bytes);
                    self.viewing(id).program.need(n, PRESENT);
                }
                None if flags & PRESENT != 0 && !self.is_kept(n) => {
                    parts.write_delta_entity(EdictNumber::new(n), Gone::Yes);
                }
                None => {}
            }
        }
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        let parts = parts.take();
        Ok(self.message_of(|message| {
            message.write_byte(i32::from(if is_sized {
                SVC_PROGRAM_ENTITIES_SIZED
            } else {
                SVC_PROGRAM_ENTITIES
            }));
            message.write_bytes(&parts);
            message.write_short(0);
        }))
    }

    /// Runs `SendEntity` of entity `n` for client `id`: what it wrote, unless it says that the
    /// client is not to have the entity (FTENET-4.4).
    fn send_entity(
        &mut self,
        n: usize,
        id: ClientId,
        flags: u64,
    ) -> Result<Option<Vec<u8>>, RunError> {
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        let viewer = Slot::from_i32(self.value_of(id.edict()));
        self.vm.set_parm(PARM0, viewer);
        self.vm
            .set_parm_vector(PARM1, flag_parts(flags.wrapping_shr(OWN_AT)));
        let function = self.progs_raw(n, "SendEntity");
        self.server.fte.program_message = Some(Vec::new());
        let ran = self.run(function);
        let bytes = self.server.fte.program_message.take().unwrap_or_default();
        ran?;
        Ok((self.returned().to_bits() != 0).then_some(bytes))
    }

    /// `setsendneeded` (FTENET-4.5).
    pub(super) fn set_send_needed(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let flags = flags_of(self.vm.parm_vector(PARM1)).wrapping_shl(OWN_AT);
        let to = if self.parm_given(2).is_some() {
            self.vm.parm_edict(PARM2)?
        } else {
            0
        };
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            if to == 0 || id.edict() == to {
                self.viewing(id).program.need(n, flags);
            }
        }
        Ok(())
    }
}
