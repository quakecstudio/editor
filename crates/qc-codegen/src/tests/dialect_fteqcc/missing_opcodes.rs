// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-27 Opcodes the target lacks: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-27.

use std::path::PathBuf;

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    BitAnd, Call2, DivF, Done, Goto, Gt, IfNot, Lt, StoreF, StoreV, SubF,
};
use qc_sema::{Db, FileId, ModuleInput};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{
    darkplaces, menu_progs, names_in, names_of, numbers, opcodes, ops,
};
use crate::tests::fixtures::lowering::{Outcome, fteqcc_outcome, fteqcc_report};
use crate::tests::{
    body, compile_fteqcc, fte_progs, global, immediate, immediate_int, immediate_vector, st,
    string, words,
};
use crate::{CompileError, compile_module, lower};

// spec FTEF-27.12: `1i * f` is emulated as the float multiply, which gives `f` back: an
// element the setter stores is stored from the `?:` value itself
#[test]
fn an_emulation_that_gives_its_operand_back_is_that_value() {
    let index = Module::fteqcc(
        "enum { EN_A };\nfloat arr[4]; float d, g;\n\
         void() t = { arr[d & 3] = ((495 || EN_A) * (g ? 3 : d)); };\n",
    );
    let t = index.code(index.id("t"));
    let generated = t.statements();
    let arm = generated
        .iter()
        .find(|s| s.op == Op::StoreF && matches!(s.b, Some(Name::Made(_))))
        .and_then(|s| s.b);
    let stored = generated
        .iter()
        .find(|s| s.b == Some(Name::Parameter(1)))
        .and_then(|s| s.a);
    assert!(arm.is_some());
    assert_eq!(stored, arm, "{generated:?}");
}

// spec FTEF-27.9: a pointer's comparison is the entity or integer one of the same operands, its
// value the comparison's own, as FTEQCC writes it
#[test]
fn a_pointer_comparison_is_the_replaced_ones_value() {
    let p = compile_fteqcc(
        "#pragma target qss\nfloat *p; float *q; float b;\n\
         void() t = { b = p == q; b = p < q; };\n",
    )
    .unwrap()
    .progs;
    let op = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let g = |name| global(&p, name);
    let t = body(&p, "t");
    assert_eq!(
        (t[0].op, t[0].a, t[0].b, t[0].c),
        (op(qc_progs::Op::EqE), g("p"), g("q"), g("b"))
    );
    assert_eq!(
        (t[1].op, t[1].a, t[1].b),
        (op(qc_progs::Op::LtI), g("p"), g("q"))
    );
    assert_eq!(
        (t[2].op, t[2].a, t[2].c),
        (op(qc_progs::Op::ConvItof), t[1].c, g("b"))
    );
}

// spec FTEF-27.27: an integer made a float on the vanilla target calls the program's `itof`, in a
// comparison and in a store to a float
// spec FTEF-27.8: an integer operand of a float operator is converted before the operator
#[test]
fn an_integer_is_made_a_float_by_itof() {
    let p = fte_progs(concat!(
        "float(__int) itof = #0;\nfloat bytes;\n",
        "void(__int n) t = { if (n > 0) bytes = n; };\n",
    ));
    let (n, itof, bytes) = (global(&p, "n"), global(&p, "itof"), global(&p, "bytes"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, n, 4, 0));
    assert_eq!(t[1], st(Opcode::Call1, itof, 0, 0));
    assert_eq!(t[2].op, u32::from(Opcode::Gt.number()));
    assert_eq!((t[2].a, t[2].b), (1, immediate(&p, 0.0)));
    assert_eq!(t[4], st(StoreF, n, 4, 0));
    assert_eq!(t[5], st(Opcode::Call1, itof, 0, 0));
    assert_eq!(t[6], st(StoreF, 1, bytes, 0));
}

// spec FTEF-27.27: with no `itof` and F313 off, the integer is `DIV_F` by the integer 1, which the
// store to a float folds into (FTEF-29.13); an integer constant is its float
#[test]
fn an_integer_is_made_a_float_by_dividing_by_one() {
    let p = fte_progs(concat!(
        "#pragma warning disable F313\nfloat bytes;\nconst __int five = 5;\n",
        "void(__int n) t = { bytes = n; bytes = five; };\n",
    ));
    let (n, bytes) = (global(&p, "n"), global(&p, "bytes"));
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(DivF.number()));
    assert_eq!((t[0].a, t[0].c), (n, bytes));
    assert_eq!(p.globals[usize::try_from(t[0].b).unwrap()].bits(), 1);
    assert_eq!(t[1], st(StoreF, immediate(&p, 5.0), bytes, 0));
}

