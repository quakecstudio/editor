// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Alloc, ED_Free, ED_ClearEdict, EDICT_NUM, NUM_FOR_EDICT
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SpawnServer
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_edict.c, ED_Alloc
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_init.c, SV_SpawnServer
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_edict.c, ED_Alloc, ED_Alloc_Temp, ED_Free
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SpawnServer

//! The edict array and the allocation, freeing and field access over it.
//!
//! Implements EDICT-1.4 (the array of [`LIMIT_MAX_EDICTS`] edicts and `num_edicts`), EDICT-1.7
//! (turning a number into an edict and back), EDICT-6 (`spawn`, id's `ED_Alloc`) and EDICT-7
//! (`remove`, id's `ED_Free`). The free flag and `freetime` are the header fields the store
//! models (EDICT-1.2); the rest of the header is not addressable by QuakeC.

use core::fmt;

use qc_progs::Game;
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_types::{EntityRef, Slot};

use crate::EdictNumber;
use crate::system::SysField;
use crate::{EDICT_FREED_NEXTTHINK, EDICT_REUSE_DELAY, EDICT_REUSE_GRACE, EdictLayout};

/// The fields id's `ED_Free` sets to 0 (EDICT-7.1), at their Quake slots from EDICT-3.1 and
/// by name in another game (QW-1.5).
///
/// `model` (29), `takedamage` (59), `modelindex` (0), `colormap` (77), `skin` (31),
/// `frame` (30) and `solid` (9) are scalars; `origin` (10, 11, 12) and `angles` (19, 20, 21)
/// are vectors, each cleared in full. `nextthink` (46) goes to `EDICT_FREED_NEXTTHINK`
/// instead. `absmin` and `absmax` are not cleared. From id's `ED_Free` in
/// `WinQuake/pr_edict.c`.
const FREE_ZEROED: [SysField; 9] = [
    SysField::Model,
    SysField::Takedamage,
    SysField::Modelindex,
    SysField::Colormap,
    SysField::Skin,
    SysField::Frame,
    SysField::Solid,
    SysField::Origin,
    SysField::Angles,
];

/// The `freetime` Hexen II's `SV_SpawnServer` gives each temporary edict, `ent->freetime =
/// -999;`, so each may be taken at once (H2-5.1).
const H2_TEMP_EDICT_FREETIME: f32 = -999.0;

/// The `alloctime` Hexen II's `ED_Free` leaves, `ed->alloctime = -1;` (H2-5.2).
const H2_FREED_ALLOCTIME: f32 = -1.0;

/// One edict: the header fields the store models and its field slots.
///
/// EDICT-1.2: the free flag and `freetime` are the only header fields QuakeC reads, through
/// allocation (EDICT-6) and `nextent` (EDICT-5.4); the rest of the header is engine state the
/// store does not model. The `fields` are the `entityfields` 4-byte slots (EDICT-1.1).
struct Edict {
    /// id's `edict_t.free`: whether the edict is free to be reused (EDICT-6.1).
    free: bool,
    /// id's `edict_t.freetime`: the server time the edict was last freed, rounded to `f32`
    /// (EDICT-1.2, EDICT-7.1).
    freetime: f32,
    /// Hexen II's `edict_t.alloctime`: the server time a temporary edict was taken, rounded to
    /// `f32`, -1 once freed (H2-5.2); 0 for Quake and QuakeWorld, which have none.
    alloctime: f32,
    /// The `entityfields` field slots, id's `edict_t.v` (EDICT-1.1); empty while an edict past
    /// the game's own array has not been written, its slots then the store's `blank` ones.
    fields: Box<[Slot]>,
    /// How many times [`EdictStore::clear_edict`] cleared it (H2-5.4).
    clearings: Clearings,
    /// Whether the edict may have been written since it was last made a copy of another, which
    /// [`EdictStore::restore_from`] reads to copy only what changed.
    changed: bool,
}

/// How many times `ED_ClearEdict` has cleared an edict, which Hexen II's server reads to see
/// that the edict's baseline was cleared with it (H2-5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Clearings(u32);

impl Clearings {
    /// The count after one more clearing, wrapping as a counter of clearings may.
    #[must_use]
    const fn next(self) -> Self {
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
        self.fields.clone_from(&source.fields);
        self.changed = false;
    }
}

