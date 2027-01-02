// SPDX-License-Identifier: GPL-3.0-or-later

//! What a program that is added becomes in the machine, from programs that no compiler writes.

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap fails the test"
)]

use qc_edict::{EdictCapacity, FTE_ADDED};
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_progs::{Def, Engine, Function, Game, GameProfile, Progs, ProgsFile, ReadOptions, write};
use qc_types::{Etype, Slot};

use super::{Added, AddedPlace, DEF_SHARED, FieldRoom, InProgram, NewProgram, ProgramNumber};
use crate::fte::operand::GlobalSlot;
use crate::fte::program::GLOBAL_POINTER_BIT;
use crate::fte::text::StringValue;
use crate::machine::Machine;

/// The first global that is not a parameter or a return value.
const FIRST: u32 = 28;
/// One past the globals that the engine has in Quake's programs.
const SYSTEM_END: u32 = 92;
/// The slots of an entity's fields that it has.
const SYSTEM_FIELDS: i32 = 105;
/// Where the name of the source file is in the strings.
const FILE: i32 = 1;
const ADDED: InProgram = InProgram::Number(ProgramNumber(1));

/// A program: its globals with their slots, types and values, its functions and its fields.
#[derive(Default)]
struct Spec<'a> {
    globals: &'a [(&'a str, u32, u32, u32)],
    functions: &'a [&'a str],
    fields: &'a [&'a str],
}

/// The number of the type of a global.
fn kind(etype: Etype) -> u32 {
    u32::from(qc_types::DefType::Known(etype).number())
}

impl Spec<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut file = ProgsFile {
            strings: b"\0test.qc\0".to_vec(),
            entityfields: SYSTEM_FIELDS,
            ..ProgsFile::default()
        };
        let mut text = |name: &str| {
            let offset = i32::try_from(file.strings.len()).unwrap();
            file.strings.extend_from_slice(name.as_bytes());
            file.strings.push(0);
            offset
        };
        // A program with no string in its globals is refused.
        let held = text("held");
        let slots = self.globals.iter().map(|(_, slot, ..)| *slot);
        let last = slots.max().unwrap_or(FIRST).max(SYSTEM_END);
        let mut globals = vec![Slot::ZERO; usize::try_from(last + 1).unwrap()];
        let mut defs = vec![Def::default()];
        let held = ("held", last, kind(Etype::String), held.cast_unsigned());
        for (name, slot, type_bits, value) in self.globals.iter().copied().chain([held]) {
            defs.push(Def {
                type_bits,
                ofs: slot,
                s_name: text(name),
            });
            globals[usize::try_from(slot).unwrap()] = Slot::from_bits(value);
        }
        let functions = self.functions.iter().map(|name| Function {
            first_statement: -1,
            s_name: text(name),
            s_file: FILE,
            ..Function::default()
        });
        let functions = core::iter::once(Function::default())
            .chain(functions)
            .collect();
        let fields = (1..).zip(self.fields).map(|(ofs, name)| Def {
            type_bits: kind(Etype::Float),
            ofs,
            s_name: text(name),
        });
        let fields = core::iter::once(Def::default()).chain(fields).collect();
        file.functions = functions;
        file.field_defs = fields;
        file.globals = globals;
        file.global_defs = defs;
        write(&file).unwrap()
    }
}

/// A machine that runs a program with nothing in it, to which `spec` is added.
fn machine_with(spec: &Spec<'_>) -> (Machine, &'static Progs<'static>, Added) {
    let first = Spec {
        functions: &["first"],
        ..Spec::default()
    };
    let (mut machine, progs) = machine_of(&first);
    let added = add(&mut machine, progs, spec);
    (machine, progs, added)
}

/// The program `spec`, for as long as the tests last.
fn program_of(spec: &Spec<'_>) -> &'static Progs<'static> {
    let bytes = Box::leak(spec.bytes().into_boxed_slice());
    Box::leak(Box::new(
        Progs::read_with(bytes, ReadOptions::UNCHECKED).unwrap(),
    ))
}

