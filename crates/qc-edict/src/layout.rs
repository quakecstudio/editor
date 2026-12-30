// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, PR_LoadProgs, EDICT_NUM, NUM_FOR_EDICT
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/progs.h, EDICT_TO_PROG, PROG_TO_EDICT, NEXT_EDICT

//! How the edicts are laid out for one loaded progs, and the numbering QuakeC addresses them
//! by.
//!
//! Implements EDICT-1. The layout fixes the edict size from the progs' field count
//! (EDICT-1.1) and the 32-bit header size (EDICT-1.3), turns an edict number into its entity
//! value (EDICT-1.5, id's `EDICT_TO_PROG`) and a field slot into a pointer value (EDICT-1.6,
//! id's `OP_ADDRESS`), and refuses a progs that cannot hold the system globals or fields
//! (EDICT-2.4, EDICT-3.3) or whose field count would overflow an entity value (EDICT-3.5).

use core::fmt;

use qc_progs::{Definitions, Game, OpcodeSet, Progs};
use qc_types::{EntityRef, PointerRef};

use crate::fte_memory::{FteMemory, FtePlace};
use crate::system::SystemDefs;
use crate::{
    EDICT_HEADER_SIZE, EDICT_MAX_FIELDS, EDICT_SYS_GLOBALS_END, EdictNumber, QW_EDICT_MAX_FIELDS,
};

/// Why a progs cannot back an edict store.
///
/// The engine would read or write past the end of the globals or the edicts, or overflow an
/// `int` (EDICT-2.4, EDICT-3.3, EDICT-3.5); this spec refuses the progs with a typed error
/// when the store is set up instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutError {
    /// The progs has fewer global slots than its game's system globals end at (EDICT-2.4,
    /// QW-1.3).
    GlobalsTooFew {
        /// The progs' global slot count.
        globals: usize,
        /// The slot the game's system globals end at.
        needed: usize,
    },
    /// The progs' `entityfields` is below where its game's system fields end (EDICT-3.3,
    /// QW-1.4).
    FieldsTooFew {
        /// The progs' field slot count.
        fields: usize,
        /// The slot the game's system fields end at.
        needed: usize,
    },
    /// The progs' `entityfields` is above the most its game's edict array can address:
    /// `EDICT_MAX_FIELDS` for Quake (EDICT-3.5), `QW_EDICT_MAX_FIELDS` for QuakeWorld (QW-2.3).
    FieldsTooMany {
        /// The progs' field slot count.
        fields: usize,
        /// The game's most.
        most: usize,
    },
    /// The program does not fit in the memory FTE's virtual machine gives one (FTEVM-2.6).
    MemoryTooLarge,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GlobalsTooFew { globals, needed } => write!(
                f,
                "progs.dat has {globals} global slots, fewer than the {needed} the system \
                 globals need"
            ),
            Self::FieldsTooFew { fields, needed } => write!(
                f,
                "progs.dat has {fields} field slots, fewer than the {needed} the system fields \
                 need"
            ),
            Self::FieldsTooMany { fields, most } => write!(
                f,
                "progs.dat has {fields} field slots, more than the {most} an entity value can \
                 address"
            ),
            Self::MemoryTooLarge => {
                f.write_str("progs.dat does not fit in the memory of FTE's virtual machine")
            }
        }
    }
}

impl core::error::Error for LayoutError {}

/// The layout of the edict array for one loaded progs.
///
/// Implements EDICT-1.1: an edict is [`EDICT_HEADER_SIZE`] bytes of header followed by
/// `entityfields` 4-byte field slots. This is a plain value; [`EdictStore`](crate::EdictStore)
/// holds the edicts themselves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EdictLayout {
    /// The progs' `entityfields`: 4-byte field slots per edict.
    entityfields: usize,
    /// The edict size in bytes, `96 + 4 * entityfields` (EDICT-1.1).
    edict_size: i32,
    /// From one entity's value to the next: the edict size (EDICT-1.5), or 1 in FTE's virtual
    /// machine, whose entity values are entity numbers (FTEVM-2.7).
    entity_step: i32,
    /// Where FTE's virtual machine keeps the program's memory, when that is what runs it.
    fte: Option<FteMemory>,
    /// The system definitions the progs was compiled against, whose game sets the edict
    /// array's own rules (QW-2, H2-1).
    definitions: Definitions,
    /// Where a client program has each Quake system global, indexed by its Quake slot
    /// (FTEVM-23.5); `None` for a server's program, which has them at fixed slots.
    named_globals: Option<Box<[Option<usize>]>>,
}

