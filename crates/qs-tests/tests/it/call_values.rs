// SPDX-License-Identifier: GPL-3.0-or-later

//! Two calls in one expression, compiled by `qc-codegen` and run in `qc-vm`, for each type a
//! function returns (FTE-18.5).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, panic, index or sum is a failed test"
)]

use std::path::PathBuf;

use qc_builtins::MockBuiltins;
use qc_codegen::compile_module;
use qc_edict::EdictCapacity;
use qc_progs::{Engine, Game, GameProfile, Progs, ProgsFile, ReadOptions, write};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Slot;
use qc_vm::{Machine, NoObserver, ServerState};

use crate::shape_stairs::system_defs;

/// The program `cargo xtask compiler-diff --fast` compares with FTEQCC's (DIFF-14.15).
const PROGRAM: &str =
    include_str!("../../../../docs/spec/vectors/dialect-fteqcc-rerelease/call-values.qc");

/// The bodies of the engine's entry points, which the system definitions declare.
const ENTRY_POINTS: &str = "\
void() main = {};
void() StartFrame = {};
void() PlayerPreThink = {};
void() PlayerPostThink = {};
void() ClientKill = {};
void() ClientConnect = {};
void() PutClientInServer = {};
void() ClientDisconnect = {};
void() SetNewParms = {};
void() SetChangeParms = {};
";

/// Each type of the program: its name there, its words, and the words the copy keeps. FTEQCC
/// copies a struct, a union and an accessor type with one `STORE_F`.
const TYPES: [(&str, i32, i32); 20] = [
    ("float", 1, 1),
    ("vector", 3, 3),
    ("string", 1, 1),
    ("entity", 1, 1),
    ("field", 1, 1),
    ("function", 1, 1),
    ("pointer", 1, 1),
    ("int", 1, 1),
    ("uint", 1, 1),
    ("int64", 2, 2),
    ("uint64", 2, 2),
    ("double", 2, 2),
    ("variant", 3, 3),
    ("two", 2, 1),
    ("three", 3, 1),
    ("either", 3, 1),
    ("enum", 2, 2),
    ("word", 1, 1),
    ("place", 3, 1),
    ("wide", 2, 1),
];

/// What the first word of `one_*` and of `two_*` is set to; each later word is one more.
const ONE: i32 = 100;
const TWO: i32 = 200;

/// The program's progs for `target`, in place of the one it names.
fn compiled(target: &str) -> ProgsFile {
    let program = PROGRAM.replace("target fte_5768", &format!("target {target}"));
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    let files = [
        ("defs.qc", format!("{}{ENTRY_POINTS}", system_defs())),
        ("t.qc", program),
    ];
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.iter().enumerate() {
        let id = FileId::new(i);
        db.set_file(id, PathBuf::from(name), text.as_bytes().to_vec());
        input.compiled.push(id);
    }
    compile_module(&mut db, &input, |id| files[id.index()].0.to_owned())
        .unwrap()
        .progs
}

/// The text at `ofs` of the string table.
fn string(progs: &ProgsFile, ofs: i32) -> &str {
    let rest = &progs.strings[usize::try_from(ofs).unwrap()..];
    let end = rest.iter().position(|&b| b == 0).unwrap();
    std::str::from_utf8(&rest[..end]).unwrap()
}

/// The offset of the global named `name`; a struct's is its first member's, `name.a`.
fn ofs(progs: &ProgsFile, name: &str) -> i32 {
    let member = format!("{name}.a");
    let def = (progs.global_defs.iter())
        .find(|def| [name, &member].contains(&string(progs, def.s_name)))
        .unwrap_or_else(|| panic!("no global {name}"));
    i32::try_from(def.ofs).unwrap()
}

/// Runs the function `name` of `file`, whose progs is `progs`, in `machine`.
fn run(machine: &mut Machine, (progs, file): (&Progs<'_>, &ProgsFile), name: &str) {
    let function = (file.functions.iter())
        .position(|f| string(file, f.s_name) == name)
        .unwrap();
    machine
        .execute_program(
            progs,
            ServerState::Active,
            &mut MockBuiltins::default(),
            &mut NoObserver,
            i32::try_from(function).unwrap(),
        )
        .unwrap();
}

/// Checks each of [`TYPES`] in the program compiled for `target` and run on `engine`, and the
/// vector that `step_made` makes.
fn keeps_each_value(target: &str, engine: Engine) {
    let file = compiled(target);
    let bytes = write(&file).unwrap();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let profile = GameProfile::new(Game::Quake, engine).unwrap();
    let machine = || Machine::with_profile(&progs, 0, EdictCapacity::ID, profile).unwrap();
    for (name, words, kept) in TYPES {
        for form in ["args", "kept", "step"] {
            let mut machine = machine();
            for (variable, first) in [("one", ONE), ("two", TWO)] {
                let at = ofs(&file, &format!("{variable}_{name}"));
                for word in 0..words {
                    let value = Slot::from_i32(first + word);
                    machine.set_global(at + word, value).unwrap();
                }
            }
            run(&mut machine, (&progs, &file), &format!("{form}_{name}"));
            let read = |variable: &str, words: i32| -> Vec<i32> {
                let at = ofs(&file, &format!("{variable}_{name}"));
                (0..words)
                    .map(|word| machine.global(at + word).unwrap().as_i32())
                    .collect()
            };
            let set = |first: i32, words: i32| -> Vec<i32> { (first..first + words).collect() };
            let case = format!("{form}_{name} for {target}");
            assert_eq!(read("first", kept), set(ONE, kept), "{case}");
            assert_eq!(read("second", words), set(TWO, words), "{case}");
        }
    }
    let mut machine = machine();
    run(&mut machine, (&progs, &file), "step_made");
    let placed = ofs(&file, "placed");
    let made = [0, 1, 2].map(|word| machine.global(placed + word).unwrap().as_f32().to_bits());
    assert_eq!(made, [2.0_f32, 3.0, 7.0].map(f32::to_bits), "{target}");
}

// spec FTE-18.5: the first of two calls' values is copied out of the return global by its type
// before the second call, whole but for a struct's, a union's and an accessor type's words past
// the first
// spec FTE-18.13: and so is an assignment's value that is still the call's
// spec FTEF-34.4: and a value made in the step of a `for`, whose statements follow the loop's body
#[test]
fn a_call_value_is_kept_while_another_call_is_made() {
    keeps_each_value("fte_5768", Engine::Fteqw);
}

// spec FTEF-27.20: a 64-bit value is copied a word at a time on a target without `OP_STORE_I64`
#[test]
fn a_call_value_is_kept_on_ids_opcodes() {
    keeps_each_value("id", Engine::Vanilla);
}
