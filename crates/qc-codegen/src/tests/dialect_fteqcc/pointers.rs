// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-4 Pointer types and pointer operators: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-4.

use qc_diag::Code;

use crate::CompileError;
use crate::tests::fixtures::fteqcc::{numbers, record_type};
use crate::tests::{body, compile_fteqcc, global, words};

// spec FTEF-4.6: on a target with the opcodes a global's address is `OP_GLOBALADDRESS`, a
// store through a pointer `OP_STOREP_*` and a read `OP_LOADP_*`, an index its second operand;
// a pointer is one word written `ev_pointer`; the standard target refuses the address
#[test]
fn a_pointer_is_an_address_stored_and_loaded_through() {
    use qc_progs::Op::{Globaladdress, LoadpF, StorepF};
    let source = "float g;\nfloat x;\nfloat *p;\nfloat tail;\n\
                  void() f = { p = &g; *p = x; x = *p; x = p[1]; };\n";
    let progs = compile_fteqcc(&format!("#pragma target fte\n{source}"))
        .unwrap()
        .progs;
    let statements = body(&progs, "f");
    let ops: Vec<u32> = statements.iter().map(|s| s.op).collect();
    let expected = numbers([Globaladdress, StorepF, LoadpF, LoadpF]);
    assert_eq!(ops.get(..4), Some(&expected[..]));
    let (g, x, p) = (
        global(&progs, "g"),
        global(&progs, "x"),
        global(&progs, "p"),
    );
    assert_eq!((statements[0].a, statements[0].c), (g, p));
    assert_eq!((statements[1].a, statements[1].b), (x, p));
    assert_eq!(
        (statements[2].a, statements[2].b, statements[2].c),
        (p, 0, x)
    );
    assert_eq!(words(&progs, statements[3].b, 1), [1], "the index");
    assert_eq!(record_type(&progs, "p"), 7);
    assert_eq!(global(&progs, "tail") - p, 1);
    let Err(CompileError::Diagnostics(diagnostics)) = compile_fteqcc(source) else {
        panic!("the standard target takes no address");
    };
    assert!(diagnostics.iter().any(|d| d.diagnostic.code == Code::E0331));
}