impl EdictLayout {
    /// The layout for a progs with `entityfields` field slots and `numglobals` global slots,
    /// compiled against `definitions`.
    ///
    /// Implements EDICT-1.1, EDICT-2.4, EDICT-3.3 and EDICT-3.5, QW-1.3 and QW-1.4 for
    /// QuakeWorld's, and H2-1.3 and H2-1.4 for Hexen II's.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when the progs cannot hold the system globals or fields, or its field
    /// count would overflow an entity value.
    pub fn new(
        entityfields: usize,
        numglobals: usize,
        definitions: Definitions,
    ) -> Result<Self, LayoutError> {
        let defs = SystemDefs::of(definitions);
        if numglobals < defs.globals_end() {
            return Err(LayoutError::GlobalsTooFew {
                globals: numglobals,
                needed: defs.globals_end(),
            });
        }
        if entityfields < defs.fields_end() {
            return Err(LayoutError::FieldsTooFew {
                fields: entityfields,
                needed: defs.fields_end(),
            });
        }
        let most = match definitions.game() {
            Game::Quake | Game::Hexen2 => EDICT_MAX_FIELDS,
            Game::QuakeWorld => QW_EDICT_MAX_FIELDS,
        };
        if entityfields > most {
            return Err(LayoutError::FieldsTooMany {
                fields: entityfields,
                most,
            });
        }
        // EDICT-1.1: 96 + 4 * entityfields. entityfields is at most EDICT_MAX_FIELDS, so this
        // is at most 2147483583, which fits an i32; both operations are still checked.
        let field_bytes = i32::try_from(entityfields)
            .ok()
            .and_then(|fields| fields.checked_mul(4))
            .and_then(|bytes| bytes.checked_add(EDICT_HEADER_SIZE));
        let Some(edict_size) = field_bytes else {
            return Err(LayoutError::FieldsTooMany {
                fields: entityfields,
                most,
            });
        };
        Ok(Self {
            entityfields,
            edict_size,
            entity_step: edict_size,
            fte: None,
            definitions,
            named_globals: None,
        })
    }

    /// The layout for a loaded progs, id's `PR_LoadProgs` setting `pr_edict_size`.
    ///
    /// Implements EDICT-1.1 from the progs' `entityfields` and global slot count, against the
    /// system definitions its header CRC names, Quake's for a CRC that names none (QW-1.2,
    /// H2-1.1).
    ///
    /// # Errors
    ///
    /// [`LayoutError`] as for [`EdictLayout::new`].
    pub fn for_progs(progs: &Progs<'_>) -> Result<Self, LayoutError> {
        let header = progs.header();
        let definitions = Definitions::of_header_crc(header.crc).unwrap_or(Definitions::Quake);
        let defs = SystemDefs::of(definitions);
        let entityfields =
            usize::try_from(header.entityfields).map_err(|_| LayoutError::FieldsTooFew {
                fields: 0,
                needed: defs.fields_end(),
            })?;
        let numglobals =
            usize::try_from(header.numglobals).map_err(|_| LayoutError::GlobalsTooFew {
                globals: 0,
                needed: defs.globals_end(),
            })?;
        Self::new(entityfields, numglobals, definitions)
    }

