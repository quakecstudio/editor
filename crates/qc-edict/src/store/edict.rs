// SPDX-License-Identifier: GPL-3.0-or-later

//! One edict: whether it is free, when it was freed, and its fields.

use crate::EDICT_REUSE_DELAY;
use crate::EDICT_REUSE_GRACE;

use qc_types::Slot;

/// One edict: the header fields the store models and its field slots.
///
/// EDICT-1.2: the free flag and `freetime` are the only header fields QuakeC reads, through
/// allocation (EDICT-6) and `nextent` (EDICT-5.4); the rest of the header is engine state the
/// store does not model. The `fields` are the `entityfields` 4-byte slots (EDICT-1.1).
pub(super) struct Edict {
    /// id's `edict_t.free`: whether the edict is free to be reused (EDICT-6.1).
    pub(super) free: bool,
    /// id's `edict_t.freetime`: the server time the edict was last freed, rounded to `f32`
    /// (EDICT-1.2, EDICT-7.1).
    pub(super) freetime: f32,
    /// Hexen II's `edict_t.alloctime`: the server time a temporary edict was taken, rounded to
    /// `f32`, -1 once freed (H2-5.2); 0 for Quake and QuakeWorld, which have none.
    pub(super) alloctime: f32,
    /// The `entityfields` field slots, id's `edict_t.v` (EDICT-1.1); empty while an edict past
    /// the game's own array has not been written, its slots then the store's `blank` ones.
    pub(super) fields: Box<[Slot]>,
    /// How many times [`EdictStore::clear_edict`] cleared it (H2-5.4).
    pub(super) clearings: Clearings,
    /// Whether FTE's programs may write to it, once it has been said (FTEBI-15.8).
    pub(super) protection: Option<Protection>,
    /// Whether the edict may have been written since it was last made a copy of another, which
    /// [`EdictStore::restore_from`] reads to copy only what changed.
    pub(super) changed: bool,
}

/// Whether the programs of FTEQW may write to an edict, `wedict_t.readonly` (FTEBI-15.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protection {
    /// They may.
    Open,
    /// Each write is refused with a warning.
    ReadOnly,
}

/// How many times `ED_ClearEdict` has cleared an edict, which Hexen II's server reads to see
/// that the edict's baseline was cleared with it (H2-5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Clearings(u32);

impl Clearings {
    /// The count after one more clearing, wrapping as a counter of clearings may.
    #[must_use]
    pub(super) const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

// Written out to leave `changed` out: it says how the edict came to hold what it holds, and
// two stores that hold the same print the same.
impl core::fmt::Debug for Edict {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Edict")
            .field("free", &self.free)
            .field("freetime", &self.freetime)
            .field("alloctime", &self.alloctime)
            .field("clearings", &self.clearings)
            .field("protection", &self.protection)
            .field("fields", &self.fields)
            .finish()
    }
}

// Written out so that `clone_from` copies the field slots into the edict's own allocation: a
// store restored from a snapshot before every call, as the compiler differential does
// (DIFF-12.2), would otherwise allocate and free every edict's fields each time.
impl Clone for Edict {
    fn clone(&self) -> Self {
        Self {
            free: self.free,
            freetime: self.freetime,
            alloctime: self.alloctime,
            clearings: self.clearings,
            protection: self.protection,
            fields: self.fields.clone(),
            // A new edict is no store's copy yet, so the first restore copies it.
            changed: true,
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.free = source.free;
        self.freetime = source.freetime;
        self.alloctime = source.alloctime;
        self.clearings = source.clearings;
        self.protection = source.protection;
        self.fields.clone_from(&source.fields);
        self.changed = false;
    }
}

impl Edict {
    /// A zero-filled, in-use edict, as `SV_SpawnServer` allocates one (EDICT-1.8).
    pub(super) fn zeroed(entityfields: usize) -> Self {
        Self {
            free: false,
            freetime: 0.0,
            alloctime: 0.0,
            clearings: Clearings::default(),
            protection: None,
            fields: vec![Slot::ZERO; entityfields].into_boxed_slice(),
            changed: true,
        }
    }

    /// [`Self::zeroed`] without its slots, for an edict of a larger array (EDICT-1.10): most of
    /// those are never used, and a copy of the store need not copy them.
    pub(super) fn unwritten() -> Self {
        Self::zeroed(0)
    }

    /// Whether the edict is free and has been long enough to take again (EDICT-6.1): freed in the
    /// first moments of the map, or more than `EDICT_REUSE_DELAY` seconds before `now`.
    pub(super) fn may_be_taken(&self, now: f64) -> bool {
        // EDICT-6.3: e->freetime < 2 || sv.time - e->freetime > 0.5, the delay in double
        // precision against the f32 freetime, strict.
        self.free
            && (self.freetime < EDICT_REUSE_GRACE
                || now - f64::from(self.freetime) > EDICT_REUSE_DELAY)
    }

    /// The field slots for writing, `entityfields` of them, made when there are none yet.
    pub(super) fn written(&mut self, entityfields: usize) -> &mut [Slot] {
        self.changed = true;
        if self.fields.len() != entityfields {
            self.fields = vec![Slot::ZERO; entityfields].into_boxed_slice();
        }
        &mut self.fields
    }
}