impl Edict {
    /// A zero-filled, in-use edict, as `SV_SpawnServer` allocates one (EDICT-1.8).
    fn zeroed(entityfields: usize) -> Self {
        Self {
            free: false,
            freetime: 0.0,
            alloctime: 0.0,
            clearings: Clearings::default(),
            fields: vec![Slot::ZERO; entityfields].into_boxed_slice(),
            changed: true,
        }
    }

    /// [`Self::zeroed`] without its slots, for an edict of a larger array (EDICT-1.10): most of
    /// those are never used, and a copy of the store need not copy them.
    fn unwritten() -> Self {
        Self::zeroed(0)
    }

    /// The field slots for writing, `entityfields` of them, made when there are none yet.
    fn written(&mut self, entityfields: usize) -> &mut [Slot] {
        self.changed = true;
        if self.fields.len() != entityfields {
            self.fields = vec![Slot::ZERO; entityfields].into_boxed_slice();
        }
        &mut self.fields
    }
}

/// Turning an entity value into an edict failed.
///
/// Implements EDICT-1.7: id's `EDICT_NUM` and `NUM_FOR_EDICT` call `Sys_Error` with these
/// messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdictError {
    /// id's `EDICT_NUM(n)`: `n` is negative or not less than [`LIMIT_MAX_EDICTS`].
    BadNumber {
        /// The number asked for.
        number: i32,
    },
    /// id's `NUM_FOR_EDICT`: the value is negative or names an edict at or above `num_edicts`.
    BadPointer,
    /// id's `ED_Alloc`: `num_edicts` is already the array's size and nothing qualifies, in
    /// Quake; QuakeWorld's steps on the last edict instead (QW-2.2).
    NoFreeEdicts,
    /// `maxclients` is more than the progs' game has client slots: 16 for Quake (EDICT-5.1),
    /// 32 for QuakeWorld (QW-2.1).
    BadMaxclients {
        /// The count asked for.
        maxclients: usize,
        /// The game's most.
        most: usize,
    },
    /// A store is carried to a layout of another game, whose client slots and array differ
    /// (QW-2.1): the map is loaded again instead.
    GameChanged {
        /// The store's game.
        from: Game,
        /// The new layout's game.
        to: Game,
    },
    /// A field write names an edict the array does not hold, or a slot past its fields.
    NoField {
        /// The edict.
        number: EdictNumber,
        /// The field slot.
        field: usize,
    },
}

impl fmt::Display for EdictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadNumber { number } => write!(f, "EDICT_NUM: bad number {number}"),
            Self::BadPointer => f.write_str("NUM_FOR_EDICT: bad pointer"),
            Self::NoFreeEdicts => f.write_str("ED_Alloc: no free edicts"),
            Self::BadMaxclients { maxclients, most } => {
                write!(f, "maxclients {maxclients} is not 0 to {most}")
            }
            Self::GameChanged { from, to } => {
                write!(
                    f,
                    "the progs is for {to:?}, not {from:?}: load the map again"
                )
            }
            Self::NoField { number, field } => {
                write!(f, "edict {number} has no field slot {field}")
            }
        }
    }
}

impl core::error::Error for EdictError {}

/// The edict [`EdictStore::alloc`] took (EDICT-6, QW-2.2).
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allocation {
    /// A free edict, or a new one past `num_edicts`.
    Free(EdictNumber),
    /// QuakeWorld's last edict, taken in use with the array full (QW-2.2): the caller unlinks
    /// it from the world, as id's `ED_Alloc` does.
    SteppedOn(EdictNumber),
}

