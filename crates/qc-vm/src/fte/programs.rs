// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_multi.c, PR_SwitchProgsParms, PR_LoadProgs, QC_AddSharedVar
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ReallyLoadProgs, ED_FindFunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_FindFunc, PR_FindGlobal, QC_FindPrefixedGlobals

//! The programs that a running program adds to its virtual machine (FTEVM-24).
//!
//! FTE keeps a table of programs, each with its own globals, statements and functions, and copies
//! the parameters and the result from one's globals to the other's on each call between them. Here
//! an added program's globals and statements follow the first program's in the same tables, and its
//! operands are moved to where they are. The slots of the parameters and the result are the first
//! program's for all of them, so there is nothing to copy.

use core::fmt;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use qc_edict::{FTE_ADDED, FTE_ADDRESS_END, Fields, LayoutError, NoSuchField};
use qc_progs::{Def, Format, Function, Progs};
use qc_types::{DefType, Etype, Slot};

use super::FTE_GLOBAL_SLACK;
use super::operand::GlobalSlot;
use super::program::{Cleaner, DEF_TYPE_MASK, GLOBAL_POINTER_BIT};
use crate::exec::function_at;
use crate::machine::Machine;
use crate::ops::ONE;

/// `MAX_PROGS`: the most programs one virtual machine runs, the first included.
pub const FTE_MAX_PROGS: usize = 64;

/// The bits of a function value that say which of the programs it is in (FTEVM-15.2).
const PROGS_INDEX: u32 = 0xFF00_0000;

/// How far up those bits are.
const PROGS_SHIFT: u32 = 24;

/// `DEF_SHARED`, `(1<<14)`: a global that the programs have in common (FTEVM-24.6).
const DEF_SHARED: u32 = 1 << 14;

/// Bytes in a slot.
const SLOT_BYTES: u32 = 4;

/// The first slot after the parameters and the result, which every program has of its own.
const OWN_SLOTS: i32 = super::fault::RESERVED_OFS;

/// `progsnum_t`: which of a virtual machine's programs, the first one being 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProgramNumber(u8);

impl fmt::Display for ProgramNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl ProgramNumber {
    /// The program that the virtual machine was made for.
    pub const FIRST: Self = Self(0);

    /// The program that the function `function` is in.
    #[must_use]
    pub const fn of_function(function: i32) -> Self {
        let [_, _, _, program] = function.to_le_bytes();
        Self(program)
    }

    /// The number that the function `function` has in its program, 0 for none.
    #[must_use]
    pub const fn index_of(function: i32) -> i32 {
        (function.cast_unsigned() & !PROGS_INDEX).cast_signed()
    }

    /// The program `number`; `None` for a number that no program can have.
    #[must_use]
    pub fn new(number: i32) -> Option<Self> {
        let index = usize::try_from(number).ok()?;
        u8::try_from(index)
            .ok()
            .filter(|_| index < FTE_MAX_PROGS)
            .map(Self)
    }

    /// The number as a program has it.
    #[must_use]
    pub fn as_f32(self) -> f32 {
        f32::from(self.0)
    }

    /// Where the program is among the added ones; `None` for the first.
    fn added(self) -> Option<usize> {
        usize::from(self.0).checked_sub(1)
    }

    /// This program's own function `function` as all the programs name it.
    pub(super) fn function(self, function: i32) -> i32 {
        let bits = u32::from(self.0).wrapping_shl(PROGS_SHIFT);
        (function.cast_unsigned() | bits).cast_signed()
    }
}

/// Which programs a name is looked for in (FTEBI-19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InProgram {
    /// This one.
    Number(ProgramNumber),
    /// `PR_ANY`: the first that has the name.
    First,
    /// `PR_ANYBACK`: the last that has the name.
    Last,
}

/// Whether an added program may give the entities more fields (FTEVM-24.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FieldRoom {
    /// It may, for there are no entities yet.
    Open,
    /// It may not.
    #[default]
    Full,
}

/// A program to add.
#[derive(Clone, Copy, Debug)]
pub struct NewProgram<'a, 'p> {
    /// The name of its file, which a message names it by.
    pub name: &'a str,
    /// The program.
    pub progs: &'a Progs<'p>,
    /// Whether it may give the entities more fields.
    pub room: FieldRoom,
}

