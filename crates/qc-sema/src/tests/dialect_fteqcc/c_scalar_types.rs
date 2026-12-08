// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-2 Integer and the other C scalar types: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-2.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::fixtures::pointers::{and, id, memgetval, mul, or, pointer_diags, pointer_fte};
use crate::tests::recorded::{PreludeCase, Table, table};
use crate::tests::{FILE, d};

// spec FTEF-2.8: a registered type name is a type, any other word is not
#[test]
fn c_type_words_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&C_TYPE_WORDS.rows());
}

/// C type words and opcode names written where a type stands: the pinned FTEQCC's diagnostics for each.
const C_TYPE_WORDS: Table = table!("c_type_words.jsonl");

// spec FTEF-2.12: an 8- or 16-bit integer is cast as its parent and named by its own name, read
// by extending its bits, and no bitfield's base
// spec QCD-7.62: W0220 for an implicit cast
#[test]
fn a_narrow_integer_is_its_parent_cast_and_read() {
    let cast = |from: &str, to: &str| d(Code::W0220, &format!("Implicit cast from {from} to {to}"));
    assert_eq!(pointer_fte("c8 = str;"), [cast("string", "__int8")]);
    assert_eq!(pointer_fte("*pc = str;"), [cast("string", "__int8")]);
    assert_eq!(pointer_fte("str = c8;"), [cast("__int32", "string")]);
    assert_eq!(pointer_fte("c8 = pc;"), [cast("__int8*", "__int8")]);
    assert_eq!(pointer_fte("x = c8;"), []);
    // Read, it is extended by `OP_BITEXTEND_I`, two shifts on the id target.
    assert_eq!(id("x = c8;")[..2], mul());
}

// spec FTEF-2.12: an element of a narrow array at a constant index is a bitfield, extended when
// read and packed when stored; at another index read through its address
// spec QCD-4.39: E0331 for the address the id target cannot take
#[test]
fn a_narrow_arrays_element() {
    let narrow = |target: &str, statement: &str| {
        pointer_diags(target, &format!("local __int8 arr8[8]; {statement}"))
    };
    let shifts = [
        &mul()[..],
        &[d(
            Code::E0125,
            "itof emulation: denormals are unsafe temp_0",
        )][..],
    ]
    .concat();
    assert_eq!(narrow("", "f = arr8[1];")[..3], shifts[..]);
    assert_eq!(narrow("", "arr8[1] = 3;"), [&and()[..], &or()[..]].concat());
    assert_eq!(narrow("", "arr8[1] = 0;"), and());
    assert_eq!(
        narrow("#pragma target fte", "arr8[1] = 3; f = arr8[1];"),
        []
    );
    assert_eq!(
        narrow("", "f = arr8[i];").first().map(|(code, _)| *code),
        Some(Code::E0331)
    );
}

// spec FTEF-2.12: a narrow local is initialised packed into its word, a char array from a string
// a character then zeros to each element
#[test]
fn a_narrow_local_is_packed() {
    assert_eq!(id("local __int8 l = 3;"), [&and()[..], &or()[..]].concat());
    assert_eq!(
        id("local __uint16 l = c;"),
        [&and()[..], &and()[..], &or()[..]].concat()
    );
    // 'a' and 'b' are or-ed in, the terminator only cleared.
    assert_eq!(
        id("local __int8 s[3] = \"ab\";"),
        [&and()[..], &or()[..], &and()[..], &or()[..], &and()[..]].concat()
    );
    assert_eq!(
        pointer_fte("local __int8 l = 3; local __int8 s[] = \"ab\";"),
        []
    );
}

// spec FTEF-2.12: a narrow field has no load, and its store's index is no number
// spec QCD-4.59: E0358 "QCC_PR_ExpandField: invalid field type TYPE"
// spec QCD-4.60: E0359 "Unable to evaluate to numeric constant"
#[test]
fn a_narrow_field() {
    let field = |target: &str, statement: &str| {
        let source =
            format!("{target}\n.__int8 fc; entity e; int x;\nvoid() g = {{ {statement} }};\n");
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        db.set_file(FILE, PathBuf::from("t.qc"), source.into_bytes());
        let analysis = db.analyze_module(&ModuleInput {
            compiled: vec![FILE],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        });
        analysis
            .diagnostics()
            .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
            .collect::<Vec<_>>()
    };
    let invalid = d(Code::E0358, "QCC_PR_ExpandField: invalid field type __int8");
    let fte = "#pragma target fte";
    for statement in ["x = e.fc;", "e.fc += 1;", "e.fc++;"] {
        assert_eq!(
            field(fte, statement),
            std::slice::from_ref(&invalid),
            "{statement}"
        );
    }
    let unable = d(Code::E0359, "Unable to evaluate to numeric constant");
    assert_eq!(field(fte, "e.fc = 1;"), std::slice::from_ref(&unable));
    // On the id target the value is packed, then stored through the field's address.
    assert_eq!(
        field("", "e.fc = 1;"),
        [
            &[unable][..],
            &and()[..],
            &or()[..],
            &memgetval()[..],
            &and()[..],
            &and()[..],
            &or()[..],
        ]
        .concat()
    );
}

// spec FTEF-2.12: an 8- or 16-bit integer is read as its word, `__int32` or `__uint32`, a name
// and an element alike
// spec FTEF-19.31: a local's value is cast to its type, an array's element included
#[test]
fn narrow_reads_and_elements_are_cast_as_their_words() {
    let defs = "float farr[4]; int iarr[2]; __int8 n8; __uint8 u8; __uint8 arr[4];";
    let cases = [
        (
            "local string q = farr[1];",
            "Cannot cast from float to string",
        ),
        (
            "local string q = farr[i];",
            "Cannot cast from float to string",
        ),
        (
            "local entity q = iarr[1];",
            "Implicit cast from __int32 to entity",
        ),
        (
            "local string q = n8;",
            "Implicit cast from __int32 to string",
        ),
        (
            "local string q = u8;",
            "Implicit cast from __uint32 to string",
        ),
        (
            "local string q = arr[1];",
            "Implicit cast from __uint32 to string",
        ),
        (
            "local string q = arr[i];",
            "Implicit cast from __uint32 to string",
        ),
    ];
    for (statement, message) in cases {
        let found = pointer_diags(&format!("#pragma target fte\n{defs}"), statement);
        assert_eq!(
            found.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>(),
            [message],
            "{statement}"
        );
    }
    assert!(
        pointer_diags(
            &format!("#pragma target fte\n{defs}"),
            "local float q = farr[1];"
        )
        .is_empty()
    );
}
