// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-4 Pointer types and pointer operators: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-4.

use qc_diag::Code;

use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::{errors, fte_index_of, messages};
use crate::ty::Type;

// spec FTEF-4.1: a pointer declarator's type is a pointer to the declaration's type.
// spec FTEF-15.6: `struct { ... } a[4], *p;` declares variables of the struct.
#[test]
fn pointer_declarators_and_struct_variables() {
    let index =
        fte_index_of("struct seat_s { float x; } seats[4], *seat;\nvoid() f = { seat->x = 1; };\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let seat = defs_named(&index, "seat")[0];
    assert_eq!(
        index.defs[seat.index()].ty,
        Type::Pointer(std::rc::Rc::new(Type::Named("seat_s".into())))
    );
}