/// Why a program could not be added (FTEVM-24.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddError {
    /// There are as many programs as there may be, or no room in memory for one more.
    Full,
    /// It has no strings in its globals.
    StringStripped,
    /// It calls a function of another program and does not say which global holds it.
    NoDefinition {
        /// The program's name.
        program: String,
        /// The function's.
        function: Vec<u8>,
    },
    /// A function that it calls is in no program (FTEVM-24.5).
    NoFunction(Vec<u8>),
    /// It has more fields than there is room for.
    TooManyFields,
    /// A global names a field that it does not have.
    Fit(NoSuchField),
    /// The entities cannot have as many fields.
    Layout(LayoutError),
}

impl AddError {
    /// Whether FTE stops the game for it; for the others it goes on without the program.
    #[must_use]
    pub const fn stops_the_game(&self) -> bool {
        match self {
            Self::Full | Self::StringStripped | Self::NoDefinition { .. } => false,
            Self::NoFunction(_) | Self::TooManyFields | Self::Fit(_) | Self::Layout(_) => true,
        }
    }
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => f.write_str("There is no room for another program\n"),
            Self::StringStripped => f.write_str(
                "You are trying to load a string-stripped progs as an addon.\nThis behaviour is \
                 not supported. Try removing some optimizations.",
            ),
            Self::NoDefinition { program, function } => writeln!(
                f,
                "\"{program}\" requires the external function \"{}\", but the definition was \
                 stripped",
                String::from_utf8_lossy(function)
            ),
            Self::NoFunction(name) => write!(
                f,
                "Runtime-linked function {} was not found in existing progs",
                String::from_utf8_lossy(name)
            ),
            Self::TooManyFields => {
                f.write_str("Allocated too many additional fields after ents were inited.")
            }
            Self::Fit(error) => write!(f, "QCLIB: {error}"),
            Self::Layout(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for AddError {}

impl From<NoSuchField> for AddError {
    fn from(error: NoSuchField) -> Self {
        Self::Fit(error)
    }
}

impl From<LayoutError> for AddError {
    fn from(error: LayoutError) -> Self {
        Self::Layout(error)
    }
}

/// A program that has been added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    /// Its number.
    pub number: ProgramNumber,
    /// What FTE says about it on the console.
    pub warnings: Vec<Vec<u8>>,
}

/// One of the globals that the programs have in common, `sharedvar_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Share {
    first: u32,
    slots: u32,
}

/// An added program where the machine keeps it, `progstate_t`.
#[derive(Clone, Debug)]
struct AddedProgram {
    /// The name of its file.
    name: String,
    /// `crc`, which names the definitions it was compiled with.
    crc: i32,
    /// The machine's slot for the program's global 0.
    first_slot: i32,
    /// The globals it has.
    numglobals: usize,
    /// Its string table, which a pointer may write to, with the zeros after it.
    strings: Vec<u8>,
    /// The address of its strings.
    strings_at: u32,
    /// The address of its globals.
    globals_at: u32,
    /// Its functions, whose statements, globals and names are the machine's.
    functions: Arc<[Function]>,
    /// The definitions of its globals, whose slots and names are the machine's.
    global_defs: Arc<[Def]>,
    /// The place of the first function and of the first global of each name.
    names: Arc<Names>,
}

/// Where a program has the functions and globals of each name. The first of each is none.
#[derive(Debug, Default)]
struct Names {
    functions: HashMap<Vec<u8>, usize>,
    globals: HashMap<Vec<u8>, usize>,
}

impl Names {
    fn of(progs: &Progs<'_>) -> Self {
        let mut names = Self::default();
        let text = |s_name| progs.string(s_name).unwrap_or_default().to_vec();
        for (place, function) in progs.functions().iter().enumerate().skip(1) {
            names
                .functions
                .entry(text(function.s_name))
                .or_insert(place);
        }
        for (place, def) in progs.global_defs().iter().enumerate().skip(1) {
            names.globals.entry(text(def.s_name)).or_insert(place);
        }
        names
    }
}

impl AddedProgram {
    /// The machine's slot for the program's global `slot`.
    const fn slot(&self, slot: i32) -> i32 {
        moved(slot, self.first_slot)
    }

    /// The slots it has, those after its last global included.
    fn slots(&self) -> usize {
        self.numglobals.saturating_add(FTE_GLOBAL_SLACK)
    }

    /// One past its last address.
    fn end(&self) -> Option<u32> {
        let slots = u32::try_from(self.slots()).ok()?;
        slots.checked_mul(SLOT_BYTES)?.checked_add(self.globals_at)
    }

