// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-17 Name resolution: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-17.

use qc_progs::opcode::Opcode::StoreF;

use crate::DumpFile;
use crate::tests::fixtures::dumps::{dump, dump_build};
use crate::tests::{body, fte_progs, global, st, words};

// spec FTEF-17.22: an intrinsic no definition names is a global function of its name, made where
// it is read, which a target with no `OP_RAND0` calls
#[test]
fn an_undeclared_intrinsic_is_a_global() {
    let source = "void() main = { local float f; f = random(); local vector v; v = randomv(); };\n";
    let compiled = dump_build(source, &["-Fdumpsymbols", "-Fdumptags"]);
    assert_eq!(
        dump(&compiled, DumpFile::Symbols).unwrap(),
        "data           4 main\nbss            4 random\nbss            4 randomv\n"
    );
    assert_eq!(
        dump(&compiled, DumpFile::Tags).unwrap(),
        "main\tt.qc\t1;\"\tf\nmain\tt.qc\t1;\"\tp\nf\tt.qc\t1;\"\tv\tfunction:main\n\n\
         random\tt.qc\t1;\"\tv\nv\tt.qc\t1;\"\tv\tfunction:main\n\nv_x\tt.qc\t1;\"\tv\t\
         function:main\n\nv_y\tt.qc\t1;\"\tv\tfunction:main\n\nv_z\tt.qc\t1;\"\tv\t\
         function:main\n\nrandomv\tt.qc\t1;\"\tv\n"
    );
}

// spec FTEF-17.17: `autocvar(name, default)` is the global `autocvar_name`, given the default's
// value, with no statement of its own
#[test]
fn autocvar_is_its_global_given_the_default() {
    let p = fte_progs("float x;\nvoid() t = { x = autocvar(sv_x, 4); };\n");
    let cvar = global(&p, "autocvar_sv_x");
    assert_eq!(words(&p, cvar, 1), [4.0_f32.to_bits()]);
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, cvar, global(&p, "x"), 0));
}
