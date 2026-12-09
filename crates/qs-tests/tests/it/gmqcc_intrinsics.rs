// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQCC's intrinsics compiled by `qc-codegen` and run in `qc-vm` (GMQ-33): what each function
//! the compiler makes returns at run time, which is its builder's code, not C's math.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, panic or index is a failed test"
)]

use std::path::PathBuf;

use qc_builtins::MockBuiltins;
use qc_codegen::compile_module;
use qc_preproc::CommandLine;
use qc_progs::{Progs, ProgsFile, ReadOptions, write};
use qc_sema::{Db, FileId, ModuleInput};
use qc_vm::{Machine, NoObserver, ServerState};

use crate::shape_stairs::system_defs;

/// Each intrinsic called with a variable, so none is folded, its value kept in a global; `floor`
/// is id's builtin, which `mod` calls. The macros at the end name the intrinsics' parameters and
/// locals.
const PROGRAM: &str = "\
float floor(float v) = #37;
float r_exp, r_mod, r_mod_neg, r_log, r_log10, r_log2, r_isnan, r_isinf, r_fabs, r_signbit;
float r_folded_epsilon;
void t() {
    float ten = 10, seven = 7, three = 3, half = 0.5, zero = 0, minus = -1, thousand = 1000;
    r_exp = __builtin_exp(ten);
    r_mod = mod(seven, three);
    r_mod_neg = __builtin_mod(-seven, three);
    r_log = __builtin_log(ten);
    r_log10 = __builtin_log10(thousand);
    r_log2 = __builtin_log2(half);
    r_isnan = __builtin_isnan(zero / zero);
    r_isinf = __builtin_isinf(ten);
    r_fabs = __builtin_fabs(minus);
    r_signbit = __builtin_signbit(minus);
    r_folded_epsilon = __builtin_epsilon();
};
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
#define x 2
#define sign 0
#define base 10
#define div *
";

/// The text at `ofs` of the string table.
fn string(progs: &ProgsFile, ofs: i32) -> String {
    let rest = &progs.strings[usize::try_from(ofs).unwrap()..];
    let end = rest.iter().position(|&b| b == 0).unwrap();
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

/// The offset of the global named `name`.
fn ofs(progs: &ProgsFile, name: &str) -> i32 {
    let def = progs
        .global_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .unwrap_or_else(|| panic!("no global {name}"));
    i32::try_from(def.ofs).unwrap()
}

// spec GMQ-33.1: each intrinsic returns what its code computes: `exp`'s sum, `mod`'s
// truncation, `ln`'s continued fraction with its sign multiplied twice, so `log2(0.5)` is 1
// spec GMQ-33.2: `mod`, an alias, calls the intrinsic
// spec GMQ-33.3: `__builtin_epsilon()` of no arguments is folded to the float epsilon
// spec GMQ-33.7: a macro of the program never replaces a word of an intrinsic's code
#[test]
fn each_intrinsic_returns_what_its_code_computes() {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Gmqcc);
    let files = [("defs.qc", system_defs()), ("t.qc", PROGRAM.to_owned())];
    let mut input = ModuleInput {
        command_line: CommandLine::new(&["-std=gmqcc"]),
        ..ModuleInput::default()
    };
    for (i, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(FileId::new(i));
    }
    let compiled = compile_module(&mut db, &input, |id| {
        files
            .get(id.index())
            .map_or_else(String::new, |(n, _)| (*n).to_owned())
    })
    .unwrap();
    let file = &compiled.progs;
    let bytes = write(file).unwrap();
    // GMQCC's header CRC is not id's, which only the engine checks.
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let mut machine = Machine::new(&progs, 0).unwrap();
    let t = file
        .functions
        .iter()
        .position(|f| string(file, f.s_name) == "t")
        .unwrap();
    machine
        .execute_program(
            &progs,
            ServerState::Active,
            &mut MockBuiltins::default(),
            &mut NoObserver,
            i32::try_from(t).unwrap(),
        )
        .unwrap();
    let value = |name: &str| machine.global(ofs(file, name)).unwrap().as_f32();
    assert!(
        (value("r_exp") - 22026.465).abs() < 0.01,
        "{}",
        value("r_exp")
    );
    assert_eq!(value("r_mod").to_bits(), 1.0_f32.to_bits());
    assert_eq!(value("r_mod_neg").to_bits(), (-1.0_f32).to_bits());
    assert!(
        (value("r_log") - std::f32::consts::LN_10).abs() < 1e-5,
        "{}",
        value("r_log")
    );
    assert!(
        (value("r_log10") - 3.0).abs() < 1e-5,
        "{}",
        value("r_log10")
    );
    assert!((value("r_log2") - 1.0).abs() < 1e-5, "{}", value("r_log2"));
    assert_eq!(value("r_isnan").to_bits(), 1.0_f32.to_bits());
    assert_eq!(value("r_isinf").to_bits(), 0.0_f32.to_bits());
    assert_eq!(value("r_fabs").to_bits(), 1.0_f32.to_bits());
    assert_eq!(value("r_signbit").to_bits(), 1.0_f32.to_bits());
    assert_eq!(value("r_folded_epsilon").to_bits(), f32::EPSILON.to_bits());
}