    /// [`EdictLayout::for_progs`] for the virtual machine that `opcodes` names: FTE's numbers its
    /// entities and lays its memory out in its own way (FTEVM-2).
    ///
    /// # Errors
    ///
    /// As [`EdictLayout::for_progs`], and [`LayoutError::MemoryTooLarge`] for FTE's.
    pub fn for_opcodes(progs: &Progs<'_>, opcodes: OpcodeSet) -> Result<Self, LayoutError> {
        Self::for_progs(progs)?.with_opcodes(progs, opcodes)
    }

    /// The layout of a client program that [`FittedProgram`](crate::FittedProgram) gave its
    /// numbers, which FTE's virtual machine runs (FTEVM-23).
    ///
    /// # Errors
    ///
    /// As [`EdictLayout::for_opcodes`].
    pub fn for_client_program(progs: &Progs<'_>) -> Result<Self, LayoutError> {
        let mut named = vec![None; EDICT_SYS_GLOBALS_END];
        for var in SystemDefs::QUAKE.globals() {
            let def = progs.ed_find_global(var.name.as_bytes());
            if let Some(slot) = named.get_mut(var.slot) {
                *slot = def.and_then(|def| usize::try_from(def.ofs).ok());
            }
        }
        // Its globals are where it has them, so there is no least number of them.
        let globals = EDICT_SYS_GLOBALS_END.max(progs.globals().len());
        let fields = usize::try_from(progs.header().entityfields).unwrap_or(0);
        let layout = Self {
            named_globals: Some(named.into()),
            ..Self::new(fields, globals, Definitions::Quake)?
        };
        layout.with_opcodes(progs, OpcodeSet::Fteqw)
    }

    /// This layout with `entityfields` field slots in every edict (FTEVM-24.4).
    pub(crate) fn with_fields(&self, entityfields: usize) -> Result<Self, LayoutError> {
        let grown = Self::new(entityfields, self.definitions_end(), self.definitions)?;
        let fte = match &self.fte {
            Some(memory) => Some(
                memory
                    .with_fields(entityfields)
                    .ok_or(LayoutError::MemoryTooLarge)?,
            ),
            None => None,
        };
        Ok(Self {
            entity_step: match fte {
                Some(_) => self.entity_step,
                None => grown.entity_step,
            },
            fte,
            named_globals: self.named_globals.clone(),
            ..grown
        })
    }

    /// The least globals a program for the layout's definitions has.
    fn definitions_end(&self) -> usize {
        SystemDefs::of(self.definitions).globals_end()
    }

    /// This layout in the virtual machine that `opcodes` names.
    fn with_opcodes(self, progs: &Progs<'_>, opcodes: OpcodeSet) -> Result<Self, LayoutError> {
        match opcodes {
            OpcodeSet::Game => Ok(self),
            OpcodeSet::Fteqw => {
                let memory = FteMemory::new(
                    progs.strings().len(),
                    progs.globals().len(),
                    self.entityfields,
                )
                .ok_or(LayoutError::MemoryTooLarge)?;
                Ok(Self {
                    entity_step: 1,
                    fte: Some(memory),
                    ..self
                })
            }
        }
    }

    /// Where FTE's virtual machine keeps the program's memory; `None` when the game's own runs
    /// it.
    #[must_use]
    pub const fn fte_memory(&self) -> Option<&FteMemory> {
        self.fte.as_ref()
    }

    /// The opcodes the layout is for.
    #[must_use]
    pub const fn opcodes(&self) -> OpcodeSet {
        match self.fte {
            Some(_) => OpcodeSet::Fteqw,
            None => OpcodeSet::Game,
        }
    }

    /// The game whose system definitions the progs was compiled against (QW-1.2, H2-1.1).
    #[must_use]
    pub const fn game(&self) -> Game {
        self.definitions.game()
    }

    /// The system definitions the progs was compiled against (QW-1.2, H2-1.1).
    #[must_use]
    pub const fn definitions(&self) -> Definitions {
        self.definitions
    }

