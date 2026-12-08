// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-23 Builtin initialisers, read end to end: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-23.

use crate::tests::{fte_progs, string};

// spec FTE-23.17: a builtin's function is named its engine name, or with none the definition's
// name, as the rerelease's `bprint = #0:ex_bprint` is found by an engine as `ex_bprint`
#[test]
fn a_builtin_function_is_named_its_engine_name() {
    let p = fte_progs(
        "void(string s, ...) bprint = #0:ex_bprint;\nvoid(string s) dprint = #25;\n\
         void(string s) sprint = :\"ex_\" \"sprint\";\nvoid(string s) cprint = #\"\":ex_cp;\n",
    );
    let builtin = |number: i32| {
        let found: Vec<String> = p
            .functions
            .iter()
            .skip(1)
            .filter(|f| f.first_statement == -number)
            .map(|f| string(&p, f.s_name))
            .collect();
        found
    };
    assert_eq!(builtin(0), ["ex_bprint", "ex_sprint", "ex_cp"]);
    assert_eq!(builtin(25), ["dprint"]);
}

// spec FTE-23.18: under FTEQCC a builtin's record has no parameter or local slots, its named
// parameters' count, variadic or not, and no parameter sizes
#[test]
fn an_fteqcc_builtin_record_has_no_parameter_slots() {
    let p = fte_progs(
        "void(string s, ...) bprint = #0:ex_bprint;\nfloat(float d, vector v) walk = #5;\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h, float i) \
         nine = #6;\n",
    );
    let record = |number: i32| {
        p.functions
            .iter()
            .skip(1)
            .find(|f| f.first_statement == -number)
            .unwrap()
    };
    for (number, numparms) in [(0, 1), (5, 2), (6, 8)] {
        let f = record(number);
        assert_eq!(
            (f.parm_start, f.locals, f.numparms, f.parm_size),
            (0, 0, numparms, [0; 8]),
            "#{number}"
        );
    }
}
