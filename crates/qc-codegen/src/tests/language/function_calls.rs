// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-18 Function calls: the tests that pin `docs/spec/language.md`, section QC-18.

use std::fmt::Write as _;

use qc_diag::Code;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    AddF, AddV, Call0, Call1, Call2, Call3, Call4, Call5, Call6, Call7, Call8, Done, LoadFnc, MulF,
    StoreF, StoreV,
};

use crate::tests::fixtures::expressions::{first_code, opcodes};
use crate::tests::{
    body, errors, global, immediate, immediate_string, immediate_vector, progs, st,
};

// spec QC-18.3, QC-18.5: each argument is evaluated and copied with `STORE_V` to slot
// `4 + 3i`, then `CALLn`; a call in a later argument overwrites the earlier slots.
#[test]
fn arguments_are_copied_to_the_shared_slots() {
    let p = progs(
        "float(float p, float q) g = #1;\nfloat(float p) h = #2;\nfloat a;\n\
         void() f = { a = g(4, h(1)); };\n",
    );
    let (g, h, a) = (global(&p, "g"), global(&p, "h"), global(&p, "a"));
    let (four, one) = (immediate(&p, 4.0), immediate(&p, 1.0));
    assert_eq!(
        body(&p, "f"),
        [
            st(StoreV, four, 4, 0),
            st(StoreV, one, 4, 0),
            st(Call1, h, 0, 0),
            st(StoreV, 1, 7, 0),
            st(Call2, g, 0, 0),
            st(StoreF, 1, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-18.4, QC-18.6: the value of a call is global 1, so two calls in one expression add
// the same global.
#[test]
fn calls_return_through_one_global() {
    let p = progs("float() g = #1;\nfloat() h = #2;\nfloat a;\nvoid() f = { a = g() + h(); };\n");
    let (g, h, a) = (global(&p, "g"), global(&p, "h"), global(&p, "a"));
    assert_eq!(
        body(&p, "f"),
        [
            st(Call0, g, 0, 0),
            st(Call0, h, 0, 0),
            st(AddF, 1, 1, a + 2),
            st(StoreF, a + 2, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-18.9: the return global has the type of the last call when an operator reads it, so
// a float call's value added to a vector call's is a vector sum.
#[test]
fn the_return_global_has_the_last_calls_type() {
    let p = progs(
        "float() g = #1;\nvector() h = #2;\nvector v;\nfloat a;\n\
         void() f = { v = g() + h(); a = h() * g(); };\n",
    );
    assert_eq!(
        body(&p, "f")
            .iter()
            .filter_map(|s| Opcode::from_number(s.op))
            .collect::<Vec<_>>(),
        [Call0, Call0, AddV, StoreV, Call0, Call0, MulF, StoreF, Done]
    );
}

// spec QC-18.2, QC-18.3, QCD-4.7: a variadic function takes up to eight arguments of any types;
// nine is "More than eight parameters", E0307.
#[test]
fn a_variadic_call_takes_up_to_eight_arguments() {
    let p = progs("void(...) g = #1;\nvoid() f = { g(1, \"x\", '1 2 3'); g(1,2,3,4,5,6,7,8); };\n");
    let g = global(&p, "g");
    let s = body(&p, "f");
    assert_eq!(s[0], st(StoreV, immediate(&p, 1.0), 4, 0));
    assert_eq!(s[1], st(StoreV, immediate_string(&p, "x"), 7, 0));
    assert_eq!(
        s[2],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 3.0]), 10, 0)
    );
    assert_eq!(s[3], st(Call3, g, 0, 0));
    assert_eq!(s[12], st(Call8, g, 0, 0));
    assert_eq!(
        errors("void(...) g = #1;\nvoid() f = { g(1,2,3,4,5,6,7,8,9); };\n"),
        ["More than eight parameters"]
    );
    assert_eq!(
        first_code("void(...) g = #1;\nvoid() f = { g(1,2,3,4,5,6,7,8,9); };\n"),
        Code::E0307
    );
}

// spec QC-18.3: a call of `n` arguments is `CALLn`, for each `n` from 0 to 8.
#[test]
fn each_argument_count_has_its_call() {
    let mut source = String::from("void(...) g = #1;\nvoid() f = {\n");
    for n in 0..=8 {
        let args: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        _ = writeln!(source, "g({});", args.join(", "));
    }
    source.push_str("};\n");
    let calls: Vec<Opcode> = opcodes(&source)
        .into_iter()
        .filter(|op| *op != StoreV)
        .collect();
    assert_eq!(
        calls,
        [
            Call0, Call1, Call2, Call3, Call4, Call5, Call6, Call7, Call8
        ]
    );
}

// spec QC-18.8, QCD-4.3, QCD-4.4, QCD-4.5, QCD-4.6: the callee must be a function; a fixed
// list takes no more arguments than parameters, and with any argument no fewer, each of the
// parameter's type.
#[test]
fn a_call_checks_its_arguments() {
    let cases = [
        (
            "void(float a) g = #1;\nvoid() f = { g(1, 2); };\n",
            Code::E0304,
            "too many parameters",
        ),
        (
            "void(float a, float b) g = #1;\nvoid() f = { g(1); };\n",
            Code::E0305,
            "too few parameters",
        ),
        (
            "void(float a) g = #1;\nvoid() f = { g(\"x\"); };\n",
            Code::E0306,
            "type mismatch on parm 0",
        ),
        (
            "void(float a, float b) g = #1;\nvoid() f = { g(1, \"x\"); };\n",
            Code::E0306,
            "type mismatch on parm 1",
        ),
        (
            "float a;\nvoid() f = { a(); };\n",
            Code::E0303,
            "not a function",
        ),
    ];
    for (source, code, message) in cases {
        assert_eq!(errors(source), [message], "{source}");
        assert_eq!(first_code(source), code, "{source}");
    }
}

// spec QC-18.8: a call with no arguments is not checked against a fixed list, as id 1.01's
// `droptofloor()` calls a function of two parameters.
#[test]
fn a_call_with_no_arguments_is_not_counted() {
    let p = progs("float(float a, float b) g = #2;\nvoid() f = { g(); };\n");
    assert_eq!(body(&p, "f")[0], st(Call0, global(&p, "g"), 0, 0));
}

// spec QC-18.8, QC-11.12: an argument's type must be the parameter's exactly, and a vector
// field's component is no `.float`.
#[test]
fn a_field_component_is_no_float_field_argument() {
    assert_eq!(
        errors(".vector fv;\nvoid(.float x) g = #1;\nvoid() f = { g(fv_x); };\n"),
        ["type mismatch on parm 0"]
    );
}

// spec QC-18.7: a call through a field loads the function, then calls the loaded value.
#[test]
fn a_call_through_a_field() {
    let p = progs(".void() th;\nentity e;\nvoid() f = { e.th(); };\n");
    let (th, e) = (global(&p, "th"), global(&p, "e"));
    assert_eq!(
        body(&p, "f"),
        [
            st(LoadFnc, e, th, e + 2),
            st(Call0, e + 2, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}
