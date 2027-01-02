// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_CanFree

//! What FTE does to an entity before the entity is freed (FTEBI-15.9).

use qc_edict::EdictNumber;
use qc_edict::system::SysField;
use qc_progs::{Game, Progs};
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::Machine;

use crate::engine_state::EngineState;

/// What the engine puts in `nextthink` of an entity it frees.
const FREED_NEXTTHINK: f32 = -1.0;

impl EngineState {
    /// `ED_CanFree`: whether `entity` may be freed. One that may be is ready for it, but the caller
    /// takes it out of the map.
    pub fn can_free(
        &mut self,
        machine: &mut Machine,
        progs: &Progs<'_>,
        entity: EdictNumber,
    ) -> bool {
        if entity == EdictNumber::WORLD {
            self.print_for_developer("cannot free world entity\n");
            return false;
        }
        if entity.index() <= machine.edicts().client_slots() {
            self.print("cannot free player entities\n");
            return false;
        }
        let mut fields = vec![
            SysField::Model,
            SysField::Takedamage,
            SysField::Modelindex,
            SysField::Colormap,
            SysField::Skin,
            SysField::Frame,
            SysField::Solid,
        ];
        match machine.edicts().layout().game() {
            Game::QuakeWorld => {
                fields.push(SysField::Classname);
                if self.cvars.value("pr_imitatemvdsv").unwrap_or(0.0) != 0.0 {
                    fields.extend([SysField::Health, SysField::Impulse]);
                }
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let defs = machine.edicts().layout().system_defs();
        let vectors = [SysField::Origin, SysField::Angles];
        let parts = vectors.into_iter().filter_map(|field| {
            let first = defs.field_slot(field)?;
            Some(first..first.saturating_add(PROGS_VECTOR_SLOTS))
        });
        let extras = ["pvsflags", "SendEntity"].into_iter().filter_map(|name| {
            let def = machine.find_field(progs, name.as_bytes())?;
            usize::try_from(def.ofs).ok()
        });
        let cleared: Vec<usize> = fields
            .into_iter()
            .filter_map(|field| defs.field_slot(field))
            .chain(parts.flatten())
            .chain(extras)
            .collect();
        let think = defs.field_slot(SysField::Nextthink);
        let edicts = machine.edicts_mut();
        for slot in cleared {
            // A slot past the entity's fields is not written.
            let _written = edicts.set_field(entity, slot, Slot::ZERO);
        }
        if let Some(slot) = think {
            let _written = edicts.set_field(entity, slot, Slot::from_f32(FREED_NEXTTHINK));
        }
        self.fte.versions.next(entity);
        true
    }
}