impl Allocation {
    /// The edict taken.
    #[must_use]
    pub const fn number(self) -> EdictNumber {
        match self {
            Self::Free(number) | Self::SteppedOn(number) => number,
        }
    }
}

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
            layout: self.layout,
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
        self.layout = *layout;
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
        Self::with_capacity(layout, maxclients, EdictCapacity::of(layout.game()))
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

    /// Sets everything in edict `number` to zero and clears its free flag, id's `ED_ClearEdict`.
    ///
    /// Implements EDICT-6.5: `memset (&e->v, 0, progs->entityfields * 4); e->free = false`. The header
    /// is otherwise left as it was, including `freetime` (EDICT-6.5); the edict's
    /// [`Clearings`] counts one more, for Hexen II's baseline, which it clears too (H2-5.4).
    /// Does nothing for a number the array does not hold.
    pub fn clear_edict(&mut self, number: EdictNumber) {
        if let Some(edict) = self.edicts.get_mut(number.index()) {
            edict.clearings = edict.clearings.next();
            edict.written(self.blank.len()).fill(Slot::ZERO);
            edict.free = false;
        }
    }

    /// Allocates an edict, id's `ED_Alloc`, for the `spawn` builtin and each map entity after
    /// the first (EDICT-6).
    ///
    /// Implements EDICT-6.1 to EDICT-6.6: scans edicts `maxclients + 1` to `num_edicts - 1` in
    /// order and takes the first free one whose `freetime` is below `EDICT_REUSE_GRACE` or
    /// more than `EDICT_REUSE_DELAY` seconds before `now`; otherwise takes edict
    /// `num_edicts` and grows `num_edicts` by one. The clock `now` is `sv.time`, a `double`.
    /// Returns the edict taken; its fields are zeroed and its free flag cleared (EDICT-6.5).
    ///
    /// With the array full and nothing free, QuakeWorld's takes the last edict, in use or not,
    /// and leaves `num_edicts` as it is (QW-2.2): [`Allocation::SteppedOn`], which the caller
    /// unlinks from the world and warns of.
    ///
    /// # Errors
    ///
    /// [`EdictError::NoFreeEdicts`] when `num_edicts` is already the array's size and no
    /// scanned edict qualifies (EDICT-6.2), in Quake.
    pub fn alloc(&mut self, now: f64) -> Result<Allocation, EdictError> {
        // EDICT-6.1: for (i = maxclients + 1; i < num_edicts; i++); QW-2.1: MAX_CLIENTS + 1;
        // H2-5.1: past Hexen II's temporary edicts.
        let start = self
            .temp_edicts_start()
            .saturating_add(self.layout.game().temp_edicts());
        for number in (start..self.num_edicts).map(EdictNumber::new) {
            let qualifies = self.edicts.get(number.index()).is_some_and(|edict| {
                // EDICT-6.3: e->freetime < 2 || sv.time - e->freetime > 0.5, the delay in
                // double precision against the f32 freetime, strict.
                // EDICT-6.1: free and old enough to reuse.
                edict.free
                    && (edict.freetime < EDICT_REUSE_GRACE
                        || now - f64::from(edict.freetime) > EDICT_REUSE_DELAY)
            });
            if qualifies {
                self.clear_edict(number);
                self.record(EdictEvent::Allocated(number));
                return Ok(Allocation::Free(number));
            }
        }
        let allocation = if self.num_edicts < self.edicts.len() {
            let number = EdictNumber::new(self.num_edicts);
            self.num_edicts = self.num_edicts.saturating_add(1);
            Allocation::Free(number)
        } else {
            match self.layout.game() {
                // EDICT-6.2: if (i == MAX_EDICTS) Sys_Error("ED_Alloc: no free edicts"); H2-2.1:
                // Hexen II's Host_Error ("%s: no free edicts", __thisfunc__).
                Game::Quake | Game::Hexen2 => return Err(EdictError::NoFreeEdicts),
                // QW-2.2: i--; // step on whatever is the last edict
                Game::QuakeWorld => {
                    Allocation::SteppedOn(EdictNumber::new(self.edicts.len().saturating_sub(1)))
                }
            }
        };
        self.clear_edict(allocation.number());
        self.record(EdictEvent::Allocated(allocation.number()));
        Ok(allocation)
    }

    /// The first temporary edict, the one after the client slots (H2-5.1).
    const fn temp_edicts_start(&self) -> usize {
        self.client_slots().saturating_add(1)
    }

    /// Takes one of Hexen II's temporary edicts, `ED_Alloc_Temp`, for `SpawnTemp` (H2-5.2).
    ///
    /// Scans the temporary edicts in order and takes the first free one whose `freetime` is
    /// below `EDICT_REUSE_GRACE` or more than `EDICT_REUSE_DELAY` seconds before `now`, as
    /// [`Self::alloc`] does; failing that, it frees and takes the one with the least
    /// `alloctime`, the first of equals, so one in use is stepped on. Either way the edict is
    /// cleared and its `alloctime` set to `now`. Returns `None` for a game with no temporary
    /// edicts.
    pub fn alloc_temp(&mut self, now: f64) -> Option<EdictNumber> {
        let start = self.temp_edicts_start();
        let end = start.saturating_add(self.layout.game().temp_edicts());
        let mut least: Option<(EdictNumber, f32)> = None;
        let mut taken = None;
        for number in (start..end).map(EdictNumber::new) {
            let edict = self.edicts.get(number.index())?;
            if edict.free
                && (edict.freetime < EDICT_REUSE_GRACE
                    || now - f64::from(edict.freetime) > EDICT_REUSE_DELAY)
            {
                taken = Some(number);
                break;
            }
            if least.is_none_or(|(_, alloctime)| edict.alloctime < alloctime) {
                least = Some((number, edict.alloctime));
            }
        }
        let number = match taken {
            Some(number) => number,
            None => {
                let (number, _) = least?;
                self.free(number, now);
                number
            }
        };
        self.clear_edict(number);
        self.record(EdictEvent::Allocated(number));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec H2-5.2: alloctime is an f32, so storing the double clock rounds it"
        )]
        if let Some(edict) = self.edicts.get_mut(number.index()) {
            edict.alloctime = now as f32;
        }
        Some(number)
    }

    /// Marks edict `number` free and changes nothing else, as `ED_ParseEdict` does for a block
    /// with no pair in a Hexen II level state, `if (!init) ent->free = true;` (H2-16.4): its
    /// fields, `freetime` and `alloctime` stay as they are. Does nothing for a number the array
    /// does not hold.
    pub fn mark_free(&mut self, number: EdictNumber) {
        if self.is_free(number) == Some(false) {
            self.record(EdictEvent::Freed(number));
        }
        if let Some(edict) = self.edicts.get_mut(number.index()) {
            edict.free = true;
            edict.changed = true;
        }
    }

    /// Frees edict `number`, id's `ED_Free`, for the `remove` builtin (EDICT-7).
    ///
    /// Implements EDICT-7.1, EDICT-7.4: sets the free flag, sets `freetime` to `now` rounded
    /// to `f32`, zeroes `model`, `takedamage`, `modelindex`, `colormap`, `skin`, `frame`,
    /// `origin`, `angles` and `solid`, and sets `nextthink` to `EDICT_FREED_NEXTTHINK`.
    /// Every other field keeps its value (EDICT-7.2). Freeing an already-free edict does it
    /// all again (EDICT-7.4). The clock `now` is `sv.time`, a `double`. Does nothing for a
    /// number the array does not hold.
    pub fn free(&mut self, number: EdictNumber, now: f64) {
        // Freeing a free edict again (EDICT-7.4) frees nothing more.
        if self.is_free(number) == Some(false) {
            self.record(EdictEvent::Freed(number));
        }
        // QW-1.5: each field by name, at the slot the progs' game gives it.
        let defs = self.layout.system_defs();
        let Some(edict) = self.edicts.get_mut(number.index()) else {
            return;
        };
        edict.free = true;
        let fields = edict.written(self.blank.len());
        // EDICT-7.1: ed->v.model = 0, takedamage = 0, modelindex = 0, colormap = 0, skin = 0,
        // frame = 0, solid = 0, origin = 0 0 0, angles = 0 0 0, nextthink = -1.
        for field in FREE_ZEROED {
            let Some(start) = defs.field_slot(field) else {
                continue;
            };
            for slot in start..start.saturating_add(field.var().etype.slot_count()) {
                if let Some(cell) = fields.get_mut(slot) {
                    *cell = Slot::ZERO;
                }
            }
        }
        // nextthink to -1, not 0.
        if let Some(cell) = defs
            .field_slot(SysField::Nextthink)
            .and_then(|slot| fields.get_mut(slot))
        {
            *cell = Slot::from_f32(EDICT_FREED_NEXTTHINK);
        }
        // EDICT-7.1: ed->freetime = sv.time, rounded to f32 by the store.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec EDICT-7.1: freetime is an f32, so storing the double clock rounds it"
        )]
        {
            edict.freetime = now as f32;
        }
        // H2-5.2: ed->alloctime = -1.
        edict.alloctime = H2_FREED_ALLOCTIME;
    }
}