// spec FTEF-27.27: an int constant, the fold of `||` of two constants, returned from a float
// function is the float constant
#[test]
fn an_int_constant_returned_from_a_float_function_is_a_float() {
    let p = fte_progs("const float K0 = 3;\nfloat() t = { return (K0 || 777); };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(Opcode::Return, immediate(&p, 1.0), 0, 0));
}

// spec FTEF-27.27: an int constant, the fold of `&&` of two constants, stored to a float field
// or passed to a float parameter is the float constant
#[test]
fn an_int_constant_stored_to_a_field_or_passed_to_a_float_parameter_is_a_float() {
    let p = fte_progs(
        "entity world; .float ff; string(float f) ftos = #26; string s;\nvoid() t = { \
         world.ff = (7 && 512); s = ftos((7 && 512)); };\n",
    );
    let (world, ff, ftos, s) = (
        global(&p, "world"),
        global(&p, "ff"),
        global(&p, "ftos"),
        global(&p, "s"),
    );
    let t = body(&p, "t");
    let address = t[0].c;
    assert_eq!(
        t,
        [
            st(Opcode::Address, world, ff, address),
            st(Opcode::StorepF, immediate(&p, 1.0), address, 0),
            st(StoreF, immediate(&p, 1.0), 4, 0),
            st(Opcode::Call1, ftos, 0, 0),
            st(Opcode::StoreS, 1, s, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-27.17: `!` of an int constant folds to the int, stored as the float; `!` of an
// int value is `EQ_FNC` with the int 0; a vector times an int constant is `MUL_VF` or `MUL_FV`
// of the float
#[test]
fn not_of_an_int_and_a_vector_times_an_int_follow_the_vanilla_emulation() {
    let p = fte_progs(
        "vector gv0, gv1; float f; int i; const float K0 = 4096; const float K1 = -1;\n\
         void() t = { gv1 = gv0 * (K0 || 16354432); gv1 = (K0 || 16354432) * gv0; \
         f = !(K1 || 512); f = !i; };\n",
    );
    let (gv0, gv1, f, i) = (
        global(&p, "gv0"),
        global(&p, "gv1"),
        global(&p, "f"),
        global(&p, "i"),
    );
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[Opcode::MulVf, Opcode::MulFv, StoreF, Opcode::EqFnc, Done])
    );
    assert_eq!(t[0], st(Opcode::MulVf, gv0, immediate(&p, 1.0), gv1));
    assert_eq!(t[1], st(Opcode::MulFv, immediate(&p, 1.0), gv0, gv1));
    // FTEF-3.6: the float 0 stored is the integer 0's immediate, which has its bits.
    assert_eq!(t[2], st(StoreF, t[3].b, f, 0));
    assert_eq!((t[3].a, t[3].c), (i, f));
    assert_eq!(
        p.globals[usize::try_from(t[3].b).unwrap()].bits(),
        0,
        "the int 0"
    );
}

// spec FTEF-27.12: `1i * f`, emulated as the float multiply of its converted operands, folds to
// `f`, so an element stored by the setter is stored from the `?:` value itself
#[test]
fn an_emulated_multiply_by_one_is_its_other_operand() {
    let p = fte_progs(
        "void(string e) error = #10;\nenum { EN_A };\nfloat arr[4]; float d, g;\n\
         void() t = { arr[d & 3] = ((495 || EN_A) * (g ? 3 : d)); };\n",
    );
    let t = body(&p, "t");
    let (d, g) = (global(&p, "d"), global(&p, "g"));
    let (index, value) = (t[0].c, t[2].b);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 3.0), index),
            st(IfNot, g, 3, 0),
            st(StoreF, immediate(&p, 3.0), value, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, d, value, 0),
            st(StoreF, index, 4, 0),
            st(StoreF, value, 7, 0),
            st(Call2, global(&p, "ArraySet*arr"), 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-27.27: a float shift on a target with the integer one is `OP_LSHIFT_I` of the converted
// operands, whose integer value the expression goes on with
#[test]
fn a_float_shift_is_the_integer_shift_s_value() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nfloat top;\nvoid t(float a) { top = a + (a << 8); };\n",
    )
    .unwrap();
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let statements = &compiled.progs.statements;
    let shift = statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::LshiftI))
        .unwrap();
    assert!(
        statements
            .iter()
            .any(|s| (s.a == shift.c || s.b == shift.c) && s.op != number(qc_progs::Op::LshiftI))
    );
}