fn machine_of(spec: &Spec<'_>) -> (Machine, &'static Progs<'static>) {
    let progs = program_of(spec);
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
    let capacity = EdictCapacity::at_least_ids(LIMIT_MAX_EDICTS);
    let machine = Machine::with_profile(progs, 1, capacity, profile).unwrap();
    (machine, progs)
}

fn add(machine: &mut Machine, progs: &Progs<'_>, spec: &Spec<'_>) -> Added {
    let new = NewProgram {
        name: "more.dat",
        progs: program_of(spec),
        room: FieldRoom::Open,
    };
    machine.add_program(progs, new, |_| None).unwrap()
}

/// What global `name` of the added program holds.
fn value_of(machine: &Machine, progs: &Progs<'_>, name: &[u8]) -> Slot {
    let def = machine.find_global(progs, name, ADDED).unwrap();
    machine.global(i32::try_from(def.ofs).unwrap()).unwrap()
}

// spec FTEVM-24.3: a function gets the number of its program, and an address the place of its
// string or its global. A value of 0 stays 0, and one that two definitions have is changed once.
#[test]
fn a_value_names_the_programs_own_things() {
    let number = 0x40A0_0000;
    let (machine, progs, added) = machine_with(&Spec {
        globals: &[
            ("number", FIRST, kind(Etype::Float), number),
            ("no_call", 29, kind(Etype::Function), 0),
            ("call", 30, kind(Etype::Function), 1),
            ("text", 31, kind(Etype::String), FILE.cast_unsigned()),
            ("same_text", 31, kind(Etype::String), FILE.cast_unsigned()),
            ("to_text", 32, kind(Etype::Pointer), FILE.cast_unsigned()),
            (
                "to_number",
                33,
                kind(Etype::Pointer),
                GLOBAL_POINTER_BIT | (FIRST * 4),
            ),
            ("bad_text", 34, kind(Etype::String), GLOBAL_POINTER_BIT | 4),
        ],
        functions: &["run"],
        ..Spec::default()
    });
    let value = |name: &[u8]| value_of(&machine, progs, name);
    assert_eq!(value(b"no_call").bits(), 0);
    assert_eq!(value(b"call").bits(), 0x0100_0001);
    assert_eq!(value(b"number").bits(), number);
    for name in [&b"text"[..], b"same_text", b"to_text"] {
        let text = machine.string(progs, value(name).as_i32()).unwrap();
        assert_eq!(&*text, b"test.qc");
    }
    let read = machine.read_memory(value(b"to_number").bits(), 4).unwrap();
    assert_eq!(read, number.to_le_bytes());
    // The first program's slot of that number is another.
    assert_ne!(machine.global(28).unwrap().bits(), number);
    assert_eq!(value(b"bad_text").bits(), GLOBAL_POINTER_BIT | 4);
    let warnings = added.warnings.concat();
    let warnings = String::from_utf8(warnings).unwrap();
    assert!(
        warnings.starts_with("PR_LoadProgs: invalid string value (80000004 >= "),
        "{warnings}"
    );
    assert!(warnings.ends_with(") in 'bad_text'\n"), "{warnings}");
}

// spec FTEVM-24.2: the functions of an added program have its number, and function 0 is none
#[test]
fn a_function_has_its_programs_number() {
    let (machine, progs, _) = machine_with(&Spec {
        functions: &["run"],
        ..Spec::default()
    });
    assert_eq!(machine.function(progs, 0x0100_0000), None);
    let entry = machine.stack_entry(progs, 0x0100_0001, 1);
    assert_eq!((&*entry.name, &*entry.file), ("run", "test.qc"));
}

// spec FTEBI-19.1: a function is called by what the global of its name holds, when that global is
// one that holds a function; a global of the name with another type is passed over
#[test]
fn a_function_is_what_its_global_holds() {
    let (machine, progs, _) = machine_with(&Spec {
        globals: &[
            ("run", FIRST, kind(Etype::Float), 9),
            ("other", 29, kind(Etype::Function), 3),
            ("run", 30, kind(Etype::Function), 2),
        ],
        functions: &["run", "second", "other"],
        ..Spec::default()
    });
    let called = machine.find_function(progs, b"run", ADDED);
    assert_eq!(called, Some(0x0100_0002));
}

