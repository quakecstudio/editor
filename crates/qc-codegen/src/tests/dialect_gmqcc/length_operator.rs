// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-28 The length operator: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-28.

use qc_progs::opcode::Opcode::StoreF;

use crate::tests::{body, global, gmq_std_progs, immediate, st, words};

/// The float stored to `x` by each `x = _length OPERAND;` of `operands`, after `globals`.
fn lengths(globals: &str, operands: &[&str]) -> Vec<f32> {
    let stores: Vec<String> = operands
        .iter()
        .map(|operand| format!("x = _length {operand};"))
        .collect();
    let stores = stores.join(" ");
    let out = gmq_std_progs(&format!("{globals}float x;\nvoid f() {{ {stores} }}\n"));
    let (f, x) = (body(&out, "f"), global(&out, "x"));
    f.iter()
        .filter(|s| s.op == u32::from(StoreF.number()) && s.b == x)
        .map(|s| f32::from_bits(words(&out, s.a, 1)[0]))
        .collect()
}

// spec GMQ-28.1: `_length` of a constant string is the float constant of its bytes, its
// escapes read, with or without parentheses
#[test]
fn the_length_of_a_string_is_its_bytes() {
    let out = gmq_std_progs(
        "const string a = \"hello world\";\nfloat x, y;\n\
         void f() { x = _length a; y = _length(\"a\\n\\x41\"); }\n",
    );
    let f = body(&out, "f");
    assert_eq!(
        f[0],
        st(StoreF, immediate(&out, 11.0), global(&out, "x"), 0)
    );
    assert_eq!(f[1], st(StoreF, immediate(&out, 3.0), global(&out, "y"), 0));
}

// spec GMQ-28.1: `_length` counts the source's bytes, so `é` written in UTF-8 is two of them
#[test]
fn the_length_of_a_string_counts_its_source_bytes() {
    assert_eq!(
        lengths("const string e = \"a\u{e9}b\";\n", &["e", "(\"\u{e9}\")"]),
        [4.0, 2.0]
    );
}

// spec GMQ-28.2: `_length` of an array is the elements its initialiser gives, not its length
#[test]
fn the_length_of_an_array_is_its_initialisers_elements() {
    let globals = "float b[] = { 1, 2, 3 };\nfloat c[5] = { 1, 2 };\nfloat e[4];\n";
    assert_eq!(lengths(globals, &["b", "c", "e"]), [3.0, 2.0, 0.0]);
}
