// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Alloc, ED_Free, ED_ClearEdict
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_edict.c, ED_Alloc
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_edict.c, ED_Alloc, ED_Alloc_Temp, ED_Free
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_Alloc, ED_AllocIndex

//! Taking an edict for a new entity, and freeing one that is removed.

use qc_progs::Game;
use qc_types::Slot;

use super::error::EdictError;
use super::{EdictEvent, EdictStore};
use crate::system::SysField;
use crate::{EDICT_FREED_NEXTTHINK, EdictNumber};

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

/// The `alloctime` Hexen II's `ED_Free` leaves, `ed->alloctime = -1;` (H2-5.2).
const H2_FREED_ALLOCTIME: f32 = -1.0;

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

impl EdictStore {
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
            let taken = self.edicts.get(number.index());
            if taken.is_some_and(|edict| edict.may_be_taken(now)) {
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

    /// Allocates an edict as FTEQW's `ED_Alloc` does (FTEBI-15.1): the first free one that has
    /// been free for long enough, else a new one. When only the last edict of the array is left,
    /// it takes any free one, and `None` when there is none.
    pub fn alloc_fteqw(&mut self, now: f64) -> Option<EdictNumber> {
        let in_use = self.edicts.get(..self.num_edicts)?;
        let place = in_use
            .iter()
            .position(|edict| edict.may_be_taken(now))
            .or_else(|| {
                if self.num_edicts < self.edicts.len().saturating_sub(1) {
                    Some(self.num_edicts)
                } else {
                    in_use.iter().position(|edict| edict.free)
                }
            })?;
        self.alloc_index(EdictNumber::new(place))
    }

    /// Takes edict `number` whatever it is, cleared, as FTEQW's `ED_AllocIndex` does (FTEBI-15.1).
    /// The edicts below it that were never used become free ones. `None` for a number the array
    /// does not hold.
    pub fn alloc_index(&mut self, number: EdictNumber) -> Option<EdictNumber> {
        let end = number.index().checked_add(1)?;
        if end > self.edicts.len() {
            return None;
        }
        for edict in self
            .edicts
            .get_mut(self.num_edicts..number.index())
            .unwrap_or_default()
        {
            edict.free = true;
            edict.changed = true;
        }
        self.num_edicts = self.num_edicts.max(end);
        self.clear_edict(number);
        self.record(EdictEvent::Allocated(number));
        Some(number)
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
            if edict.may_be_taken(now) {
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