    /// The address of the string at `offset` of the program's, 0 for its string 0.
    const fn string(&self, offset: i32) -> i32 {
        if offset == 0 {
            0
        } else {
            offset.wrapping_add(self.strings_at.cast_signed())
        }
    }

    /// Changes the globals that hold strings, functions and addresses to name what they are now:
    /// `globals` are the program's own (FTEVM-24.3).
    fn move_values(
        &self,
        progs: &Progs<'_>,
        number: ProgramNumber,
        globals: &mut [Slot],
        warnings: &mut Vec<Vec<u8>>,
    ) -> Result<(), AddError> {
        let strings = u32::try_from(progs.strings().len()).unwrap_or(u32::MAX);
        let mut has_strings = false;
        let mut done = BTreeSet::new();
        for def in progs.global_defs().iter() {
            let slot = usize::try_from(def.ofs).ok();
            let Some(value) = slot.and_then(|slot| globals.get_mut(slot)) else {
                continue;
            };
            let kind = def_type(&def).etype();
            match kind {
                Some(Etype::String | Etype::Pointer | Etype::Function) => {}
                Some(Etype::Void | Etype::Float | Etype::Vector | Etype::Entity | Etype::Field)
                | None => continue,
            }
            if value.bits() == 0 || !done.insert(def.ofs) {
                continue;
            }
            if kind == Some(Etype::Function) {
                *value = Slot::from_i32(number.function(value.as_i32()));
            } else if kind == Some(Etype::Pointer) && value.bits() & GLOBAL_POINTER_BIT != 0 {
                let within = value.bits() & !GLOBAL_POINTER_BIT;
                *value = Slot::from_bits(within.wrapping_add(self.globals_at));
            } else if value.bits() >= strings {
                let name = String::from_utf8_lossy(progs.string(def.s_name).unwrap_or_default());
                warnings.push(
                    format!(
                        "PR_LoadProgs: invalid string value ({:x} >= {strings:x}) in '{name}'\n",
                        value.bits()
                    )
                    .into_bytes(),
                );
            } else {
                *value = Slot::from_i32(self.string(value.as_i32()));
                has_strings = true;
            }
        }
        if has_strings {
            Ok(())
        } else {
            Err(AddError::StringStripped)
        }
    }
}

/// Slot `slot` of a program whose globals start at `first`: the parameters and the result are the
/// first program's.
const fn moved(slot: i32, first: i32) -> i32 {
    if slot < OWN_SLOTS && slot >= 0 {
        slot
    } else {
        slot.wrapping_add(first)
    }
}

/// Where the byte at an address of an added program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AddedPlace {
    /// Bytes of the string table of the program, from this offset in it.
    Strings(ProgramNumber, usize),
    /// A slot of the machine's globals.
    Global(usize),
}

/// The programs added to a virtual machine.
#[derive(Clone, Debug, Default)]
pub(crate) struct AddedPrograms {
    programs: Vec<AddedProgram>,
    /// `prinst.shares`.
    shares: Vec<Share>,
    /// The fields that they gave the entities, by name.
    fields: Vec<(Vec<u8>, Def)>,
}

impl AddedPrograms {
    /// Registers the globals of `progs` that it shares with the others by their type.
    pub(super) fn share(&mut self, progs: &Progs<'_>) {
        for def in progs.global_defs().iter() {
            if def.type_bits & DEF_SHARED == 0 {
                continue;
            }
            let slots = def_type(&def).etype().map_or(1, Etype::slot_count);
            self.add_shared(def.ofs, u32::try_from(slots).unwrap_or(1));
        }
    }

    /// `QC_AddSharedVar`.
    fn add_shared(&mut self, first: u32, slots: u32) {
        let known = self
            .shares
            .iter_mut()
            .find(|share| share.first == first || share.end() == first);
        match known {
            Some(share) if share.end() == first => {
                share.slots = share.slots.saturating_add(slots);
            }
            Some(_) => {}
            None => self.shares.push(Share { first, slots }),
        }
    }

    fn get(&self, number: ProgramNumber) -> Option<&AddedProgram> {
        self.programs.get(number.added()?)
    }

    /// The numbers of the added programs.
    fn numbers(&self) -> impl DoubleEndedIterator<Item = ProgramNumber> + use<> {
        let last = u8::try_from(self.programs.len()).unwrap_or(u8::MAX);
        (1..=last).map(ProgramNumber)
    }