    /// The system globals and fields of those definitions, where each sits (QW-1.5).
    #[must_use]
    pub const fn system_defs(&self) -> SystemDefs<'_> {
        let defs = SystemDefs::of(self.definitions);
        match &self.named_globals {
            Some(named) => defs.with_named(named),
            None => defs,
        }
    }

    /// The field slots each edict has, id's `entityfields`.
    #[must_use]
    pub const fn entityfields(&self) -> usize {
        self.entityfields
    }

    /// The edict size in bytes, id's `pr_edict_size` (EDICT-1.1).
    #[must_use]
    pub const fn edict_size(&self) -> i32 {
        self.edict_size
    }

    /// The entity value of edict `number`, id's `EDICT_TO_PROG` (EDICT-1.5).
    ///
    /// The value is the number times the edict size, or the number itself in FTE's virtual
    /// machine (FTEVM-2.7); edict 0 is the world, value 0. Returns
    /// `None` only when the product overflows an `i32`, which no valid edict number does.
    #[must_use]
    pub fn entity_value(&self, number: EdictNumber) -> Option<EntityRef> {
        EntityRef::from_number(number.to_i32()?, self.entity_step)
    }

    /// The number an entity value is the multiple of the edict size of, if it is a whole
    /// non-negative one (EDICT-1.9); whether the array holds that edict is the store's
    /// ([`EdictStore::edict_number`](crate::EdictStore::edict_number)).
    #[must_use]
    pub fn multiple_of_edict(&self, value: EntityRef) -> Option<usize> {
        let number = value.number(self.entity_step)?;
        usize::try_from(number).ok()
    }

    /// The pointer value for field slot `field` of edict `number`, id's `OP_ADDRESS`
    /// (EDICT-1.6).
    ///
    /// The value is `number * edict_size + 96 + 4 * field`, or in FTE's virtual machine the
    /// address of the field (FTEVM-2.4). Returns `None` when the slot is not below
    /// [`entityfields`](Self::entityfields) or the arithmetic overflows an `i32`.
    #[must_use]
    pub fn pointer_value(&self, number: EdictNumber, field: usize) -> Option<PointerRef> {
        if field >= self.entityfields {
            return None;
        }
        let within = i32::try_from(field).ok()?.checked_mul(4)?;
        let fields = match &self.fte {
            Some(memory) => i32::try_from(memory.fields(number)?).ok()?,
            None => number
                .to_i32()?
                .checked_mul(self.edict_size)?
                .checked_add(EDICT_HEADER_SIZE)?,
        };
        fields.checked_add(within).map(PointerRef::from_bits)
    }

    /// The edict number and field slot `pointer` names, the inverse of
    /// [`pointer_value`](Self::pointer_value) (EDICT-1.6): `None` for a negative value, one
    /// inside an edict's header, one not on a field slot's 4-byte boundary, or a slot not below
    /// [`entityfields`](Self::entityfields). Whether the edict exists is the store's to say.
    #[must_use]
    pub fn pointer_slot(&self, pointer: PointerRef) -> Option<(EdictNumber, usize)> {
        let value = pointer.bits();
        if let Some(memory) = &self.fte {
            let address = u32::try_from(value).ok()?;
            return match memory.place(address) {
                FtePlace::Field(number, field) if address.is_multiple_of(4) => {
                    Some((number, field))
                }
                FtePlace::Field(..)
                | FtePlace::Strings(_)
                | FtePlace::Global(_)
                | FtePlace::Local(_)
                | FtePlace::Heap(_)
                | FtePlace::Added(_)
                | FtePlace::Between => None,
            };
        }
        let number = value.checked_div(self.edict_size)?;
        // A negative value has a remainder of 0 or less, so it lands in the header below.
        let within = value.checked_rem(self.edict_size)?;
        let from_fields = within.checked_sub(EDICT_HEADER_SIZE)?;
        if from_fields < 0 || from_fields.checked_rem(4) != Some(0) {
            return None;
        }
        // The edict size is exactly the header and `entityfields` slots (EDICT-1.1), so a
        // remainder below it is always a slot below `entityfields`.
        let field = usize::try_from(from_fields.checked_div(4)?).ok()?;
        Some((EdictNumber::from_i32(number)?, field))
    }
}
