// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, EDICT_NUM, NUM_FOR_EDICT
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SpawnServer
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_init.c, SV_SpawnServer
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SpawnServer

//! The edict array and the allocation, freeing and field access over it.
//!
//! Implements EDICT-1.4 (the array of [`LIMIT_MAX_EDICTS`] edicts and `num_edicts`), EDICT-1.7
//! (turning a number into an edict and back), EDICT-6 (`spawn`, id's `ED_Alloc`) and EDICT-7
//! (`remove`, id's `ED_Free`). The free flag and `freetime` are the header fields the store
//! models (EDICT-1.2); the rest of the header is not addressable by QuakeC.

mod allocate;
mod edict;
mod error;

pub use allocate::Allocation;
use edict::Edict;
pub use edict::{Clearings, Protection};
pub use error::EdictError;

use qc_progs::Game;
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_types::{EntityRef, Slot};

use crate::{EdictLayout, EdictNumber, LayoutError};

/// The `freetime` Hexen II's `SV_SpawnServer` gives each temporary edict, `ent->freetime =
/// -999;`, so each may be taken at once (H2-5.1).
const H2_TEMP_EDICT_FREETIME: f32 = -999.0;

/// Whether [`EdictStore::track`] records what happens to the edicts (BRIDGE-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tracking {
    /// Recording.
    On,
    /// Not recording.
    Off,
}

/// How many edicts a store's array holds (EDICT-1.4, EDICT-1.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdictCapacity(usize);

impl Default for EdictCapacity {
    fn default() -> Self {
        Self::ID
    }
}

impl EdictCapacity {
    /// id's [`LIMIT_MAX_EDICTS`], 600 (EDICT-1.4).
    pub const ID: Self = Self(LIMIT_MAX_EDICTS);

    /// The array `game`'s server has: id's [`LIMIT_MAX_EDICTS`] for Quake (EDICT-1.4), 768
    /// for QuakeWorld (QW-2.1).
    #[must_use]
    pub const fn of(game: Game) -> Self {
        Self(game.max_edicts())
    }

    /// An array of `edicts`, at least id's [`LIMIT_MAX_EDICTS`] (EDICT-1.10).
    #[must_use]
    pub fn at_least_ids(edicts: usize) -> Self {
        Self(edicts.max(LIMIT_MAX_EDICTS))
    }

    /// The edicts.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// The server's edict array for one map.
///
/// Implements EDICT-1.4: [`LIMIT_MAX_EDICTS`] edicts, numbered from 0, with `num_edicts`
/// starting at `maxclients + 1` and growing by one on each new allocation (EDICT-6.2). Edict 0
/// is the world and edicts 1 to `maxclients` are the client slots (EDICT-5.1). Every edict
/// starts zero-filled and in use (EDICT-1.8).
#[derive(Debug)]
pub struct EdictStore {
    layout: EdictLayout,
    edicts: Vec<Edict>,
    /// The field slots of every edict that has not been written, all zero (EDICT-1.8).
    blank: Box<[Slot]>,
    num_edicts: usize,
    maxclients: usize,
    /// What has happened to the edicts since tracking began, `None` when it is off.
    events: Option<Vec<EdictEvent>>,
}

/// Something that happened to an edict, which the preview host reports to the IDE
/// (BRIDGE-3.1): an allocation, a free, or a field slot written, whatever the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdictEvent {
    /// [`EdictStore::alloc`] took the edict.
    Allocated(EdictNumber),
    /// [`EdictStore::free`] freed it.
    Freed(EdictNumber),
    /// [`EdictStore::set_field`] wrote the field slot.
    Written(EdictNumber, usize),
}

