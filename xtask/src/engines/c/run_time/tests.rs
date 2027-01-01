// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::collections::BTreeSet;

use super::{Extension, Needs, Row, extensions, render, rows};

/// The rows of a table with the elements `elements`, built with the macro `HERE`.
fn read(elements: &str, columns: usize) -> Result<Vec<Row>, String> {
    let text = format!("int other[] = {{1}};\nBuiltinList_t BuiltinList[] = {{\n{elements}\n}};\n");
    rows(&text, &BTreeSet::from(["HERE".to_owned()]), columns)
}

fn row(name: &str, function: Option<&str>, numbers: &[u32]) -> Row {
    Row {
        name: name.to_owned(),
        function: function.map(str::to_owned),
        numbers: numbers.to_vec(),
        obsolete: false,
    }
}

// spec FTEBI-1.1: a row's name, function and numbers, the numbers it leaves out being 0
// spec FTEBI-1.2: the rows marked obsolete
#[test]
fn a_row_has_its_function_numbers_and_standing() {
    let read = read(
        "{\"a\", PF_a, 1, 2, 3, 4, D(\"void()\", \"text\")},\n\
         {\"b\", PF_Fixme, 5},\n\
         {\"c\", PF_c, 0, 0, 0, 6, D(\"void()\", \"text\"), true},\n\
         {NULL},\n{\"past\", PF_past}",
        4,
    );
    let obsolete = Row {
        obsolete: true,
        ..row("c", Some("PF_c"), &[0, 0, 0, 6])
    };
    assert_eq!(
        read.unwrap(),
        [
            row("a", Some("PF_a"), &[1, 2, 3, 4]),
            row("b", None, &[5, 0, 0, 0]),
            obsolete
        ]
    );
}

// spec FTEBI-1.1: a table holds the rows that FTE's standard build compiles
#[test]
fn a_row_the_build_leaves_out_is_not_read() {
    let read = read(
        "#ifdef HERE\n{\"a\", PF_a, 1},\n#ifdef GONE\n{\"b\", PF_b, 2},\n#endif\n#else\n\
         {\"c\", PF_c, 3},\n#endif\n#ifndef HERE\n{\"d\", PF_d, 4},\n#else\n\
         {\"e\", PF_e, 5},\n#endif",
        1,
    );
    assert_eq!(
        read.unwrap(),
        [row("a", Some("PF_a"), &[1]), row("e", Some("PF_e"), &[5])]
    );
}

#[test]
fn a_table_that_cannot_be_read_is_an_error() {
    for (elements, error) in [
        ("{\"a\", 3, 1},", "cannot read the row"),
        ("{\"a\", PF_a, -1},", "cannot read the row"),
        ("{a, PF_a, 1},", "cannot read the row"),
        ("#else", "an #else with no #if"),
        ("#endif", "an #endif with no #if"),
        ("#pragma once", "#pragma in BuiltinList"),
        ("#ifdef GONE", "BuiltinList has no end"),
    ] {
        let got = read(elements, 1).unwrap_err();
        assert!(got.contains(error), "{elements}: {got}");
    }
    assert_eq!(
        rows("int other[] = {1};", &BTreeSet::new(), 1).unwrap_err(),
        "no BuiltinList[] = {"
    );
}

#[test]
fn a_function_is_named_after_ftes() {
    let table = |functions: &[&str]| {
        let rows = functions.iter().map(|f| row("a", Some(f), &[1])).collect();
        render(&[("SERVER", "server.c", rows)], None, "commit")
    };
    let text = table(&["PF_cs_SetOrigin", "PF_Remove", "PF_Remove_"]).unwrap();
    for line in [
        "/// `PF_cs_SetOrigin`.\nCsSetOrigin,",
        "/// `PF_Remove`.\nRemove,",
        "/// `PF_Remove_`.\nRemoveUnderscore,",
        "Row::server(\"a\", Some(Function::Remove), [1]),",
    ] {
        assert!(text.contains(line), "{line}");
    }
    let clash = table(&["PF_ab", "PF_Ab"]).unwrap_err();
    assert_eq!(clash, "PF_Ab and PF_ab are both Ab");
}

/// The extensions of a list with the elements `elements`, built with the macro `HERE`.
fn listed(elements: &str) -> Result<Vec<Extension>, String> {
    let text = format!("qc_extension_t QSG_Extensions[] = {{\n{elements}\n}};\n");
    extensions(&text, &BTreeSet::from(["HERE".to_owned()]))
}

// spec FTEBI-36.1: an extension's name, what it needs and its builtins
#[test]
fn an_extension_has_its_needs_and_builtins() {
    let read = listed(
        "{\"A\"},\n{\"B\", check_notrerelease, 2,{\"b\", \"c\"}, \"text\"},\n\
         #ifdef GONE\n{\"C\"},\n#endif\n{\"D\", NOBI \"text\"},\n\
         {\"E\", check_pext_trans},\n{\"F\", check_pext2_vrinputs, 0,{NULL}, \"text\"},\n\
         {\"G\", NULL, 1,{\"g\"}},",
    );
    let extension = |name: &str, needs, builtins: &[&str]| Extension {
        name: name.to_owned(),
        needs,
        builtins: builtins.iter().map(|&b| b.to_owned()).collect(),
    };
    assert_eq!(
        read.unwrap(),
        [
            extension("A", Needs::Nothing, &[]),
            extension("B", Needs::Original, &["b", "c"]),
            extension("D", Needs::Nothing, &[]),
            extension("E", Needs::Client, &[]),
            extension("F", Needs::Setting("_pext_vrinputs"), &[]),
            extension("G", Needs::Nothing, &["g"]),
        ]
    );
    let list = ("list.c", vec![extension("B", Needs::Original, &["b"])]);
    let text = render(&[], Some(&list), "commit").unwrap();
    let row = "Extension { name: \"B\", needs: Needs::Original, builtins: &[\"b\"] },";
    assert!(text.contains(row), "{text}");
}

#[test]
fn an_extension_that_cannot_be_read_is_an_error() {
    for elements in [
        "{NULL}",
        "{\"A\", check_other}",
        "{\"A\", 3}",
        "{\"A\", NULL, 1,{b}}",
    ] {
        let error = listed(elements).unwrap_err();
        assert!(error.contains("cannot read the extension"), "{error}");
    }
    assert!(extensions("", &BTreeSet::new()).is_err());
}