    /// The function that the added programs name `function`.
    fn function(&self, function: i32) -> Option<Function> {
        let program = self.get(ProgramNumber::of_function(function))?;
        let index = usize::try_from(function.cast_unsigned() & !PROGS_INDEX).ok()?;
        // Function 0 is no function.
        program.functions.get(index).filter(|_| index > 0).copied()
    }

    /// What is at `offset` bytes after the first address of the added programs.
    pub(super) fn place(&self, offset: usize) -> Option<AddedPlace> {
        let address = u32::try_from(offset).ok()?.checked_add(FTE_ADDED)?;
        let after = self
            .programs
            .partition_point(|program| program.strings_at <= address);
        // The number of an added program is one more than its place.
        let number = ProgramNumber(u8::try_from(after).ok()?);
        let program = self.get(number)?;
        let Some(within) = address.checked_sub(program.globals_at) else {
            let within = address.checked_sub(program.strings_at)?;
            return Some(AddedPlace::Strings(number, usize::try_from(within).ok()?));
        };
        let slot = usize::try_from(within.checked_div(SLOT_BYTES)?).ok()?;
        (slot < program.slots()).then_some(())?;
        let first = usize::try_from(program.first_slot).ok()?;
        Some(AddedPlace::Global(first.checked_add(slot)?))
    }

    /// The strings of added program `number`.
    pub(super) fn strings(&self, number: ProgramNumber) -> Option<&[u8]> {
        Some(&self.get(number)?.strings)
    }

    /// The same, to write to.
    pub(super) fn strings_mut(&mut self, number: ProgramNumber) -> Option<&mut Vec<u8>> {
        Some(&mut self.programs.get_mut(number.added()?)?.strings)
    }

    /// Every string table there is.
    pub(super) fn string_tables(&self) -> impl Iterator<Item = &[u8]> {
        self.programs.iter().map(|program| &*program.strings)
    }

    /// One past the last address of the added programs; `None` when there are none.
    pub(super) fn end(&self) -> Option<u32> {
        self.programs.last()?.end()
    }
}

impl Share {
    const fn end(self) -> u32 {
        self.first.saturating_add(self.slots)
    }
}

/// The type of `def` without its flags.
fn def_type(def: &Def) -> DefType {
    let number = def.type_bits & DEF_TYPE_MASK;
    DefType::from_number(u16::try_from(number).unwrap_or(0))
}

/// `gd16[i].type &= ~DEF_SHARED;`: `def` as it is once the globals in common are known.
const fn unshared(def: Def) -> Def {
    Def {
        type_bits: def.type_bits & !DEF_SHARED,
        ..def
    }
}

/// The bytes that a part of a program's memory of `bytes` takes up, `(srcsize+pad + 4)&~3`
/// (FTEVM-2.1).
fn extended(bytes: u32) -> Option<u32> {
    bytes
        .checked_add(SLOT_BYTES)?
        .checked_sub(bytes.checked_rem(SLOT_BYTES)?)
}

impl Machine {
    /// Whether there is a program `number`.
    #[must_use]
    pub fn has_program(&self, number: ProgramNumber) -> bool {
        let added = self
            .fte
            .as_deref()
            .map_or(0, |fte| fte.programs.programs.len());
        usize::from(number.0) <= added
    }

    /// The programs that were added, in order: each one's number, the name of its file and its
    /// `crc`.
    pub fn added_programs(&self) -> impl Iterator<Item = (ProgramNumber, &str, i32)> {
        let programs = self.fte.as_deref().map(|fte| &*fte.programs.programs);
        let programs = (1..).map(ProgramNumber).zip(programs.unwrap_or_default());
        programs.map(|(number, program)| (number, &*program.name, program.crc))
    }

    /// The function that the programs name `function`: the program's number in the top byte, and
    /// the function's in that program (FTEVM-15.2). `progs` is the first program.
    #[must_use]
    pub fn function(&self, progs: &Progs<'_>, function: i32) -> Option<Function> {
        if ProgramNumber::of_function(function) == ProgramNumber::FIRST {
            return function_at(progs, function);
        }
        self.fte.as_deref()?.programs.function(function)
    }