// spec FTEVM-24.6: what is known of a shared global is its type, without the mark
#[test]
fn a_shared_global_has_its_type() {
    let shared = kind(Etype::Float) | DEF_SHARED;
    let first = Spec {
        globals: &[("common", FIRST, shared, 0)],
        ..Spec::default()
    };
    let (mut machine, progs) = machine_of(&first);
    add(&mut machine, progs, &first);
    for within in [InProgram::First, ADDED] {
        let def = machine.find_global(progs, b"common", within).unwrap();
        assert_eq!(def.type_bits, kind(Etype::Float), "{within:?}");
    }
}

// spec FTEVM-24.4: the fields that a program brings have names
#[test]
fn a_new_field_is_found_by_its_slot() {
    let (machine, progs, _) = machine_with(&Spec {
        fields: &["one", "two"],
        ..Spec::default()
    });
    for name in [&b"one"[..], b"two"] {
        let field = machine.find_field(progs, name).unwrap();
        let ofs = i32::try_from(field.ofs).unwrap();
        assert_eq!(machine.field_name(progs, ofs).unwrap(), name);
    }
}

// spec FTEVM-24.2: an added program's strings may be written, and its memory ends after its globals
// spec FTEVM-20.2: a temporary string that they name is in use
#[test]
fn an_added_programs_memory_is_its_own() {
    let (mut machine, progs, _) = machine_with(&Spec {
        globals: &[("number", FIRST, kind(Etype::Float), 5)],
        ..Spec::default()
    });
    let place = |machine: &Machine, address: u32| {
        let offset = usize::try_from(address - FTE_ADDED).unwrap();
        machine.fte.as_deref().unwrap().programs.place(offset)
    };
    let end = machine.fte.as_deref().unwrap().programs.end().unwrap();
    let last = i32::try_from(machine.globals.len()).unwrap() - 1;
    let last = AddedPlace::Global(usize::try_from(last).unwrap());
    assert_eq!(place(&machine, end - 4), Some(last));
    assert_eq!(place(&machine, end), None);

    const NUMBER: u32 = 77;
    let marked = |machine: &Machine| {
        let mut found = false;
        machine.mark_temporaries(|number| found |= number == NUMBER);
        found
    };
    assert!(!marked(&machine));
    let value = StringValue::Temporary.value(NUMBER).to_le_bytes();
    machine.write_memory(FTE_ADDED, &value).unwrap();
    assert_eq!(machine.read_memory(FTE_ADDED, 4).unwrap(), value);
    assert!(marked(&machine));
    // The text after it is as it was.
    let text = machine.string(progs, FTE_ADDED.cast_signed() + 4).unwrap();
    assert_eq!(&*text, b"t.qc");
}

// spec FTEVM-24.2: in an added program a slot of the machine's has the name and the number that the
// program has for it, and the parameters have their own
#[test]
fn a_slot_is_named_by_the_program_that_runs() {
    let (mut machine, progs, _) = machine_with(&Spec {
        globals: &[
            ("one", FIRST, kind(Etype::Float), 5),
            ("two", 29, kind(Etype::Float), 5),
        ],
        functions: &["run"],
        ..Spec::default()
    });
    machine.xfunction = 0x0100_0001;
    for (name, slot) in [(&b"one"[..], 28), (b"two", 29)] {
        let def = machine.find_global(progs, name, ADDED).unwrap();
        let at = GlobalSlot::new(i32::try_from(def.ofs).unwrap());
        let found = machine.global_at(progs, at).unwrap();
        assert_eq!(&*machine.string(progs, found.s_name).unwrap(), name);
        assert_eq!(machine.in_program(at), slot);
    }
    assert_eq!(machine.in_program(GlobalSlot::new(4)), 4);
}
