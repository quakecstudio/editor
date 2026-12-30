// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_CreateThread, PR_RunThreads, PR_ClearThreads

//! The functions of a program that wait to go on (FTEBI-18).

use qc_edict::system::SysGlobal;
use qc_edict::{EdictNumber, EdictStore};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot};
use qc_vm::{Machine, Thread};

use super::state::Versions;
use crate::engine_state::EngineState;

/// A thread that waits: `qcstate_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    /// The time it goes on at.
    pub at: f32,
    /// What `self` was, and `other` becomes too (FTEBI-18.3).
    pub entity: Held,
    /// The functions.
    pub thread: Thread,
}

/// An entity as it was, so that another in its place is not taken for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    number: EdictNumber,
    spawned: i32,
}

/// The threads of a program, the first to go on last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Threads(Vec<Waiting>);

impl Held {
    /// Entity `number` as it is now.
    #[must_use]
    pub fn new(number: EdictNumber, versions: &Versions, edicts: &EdictStore) -> Self {
        Self {
            number,
            spawned: versions.spawned(number, edicts),
        }
    }

    /// The entity, or the world when its number has been given to another.
    fn entity(self, versions: &Versions, edicts: &EdictStore) -> EdictNumber {
        if versions.spawned(self.number, edicts) == self.spawned {
            self.number
        } else {
            EdictNumber::WORLD
        }
    }
}

impl Threads {
    /// `PR_CreateThread`: `waiting` is before the ones that wait already.
    pub fn add(&mut self, waiting: Waiting) {
        self.0.push(waiting);
    }

    /// Takes every thread, for a frame to run the ones whose time it is.
    pub fn take(&mut self) -> impl Iterator<Item = Waiting> + use<> {
        core::mem::take(&mut self.0).into_iter().rev()
    }
}

impl EngineState {
    /// One thread of a frame's: gives its functions, with the program's globals as they must be, when
    /// it is time, and keeps it when it is not (FTEBI-18.3).
    pub fn wake(&mut self, waiting: Waiting, machine: &mut Machine) -> Option<Thread> {
        let defs = machine.edicts().layout().system_defs();
        let [time, self_entity, other] = [SysGlobal::Time, SysGlobal::SelfEntity, SysGlobal::Other]
            .map(|global| {
                let slot = defs.global_slot(global)?;
                i32::try_from(slot).ok()
            });
        let time = time.and_then(|slot| machine.global(slot).ok());
        if waiting.at > time.unwrap_or(Slot::ZERO).as_f32() {
            self.fte.threads.add(waiting);
            return None;
        }
        let edicts = machine.edicts();
        let entity = waiting.entity.entity(&self.fte.versions, edicts);
        let entity = edicts.layout().entity_value(entity);
        let entity = Slot::from_i32(entity.map_or(0, EntityRef::bits));
        for slot in [self_entity, other].into_iter().flatten() {
            // A system global is one of the program's.
            let _written = machine.set_global(slot, entity);
        }
        // What `sleep` and the thread of `fork` give.
        let _written = machine.set_global(i32::from(PROGS_OFS_RETURN), Slot::from_f32(1.0));
        Some(waiting.thread)
    }
}