    /// The functions of program `number`, as [`Machine::function`] gives them.
    #[must_use]
    pub fn functions(&self, progs: &Progs<'_>, number: ProgramNumber) -> Vec<Function> {
        if number == ProgramNumber::FIRST {
            return progs.functions().iter().collect();
        }
        let added = self.fte.as_deref();
        added
            .and_then(|fte| fte.programs.get(number))
            .map_or_default(|program| program.functions.to_vec())
    }

    /// The name of that function, and `None` when there is none.
    #[must_use]
    pub fn function_name(&self, progs: &Progs<'_>, function: i32) -> Option<Vec<u8>> {
        let function = self.function(progs, function)?;
        self.string(progs, function.s_name)
            .map(|name| name.into_owned())
    }

    /// The number of every program there is, in order.
    #[must_use]
    pub fn programs(&self) -> Vec<ProgramNumber> {
        let added = self.fte.as_deref().map(|fte| fte.programs.numbers());
        core::iter::once(ProgramNumber::FIRST)
            .chain(added.into_iter().flatten())
            .collect()
    }

    /// The numbers of the programs that `within` is about, in the order they are looked through.
    fn programs_in(&self, within: InProgram) -> Vec<ProgramNumber> {
        let mut all = self.programs();
        match within {
            InProgram::Number(number) => all.retain(|other| *other == number),
            InProgram::First => {}
            InProgram::Last => all.reverse(),
        }
        all
    }

    /// The definitions of the globals of program `number`, whose slots and names are the
    /// machine's.
    #[must_use]
    pub fn global_defs(&self, progs: &Progs<'_>, number: ProgramNumber) -> Vec<Def> {
        if number == ProgramNumber::FIRST {
            return progs.global_defs().iter().map(unshared).collect();
        }
        self.fte
            .as_deref()
            .and_then(|fte| fte.programs.get(number))
            .map_or_default(|program| program.global_defs.to_vec())
    }

    /// `PR_FindGlobal`: the global `name` of the programs `within`. Its slot is the machine's.
    #[must_use]
    pub fn find_global(&self, progs: &Progs<'_>, name: &[u8], within: InProgram) -> Option<Def> {
        self.programs_in(within).into_iter().find_map(|number| {
            if number == ProgramNumber::FIRST {
                return progs.ed_find_global(name).map(unshared);
            }
            let program = self.fte.as_deref()?.programs.get(number)?;
            let place = program.names.globals.get(name)?;
            program.global_defs.get(*place).copied()
        })
    }

    /// Whether the string `value` of the programs is `name`.
    fn is_named(&self, progs: &Progs<'_>, value: i32, name: &[u8]) -> bool {
        self.string(progs, value).is_some_and(|text| *text == *name)
    }

    /// `ED_FindFunction`: the function `name` of the programs `within`, as the programs name it.
    #[must_use]
    pub fn function_index(&self, progs: &Progs<'_>, name: &[u8], within: InProgram) -> Option<i32> {
        self.programs_in(within).into_iter().find_map(|number| {
            let index = if number == ProgramNumber::FIRST {
                // The first function is no function.
                progs
                    .find_function_index(name)
                    .filter(|index| *index != 0)?
            } else {
                let program = self.fte.as_deref()?.programs.get(number)?;
                *program.names.functions.get(name)?
            };
            Some(number.function(i32::try_from(index).ok()?))
        })
    }

    /// `PR_FindFunc`: what a program calls to run the function `name` of the programs `within`
    /// (FTEBI-19.1). The global of that name may hold another function by now, or none.
    #[must_use]
    pub fn find_function(&self, progs: &Progs<'_>, name: &[u8], within: InProgram) -> Option<i32> {
        let function = self.function_index(progs, name, within)?;
        let number = ProgramNumber::of_function(function);
        let is_function = |def: &Def| def_type(def).etype() == Some(Etype::Function);
        // The first global of the name is the function's in every program that a compiler writes.
        let global = self.find_global(progs, name, InProgram::Number(number));
        let global = global.filter(is_function).or_else(|| {
            let mut defs = self.global_defs(progs, number).into_iter();
            defs.find(|def| is_function(def) && self.is_named(progs, def.s_name, name))
        });
        let Some(global) = global else {
            return Some(function);
        };
        let value = self.global(i32::try_from(global.ofs).ok()?).ok()?;
        Some(value.as_i32()).filter(|function| *function != 0)
    }