// Written out so that `clone_from` reaches each edict's own `clone_from` (see `Edict`).
impl Clone for EdictStore {
    fn clone(&self) -> Self {
        Self {
            layout: self.layout.clone(),
            edicts: self.edicts.clone(),
            blank: self.blank.clone(),
            num_edicts: self.num_edicts,
            maxclients: self.maxclients,
            events: self.events.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let Self {
            layout,
            edicts,
            blank,
            num_edicts,
            maxclients,
            events,
        } = source;
        self.layout.clone_from(layout);
        self.edicts.clone_from(edicts);
        self.blank.clone_from(blank);
        self.num_edicts = *num_edicts;
        self.maxclients = *maxclients;
        self.events.clone_from(events);
    }
}

impl EdictStore {
    /// Makes this store `snapshot` again, copying only the edicts written since it last was:
    /// the compiler differential restores a store before every call (DIFF-12.2), and a call
    /// writes a few of the [`LIMIT_MAX_EDICTS`] edicts.
    ///
    /// The first restore copies every edict. After it the store must be restored from the same
    /// `snapshot`, unwritten since, each time: an edict this store has not written since its
    /// last restore is taken to hold what `snapshot` holds. A store of another layout is copied
    /// whole.
    pub fn restore_from(&mut self, snapshot: &Self) {
        if self.layout != snapshot.layout || self.edicts.len() != snapshot.edicts.len() {
            self.clone_from(snapshot);
            return;
        }
        for (edict, kept) in self.edicts.iter_mut().zip(&snapshot.edicts) {
            if edict.changed {
                edict.clone_from(kept);
            }
        }
        self.num_edicts = snapshot.num_edicts;
        self.maxclients = snapshot.maxclients;
        self.events.clone_from(&snapshot.events);
    }

    /// A fresh store for a map, id's `SV_SpawnServer` after `PR_LoadProgs` (EDICT-1.8).
    ///
    /// Allocates the game's array, [`LIMIT_MAX_EDICTS`] edicts for Quake and 768 for
    /// QuakeWorld (QW-2.1), zero-filled and in use, and sets `num_edicts` to the client slots
    /// plus one (EDICT-1.8). Edict 0 is the world and edicts 1 to `maxclients` are the client
    /// slots (EDICT-5.1), 1 to 32 for QuakeWorld whatever `maxclients` is (QW-2.1).
    ///
    /// A real server has 1 to 16 clients (EDICT-5.1); 0 is allowed for the VM test
    /// environment, which has no client slots.
    ///
    /// # Errors
    ///
    /// [`EdictError::BadMaxclients`] when `maxclients` is more than
    /// the progs' game has client slots (EDICT-5.1, QW-2.1).
    pub fn new(layout: EdictLayout, maxclients: usize) -> Result<Self, EdictError> {
        let capacity = EdictCapacity::of(layout.game());
        Self::with_capacity(layout, maxclients, capacity)
    }

    /// [`EdictStore::new`] with an array of `capacity` edicts in place of the game's, and
    /// never fewer (EDICT-1.10, QW-2.1): every rule that names the array's size names it.
    ///
    /// # Errors
    ///
    /// As [`EdictStore::new`].
    pub fn with_capacity(
        layout: EdictLayout,
        maxclients: usize,
        capacity: EdictCapacity,
    ) -> Result<Self, EdictError> {
        let most = layout.game().max_clients();
        if maxclients > most {
            return Err(EdictError::BadMaxclients { maxclients, most });
        }
        let entityfields = layout.entityfields();
        let mut edicts = vec![Edict::zeroed(entityfields); EdictCapacity::of(layout.game()).get()];
        // EDICT-1.8, QW-2.1: the world and the client slots; H2-5.1: then Hexen II's temporary
        // edicts, each free with a freetime of -999.
        let clients_end = layout.game().client_slots(maxclients).saturating_add(1);
        let num_edicts = clients_end.saturating_add(layout.game().temp_edicts());
        for edict in edicts.get_mut(clients_end..num_edicts).unwrap_or_default() {
            edict.free = true;
            edict.freetime = H2_TEMP_EDICT_FREETIME;
        }
        let mut store = Self {
            layout,
            edicts,
            blank: vec![Slot::ZERO; entityfields].into_boxed_slice(),
            num_edicts,
            maxclients,
            events: None,
        };
        store.grow(capacity);
        Ok(store)
    }

