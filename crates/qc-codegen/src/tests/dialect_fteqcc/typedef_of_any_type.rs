// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-7 typedef of any type: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-7.

use crate::tests::compile_fteqcc;

// spec FTEF-7.7: a typedef writes nothing: a program that names a type through one is the
// program that names the type itself
#[test]
fn a_typedef_writes_nothing() {
    let through = compile_fteqcc(
        "typedef float num;\ntypedef num *nump;\nnum x;\nvoid(num v) f = { x = v; };\n",
    )
    .unwrap()
    .progs;
    let plain = compile_fteqcc("float x;\nvoid(float v) f = { x = v; };\n")
        .unwrap()
        .progs;
    assert_eq!(through.statements, plain.statements);
    assert_eq!(through.globals, plain.globals);
    assert_eq!(through.global_defs, plain.global_defs);
    assert_eq!(through.functions, plain.functions);
}
