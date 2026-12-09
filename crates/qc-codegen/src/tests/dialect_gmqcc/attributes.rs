// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-16 Attributes: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-16.

use qc_progs::opcode::Opcode::{Call1, Done, Return, StoreEnt, StoreF};

use crate::tests::{body, global, gmq_std_progs, st, string, words};

// spec GMQ-16.5: an accumulated function's bodies are one function, run one after another,
// with its end after the last
#[test]
fn accumulated_bodies_run_in_order() {
    let out = gmq_std_progs(
        "void print(string s) = #1;\n\
         [[accumulate]] void foo() { print(\"hello \"); }\n\
         [[accumulate]] void foo() { print(\"accumulation \"); }\n\
         [[accumulate]] void foo() { print(\"world\\n\"); }\n\
         void main() { foo(); }\n",
    );
    let records = out
        .functions
        .iter()
        .filter(|f| string(&out, f.s_name) == "foo")
        .count();
    assert_eq!(records, 1);
    let foo = body(&out, "foo");
    let printed: Vec<String> = foo
        .iter()
        .filter(|s| s.op == u32::from(StoreF.number()))
        .map(|s| string(&out, words(&out, s.a, 1)[0].cast_signed()))
        .collect();
    assert_eq!(printed, ["hello ", "accumulation ", "world\n"]);
    let calls = foo
        .iter()
        .filter(|s| s.op == u32::from(Call1.number()))
        .count();
    assert_eq!(calls, 3, "{foo:?}");
    assert_eq!(foo.last(), Some(&st(Done, 0, 0, 0)));
    assert_eq!(
        foo.iter()
            .filter(|s| s.op == u32::from(Done.number()))
            .count(),
        1
    );
}

// spec GMQ-16.5: a later body names the first's parameters by its own names, the parameters
// past the eighth are copied once, and `return =` in one body is returned at the end
#[test]
fn a_later_body_names_the_first_bodys_parameters() {
    let out = gmq_std_progs(
        "typedef float bool; float g;\n\
         entity f(entity t, float a, vector b, bool c, float d, float e, float h, float i, \
         bool j) { return = t; }\n\
         [[accumulate]] entity f(entity u, float a, vector b, bool c, float d, float e, \
         float h, float i, bool k) { g = k; }\n",
    );
    let f = body(&out, "f");
    let (parm8, g) = (global(&out, "$parm8"), global(&out, "g"));
    let (j, ret) = (f[0].b, f[1].b);
    assert_eq!(
        f,
        [
            st(StoreF, parm8, j, 0),
            st(StoreEnt, f[1].a, ret, 0),
            st(StoreF, j, g, 0),
            st(Return, ret, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}
