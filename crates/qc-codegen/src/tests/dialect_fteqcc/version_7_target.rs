// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-1 Scope and the version 7 target: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-1.

use crate::tests::compile_fteqcc;

/// A program with a struct, a sized array, a typedef, an enum and a class, each used.
const EVERY_CONSTRUCT: &str = "typedef struct { float a; vector b; } s_t;\n\
     enumflags { EA, EB };\ntypedef float num;\ns_t gs;\nfloat arr[4];\nnum n;\n\
     entity self;\nentity() spawn = #14;\n\
     class C { float m; virtual void() v; };\nvoid() C::v = { m = 1; };\n\
     void() f = { local C c; gs.a = EB; arr[1] = n; c = spawn(C); c.v(); };\n";

// spec FTEF-1.5: no construct chooses the progs format: a program of structs, arrays, typedefs,
// enums and classes is version 6 on the standard target and version 7 on an FTE one
#[test]
fn the_target_chooses_the_format_whatever_the_constructs() {
    let standard = compile_fteqcc(EVERY_CONSTRUCT).unwrap();
    assert_eq!(standard.progs.format, qc_progs::Format::V6);
    let fte = compile_fteqcc(&format!("#pragma target fte\n{EVERY_CONSTRUCT}")).unwrap();
    assert_eq!(fte.progs.format, qc_progs::Format::Fte16);
}