// spec FTEF-27.18: `~` of an int on a target with `OP_SUB_I` and no `OP_BITNOT_I` is the value
// taken from the int constant -1; an int's remainder by a float, with `mod` defined, converts
// the int by `OP_CONV_FTOI` and calls `mod` of the two
#[test]
fn an_ints_complement_and_mixed_remainder_are_emulated() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nint gi; int out; float gf; float r;\n\
         float(float a, float b) mod = { return a; };\n\
         void t1(void) { out = ~gi; };\nvoid t2(void) { r = gi % gf; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let t1 = body(p, "t1");
    let sub = t1.iter().find(|s| s.op == number(Op::SubI)).unwrap();
    assert_eq!((sub.b, sub.c), (global(p, "gi"), global(p, "out")));
    assert_eq!(p.globals[usize::try_from(sub.a).unwrap()].bits(), u32::MAX);
    let t2 = body(p, "t2");
    let conv = t2.iter().find(|s| s.op == number(Op::ConvFtoi)).unwrap();
    assert_eq!(conv.a, global(p, "gi"));
    let call = t2.iter().find(|s| s.a == global(p, "mod")).unwrap();
    assert_eq!(
        (call.op, call.b, call.c),
        (number(Op::Call2h), conv.c, global(p, "gf"))
    );
}

// spec FTEF-27.9: a pointer's comparison is the entity one of the same operands
#[test]
fn a_pointer_comparison_names_its_operands() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nint *p;\nfloat r;\nvoid t(void) { r = p == __NULL__; };\n",
    )
    .unwrap();
    let eq = body(&compiled.progs, "t")
        .into_iter()
        .find(|s| s.op == u32::try_from(Op::EqE.number()).unwrap())
        .unwrap();
    assert_eq!(eq.a, global(&compiled.progs, "p"));
}

// spec FTEF-27.9: an integer's store is `OP_STORE_F`, which names its operands as the store it
// replaces would
#[test]
fn an_integer_store_is_written_as_a_float_store() {
    use qc_progs::Op;
    let compiled = compile_fteqcc("int i;\nint j;\nvoid t(void) { i = j; };\n").unwrap();
    let store = body(&compiled.progs, "t")[0];
    assert_eq!(
        (store.op, store.a, store.b),
        (
            u32::try_from(Op::StoreF.number()).unwrap(),
            global(&compiled.progs, "j"),
            global(&compiled.progs, "i")
        )
    );
}

// spec FTEF-27.28: the emulated signed right shift writes both forms into one temporary, and a
// store of it is `OP_STORE_I` of that temporary, folded into neither form
#[test]
fn an_emulated_right_shift_stores_both_forms() {
    use qc_progs::Op;
    for statement in ["i = k >> 1;", "k >>= 1;"] {
        let (progs, statements) = darkplaces(statement);
        assert_eq!(
            opcodes(&statements)[..8],
            numbers([
                Op::LtI,
                Op::IfnotI,
                Op::SubI,
                Op::DivI,
                Op::SubI,
                Op::Goto,
                Op::DivI,
                Op::StoreI,
            ]),
            "{statement}"
        );
        let [test, negative, goto, positive, store] = [1, 4, 5, 6, 7].map(|at| statements[at]);
        assert_eq!((test.a, test.b), (statements[0].c, 5), "{statement}");
        assert_eq!(goto.a, 2, "{statement}");
        assert_eq!(
            (positive.a, positive.b),
            (global(&progs, "k"), immediate_int(&progs, 2))
        );
        assert_eq!((negative.c, positive.c), (store.a, store.a), "{statement}");
        let stored = if statement.starts_with('i') { "i" } else { "k" };
        assert_eq!(store.b, global(&progs, stored), "{statement}");
    }
    // Inside an expression the shift's temporary is the operand.
    let (_, statements) = darkplaces("i = (k >> 2) + (i >> 1);");
    let add = statements[14];
    assert_eq!((add.a, add.b), (statements[6].c, statements[13].c));
}

// spec FTEF-27.19: the divisor of a pointer difference is a constant, the bytes of what the
// pointers point at, as the pinned FTEQCC folds `OP_ADD_PIW` of two constants
#[test]
fn a_pointer_difference_divides_by_a_constant() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\ntypedef struct { vector o; float r; int a; int b; } node_t;\n\
         node_t *base;\nint gi;\nvoid t(node_t *n) {\n\tgi = n - base;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    assert_eq!(
        (statements[0].op, statements[0].b),
        (number(Op::SubI), global(&p, "base"))
    );
    assert_eq!(
        (
            statements[1].op,
            statements[1].a,
            words(&p, statements[1].b, 1)[0]
        ),
        (number(Op::DivI), statements[0].c, 24)
    );
    // The store folds into the division.
    assert_eq!(statements[1].c, global(&p, "gi"));
    assert_eq!(statements.len(), 3);
}