    /// Makes the array `capacity` edicts, the new ones zero-filled and in use as a fresh store's
    /// are (EDICT-1.10, NET-6.12). An array that has as many keeps them: it never shrinks, so it
    /// is never smaller than the game's own (QW-2.1).
    pub fn grow(&mut self, capacity: EdictCapacity) {
        if capacity.get() > self.edicts.len() {
            self.edicts.resize(capacity.get(), Edict::unwritten());
        }
    }

    /// This store's edicts with the field slots of `layout`, all zero, for a progs loaded
    /// again over the running map (WORLD-10.1): `num_edicts`, the client slots, each edict's
    /// free flag and `freetime`, and whether events are recorded, are this store's.
    ///
    /// # Errors
    ///
    /// [`EdictError::GameChanged`] when `layout` is another game's, whose client slots and
    /// array are not this store's (QW-2.1).
    pub fn with_layout(&self, layout: EdictLayout) -> Result<Self, EdictError> {
        if layout.game() != self.layout.game() {
            return Err(EdictError::GameChanged {
                from: self.layout.game(),
                to: layout.game(),
            });
        }
        let entityfields = layout.entityfields();
        let edicts = self
            .edicts
            .iter()
            .map(|edict| Edict {
                free: edict.free,
                freetime: edict.freetime,
                alloctime: edict.alloctime,
                clearings: edict.clearings,
                protection: edict.protection,
                fields: if edict.fields.is_empty() {
                    Box::default()
                } else {
                    vec![Slot::ZERO; entityfields].into_boxed_slice()
                },
                changed: true,
            })
            .collect();
        Ok(Self {
            layout,
            edicts,
            blank: vec![Slot::ZERO; entityfields].into_boxed_slice(),
            num_edicts: self.num_edicts,
            maxclients: self.maxclients,
            events: self.events.as_ref().map(|_| Vec::new()),
        })
    }

    /// Gives every edict `entityfields` field slots, the new ones 0, for a program that adds fields
    /// to those of the first one (FTEVM-24.4).
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when an edict cannot have so many.
    pub fn add_fields(&mut self, entityfields: usize) -> Result<(), LayoutError> {
        self.layout = self.layout.with_fields(entityfields)?;
        for edict in &mut self.edicts {
            if !edict.fields.is_empty() {
                let mut fields = core::mem::take(&mut edict.fields).into_vec();
                fields.resize(entityfields, Slot::ZERO);
                edict.fields = fields.into_boxed_slice();
            }
            edict.changed = true;
        }
        self.blank = vec![Slot::ZERO; entityfields].into_boxed_slice();
        Ok(())
    }

    /// Starts or stops recording what happens to the edicts (BRIDGE-3.1); stopping drops
    /// what was recorded.
    pub fn track(&mut self, tracking: Tracking) {
        self.events = (tracking == Tracking::On).then(Vec::new);
    }

    /// What has happened to the edicts since the last call, oldest first; empty when
    /// tracking is off.
    pub fn take_events(&mut self) -> Vec<EdictEvent> {
        self.events.as_mut().map_or_default(core::mem::take)
    }

    fn record(&mut self, event: EdictEvent) {
        if let Some(events) = &mut self.events {
            events.push(event);
        }
    }

    /// The layout of this store's edicts.
    #[must_use]
    pub const fn layout(&self) -> &EdictLayout {
        &self.layout
    }

    /// The number of edicts in use, id's `sv.num_edicts` (EDICT-1.4).
    ///
    /// Edicts at or above it have not been used on this map; it never shrinks (EDICT-7.3).
    #[must_use]
    pub const fn num_edicts(&self) -> usize {
        self.num_edicts
    }

