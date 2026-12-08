// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-7 typedef of any type: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-7.

use qc_progs::opcode::Opcode::{Call1, Done, Return, StoreF, StoreFnc};

use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, st};

/// The global offset of the first parameter, `OFS_PARM0`.
const PARM0: i32 = 4;
/// The global offset of a call's value, `OFS_RETURN`.
const RETURN: i32 = 1;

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

// spec FTEF-7.5: a definition of a typedef'd function type is a function, with the typedef's
// parameters, called as its type says, directly and through a variable of the type; the
// statements are those the pinned FTEQCC writes for the program
#[test]
fn a_function_of_a_typedefd_type_is_compiled_and_called() {
    let p = fte_progs(
        "typedef float(float a, optional float b) fn;\nfn g = { return a; };\nvar fn h;\n\
         void() k = { local float x = g(1); h = g; x = h(2); };\n",
    );
    assert_eq!(
        body(&p, "g"),
        [st(Return, global(&p, "a"), 0, 0), st(Done, 0, 0, 0)]
    );
    let (g, h, x) = (global(&p, "g"), global(&p, "h"), global(&p, "x"));
    assert_eq!(
        body(&p, "k"),
        [
            st(StoreF, immediate(&p, 1.0), PARM0, 0),
            st(Call1, g, 0, 0),
            st(StoreF, RETURN, x, 0),
            st(StoreFnc, g, h, 0),
            st(StoreF, immediate(&p, 2.0), PARM0, 0),
            st(Call1, h, 0, 0),
            st(StoreF, RETURN, x, 0),
            st(Done, 0, 0, 0),
        ]
    );
}