    /// The field `name` that every entity has, from any of the programs (FTEVM-24.4).
    #[must_use]
    pub fn find_field(&self, progs: &Progs<'_>, name: &[u8]) -> Option<Def> {
        progs.ed_find_field(name).or_else(|| {
            let fields = &self.fte.as_deref()?.programs.fields;
            let (_, def) = fields.iter().find(|(field, _)| field == name)?;
            Some(*def)
        })
    }

    /// The field at slot `ofs` of an entity, from any of the programs. Its name is the machine's.
    #[must_use]
    pub fn field_at(&self, progs: &Progs<'_>, ofs: u32) -> Option<Def> {
        progs.ed_field_at_ofs(ofs).or_else(|| {
            let mut fields = self.added_fields().map(|(_, def)| def);
            fields.find(|def| def.ofs == ofs)
        })
    }

    /// The name of the field at slot `ofs` of an entity.
    #[must_use]
    pub fn field_name(&self, progs: &Progs<'_>, ofs: i32) -> Option<Vec<u8>> {
        let def = self.field_at(progs, u32::try_from(ofs).ok()?)?;
        Some(self.string(progs, def.s_name)?.into_owned())
    }

    /// The definitions of the fields that every entity has: the first program's, and then those that
    /// the added ones gave them. Their names are the machine's.
    #[must_use]
    pub fn field_defs(&self, progs: &Progs<'_>) -> Vec<Def> {
        let added = self.added_fields().map(|(_, def)| def);
        progs.field_defs().iter().chain(added).collect()
    }

    /// The fields that the added programs gave the entities, with their names.
    pub fn added_fields(&self) -> impl Iterator<Item = (&[u8], Def)> {
        let fields = self.fte.as_deref().map(|fte| &*fte.programs.fields);
        fields
            .unwrap_or_default()
            .iter()
            .map(|(name, def)| (&**name, *def))
    }

    /// The slots of the machine's globals that are the globals of the program that runs, and how
    /// far its global 0 is from the machine's.
    pub(super) fn own_globals(&self) -> (i32, usize) {
        let program = self
            .fte
            .as_deref()
            .and_then(|fte| fte.programs.get(ProgramNumber::of_function(self.xfunction)));
        program.map_or_else(
            || (0, self.globals().len()),
            |program| (program.first_slot, program.numglobals),
        )
    }

    /// The definition of slot `slot` of the machine's globals in the program that runs.
    pub(super) fn global_at(&self, progs: &Progs<'_>, slot: GlobalSlot) -> Option<Def> {
        let ofs = u32::try_from(slot.number()).ok()?;
        let number = ProgramNumber::of_function(self.xfunction);
        match self.fte.as_deref()?.programs.get(number) {
            None => progs.ed_global_at_ofs(ofs).map(unshared),
            Some(program) => program
                .global_defs
                .iter()
                .find(|def| def.ofs == ofs)
                .copied(),
        }
    }

    /// The number that the program that runs has for slot `slot` of the machine's globals.
    pub(super) fn in_program(&self, slot: GlobalSlot) -> i32 {
        let (first, _) = self.own_globals();
        let slot = slot.number();
        if slot >= first {
            slot.saturating_sub(first)
        } else {
            slot
        }
    }

    /// The machine's slot for global `slot` of the program that runs.
    pub(super) fn own_slot(&self, slot: GlobalSlot) -> GlobalSlot {
        let (first, _) = self.own_globals();
        GlobalSlot::new(moved(slot.number(), first))
    }

    /// The address of slot `slot` of the machine's globals, which may be past the last one of the
    /// first program (FTEVM-3.8).
    pub(super) fn slot_address(&self, globals: u32, slot: GlobalSlot) -> i64 {
        let slot = slot.number();
        let programs = self.fte.as_deref().map(|fte| &*fte.programs.programs);
        let added = programs
            .unwrap_or_default()
            .iter()
            .rfind(|program| program.first_slot <= slot);
        let (first, at) = added.map_or((0, globals), |program| {
            (program.first_slot, program.globals_at)
        });
        i64::from(slot)
            .saturating_sub(i64::from(first))
            .saturating_mul(i64::from(SLOT_BYTES))
            .saturating_add(i64::from(at))
    }