    /// Sets `sv.num_edicts` to `count`, as `Host_Loadgame_f` does after reading a saved
    /// game's edicts (`sv.num_edicts = entnum`, PHYS-10.5), the one place it can shrink; a
    /// count past the array is not set.
    pub fn set_num_edicts(&mut self, count: usize) {
        if count <= self.edicts.len() {
            self.num_edicts = count;
        }
    }

    /// The client slot count, id's `svs.maxclients` (EDICT-5.1).
    #[must_use]
    pub const fn maxclients(&self) -> usize {
        self.maxclients
    }

    /// The client slots kept after the world: [`maxclients`](Self::maxclients) for Quake
    /// (EDICT-5.1), always 32 for QuakeWorld (QW-2.1).
    #[must_use]
    pub const fn client_slots(&self) -> usize {
        self.layout.game().client_slots(self.maxclients)
    }

    /// Whether edict `number` is a client's: 1 to [`client_slots`](Self::client_slots)
    /// (EDICT-5.1, QW-2.1), the range id's builtins test as `entnum < 1 || entnum >
    /// svs.maxclients`, and QuakeWorld's as `entnum > MAX_CLIENTS`.
    #[must_use]
    pub const fn is_client(&self, number: EdictNumber) -> bool {
        number.index() >= 1 && number.index() <= self.client_slots()
    }

    /// Whether edict `number` is free, id's `edict_t.free`.
    ///
    /// Implements EDICT-6.1. Returns `None` for a number the array does not hold.
    #[must_use]
    pub fn is_free(&self, number: EdictNumber) -> Option<bool> {
        self.edicts.get(number.index()).map(|edict| edict.free)
    }

    /// The server time Hexen II's temporary edict `number` was taken, `edict_t.alloctime`, -1
    /// once freed (H2-5.2).
    #[must_use]
    pub fn alloctime(&self, number: EdictNumber) -> Option<f32> {
        self.edicts.get(number.index()).map(|edict| edict.alloctime)
    }

    /// How many times [`Self::clear_edict`] has cleared edict `number` (H2-5.4).
    ///
    /// Returns `None` for a number the array does not hold.
    #[must_use]
    pub fn clearings(&self, number: EdictNumber) -> Option<Clearings> {
        self.edicts.get(number.index()).map(|edict| edict.clearings)
    }

    /// Whether the programs of FTEQW may write to edict `number`, `None` until
    /// [`Self::protect`] says so (FTEBI-15.8).
    #[must_use]
    pub fn protection(&self, number: EdictNumber) -> Option<Protection> {
        self.edicts.get(number.index())?.protection
    }

    /// Says whether the programs of FTEQW may write to edict `number` (FTEBI-15.8). An edict that
    /// is freed and taken again stays as it is.
    pub fn protect(&mut self, number: EdictNumber, protection: Protection) {
        if let Some(edict) = self.edicts.get_mut(number.index()) {
            edict.protection = Some(protection);
            edict.changed = true;
        }
    }

    /// The server time edict `number` was last freed, id's `edict_t.freetime` (EDICT-1.2).
    ///
    /// Returns `None` for a number the array does not hold.
    #[must_use]
    pub fn freetime(&self, number: EdictNumber) -> Option<f32> {
        self.edicts.get(number.index()).map(|edict| edict.freetime)
    }

    /// Edict `number`'s field slots, id's `edict_t.v`.
    ///
    /// Returns `None` for a number the array does not hold (EDICT-1.4). The slots are returned
    /// whether or not the edict is in use or free, since the array holds every edict
    /// (EDICT-1.9, EDICT-7.2).
    #[must_use]
    pub fn fields(&self, number: EdictNumber) -> Option<&[Slot]> {
        self.edicts.get(number.index()).map(|edict| {
            if edict.fields.is_empty() {
                &*self.blank
            } else {
                &*edict.fields
            }
        })
    }

    /// Edict `number`'s field slots for writing.
    ///
    /// Returns `None` for a number the array does not hold.
    #[must_use]
    pub fn fields_mut(&mut self, number: EdictNumber) -> Option<&mut [Slot]> {
        let entityfields = self.blank.len();
        self.edicts
            .get_mut(number.index())
            .map(|edict| edict.written(entityfields))
    }