// spec FTEF-27.8, FTEF-29.13: an unsigned value stored to a float is converted by
// `OP_CONV_ITOF`, and the store folds into that statement, which writes the float itself
#[test]
fn an_unsigned_value_stored_to_a_float_is_converted_into_it() {
    let progs = compile_fteqcc(
        "#pragma target fte\n__uint u;\nint a;\n__uint8 b;\nfloat x;\nfloat y;\n\
         void() f = { x = u; y = a + b; };\n",
    )
    .unwrap()
    .progs;
    let conv = u32::try_from(qc_progs::Op::ConvItof.number()).unwrap();
    let written: Vec<i32> = body(&progs, "f")
        .iter()
        .filter(|s| s.op == conv)
        .map(|s| s.c)
        .collect();
    assert_eq!(written, [global(&progs, "x"), global(&progs, "y")]);
}

// spec FTEF-27.20: on a target without `OP_STORE_I64` a 64-bit integer is stored by
// `OP_STORE_FLD` of each of its two words, a constant 0 from the 64-bit zero's, to a definition
// and to an element at a constant index alike
#[test]
fn a_64_bit_store_without_its_opcode_is_two_field_stores() {
    let progs = compile_fteqcc(
        "__int64 l;\n__int64 m;\n__int64 la[2];\nvoid() f = { l = m; la[1] = m; l = 0; };\n",
    )
    .unwrap()
    .progs;
    let (l, m, la) = (
        global(&progs, "l"),
        global(&progs, "m"),
        global(&progs, "la"),
    );
    let statements = body(&progs, "f");
    assert_eq!(statements[0], st(Opcode::StoreFld, m, l, 0));
    assert_eq!(statements[1], st(Opcode::StoreFld, m + 1, l + 1, 0));
    assert_eq!(statements[2], st(Opcode::StoreFld, m, la + 2, 0));
    assert_eq!(statements[3], st(Opcode::StoreFld, m + 1, la + 3, 0));
    let field = numbers([qc_progs::Op::StoreFld])[0];
    assert_eq!((statements[4].op, statements[5].op), (field, field));
    assert_eq!(
        statements[5].a,
        statements[4].a + 1,
        "the zero's second word"
    );
    assert_eq!(words(&progs, statements[4].a, 2), [0, 0]);
}

// spec FTEF-27.21: a constant 0 stored by `OP_STORE_V` is read from the zero vector
// and one stored by `OP_STORE_I64` from a zero of two words, in an assignment, an element's
// store and a local's initialiser alike
#[test]
fn a_zero_is_stored_from_a_zero_of_the_stores_size() {
    let progs = fte_progs(
        "#pragma target fte\n__int64 g;\n__variant v;\nvoid() f = { local __variant l = 0; \
         local __int64 q = 0; v = 0; g = 0; v = l; g = q; };\n",
    );
    let t = body(&progs, "f");
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let zero = |at: i32, n: usize| words(&progs, at, n).iter().all(|&w| w == 0);
    for s in &t[..4] {
        let words = if s.op == number(qc_progs::Op::StoreV) {
            3
        } else {
            2
        };
        assert!(s.op == number(qc_progs::Op::StoreV) || s.op == number(qc_progs::Op::StoreI64));
        assert!(zero(s.a, words), "{s:?}");
        let def = progs
            .global_defs
            .iter()
            .find(|d| i64::from(d.ofs) == i64::from(s.a));
        assert!(
            def.is_some_and(|d| string(&progs, d.s_name) == "IMMEDIATE"),
            "{s:?}"
        );
    }
    assert_eq!((t[0].a, t[1].a), (t[2].a, t[3].a));
}

// spec FTEF-27.22: `&&` and `||` take the integer opcode when neither operand is a float, the
// mixed ones for one float, and the float ones for two, a float comparison's value among them;
// a target without them takes the float ones for all
#[test]
fn a_logic_opcode_is_chosen_by_which_operands_are_floats() {
    let globals = "float x, y;\nint i, j;\nentity e;\n";
    let of = |target: &str, test: &str| {
        names_of(&format!(
            "{target}{globals}void() f = {{ if ({test}) x = 1; }};\n"
        ))[0]
    };
    let fte = "#pragma target fte\n";
    assert_eq!(of(fte, "i && j"), "AND_I");
    assert_eq!(of(fte, "e && i"), "AND_I");
    assert_eq!(of(fte, "i && x"), "AND_IF");
    assert_eq!(of(fte, "x && i"), "AND_FI");
    assert_eq!(of(fte, "x && y"), "AND_F");
    assert_eq!(of(fte, "i || j"), "OR_I");
    assert_eq!(of(fte, "i || x"), "OR_IF");
    assert_eq!(of(fte, "x || i"), "OR_FI");
    assert_eq!(of(fte, "x || y"), "OR_F");
    let truths = names_of(&format!(
        "{fte}{globals}void() f = {{ if (x == 1 && y == 2) x = 1; }};\n"
    ));
    assert_eq!(truths[..3], ["EQ_F", "EQ_F", "AND_F"]);
    for test in ["i && j", "i && x", "x && i", "x && y"] {
        assert_eq!(of("", test), "AND_F", "{test}");
    }
}