    /// `PR_SwitchProgsParms`: program `to` runs after `from`, with the globals that the programs
    /// share as `from` left them (FTEVM-24.6).
    pub(super) fn switch_programs(&mut self, from: ProgramNumber, to: ProgramNumber) {
        let Some(fte) = self.fte.as_deref() else {
            return;
        };
        if from == to || fte.programs.shares.is_empty() {
            return;
        }
        // The slot of a program's first global, and how many it has.
        let place = |number| match fte.programs.get(number) {
            Some(program) => (program.first_slot, program.slots()),
            None => {
                let next = fte.programs.programs.first().map(|next| next.first_slot);
                (
                    0,
                    next.and_then(|next| usize::try_from(next).ok())
                        .unwrap_or(0),
                )
            }
        };
        let ((old, old_slots), (new, new_slots)) = (place(from), place(to));
        let common = i32::try_from(old_slots.min(new_slots)).unwrap_or(i32::MAX);
        let copies: Vec<(i32, Slot)> = fte
            .programs
            .shares
            .iter()
            .flat_map(|share| share.first..share.end())
            .filter_map(|slot| i32::try_from(slot).ok())
            // A program with fewer globals does not have them all.
            .filter(|slot| (OWN_SLOTS..common).contains(slot))
            .filter_map(|slot| Some((moved(slot, new), self.global(moved(slot, old)).ok()?)))
            .collect();
        for (slot, value) in copies {
            // Both programs have the slot.
            let _written = self.set_global(slot, value);
        }
    }

    /// `AddSharedVar`: every program has the first's global `def` in common, whatever it calls
    /// it (FTEVM-24.6).
    pub fn share_global(&mut self, def: &Def) {
        if let Some(fte) = self.fte.as_deref_mut() {
            fte.programs.add_shared(def.ofs, 1);
        }
    }

    /// `PR_LoadProgs`: adds the program `new` to the machine that runs `progs` (FTEVM-24).
    /// `find` gives the builtin of a name, for the functions it declares as builtin 0.
    ///
    /// # Errors
    ///
    /// [`AddError`], and then the machine is as it was.
    pub fn add_program(
        &mut self,
        progs: &Progs<'_>,
        new: NewProgram<'_, '_>,
        find: impl FnMut(&[u8]) -> Option<u32>,
    ) -> Result<Added, AddError> {
        let NewProgram {
            name,
            progs: added,
            room,
        } = new;
        let fte = self.fte.as_deref().ok_or(AddError::Full)?;
        let number = fte.programs.programs.len().saturating_add(1);
        let number = i32::try_from(number).ok().and_then(ProgramNumber::new);
        let number = number.ok_or(AddError::Full)?;
        let program = self.placed(name, added).ok_or(AddError::Full)?;

        let mut fields = Fields::of_program(
            progs,
            fte.programs
                .fields
                .iter()
                .map(|(name, def)| (&**name, *def)),
        );
        let known = fields.iter().count();
        let mut globals: Vec<Slot> = added.globals().iter().collect();
        fields.fit(added, &mut globals)?;
        let mut warnings = fields.take_warnings();
        program.move_values(added, number, &mut globals, &mut warnings)?;

        let new_fields: Vec<(Vec<u8>, Def)> = fields
            .iter()
            .skip(known)
            .map(|(name, kind, slot)| {
                let is_it = |def: &Def| added.string(def.s_name) == Some(name);
                let named = added.field_defs().iter().find(is_it);
                let def = Def {
                    type_bits: u32::from(kind.number()),
                    ofs: slot,
                    s_name: named.map_or(0, |def| program.string(def.s_name)),
                };
                (name.to_vec(), def)
            })
            .collect();

        let slack = self.globals.len().saturating_add(globals.len());
        let slack = slack.saturating_add(FTE_GLOBAL_SLACK);
        let before = self.globals.len();
        self.globals.extend(globals);
        self.globals.resize(slack, Slot::ZERO);
        let linked = self
            .link(progs, new, &program)
            .and_then(|missing| self.make_room(&fields, room).map(|()| missing));
        match linked {
            Ok(missing) => warnings.extend(missing.into_iter().map(|function| {
                let function = String::from_utf8_lossy(&function);
                format!(
                    "Warning: Runtime-linked function {function} could not be found (loading \
                     {name})\n"
                )
                .into_bytes()
            })),
            Err(error) => {
                self.globals.truncate(before);
                return Err(error);
            }
        }

        let first_slot = program.first_slot;
        let memory = self.edicts.layout().fte_memory().copied();
        if let Some(fte) = self.fte.as_deref_mut() {
            let first = first_slot;
            let statements = Cleaner::of(added)
                .statements(added)
                .map(|st| st.moved(|slot| moved(slot, first)));
            fte.statements = fte.statements.iter().copied().chain(statements).collect();
            fte.name_builtins(number, added, find);
            fte.programs.share(added);
            fte.programs.fields.extend(new_fields);
            fte.programs.programs.push(program);
            if let Some(memory) = memory {
                fte.memory = memory;
            }
        }
        for (name, value) in [
            (&b"thisprogs"[..], Slot::from_f32(number.as_f32())),
            (b"__ext__fasttrackarrays", ONE),
        ] {
            let def = self.find_global(progs, name, InProgram::Number(number));
            if let Some(slot) = def.and_then(|def| i32::try_from(def.ofs).ok()) {
                // The loader checks where a global is.
                let _written = self.set_global(slot, value);
            }
        }
        Ok(Added { number, warnings })
    }