    /// Field slot `field` of edict `number`, read by offset.
    ///
    /// Implements the field access of EDICT-1.6: a field is addressed by its slot offset.
    /// Returns `None` when the edict or the slot does not exist.
    #[must_use]
    pub fn field(&self, number: EdictNumber, field: usize) -> Option<Slot> {
        self.fields(number)?.get(field).copied()
    }

    /// Sets field slot `field` of edict `number`, written by offset.
    ///
    /// Implements the field access of EDICT-1.6.
    ///
    /// # Errors
    ///
    /// [`EdictError::NoField`], writing nothing, when the edict or the slot does not exist.
    pub fn set_field(
        &mut self,
        number: EdictNumber,
        field: usize,
        value: Slot,
    ) -> Result<(), EdictError> {
        let slot = self
            .fields_mut(number)
            .and_then(|fields| fields.get_mut(field))
            .ok_or(EdictError::NoField { number, field })?;
        *slot = value;
        self.record(EdictEvent::Written(number, field));
        Ok(())
    }

    /// Turns an edict number into its entity value, id's `EDICT_NUM` then `EDICT_TO_PROG`.
    ///
    /// Implements EDICT-1.7: fails with [`EdictError::BadNumber`] when `number` is negative or
    /// not less than [`LIMIT_MAX_EDICTS`].
    ///
    /// # Errors
    ///
    /// [`EdictError::BadNumber`] for a number outside 0 to [`LIMIT_MAX_EDICTS`] - 1.
    pub fn edict_num(&self, number: i32) -> Result<EntityRef, EdictError> {
        let max = i32::try_from(self.edicts.len()).map_err(|_| EdictError::BadNumber { number })?;
        if number < 0 || number >= max {
            return Err(EdictError::BadNumber { number });
        }
        EdictNumber::from_i32(number)
            .and_then(|edict| self.layout.entity_value(edict))
            .ok_or(EdictError::BadNumber { number })
    }

    /// The edict number an entity value names, if it names one, id's `PROG_TO_EDICT` read back
    /// through `NUM_FOR_EDICT`.
    ///
    /// Implements EDICT-1.9: a value names edict `n` when it is `n` times the edict size for a
    /// whole number `n` below the array's size, [`LIMIT_MAX_EDICTS`] unless the store was made
    /// with another (EDICT-1.10); any other value names none. It does not check whether edict
    /// `n` is in use or free: the array holds all the edicts.
    #[must_use]
    pub fn edict_number(&self, value: EntityRef) -> Option<EdictNumber> {
        self.layout
            .multiple_of_edict(value)
            .filter(|&n| n < self.edicts.len())
            .map(EdictNumber::new)
    }

    /// The edicts the array holds: [`LIMIT_MAX_EDICTS`], or the capacity the store was made
    /// with (EDICT-1.10).
    #[must_use]
    pub fn capacity(&self) -> EdictCapacity {
        EdictCapacity(self.edicts.len())
    }

    /// Turns an entity value into its edict number, id's `NUM_FOR_EDICT`.
    ///
    /// Implements EDICT-1.7: fails with [`EdictError::BadPointer`] when the value is negative
    /// or names an edict at or above `num_edicts`. A value that names no edict (EDICT-1.9)
    /// also fails here, as id's `PROG_TO_EDICT` would give an address outside the array.
    ///
    /// # Errors
    ///
    /// [`EdictError::BadPointer`] for a value that names no edict below `num_edicts`.
    pub fn num_for_edict(&self, value: EntityRef) -> Result<EdictNumber, EdictError> {
        let number = self.edict_number(value).ok_or(EdictError::BadPointer)?;
        if number.index() >= self.num_edicts {
            return Err(EdictError::BadPointer);
        }
        Ok(number)
    }
}
