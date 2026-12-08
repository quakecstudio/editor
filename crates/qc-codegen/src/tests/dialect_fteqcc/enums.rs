// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-8 enum, enumflags and typed or scoped enums: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-8.

use qc_progs::opcode::Opcode::StoreF;

use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, st, words};

// spec FTEF-8.8: a use of an enum's name is the immediate of its value, of the enum's base
// type
#[test]
fn an_enums_name_is_the_immediate_of_its_value() {
    let progs = compile_fteqcc(
        "#pragma target fte\nenumflags { EA, EB, EC };\nenum : int { P = 3, Q };\n\
         float x;\nint y;\nvoid() f = { x = EC; y = Q; };\n",
    )
    .unwrap()
    .progs;
    let stores = body(&progs, "f");
    assert_eq!(words(&progs, stores[0].a, 1), [4.0_f32.to_bits()]);
    assert_eq!(stores[0].a, immediate(&progs, 4.0));
    assert_eq!(words(&progs, stores[1].a, 1), [4]);
}

// spec FTEF-8.9: the items of an enum written inside a parameter's type have their values
#[test]
fn an_enum_in_a_parameters_type_defines_its_items() {
    for target in ["#pragma target fte\n", ""] {
        let p = fte_progs(&format!(
            "{target}float x;\n\
             string(string f, optional enumflags:float{{WP_A,WP_B,WP_C}} flags) whichpack = #5;\n\
             void(enum {{E_A, E_B}} which) user = {{ x = which; }};\n\
             void() use = {{ whichpack(\"a\", WP_C); user(E_B); x = WP_B + E_B; }};\n"
        ));
        assert_eq!(global(&p, "WP_C"), immediate(&p, 4.0), "{target}");
        assert_eq!(global(&p, "E_B"), immediate(&p, 1.0), "{target}");
        let folded = body(&p, "use").into_iter().rev().nth(1).unwrap();
        assert_eq!(folded, st(StoreF, immediate(&p, 3.0), global(&p, "x"), 0));
    }
}