    /// Gives every entity as many slots as `fields` take, when `room` says there is some.
    fn make_room(&mut self, fields: &Fields, room: FieldRoom) -> Result<(), AddError> {
        let end = usize::try_from(fields.end()).unwrap_or(usize::MAX);
        if end <= self.edicts.layout().entityfields() {
            return Ok(());
        }
        match room {
            FieldRoom::Open => Ok(self.edicts.add_fields(end)?),
            FieldRoom::Full => Err(AddError::TooManyFields),
        }
    }

    /// `added` where its parts will be: after everything there is.
    fn placed(&self, name: &str, added: &Progs<'_>) -> Option<AddedProgram> {
        let fte = self.fte.as_deref()?;
        let strings_at = fte.programs.end().unwrap_or(FTE_ADDED);
        let mut strings = added.strings().to_vec();
        let taken = extended(u32::try_from(strings.len()).ok()?)?;
        strings.resize(usize::try_from(taken).ok()?, 0);
        let first_slot = i32::try_from(self.globals.len()).ok()?;
        let first_statement = i32::try_from(fte.statements.len()).ok()?;
        let to_address = |offset: i32| offset.wrapping_add(strings_at.cast_signed());
        let functions = added.functions().iter().map(|function| Function {
            first_statement: if function.first_statement > 0 {
                function.first_statement.wrapping_add(first_statement)
            } else {
                function.first_statement
            },
            parm_start: moved(function.parm_start, first_slot),
            s_name: to_address(function.s_name),
            s_file: to_address(function.s_file),
            ..function
        });
        let global_defs = added.global_defs().iter().map(|def| Def {
            ofs: i32::try_from(def.ofs)
                .map_or(u32::MAX, |slot| moved(slot, first_slot).cast_unsigned()),
            s_name: to_address(def.s_name),
            ..unshared(def)
        });
        let program = AddedProgram {
            name: name.to_owned(),
            crc: added.header().crc,
            first_slot,
            numglobals: added.globals().len(),
            strings,
            strings_at,
            globals_at: strings_at.checked_add(taken)?,
            functions: functions.collect(),
            global_defs: global_defs.collect(),
            names: Arc::new(Names::of(added)),
        };
        // No address is a temporary string's (FTEVM-2.6).
        (program.end()? < FTE_ADDRESS_END).then_some(program)
    }

    /// Gives each function that `new` calls and does not have the one of that name in another
    /// program, and gives the names of those that no program has (FTEVM-24.5).
    fn link(
        &mut self,
        progs: &Progs<'_>,
        new: NewProgram<'_, '_>,
        program: &AddedProgram,
    ) -> Result<Vec<Vec<u8>>, AddError> {
        let added = new.progs;
        let mut missing = Vec::new();
        for name in added.bodyless_functions() {
            let def = added
                .ed_find_global(name)
                .ok_or_else(|| AddError::NoDefinition {
                    program: new.name.to_owned(),
                    function: name.to_vec(),
                })?;
            let found = self.find_function(progs, name, InProgram::First);
            if found.is_none() {
                match added.format() {
                    Format::Fte32 | Format::Uhexen2 => {
                        return Err(AddError::NoFunction(name.to_vec()));
                    }
                    Format::V6 | Format::Fte16 => missing.push(name.to_vec()),
                }
            }
            let slot = i32::try_from(def.ofs).map_or(-1, |slot| program.slot(slot));
            // The loader checks where a global is.
            let _written = self.set_global(slot, Slot::from_i32(found.unwrap_or(0)));
        }
        Ok(missing)
    }
}