// spec FTEF-27.22: under `lo` and `ifstring` only a string left operand is compared with the
// empty string; a float's is tested as it is (the pinned FTEQCC's statements for the source)
#[test]
fn ifstring_leaves_a_float_left_operand_of_logicops() {
    let p = fte_progs(
        "#pragma target fte\n#pragma flag enable lo\n#pragma flag enable ifstring\n\
         float() f = #1; float x; string s;\n\
         void() main = { x = (x && f()); if (s && f()) x = 2; };\n",
    );
    assert_eq!(
        names_in(&p, "main"),
        [
            "IFNOT_F", "CALL0", "AND_F", "NE_S", "IFNOT", "CALL0", "AND_F", "IFNOT", "STORE_F"
        ]
    );
}

// spec FTEF-27.22: under `ifstring` a string operand is compared with the empty string, and two
// string operands are `!(!a || !b)` and `!(!a && !b)`
#[test]
fn a_string_operand_of_a_logic_operator_is_compared_under_ifstring() {
    let head = "#pragma target fte\n#pragma flag enable ifstring\nfloat x;\nstring s, t;\n";
    let of = |test: &str| {
        let mut names = names_of(&format!("{head}void() f = {{ if ({test}) x = 1; }};\n"));
        names.truncate(names.len() - 2);
        names
    };
    assert_eq!(of("s && x"), ["NE_S", "AND_IF"]);
    assert_eq!(of("x && s"), ["NE_S", "AND_FI"]);
    assert_eq!(of("s && t"), ["NOT_S", "NOT_S", "OR_I", "NOT_I"]);
    assert_eq!(of("s || t"), ["NOT_S", "NOT_S", "AND_I", "NOT_I"]);
    // The left operand is compared `s != ""`, the right `"" != s`.
    let left = fte_progs(&format!("{head}void() f = {{ if (s && x) x = 1; }};\n"));
    let right = fte_progs(&format!("{head}void() f = {{ if (x && s) x = 1; }};\n"));
    assert_eq!(body(&left, "f")[0].a, global(&left, "s"));
    assert_eq!(body(&right, "f")[0].b, global(&right, "s"));
}

// spec FTEF-27.23: where the target has them `random` is `OP_RAND0`, `OP_RAND1` or `OP_RAND2`
// of its arguments, with no call, a store of its value folded into it
#[test]
fn random_is_the_targets_opcode_where_it_has_one() {
    let head = "#pragma target fte\nfloat() random = #7;\nfloat x, y;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(of("x = random();"), ["RAND0"]);
    assert_eq!(of("x = random(y);"), ["RAND1"]);
    assert_eq!(of("x = random(1, y);"), ["RAND2"]);
    assert_eq!(of("y = random() * random();"), ["RAND0", "RAND0", "MUL_F"]);
    let progs = fte_progs(&format!("{head}void() f = {{ x = random(1, y); }};\n"));
    let t = body(&progs, "f");
    assert_eq!(
        (t[0].a, t[0].b),
        (immediate(&progs, 1.0), global(&progs, "y"))
    );
    // The store folds into the statement, whose value is then `x`.
    assert_eq!(t[0].c, global(&progs, "x"));
}

// spec FTEF-27.24: a multiplication by the word's size whose temporary is the left operand of
// the addition after it is one `OP_ADD_PIW` of the addend and the value; any other size, and
// the other order, keep both statements
#[test]
fn a_multiply_by_the_word_size_and_an_add_are_one_statement() {
    let head = "#pragma target fte\nint i, j;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(of("i = j * 4i + 2i;"), ["ADD_PIW"]);
    assert_eq!(of("i = j * 3i + 2i;"), ["MUL_I", "ADD_I"]);
    assert_eq!(of("i = 2i + j * 4i;"), ["MUL_I", "ADD_I"]);
    let progs = fte_progs(&format!("{head}void() f = {{ i = j * 4i + 2i; }};\n"));
    let t = body(&progs, "f");
    assert_eq!(words(&progs, t[0].a, 1), [2]);
    assert_eq!((t[0].b, t[0].c), (global(&progs, "j"), global(&progs, "i")));
}

// spec FTEF-27.25: a vector's first component that is an integer is stored by `OP_STORE_IF`
// after the statement that made it, which it does not fold into
#[test]
fn an_integer_first_component_is_stored_by_its_conversion() {
    assert_eq!(
        names_in(&menu_progs(), "va"),
        ["LOADF_I", "STORE_IF", "STORE_F", "STORE_F", "STORE_V"]
    );
}

// spec FTEF-27.21: a constant 0 passed for a vector parameter is stored from the zero vector,
// not from the one word of the constant and the two globals after it
#[test]
fn a_zero_argument_of_a_vector_parameter_reads_the_zero_vector() {
    let p = fte_progs(
        "void(float a, vector v) two = #3;\nfloat g;\nvoid() t = { two(g, 0); two(g, 0i); };\n",
    );
    let zero = immediate_vector(&p, [0.0; 3]);
    let stores: Vec<_> = body(&p, "t")
        .into_iter()
        .filter(|s| s.op == u32::from(StoreV.number()))
        .collect();
    assert_eq!(stores.len(), 2);
    for store in stores {
        assert_eq!(store, st(StoreV, zero, 7, 0));
    }
}

// spec FTEF-27.23: on a Hexen II format `random`'s opcode names no result and its value is the
// return global's, copied out before the next one
// spec FTEF-27.26: `randomv`'s is too
// spec FTE-24.4: a Hexen II format's calls are written as `OP_CALL1` to `OP_CALL8`, their first
// two arguments operands
#[test]
fn a_hexen_ii_target_reads_random_from_the_return_global() {
    for target in ["h2", "fteh2"] {
        let p = fte_progs(&format!(
            "#pragma target {target}\nvector v; vector a; float x; float y;\n\
             vector() randomv = #8;\nfloat() random = #7;\nvoid(vector p, float q) take = #1;\n\
             void() f = {{ v = randomv(a); x = random(y) + random(1, 2); take(a, x); }};\n"
        ));
        let f = body(&p, "f");
        let call = f.iter().find(|s| s.a == global(&p, "take")).unwrap();
        assert_eq!(
            *call,
            st(
                Opcode::Call2,
                global(&p, "take"),
                global(&p, "a"),
                global(&p, "x")
            ),
            "{target}"
        );
        if target == "fteh2" {
            assert_eq!(names_in(&p, "f")[..2], ["RANDV1", "RAND1"]);
            continue;
        }
        assert_eq!(
            names_in(&p, "f")[..6],
            ["RANDV1", "STORE_V", "RAND1", "STORE_F", "RAND2", "ADD_F"]
        );
        assert_eq!((f[0].a, f[0].c), (global(&p, "a"), 0), "no result operand");
        assert_eq!(f[1], st(StoreV, 1, global(&p, "v"), 0));
        assert_eq!((f[3].a, f[5].a, f[5].b), (1, f[3].b, 1));
    }
}

// spec FTEF-27.26: `randomv` on a target with no `OP_RANDV0` calls the function three times,
// each value written to a word of the return global, scaled by that word of the scale, `low`
// then added.
// spec FTEF-32.12: `autocvar(NAME, default)` is the `autocvar_NAME` global, given the default.
// spec FTEF-17.22: an intrinsic's global is made where its name is read, before its
// arguments.
#[test]
fn intrinsics_lower() {
    for pragma in ["", "#pragma target fte", "#pragma target hexen2"] {
        let source = format!(
            "{pragma}\nvector v, w; float g; string s; float(float x) r = #9; \
             vector() vf = #10;\n\
             void() t = {{ v = randomv(); v = randomv(v); v = randomv(v, '1 1 1'); \
             v = randomv(r(1) * v); v = randomv('0 0 0', '1 2 3'); v = randomv(vf()); \
             v = randomv(v, w) + randomv(); }};\n\
             void() u = {{ g = autocvar(foo, 3); g = autocvar(bar, 2, \"x\") + 1; \
             s = autocvar(s1, \"hello\"); v = autocvar(v1, [1, 2, 3]); \
             if (autocvar(k, 0)) g = 1; }};\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.8: an operand or a stored value of another basic type is converted by the
// conversion opcodes from its type, each folded, emitted or emulated in turn.
// spec FTEF-27.27: a conversion the target lacks is `a / 1i` or `a * 1i`.
// spec FTEF-27.2: an opcode the target lacks is emulated: an operand converted then another
// opcode, the operands swapped, or another opcode instead.
// spec FTEF-27.9: an `OP_STORE_I` the target lacks is written as `OP_STORE_F`.
#[test]
fn conversions_and_emulations_lower() {
    let source = "float g, h; int k, n; __uint u; vector v;\n\
         void() t = { g = k; k = g; k = 2; g = k = 3; local int j = 3; local int m = g; \
         local float f = k; n = k + 1; g = k * h; g = h / k; if (k < g) g = 1; \
         if (g >= k) g = 2; g = k / 2; v = v / g; u = k; k = u; g = u; };\n";
    // spec FTEF-27.5: the standard and Hexen II targets have no `OP_STORE_I`, so the body is
    // refused there.
    for (pragma, lowered) in [
        ("#pragma target standard", 0),
        ("#pragma target fte", 1),
        ("#pragma target fte_5529", 1),
        ("#pragma target hexen2", 0),
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
    // FTEF-27.24: an integer sum on a target that has one, `OP_ADD_PIW` after `OP_MUL_I` by
    // a word's size.
    let integers = "#pragma target fte\nint k, n; __uint u; float g;\n\
         void() t = { u = u + k; n = k + n; n = k * 4 + n; n = n + 1; };\n";
    let report = fteqcc_report(integers.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-27.22: on a target with no logic opcode but the float ones, a vector in `&&` or `||`
// under `vectorlogic` is first its dot product with itself, and then a float; without the flag
// it is read as it is.
#[test]
fn vector_logic_lowers() {
    let source = "float g, f; vector v; entity self; .vector angles, mangle, pos2, velocity;\n\
         vector VEC_ORIGIN = '0 0 0';\n\
         void() t1 = { if (self.angles && self.mangle == VEC_ORIGIN) g = 1; };\n\
         void() t2 = { if (self.pos2 && !self.velocity) g = 1; };\n\
         void() t3 = { g = f && v; }; void() t4 = { if (f || v) g = 2; };\n";
    for pragma in [
        "#pragma target standard",
        "#pragma target standard\n#pragma flag disable vectorlogic",
        "#pragma target fte",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-27.22: under `ifstring` a string in `&&` or `||` is first compared with `\"\"`, the
// left operand's first, and two strings are `!(!a || !b)` or `!(!a && !b)`; without it a string
// is read as it is.
#[test]
fn string_logic_lowers() {
    let source = "float g, f; string s; vector v;\n\
         void() t1 = { if (s && f) g = 1; }; void() t2 = { if (f || s) g = 1; };\n\
         void() t3 = { if (s || v) g = 1; }; void() t4 = { if (s && s) g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        for flag in ["enable", "disable"] {
            let source = format!("{pragma}\n#pragma flag {flag} ifstring\n{source}");
            let report = fteqcc_report(source.as_bytes());
            assert_eq!(report.lowered, 4, "{pragma} {flag}: {report:?}");
            assert!(report.gaps.is_empty(), "{pragma} {flag}: {report:?}");
        }
    }
}

// spec FTEF-27.9: an integer's or a pointer's field is loaded for its update by its own load, or
// on a target without it by `OP_LOAD_F`, into a temporary
#[test]
fn field_updates_lower() {
    let source = "entity self;\n.int n;\n.float *fp;\nvoid end_sys_fields;\nint r;\n\
         void t(entity e) { r = e.n++; e.n++; e.n += 2; e.fp++; r = e.n; };\n";
    for pragma in ["fte", "qss"] {
        let report = fteqcc_report(format!("#pragma target {pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.27: a float shift the target lacks is the integer shift of both operands made
// integers by `OP_CONV_FTOI`, its value an integer.
#[test]
fn float_shifts_lower() {
    let source = "int k; float g; float f; entity e; .float fl;\n\
         void() t1 = { f = f << 2; f = f >> g; f = 1 << f; f = (f << 2) + 1; k = f << 2; };\n\
         void() t2 = { f <<= 2; f >>= g; e.fl <<= 1; if (f << 1) f = 0; };\n";
    // The standard target has no integer shift; its float shift calls helpers, not covered.
    for (pragma, lowered) in [("#pragma target fte", 2), ("#pragma target standard", 0)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.25: an integer component of `[x, y, z]` is stored by `OP_STORE_IF`, which folds
// into no statement; FTEF-30.7: one with two null components beside it is made a float for
// `OP_MUL_VF`.
#[test]
fn integer_vector_components_lower() {
    let source = "int i; float f; vector v; int(float x) ri = #9;\n\
         void() t1 = { v = [i, 0, 0]; v = [i]; v = [ri(2), 0, 0]; v = [3i, 2, 1]; };\n\
         void() t2 = { v = [i, f, 0]; v = [f, i, i]; v = [3i, f, 0]; };\n\
         void() t3 = { v = [ri(1), f, 0]; v = [f, ri(1)]; v = [i + 1i, f, 0]; };\n";
    // The standard target emulates `OP_STORE_IF` by statements the check does not hold yet.
    for (pragma, lowered) in [("#pragma target fte", 3), ("#pragma target standard", 1)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.27: a local's initialiser converted by the program's helper is a call of it,
// not the arithmetic a target with no helper is given.
#[test]
fn a_local_converted_by_a_helper_is_lowered_as_its_call() {
    let report = fteqcc_report(
        b"#pragma target standard\nint k; float(int i) itof = #1;\n\
          void() t = { local float f = k; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-27.5: a body with a statement whose opcode the target lacks is refused, as FTEQCC
// reports it ("not valid for target"): a struct of a narrow member stored through a pointer is
// loaded by `OP_LOADP_I`, which the standard target has not; the FTE target has it
#[test]
fn a_statement_the_target_lacks_refuses_the_body() {
    let source = "typedef struct { __int8 a; } s_t;\ns_t g;\nvoid(s_t *p) t = { *p = g; };\n";
    assert_eq!(
        fteqcc_outcome(source, "t"),
        Outcome::Refused(lower::Gap::Target(qc_progs::Op::LoadpI))
    );
    assert_eq!(
        fteqcc_outcome(&format!("#pragma target fte\n{source}"), "t"),
        Outcome::Lowered
    );
}

// spec FTEF-27.5: an opcode the target has is not refused: a build reads each file at the target
// its analysis read it at (L-25, COMP-2), a `#pragma target fte` in the module's source-form
// `progs.src` or in the compiled file itself, and refuses `ADD_I` with E0320 only under id's
#[test]
fn a_build_reads_the_target_a_pragma_sets() {
    let refused = |root: &str, file: &str| {
        let mut db = Db::new();
        db.set_dialect(qc_sema::Dialect::Fteqcc);
        for (i, (name, text)) in [("progs.src", root), ("a.qc", file)]
            .into_iter()
            .enumerate()
        {
            db.set_file(
                FileId::new(i),
                PathBuf::from(name),
                text.as_bytes().to_vec(),
            );
        }
        let input = ModuleInput {
            root: Some(FileId::new(0)),
            compiled: vec![FileId::new(0), FileId::new(1)],
            ..ModuleInput::default()
        };
        // Integer arithmetic is not lowered yet (L-08, #192), so only the target's refusal is read.
        matches!(
            compile_module(&mut db, &input, |_| "a.qc".to_owned()),
            Err(CompileError::Diagnostics(errors))
                if errors.iter().any(|e| e.diagnostic.code == qc_diag::Code::E0320)
        )
    };
    let adds = "int a;\nint b;\nvoid f() { a = a + b; };\n";
    assert!(!refused("#pragma target fte\n", adds));
    assert!(!refused("", &format!("#pragma target fte\n{adds}")));
    assert!(refused("", adds));
}

// spec FTEF-27.29: on a target with no `OP_CROSS_V`, `a >< b` is a vector taken first and each
// of its words `MUL_F`, `MUL_F` and `SUB_F` of the operands' other words, in word order, no
// product in a word of the vector
#[test]
fn a_cross_product_is_expanded_word_by_word() {
    let p = fte_progs("vector a, b, v;\nvoid() f = { v = a >< b; };\n");
    let (a, b, v) = (global(&p, "a"), global(&p, "b"), global(&p, "v"));
    let f = body(&p, "f");
    let product = f[2].c;
    let words = [(1, 2), (2, 0), (0, 1)];
    for (at, (i, j)) in (0..).zip(words) {
        let step = &f[at * 3..at * 3 + 3];
        assert_eq!((step[0].op, step[0].a, step[0].b), (1, a + i, b + j));
        assert_eq!((step[1].op, step[1].a, step[1].b), (1, a + j, b + i));
        for product_word in [step[0].c, step[1].c] {
            assert!(!(product..product + 3).contains(&product_word), "{f:?}");
        }
        let word = product + i32::try_from(at).unwrap();
        assert_eq!(step[2], st(SubF, step[0].c, step[1].c, word));
    }
    assert_eq!(f[9..], [st(StoreV, product, v, 0), st(Done, 0, 0, 0)]);
}

// spec FTEF-27.30: on a target with no `OP_SPACESHIP_F`, `a <=> b` is `SUB_F`, `GT_F` with 0 into
// the value, an `IFNOT` of `LT_F` with 0, and -1 stored into the value
#[test]
fn a_float_spaceship_is_a_signed_difference() {
    let p = fte_progs("float x, y, r;\nvoid() f = { r = x <=> y; };\n");
    let (x, y) = (global(&p, "x"), global(&p, "y"));
    let f = body(&p, "f");
    let difference = f[0].c;
    assert_eq!(f[0], st(SubF, x, y, difference), "{f:?}");
    let value = f[1].c;
    assert_eq!(
        (f[1].op, f[1].a),
        (u32::from(Gt.number()), difference),
        "{f:?}"
    );
    assert_eq!(
        (f[2].op, f[2].a),
        (u32::from(Lt.number()), difference),
        "{f:?}"
    );
    assert_eq!(
        (f[3].op, f[3].a, f[3].b),
        (u32::from(IfNot.number()), f[2].c, 2),
        "{f:?}"
    );
    assert_eq!(
        (f[4].op, f[4].b),
        (u32::from(StoreF.number()), value),
        "{f:?}"
    );
    assert_eq!(words(&p, f[4].a, 1), [(-1.0_f32).to_bits()]);
    assert_eq!(f[5], st(StoreF, value, global(&p, "r"), 0), "{f:?}");
}
