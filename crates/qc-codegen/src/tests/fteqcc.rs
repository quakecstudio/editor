// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEQCC's constructs on the vanilla opcodes: `docs/spec/dialect-fteqcc-rerelease.md`. The
//! expected statements follow FTEQCC's lowering as each statement quotes it; a temporary is
//! read from the statement that made it.

use qc_diag::Code;
use qc_progs::opcode::Opcode::{
    self, AddF, And, BitAnd, BitOr, Call1, Call2, Call3, DivF, Done, EqF, Goto, If, IfNot, LoadF,
    LoadV, Lt, MulF, MulV, MulVf, NotF, NotS, NotV, Return, StoreF, StoreS, StoreV, SubF, SubV,
};
use qc_progs::{PROGS_DEF_SAVEGLOBAL, ProgsFile, Statement};

use super::{
    body, compile_fteqcc, fte_files, fte_progs, function, global, immediate, immediate_int,
    immediate_string, immediate_vector, st, string, words,
};
use crate::{CompileError, Internal};

/// The opcodes of `statements`, in order.
fn opcodes(statements: &[Statement]) -> Vec<u32> {
    statements.iter().map(|s| s.op).collect()
}

fn ops(list: &[Opcode]) -> Vec<u32> {
    list.iter().map(|o| u32::from(o.number())).collect()
}

/// The words of the global `name`.
fn global_words(p: &ProgsFile, name: &str, n: usize) -> Vec<u32> {
    words(p, global(p, name), n)
}

/// The string table offset of `text`, as a word.
fn string_word(p: &ProgsFile, text: &str) -> u32 {
    let mut at = 0;
    while at < p.strings.len() {
        if string(p, i32::try_from(at).unwrap()) == text {
            return u32::try_from(at).unwrap();
        }
        at += 1;
    }
    panic!("no string {text}");
}

const STRUCT: &str = "typedef struct { string m; float f; } P;\n";

// spec FTE-13.10: an array takes its elements' words in turn, written from its aggregate
// initialiser; a vector array makes no component definitions
#[test]
fn an_array_is_its_elements_in_consecutive_globals() {
    let p = fte_progs(
        "string s[] = { \"a\", \"b\" };\nfloat f[3] = { 1, 2, 3 };\nvector v[2];\nfloat after;\n",
    );
    assert_eq!(
        global_words(&p, "s", 2),
        [string_word(&p, "a"), string_word(&p, "b")]
    );
    assert_eq!(
        global_words(&p, "f", 3),
        [1.0_f32.to_bits(), 2.0_f32.to_bits(), 3.0_f32.to_bits()]
    );
    assert_eq!(global(&p, "after"), global(&p, "v") + 6);
    assert!(p.global_defs.iter().all(|d| string(&p, d.s_name) != "v_x"));
}

// spec FTE-13.16: an array's size literal is an immediate made before the array's globals,
// which a later use of the same value shares
#[test]
fn an_arrays_size_literal_is_an_immediate_before_its_globals() {
    let p = fte_progs(
        "float before;\nfloat arr[4];\nstring sarr[3];\nfloat g;\nvoid() t = { g = 3; g = 4; };\n",
    );
    let (before, arr, sarr) = (global(&p, "before"), global(&p, "arr"), global(&p, "sarr"));
    assert_eq!((arr, sarr), (before + 2, arr + 5));
    assert_eq!(
        (immediate(&p, 4.0), immediate(&p, 3.0)),
        (before + 1, arr + 4)
    );
}

// spec FTE-13.17: a subscript as a statement of its own computes its index and calls no getter,
// a vector array's index multiplied by 3; and FTE-13.8: the setter a later store needs is the
// first accessor made, so its definition comes before the getter's
#[test]
fn a_bare_subscript_statement_computes_its_index_and_reads_nothing() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; vector varr[2]; float d;\nvoid() t = { \
         arr[d & 3]; (varr[d & 1]); arr[d & 3] = d; d = arr[d]; };\n",
    );
    let (d, get, set) = (
        global(&p, "d"),
        global(&p, "ArrayGet*arr"),
        global(&p, "ArraySet*arr"),
    );
    let t = body(&p, "t");
    let (i, j, m) = (t[0].c, t[1].c, t[2].c);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 3.0), i),
            st(BitAnd, d, immediate(&p, 1.0), j),
            st(MulF, j, immediate(&p, 3.0), m),
            st(BitAnd, d, immediate(&p, 3.0), 4),
            st(StoreF, d, 7, 0),
            st(Call2, set, 0, 0),
            st(StoreF, d, 4, 0),
            st(Opcode::Call1, get, 0, 0),
            st(StoreF, 1, d, 0),
            st(Done, 0, 0, 0),
        ]
    );
    assert!(set < get);
}

// spec FTEF-26.13, FTEF-26.14: a component of a vector literal is a constant, so an index
// `('7 16384 3'.y) & 1` folds and the store is to the element's global with no setter
#[test]
fn a_vector_literals_component_is_a_constant_index() {
    let p = fte_progs(
        "void(string e) error = #10;\nstring sarr[3]; string s;\nvoid() t = { \
         sarr[(('7 16384 3').y) & 1] = s; };\n",
    );
    let (s, sarr) = (global(&p, "s"), global(&p, "sarr"));
    assert_eq!(
        body(&p, "t"),
        [st(Opcode::StoreS, s, sarr, 0), st(Done, 0, 0, 0)]
    );
    assert!(
        p.functions
            .iter()
            .all(|f| !string(&p, f.s_name).starts_with("ArraySet"))
    );
}

// spec FTE-15.9: a constant initialised with a literal is followed by the literal's IMMEDIATE
// record at its slot, and an enum item's IMMEDIATE record comes before the item's
#[test]
fn constants_and_enum_items_share_their_slot_with_an_immediate_record() {
    let p = fte_progs(
        "const float K0 = 1;\nenum { EN_A, EN_B = 3 };\nfloat x;\nvoid() t = { x = 1; x = 0; };\n",
    );
    let records: Vec<(String, i32)> = p
        .global_defs
        .iter()
        .map(|d| (string(&p, d.s_name), i32::try_from(d.ofs).unwrap()))
        .skip_while(|(name, _)| name != "K0")
        .take(7)
        .collect();
    let k0 = global(&p, "K0");
    assert_eq!(
        records,
        [
            ("K0".to_owned(), k0),
            ("IMMEDIATE".to_owned(), k0),
            ("IMMEDIATE".to_owned(), k0 + 1),
            ("EN_A".to_owned(), k0 + 1),
            ("IMMEDIATE".to_owned(), k0 + 2),
            ("EN_B".to_owned(), k0 + 2),
            ("x".to_owned(), k0 + 3),
        ]
    );
    let x = global(&p, "x");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, k0, x, 0),
            st(StoreF, k0 + 1, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-21.9: a function's parameters and locals are one block after every immediate of the
// module, and the blocks follow the records' order
// spec FTE-21.8: a temporary no call separates from its reads is one of the module's shared
// temporaries, laid out after every block, and one still held takes a new one
#[test]
fn a_functions_locals_and_temporaries_are_one_block_after_the_immediates() {
    let p = fte_progs(
        "float x;\nvoid(float p) t = { local float a; a = 2; x = a * 3 + p; };\n\
         void() u = { x = x * 4; };\n",
    );
    let (x, t, u) = (global(&p, "x"), function(&p, "t"), function(&p, "u"));
    let (two, three, four) = (immediate(&p, 2.0), immediate(&p, 3.0), immediate(&p, 4.0));
    let base = t.parm_start;
    assert!(
        two < base && three < base && four < base,
        "{two} {three} {four} < {base}"
    );
    // `p` and `a`; the product's temporary and the sum's, which the fold into `x` leaves
    // unused, are shared, after `u`'s empty block, the sum's a second one, since the product
    // is still read by the statement that makes it.
    assert_eq!(t.locals, 2);
    assert_eq!((u.parm_start, u.locals), (base + 2, 0));
    let shared = u.parm_start;
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, two, base + 1, 0),
            st(MulF, base + 1, three, shared),
            st(AddF, shared, base, x),
            st(Done, 0, 0, 0),
        ]
    );
    assert_eq!(body(&p, "u"), [st(MulF, x, four, x), st(Done, 0, 0, 0)]);
    assert_eq!(p.globals.len(), usize::try_from(shared + 2).unwrap());
}

// spec FTE-13.6: a constant index is the element's global, with no statement
#[test]
fn a_constant_index_is_the_elements_global() {
    let p = fte_progs("float f[3] = { 1, 2, 3 };\nfloat g;\nvoid() t = { g = f[2]; f[1] = g; };\n");
    let (f, g) = (global(&p, "f"), global(&p, "g"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, f + 2, g, 0),
            st(StoreF, g, f + 1, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.2: with both operands constant the arithmetic opcodes fold, as FTEQCC's
// default `opt_constantarithmatic` does, reading a named constant
// with QCC_SRef_EvalConst
// spec FTEF-31.10: the folded constant index is the element's global, so no ArrayGet* is made
#[test]
fn a_constant_arithmetic_index_folds_and_needs_no_accessor() {
    // `base` has a float index 0 (a file-level initialised non-var is a constant, FTEF-19.3),
    // so `s[base + 2]` folds to `s[2]` and reads the element directly, as FTEQCC does with
    // `opt_constantarithmatic` on, its default.
    let p = fte_progs(
        "float base = 0;\nstring s[] = { \"a\", \"b\", \"c\", \"d\" };\nstring r;\n\
         void() t = { r = s[base + 2]; };\n",
    );
    let (s, r) = (global(&p, "s"), global(&p, "r"));
    assert_eq!(
        body(&p, "t"),
        [st(StoreS, s + 2, r, 0), st(Done, 0, 0, 0)],
        "the index folds to 2 and the element is read directly"
    );
    // No getter is generated, since no subscript needs a runtime index.
    assert!(
        p.global_defs
            .iter()
            .all(|d| string(&p, d.s_name) != "ArrayGet*s"),
        "a constant-folding index makes no ArrayGet* accessor"
    );
}

// spec FTEF-26.2: an arithmetic operator of two constants folds to the constant of its value,
// computed in f32 as the opcode computes it: each product and sum rounded in turn, the dot
// product `(a0*b0 + a1*b1) + a2*b2`; the store of it is the function's one statement
#[test]
fn constant_arithmetic_folds_to_its_value() {
    for (expr, value) in [
        ("0.1 + 0.2", 0.1_f32 + 0.2_f32),
        ("3 - 5", -2.0),
        ("0.1 * 3", 0.1_f32 * 3.0),
        ("1 / 3", 1.0_f32 / 3.0),
        ("'0.1 2 3' * '0.7 5 6'", (0.1_f32 * 0.7 + 10.0) + 18.0),
        // `(1e8 + -1e8) + 1` is 1; summed from the right, `-1e8 + 1` rounds to `-1e8`.
        ("'10000 10000 1' * '10000 -10000 1'", 1.0),
    ] {
        let p = fte_progs(&format!("float r;\nvoid() f = {{ r = {expr}; }};\n"));
        let f = body(&p, "f");
        assert_eq!(opcodes(&f), ops(&[StoreF, Done]), "{expr}");
        assert_eq!(words(&p, f[0].a, 1), [value.to_bits()], "{expr}");
    }
    for (expr, value) in [
        ("'1 2 3' + '0.5 0.5 0.5'", [1.5_f32, 2.5, 3.5]),
        ("'1 2 3' - '0.1 1 1'", [1.0 - 0.1, 1.0, 2.0]),
        ("0.1 * '1 2 3'", [0.1, 0.2, 0.1 * 3.0]),
        ("'1 2 3' * 0.1", [0.1, 0.2, 3.0 * 0.1]),
    ] {
        let p = fte_progs(&format!("vector v;\nvoid() f = {{ v = {expr}; }};\n"));
        let f = body(&p, "f");
        assert_eq!(opcodes(&f), ops(&[StoreV, Done]), "{expr}");
        assert_eq!(words(&p, f[0].a, 3), value.map(f32::to_bits), "{expr}");
    }
}

// spec FTE-13.6: a constant index outside the array is not lowered
#[test]
fn a_constant_index_outside_the_array_is_not_lowered() {
    let result = compile_fteqcc("float f[3];\nfloat g;\nvoid() t = { g = f[3]; };\n");
    assert!(
        matches!(
            result,
            Err(CompileError::Internal {
                internal: Internal::Unlowered,
                ..
            })
        ),
        "{result:?}"
    );
}

// spec FTE-13.12: a subscript by a value calls the array's getter with the index
#[test]
fn a_subscript_by_a_value_calls_the_getter() {
    let p = fte_progs(
        "void(string e) error = #10;\nstring s[] = { \"a\", \"b\" };\nstring r;\n\
         void(float i) t = { r = s[i]; };\n",
    );
    let (i, r) = (global(&p, "i"), global(&p, "r"));
    let getter = global(&p, "ArrayGet*s");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, i, 4, 0),
            st(Call1, getter, 0, 0),
            st(StoreS, 1, r, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-13.12: a struct element's member is read at the index times the element's words
// plus the member's word; a whole element a word at a time
#[test]
fn a_struct_elements_words_are_read_one_at_a_time() {
    let p = fte_progs(&format!(
        "void(string e) error = #10;\n{STRUCT}P ps[] = {{ {{ \"x\", 1 }}, {{ \"y\", 2 }} }};\n\
         float g;\nP q;\nvoid(float i) t = {{ g = ps[i].f; }};\nvoid(float i) u = {{ q = ps[i]; }};\n"
    ));
    let getter = global(&p, "ArrayGet*ps");
    let (two, one, g) = (immediate(&p, 2.0), immediate(&p, 1.0), global(&p, "g"));
    let t = body(&p, "t");
    let i = global(&p, "i");
    assert_eq!(opcodes(&t), ops(&[MulF, AddF, Call1, StoreF, Done]));
    assert_eq!((t[0].a, t[0].b), (i, two));
    // FTE-18.12: the sum is written straight to the slot.
    assert_eq!(t[1], st(AddF, t[0].c, one, 4));
    assert_eq!(t[2], st(Call1, getter, 0, 0));
    assert_eq!(t[3], st(StoreF, 1, g, 0));
    let u = body(&p, "u");
    // The index is read again for the second word, so its first store is not folded; the
    // sum for the second word is (FTE-18.12).
    assert_eq!(
        opcodes(&u),
        ops(&[
            MulF, StoreF, Call1, StoreF, AddF, Call1, StoreF, StoreF, StoreF, Done
        ])
    );
    assert_eq!(u[1], st(StoreF, u[0].c, 4, 0));
    assert_eq!(u[4], st(AddF, u[0].c, one, 4));
    let temp = u[3].b;
    assert_eq!(u[6].b, temp + 1);
    let q = global(&p, "q");
    assert_eq!(u[7], st(StoreF, temp, q, 0));
    assert_eq!(u[8], st(StoreF, temp + 1, q + 1, 0));
}

// spec FTE-13.12: a vector array's index in words is divided by 3 for the getter
#[test]
fn a_vector_elements_index_is_divided_by_three() {
    let p = fte_progs(
        "void(string e) error = #10;\nvector va[2];\nvector r;\nvoid(float i) t = { r = va[i]; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(opcodes(&t), ops(&[MulF, DivF, Call1, StoreV, Done]));
    let three = immediate(&p, 3.0);
    assert_eq!((t[0].b, t[1].a, t[1].b, t[1].c), (three, t[0].c, three, 4));
    assert_eq!(t[3], st(StoreV, 1, global(&p, "r"), 0));
}

// spec FTE-13.8: a getter checks the index is not negative, returns the word the ladder finds,
// else calls `error` and returns the last word
#[test]
fn a_getter_is_a_ladder_with_a_bounds_error() {
    let p = fte_progs(
        "void(string e) error = #10;\nstring s[] = { \"a\", \"b\" };\nstring r;\n\
         void(float i) t = { r = s[i]; };\n",
    );
    let getter = function(&p, "ArrayGet*s");
    assert_eq!(
        (getter.numparms, getter.parm_size[0], getter.locals),
        (1, 1, 1)
    );
    let index = getter.parm_start;
    let s = global(&p, "s");
    let g = body(&p, "ArrayGet*s");
    let (zero, one, two) = (immediate(&p, 0.0), immediate(&p, 1.0), immediate(&p, 2.0));
    let message = immediate_string(&p, "bounds check failed\n");
    let error = global(&p, "error");
    assert_eq!(
        g,
        [
            st(Lt, index, zero, g[0].c),
            st(If, g[0].c, 7, 0),
            st(Lt, index, one, g[2].c),
            st(IfNot, g[2].c, 2, 0),
            st(Return, s, 0, 0),
            st(Lt, index, two, g[5].c),
            st(IfNot, g[5].c, 2, 0),
            st(Return, s + 1, 0, 0),
            st(StoreF, message, 4, 0),
            st(Call1, error, 0, 0),
            st(Return, s + 1, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-13.8: more than four slots are halved with a test that skips the lower half
#[test]
fn a_getter_of_more_than_four_slots_skips_a_half() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat f[6];\nfloat r;\nvoid(float i) t = { r = f[i]; };\n",
    );
    let g = body(&p, "ArrayGet*f");
    let index = function(&p, "ArrayGet*f").parm_start;
    // After the bounds test: `LT index, 4` and `IFNOT` past the nine statements of slots 0 to 2.
    assert_eq!(
        (g[2].op, g[2].a, g[2].b),
        (u32::from(Lt.number()), index, immediate(&p, 4.0))
    );
    assert_eq!(g[3], st(IfNot, g[2].c, 10, 0));
    assert_eq!(g[13], st(Lt, index, immediate(&p, 4.0), g[13].c));
    // Two halves of nine statements, then the error call, the last return and DONE.
    assert_eq!(g.len(), 2 + 2 + 9 + 9 + 2 + 2);
    assert_eq!(g[g.len() - 2], st(Return, global(&p, "f") + 5, 0, 0));
}

// spec FTE-13.8: with `sprintf` defined the bounds error formats the index and the slots
#[test]
fn a_getter_formats_its_bounds_error_with_sprintf() {
    let p = fte_progs(
        "void(string e) error = #10;\nstring(...) sprintf = #11;\nfloat f[2];\nfloat r;\n\
         void(float i) t = { r = f[i]; };\n",
    );
    let g = body(&p, "ArrayGet*f");
    let index = function(&p, "ArrayGet*f").parm_start;
    let format = immediate_string(&p, "bounds check failed (0 <= %g < %g is false)\n");
    let tail = &g[g.len() - 8..];
    assert_eq!(
        tail,
        [
            st(StoreF, format, 4, 0),
            st(StoreF, index, 7, 0),
            st(StoreF, immediate(&p, 2.0), 10, 0),
            st(Call3, global(&p, "sprintf"), 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, global(&p, "error"), 0, 0),
            st(Return, global(&p, "f") + 1, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-13.9: `length` is a float immediate of the element count
#[test]
fn an_arrays_length_is_a_float_immediate() {
    let p = fte_progs(
        "string s[] = { \"a\", \"b\", \"c\" };\nfloat n;\nvoid() t = { n = s.length; };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 3.0), global(&p, "n"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-14.5: a struct takes its layout's words, and a member is its word
#[test]
fn a_struct_member_is_a_word_of_the_struct() {
    let p = fte_progs(&format!(
        "{STRUCT}P p;\nfloat after;\nfloat g;\nvoid() t = {{ g = p.f; p.f = 3; }};\n"
    ));
    let (p_ofs, g) = (global(&p, "p"), global(&p, "g"));
    assert_eq!(global(&p, "after"), p_ofs + 2);
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, p_ofs + 1, g, 0),
            st(StoreF, immediate(&p, 3.0), p_ofs + 1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-14.6: a struct is copied by STORE_V for each three words and STORE_F for the rest
#[test]
fn a_struct_is_copied_by_word_groups() {
    let p =
        fte_progs("typedef struct { vector v; float f; } Q;\nQ a;\nQ b;\nvoid() t = { b = a; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreV, a, b, 0),
            st(StoreF, a + 3, b + 3, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-14.7: a struct's initialiser writes each member at its word, an array one group per
// element
#[test]
fn a_struct_initialiser_writes_its_members_in_order() {
    let p = fte_progs(&format!(
        "{STRUCT}P ps[] = {{ {{ \"x\", 1 }}, {{ \"y\", 2 }} }};\n"
    ));
    assert_eq!(
        global_words(&p, "ps", 4),
        [
            string_word(&p, "x"),
            1.0_f32.to_bits(),
            string_word(&p, "y"),
            2.0_f32.to_bits()
        ]
    );
}

// spec FTE-15.5: each enum item is a constant global made in order with its value
#[test]
fn enum_items_are_initialised_globals_in_order() {
    let p = fte_progs("enum { A, B = 5, C };\n");
    let (a, b, c) = (global(&p, "A"), global(&p, "B"), global(&p, "C"));
    assert_eq!((b, c), (a + 1, a + 2));
    assert_eq!(
        words(&p, a, 3),
        [0.0_f32.to_bits(), 5.0_f32.to_bits(), 6.0_f32.to_bits()]
    );
}

// spec FTE-15.6: a named enum's type is its base type
#[test]
fn a_named_enum_is_its_base_type() {
    let p = fte_progs("enum E { A, B };\nfloat(E e) f = { return e + B; };\n");
    let f = body(&p, "f");
    assert_eq!(opcodes(&f), ops(&[AddF, Return, Done]));
    assert_eq!((f[0].a, f[0].b), (global(&p, "e"), global(&p, "B")));
}

// spec FTE-15.7: an `enum : int` item read as a float is its value converted
#[test]
fn an_int_enum_item_is_its_float_value() {
    let p = fte_progs("enum : int { A, B };\nfloat g;\nvoid() t = { g = B; };\n");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 1.0), global(&p, "g"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-19.7: `a ^ b` is `(a & ~b) | (b & ~a)`, each `~x` as `-1 - x`; `^=` stores it
#[test]
fn xor_is_emulated() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a ^ b; a ^= b; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    let minus_one = immediate(&p, -1.0);
    let t = body(&p, "t");
    assert_eq!(t[0], st(SubF, minus_one, b, t[0].c));
    assert_eq!(t[1], st(BitAnd, a, t[0].c, t[1].c));
    assert_eq!(t[2], st(SubF, minus_one, a, t[2].c));
    assert_eq!(t[3], st(BitAnd, b, t[2].c, t[3].c));
    // FTEF-29.13: the last operator writes `c`, as the pinned FTEQCC writes it.
    assert_eq!(t[4], st(BitOr, t[1].c, t[3].c, c));
    assert_eq!(
        opcodes(&t[5..]),
        ops(&[SubF, BitAnd, SubF, BitAnd, BitOr, Done])
    );
    assert_eq!(t[9].c, a);
}

// spec FTE-19.8: `a % b` is `a - b * (a/b | a/b)` without a `mod` function
#[test]
fn modulo_is_emulated() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a % b; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(DivF, a, b, t[0].c));
    assert_eq!(t[1], st(BitOr, t[0].c, t[0].c, t[1].c));
    assert_eq!(t[2], st(MulF, b, t[1].c, t[2].c));
    // FTEF-29.13: the subtraction writes `c`, as the pinned FTEQCC writes it.
    assert_eq!(t[3], st(SubF, a, t[2].c, global(&p, "c")));
}

// spec FTE-19.8: `a % b` calls the program's `mod(a, b)` when it defines one
#[test]
fn modulo_calls_mod() {
    let p = fte_progs(
        "float(float v, float m) mod = { return v; };\nfloat a, b, c;\nvoid() t = { c = a % b; };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, global(&p, "a"), 4, 0),
            st(StoreF, global(&p, "b"), 7, 0),
            st(Call2, global(&p, "mod"), 0, 0),
            st(StoreF, 1, global(&p, "c"), 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-19.9: `v / f` is `v * (1 / f)`
#[test]
fn vector_division_is_emulated() {
    let p = fte_progs("vector v, r;\nfloat f;\nvoid() t = { r = v / f; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(DivF, immediate(&p, 1.0), global(&p, "f"), t[0].c));
    // FTEF-29.13: the product writes `r`, as the pinned FTEQCC writes it.
    assert_eq!(t[1], st(MulVf, global(&p, "v"), t[0].c, global(&p, "r")));
}

// spec FTE-2.1: a `for` loop's declaration, its condition tested by IFNOT past the loop, its
// step, and GOTO back to the condition; the step `i++`, whose value is not read, is one ADD_F
// (FTEF-29.13), as the pinned FTEQCC writes it
#[test]
fn a_for_loop_tests_its_condition() {
    let p = fte_progs("float n;\nvoid() t = { for (float i = 0; i < 3; i++) n = i; };\n");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[StoreF, Lt, IfNot, StoreF, AddF, Goto, Done])
    );
    assert_eq!(t[2].b, 4);
    assert_eq!(t[5].a, -4);
    assert_eq!((t[4].a, t[4].c), (t[0].b, t[0].b), "i is stepped in place");
}

// spec FTE-2.4: `break` is a GOTO past the loop and `continue` a GOTO to its step
#[test]
fn break_and_continue_leave_and_restart_a_loop() {
    let p = fte_progs(
        "float n;\nvoid() t = { for (;;) { break; } };\nvoid() u = { for (;; n++) { continue; } };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [st(Goto, 2, 0, 0), st(Goto, -1, 0, 0), st(Done, 0, 0, 0)]
    );
    // FTEF-29.13: the step `n++` is one ADD_F, as the pinned FTEQCC writes it.
    let u = body(&p, "u");
    assert_eq!(opcodes(&u), ops(&[Goto, AddF, Goto, Done]));
    assert_eq!((u[0].a, u[2].a), (1, -2));
}

// spec FTE-3.4: a switch jumps to its tests after the body, each case an EQ_F and IF back to
// its label, then a GOTO to `default`; `break` goes past the switch
#[test]
fn a_switch_tests_its_cases_after_its_body() {
    let p = fte_progs(
        "float a, b;\nvoid() t = { switch (a) { case 1: b = 1; break; default: b = 2; } };\n",
    );
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 5, 0, 0),
            st(StoreF, one, b, 0),
            st(Goto, 6, 0, 0),
            st(StoreF, two, b, 0),
            st(Goto, 4, 0, 0),
            st(EqF, a, one, t[5].c),
            st(If, t[5].c, -5, 0),
            st(Goto, -4, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.5: a call's value switched on is copied out of the return global before the jump to
// the tests, so a call in the body does not change what the cases test
#[test]
fn a_switch_holds_a_calls_value() {
    let p = fte_progs(
        "float() f = #1;\nvoid() g = #2;\nvoid() t = { switch (f()) { case 1: g(); break; } };\n",
    );
    let one = immediate(&p, 1.0);
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[1], st(StoreF, 1, t[1].b, 0));
    assert_eq!(t[2].op, u32::from(Goto.number()));
    let test = t.iter().find(|s| s.op == u32::from(EqF.number())).unwrap();
    assert_eq!((test.a, test.b), (t[1].b, one));
}

// spec FTE-5.3: `x++` copies the old value to a temporary, stores the temporary plus 1 back,
// and is the old value; a `x--` whose value is not read is one ADD_F (FTEF-29.13), as the
// pinned FTEQCC writes both
#[test]
fn postfix_increment_is_the_old_value() {
    let p = fte_progs("float a, b;\nvoid() t = { b = a++; a--; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, a, t[0].b, 0));
    assert_eq!(t[1], st(AddF, t[0].b, immediate(&p, 1.0), a));
    assert_eq!(t[2], st(StoreF, t[0].b, b, 0));
    assert_eq!(t[3], st(AddF, a, immediate(&p, -1.0), a));
    assert_eq!(t[4], st(Done, 0, 0, 0));
}

// spec FTE-19.4: `-x` is `0 - x`, of a vector `'0 0 0' - v`; `~x` is `-1 - x`; `++x` stores
// `x + 1` and is it
#[test]
fn prefix_operators_are_subtractions_and_stores() {
    let p =
        fte_progs("float a, b;\nvector v, w;\nvoid() t = { b = -a; w = -v; b = ~a; b = ++a; };\n");
    let (a, b, v) = (global(&p, "a"), global(&p, "b"), global(&p, "v"));
    let t = body(&p, "t");
    // FTEF-29.13: each operator writes its target, as the pinned FTEQCC writes them.
    assert_eq!(t[0], st(SubF, immediate(&p, 0.0), a, b));
    assert_eq!((t[1].op, t[1].b), (u32::from(SubV.number()), v));
    assert_eq!(t[2], st(SubF, immediate(&p, -1.0), a, b));
    assert_eq!(t[3], st(AddF, a, immediate(&p, 1.0), a));
    assert_eq!(t[4], st(StoreF, a, b, 0));
}

// spec FTEF-34.16: an IFNOT of the temporary a NOT_F, NOT_FNC or NOT_ENT just made is one IF of
// its operand in `if`, `while` and `c ? a : b`; a NOT_S and the kept condition of `c ?: b` are not
#[test]
fn an_ifnot_of_a_not_is_shortened_to_an_if() {
    let p = fte_progs(concat!(
        "float f, n; entity e; string s;\n",
        "void() t = { if (!f) n = 1; while (!e) n = 2; if (!s) n = 3; n = !f ? 4 : 5; ",
        "n = !f ?: 6; };\n",
    ));
    let (f, e) = (global(&p, "f"), global(&p, "e"));
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            If, StoreF, If, StoreF, Goto, NotS, IfNot, StoreF, If, StoreF, Goto, StoreF, StoreF,
            NotF, IfNot, StoreF, Goto, StoreF, StoreF, Done
        ])
    );
    assert_eq!(t[0], st(If, f, 2, 0));
    assert_eq!(t[2], st(If, e, 3, 0));
    assert_eq!(t[8], st(If, f, 3, 0));
    assert_eq!(t[14], st(IfNot, t[13].c, 3, 0));
}

// spec FTEF-34.16: the NOT of `if (c ? a : !x)` writes the `?:`'s temporary, referenced by both
// arms, so the IFNOT keeps it
#[test]
fn an_ifnot_of_a_ternarys_not_keeps_the_not() {
    let p = fte_progs("float c, a, x, n;\nvoid() t = { if (c ? a : !x) n = 1; };\n");
    let x = global(&p, "x");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[IfNot, StoreF, Goto, NotF, IfNot, StoreF, Done])
    );
    assert_eq!(t[3], st(NotF, x, 0, t[1].b));
    assert_eq!(t[4], st(IfNot, t[1].b, 2, 0));
}

// spec FTEF-34.16: id's qcc has no `shortenifs`; `if (!f)` stays NOT_F and IFNOT
#[test]
fn qcc_keeps_the_not_of_a_condition() {
    let p = super::progs("float f, n;\nvoid() t = { if (!f) n = 1; };\n");
    let t = body(&p, "t");
    assert_eq!(opcodes(&t), ops(&[NotF, IfNot, StoreF, Done]));
}

// spec FTE-8.3: `c ? a : b` is IFNOT over the first arm's store and a GOTO over the second's,
// both to one temporary; `c ?: b` stores the condition as the first arm
#[test]
fn a_ternary_stores_either_arm_to_one_temporary() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a ? b : 1; c = a ?: b; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    let t = body(&p, "t");
    let r = t[1].b;
    assert_eq!(
        t[..5],
        [
            st(IfNot, a, 3, 0),
            st(StoreF, b, r, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, immediate(&p, 1.0), r, 0),
            st(StoreF, r, c, 0),
        ]
    );
    assert_eq!(t[6], st(StoreF, a, t[6].b, 0));
    assert_eq!(t[8], st(StoreF, b, t[6].b, 0));
}

// spec FTEF-23.10: under `ifvector` a vector condition is NOT_V and IF, so every component
// counts
#[test]
fn a_vector_condition_is_tested_by_not_v() {
    let p = fte_progs("vector v;\nfloat a;\nvoid() t = { if (v) a = 1; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(NotV, global(&p, "v"), 0, t[0].c));
    assert_eq!(t[1], st(If, t[0].c, 2, 0));
}

// spec FTE-19.10: `v && a` is the vector's MUL_V with itself, then AND
#[test]
fn logic_of_a_vector_is_its_dot_product() {
    let p = fte_progs("vector v;\nfloat a, b;\nvoid() t = { if (v && a) b = 1; };\n");
    let (v, a) = (global(&p, "v"), global(&p, "a"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(MulV, v, v, t[0].c));
    assert_eq!(t[1], st(And, t[0].c, a, t[1].c));
}

// spec FTE-19.1: `a op= b` stores `a op b` to `a`; `&~=` stores `a - (a & b)`, each operator
// writing `a` (FTEF-29.13)
#[test]
fn compound_assignments_store_back() {
    let p = fte_progs("float a, b;\nvoid() t = { a += b; a &~= b; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    // FTEF-29.13: each store folds into its operator, as the pinned FTEQCC writes them.
    assert_eq!(t[0], st(AddF, a, b, a));
    assert_eq!(t[1], st(BitAnd, a, b, t[1].c));
    assert_eq!(t[2], st(SubF, a, t[1].c, a));
}

// spec FTE-9.3: `v.y` is the vector's second word
#[test]
fn a_vector_component_is_its_word() {
    let p = fte_progs("vector v;\nfloat a;\nvoid() t = { a = v.y; v.z = a; a = v[0]; };\n");
    let (v, a) = (global(&p, "v"), global(&p, "a"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, v + 1, a, 0),
            st(StoreF, a, v + 2, 0),
            st(StoreF, v, a, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-32.4: a local's initialiser is a store each time the function runs
#[test]
fn a_local_initialiser_is_a_store() {
    let p = fte_progs("void() t = { local float a = 2; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), global(&p, "a"), 0));
}

// spec FTEF-34.9: a global's initialiser that is an expression is the value it folds to
#[test]
fn a_global_initialiser_is_its_folded_value() {
    let p = fte_progs("const float a = 2 * 3 + 1;\n");
    assert_eq!(global_words(&p, "a", 1), [7.0_f32.to_bits()]);
}

// spec FTE-17.1: a C-style definition's parameters are the names after its own
#[test]
fn c_style_parameters_are_the_functions_first_locals() {
    let p = fte_progs("float f(float x, float y) { return y; };\n");
    let f = function(&p, "f");
    assert_eq!((f.numparms, f.parm_start), (2, global(&p, "x")));
    assert_eq!(body(&p, "f")[0], st(Return, global(&p, "y"), 0, 0));
}

// spec FTEF-32.31: an argument past the last parameter is stored and counted as any other, and
// fewer arguments leave the rest
// spec FTE-18.4: every argument is read before any is stored to its slot
#[test]
fn extra_arguments_are_passed() {
    let p = fte_progs("void(float x) f = {};\nfloat a;\nvoid() t = { f(a, a + 1); f(); };\n");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[AddF, StoreF, StoreF, Opcode::Call2, Opcode::Call0, Done])
    );
    assert_eq!(t[1], st(StoreF, global(&p, "a"), 4, 0));
    assert_eq!(t[2], st(StoreF, t[0].c, 7, 0));
}

// spec FTE-18.4: a call's value is copied out of the return global before a later argument's
// call, after that call's own argument stores, so neither call overwrites the other's slot
// spec FTE-18.9: a one-word argument is stored to its slot by STORE_F
// spec FTE-18.13: the copy is made where the later call clobbers the return global
#[test]
fn a_call_in_an_argument_is_copied_before_the_next() {
    let p = fte_progs(
        "float(float x) g = { return x; };\nvoid(float x, float y) f = {};\n\
         void() t = { f(g(1), g(2)); };\n",
    );
    let g = global(&p, "g");
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            StoreF, Call1, StoreF, StoreF, Call1, StoreF, StoreF, Call2, Done
        ])
    );
    assert_eq!(t[0], st(StoreF, one, 4, 0));
    assert_eq!(t[1], st(Call1, g, 0, 0));
    assert_eq!(
        t[2],
        st(StoreF, two, 4, 0),
        "the second call's argument first"
    );
    let copy = t[3].b;
    assert_eq!(
        t[3],
        st(StoreF, 1, copy, 0),
        "then the first call's value is copied"
    );
    assert_eq!(t[5], st(StoreF, copy, 4, 0));
    assert_eq!(t[6], st(StoreF, 1, 7, 0));
}

// spec FTE-22.3: a name used before its definition is read resolves to that definition
#[test]
fn a_name_used_before_its_definition_is_made_there() {
    let p = fte_progs("#pragma autoproto\nvoid() t = { later = 1; };\nfloat later;\n");
    assert_eq!(
        body(&p, "t")[0],
        st(StoreF, immediate(&p, 1.0), global(&p, "later"), 0)
    );
}

// spec FTE-9.4: a store to an entity's vector field's component goes through ADDRESS of the
// component's field; `+=` reads it by LOAD_F, before the ADDRESS (FTE-6.4), as the pinned
// FTEQCC writes it
#[test]
fn an_entity_vectors_component_is_stored_through_its_field() {
    let p = fte_progs(
        ".vector origin;\nentity e;\nvoid() t = { e.origin.y = 5; e.origin[2] += 1; };\n",
    );
    let (e, y, z) = (
        global(&p, "e"),
        global(&p, "origin_y"),
        global(&p, "origin_z"),
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(Opcode::Address, e, y, t[0].c));
    assert_eq!(t[1], st(Opcode::StorepF, immediate(&p, 5.0), t[0].c, 0));
    assert_eq!(t[2], st(Opcode::LoadF, e, z, t[2].c));
    assert_eq!(t[3], st(AddF, t[2].c, immediate(&p, 1.0), t[3].c));
    assert_eq!(t[4], st(Opcode::Address, e, z, t[4].c));
    assert_eq!(t[5], st(Opcode::StorepF, t[3].c, t[4].c, 0));
}

// spec FTE-6.4: `e.f += x` reads the entity once, the field after the right side, and makes its
// ADDRESS after the value, as the pinned FTEQCC writes `find().health += 1`
#[test]
fn a_compound_store_to_a_field_reads_the_entity_once() {
    let p = fte_progs(".float health;\nentity() find = #1;\nvoid() t = { find().health += 1; };\n");
    assert_eq!(
        opcodes(&body(&p, "t")),
        ops(&[
            Opcode::Call0,
            Opcode::LoadF,
            AddF,
            Opcode::Address,
            Opcode::StorepF,
            Done
        ])
    );
}

// spec FTE-6.4: a store to a field makes its ADDRESS after the stored value, so the right side's
// call comes first, and a compound store or `++` reads the field after the right side, as the
// pinned FTEQCC writes each of these
#[test]
fn a_field_store_makes_its_address_after_the_value() {
    let p = fte_progs(
        "entity self;\n.float health;\n.vector origin;\nfloat() g = #2;\n\
         void() u = { self.health = g(); };\nvoid() w = { self.health += g(); };\n\
         void() x = { self.origin_x = g(); };\nvoid() y = { self.health++; };\n",
    );
    let store = ops(&[Opcode::Call0, Opcode::Address, Opcode::StorepF, Done]);
    assert_eq!(opcodes(&body(&p, "u")), store);
    assert_eq!(opcodes(&body(&p, "x")), store);
    assert_eq!(
        opcodes(&body(&p, "w")),
        ops(&[
            Opcode::Call0,
            Opcode::LoadF,
            AddF,
            Opcode::Address,
            Opcode::StorepF,
            Done
        ])
    );
    let y = opcodes(&body(&p, "y"));
    assert_eq!(y.first(), Some(&u32::from(Opcode::LoadF.number())));
    assert_eq!(
        y.get(y.len() - 3..),
        Some(ops(&[Opcode::Address, Opcode::StorepF, Done]).as_slice())
    );
}

// spec FTE-13.6: a named constant index is a constant index too
#[test]
fn a_named_constant_index_is_the_elements_global() {
    let p = fte_progs(
        "const float SLOT = 1;\nfloat a[3];\nfloat g;\nvoid() t = { a[SLOT] = 4; g = a[SLOT]; };\n",
    );
    let (a, g) = (global(&p, "a"), global(&p, "g"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 4.0), a + 1, 0),
            st(StoreF, a + 1, g, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-13.8: every subscript of one array calls the one getter
#[test]
fn an_arrays_subscripts_share_its_getter() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat f[2];\nfloat g;\n\
         void(float i) t = { g = f[i]; g = f[i + 1]; };\n",
    );
    let getters = p
        .global_defs
        .iter()
        .filter(|d| string(&p, d.s_name) == "ArrayGet*f")
        .count();
    assert_eq!(getters, 1);
}

// spec FTE-13.8: four slots are halved with no skipping test
#[test]
fn a_getter_of_four_slots_has_no_skip() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat f[4];\nfloat r;\nvoid(float i) t = { r = f[i]; };\n",
    );
    assert_eq!(body(&p, "ArrayGet*f").len(), 2 + 12 + 2 + 2);
}

// spec FTE-15.8: an integer global initialised by a number holds the integer
// spec FTE-15.7: an integer constant read as a float is its value converted
#[test]
fn an_integer_constant_holds_its_integer() {
    let p = fte_progs(
        "const __uint32 U = 3;\nconst int I = -2;\nfloat g;\nvoid() t = { g = U; g = I; };\n",
    );
    assert_eq!(global_words(&p, "U", 1), [3]);
    assert_eq!(
        global_words(&p, "I", 1),
        [u32::from_ne_bytes((-2_i32).to_ne_bytes())]
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 3.0), global(&p, "g"), 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, -2.0), global(&p, "g"), 0));
}

// spec FTE-2.4: `continue` in a switch in a loop goes to the loop, not the switch
#[test]
fn continue_in_a_switch_belongs_to_the_loop() {
    let p = fte_progs("float a;\nvoid() t = { while (a) { switch (a) { case 1: continue; } } };\n");
    let t = body(&p, "t");
    // IFNOT a, the switch's GOTO to its tests, then the `continue`'s GOTO to the loop's top.
    assert_eq!(t[2], st(Goto, -2, 0, 0));
}

// spec FTE-13.1: a local `vector v = {x, y, z}` stores each element to its component
#[test]
fn a_local_vector_initialiser_stores_its_components() {
    let p = fte_progs("void() t = { vector v = {1, 2, 3}; };\n");
    let v = global(&p, "v");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 1.0), v, 0),
            st(StoreF, immediate(&p, 2.0), v + 1, 0),
            st(StoreF, immediate(&p, 3.0), v + 2, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-19.4: `--x` stores `x - 1`; `~v` is `'-1 -1 -1' - v`
#[test]
fn prefix_decrement_and_vector_not() {
    let p = fte_progs("float a;\nvector v, w;\nvoid() t = { --a; w = ~v; };\n");
    let t = body(&p, "t");
    // FTEF-29.13: each operator writes its target, as the pinned FTEQCC writes them.
    let a = global(&p, "a");
    assert_eq!(t[0], st(AddF, a, immediate(&p, -1.0), a));
    let minus = super::immediate_vector(&p, [-1.0; 3]);
    assert_eq!(t[1], st(SubV, minus, global(&p, "v"), global(&p, "w")));
}

// spec FTE-19.1: each `op=` stores its operator's result back
#[test]
fn each_compound_assignment_uses_its_operator() {
    let p = fte_progs("float a, b;\nvoid() t = { a -= b; a *= b; a /= b; a &= b; a |= b; };\n");
    assert_eq!(
        opcodes(&body(&p, "t")),
        ops(&[SubF, MulF, DivF, BitAnd, BitOr, Done])
    );
}

// spec FTE-9.1: `v.x` is the first word; on an entity, `.x` is a field named `x`
#[test]
fn x_is_a_component_of_a_vector_and_a_field_of_an_entity() {
    let p =
        fte_progs(".float x;\nentity e;\nvector v;\nfloat a;\nvoid() t = { a = v.x; a = e.x; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "v"), global(&p, "a"), 0));
    assert_eq!(
        t[1],
        st(Opcode::LoadF, global(&p, "e"), global(&p, "x"), t[1].c)
    );
}

// spec FTE-9.4: `.x` and `.z` of an entity's vector field are stored through `v_x` and `v_z`
#[test]
fn each_component_of_an_entity_vector_is_its_own_field() {
    let p =
        fte_progs(".vector origin;\nentity e;\nvoid() t = { e.origin.x = 1; e.origin.z = 2; };\n");
    let t = body(&p, "t");
    assert_eq!((t[0].a, t[0].b), (global(&p, "e"), global(&p, "origin_x")));
    assert_eq!((t[2].a, t[2].b), (global(&p, "e"), global(&p, "origin_z")));
}

// spec FTE-2.4: `continue` in a switch in a `do` loop goes to the loop's condition
#[test]
fn continue_in_a_switch_in_a_do_loop_belongs_to_the_loop() {
    let p =
        fte_progs("float a;\nvoid() t = { do { switch (a) { case 1: continue; } } while (a); };\n");
    let t = body(&p, "t");
    let condition = t
        .iter()
        .rposition(|s| s.op == u32::from(If.number()))
        .unwrap();
    // The `continue` after the switch's GOTO to its tests jumps to the condition.
    assert_eq!(t[1], st(Goto, i32::try_from(condition).unwrap() - 1, 0, 0));
}

// spec FTE-13.12: an initialised `var` is no constant, so its subscript calls the getter
#[test]
fn a_variable_index_calls_the_getter() {
    let p = fte_progs(
        "void(string e) error = #10;\nvar float k = 1;\nfloat a[2];\nfloat g;\n\
         void() t = { g = a[k]; };\n",
    );
    assert!(opcodes(&body(&p, "t")).contains(&u32::from(Call1.number())));
}

// spec FTE-13.10: an array initialised with fewer values than elements leaves the rest 0
#[test]
fn a_short_array_initialiser_leaves_the_rest_zero() {
    let p = fte_progs("float f[3] = { 1 };\n");
    assert_eq!(global_words(&p, "f", 3), [1.0_f32.to_bits(), 0, 0]);
}

// spec FTE-18.4: the first argument of a precache builtin is recorded under FTEQCC too
#[test]
fn an_fteqcc_precache_is_recorded() {
    let compiled = compile_fteqcc(
        "void(string s) precache_model = #20;\nvoid() t = { precache_model(\"progs/a.mdl\"); };\n",
    )
    .unwrap();
    assert_eq!(compiled.precaches.models.len(), 1);
}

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

// spec FTE-18.5: a call's value as a left operand is copied out of the return global before the
// right operand's call, so `f() + g()` adds the two calls' values; under id's qcc the second
// call's value is added to itself (QC-18.6)
#[test]
fn a_calls_value_as_a_left_operand_survives_the_next_call() {
    let source = "float() f = #1;\nfloat() g = #2;\nfloat x;\nvoid() t = { x = f() + g(); };\n";
    let p = fte_progs(source);
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[Opcode::Call0, Opcode::StoreF, Opcode::Call0, AddF, Done])
    );
    assert_eq!(t[1].a, 1, "the copy reads the return global");
    assert_eq!(t[3].a, t[1].b, "the sum reads the copy");
    assert_eq!(t[3].b, 1, "and the second call's value");
    assert_eq!(t[3].c, global(&p, "x"), "and writes x (FTEF-29.13)");
    let vanilla = super::progs(source);
    let v = body(&vanilla, "t");
    assert_eq!(opcodes(&v)[..3], ops(&[Opcode::Call0, Opcode::Call0, AddF]));
    assert_eq!(
        (v[2].a, v[2].b),
        (1, 1),
        "qcc adds the return global to itself"
    );
}

// spec FTEF-19.78: a local array's getter made inside a `for` is forgotten at its end, so the
// next subscript makes another; one made before the loop is used in and after it, and a global
// array's is never forgotten
#[test]
fn a_for_forgets_a_local_array_s_getter() {
    let count = |source: &str| {
        let p = fte_progs(source);
        p.functions
            .iter()
            .filter(|f| super::string(&p, f.s_name) == "ArrayGet*a")
            .count()
    };
    let inside = "void(string e) error = #10;\nvoid() f = { local float a[4]; local float i, x; \
                  for (i = 0; i < 4; i++) x = a[i]; x = a[i]; };\n";
    assert_eq!(count(inside), 2);
    let before = "void(string e) error = #10;\nvoid() f = { local float a[4]; local float i, x; x = a[i]; \
                  for (i = 0; i < 4; i++) x = a[i]; x = a[i]; };\n";
    assert_eq!(count(before), 1);
    let global = "void(string e) error = #10;\nfloat a[4];\nvoid() f = { local float i, x; \
                  for (i = 0; i < 4; i++) x = a[i]; x = a[i]; };\n";
    assert_eq!(count(global), 1);
}

// spec FTEF-32.16: a body's static locals and initialised constant ones take storage before its
// parameters, outside the locals its record names; its other locals are among them
#[test]
fn static_and_constant_locals_are_outside_the_record() {
    let source = "void(float d) f = { const string tab[] = {\"a\", \"b\"}; static float s; \
                  local float x; const float c; x = d + s + c; };\n";
    let p = fte_progs(source);
    let f = function(&p, "f");
    let range = f.parm_start..f.parm_start + f.locals;
    for name in ["tab[0]", "tab[1]", "s"] {
        let at = global(&p, name);
        assert!(!range.contains(&at), "{name} at {at} in {range:?}");
        assert!(at < f.parm_start, "{name}");
    }
    for name in ["d", "x", "c"] {
        assert!(range.contains(&global(&p, name)), "{name}");
    }
}

// spec FTE-21.10: under FTEQCC a function's record counts its parameters among its locals, so a
// nested call restores them; id's qcc counts none for a function with no `local` (QC-21.4)
#[test]
fn an_fteqcc_record_counts_its_parameters_among_its_locals() {
    let source = "void(float d, vector v) f = { };\nvoid(float d) g = { local float x; x = d; };\n";
    let p = fte_progs(source);
    let f = function(&p, "f");
    assert_eq!((f.parm_start, f.locals), (global(&p, "d"), 4));
    assert_eq!(function(&p, "g").locals, 2);
    let vanilla = super::progs(source);
    assert_eq!(function(&vanilla, "f").locals, 0);
}

// spec FTEF-19.76: a field defined with another field as its value names the same entity
// field, and takes no field space of its own
#[test]
fn a_field_defined_with_a_field_names_the_same_field() {
    let p = fte_progs(".float length;\n.float t_length = length;\n.float after;\nvoid() t = {};\n");
    let word = |name: &str| p.globals[usize::try_from(global(&p, name)).unwrap()].bits();
    assert_eq!(word("t_length"), word("length"));
    assert_eq!(
        word("after"),
        word("length") + 1,
        "no slot was taken for t_length"
    );
    let fields: Vec<(String, u32)> = p
        .field_defs
        .iter()
        .map(|f| (string(&p, f.s_name), f.ofs))
        .collect();
    assert!(
        fields.contains(&("t_length".to_owned(), word("length"))),
        "{fields:?}"
    );
}

// spec FTEF-19.76: a vector field defined with another names its three words, each component
// its counterpart's
#[test]
fn a_vector_field_defined_with_another_names_its_words() {
    let p = fte_progs(
        ".vector fog_color;\n.vector fadecolor = fog_color;\n.float after;\nvoid() t = {};\n",
    );
    let word = |name: &str| p.globals[usize::try_from(global(&p, name)).unwrap()].bits();
    assert_eq!(word("fadecolor"), word("fog_color"));
    for axis in ["_x", "_y", "_z"] {
        assert_eq!(
            word(&format!("fadecolor{axis}")),
            word(&format!("fog_color{axis}"))
        );
    }
    assert_eq!(word("fog_color_z") - word("fog_color_x"), 2);
    assert_eq!(
        word("after"),
        word("fog_color") + 3,
        "no slots were taken for fadecolor"
    );
}

// spec FTEF-34.15: a constant whose initialiser folded is that value where it is named, so a
// later constant made from it folds too
#[test]
fn a_folded_constant_folds_where_it_is_named() {
    let p = fte_progs(
        "static const float A = 8;\nstatic const float P = 1<<A;\nstatic const float R = P - 1;\n\
         float(float x) g = { return x & R; };\n",
    );
    let value =
        |name: &str| f32::from_bits(p.globals[usize::try_from(global(&p, name)).unwrap()].bits());
    assert_eq!(value("P"), 256.0);
    assert_eq!(value("R"), 255.0);
}

// spec FTEF-31.4: the address of an entity's field is its OP_ADDRESS, a pointer to the field's
// type, so its store to a pointer folds into it (FTEF-29.13)
#[test]
fn the_address_of_an_entitys_field_is_its_address() {
    let p = fte_progs(
        "entity world;\n.float sounds;\nfloat *cd;\nvoid() t = { cd = &world.sounds; };\n",
    );
    let (w, f, cd) = (global(&p, "world"), global(&p, "sounds"), global(&p, "cd"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(Opcode::Address, w, f, cd));
    assert_eq!(t[1].op, u32::from(Done.number()));
}

// spec FTEF-29.16: a null stored to a vector field or global is the three-word constant
// '0 0 0', not the null's own word with the two after it
#[test]
fn a_null_stored_to_a_vector_is_the_zero_vector() {
    let p = fte_progs(
        "float FALSE = 0; float TRUE = 1; vector v; .vector vel; entity e;\n\
         void() t = { v = 0; e.vel = FALSE; e.vel = e.vel = 0; };\n",
    );
    let t = body(&p, "t");
    let zero = |a: i32| {
        let words: Vec<u32> = (0..3)
            .map(|i| p.globals[usize::try_from(a + i).unwrap()].bits())
            .collect();
        assert_eq!(words, [0, 0, 0], "a three-word zero at {a}");
        assert_ne!(a, global(&p, "FALSE"), "not the null's own word");
        let def = p
            .global_defs
            .iter()
            .find(|d| i32::try_from(d.ofs) == Ok(a))
            .unwrap();
        assert_eq!(def.def_type().number(), 3, "a vector definition at {a}");
    };
    assert_eq!(t[0].op, u32::from(Opcode::StoreV.number()));
    assert_eq!(t[0].b, global(&p, "v"));
    zero(t[0].a);
    assert_eq!(t[1].op, u32::from(Opcode::Address.number()));
    assert_eq!(t[2].op, u32::from(Opcode::StorepV.number()));
    zero(t[2].a);
    // The chained store's inner value is the vector stored, so the outer store reads it too.
    assert_eq!(t[4].op, u32::from(Opcode::StorepV.number()));
    assert_eq!(t[6].op, u32::from(Opcode::StorepV.number()));
    zero(t[4].a);
    zero(t[6].a);
}

// spec FTEF-6.18: a float or vector stored through a pointer is its OP_STOREP_F or OP_STOREP_V
// to the pointer
#[test]
fn a_store_through_a_pointer_is_its_storep() {
    let p = fte_progs("float *p; vector *q; float f; vector v;\nvoid() t = { *p = f; *q = v; };\n");
    let g = |name| global(&p, name);
    let t = body(&p, "t");
    assert_eq!(t[0], st(Opcode::StorepF, g("f"), g("p"), 0));
    assert_eq!(t[1], st(Opcode::StorepV, g("v"), g("q"), 0));
}

// spec FTEF-6.18: on a target whose stores take an offset a struct is stored through a pointer
// by `OP_STOREP_V` for each three words and `OP_STOREP_I` for each word left, each at its word's
// index, the index added to each word's by `OP_ADD_I`, as FTEQCC writes it
#[test]
fn a_struct_through_a_pointer_is_stored_at_each_words_index() {
    let p = compile_fteqcc(
        "#pragma target fte_5768\n\
         typedef struct { float a; float b; float c; float d; float e; } five_t;\n\
         five_t *p5; five_t f5; int i;\n\
         void() t1 = { *p5 = f5; };\nvoid() t2 = { p5[i] = f5; };\n",
    )
    .unwrap()
    .progs;
    let g = |name| global(&p, name);
    let int = |value| immediate_int(&p, value);
    let (f5, p5) = (g("f5"), g("p5"));
    // The FTE opcodes, which the vanilla `Opcode` has none of.
    let fst = |op: qc_progs::Op, a, b, c| Statement {
        op: u32::try_from(op.number()).unwrap(),
        a,
        b,
        c,
    };
    let storep_i = qc_progs::Op::StorepI;
    assert_eq!(
        body(&p, "t1")[..3],
        [
            fst(qc_progs::Op::StorepV, f5, p5, int(0)),
            fst(storep_i, f5 + 3, p5, int(3)),
            fst(storep_i, f5 + 4, p5, int(4)),
        ]
    );
    let t2 = body(&p, "t2");
    let scaled = t2[0].c;
    assert_eq!(t2[0], fst(qc_progs::Op::MulI, g("i"), int(5), scaled));
    assert_eq!(t2[1], fst(qc_progs::Op::StorepV, f5, p5, scaled));
    assert_eq!(t2[2].a, scaled);
    assert_eq!(t2[2].b, int(3));
    assert_eq!(t2[3], fst(storep_i, f5 + 3, p5, t2[2].c));
    assert_eq!(t2[5], fst(storep_i, f5 + 4, p5, t2[4].c));
}

// spec FTEF-6.55: on a target whose stores take no offset a struct that is not whole words is
// stored through a pointer as its words, as FTEQCC writes it, at an index through the pointer
// moved to it by `OP_ADD_I`
#[test]
fn a_narrow_struct_through_a_pointer_without_offsets_is_its_words() {
    let source = |statement: &str| {
        format!(
            "#pragma target fte_5529\ntypedef struct {{ __int8 a; __int8 b; }} s_t;\n\
             s_t g; s_t *p; int i;\nvoid() t = {{ {statement} }};\n"
        )
    };
    let p = compile_fteqcc(&source("*p = g;")).unwrap().progs;
    let t = body(&p, "t");
    let storep_f = u32::try_from(qc_progs::Op::StorepF.number()).unwrap();
    assert_eq!((t[0].op, t[0].b), (storep_f, global(&p, "p")));
    let p = compile_fteqcc(&source("p[i] = g;")).unwrap().progs;
    assert_eq!(names_in(&p, "t"), ["MUL_I", "MUL_I", "ADD_I", "STOREP_F"]);
    let t = body(&p, "t");
    assert_eq!((t[2].a, t[2].b), (global(&p, "p"), t[1].c));
    assert_eq!(t[3].b, t[2].c);
}

// spec FTEF-29.13: a postfix whose value is read copies the old value to a temporary first
// spec FTEF-27.9: on a target without `OP_STORE_P` the copy of a pointer is `OP_STORE_F`, and
// the step adds to the copy, as FTEQCC writes it
#[test]
fn a_pointers_postfix_copies_by_its_replaced_store() {
    let p = compile_fteqcc(
        "#pragma target qss\nfloat *p; float *q;\nvoid(float *x) g = #2;\n\
         void() t1 = { g(p++); };\nvoid() t2 = { q = p--; };\n",
    )
    .unwrap()
    .progs;
    let g = |name| global(&p, name);
    let op = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    for (function, step) in [("t1", 4), ("t2", -4)] {
        let t = body(&p, function);
        let copy = t[0].b;
        assert_eq!((t[0].op, t[0].a), (op(qc_progs::Op::StoreF), g("p")));
        assert_eq!(
            (t[1].op, t[1].a, t[1].b, t[1].c),
            (
                op(qc_progs::Op::AddI),
                copy,
                immediate_int(&p, step),
                g("p")
            )
        );
    }
    let t2 = body(&p, "t2");
    assert_eq!(
        (t2[2].op, t2[2].a, t2[2].b),
        (op(qc_progs::Op::StoreF), t2[0].b, g("q"))
    );
}

// spec FTEF-31.12: `&pc[i]` through a pointer to an 8-bit integer is `OP_ADD_I` of the pointer
// and the index, as FTEQCC writes it
#[test]
fn a_narrow_elements_address_adds_the_index_to_the_pointer() {
    let p = compile_fteqcc(
        "#pragma target fte_5768\n__int8 *pc; __int8 *r; int i;\nvoid() t = { r = &pc[i]; };\n",
    )
    .unwrap()
    .progs;
    let add = u32::try_from(qc_progs::Op::AddI.number()).unwrap();
    let t = body(&p, "t");
    let g = |name| global(&p, name);
    assert_eq!(
        (t[0].op, t[0].a, t[0].b, t[0].c),
        (add, g("pc"), g("i"), g("r"))
    );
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

// spec FTEF-32.24: an out argument that is an element at a constant index is stored back from
// its parameter's slot after the call, as FTEQCC writes it
#[test]
fn an_out_element_is_stored_back_from_its_slot() {
    let p = compile_fteqcc(
        "#pragma target fte_5768\nfloat a[3];\nvoid(__out float b) f = #1;\n\
         void() t = { f(a[1]); };\n",
    )
    .unwrap()
    .progs;
    let t = body(&p, "t");
    // `OFS_PARM0`, the first parameter's slot.
    let parm0 = 4;
    assert_eq!(t[1], st(StoreF, parm0, global(&p, "a") + 1, 0));
}

// spec FTE-13.10: an aggregate initialiser's value may be a constant's name, its words copied
#[test]
fn an_array_initialiser_copies_named_constants() {
    let p = fte_progs(
        "float A = 4; vector V = '1 2 3';\nconst float f[2] = { A, 7 };\n\
         const vector v[1] = { V };\nvoid() t = {};\n",
    );
    let at = |name: &str, i: i32| {
        let ofs = global(&p, name).checked_add(i).unwrap();
        f32::from_bits(p.globals[usize::try_from(ofs).unwrap()].bits())
    };
    assert_eq!((at("f", 0), at("f", 1)), (4.0, 7.0));
    assert_eq!((at("v", 0), at("v", 1), at("v", 2)), (1.0, 2.0, 3.0));
}

// spec FTEF-30.7: a vector constructor of constants is the vector immediate, two null components
// the unit vector times the third by MUL_VF, and otherwise each component stored by STORE_F, a
// missing component the float 0
#[test]
fn a_vector_constructor_builds_its_vector() {
    let p = fte_progs(
        "float a, b; vector v;\nvoid() t = { v = [1, 2]; v = [0, a]; v = [a, b, 3]; };\n",
    );
    let g = |name| global(&p, name);
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 0.0]), g("v"), 0)
    );
    assert_eq!(
        t[1],
        st(
            Opcode::MulVf,
            immediate_vector(&p, [0.0, 1.0, 0.0]),
            g("a"),
            g("v")
        )
    );
    let temp = t[2].b;
    assert_eq!(t[2], st(StoreF, g("a"), temp, 0));
    assert_eq!(t[3], st(StoreF, g("b"), temp + 1, 0));
    assert_eq!(t[4], st(StoreF, immediate(&p, 3.0), temp + 2, 0));
    assert_eq!(t[5], st(StoreV, temp, g("v"), 0));
}

// spec FTEF-30.13: a call's value in a vector constructor is copied out of the return global
// when a later component makes a call
#[test]
fn a_vector_constructor_holds_a_call_before_another() {
    let p = fte_progs("float() f = #1;\nvector v;\nvoid() t = { v = [f(), f()]; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[1], st(StoreF, 1, t[1].b, 0));
    assert_eq!(t[2].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[3].a, t[1].b);
    assert_eq!(t[4].a, 1);
}

// spec FTE-24.1: more than 65530 globals make FTEQCC's program the 32-bit layout
#[test]
fn a_program_of_many_globals_is_32_bit() {
    let p = fte_progs("float big[65531];\nvoid() t = {};\n");
    assert_eq!(p.format, qc_progs::Format::Fte32);
    assert!(qc_progs::write(&p).is_ok());
    assert_eq!(fte_progs("void() t = {};\n").format, qc_progs::Format::V6);
}

// spec FTE-24.2: a global past 32767 in a version 6 program is its operand's low 16 bits
#[test]
fn a_global_past_32767_is_its_low_bits_in_version_6() {
    let p = fte_progs("float big[40000];\nfloat x;\nvoid() t = { x = 1; };\n");
    assert_eq!(p.format, qc_progs::Format::V6);
    let x = global(&p, "x");
    assert!(x > 0x8000);
    let store = body(&p, "t")[0];
    assert_eq!(store.b, x.wrapping_sub(0x1_0000));
    assert!(qc_progs::write(&p).is_ok());
}

// spec FTEF-19.31: a null in an aggregate initialiser, `__NULL__`, is the zero of the element's
// type
#[test]
fn a_null_in_an_aggregate_is_zero() {
    let p = fte_progs("const string s[2] = { \"a\", __NULL__ };\nvoid() t = {};\n");
    let at = global(&p, "s");
    let word = |i: i32| p.globals[usize::try_from(at + i).unwrap()].bits();
    assert_ne!(word(0), 0);
    assert_eq!(word(1), 0);
}

// spec FTEF-30.6: a cast between two types of one basic type takes no statement, the value read
// as the cast's type
#[test]
fn a_cast_within_a_basic_type_is_the_value() {
    let p = fte_progs(
        "var void(float a) g;\nvoid(float a, float b) h = {};\nvoid() t = { g = (void(float a)) h; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(Opcode::StoreFnc, global(&p, "h"), global(&p, "g"), 0)
    );
    assert_eq!(t[1].op, u32::from(Done.number()));
}

// spec FTEF-23.4: with no row for a function and a float, a null operand converts to the
// function's type, so `g != __NULL__` is NE_FNC
#[test]
fn a_null_compared_with_a_function_takes_its_type() {
    let p = fte_progs("var void() g;\nfloat x;\nvoid() t = { x = g != __NULL__; x = 0 == g; };\n");
    let t = body(&p, "t");
    // FTEF-3.6: `__NULL__` is `0i`, whose immediate the float `0` shares.
    let null = t[0].b;
    assert_eq!(words(&p, null, 1), [0]);
    assert_eq!(
        t[0],
        st(Opcode::NeFnc, global(&p, "g"), null, global(&p, "x"))
    );
    assert_eq!(
        t[1],
        st(Opcode::EqFnc, null, global(&p, "g"), global(&p, "x"))
    );
}

// spec FTEF-29.2: a null stored to a function, a global's or an entity's field, is stored by
// the target's type, its word 0
#[test]
fn a_null_is_stored_by_the_targets_type() {
    let p = fte_progs(
        "entity self;\n.void() touch;\nvar void() g;\nvoid() t = { g = __NULL__; self.touch = __NULL__; };\n",
    );
    let t = body(&p, "t");
    let null = t[0].a;
    assert_eq!(words(&p, null, 1), [0]);
    assert_eq!(t[0], st(Opcode::StoreFnc, null, global(&p, "g"), 0));
    assert_eq!(t[1].op, u32::from(Opcode::Address.number()));
    assert_eq!(t[2], st(Opcode::StorepFnc, null, t[1].c, 0));
}

// spec FTE-20.5: a number's immediate is shared by its bits, so `'-0 0 0'` and `'0 0 0'` are
// two immediates
#[test]
fn immediates_are_shared_by_their_bits() {
    let p = fte_progs("vector v;\nvoid() t = { v = '-0 0 0'; v = '0 0 0'; };\n");
    let t = body(&p, "t");
    assert_ne!(t[0].a, t[1].a);
    assert_eq!(words(&p, t[0].a, 3), [(-0.0_f32).to_bits(), 0, 0]);
    assert_eq!(words(&p, t[1].a, 3), [0, 0, 0]);
}

// spec FTE-20.5: a literal never shares a variable's word, so an element of an array is still
// named by a constant index whose value a variable holds
#[test]
fn a_literal_never_shares_a_variables_word() {
    let p = fte_progs(
        "var float two = 2;\nstring a[10];\nfloat x;\nvoid() t = { a[2] = \"\"; x = 2; };\n",
    );
    let two = global(&p, "two");
    let t = body(&p, "t");
    assert_ne!(t[1].a, two);
    assert_eq!(words(&p, t[1].a, 1), [2.0_f32.to_bits()]);
}

// spec FTEF-32.13: a constant local's aggregate initialiser is its value at compile time, with
// no statement
#[test]
fn a_constant_locals_aggregate_is_its_value() {
    let p = fte_progs("float x;\nvoid() t = { const float tab[] = { 4, 5 }; x = tab[1]; };\n");
    let tab = global(&p, "tab");
    assert_eq!(words(&p, tab, 2), [4.0_f32, 5.0].map(f32::to_bits));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, tab + 1, global(&p, "x"), 0));
}

// spec FTE-13.11: a store by an index that is a value calls the array's setter with the index
// and the value, after the value is read
#[test]
fn a_store_by_a_value_index_calls_the_setter() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat a[3];\nfloat i;\nvoid() t = { a[i] = 5; };\n",
    );
    let setter = global(&p, "ArraySet*a");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "i"), 4, 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, 5.0), 7, 0));
    assert_eq!(t[2], st(Call2, setter, 0, 0));
    assert_eq!(t[3].op, u32::from(Done.number()));
}

// spec FTE-13.11: the setter tests both bounds, halves its slots and stores the value to the
// slot the index names, then calls error
#[test]
fn a_setter_stores_the_slot_its_index_names() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat a[3];\nfloat i;\nvoid() t = { a[i] = 5; };\n",
    );
    let f = function(&p, "ArraySet*a");
    assert_eq!((f.numparms, f.parm_size[0], f.parm_size[1]), (2, 1, 1));
    let (index, value) = (f.parm_start, f.parm_start + 1);
    let a = global(&p, "a");
    let s = body(&p, "ArraySet*a");
    assert_eq!(s[0], st(Lt, index, immediate(&p, 0.0), s[0].c));
    assert_eq!(s[1], st(If, s[0].c, 15, 0));
    assert_eq!(s[2], st(Opcode::Ge, index, immediate(&p, 3.0), s[2].c));
    assert_eq!(s[3], st(If, s[2].c, 13, 0));
    for (slot, at) in [(0, 4), (1, 8), (2, 12)] {
        let bound = immediate(&p, f32::from(u8::try_from(slot + 1).unwrap()));
        assert_eq!(s[at], st(Lt, index, bound, s[at].c));
        assert_eq!(s[at + 1], st(IfNot, s[at].c, 3, 0));
        assert_eq!(s[at + 2], st(StoreF, value, a + slot, 0));
        assert_eq!(s[at + 3], st(Return, 0, 0, 0));
    }
    assert_eq!(s[16].a, immediate_string(&p, "bounds check failed\n"));
    assert_eq!(s[17], st(Opcode::Call1, global(&p, "error"), 0, 0));
    assert_eq!(s[18].op, u32::from(Done.number()));
}

// spec FTE-13.11: a vector array's setter takes the element's index, the words divided by 3,
// and stores by STORE_V
#[test]
fn a_vector_arrays_setter_takes_the_elements_index() {
    let p = fte_progs(
        "void(string e) error = #10;\nvector a[2];\nfloat i;\nvoid() t = { a[i] = '1 2 3'; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(Opcode::MulF, global(&p, "i"), immediate(&p, 3.0), t[0].c)
    );
    // FTE-18.12: the index is written straight to the slot.
    assert_eq!(t[1], st(DivF, t[0].c, immediate(&p, 3.0), 4));
    assert_eq!(
        t[2],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 3.0]), 7, 0)
    );
    let f = function(&p, "ArraySet*a");
    let s = body(&p, "ArraySet*a");
    assert!(s.contains(&st(StoreV, f.parm_start + 1, global(&p, "a") + 3, 0)));
}

// spec FTEF-17.17: `autocvar(name, default)` is the global `autocvar_name`, given the default's
// value, with no statement of its own
#[test]
fn autocvar_is_its_global_given_the_default() {
    let p = fte_progs("float x;\nvoid() t = { x = autocvar(sv_x, 4); };\n");
    let cvar = global(&p, "autocvar_sv_x");
    assert_eq!(words(&p, cvar, 1), [4.0_f32.to_bits()]);
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, cvar, global(&p, "x"), 0));
}

// spec FTE-19.11: a shift of two constants folds, each truncated to an int
#[test]
fn a_shift_of_constants_folds() {
    let p = fte_progs("float x;\nvoid() t = { x = 1 << 23; x = 255.9 >> 4; };\n");
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(StoreF, immediate(&p, 8_388_608.0), global(&p, "x"), 0)
    );
    assert_eq!(t[1], st(StoreF, immediate(&p, 15.0), global(&p, "x"), 0));
}

// spec FTE-19.11: a shift by a value is floor(a * pow(2, b)) with the program's pow and floor,
// and `>>` divides
#[test]
fn a_shift_by_a_value_is_floor_of_a_power() {
    let p = fte_progs(
        "float(float a, float b) pow = #1;\nfloat(float a) floor = #2;\nfloat x, n;\n\
         void() t = { x = 3 << n; x = 3 >> n; };\n",
    );
    let (pow, floor) = (global(&p, "pow"), global(&p, "floor"));
    let (three, n) = (immediate(&p, 3.0), global(&p, "n"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), 4, 0));
    assert_eq!(t[1], st(StoreF, n, 7, 0));
    assert_eq!(t[2], st(Call2, pow, 0, 0));
    // FTE-18.12: the product is written straight to the slot, no STORE_F.
    assert_eq!(t[3], st(MulF, three, 1, 4));
    assert_eq!(t[4], st(Opcode::Call1, floor, 0, 0));
    assert_eq!(t[5], st(StoreF, 1, global(&p, "x"), 0));
    assert_eq!(t[9], st(DivF, three, 1, 4));
}

// spec FTE-19.11: with no pow, a shift by a value calls bitshift, `>>` with the count negated
#[test]
fn a_shift_without_pow_calls_bitshift() {
    let p = fte_progs(
        "float(float a, float b) bitshift = #1;\nfloat x, n;\nvoid() t = { x = 3 >> n; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(SubF, immediate(&p, 0.0), global(&p, "n"), t[0].c));
    assert_eq!(t[1], st(StoreF, immediate(&p, 3.0), 4, 0));
    assert_eq!(t[2], st(StoreF, t[0].c, 7, 0));
    assert_eq!(t[3], st(Call2, global(&p, "bitshift"), 0, 0));
}

// spec FTEF-32.32: in a body a call of a constant FTEQCC folds by its name makes no call
#[test]
fn a_folded_builtin_call_makes_no_call() {
    let p = fte_progs(
        "float(float f) floor = #1;\nfloat(float f) sqrt = #2;\nfloat x;\n\
         void() t = { x = floor(2.5); x = sqrt(x); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), global(&p, "x"), 0));
    assert_eq!(t[1], st(StoreF, global(&p, "x"), 4, 0));
}

// spec FTEF-15.11: a wrap definition takes over its function's number, the wrapped body moves
// to `prior*NAME` at the end of the table, and `prior` is a constant of that record's number
#[test]
fn a_wrap_calls_the_body_it_moved() {
    let p = fte_progs(
        "void() a = #1;\nvoid() b = #2;\nvoid() f = { a(); };\n\
         __wrap void() f = { prior(); b(); };\n",
    );
    let number =
        usize::try_from(p.globals[usize::try_from(global(&p, "f")).unwrap()].bits()).unwrap();
    let wrapper = &p.functions[number];
    assert_eq!(string(&p, wrapper.s_name), "f");
    let moved = p.functions.last().unwrap();
    assert_eq!(string(&p, moved.s_name), "prior*f");
    let first = usize::try_from(moved.first_statement).unwrap();
    assert_eq!(
        p.statements[first],
        st(Opcode::Call0, global(&p, "a"), 0, 0)
    );
    let start = usize::try_from(wrapper.first_statement).unwrap();
    let call = p.statements[start];
    assert_eq!(call.op, u32::from(Opcode::Call0.number()));
    let prior = usize::try_from(p.globals[usize::try_from(call.a).unwrap()].bits()).unwrap();
    assert_eq!(prior, p.functions.len() - 1);
    assert_eq!(
        p.statements[start + 1],
        st(Opcode::Call0, global(&p, "b"), 0, 0)
    );
}

// spec FTE-21.9, FTEF-15.11: the moved body's block of locals goes with its record, so the
// wrapper and `prior*NAME` each have a block of their own, the moved one's after the
// wrapper's, and each body reads its parameter at its own block
#[test]
fn a_wrapped_body_keeps_its_block_of_locals_with_its_record() {
    let p = fte_progs(
        "void(float x) f = { x = 1; };\n__wrap void(float x) f = { prior(x); x = 2; };\n",
    );
    let wrapper = function(&p, "f");
    let moved = function(&p, "prior*f");
    assert_eq!((wrapper.locals, moved.locals), (1, 1));
    assert!(wrapper.parm_start > 0 && moved.parm_start > wrapper.parm_start);
    let first = usize::try_from(moved.first_statement).unwrap();
    assert_eq!(
        p.statements[first],
        st(StoreF, immediate(&p, 1.0), moved.parm_start, 0)
    );
    let start = usize::try_from(wrapper.first_statement).unwrap();
    assert_eq!(p.statements[start], st(StoreF, wrapper.parm_start, 4, 0));
    assert_eq!(
        p.statements[start + 2],
        st(StoreF, immediate(&p, 2.0), wrapper.parm_start, 0)
    );
}

// spec FTE-19.12: `v & w` of vectors is BITAND_F of each component into a vector temporary, and
// `v ^ w` is `(v & ~w) | (w & ~v)` with each `~` as SUB_V from '-1 -1 -1'
#[test]
fn vector_bit_operators_work_by_component() {
    let p = fte_progs("vector v, w, r;\nvoid() t = { r = v & w; r = v ^ w; };\n");
    let (v, w) = (global(&p, "v"), global(&p, "w"));
    let t = body(&p, "t");
    let c = t[0].c;
    for i in 0..3 {
        let s = t[usize::try_from(i).unwrap()];
        assert_eq!(s, st(BitAnd, v + i, w + i, c + i));
    }
    assert_eq!(t[3], st(StoreV, c, global(&p, "r"), 0));
    let minus_one = immediate_vector(&p, [-1.0; 3]);
    assert_eq!(t[4], st(SubV, minus_one, w, t[4].c));
    assert_eq!(t[5], st(BitAnd, v, t[4].c, t[5].c));
    assert_eq!(t[8], st(SubV, minus_one, v, t[8].c));
    assert_eq!(t[12].op, u32::from(BitOr.number()));
}

// spec FTEF-18.5: `a = b, c;` stores `b` and then reads `c`, whose value is discarded
#[test]
fn a_sequence_runs_each_expression_in_turn() {
    let p = fte_progs("float a, b, c;\nfloat() f = #1;\nvoid() t = { a = b, f(); };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "b"), global(&p, "a"), 0));
    assert_eq!(t[1], st(Opcode::Call0, global(&p, "f"), 0, 0));
}

// spec FTE-22.7: with autoprototyping, a definition used before it is read is made in the first
// pass, in its definition's place among the others
#[test]
fn autoprototyping_makes_definitions_in_their_written_order() {
    let p =
        fte_progs("#pragma autoproto\nvoid() t = { later = 1; };\nfloat first;\nfloat later;\n");
    assert!(global(&p, "first") < global(&p, "later"));
}

// spec FTE-13.19: an array writes no definition of its own, one for each element, and an array
// of structs each element's members after it
#[test]
fn an_array_is_written_as_its_elements() {
    let p = fte_progs(
        "typedef struct { string m; float f; } pose;\nstring s[2];\npose poses[2];\nvoid() t = {};\n",
    );
    let names: Vec<String> = p
        .global_defs
        .iter()
        .map(|d| string(&p, d.s_name))
        .filter(|n| n.starts_with('s') || n.starts_with("poses"))
        .collect();
    assert_eq!(
        names,
        [
            "s[0]",
            "s[1]",
            "poses[0]",
            "poses[0].m",
            "poses[0].f",
            "poses[1]",
            "poses[1].m",
            "poses[1].f"
        ]
    );
    let first = p
        .global_defs
        .iter()
        .find(|d| string(&p, d.s_name) == "poses[1]")
        .unwrap();
    assert_eq!(first.type_bits & 0x7fff, 14);
    assert_eq!(
        i32::try_from(first.ofs).unwrap(),
        global(&p, "poses[0]") + 2
    );
}

// spec FTE-18.6: a variadic function first copies the slots after its named parameters into a
// static `__va_list` of 24 vectors, a slot past the eighth from its `$parmN` global
#[test]
fn a_variadic_function_copies_its_slots_to_va_list() {
    let p = fte_progs("float(float a, ...) f = { return a; };\n");
    let s = body(&p, "f");
    let list = global(&p, "__va_list");
    for (i, statement) in (0_i32..).zip(&s[..7]) {
        assert_eq!(*statement, st(StoreV, 7 + 3 * i, list + 3 * i, 0));
    }
    assert_eq!(s[7], st(StoreV, global(&p, "$parm8"), list + 21, 0));
    assert_eq!(s[23], st(StoreV, global(&p, "$parm24"), list + 69, 0));
    assert_eq!(s[24].op, u32::from(Return.number()));
    let elements = p
        .global_defs
        .iter()
        .filter(|d| string(&p, d.s_name).starts_with("__va_list["))
        .count();
    assert_eq!(elements, 24);
}

// spec FTE-13.19: a struct value is written as its members, with no definition of its own
#[test]
fn a_struct_value_is_written_as_its_members() {
    let p = fte_progs("typedef struct { string m; float f; } pose;\npose p;\nvoid() t = {};\n");
    let names: Vec<String> = p
        .global_defs
        .iter()
        .map(|d| string(&p, d.s_name))
        .filter(|n| n.starts_with('p'))
        .collect();
    assert_eq!(names, ["p.m", "p.f"]);
}

// spec FTE-13.14: a parameter of a field type makes no field definition
#[test]
fn a_field_parameter_makes_no_field_definition() {
    let p = fte_progs(".string target;\nvoid(.string field) f = {};\n");
    let fields: Vec<String> = p
        .field_defs
        .iter()
        .skip(1)
        .map(|d| string(&p, d.s_name))
        .collect();
    assert_eq!(fields, ["target"]);
}

// spec QC-11.7: a local vector's components are at its own words, not a field's components of
// the same names
#[test]
fn a_local_vectors_components_are_its_own() {
    let p = fte_progs(
        ".vector velocity;\nvoid() t = { vector velocity; velocity = '1 2 3'; velocity_z = 200; };\n",
    );
    let t = body(&p, "t");
    let local = t[0].b;
    assert_eq!(
        t[0],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 3.0]), local, 0)
    );
    assert_eq!(t[1], st(StoreF, immediate(&p, 200.0), local + 2, 0));
}

// spec FTE-18.7: a call passes a parameter's default for an empty slot and for each trailing
// parameter with one that is not optional
#[test]
fn a_call_passes_its_parameters_defaults() {
    let p = fte_progs(
        "float x;\nfloat(float a, float b = 7, float c = 9) f = { return a; };\n\
         void() t = { x = f(1); x = f(1, , 2); };\n",
    );
    let t = body(&p, "t");
    let (one, two, seven, nine) = (
        immediate(&p, 1.0),
        immediate(&p, 2.0),
        immediate(&p, 7.0),
        immediate(&p, 9.0),
    );
    assert_eq!(t[0], st(StoreF, one, 4, 0));
    assert_eq!(t[1], st(StoreF, seven, 7, 0));
    assert_eq!(t[2], st(StoreF, nine, 10, 0));
    assert_eq!(t[3].op, u32::from(Opcode::Call3.number()));
    assert_eq!(t[6], st(StoreF, seven, 7, 0));
    assert_eq!(t[7], st(StoreF, two, 10, 0));
}

// spec FTE-18.7: a default that is a cast within its basic type passes its operand's value
#[test]
fn a_cast_default_passes_its_operand() {
    let p = fte_progs(
        "float(...) yes = { return 1; };\n\
         void(float(entity e) p = (float(entity e))yes) f = {};\nvoid() t = { f(); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "yes"), 4, 0));
}

// spec FTE-18.8: with autoprototyping a default naming a function is no default, so the call
// passes nothing for it, and a literal or a field default is still passed
#[test]
fn autoprototyping_drops_a_named_default() {
    let p = fte_progs(
        "#pragma autoproto\nfloat(entity e) yes = { return 1; };\n.string target;\n\
         void(float a = 5, .string s = target, float(entity e) p = yes) f = {};\n\
         void() t = { f(); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 5.0), 4, 0));
    assert_eq!(t[1], st(StoreF, global(&p, "target"), 7, 0));
    assert_eq!(t[2].op, u32::from(Opcode::Call2.number()));
}

// spec FTE-18.10: a bare return in a function that returns a value returns its `ret*` local,
// the same one each time, the body ends with one more RETURN of it before DONE, and in a void
// function a bare return returns 0
#[test]
fn a_bare_return_returns_the_ret_local() {
    let p =
        fte_progs("float x;\nfloat() f = { if (x) return; return; };\nvoid() g = { return; };\n");
    let ret = global(&p, "ret*");
    let f = body(&p, "f");
    let returns: Vec<i32> = f
        .iter()
        .filter(|s| s.op == u32::from(Return.number()))
        .map(|s| s.a)
        .collect();
    assert_eq!(returns, [ret, ret, ret]);
    assert_eq!(opcodes(&f), ops(&[IfNot, Return, Return, Return, Done]));
    assert_eq!(body(&p, "g")[0], st(Return, 0, 0, 0));
}

// spec FTEF-16.16: a `case` nested in a statement of the body is a label of the switch, tested
// with the others after the body, as the pinned FTEQCC compiles `case 2:` inside an `if`
#[test]
fn a_nested_case_is_a_label_of_its_switch() {
    let p = fte_progs(
        "float a, b;\nvoid() t = { switch (a) { case 1: if (b) { case 2: b = 3; } break; \
         default: b = 4; } };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            Goto, IfNot, StoreF, Goto, StoreF, Goto, EqF, If, EqF, If, Goto, Done
        ])
    );
    // The `GOTO`s jump by their `a`, `IF` and `IFNOT` by their `b`, as FTEQCC wrote them.
    let gotos = [0, 3, 5, 10].map(|at| i64::from(t[at].a));
    let tests = [1, 7, 9].map(|at| i64::from(t[at].b));
    assert_eq!(gotos, [6, 8, 6, -6]);
    assert_eq!(tests, [2, -6, -7]);
}

// spec FTEF-18.2, FTEF-18.39: a function defined in another's body takes the record after the
// outer function's, with no name; its statements follow the outer function's DONE, and the local
// is stored with its number when the outer function runs, its own word left 0
#[test]
fn a_nested_function_follows_its_outer_function() {
    let p = fte_progs("void() a = #1;\nvoid() t = { void() g = { a(); }; g(); };\n");
    let outer = p
        .functions
        .iter()
        .position(|f| string(&p, f.s_name) == "t")
        .unwrap();
    let inner = outer + 1;
    let record = &p.functions[inner];
    assert_eq!(string(&p, record.s_name), "");
    let t = body(&p, "t");
    let g = t[0].b;
    let number = u32::try_from(inner).unwrap();
    assert_eq!(p.globals[usize::try_from(t[0].a).unwrap()].bits(), number);
    assert_eq!(p.globals[usize::try_from(g).unwrap()].bits(), 0);
    assert_eq!(
        t,
        [
            st(Opcode::StoreFnc, t[0].a, g, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let first = usize::try_from(record.first_statement).unwrap();
    assert_eq!(
        first,
        usize::try_from(function(&p, "t").first_statement).unwrap() + 3
    );
    assert_eq!(
        p.statements[first..first + 2],
        [st(Opcode::Call0, global(&p, "a"), 0, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTEF-18.39: nested functions take their records in the order FTEQCC reads them, a
// nested function's own after it and before its outer function's next one
#[test]
fn nested_functions_are_numbered_in_reading_order() {
    let p = fte_progs(concat!(
        "void() a = #1;\n",
        "void() t = { void() g = { void() h = { a(); }; h(); }; void() k = { a(); }; k(); g(); };\n",
        "void() u = {};\n",
    ));
    let names: Vec<String> = p.functions.iter().map(|f| string(&p, f.s_name)).collect();
    let outer = names.iter().position(|n| n == "t").unwrap();
    assert_eq!(names[outer + 1..], ["", "", "", "u"]);
    let t = body(&p, "t");
    // `g` is the record after `t`, `k` the one after `g`'s own `h`.
    let constant = |s: &Statement| p.globals[usize::try_from(s.a).unwrap()].bits();
    assert_eq!(constant(&t[0]), u32::try_from(outer + 1).unwrap());
    assert_eq!(constant(&t[1]), u32::try_from(outer + 3).unwrap());
    let firsts: Vec<i32> = p.functions[outer..outer + 5]
        .iter()
        .map(|f| f.first_statement)
        .collect();
    assert!(firsts.windows(2).all(|w| w[0] < w[1]), "{firsts:?}");
}

// spec FTEF-18.39: a static nested function keeps its name, and its local's word holds its number
// with no store
#[test]
fn a_static_nested_function_is_named_and_initialised() {
    let p = fte_progs("void() a = #1;\nvoid() t = { static void() g = { a(); }; g(); };\n");
    let outer = p
        .functions
        .iter()
        .position(|f| string(&p, f.s_name) == "t")
        .unwrap();
    assert_eq!(string(&p, p.functions[outer + 1].s_name), "g");
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(
        p.globals[usize::try_from(t[0].a).unwrap()].bits(),
        u32::try_from(outer + 1).unwrap()
    );
}

// spec FTEF-18.39: a nested function that only `#pragma defaultstatic` makes static is written
// as one written `static` is (FTEF-21.14: `isstatic=defaultstatic`)
#[test]
fn a_defaultstatic_nested_function_is_written_as_a_static_one() {
    let written = fte_progs("void() a = #1;\nvoid() t = { static void() g = { a(); }; g(); };\n");
    let defaulted = fte_progs(
        "#pragma defaultstatic 1\nvoid() a = #1;\nvoid() t = { void() g = { a(); }; g(); };\n",
    );
    assert_eq!(written.statements, defaulted.statements);
    assert_eq!(written.globals, defaulted.globals);
}

// spec FTEF-32.15: a local array's braced initialiser stores each element in turn, a value an
// operator made folded into its element, and a string element by STORE_S
#[test]
fn a_local_arrays_initialiser_stores_each_element() {
    let p = fte_progs(concat!(
        "entity self;\n.float f;\nfloat Q = 4;\n",
        "void() t = { float a[3] = { Q, 2, self.f }; string s[2] = { \"x\", \"y\" }; };\n",
    ));
    let t = body(&p, "t");
    let a = global(&p, "a");
    let s = global(&p, "s");
    assert_eq!(
        t,
        [
            st(StoreF, global(&p, "Q"), a, 0),
            st(StoreF, immediate(&p, 2.0), a + 1, 0),
            st(Opcode::LoadF, global(&p, "self"), global(&p, "f"), a + 2),
            st(StoreS, immediate_string(&p, "x"), s, 0),
            st(StoreS, immediate_string(&p, "y"), s + 1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.15: a local array's initialiser with more elements than the array is FTEQCC's
// `QCC_PR_Expect("}")` error after the last element it takes; one with fewer stores only those
#[test]
fn a_local_arrays_initialiser_is_read_up_to_its_size() {
    let error = compile_fteqcc("void() t = { float a[2] = { 1, 2, 3 }; };\n").unwrap_err();
    let CompileError::Diagnostics(found) = error else {
        panic!("{error:?}");
    };
    assert!(
        found.iter().any(|d| d.diagnostic.code == Code::E0204),
        "{found:?}"
    );
    let p = fte_progs("void() t = { float a[3] = { 1 }; };\n");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(StoreF, immediate(&p, 1.0), global(&p, "a"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-29.14: `arr[d]++` reads the element by the getter, adds 1 to its value and stores
// the sum by the setter, the getter's record before the setter's
#[test]
fn an_element_incremented_by_a_value_index_is_read_then_stored() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d;\nvoid() t = { arr[d]++; };\n",
    );
    let (d, get, set) = (
        global(&p, "d"),
        global(&p, "ArrayGet*arr"),
        global(&p, "ArraySet*arr"),
    );
    let t = body(&p, "t");
    let sum = t[2].c;
    assert_eq!(
        t,
        [
            st(StoreF, d, 4, 0),
            st(Opcode::Call1, get, 0, 0),
            st(AddF, 1, immediate(&p, 1.0), sum),
            st(StoreF, d, 4, 0),
            st(StoreF, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let names: Vec<String> = p.functions.iter().map(|f| string(&p, f.s_name)).collect();
    let getter = names.iter().position(|n| n == "ArrayGet*arr").unwrap();
    assert_eq!(names[getter + 1], "ArraySet*arr");
}

// spec FTE-3.6: the branch a constant condition drops is compiled and its statements taken out
// again, so the accessor function its array store made stays, and a `break` in it is forgotten
#[test]
fn a_dropped_branch_keeps_the_accessor_it_made_and_loses_its_jumps() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d;\nvoid() t = { \
         while (d) { if (1) { d = 1; } else { arr[d] = 2; break; } } };\n",
    );
    let (d, set) = (global(&p, "d"), global(&p, "ArraySet*arr"));
    assert!(set > 0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(IfNot, d, 3, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(Goto, -2, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.14: `arr[i] += e` with an index that is a temporary evaluates `e` first, then
// reads the element by the getter with the index stored to the parameter (not folded into the
// statement that made it, since the setter stores it again), adds and stores by the setter
#[test]
fn an_element_at_a_computed_index_is_read_after_the_value_and_the_index_stored_twice() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d, e;\nvoid() t = { arr[d & 3] += e * 2; };\n",
    );
    let (d, e, get, set) = (
        global(&p, "d"),
        global(&p, "e"),
        global(&p, "ArrayGet*arr"),
        global(&p, "ArraySet*arr"),
    );
    let t = body(&p, "t");
    let (index, product, sum) = (t[0].c, t[1].c, t[4].c);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 3.0), index),
            st(MulF, e, immediate(&p, 2.0), product),
            st(StoreF, index, 4, 0),
            st(Opcode::Call1, get, 0, 0),
            st(AddF, 1, product, sum),
            st(StoreF, index, 4, 0),
            st(StoreF, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.6: a `break` before a dropped branch stays, one in the dropped branch and a
// `continue` after it are forgotten, and a `case` label a dropped branch recorded is forgotten
// too, so the switch's test jumps to the kept body
#[test]
fn a_dropped_branchs_jumps_and_labels_are_forgotten_and_earlier_ones_kept() {
    let p = fte_progs(
        "float d;\nvoid() t = { while (d) { if (d) break; if (1) { d = 1; } else { break; \
         continue; } d = 2; } };\nvoid() u = { switch (d) { case 1: if (1) { d = 3; } else { \
         case 2: d = 4; } d = 5; } };\n",
    );
    let d = global(&p, "d");
    assert_eq!(
        body(&p, "t"),
        [
            st(IfNot, d, 6, 0),
            st(IfNot, d, 2, 0),
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(StoreF, immediate(&p, 2.0), d, 0),
            st(Goto, -5, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let u = body(&p, "u");
    let hit = u[4].c;
    assert_eq!(
        u,
        [
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 3.0), d, 0),
            st(StoreF, immediate(&p, 5.0), d, 0),
            st(Goto, 3, 0, 0),
            st(EqF, d, immediate(&p, 1.0), hit),
            st(If, hit, -4, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.14: `varr[i] += v` of a vector array reads the element by the getter with the
// index divided by 3 and stores the sum by the setter with the index divided again
#[test]
fn a_vector_element_compound_assignment_divides_its_index_for_both_calls() {
    let p = fte_progs(
        "void(string e) error = #10;\nvector varr[2]; float d; vector v;\nvoid() t = { \
         varr[d & 1] += v; };\n",
    );
    let (d, v, get, set) = (
        global(&p, "d"),
        global(&p, "v"),
        global(&p, "ArrayGet*varr"),
        global(&p, "ArraySet*varr"),
    );
    let t = body(&p, "t");
    let (index, words, sum) = (t[0].c, t[1].c, t[4].c);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 1.0), index),
            st(MulF, index, immediate(&p, 3.0), words),
            st(DivF, words, immediate(&p, 3.0), 4),
            st(Opcode::Call1, get, 0, 0),
            st(Opcode::AddV, 1, v, sum),
            st(DivF, words, immediate(&p, 3.0), 4),
            st(Opcode::StoreV, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-16.2: a type an earlier file of the module declares names a type in a later one,
// so `(Thing) 1` there is a cast, while `(gf0) & 3` of a variable stays a `&`
#[test]
fn a_cast_to_a_type_an_earlier_file_declared_is_a_cast() {
    let p = fte_files(&[
        ("a.qc", "typedef float Thing;\nfloat gf0, x;\n"),
        ("b.qc", "void() t = { x = (Thing) 1; x = (gf0) & 3; };\n"),
    ]);
    let (gf0, x) = (global(&p, "gf0"), global(&p, "x"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 1.0), x, 0),
            st(BitAnd, gf0, immediate(&p, 3.0), x),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.14: `x = arr[d]++` copies the getter's value to a temporary before the sum is
// stored, and `x` takes the copy
#[test]
fn an_incremented_elements_old_value_is_its_value() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d, x;\nvoid() t = { x = arr[d]++; };\n",
    );
    let t = body(&p, "t");
    let old = t[2].b;
    assert_eq!(t[2], st(StoreF, 1, old, 0));
    assert_eq!(t[3], st(AddF, old, immediate(&p, 1.0), t[3].c));
    assert_eq!(t[7], st(StoreF, old, global(&p, "x"), 0));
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

// spec FTEF-29.13: a local's initialiser that an operator made is folded into the operator, as
// any store to a definition is
#[test]
fn a_local_initialiser_folds_into_its_operator() {
    let p = fte_progs("float a, b;\nvoid() t = { float q = a * b; a = q; };\n");
    let (a, b, q) = (global(&p, "a"), global(&p, "b"), global(&p, "q"));
    assert_eq!(
        body(&p, "t"),
        [st(MulF, a, b, q), st(StoreF, q, a, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTE-3.6: a constant condition makes no test: `while (1)` is its body and a GOTO back,
// `while (0)` a GOTO past the loop, `do ... while (1)` a GOTO back and `do ... while (0)`
// nothing, and `if` keeps the branch a constant selects with no jump
#[test]
fn a_constant_condition_makes_no_test() {
    let p = fte_progs(
        "float x;\n\
         void() t = { while (1) { x = 1; } };\n\
         void() u = { while (0) { x = 1; } x = 2; };\n\
         void() v = { do { x = 3; } while (1); do { x = 4; } while (0); x = 5; };\n\
         void() w = { if (1) x = 6; else x = 7; if (0) x = 8; else x = 9; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(
        body(&p, "t"),
        [store(1.0), st(Goto, -1, 0, 0), st(Done, 0, 0, 0)]
    );
    assert_eq!(
        body(&p, "u"),
        [
            st(Goto, 3, 0, 0),
            store(1.0),
            st(Goto, -2, 0, 0),
            store(2.0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(
        body(&p, "v"),
        [
            store(3.0),
            st(Goto, -1, 0, 0),
            store(4.0),
            store(5.0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(body(&p, "w"), [store(6.0), store(9.0), st(Done, 0, 0, 0)]);
}

// spec FTE-3.6: `if` of a constant of any other type keeps a branch by the constant's word,
// a string immediate, the empty one too, and an initialised global string among them
#[test]
fn an_if_on_a_string_constant_keeps_a_branch() {
    let p = fte_progs(
        "float x; string S = \"a\"; entity E;\n\
         void() t = { if (\"a\") x = 1; else x = 2; if (S) x = 3; else x = 4; };\n\
         void() u = { if (\"\") x = 5; else x = 6; if (E) x = 7; else x = 8; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(body(&p, "t"), [store(1.0), store(3.0), st(Done, 0, 0, 0)]);
    assert_eq!(
        body(&p, "u"),
        [
            store(5.0),
            st(IfNot, global(&p, "E"), 3, 0),
            store(7.0),
            st(Goto, 2, 0, 0),
            store(8.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.13: a field argument's entity that is a call's value stays referenced until
// the field is loaded, so a later call's clobber copies it first, for a store through it too
#[test]
fn a_field_references_entity_is_copied_before_a_later_call() {
    let p = fte_progs(
        ".vector origin; entity() spawn = #14; float() bar = #5; vector() barv = #6;\n\
         void(vector a, float b) foo = #7;\n\
         void() t = { foo(spawn().origin, bar()); spawn().origin = barv(); };\n",
    );
    let (spawn, bar, barv, foo) = (
        global(&p, "spawn"),
        global(&p, "bar"),
        global(&p, "barv"),
        global(&p, "foo"),
    );
    let origin = global(&p, "origin");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, spawn, 0, 0),
            st(StoreF, 1, t[1].b, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(Opcode::LoadV, t[1].b, origin, 4),
            st(StoreF, 1, 7, 0),
            st(Call2, foo, 0, 0),
            st(Opcode::Call0, spawn, 0, 0),
            st(StoreF, 1, t[7].b, 0),
            st(Opcode::Call0, barv, 0, 0),
            st(Opcode::Address, t[7].b, origin, t[9].c),
            st(Opcode::StorepV, 1, t[9].c, 0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_ne!(t[1].b, 1);
}

// spec FTEF-26.15: a fold with one constant frees the operand it drops, a call's value
// among them, so no later clobber copies it
#[test]
fn a_fold_frees_the_calls_value_it_drops() {
    let p = fte_progs(
        "float() bar = #5; void() g = #8; float x;\n\
         void() t = { (x = bar()) && 0; g(); x = (0 && bar()); g(); x = (bar() && 0); g();\n\
         x = (0 & bar()); g(); x = (1 || bar()); g(); };\n",
    );
    let (bar, g, x) = (global(&p, "bar"), global(&p, "g"), global(&p, "x"));
    let (zero, one) = (immediate(&p, 0.0), immediate(&p, 1.0));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, 1, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, one, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.3: a float field passed to an `int` parameter is `ftoi`'s field argument,
// loaded straight into the first slot, the conversion's value then stored to the slot
#[test]
fn a_float_field_of_an_int_parameter_is_converted_through_ftoi() {
    let p = fte_progs(
        "int(float f) ftoi = #9; void(int n) f = #10; .float cnt; entity e; float x;\n\
         void() t = { f(e.cnt); f(x); };\n",
    );
    let (ftoi, f, e, x) = (
        global(&p, "ftoi"),
        global(&p, "f"),
        global(&p, "e"),
        global(&p, "x"),
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::LoadF, e, global(&p, "cnt"), 4),
            st(Call1, ftoi, 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, f, 0, 0),
            st(StoreF, x, 4, 0),
            st(Call1, ftoi, 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, f, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-23.10: under `ifvector` a vector condition is `NOT_V` and `IF`, and the jump
// copies no alias a statement has read (FTE-18.13)
#[test]
fn an_ifvector_test_is_not_v_then_if() {
    let p = fte_progs(
        "#pragma flag enable ifvector\nvector() vecfn = #5; float() f = #6; void() g = #8;\n\
         float x;\nvoid() t = { if (vecfn()) g(); x = f(); if (vecfn()) g(); };\n",
    );
    let (vecfn, f, g, x) = (
        global(&p, "vecfn"),
        global(&p, "f"),
        global(&p, "g"),
        global(&p, "x"),
    );
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, vecfn, 0, 0),
            st(NotV, 1, 0, t[1].c),
            st(If, t[1].c, 2, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, f, 0, 0),
            st(StoreF, 1, x, 0),
            st(Opcode::Call0, vecfn, 0, 0),
            st(NotV, 1, 0, t[7].c),
            st(If, t[7].c, 2, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.7: no GOTO past a switch's tests after a body ending in a RETURN that no jump
// targets past, one after a body ending in a `break` another `break` jumps past, and one
// after an empty body
#[test]
fn a_switch_body_ending_in_a_jump_has_no_goto_past_the_tests() {
    let p = fte_progs(
        "float x;\n\
         float() t = { switch (x) { case 1: return 1; case 2: return 2; } return 0; };\n\
         void() u = { switch (x) { case 1: if (x) break; x = 1; break; case 2: x = 2; } x = 3; };\n\
         void() v = { switch (x) { } x = 4; };\n",
    );
    let x = global(&p, "x");
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 3, 0, 0),
            st(Return, one, 0, 0),
            st(Return, two, 0, 0),
            st(EqF, x, one, t[3].c),
            st(If, t[3].c, -3, 0),
            st(EqF, x, two, t[5].c),
            st(If, t[5].c, -4, 0),
            st(Return, immediate(&p, 0.0), 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
    let u = body(&p, "u");
    assert_eq!(
        u,
        [
            st(Goto, 7, 0, 0),
            st(IfNot, x, 2, 0),
            st(Goto, 9, 0, 0),
            st(StoreF, one, x, 0),
            st(Goto, 7, 0, 0),
            st(StoreF, two, x, 0),
            st(Goto, 5, 0, 0),
            st(EqF, x, one, u[7].c),
            st(If, u[7].c, -7, 0),
            st(EqF, x, two, u[9].c),
            st(If, u[9].c, -5, 0),
            st(StoreF, immediate(&p, 3.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(
        body(&p, "v"),
        [
            st(Goto, 2, 0, 0),
            st(Goto, 1, 0, 0),
            st(StoreF, immediate(&p, 4.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.8: `case 0:` tests the switched value itself with IFNOT, and the GOTO after the
// tests is made only for a `default`
#[test]
fn a_null_case_is_ifnot_and_only_a_default_gets_a_goto() {
    let p = fte_progs(
        "float x;\n\
         void() t = { switch (x) { case 0: x = 1; break; case 2: x = 2; } x = 3; };\n\
         void() u = { switch (x) { case 1: x = 1; break; default: x = 5; } x = 3; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 5, 0, 0),
            store(1.0),
            st(Goto, 6, 0, 0),
            store(2.0),
            st(Goto, 4, 0, 0),
            st(IfNot, x, -4, 0),
            st(EqF, x, immediate(&p, 2.0), t[6].c),
            st(If, t[6].c, -4, 0),
            store(3.0),
            st(Done, 0, 0, 0)
        ]
    );
    let u = body(&p, "u");
    assert_eq!(
        u,
        [
            st(Goto, 5, 0, 0),
            store(1.0),
            st(Goto, 6, 0, 0),
            store(5.0),
            st(Goto, 4, 0, 0),
            st(EqF, x, immediate(&p, 1.0), u[5].c),
            st(If, u[5].c, -5, 0),
            st(Goto, -4, 0, 0),
            store(3.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-9.5: `e.v.y` and `e.v[0]` are the component fields `e.v_y` and `e.v_x`, read by
// LOAD_F of the component's own definition and stored through its own ADDRESS (QC-11.12: the
// component's definition, which under id's layout follows the vector field's)
#[test]
fn a_vector_fields_component_is_its_own_field() {
    let p = fte_progs(
        ".vector v; entity e; float x;\nvoid() t = { x = e.v.y; e.v[0] = x; x = e.v_z; };\n",
    );
    let (e, x) = (global(&p, "e"), global(&p, "x"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::LoadF, e, global(&p, "v_y"), x),
            st(Opcode::Address, e, global(&p, "v_x"), t[1].c),
            st(Opcode::StorepF, x, t[1].c, 0),
            st(Opcode::LoadF, e, global(&p, "v_z"), x),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-13.15: a setter's value is stored to the second slot by its size, a call's value
// first copied to a temporary after the index's store, a call's value as the index stored
// straight from the return global, and the accessors' own calls store every one-word argument
// with STORE_F
#[test]
fn a_setter_stores_its_value_by_size() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; vector varr[2]; float x; vector w;\n\
         float(float a) f = { return a; };\n\
         void() t = { arr[x] = x; varr[x] = w; arr[x] = f(x); arr[f(x)] = x; };\n",
    );
    let (x, w, f) = (global(&p, "x"), global(&p, "w"), global(&p, "f"));
    let (set, vset) = (global(&p, "ArraySet*arr"), global(&p, "ArraySet*varr"));
    let three = immediate(&p, 3.0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(StoreF, x, 4, 0),
            st(StoreF, x, 7, 0),
            st(Call2, set, 0, 0),
            st(MulF, x, three, t[3].c),
            st(DivF, t[3].c, three, 4),
            st(StoreV, w, 7, 0),
            st(Call2, vset, 0, 0),
            st(StoreF, x, 4, 0),
            st(Call1, f, 0, 0),
            st(StoreF, x, 4, 0),
            st(StoreF, 1, 7, 0),
            st(StoreF, 1, t[11].b, 0),
            st(Call2, set, 0, 0),
            st(StoreF, x, 4, 0),
            st(Call1, f, 0, 0),
            st(StoreF, 1, 4, 0),
            st(StoreF, x, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_ne!(t[11].b, 7);
    let setter = body(&p, "ArraySet*arr");
    assert!(setter.iter().any(|s| s.op == u32::from(Call1.number())));
    assert!(
        setter.iter().all(|s| s.op != u32::from(StoreS.number())),
        "the setter stores its error message with STORE_S"
    );
}

// spec FTE-14.9: a struct local of two words initialised with a struct value is copied, on
// the standard target, by STORE_FLD of each word
#[test]
fn a_struct_locals_initialiser_is_copied_by_store_fld() {
    let p = fte_progs(
        "void(string e) error = #10;\ntypedef struct { float f; string s; } P;\nP ps[2]; float x;\n\
         void() t = { P p = ps[x]; x = p.f; };\n",
    );
    let (x, get, local) = (global(&p, "x"), global(&p, "ArrayGet*ps"), global(&p, "p"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(MulF, x, immediate(&p, 2.0), t[0].c),
            st(StoreF, t[0].c, 4, 0),
            st(Call1, get, 0, 0),
            st(StoreF, 1, t[3].b, 0),
            st(AddF, t[0].c, immediate(&p, 1.0), 4),
            st(Call1, get, 0, 0),
            st(StoreF, 1, t[6].b, 0),
            st(Opcode::StoreFld, t[3].b, local, 0),
            st(Opcode::StoreFld, t[6].b, local + 1, 0),
            st(StoreF, local, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.11: an argument that is a field reference is loaded straight into its parameter
// slot, LOAD_V for three words and LOAD_F for one, after every argument's own statements and
// before any argument is stored
#[test]
fn a_field_argument_is_loaded_into_its_slot() {
    let p = fte_progs(
        ".vector v; .float f; .entity owner; entity e;\n\
         void(entity a, vector b) so = {};\nvoid(float a, float b) ff = {};\n\
         void() t = { so(e, e.owner.v); ff(e.f, e.v.y); };\n",
    );
    let e = global(&p, "e");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::LoadEnt, e, global(&p, "owner"), t[0].c),
            st(Opcode::LoadV, t[0].c, global(&p, "v"), 7),
            st(StoreF, e, 4, 0),
            st(Call2, global(&p, "so"), 0, 0),
            st(Opcode::LoadF, e, global(&p, "f"), 4),
            st(Opcode::LoadF, e, global(&p, "v_y"), 7),
            st(Call2, global(&p, "ff"), 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.12: a store of the temporary the statement before made writes that statement to
// the target instead: a parameter slot, a local vector's component, a `?:`'s temporary; not
// when another statement came between, nor for an element at a constant index
#[test]
fn a_store_of_the_statement_befores_temporary_folds_into_it() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat x, y; vector v; float arr[12];\n\
         void(float a, float b) foo = {};\n\
         void() t = { foo(x - 1, x); foo(x, x - 1); v_z = x * -1; y = x ? x / 2 : y;\n\
         v = [x, x + 1, x]; y = arr[9]; };\n",
    );
    let (x, y, v, foo) = (
        global(&p, "x"),
        global(&p, "y"),
        global(&p, "v"),
        global(&p, "foo"),
    );
    let one = immediate(&p, 1.0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(SubF, x, one, 4),
            st(StoreF, x, 7, 0),
            st(Call2, foo, 0, 0),
            st(SubF, x, one, t[3].c),
            st(StoreF, x, 4, 0),
            st(StoreF, t[3].c, 7, 0),
            st(Call2, foo, 0, 0),
            st(MulF, x, immediate(&p, -1.0), v + 2),
            st(IfNot, x, 3, 0),
            st(DivF, x, immediate(&p, 2.0), t[9].c),
            st(Goto, 2, 0, 0),
            st(StoreF, y, t[9].c, 0),
            st(StoreF, t[9].c, y, 0),
            st(AddF, x, one, t[13].c),
            st(StoreF, x, t[14].b, 0),
            st(StoreF, t[13].c, t[14].b + 1, 0),
            st(StoreF, x, t[14].b + 2, 0),
            st(StoreV, t[14].b, v, 0),
            st(StoreF, global(&p, "arr") + 9, y, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-19.13: `random(a)` is `random()` called and MUL_F of its value and `a`;
// `random(a, b)` is SUB_F of `b` and `a`, MUL_F of the value and that, and ADD_F of `a`
#[test]
fn random_with_arguments_scales_a_bare_random() {
    let p = fte_progs(
        "float() random = #7;\nfloat x, y;\n\
         void() t = { x = random(y); x = random(x, y); x = random(y) + y; };\n",
    );
    let (random, x, y) = (global(&p, "random"), global(&p, "x"), global(&p, "y"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, random, 0, 0),
            st(MulF, 1, y, x),
            st(Opcode::Call0, random, 0, 0),
            st(SubF, y, x, t[3].c),
            st(MulF, 1, t[3].c, t[4].c),
            st(AddF, t[4].c, x, x),
            st(Opcode::Call0, random, 0, 0),
            st(MulF, 1, y, t[7].c),
            st(AddF, t[7].c, y, x),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-19.79: a definition declared under `#pragma noref 1` and initialised again keeps
// its first value
#[test]
fn a_noref_definition_initialised_again_keeps_its_first_value() {
    let p = fte_progs(
        "#pragma noref 1\nconst float A = 262144;\n#pragma noref 0\nfloat A = 256;\nfloat x;\n\
         void() t = { x = A; };\n",
    );
    let a = global(&p, "A");
    assert_eq!(words(&p, a, 1), [262_144.0_f32.to_bits()]);
    assert_eq!(
        body(&p, "t"),
        [st(StoreF, a, global(&p, "x"), 0), st(Done, 0, 0, 0)]
    );
}

// spec FTEF-26.14: BITOR_F, BITAND_F, EQ_F and NE_F of two constants fold, a named constant
// counting, as do AND_F and OR_F, and a constant vector's component is a constant
#[test]
fn bit_operators_and_comparisons_of_two_constants_fold() {
    let p = fte_progs(
        "float x; vector k = '1 2 3'; const float K1 = 5;\n\
         void() t = { x = 3 | 4; x = 7 & 5; x = 3 == 3; x = 3 == 4; x = x & (1 | 2);\n\
         x = 16 * k_y; x = (1 && 2); x = (0 || 0); x = (K1 != 65536) & 1; x = K1 != 5; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(
        body(&p, "t"),
        [
            store(7.0),
            store(5.0),
            store(1.0),
            store(0.0),
            st(BitAnd, x, immediate(&p, 3.0), x),
            store(32.0),
            store(1.0),
            store(0.0),
            store(1.0),
            store(0.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.15: with one float constant operand the identities fold to the other operand,
// `0 & x` and `&&` with a false constant to 0, `||` with a true constant on the left to 1 and
// with one on the right not at all
#[test]
fn identities_with_one_constant_fold_to_the_other_operand() {
    let p = fte_progs(
        "float x, y;\n\
         void() t = { x = 0 + x; x = 0 | y; x = 1 * y; x = y + 0; x = y - 0; x = y | 0;\n\
         x = y * 1; x = y / 1; x = 0 & y; };\n\
         void() u = { x = (y && 0); x = (y || 1); x = (0 && y); x = (1 || y); x = (1 && y);\n\
         x = (y && 1); x = (y || 0); };\n\
         void() w = { if (y && 0) x = 1; else x = 2; if (y || 1) x = 3; };\n",
    );
    let (x, y) = (global(&p, "x"), global(&p, "y"));
    let (zero, one) = (immediate(&p, 0.0), immediate(&p, 1.0));
    let mut expected = vec![st(StoreF, x, x, 0)];
    expected.extend(std::iter::repeat_n(st(StoreF, y, x, 0), 7));
    expected.extend([st(StoreF, zero, x, 0), st(Done, 0, 0, 0)]);
    assert_eq!(body(&p, "t"), expected);
    assert_eq!(
        body(&p, "u"),
        [
            st(StoreF, zero, x, 0),
            st(Opcode::Or, y, one, x),
            st(StoreF, zero, x, 0),
            st(StoreF, one, x, 0),
            st(And, one, y, x),
            st(And, y, one, x),
            st(Opcode::Or, y, zero, x),
            st(Done, 0, 0, 0)
        ]
    );
    let w = body(&p, "w");
    assert_eq!(
        w,
        [
            st(StoreF, immediate(&p, 2.0), x, 0),
            st(Opcode::Or, y, one, w[1].c),
            st(IfNot, w[1].c, 2, 0),
            st(StoreF, immediate(&p, 3.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-30.16: a `?:`'s first arm is stored to the temporary by its size and its last by
// its type, an arm the statement before made written by that statement
#[test]
fn a_ternarys_arms_are_stored_by_size_then_by_type() {
    let p = fte_progs(
        "float c, a; string s, q, r; vector v, w;\n\
         void() t = { s = c ? q : \"x\"; v = c ? w : v; a = c ? a / 2 : a; s = c ? r : q; };\n",
    );
    let (c, a, s, q, r) = (
        global(&p, "c"),
        global(&p, "a"),
        global(&p, "s"),
        global(&p, "q"),
        global(&p, "r"),
    );
    let (v, w) = (global(&p, "v"), global(&p, "w"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(IfNot, c, 3, 0),
            st(StoreF, q, t[1].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreS, immediate_string(&p, "x"), t[1].b, 0),
            st(StoreS, t[1].b, s, 0),
            st(IfNot, c, 3, 0),
            st(StoreV, w, t[6].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreV, v, t[6].b, 0),
            st(StoreV, t[6].b, v, 0),
            st(IfNot, c, 3, 0),
            st(DivF, a, immediate(&p, 2.0), t[11].c),
            st(Goto, 2, 0, 0),
            st(StoreF, a, t[11].c, 0),
            st(StoreF, t[11].c, a, 0),
            st(IfNot, c, 3, 0),
            st(StoreF, r, t[16].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreS, q, t[16].b, 0),
            st(StoreS, t[16].b, s, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-21.10: a variadic function's record counts its named parameters, 0 for `entity(...)`
// and 1 for `float(float a, ...)`; spec FTE-18.6: its `__va_list` is a static taking the
// globals before its parameters, outside the locals the record counts
#[test]
fn a_variadic_function_counts_its_named_parameters_and_keeps_its_va_list_static() {
    let p = fte_progs(
        "float x; entity e;\nentity(...) f = { local float n; n = 1; return e; };\n\
         float(float a, ...) g = { return a; };\nfloat y;\n",
    );
    let f = function(&p, "f");
    let g = function(&p, "g");
    assert_eq!(f.numparms, 0);
    assert_eq!(g.numparms, 1);
    let list = global(&p, "__va_list[0]");
    assert!(
        list + 72 <= f.parm_start,
        "the va_list {list} lies before f's parameters {}",
        f.parm_start
    );
    assert!(f.locals < 72, "f's locals {} count the va_list", f.locals);
    assert_eq!(body(&p, "f")[0], st(StoreV, 4, list, 0));
}

// spec FTE-14.5, FTE-9.1: `(gst.v).y` of a struct's vector member is the member's word after
// its first, as `gst.v.z` is, with no field load
#[test]
fn a_struct_members_component_is_its_word() {
    let p = fte_progs(
        "typedef struct { float a; vector v; } S; S gst; float x;\n\
         void() t = { x = (gst.v).y; x = gst.v.z; };\n",
    );
    let (gst, x) = (global(&p, "gst"), global(&p, "x"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, gst + 2, x, 0),
            st(StoreF, gst + 3, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.7: a body ending in `break` followed by an empty `case` label gets the `GOTO` past
// the tests, which the label then targets
#[test]
fn a_case_label_at_the_end_of_a_switch_body_keeps_the_goto_past_the_tests() {
    let p = fte_progs("float d;\nvoid() u = { switch (d) { case 2: d = 1; break; case 3: } };\n");
    let d = global(&p, "d");
    let u = body(&p, "u");
    let (a, b) = (u[4].c, u[6].c);
    assert_eq!(
        u,
        [
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(Goto, 6, 0, 0),
            st(Goto, 5, 0, 0),
            st(EqF, d, immediate(&p, 2.0), a),
            st(If, a, -4, 0),
            st(EqF, d, immediate(&p, 3.0), b),
            st(If, b, -4, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-30.17: an arm that is an int, such as a folded `&&` of two constants, is made a
// float on the vanilla opcodes, a constant one the float immediate
#[test]
fn an_int_arm_of_a_ternary_is_made_a_float() {
    let p = fte_progs(
        "float gf0; float pf1;\nconst float K0 = 1; const float K2 = 6;\nvoid() t = { \
         pf1 = (gf0 ? gf0 : (K0 && K2)); pf1 = (gf0 ? (1 && 6) : (0 || 0)); };\n",
    );
    let (gf0, pf1, k0) = (global(&p, "gf0"), global(&p, "pf1"), global(&p, "K0"));
    let t = body(&p, "t");
    let (a, b, zero) = (t[1].b, t[6].b, t[8].a);
    assert_eq!(p.globals[usize::try_from(zero).unwrap()].bits(), 0);
    assert_eq!(
        t,
        [
            st(IfNot, gf0, 3, 0),
            st(StoreF, gf0, a, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, k0, a, 0),
            st(StoreF, a, pf1, 0),
            st(IfNot, gf0, 3, 0),
            st(StoreF, k0, b, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, zero, b, 0),
            st(StoreF, b, pf1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-9.3: a parenthesised vector field is loaded as a copy and its component is the
// copy's word, as a value, an argument and a store's target
#[test]
fn a_parenthesised_vector_fields_component_is_a_word_of_its_copy() {
    let p = fte_progs(
        "entity world; .vector fv; float gf0; void(float f) ff1 = #1;\nvoid() t = { \
         gf0 = (world.fv).z * 2; ff1((world.fv).y); (world.fv).x = 1; };\n",
    );
    let (world, fv, gf0, ff1) = (
        global(&p, "world"),
        global(&p, "fv"),
        global(&p, "gf0"),
        global(&p, "ff1"),
    );
    let t = body(&p, "t");
    let (a, b, c) = (t[0].c, t[2].c, t[5].c);
    assert_eq!(
        t,
        [
            st(Opcode::LoadV, world, fv, a),
            st(MulF, a + 2, immediate(&p, 2.0), gf0),
            st(Opcode::LoadV, world, fv, b),
            st(StoreF, b + 1, 4, 0),
            st(Opcode::Call1, ff1, 0, 0),
            st(Opcode::LoadV, world, fv, c),
            st(StoreF, immediate(&p, 1.0), c, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-9.6: a component of a call's vector value is the word of the alias, read from the
// temporary a later clobber copies the value to, not from the return global
#[test]
fn a_components_of_a_calls_value_follows_the_alias_to_its_copy() {
    let p = fte_progs(
        "vector gv0; float gf0; vector(vector v) normalize = #9; float(float f) ff1 = #1;\n\
         void() t = { gf0 = (normalize(gv0)).y + ff1(1); gf0 = (normalize(gv0)).z; };\n",
    );
    let (gv0, gf0, normalize, ff1) = (
        global(&p, "gv0"),
        global(&p, "gf0"),
        global(&p, "normalize"),
        global(&p, "ff1"),
    );
    let t = body(&p, "t");
    let copy = t[3].b;
    assert_eq!(
        t,
        [
            st(Opcode::StoreV, gv0, 4, 0),
            st(Opcode::Call1, normalize, 0, 0),
            st(StoreF, immediate(&p, 1.0), 4, 0),
            st(Opcode::StoreV, 1, copy, 0),
            st(Opcode::Call1, ff1, 0, 0),
            st(AddF, copy + 1, 1, gf0),
            st(Opcode::StoreV, gv0, 4, 0),
            st(Opcode::Call1, normalize, 0, 0),
            st(StoreF, 3, gf0, 0),
            st(Done, 0, 0, 0),
        ]
    );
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

// spec FTE-9.6: a word of a call's value is a word of its alias: a component field statement
// of a call's entity copies nothing, a shortened `NOT` of a component revives the alias and
// tests the copy's word, and a cast keeps the word
#[test]
fn a_word_of_a_calls_value_follows_its_alias() {
    let p = fte_progs(
        "entity self; .vector fv; vector(vector v) normalize = #9; entity() fe = { return self; };\n\
         void() g = {}; float x; vector v;\n\
         void() a = { fe().fv.y; g(); };\n\
         void() b = { if (!(normalize(v)).y) x = 1; };\n\
         void() c = { x = (float)(normalize(v)).y; };\n",
    );
    let (fe, g, x) = (global(&p, "fe"), global(&p, "g"), global(&p, "x"));
    assert_eq!(
        body(&p, "a"),
        [
            st(Opcode::Call0, fe, 0, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
    let b = body(&p, "b");
    assert_eq!(b[2].op, u32::from(Opcode::StoreV.number()));
    assert_eq!(b[2].a, 1);
    assert_eq!(b[3], st(Opcode::If, b[2].b + 1, 2, 0));
    assert_eq!(body(&p, "c")[2], st(StoreF, 2, x, 0));
}

// spec FTE-13.18: a field access as a statement reads the entity and loads nothing; a
// parenthesised field with a component loads the vector
#[test]
fn a_field_access_as_a_statement_loads_nothing() {
    let p = fte_progs(
        "entity self; entity ge0; .float ff; .vector fv; .entity fe;\nvoid() t = { self.ff; \
         (self.fe).ff; self.fv.y; (self.fv).y; ge0 = self; };\n",
    );
    let (this, fe, fv, ge0) = (
        global(&p, "self"),
        global(&p, "fe"),
        global(&p, "fv"),
        global(&p, "ge0"),
    );
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::LoadEnt, this, fe, t[0].c),
            st(Opcode::LoadV, this, fv, t[1].c),
            st(Opcode::StoreEnt, this, ge0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-30.3: a `?:`'s temporary is written by both arms, so no store folds into its
// last arm's statement; a later statement that reuses the temporary is folded into as any
#[test]
fn a_store_folds_into_a_statement_that_reuses_a_ternarys_temporary() {
    let p = fte_progs(
        "float x; vector gv2;\nvoid() t = { local float n; n = 0; x = n ? 1 : 2; \
         while (n < 1 && gv2.y) { n = n + 1; } };\n",
    );
    let t = body(&p, "t");
    let adds: Vec<&Statement> = t
        .iter()
        .filter(|s| s.op == u32::from(AddF.number()))
        .collect();
    assert_eq!(adds.len(), 1, "{t:?}");
    assert_eq!(adds[0].a, adds[0].c, "ADD_F n 1 n, the store folded");
    assert_eq!(
        t.iter()
            .filter(|s| s.op == u32::from(StoreF.number()))
            .count(),
        4,
        "n = 0, the two arms and x: {t:?}"
    );
}

// spec FTEF-26.3: `!` of a float or vector constant folds to the float, `!` of a string
// constant does not
#[test]
fn not_of_a_constant_folds() {
    let p = fte_progs(
        "float f; string s;\nvoid() t = { f = !0.117; f = !0; f = !'1 0 0'; f = !'0 0 0'; \
         f = !\"x\"; };\n",
    );
    let f = global(&p, "f");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[2], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[3], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[4].op, u32::from(Opcode::NotS.number()));
    assert_eq!(t[4].c, f);
}

// spec FTEF-26.3: `0 & b` is 0 once `b` is emitted, so `!` of it, a builtin of it and a
// component or an element of a vector of it fold to their constants and still call `g`
#[test]
fn a_fold_keeps_the_calls_of_its_operands() {
    let p = fte_progs(
        "float f; vector v; float() g = { return 1; }; float(float v) floor = #37;\n\
         void() t = { f = !(0 & g()); f = floor(0 & g()); f = [0 & g(), 0, 0].x; \
         f = [0 & g(), 0, 0][0]; f = '0 0 0'.x; };\n",
    );
    let (f, g) = (global(&p, "f"), global(&p, "g"));
    let t = body(&p, "t");
    let calls = t
        .iter()
        .filter(|s| s.op == u32::from(Opcode::Call0.number()) && s.a == g)
        .count();
    assert_eq!(calls, 4, "{t:?}");
    let stores: Vec<_> = t
        .iter()
        .filter(|s| s.op == u32::from(StoreF.number()) && s.b == f)
        .map(|s| s.a)
        .collect();
    // A component and an element of the vector are the word `'0 0 0'.x` stores.
    assert_eq!(stores.len(), 5, "{t:?}");
    assert_eq!(stores[2], stores[4], "{t:?}");
    assert_eq!(stores[3], stores[4], "{t:?}");
    assert_eq!(
        stores[..2],
        [immediate(&p, 1.0), immediate(&p, 0.0)],
        "{t:?}"
    );
}

// spec FTEF-32.32: `floor`, `ceil`, `sin`, `cos`, `log` and `sqrt` of a constant float fold to
// the constant, a folded argument too; of a value, or by another name, they are called
#[test]
fn some_builtins_of_a_constant_fold() {
    let p = fte_progs(
        "float f; const float K = 2.5; float(float v) ceil = #38; float(float v) floor = #37; \
         float(float v) sqrt = #99; float(float v) rint = #36;\n\
         void() t = { f = ceil(0.4); f = floor(K); f = sqrt((16)); f = rint(0.4); f = ceil(f); \
         f = ceil(!0.117); f = sqrt(2 * 2); f = floor(-K); };\n",
    );
    let (f, rint, ceil) = (global(&p, "f"), global(&p, "rint"), global(&p, "ceil"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, 2.0), f, 0));
    assert_eq!(t[2], st(StoreF, immediate(&p, 4.0), f, 0));
    assert_eq!(t[3], st(StoreF, immediate(&p, 0.4), 4, 0));
    assert_eq!(t[4], st(Opcode::Call1, rint, 0, 0));
    assert_eq!(t[6], st(StoreF, f, 4, 0));
    assert_eq!(t[7], st(Opcode::Call1, ceil, 0, 0));
    assert_eq!(t[9], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[10], st(StoreF, immediate(&p, 2.0), f, 0));
    assert_eq!(t[11], st(StoreF, immediate(&p, -3.0), f, 0));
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

// spec DIFF-14.11: the store of a vector result's first word is not folded into the statement
// that made the vector, which would write all three words from the target; a store of a whole
// result of the target's width still is (FTE-18.12)
#[test]
fn a_part_of_a_wider_result_is_stored_not_folded() {
    let p = fte_progs("float a; vector v; void() t = { a = (v * a).x; a = a * 2; };\n");
    let (a, v) = (global(&p, "a"), global(&p, "v"));
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[MulVf, StoreF, MulF, Done]));
    assert_eq!((f[0].a, f[0].b), (v, a));
    assert_eq!(
        (f[1].a, f[1].b),
        (f[0].c, a),
        "the vector's first word is stored to a"
    );
    assert_eq!(f[2].c, a, "a whole float result is folded into a");
}

// spec FTEF-32.17: a call of a constant vector's component, `v[0]` or `v.x`, is made, not
// folded, so an operator of its value is a statement reading the call's value
// spec FTEF-31.9: the component at a constant index is still a constant an operator folds
#[test]
fn a_call_of_a_vector_component_is_made() {
    let p = fte_progs(
        "float(float f) floor = #37; float a;\n\
         void() t = { a = floor(('3 0 0')[0]) + 1; a = floor(('4 0 0').x) & 1; \
         a = ('3 0 0')[0] + 1; };\n",
    );
    let a = global(&p, "a");
    let f = body(&p, "t");
    assert_eq!(
        opcodes(&f),
        ops(&[StoreF, Call1, AddF, StoreF, Call1, BitAnd, StoreF, Done])
    );
    assert_eq!(f[2].a, 1, "the call's value is added");
    assert_eq!(f[2].c, a);
    assert_eq!(f[5].a, 1, "the call's value is masked");
    assert_eq!(
        words(&p, f[6].a, 1),
        [4.0_f32.to_bits()],
        "3 + 1 folds to 4"
    );
    assert_eq!(f[6].b, a);
}

// spec DIFF-14.11: a field's vector loaded whole by LOAD_V (FTE-9.3) and read at its first
// word is stored, not folded, as the vector product is
#[test]
fn a_loaded_vectors_first_word_is_stored_not_folded() {
    let p = fte_progs(".vector fv; entity e; float a; void() t = { a = (e.fv).x; };\n");
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[LoadV, StoreF, Done]));
    assert_eq!((f[1].a, f[1].b), (f[0].c, global(&p, "a")));
}

// spec FTEF-32.17: the component at a non-zero constant index is the call's argument, its own
// word, and the call is made
#[test]
fn a_call_of_a_later_component_passes_that_component() {
    let p = fte_progs(
        "float(float f) floor = #37; float a;\nvoid() t = { a = floor(('3 4 5')[1]) + 1; };\n",
    );
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[StoreF, Call1, AddF, Done]));
    assert_eq!(
        words(&p, f[0].a, 1),
        [4.0_f32.to_bits()],
        "the second word is passed"
    );
}

// spec FTE-19.8: with a `mod` function, `a % b` is a call of it, each operand stored to its
// parameter and the value its return, as the semantic model lowered it
#[test]
fn a_remainder_calls_the_programs_mod() {
    let p = fte_progs(
        "float(float a, float b) mod = { return a; };\nfloat x; float y;\n\
         void() t = { x = x % y; };\n",
    );
    let (x, y, m) = (global(&p, "x"), global(&p, "y"), global(&p, "mod"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, x, 4, 0),
            st(StoreF, y, 7, 0),
            st(Call2, m, 0, 0),
            st(StoreF, 1, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-30.4: `-e` is `0 - e` with the zero an immediate made first, so a negated constant
// folds to its value after the zero's immediate (`QCC_MakeFloatConst(0)`)
#[test]
fn a_negated_constant_folds_after_its_zero() {
    let p = fte_progs("const float K = 3; float x; void() t = { x = -K; };\n");
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[StoreF, Done]));
    assert_eq!(words(&p, f[0].a, 1), [(-3.0_f32).to_bits()]);
    assert_eq!(
        immediate(&p, 0.0),
        f[0].a - 1,
        "the zero is made just before the value"
    );
}

// spec FTE-3.6, FTEF-31.9: a constant vector's component is a constant, so an `if` of it keeps
// only the branch it selects, as the pinned FTEQCC compiles `if (('0 0.245 3').x)` and
// `if (('0 0.245 3').y)` (2026-11-04)
#[test]
fn an_if_of_a_constant_vectors_component_keeps_one_branch() {
    let p = fte_progs(
        "float gf0;\nvoid() t = { if (('0 0.245 3').x) { gf0 = 7; } else { gf0 = 1; } };\n\
         void() u = { if (('0 0.245 3').y) { gf0 = 8; } else { gf0 = 2; } };\n",
    );
    let gf0 = global(&p, "gf0");
    assert_eq!(
        body(&p, "t"),
        [st(StoreF, immediate(&p, 1.0), gf0, 0), st(Done, 0, 0, 0)]
    );
    assert_eq!(
        body(&p, "u"),
        [st(StoreF, immediate(&p, 8.0), gf0, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTE-19.12: a vector `&` or `|` with no opcode of its own on the target is each word's
// float opcode into a vector temporary taken before its words are written, which the store
// then copies
// spec FTE-21.8: once the store has read it, the next vector takes the same shared slot, and
// a vector made from it takes another
#[test]
fn a_vector_bitwise_operator_writes_each_word_of_its_temporary() {
    let p = fte_progs("vector a, b, c;\nvoid() t = { c = a & b; c = (a | b) & a; };\n");
    let t = body(&p, "t");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    assert_eq!(
        opcodes(&t),
        ops(&[
            BitAnd, BitAnd, BitAnd, StoreV, BitOr, BitOr, BitOr, BitAnd, BitAnd, BitAnd, StoreV,
            Done
        ])
    );
    let first = t[0].c;
    for word in 0..3 {
        let w = usize::try_from(word).unwrap();
        assert_eq!((t[w].a, t[w].b, t[w].c), (a + word, b + word, first + word));
        let or = t[4 + w].c;
        assert_eq!(or, first + word, "the next vector reuses the first's slot");
        assert_eq!((t[7 + w].a, t[7 + w].b), (or, a + word));
        assert_eq!(t[7 + w].c, first + 3 + word, "the and of it takes another");
    }
    assert_eq!((t[3].a, t[3].b), (first, c));
}

// spec FTE-18.12, QC-21.5: a vector constructor stores each component to its word of a vector
// temporary, the first folded into the statement that made it when that is the last one, and a
// component left out is the float 0
#[test]
fn a_vector_constructor_folds_its_first_word() {
    let p = fte_progs("float a, b;\nvector() t = { return [a * b, b]; };\n");
    let t = body(&p, "t");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let v = t[0].c;
    assert_eq!(
        t,
        [
            st(MulF, a, b, v),
            st(StoreF, b, v + 1, 0),
            st(StoreF, immediate(&p, 0.0), v + 2, 0),
            st(Return, v, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-18.5, FTE-18.13: `a, b` reads `a`, discards it, and is `b`, so a call's value on
// the left is freed and no later call copies it out of the return global
#[test]
fn a_comma_discards_its_left_call() {
    let p = fte_progs(
        "float() g = #1;\nvoid(float x) h = #2;\nfloat a;\nvoid() t = { h((g(), a)); };\n",
    );
    let (a, g, h) = (global(&p, "a"), global(&p, "g"), global(&p, "h"));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::Call0, g, 0, 0),
            st(StoreF, a, 4, 0),
            st(Opcode::Call1, h, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-14.9: a struct local of two words initialised with a struct definition of its type
// is copied, on the standard target, by STORE_FLD of each word, written from the semantic model
#[test]
fn a_struct_local_copies_a_definition_word_by_word() {
    let p = fte_progs(
        "typedef struct { float f; string s; } P;\nP a; float x;\n\
         void() t = { P p = a; x = p.f; };\n",
    );
    let (a, x, local) = (global(&p, "a"), global(&p, "x"), global(&p, "p"));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::StoreFld, a, local, 0),
            st(Opcode::StoreFld, a + 1, local + 1, 0),
            st(StoreF, local, x, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.12: `autocvar(NAME, default)` reads the global `autocvar_NAME`, given the default
// when nothing initialised it, a call whose value is discarded too, as the pinned FTEQCC
// compiles `autocvar(foo, "0");` (2026-11-04)
#[test]
fn an_autocvar_call_gives_its_global_the_default() {
    let p =
        fte_progs("string s;\nvoid() t = { autocvar(foo, \"0\"); s = autocvar(bar, \"1\"); };\n");
    let (foo, bar, s) = (
        global(&p, "autocvar_foo"),
        global(&p, "autocvar_bar"),
        global(&p, "s"),
    );
    let text = |global: i32| string(&p, i32::try_from(words(&p, global, 1)[0]).unwrap());
    assert_eq!(text(foo), "0");
    assert_eq!(text(bar), "1");
    assert_eq!(body(&p, "t"), [st(StoreS, bar, s, 0), st(Done, 0, 0, 0)]);
}

// spec FTE-19.12, FTE-18.13: a vector `&` of a call's value reads the return global word by
// word and frees it not, so the next statement's clobber copies the value out first
#[test]
fn a_call_value_read_word_by_word_is_copied_by_the_next_statement() {
    let p = fte_progs(
        "vector() f = #1;\nfloat() g = #2;\nvector v; float x;\nvoid() t = { v = v & f(); x = g(); };\n",
    );
    let (f, g, v, x) = (
        global(&p, "f"),
        global(&p, "g"),
        global(&p, "v"),
        global(&p, "x"),
    );
    let t = body(&p, "t");
    let and = t[1].c;
    assert_eq!(
        t,
        [
            st(Opcode::Call0, f, 0, 0),
            st(BitAnd, v, 1, and),
            st(BitAnd, v + 1, 2, and + 1),
            st(BitAnd, v + 2, 3, and + 2),
            st(StoreV, and, v, 0),
            st(StoreV, 1, t[5].b, 0),
            st(Opcode::Call0, g, 0, 0),
            st(StoreF, 1, x, 0),
            st(Done, 0, 0, 0),
        ]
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

// spec FTEF-19.78, FTE-13.8: a `for` loop in a branch a constant condition drops still makes
// the accessors its statements named, the setter first, before what follows the branch
#[test]
fn a_dropped_branchs_accessors_are_made_before_what_follows() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d, g;\n\
         void() t = { if (0) { for (d = 0; d < 3; d++) { g = g * 2 + d * 3 - g / 4 + d; } \
         arr[d & 3] = d; } arr[d & 3] |= d; };\n",
    );
    let names: Vec<String> = p.functions.iter().map(|f| string(&p, f.s_name)).collect();
    assert_eq!(names, ["", "error", "t", "ArraySet*arr", "ArrayGet*arr"]);
}

// spec FTE-3.6: a `case` whose first statement is an `if` a constant condition drops keeps its
// label, which is before the dropped statements: only a label among them is forgotten
#[test]
fn a_case_before_a_dropped_branch_keeps_its_label() {
    let p = fte_progs(
        "float d, g; vector a, b;\n\
         void() t = { switch (d) { case 1: g = 1; break; case 2: if ((a == b) && 0) { g = 3; } \
         g = 2; break; } };\n",
    );
    let t = body(&p, "t");
    let tests = t
        .iter()
        .filter(|s| s.op == u32::from(EqF.number()) && s.a == global(&p, "d"))
        .count();
    assert_eq!(tests, 2, "a test for each case: {t:?}");
}

// spec DIFF-14.10: a `case` whose first statement is an `if (0)` keeps its label, where the
// pinned FTEQCC forgets the label at the statement it rewinds to
#[test]
fn a_case_at_a_dropped_branchs_start_keeps_its_label() {
    let p = fte_progs(
        "float d, g;\n\
         void() t = { switch (d) { case 1: g = 1; break; case 2: if (0) { g = 3; } g = 2; \
         break; } };\n",
    );
    let t = body(&p, "t");
    let tests = t
        .iter()
        .filter(|s| s.op == u32::from(EqF.number()) && s.a == global(&p, "d"))
        .count();
    assert_eq!(tests, 2, "a test for each case: {t:?}");
}

// spec FTE-24.3: an FTE target writes version 7 in the 16-bit layout, an opcode beyond id's by its
// FTE number; the standard target keeps version 6
#[test]
fn an_fte_target_writes_version_7_with_fte_opcodes() {
    let fte = compile_fteqcc("#pragma target fte\nint a;\nvoid() f = { a = 2; };\n").unwrap();
    assert_eq!(fte.progs.format, qc_progs::Format::Fte16);
    let store_i = u32::try_from(qc_progs::Op::StoreI.number()).unwrap();
    assert!(fte.progs.statements.iter().any(|s| s.op == store_i));
    let standard = compile_fteqcc("float a;\nvoid() f = { a = 2; };\n").unwrap();
    assert_eq!(standard.progs.format, qc_progs::Format::V6);
}

// spec FTEF-34.18, FTE-24.3: under a target with `OP_SWITCH_F`, a switch is `SWITCH_F` of its
// value with its jump to the case table, each case `CASE` of its value and a range `CASERANGE` of
// its bounds, each with its jump, a jump back written as its unsigned low 16 bits
#[test]
fn an_fte_switch_is_written_with_its_operands() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nfloat g;\nvoid(float i) f = {\n\tswitch (i) {\n\tcase 0: g = 1; \
         break;\n\tcase 2 .. 4: g = 2; break;\n\tdefault: g = 3;\n\t}\n};\n",
    )
    .unwrap();
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let statements = &compiled.progs.statements;
    let find = |op| statements.iter().find(|s| s.op == number(op)).unwrap();
    let switch = find(qc_progs::Op::SwitchF);
    assert_ne!(switch.a, 0);
    assert_ne!(switch.b, 0);
    let case = find(qc_progs::Op::Case);
    assert_ne!(case.a, 0);
    assert_ne!(case.b, 0);
    let range = find(qc_progs::Op::Caserange);
    assert_ne!(range.a, 0);
    assert_ne!(range.b, 0);
    assert_ne!(range.c, 0);
}

// spec FTEF-31.20: on an FTE target whose stores take an offset an element store at an index
// that is no constant is `GLOBALADDRESS` of the array alone, then `STOREP_*` of the value through
// that address at the integer index
#[test]
fn an_fte_element_store_is_storep_at_the_index() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nvoid f(float i, float r, vector w) { float x[6]; vector v[4]; \
         x[i] = r; v[i] = w; };\n",
    )
    .unwrap();
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let statements = &compiled.progs.statements;
    let addresses: Vec<_> = statements
        .iter()
        .filter(|s| s.op == number(qc_progs::Op::Globaladdress))
        .collect();
    assert_eq!(addresses.len(), 2);
    assert!(addresses.iter().all(|s| s.a != 0 && s.b == 0 && s.c != 0));
    let store_f = statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::StorepF))
        .unwrap();
    assert!(store_f.a != 0 && store_f.c != 0);
    assert!(addresses.iter().any(|s| s.c == store_f.b));
    let store_v = statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::StorepV))
        .unwrap();
    assert!(addresses.iter().any(|s| s.c == store_v.b));
    assert_ne!(store_f.c, 0);
    assert!(
        !statements
            .iter()
            .any(|s| s.op == number(qc_progs::Op::Call2))
    );
}

// spec FTEF-31.19: on an FTE target an element read at an index that is no constant is
// `LOADA_*` of the array and the integer index, a float's `LOADA_F` and a struct member's at the
// member's word
#[test]
fn an_fte_element_read_is_loada() {
    let compiled = compile_fteqcc(
        "#pragma target fte\ntypedef struct { float a; vector v; } pair_t;\nfloat r;\nvector w;\n\
         void f(int i) { float x[6]; pair_t p[4]; r = x[i]; w = p[i].v; };\n",
    )
    .unwrap();
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let statements = &compiled.progs.statements;
    let loada_f = statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::LoadaF))
        .unwrap();
    assert!(loada_f.a != 0 && loada_f.b != 0 && loada_f.c != 0);
    let loada_v = statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::LoadaV))
        .unwrap();
    assert!(loada_v.a != 0 && loada_v.b != 0 && loada_v.c != 0);
}

// spec FTEF-19.72: a global initialised with a constant of a type that converts to its own holds
// the constant folded to its type, a float's integer and an integer's float
#[test]
fn a_converted_constant_initialiser_is_folded() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nconst float three = 3;\nconst int two = 2;\nint i = three;\n\
         float f = two;\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let word = |name: &str| p.globals[usize::try_from(global(p, name)).unwrap()].bits();
    assert_eq!(word("i"), 3);
    assert_eq!(f32::from_bits(word("f")), 2.0);
}

// spec FTEF-34.9: an item of a global's aggregate initialiser that is an expression is folded at
// global scope, a vector array's `[0/256, 72/128]` its three floats
#[test]
fn an_aggregate_item_expression_is_folded() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nvector g[2] = { [0/256, 72/128], [24/256, 1] };\nvoid() t = {};\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let at = global(p, "g");
    let float = |i: i32| f32::from_bits(p.globals[usize::try_from(at + i).unwrap()].bits());
    assert_eq!([float(0), float(1), float(2)], [0.0, 0.5625, 0.0]);
    assert_eq!([float(3), float(4), float(5)], [0.093_75, 1.0, 0.0]);
}

// spec FTEF-19.62: an array's size written as a number the lowering does not read, `3i` or
// `0x2`, is folded, and its initialiser is read against it
#[test]
fn an_array_sized_by_a_suffixed_number_takes_its_initialiser() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nfloat g[3i] = { 1, 2, 3 };\nfloat h[0x2] = { 4, 5 };\n\
         float after;\nvoid() t = {};\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let float = |name: &str, i: i32| {
        f32::from_bits(p.globals[usize::try_from(global(p, name) + i).unwrap()].bits())
    };
    assert_eq!(
        [float("g", 0), float("g", 1), float("g", 2)],
        [1.0, 2.0, 3.0]
    );
    assert_eq!([float("h", 0), float("h", 1)], [4.0, 5.0]);
    assert!(global(p, "after") >= global(p, "h") + 2);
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

// spec FTEF-19.58: a global initialised with a constant of its type, a string or a vector, holds
// the constant's words
#[test]
fn a_global_named_after_a_string_or_vector_constant_holds_its_words() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nconst string f = \"a;b\";\nvar string s = f;\n\
         const vector v = '1 2 3';\nvar vector w = v;\nvoid t() {};\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let word = |name: &str, i: i32| p.globals[usize::try_from(global(p, name) + i).unwrap()].bits();
    assert_eq!(word("s", 0), word("f", 0));
    assert_eq!(string(p, i32::try_from(word("s", 0)).unwrap()), "a;b");
    for i in 0..3 {
        assert_eq!(word("w", i), word("v", i));
    }
}

// spec FTEF-31.21: through a pointer at an index, a member is loaded by `OP_LOADP_*` of the
// pointer and the integer index and stored by the value's `OP_STOREP_*` with the index as its
// offset: `g_s[i].b = "x"` is `MUL_I`, `ADD_I` of the member's word, `STOREP_S`
#[test]
fn a_member_through_a_pointer_at_an_index_is_loaded_and_stored_at_it() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\ntypedef struct { float a; string b; vector v; } s_t;\n\
         s_t *g_s;\nfloat r;\nvoid t1() { int i = 1; g_s[i].b = \"x\"; };\n\
         void t2() { int i = 1; r = g_s[i].a; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let pointer = global(p, "g_s");
    let ops = |name: &str| -> Vec<(u32, i32, i32, i32)> {
        body(p, name)
            .iter()
            .map(|s| (s.op, s.a, s.b, s.c))
            .collect()
    };
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let t1 = ops("t1");
    let store = t1.iter().find(|s| s.0 == number(Op::StorepS)).unwrap();
    let add = t1.iter().find(|s| s.0 == number(Op::AddI)).unwrap();
    assert_eq!(store.2, pointer);
    assert_eq!(store.3, add.3);
    let t2 = ops("t2");
    let load = t2.iter().find(|s| s.0 == number(Op::LoadpF)).unwrap();
    let mul = t2.iter().find(|s| s.0 == number(Op::MulI)).unwrap();
    assert_eq!((load.1, load.2, load.3), (pointer, mul.3, global(p, "r")));
}

// spec FTEF-32.19: on a target with `OP_CALL1H` a call passes its first parameter as its own
// operand, a field argument loaded by its own type's load into a temporary: `take(w.m_other)`
// is `LOAD_ENT w, m_other, temp`, `CALL1H take, temp`
#[test]
fn a_class_field_argument_is_the_calls_own_operand() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nentity() spawn = #14;\nvoid(entity e) take = #1;\n\
         class W { W m_other; virtual void(void) Draw; };\nvoid W::Draw(void) {};\n\
         void t(void) { W w = spawn(W); take(w.m_other); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let field = global(p, "W::__mm_other");
    let load = statements.iter().find(|s| s.b == field).unwrap();
    assert_eq!(load.op, u32::from(Opcode::LoadEnt.number()));
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "take"))
        .unwrap();
    assert_eq!(call.op, u32::try_from(Op::Call1h.number()).unwrap());
    assert_eq!(call.b, load.c);
    assert_ne!(load.c, 4, "not the parameter's slot");
}

// spec FTEF-32.19: the first two parameters are the call's operands and each later one is
// stored to its slot; a call with no parameter is `CALL0`
#[test]
fn a_calls_first_two_parameters_are_its_operands() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nfloat a; float b; float c;\nvoid(float x, float y, float z) three = #1;\n\
         void() none = #2;\nvoid t(void) { three(a, b, c); none(); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "three"))
        .unwrap();
    assert_eq!(call.op, number(Op::Call3h));
    assert_eq!((call.b, call.c), (global(p, "a"), global(p, "b")));
    // The third parameter's slot is the third of the parameters', three words each from 4.
    let stored = statements.iter().find(|s| s.a == global(p, "c")).unwrap();
    assert_eq!(stored.b, 10);
    let none = statements
        .iter()
        .find(|s| s.a == global(p, "none"))
        .unwrap();
    assert_eq!(none.op, u32::from(Opcode::Call0.number()));
}

// spec FTEF-32.20: a field argument a parameter of another type converts is loaded where it is
// read, and the temporary converted: `takei(self.fl)` is `LOAD_F self, fl, temp`,
// `CONV_FTOI temp, temp2`, `CALL1H takei, temp2`
#[test]
fn a_converted_field_argument_is_loaded_then_converted() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nvoid(int i) takei = #2;\n.float fl;\n\
         void t(void) { takei(self.fl); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let load = statements.first().unwrap();
    let conv = &statements[1];
    let call = &statements[2];
    assert_eq!(load.op, u32::from(Opcode::LoadF.number()));
    assert_eq!((conv.op, conv.a), (number(Op::ConvFtoi), load.c));
    assert_eq!(
        (call.op, call.a, call.b),
        (number(Op::Call1h), global(p, "takei"), conv.c)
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

// spec FTEF-31.24: an index that is no constant is made an integer and checked against the
// array's length by `OP_BOUNDCHECK` as it is read; with `boundchecks` off it is not
#[test]
fn a_variable_index_is_bound_checked() {
    use qc_progs::Op;
    let source = "string tab[3]; float n; string out;\nvoid t(void) { out = tab[n]; };\n";
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let checked = compile_fteqcc(&format!("#pragma target fte_5768\n{source}")).unwrap();
    let statements = body(&checked.progs, "t");
    let conv = statements.first().unwrap();
    let check = &statements[1];
    assert_eq!(
        (conv.op, conv.a),
        (number(Op::ConvFtoi), global(&checked.progs, "n"))
    );
    assert_eq!(
        (check.op, check.a, check.b),
        (number(Op::Boundcheck), conv.c, 3)
    );
    let unchecked = compile_fteqcc(&format!(
        "#pragma target fte_5768\n#pragma flag disable boundchecks\n{source}"
    ))
    .unwrap();
    assert!(
        body(&unchecked.progs, "t")
            .iter()
            .all(|s| s.op != number(Op::Boundcheck))
    );
}

// spec FTEF-32.21: a `static` local given an aggregate has it as its initial value, in the
// globals, and no statement stores it when the function runs
#[test]
fn a_static_locals_aggregate_is_its_initial_value() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nvoid t(void) { static string tab[] = {\"aa\", \"bb\"}; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let (first, second) = (string_word(p, "aa"), string_word(p, "bb"));
    assert!(
        p.globals
            .windows(2)
            .any(|pair| pair[0].bits() == first && pair[1].bits() == second),
        "the two strings side by side in the globals"
    );
    // Nothing but the function's end.
    assert!(body(p, "t").len() <= 1, "{:?}", body(p, "t").len());
}

// spec FTEF-30.18: a ternary of a float arm and an integer arm converts the integer last arm
// before its store, and makes an integer first arm's store `OP_STORE_IF`
#[test]
fn a_ternary_of_mixed_arms_converts_the_integer_arm() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nfloat x;\nvoid t1(void) { int r = 1; x = (r == -1) ? 2.5f : r; };\n\
         void t2(void) { int r = 1; x = (r == -1) ? r : 2.5f; };\n",
    )
    .unwrap();
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let has = |name: &str, op: Op| {
        body(&compiled.progs, name)
            .iter()
            .any(|s| s.op == number(op))
    };
    assert!(has("t1", Op::ConvItof));
    assert!(!has("t1", Op::StoreIf));
    assert!(has("t2", Op::StoreIf));
    assert!(!has("t2", Op::ConvItof));
    // A truth arm is `ev_boolean`, so FTEQCC neither converts nor rewrites the store; the body
    // is not followed.
    for arms in ["(a < b) : r", "r : (a < b)"] {
        let text = format!(
            "#pragma target fte_5768\nfloat x;\nfloat a;\nfloat b;\n\
             void t(void) {{ int r = 1; x = (r == -1) ? {arms}; }};\n"
        );
        assert!(compile_fteqcc(&text).is_err(), "{arms}");
    }
}

// spec FTEF-30.7: a vector of integer components stores each to its word of the temporary with
// `OP_STORE_IF`, then the vector
#[test]
fn a_vector_of_integer_components_stores_each_by_store_if() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nvector v;\nvoid t(void) { int a = 1; int b = 2; v = [a, b]; };\n",
    )
    .unwrap();
    let store_if = u32::try_from(Op::StoreIf.number()).unwrap();
    let stores: Vec<_> = body(&compiled.progs, "t")
        .into_iter()
        .filter(|s| s.op == store_if)
        .collect();
    assert_eq!(stores.len(), 2);
    assert_eq!(stores[1].b, stores[0].b + 1);
    assert_eq!(stores[0].a, global(&compiled.progs, "a"));
}

// spec FTEF-29.17: a field's compound assignment on a target with the in-place opcode is the
// field's address, then that opcode through it
#[test]
fn a_field_compound_assignment_updates_in_place() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\n.float health;\nvoid t(void) { self.health += 1; };\n",
    )
    .unwrap();
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&compiled.progs, "t");
    let address = &statements[0];
    let update = &statements[1];
    assert_eq!(
        (address.op, address.a, address.b),
        (
            number(Op::Address),
            global(&compiled.progs, "self"),
            global(&compiled.progs, "health")
        )
    );
    assert_eq!((update.op, update.b), (number(Op::AddstorepF), address.c));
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

// spec FTEF-9.18: `super::m()` calls the parent's function `CLASS::NAME`, not its field
#[test]
fn a_super_call_calls_the_parent_s_function() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nentity() spawn = #14;\n\
         class P { float m_x; virtual void(void) R; };\nvoid P::R(void) { m_x = 1; };\n\
         class W : P { virtual void(void) R; };\nvoid W::R(void) { super::R(); };\n",
    )
    .unwrap();
    let call = body(&compiled.progs, "W::R")[0];
    assert_eq!(call.a, global(&compiled.progs, "P::R"));
}

// spec FTEF-31.48: `&g` of a global is `OP_GLOBALADDRESS` of it
#[test]
fn the_address_of_a_global_is_its_globaladdress() {
    use qc_progs::Op;
    let compiled =
        compile_fteqcc("#pragma target fte_5768\nfloat g;\nfloat *p;\nvoid t(void) { p = &g; };\n")
            .unwrap();
    let address = body(&compiled.progs, "t")[0];
    assert_eq!(
        (address.op, address.a),
        (
            u32::try_from(Op::Globaladdress.number()).unwrap(),
            global(&compiled.progs, "g")
        )
    );
}

const ADDRESSED: &str = "#pragma target fte_5768\n\
    typedef struct { float a; vector v; int n; } pair_t;\n\
    typedef struct { float a; vector v; int n; float m[3]; vector vm[2]; } wide_t;\n\
    entity self;\n.float health;\n\
    float g;\nfloat arr[4];\nvector varr[3];\npair_t gp;\npair_t sarr[3];\n\
    typedef struct { __int8 c; __int8 d; float f; } nar_t;\n\
    typedef struct { int a : 4; int b : 6; } bits_t;\nbits_t gs;\n\
    wide_t wp;\nwide_t warr[3];\nint iarr[4];\n__int8 barr[8];\n__int16 harr[8];\n\
    nar_t ns;\nnar_t nsarr[2];\n__int8 gb;\n__double darr[4];\n__double dd;\n\
    const vector cv = '1 2 3';\n\
    float *p;\nvector *vp;\nint *ip;\n__int8 *bp;\n__int16 *hp;\n\
    float i;\nint k;\nfloat r;\nint ri;\n";

/// `ADDRESSED` with `statement` as the body of `t`, compiled, and `t`'s statements.
fn addressed(statement: &str) -> (ProgsFile, Vec<Statement>) {
    let source = format!("{ADDRESSED}void t(void) {{ {statement} }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    (progs, statements)
}

/// The definition and the index of the one `OP_GLOBALADDRESS` of `statement` in `ADDRESSED`:
/// the definition's name, and the index's value, or `None` when the statement has none.
fn address(statement: &str) -> (&'static str, Option<u32>) {
    use qc_progs::Op;
    let (progs, statements) = addressed(statement);
    let number = u32::try_from(Op::Globaladdress.number()).unwrap();
    let [address] = statements
        .iter()
        .filter(|s| s.op == number)
        .collect::<Vec<_>>()[..]
    else {
        panic!("one address in {statements:?}");
    };
    let index = (address.b != 0).then(|| words(&progs, address.b, 1)[0]);
    let base = ["g", "arr", "varr", "gp", "sarr", "wp", "warr"]
        .into_iter()
        .find(|name| global(&progs, name) == address.a)
        .unwrap();
    (base, index)
}

fn numbers<const N: usize>(ops: [qc_progs::Op; N]) -> [u32; N] {
    ops.map(|op| u32::try_from(op.number()).unwrap())
}

// spec FTEF-31.48: the address of an element or a member is `OP_GLOBALADDRESS` of the
// definition and its index in words, a constant one an integer immediate; a global alone has
// no index
#[test]
fn an_address_carries_its_constant_index_in_words() {
    assert_eq!(address("p = &g;"), ("g", None));
    assert_eq!(address("p = &arr[2];"), ("arr", Some(2)));
    assert_eq!(address("p = &arr[0];"), ("arr", Some(0)));
    assert_eq!(address("vp = &varr[1];"), ("varr", Some(3)));
    assert_eq!(address("p = &varr[1].y;"), ("varr", Some(4)));
    assert_eq!(address("vp = &gp.v;"), ("gp", Some(1)));
    assert_eq!(address("ip = &gp.n;"), ("gp", Some(4)));
    assert_eq!(address("ip = &sarr[1].n;"), ("sarr", Some(9)));
    // An index before the array's start is the statement's as it is written.
    assert_eq!(address("p = &arr[-1];"), ("arr", Some(u32::MAX)));
}

// spec FTEF-31.48: an index that is no constant is the statement's, of the definition whole,
// a constant part before it added to it by `OP_ADD_I`
// spec FTEF-31.47: a vector at a word past its definition's first keeps the word as its index
#[test]
fn an_address_at_an_index_that_is_no_constant_carries_the_index() {
    use qc_progs::Op;
    let (progs, statements) = addressed("p = &arr[k];");
    assert_eq!(
        opcodes(&statements)[..2],
        numbers([Op::Boundcheck, Op::Globaladdress])
    );
    assert_eq!(
        (statements[1].a, statements[1].b),
        (global(&progs, "arr"), global(&progs, "k"))
    );
    let (progs, statements) = addressed("p = &varr[0][k];");
    assert_eq!(
        opcodes(&statements)[..2],
        numbers([Op::Boundcheck, Op::Globaladdress])
    );
    assert_eq!(
        (statements[1].a, statements[1].b),
        (global(&progs, "varr"), global(&progs, "k"))
    );
    for (statement, base, word) in [("p = &varr[1][k];", "varr", 3), ("p = &gp.v[k];", "gp", 1)] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..3],
            numbers([Op::Boundcheck, Op::AddI, Op::Globaladdress]),
            "{statement}"
        );
        assert_eq!(
            (statements[1].a, statements[1].b),
            (immediate_int(&progs, word), global(&progs, "k")),
            "{statement}"
        );
        assert_eq!(
            (statements[2].a, statements[2].b),
            (global(&progs, base), statements[1].c),
            "{statement}"
        );
    }
}

/// DarkPlaces' target, with an array of each type and a value of each to store.
const DARKPLACES: &str = "#pragma target dp\n\
    typedef struct { float a; float b; } two_t;\n\
    typedef struct { float a; float b; float c; float d; float e; } five_t;\n\
    typedef struct { float a; vector v; int n; } pair_t;\n\
    typedef struct { int b8 : 8; float g; } bits_t;\n\
    enum class E : float { EA, EB };\n\
    float pad; float farr[4] = { 7, 8, 9, 10 }; float garr[4]; vector varr[4]; pair_t gp;\n\
    pair_t parr[3];\n\
    two_t sarr[3]; two_t st; five_t farr5[3]; five_t s5; bits_t bfarr[3];\n\
    string sa[4]; entity ea[4]; .float fa[4]; int ia[4]; __uint ua[4]; float *pa[4];\n\
    var void() fna[4]; E earr[4]; __variant vra[2]; __int8 barr[4];\n\
    float f; int k; int i; vector v; string s; entity e; .float fl; int n; __uint u;\n\
    float *p; var void() fn; E en; __variant vr;\n";

/// `DARKPLACES` with `statement` as the body of `t`, compiled, and `t`'s statements.
fn darkplaces(statement: &str) -> (ProgsFile, Vec<Statement>) {
    let source = format!("{DARKPLACES}void t(void) {{ {statement} }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    (progs, statements)
}

/// The global an integer immediate at `ofs` numbers.
fn number(progs: &ProgsFile, ofs: i32) -> i32 {
    i32::try_from(words(progs, ofs, 1)[0]).unwrap()
}

// spec FTEF-31.44: an element at an index that is no constant is reached by the number of the
// array's first global, an integer immediate shared by each access, and `OP_ADD_I` of it and
// the index; the number is the global's, not its first word's value
// spec FTEF-31.45: a store of a float is `OP_GSTOREP_F` of the value and that global
#[test]
fn a_darkplaces_element_is_reached_by_its_global_number() {
    use qc_progs::Op;
    let (progs, statements) = darkplaces("farr[k] = f; farr[i] = f; garr[k] = f;");
    let store = numbers([Op::Boundcheck, Op::AddI, Op::GstorepF]);
    assert_eq!(opcodes(&statements)[..9], [store, store, store].concat());
    for (at, array, index) in [(1, "farr", "k"), (4, "farr", "i"), (7, "garr", "k")] {
        let add = &statements[at];
        assert_eq!(
            number(&progs, add.a),
            global(&progs, array),
            "{array}[{index}]"
        );
        assert_eq!(add.b, global(&progs, index));
        let gstorep = &statements[at + 1];
        assert_eq!((gstorep.a, gstorep.b), (global(&progs, "f"), add.c));
    }
    assert_eq!(statements[1].a, statements[4].a);
    assert_ne!(statements[1].a, statements[7].a);
}

// spec FTEF-31.45: each word type is stored by its own `OP_GSTOREP_*`, a vector's index scaled
// by its words, an integer, a `uint` or
// a pointer by `_I`, and no `ArraySet` is called
#[test]
fn a_darkplaces_store_takes_the_type_s_opcode() {
    use qc_progs::Op;
    for (statement, op) in [
        ("sa[k] = s;", Op::GstorepS),
        ("ea[k] = e;", Op::GstorepEnt),
        ("fa[k] = fl;", Op::GstorepFld),
        ("fna[k] = fn;", Op::GstorepFnc),
        ("ia[k] = n;", Op::GstorepI),
        ("ua[k] = u;", Op::GstorepI),
        ("pa[k] = p;", Op::GstorepI),
    ] {
        let (_, statements) = darkplaces(statement);
        assert_eq!(
            opcodes(&statements)[..3],
            numbers([Op::Boundcheck, Op::AddI, op]),
            "{statement}"
        );
    }
    let (_, statements) = darkplaces("varr[k] = v;");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::Boundcheck, Op::MulI, Op::AddI, Op::GstorepV])
    );
}

// spec FTEF-31.45: a struct is stored three words at a time by `OP_GSTOREP_V` and a word at a
// time by `OP_GSTOREP_F`, each piece's global the element's plus the piece's word
#[test]
fn a_darkplaces_struct_is_stored_by_its_words() {
    use qc_progs::Op;
    let (progs, statements) = darkplaces("sarr[k] = st;");
    assert_eq!(
        opcodes(&statements)[..6],
        numbers([
            Op::Boundcheck,
            Op::MulI,
            Op::AddI,
            Op::GstorepF,
            Op::AddI,
            Op::GstorepF
        ])
    );
    assert_eq!(statements[3].b, statements[2].c);
    assert_eq!(
        (statements[4].a, statements[4].b),
        (statements[2].c, immediate_int(&progs, 1))
    );
    assert_eq!(
        (statements[5].a, statements[5].b),
        (global(&progs, "st") + 1, statements[4].c)
    );
    // No piece past the struct's words.
    assert_eq!(statements[6].op, ops(&[Done])[0]);
    let (progs, statements) = darkplaces("farr5[k] = s5;");
    assert_eq!(
        opcodes(&statements)[..8],
        numbers([
            Op::Boundcheck,
            Op::MulI,
            Op::AddI,
            Op::GstorepV,
            Op::AddI,
            Op::GstorepF,
            Op::AddI,
            Op::GstorepF,
        ])
    );
    assert_eq!(statements[4].b, immediate_int(&progs, 3));
    assert_eq!(statements[6].b, immediate_int(&progs, 4));
    assert_eq!(statements[6].a, statements[2].c);
    assert_eq!(statements[8].op, ops(&[Done])[0]);
}

// spec FTEF-31.45: a compound assignment reads the element and takes its global again to store
#[test]
fn a_darkplaces_compound_assignment_reads_and_stores() {
    use qc_progs::Op;
    let (_, statements) = darkplaces("farr[k] += f;");
    let ops = opcodes(&statements);
    for op in [Op::GloadF, Op::GstorepF] {
        assert!(ops.contains(&numbers([op])[0]), "{op:?} in {statements:?}");
    }
    let calls = numbers([Op::Call0, Op::Call1, Op::Call2]);
    assert!(!ops.iter().any(|op| calls.contains(op)), "{statements:?}");
}

// spec FTEF-31.46: each word type is read by its own `OP_GLOAD_*` of the element's global into
// the value it makes, a vector's index scaled by its words, an integer or a pointer by `_I`
#[test]
fn a_darkplaces_read_takes_the_type_s_opcode() {
    use qc_progs::Op;
    for (statement, op) in [
        ("f = farr[k];", Op::GloadF),
        ("s = sa[k];", Op::GloadS),
        ("e = ea[k];", Op::GloadEnt),
        ("fl = fa[k];", Op::GloadFld),
        ("fn = fna[k];", Op::GloadFnc),
        ("n = ia[k];", Op::GloadI),
        ("p = pa[k];", Op::GloadI),
    ] {
        let (_, statements) = darkplaces(statement);
        assert_eq!(
            opcodes(&statements)[..3],
            numbers([Op::Boundcheck, Op::AddI, op]),
            "{statement}"
        );
        assert_eq!(statements[2].a, statements[1].c, "{statement}");
    }
    let (progs, statements) = darkplaces("f = farr[k];");
    assert_eq!(statements[2].c, global(&progs, "f"));
    let (_, statements) = darkplaces("v = varr[k];");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::Boundcheck, Op::MulI, Op::AddI, Op::GloadV])
    );
}

// spec FTEF-31.46: a struct or a variant is read into a block, `OP_GLOAD_V` for three words and
// `OP_GLOAD_I` for each left, the global moved on after each read, the last included
#[test]
fn a_darkplaces_struct_is_read_by_its_words() {
    use qc_progs::Op;
    let (progs, statements) = darkplaces("st = sarr[k];");
    assert_eq!(
        opcodes(&statements)[..9],
        numbers([
            Op::Boundcheck,
            Op::MulI,
            Op::AddI,
            Op::GloadI,
            Op::AddI,
            Op::GloadI,
            Op::AddI,
            Op::StoreF,
            Op::StoreF,
        ])
    );
    assert_eq!(statements[3].a, statements[2].c);
    assert_eq!(
        (statements[4].a, statements[4].b),
        (statements[2].c, immediate_int(&progs, 1))
    );
    assert_eq!(statements[5].a, statements[4].c);
    assert_eq!(statements[5].c, statements[3].c + 1);
    assert_eq!(
        (statements[7].a, statements[7].b),
        (statements[3].c, global(&progs, "st"))
    );
    let (progs, statements) = darkplaces("vr = vra[k];");
    assert_eq!(
        opcodes(&statements)[..6],
        numbers([
            Op::Boundcheck,
            Op::MulI,
            Op::AddI,
            Op::GloadV,
            Op::AddI,
            Op::StoreV
        ])
    );
    assert_eq!(statements[4].b, immediate_int(&progs, 3));
}

// spec FTEF-31.46: a vector read by `OP_GLOAD_V` holds three words of its own, so a second read
// leaves the first whole
#[test]
fn a_darkplaces_vector_read_keeps_its_three_words() {
    use qc_progs::Op;
    let (_, statements) = darkplaces("v = varr[k] + varr[i];");
    let gload = numbers([Op::GloadV])[0];
    let reads: Vec<&Statement> = statements.iter().filter(|s| s.op == gload).collect();
    let [first, second] = reads[..] else {
        panic!("two reads in {statements:?}");
    };
    let held = first.c..first.c + 3;
    assert!(!held.contains(&second.c) && !held.contains(&(second.c + 2)));
    for made in statements.iter().skip_while(|s| s.op != gload).skip(1) {
        if made.op != numbers([Op::AddV])[0] {
            assert!(!held.contains(&made.c), "{made:?} overwrites {held:?}");
        }
    }
    let add = statements
        .iter()
        .find(|s| s.op == numbers([Op::AddV])[0])
        .unwrap();
    assert_eq!((add.a, add.b), (first.c, second.c));
}

// spec FTEF-31.47: on DarkPlaces' target a vector at a word past its definition's first, at an
// index that is no constant, is the definition's global number plus the word and the index
#[test]
fn a_darkplaces_component_at_an_index_joins_the_word() {
    use qc_progs::Op;
    for (statement, array, word) in [("f = varr[1][k];", "varr", 3), ("f = gp.v[k];", "gp", 1)] {
        let (progs, statements) = darkplaces(statement);
        assert_eq!(
            opcodes(&statements)[..4],
            numbers([Op::Boundcheck, Op::AddI, Op::AddI, Op::GloadF]),
            "{statement}"
        );
        assert_eq!(
            (statements[1].a, statements[1].b),
            (immediate_int(&progs, word), global(&progs, "k")),
            "{statement}"
        );
        assert_eq!(number(&progs, statements[2].a), global(&progs, array));
        assert_eq!(statements[2].b, statements[1].c);
        assert_eq!(statements[3].c, global(&progs, "f"));
    }
    // An element at a constant index is the definition whole at its words, the member's added.
    let (progs, statements) = darkplaces("f = parr[1].v[k];");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::Boundcheck, Op::AddI, Op::AddI, Op::GloadF])
    );
    assert_eq!(
        (statements[1].a, statements[1].b),
        (immediate_int(&progs, 6), global(&progs, "k"))
    );
    assert_eq!(number(&progs, statements[2].a), global(&progs, "parr"));
}

// spec FTEF-31.47: a vector member of an element at a constant index, at an index that is no
// constant, is the definition whole at the element's and the member's words plus the index
#[test]
fn a_member_vector_of_a_constant_element_indexes_the_whole_definition() {
    use qc_progs::Op;
    for (statement, word) in [("r = sarr[1].v[k];", 6), ("r = sarr[0].v[k];", 1)] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..3],
            numbers([Op::Boundcheck, Op::AddI, Op::LoadaF]),
            "{statement}"
        );
        assert_eq!(
            (statements[1].a, statements[1].b),
            (immediate_int(&progs, word), global(&progs, "k")),
            "{statement}"
        );
        assert_eq!(
            (statements[2].a, statements[2].b),
            (global(&progs, "sarr"), statements[1].c),
            "{statement}"
        );
    }
}

// spec FTEF-31.46: the value read is a variable's, so an operator the target lacks is emulated
// on it as on any value
#[test]
fn a_darkplaces_element_read_is_a_variable() {
    use qc_progs::Op;
    let (_, statements) = darkplaces("f = farr[k] % 2;");
    assert_eq!(
        opcodes(&statements)[..7],
        numbers([
            Op::Boundcheck,
            Op::AddI,
            Op::GloadF,
            Op::DivF,
            Op::BitorF,
            Op::MulF,
            Op::SubF,
        ])
    );
    assert_eq!(statements[3].a, statements[2].c);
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

// spec FTEF-6.19: a member of an element at an index is added by `OP_ADD_F` of the index made a
// float on a target with no `OP_ADD_I`, whatever the index's type
#[test]
fn a_member_of_an_element_adds_by_the_target_s_opcode() {
    let errors = super::errors_fteqcc(
        "#pragma target id\ntypedef struct { float a; float b; } two_t;\n\
         two_t sarr[3]; int k; float f;\nvoid t(void) { f = sarr[k].b; };\n",
    );
    assert_eq!(
        errors,
        [
            "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte",
            "itof emulation: denormals are unsafe temp_0",
        ]
    );
}

// spec FTEF-31.47: a component at an index joined to its vector's word is a store to the array,
// no constant, on either target that indexes words: no warning, as FTEQCC gives none
#[test]
fn a_joined_component_store_is_no_store_to_a_constant() {
    for target in ["dp", "fte"] {
        for statement in ["varr[1][k] = f;", "gp.v[k] = f;", "parr[1].v[k] = f;"] {
            let source = format!(
                "{}void t(void) {{ {statement} }};\n",
                DARKPLACES.replacen("target dp", &format!("target {target}"), 1)
            );
            let warnings = compile_fteqcc(&source).unwrap().warnings;
            assert!(warnings.is_empty(), "{target} {statement}: {warnings:?}");
        }
    }
}

/// The messages of `DARKPLACES` with `statement` as the body of `t`, which must not compile.
fn darkplaces_errors(statement: &str) -> Vec<String> {
    super::errors_fteqcc(&format!("{DARKPLACES}void t(void) {{ {statement} }};\n"))
}

// spec FTEF-31.45: an enum, a variant, a narrow integer or a bitfield has no `OP_GSTOREP_*`
// spec QCD-4.84: E0380 "QCC_StoreToPointer doesn't know how to store to that type"
// spec FTEF-31.46: a `uint`, an enum or a bitfield has no `OP_GLOAD_*`
// spec QCD-4.85: E0381 "Unable to load type TYPE with GLOAD... oops."
#[test]
fn a_darkplaces_type_with_no_opcode_is_refused() {
    let store = "QCC_StoreToPointer doesn't know how to store to that type";
    for statement in [
        "earr[k] = en;",
        "vra[k] = vr;",
        "barr[k] = 1;",
        "bfarr[k].b8 = 1;",
    ] {
        assert_eq!(darkplaces_errors(statement), [store], "{statement}");
    }
    for (statement, name) in [
        ("en = earr[k];", "enum"),
        ("u = ua[k];", "uint"),
        ("f = bfarr[k].b8;", "bitfield"),
    ] {
        assert_eq!(
            darkplaces_errors(statement),
            [format!("Unable to load type {name} with GLOAD... oops.")],
            "{statement}"
        );
    }
}

/// Whether `ADDRESSED` with `statement` as the body of `t` is refused.
fn refused(statement: &str) -> bool {
    compile_fteqcc(&format!("{ADDRESSED}void t(void) {{ {statement} }};\n")).is_err()
}

// spec FTEF-31.48: a constant vector's component is addressed in the vector
// spec FTEF-6.47: a narrow member's address is the definition's and its bytes
// spec FTEF-31.40: a narrow element at an index that is no constant is stored through the address
// spec FTEF-31.42: a 64-bit element is stored through the address by `OP_STOREP_I64`
// spec FTEF-6.48: a narrow member of an element at a constant index is packed at its own bit
#[test]
fn the_forms_once_refused_are_written_as_fteqcc_writes_them() {
    use qc_progs::Op;
    let cases: [(&str, &[Op]); 6] = [
        ("p = &cv[1];", &[Op::Globaladdress]),
        ("bp = &ns.d;", &[Op::Globaladdress, Op::AddI]),
        ("bp = &nsarr[1].d;", &[Op::Globaladdress, Op::AddI]),
        (
            "barr[k] = 3;",
            &[Op::Boundcheck, Op::Globaladdress, Op::StorepI8],
        ),
        (
            "darr[k] = dd;",
            &[Op::Boundcheck, Op::MulI, Op::Globaladdress, Op::StorepI64],
        ),
        (
            "nsarr[1].c = ri;",
            &[Op::BitandI, Op::BitandI, Op::LshiftI, Op::BitorI],
        ),
    ];
    for (statement, expected) in cases {
        let (_, statements) = addressed(statement);
        let mut want: Vec<u32> = expected
            .iter()
            .map(|op| u32::try_from(op.number()).unwrap())
            .collect();
        want.push(u32::try_from(Op::Done.number()).unwrap());
        assert_eq!(opcodes(&statements), want, "{statement}");
    }
    // `GLOBALADDRESS cv, 1`.
    let (progs, statements) = addressed("p = &cv[1];");
    assert_eq!(statements[0].a, global(&progs, "cv"));
    assert_eq!(words(&progs, statements[0].b, 1), [1]);
    // The struct's bytes to the member: a word of 4 bytes and 1 for `d`, or for
    // `nsarr[1].d` two words more.
    // `ns` starts a word before its member `f`, the word `c` and `d` are packed in.
    let (progs, statements) = addressed("bp = &ns.d;");
    assert_eq!(statements[0].a, global(&progs, "ns.f") - 1);
    assert_eq!(words(&progs, statements[1].b, 1), [1]);
    let (progs, statements) = addressed("bp = &nsarr[1].d;");
    assert_eq!(statements[0].a, global(&progs, "nsarr"));
    assert_eq!(words(&progs, statements[1].b, 1), [9]);
    // `c`, the first byte of `nsarr[1]`'s first word, masked in at bit 0.
    let (progs, statements) = addressed("nsarr[1].c = ri;");
    assert_eq!(statements[0].a, global(&progs, "nsarr") + 2);
    assert_eq!(words(&progs, statements[0].b, 1), [!0xff_u32]);
    assert_eq!(statements[3].c, global(&progs, "nsarr") + 2);
    assert!(!refused("bp = &gb;"));
}

// spec FTEF-2.12: an element at a constant index of an array of 8- or 16-bit integers is the
// word of the array it is packed in, at its bit: read from that word, and stored by packing
// the value into it
// spec FTEF-6.48: a step of a packed element is packed into its word
#[test]
fn a_narrow_element_at_a_constant_index_is_in_its_own_word() {
    use qc_progs::Op;
    for (statement, array, word) in [
        ("ri = harr[2];", "harr", 1),
        ("ri = harr[1];", "harr", 0),
        ("ri = barr[5];", "barr", 1),
        ("ri = barr[3];", "barr", 0),
    ] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..2],
            numbers([Op::LshiftI, Op::RshiftI]),
            "{statement}"
        );
        assert_eq!(statements[0].a, global(&progs, array) + word, "{statement}");
        assert_eq!(statements[1].c, global(&progs, "ri"), "{statement}");
    }
    for (statement, array, word, mask, shift) in [
        ("harr[2] = ri;", "harr", 1, 0xffff_u32, 0_u32),
        ("barr[5] = ri;", "barr", 1, 0xff, 8),
    ] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..5],
            numbers([Op::BitandI, Op::BitandI, Op::LshiftI, Op::BitorI, Op::Done]),
            "{statement}"
        );
        let packed = global(&progs, array) + word;
        assert_eq!(statements[0].a, packed, "{statement}");
        assert_eq!(
            words(&progs, statements[0].b, 1),
            [!(mask << shift)],
            "{statement}"
        );
        assert_eq!(statements[1].a, global(&progs, "ri"), "{statement}");
        assert_eq!(words(&progs, statements[1].b, 1), [mask], "{statement}");
        assert_eq!(words(&progs, statements[2].b, 1), [shift], "{statement}");
        assert_eq!(statements[3].c, packed, "{statement}");
    }
    // FTEF-6.48: a step of one is read, stepped and packed into the same word.
    let (progs, statements) = addressed("barr[2]++;");
    assert_eq!(
        opcodes(&statements),
        numbers([
            Op::LshiftI,
            Op::RshiftI,
            Op::AddI,
            Op::BitandI,
            Op::BitandI,
            Op::LshiftI,
            Op::BitorI,
            Op::Done
        ])
    );
    assert_eq!(statements[0].a, global(&progs, "barr"));
    assert_eq!(statements[6].c, global(&progs, "barr"));
}

// spec FTEF-6.15: a store to a bitfield reads its word, clears the field's bits, masks and
// shifts the value and joins the two into the word, the only statement that writes it
#[test]
fn a_bitfield_store_packs_the_value_into_its_word() {
    use qc_progs::Op;
    let (progs, statements) = addressed("gs.b = ri;");
    assert_eq!(
        opcodes(&statements)[..5],
        numbers([Op::BitandI, Op::BitandI, Op::LshiftI, Op::BitorI, Op::Done])
    );
    // The struct's one word, which both bitfields are in.
    let word = statements[0].a;
    assert!(word > 0);
    assert_eq!(words(&progs, statements[0].b, 1), [!(0x3f_u32 << 4)]);
    assert_eq!(words(&progs, statements[1].b, 1), [0x3f]);
    assert_eq!(words(&progs, statements[2].b, 1), [4]);
    assert_eq!(statements[3].c, word);
    // A value of 0 folds the join away: the statement that clears the field writes the word.
    let (progs, statements) = addressed("gs.b = 0;");
    assert_eq!(opcodes(&statements)[..2], numbers([Op::BitandI, Op::Done]));
    assert_eq!(statements[0].c, statements[0].a);
    assert_eq!(words(&progs, statements[0].b, 1), [!(0x3f_u32 << 4)]);
    // The value of the store is the bitfield, read from its word after the word is written.
    let (progs, statements) = addressed("ri = (gs.b = k);");
    assert_eq!(
        opcodes(&statements)[..6],
        numbers([
            Op::BitandI,
            Op::BitandI,
            Op::LshiftI,
            Op::BitorI,
            Op::LshiftI,
            Op::RshiftI
        ])
    );
    assert_eq!(statements[3].c, statements[0].a);
    assert_eq!(statements[4].a, statements[0].a);
    assert_eq!(statements[5].c, global(&progs, "ri"));
}

// spec FTEF-31.47: a vector in parentheses is read before its component is taken, and on a
// target that reads elements by the array's functions a component by index is refused
#[test]
fn a_component_of_a_parenthesised_or_function_read_element() {
    use qc_progs::Op;
    for statement in ["r = (varr[i]).y;", "r = (varr[i])[1];"] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..5],
            numbers([
                Op::ConvFtoi,
                Op::Boundcheck,
                Op::MulI,
                Op::LoadaV,
                Op::StoreF
            ]),
            "{statement}"
        );
        assert_eq!(
            (statements[4].a, statements[4].b),
            (statements[3].c + 1, global(&progs, "r")),
            "{statement}"
        );
    }
    let standard = "vector varr[3];\nfloat i;\nfloat r;\n";
    for statement in ["r = varr[i][1];", "varr[i][1] = r;"] {
        let source = format!("{standard}void t(void) {{ {statement} }};\n");
        assert!(compile_fteqcc(&source).is_err(), "{statement}");
    }
}

// spec FTEF-31.47: a component of an element of an array of vectors at an index that is no
// constant is the float at the index plus the component's: read by `OP_LOADA_F`, stored
// through the array's address and addressed at that index, with no load of the vector
#[test]
fn a_component_of_an_indexed_vector_is_the_float_at_its_index() {
    use qc_progs::Op;
    let index = [Op::ConvFtoi, Op::Boundcheck, Op::MulI, Op::AddI];
    for read in ["r = varr[i].y;", "r = varr[i][1];"] {
        let (progs, statements) = addressed(read);
        assert_eq!(opcodes(&statements)[..4], numbers(index), "{read}");
        assert_eq!(statements[4].op, numbers([Op::LoadaF])[0], "{read}");
        assert_eq!(
            (statements[4].a, statements[4].b, statements[4].c),
            (global(&progs, "varr"), statements[3].c, global(&progs, "r")),
            "{read}"
        );
        assert_eq!(words(&progs, statements[3].b, 1), [1], "{read}");
    }
    for store in ["varr[i].y = r;", "varr[i][1] = r;"] {
        let (progs, statements) = addressed(store);
        assert_eq!(opcodes(&statements)[..4], numbers(index), "{store}");
        assert_eq!(
            opcodes(&statements)[4..6],
            numbers([Op::Globaladdress, Op::StorepF]),
            "{store}"
        );
        assert_eq!(
            (statements[4].a, statements[4].b),
            (global(&progs, "varr"), 0),
            "{store}"
        );
        assert_eq!(
            (statements[5].a, statements[5].b, statements[5].c),
            (global(&progs, "r"), statements[4].c, statements[3].c),
            "{store}"
        );
    }
    let (progs, statements) = addressed("p = &varr[i].y;");
    assert_eq!(opcodes(&statements)[..4], numbers(index));
    assert_eq!(statements[4].op, numbers([Op::Globaladdress])[0]);
    assert_eq!(
        (statements[4].a, statements[4].b),
        (global(&progs, "varr"), statements[3].c)
    );
    let (_, statements) = addressed("r = varr[i].x;");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::ConvFtoi, Op::Boundcheck, Op::MulI, Op::LoadaF])
    );
    // Of an element at a constant index the component's index is added to the element's
    // words, `ADD_I 3, k`, and the store is through the array's address.
    let (progs, statements) = addressed("varr[1][k] = r;");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::Boundcheck, Op::AddI, Op::Globaladdress, Op::StorepF])
    );
    assert_eq!(
        (statements[1].a, statements[1].b),
        (immediate_int(&progs, 3), global(&progs, "k"))
    );
    assert_eq!(statements[2].a, global(&progs, "varr"));
    assert_eq!(statements[3].c, statements[1].c);
}

// spec FTEF-31.40: the address of an element of 8 or 16 bits is the array's address and
// `OP_ADD_I` of the index in bytes
#[test]
fn a_narrow_elements_address_is_counted_in_bytes() {
    use qc_progs::Op;
    for (statement, array, bytes) in [("bp = &barr[2];", "barr", 2), ("hp = &harr[2];", "harr", 4)]
    {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..2],
            numbers([Op::Globaladdress, Op::AddI]),
            "{statement}"
        );
        assert_eq!(
            (statements[0].a, statements[0].b),
            (global(&progs, array), 0),
            "{statement}"
        );
        assert_eq!(statements[1].a, statements[0].c, "{statement}");
        assert_eq!(words(&progs, statements[1].b, 1), [bytes], "{statement}");
    }
    let (progs, statements) = addressed("hp = &harr[k];");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::Boundcheck, Op::Globaladdress, Op::MulI, Op::AddI])
    );
    assert_eq!(statements[2].a, global(&progs, "k"));
    assert_eq!(words(&progs, statements[2].b, 1), [2]);
    assert_eq!(
        (statements[3].a, statements[3].b),
        (statements[1].c, statements[2].c)
    );
    let (_, statements) = addressed("bp = &barr[k];");
    assert_eq!(
        opcodes(&statements)[..3],
        numbers([Op::Boundcheck, Op::Globaladdress, Op::AddI])
    );
}

// spec FTEF-31.42: a postfix's value is the element's old one, a temporary; a prefix of an
// element at an index that is no constant, of a pointer's or of a field gives the value stored;
// an integer element is stored by `OP_STOREP_I`
#[test]
fn an_increment_of_an_element_gives_the_elements_value() {
    use qc_progs::Op;
    let r = |progs: &ProgsFile| global(progs, "r");
    let (progs, statements) = addressed("r = arr[2]++;");
    assert_eq!(
        opcodes(&statements)[..3],
        numbers([Op::StoreF, Op::AddF, Op::StoreF])
    );
    let element = global(&progs, "arr") + 2;
    assert_eq!(statements[0].a, element);
    assert_eq!(
        (statements[1].a, statements[1].c),
        (statements[0].b, element)
    );
    assert_eq!(
        (statements[2].a, statements[2].b),
        (statements[0].b, r(&progs))
    );
    let step = [
        Op::ConvFtoi,
        Op::Boundcheck,
        Op::LoadaF,
        Op::AddF,
        Op::Globaladdress,
        Op::StorepF,
        Op::StoreF,
    ];
    let (progs, statements) = addressed("r = arr[i]++;");
    assert_eq!(opcodes(&statements)[..7], numbers(step));
    assert_eq!(statements[5].a, statements[3].c);
    assert_eq!(
        (statements[6].a, statements[6].b),
        (statements[2].c, r(&progs))
    );
    let (progs, statements) = addressed("r = ++arr[i];");
    assert_eq!(opcodes(&statements)[..7], numbers(step));
    assert_eq!(
        (statements[6].a, statements[6].b),
        (statements[3].c, r(&progs))
    );
    let (progs, statements) = addressed("r = ++self.health;");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::LoadF, Op::AddF, Op::StorefF, Op::StoreF])
    );
    assert_eq!(
        (statements[3].a, statements[3].b),
        (statements[1].c, r(&progs))
    );
    let (progs, statements) = addressed("r = ++*p;");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::LoadpF, Op::AddF, Op::StorepF, Op::StoreF])
    );
    assert_eq!(
        (statements[3].a, statements[3].b),
        (statements[1].c, r(&progs))
    );
    let (progs, statements) = addressed("iarr[k] = ri;");
    assert_eq!(
        opcodes(&statements)[..3],
        numbers([Op::Boundcheck, Op::Globaladdress, Op::StorepI])
    );
    assert_eq!(statements[2].a, global(&progs, "ri"));
}

// spec FTEF-31.32: a member array of a struct that is a definition is indexed in words from
// the definition's start, the member's word and an enclosing element's before the index
#[test]
fn a_member_array_is_indexed_from_its_definition() {
    use qc_progs::Op;
    let (progs, statements) = addressed("r = wp.m[2];");
    assert_eq!(statements[0].op, numbers([Op::StoreF])[0]);
    assert_eq!(
        (statements[0].a, statements[0].b),
        (global(&progs, "wp") + 7, global(&progs, "r"))
    );
    let (progs, statements) = addressed("r = warr[1].vm[1].y;");
    assert_eq!(statements[0].a, global(&progs, "warr") + 14 + 8 + 3 + 1);
    let (progs, statements) = addressed("r = wp.m[i];");
    assert_eq!(
        opcodes(&statements)[..4],
        numbers([Op::ConvFtoi, Op::Boundcheck, Op::AddI, Op::LoadaF])
    );
    assert_eq!(words(&progs, statements[2].a, 1), [5]);
    assert_eq!(
        (statements[3].a, statements[3].b),
        (global(&progs, "wp"), statements[2].c)
    );
    let (progs, statements) = addressed("wp.vm[i].y = r;");
    assert_eq!(
        opcodes(&statements)[..7],
        numbers([
            Op::ConvFtoi,
            Op::Boundcheck,
            Op::MulI,
            Op::AddI,
            Op::AddI,
            Op::Globaladdress,
            Op::StorepF
        ])
    );
    assert_eq!(words(&progs, statements[3].a, 1), [8]);
    assert_eq!(words(&progs, statements[4].b, 1), [1]);
    assert_eq!(
        (statements[5].a, statements[5].b),
        (global(&progs, "wp"), 0)
    );
    assert_eq!(statements[6].c, statements[4].c);
    let (progs, statements) = addressed("r = warr[k].m[2];");
    assert_eq!(
        opcodes(&statements)[..5],
        numbers([Op::Boundcheck, Op::MulI, Op::AddI, Op::AddI, Op::LoadaF])
    );
    assert_eq!(words(&progs, statements[1].b, 1), [14]);
    assert_eq!(words(&progs, statements[2].b, 1), [5]);
    assert_eq!(words(&progs, statements[3].b, 1), [2]);
    assert_eq!(statements[4].a, global(&progs, "warr"));
    assert_eq!(address("p = &wp.m[2];"), ("wp", Some(7)));
    assert_eq!(address("p = &wp.vm[1].y;"), ("wp", Some(12)));
    assert_eq!(address("p = &warr[1].m[2];"), ("warr", Some(21)));
    assert_eq!(address("p = wp.m;"), ("wp", Some(5)));
}

// spec FTEF-31.18: a string's character at a float index is `OP_LOADP_C` of the string and the
// index, at an integer one `OP_LOADP_U8`
#[test]
fn a_string_character_is_loaded_from_the_string() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nvoid t(void) { string s = \"abc\"; float i = 1; float c = s[i]; };\n\
         void u(void) { string s = \"abc\"; int i = 1; int c = s[i]; };\n",
    )
    .unwrap();
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    for (name, op) in [("t", Op::LoadpC), ("u", Op::LoadpU8)] {
        let statements = body(&compiled.progs, name);
        let load = statements.iter().find(|s| s.op == number(op)).unwrap();
        assert_eq!((load.a, load.b), (statements[0].b, statements[1].b));
    }
}

// spec FTE-15.5: a `typedef enum`'s items are constant globals with their values, as an `enum`'s
// are
// spec FTEF-19.10: an item's value that is an expression is folded, `(1<<4)` 16, so `~` of it
// folds too: `b &= ~EF_NODRAW` is `BITAND b, -17f, b`, as the pinned FTEQCC's `-Fwasm` writes it
#[test]
fn a_typedef_enum_item_is_its_folded_value() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nconst float EF_NODRAW = 16;\n\
         typedef enum { EF_NODRAW = (1<<4) } effects_t;\ntypedef enum { C = 5 } e_t;\nfloat b;\n\
         void t(void) { b &= ~EF_NODRAW; };\nvoid u(void) { b = C; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let and = body(p, "t")[0];
    assert_eq!(and.op, u32::try_from(Op::BitandF.number()).unwrap());
    assert_eq!(
        (and.a, and.b, and.c),
        (global(p, "b"), immediate(p, -17.0), global(p, "b"))
    );
    let store = body(p, "u")[0];
    let word = p.globals[usize::try_from(store.a).unwrap()].bits();
    assert_eq!(word, 5.0_f32.to_bits());
}

// spec FTEF-31.21: a member array's element through a pointer, `p->a[i]`, is stored and loaded
// through the pointer at the member's word plus the index
#[test]
fn a_member_array_element_through_a_pointer_is_stored_through_it() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\ntypedef struct { float a; string m_str[4]; } seat_t;\n\
         seat_t *pSeat;\nstring r;\nvoid t(void) { int i = 1; pSeat->m_str[i] = \"x\"; };\n\
         void u(void) { int i = 2; r = pSeat->m_str[i]; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let find = |name: &str, op: Op| {
        body(p, name)
            .into_iter()
            .find(|s| s.op == number(op))
            .unwrap()
    };
    let store = find("t", Op::StorepS);
    assert_eq!(
        (store.b, store.c),
        (global(p, "pSeat"), find("t", Op::AddI).c)
    );
    let load = find("u", Op::LoadpS);
    assert_eq!(
        (load.a, load.b, load.c),
        (global(p, "pSeat"), find("u", Op::AddI).c, global(p, "r"))
    );
}

// spec FTE-20.5: an integer literal's immediate holds its own words, `1i` the integer 1, which
// shares no word with the float `1.0`; `0i` and `0.0` share theirs
#[test]
fn an_integer_literal_is_its_own_words() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nint g;\nfloat r;\nvoid t(void) { if (g >= 1i) { r = 1; } };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let compare = body(p, "t")[0];
    assert_eq!(compare.op, u32::try_from(Op::GeI.number()).unwrap());
    assert_eq!(words(p, compare.b, 1), [1]);
    assert_ne!(compare.b, immediate(p, 1.0));
}

// spec FTEF-23.9: an operand cast to the row's type by no conversion opcode, an `int` multiplied
// by an unsigned, is its own word: `k = 4u * g` is `MUL_I 0x4i, g, k`
#[test]
fn an_int_cast_to_unsigned_keeps_its_word() {
    use qc_progs::Op;
    let compiled =
        compile_fteqcc("#pragma target fte_5768\nint g;\nint k;\nvoid t(void) { k = 4u * g; };\n")
            .unwrap();
    let p = &compiled.progs;
    let mul = body(p, "t")[0];
    assert_eq!(mul.op, u32::try_from(Op::MulI.number()).unwrap());
    assert_eq!(
        (words(p, mul.a, 1), mul.b, mul.c),
        (vec![4], global(p, "g"), global(p, "k"))
    );
}

// spec FTEF-19.80: a global initialised with `nil` is zero, and `nil` read in a body the
// constant 0
#[test]
fn a_nil_initialiser_is_zero() {
    let compiled = compile_fteqcc(
        "string s = nil;\nvar void(float) fp = nil;\nfloat k = nil;\n\
                        void t(void) { s = nil; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    for name in ["s", "fp", "k"] {
        let word = p.globals[usize::try_from(global(p, name)).unwrap()].bits();
        assert_eq!(word, 0, "{name}");
    }
    // Read in a body it is the constant 0 too.
    let store = body(p, "t")[0];
    assert_eq!(p.globals[usize::try_from(store.a).unwrap()].bits(), 0);
    assert_eq!(store.b, global(p, "s"));
}

// spec FTEF-32.22: `_("text")` in an expression is the `dotranslate_N` global of the text, no
// constant, one for each text; a global it initialises holds the text and has a second
// record named by the same count.
#[test]
fn a_translated_string_is_a_dotranslate_global() {
    let p = fte_progs(
        "string g = _(\"hi\");\nvoid f(void) { string a; string b; a = _(\"one\"); b = _(\"two\"); \
         a = _(\"one\"); }\n",
    );
    let (g, a, b) = (global(&p, "g"), global(&p, "a"), global(&p, "b"));
    let (one, two) = (global(&p, "dotranslate_2"), global(&p, "dotranslate_3"));
    // The global's own text, under both of its names.
    assert_eq!(global(&p, "dotranslate_1"), g);
    assert_eq!(words(&p, g, 1), [string_word(&p, "hi")]);
    assert_eq!(words(&p, one, 1), [string_word(&p, "one")]);
    assert_eq!(words(&p, two, 1), [string_word(&p, "two")]);
    assert_eq!(
        body(&p, "f"),
        [
            st(StoreS, one, a, 0),
            st(StoreS, two, b, 0),
            st(StoreS, one, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
    // FTEQCC writes each as a string with no save bit.
    for def in &p.global_defs {
        if string(&p, def.s_name).starts_with("dotranslate_") {
            assert_eq!(def.type_bits, 1, "{}", string(&p, def.s_name));
        }
    }
    assert_eq!(
        p.global_defs
            .iter()
            .filter(|def| string(&p, def.s_name).starts_with("dotranslate_"))
            .count(),
        3
    );
}

// spec FTEF-32.23: a function named by an initialiser before its body, alone or in an
// aggregate, gives the global its number once it has one; one defined before gives it at once.
#[test]
fn an_initialiser_names_a_function_before_its_body() {
    let p = fte_progs(
        "typedef struct { void(void) init; void(void) draw; } page_t;\nvoid a(void);\n\
         void b(void);\npage_t pages[] = { { b, a } };\nvoid(void) fp = b;\nvoid a(void) { }\n\
         void b(void) { }\nvoid(void) late = b;\n\
         void use(void) { pages[0].init(); fp(); late(); }\n",
    );
    let number = |name: &str| {
        let at = p
            .functions
            .iter()
            .position(|f| f.first_statement != 0 && string(&p, f.s_name) == name)
            .unwrap();
        u32::try_from(at).unwrap()
    };
    // The pinned FTEQCC numbers them 1 and 2, and writes 2, 1, 2 and 2.
    assert_eq!((number("a"), number("b")), (1, 2));
    assert_eq!(global_words(&p, "pages", 2), [2, 1]);
    assert_eq!(global_words(&p, "fp", 1), [2]);
    assert_eq!(global_words(&p, "late", 1), [2]);
}

// spec FTEF-32.19: a call by operands is a call to everything that reads a body: a value live
// across it is kept in the function's own block, a parameter's kept default is the call's
// operand, and a precache's file is recorded
#[test]
fn a_call_by_operands_is_a_call_to_what_reads_a_body() {
    use qc_progs::Op;
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let source = |target: &str| {
        format!(
            "{target}float a; float b; float c; float r;\nvoid(string s) precache_model = #20;\n\
             float sq(float x) {{ return x * x; }}\nvoid two(float x, float y = 5) {{ }}\n\
             void t(void) {{ r = (a + b) * sq(c); two(1); precache_model(\"progs/a.mdl\"); }}\n"
        )
    };
    let compiled = compile_fteqcc(&source("#pragma target fte_5768\n")).unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let call = statements.iter().find(|s| s.a == global(p, "sq")).unwrap();
    assert_eq!(call.op, number(Op::Call1h));
    // The sum is not where the callee's own product goes.
    let sum = statements
        .iter()
        .find(|s| s.op == u32::from(Opcode::AddF.number()))
        .unwrap();
    let product = body(p, "sq")
        .iter()
        .find(|s| s.op == u32::from(MulF.number()))
        .map(|s| s.c)
        .unwrap();
    assert_ne!(sum.c, product);
    // As with a call by slots, the sum is held where the call cannot reach it.
    let by_slots = compile_fteqcc(&source("")).unwrap();
    let held = |compiled: &crate::Compiled| {
        let p = &compiled.progs;
        let sum = body(p, "t")
            .iter()
            .find(|s| s.op == u32::from(Opcode::AddF.number()))
            .map(|s| s.c)
            .unwrap();
        let product = body(p, "sq")
            .iter()
            .find(|s| s.op == u32::from(MulF.number()))
            .map(|s| s.c)
            .unwrap();
        sum != product
    };
    assert!(held(&by_slots) && held(&compiled));
    // The default is the call's third operand.
    let two = statements.iter().find(|s| s.a == global(p, "two")).unwrap();
    assert_eq!(two.op, number(Op::Call2h));
    assert_eq!(words(p, two.c, 1), [5.0_f32.to_bits()]);
    assert_eq!(compiled.precaches.models.len(), 1);
}

// spec FTEF-32.19: only an argument that is the call's own operand is loaded by its field's
// own load; one stored to a slot is loaded by its size, `LOAD_F` (FTE-18.11)
#[test]
fn a_field_argument_past_the_operands_is_loaded_by_its_size() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\n.string target;\nfloat a; float b;\n\
         void(float x, float y, string s) three = #1;\n\
         void t(void) { three(a, b, self.target); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let load = statements
        .iter()
        .find(|s| s.b == global(p, "target"))
        .unwrap();
    assert_eq!(load.op, u32::from(Opcode::LoadF.number()));
    // The third parameter's slot.
    assert_eq!(load.c, 10);
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "three"))
        .unwrap();
    assert_eq!(call.op, u32::try_from(Op::Call3h.number()).unwrap());
}

// spec FTEF-32.21: a local that only `#pragma defaultstatic` makes static has its aggregate
// written as one written `static` has
#[test]
fn a_defaultstatic_locals_aggregate_is_written_as_a_static_ones() {
    let written = compile_fteqcc("void t(void) { static string tab[] = {\"aa\", \"bb\"}; };\n");
    let defaulted = compile_fteqcc(
        "#pragma defaultstatic 1\nvoid t(void) { string tab[] = {\"aa\", \"bb\"}; };\n",
    );
    let (written, defaulted) = (written.unwrap().progs, defaulted.unwrap().progs);
    assert_eq!(written.statements, defaulted.statements);
    assert_eq!(written.globals, defaulted.globals);
}

// spec FTEF-19.81: a C scalar's definition has its own type number and a 64-bit integer two
// words, through a typedef and an enum's base, as the pinned FTEQCC writes them
#[test]
fn a_c_scalar_is_written_with_its_own_type_and_size() {
    use qc_progs::Op;
    let source = |base: &str| {
        format!(
            "#pragma target fte\ntypedef enum : {base} {{ XA, XB, XC = 5 }} x_t;\nx_t g;\n\
             void f(void) {{ x_t l; l = XC; g = l; g = XB; }}\n"
        )
    };
    let type_of = |p: &ProgsFile, name: &str| {
        p.global_defs
            .iter()
            .find(|def| string(p, def.s_name) == name)
            .map(|def| def.type_bits)
            .unwrap()
    };
    let wide = fte_progs(&source("__uint64"));
    assert_eq!(type_of(&wide, "g"), 0x800b);
    assert_eq!(type_of(&wide, "l"), 0xb);
    assert_eq!(
        global(&wide, "l") - global(&wide, "g"),
        3,
        "two words, then f"
    );
    assert_eq!(global_words(&wide, "XB", 2), [1, 0]);
    assert_eq!(global_words(&wide, "XC", 2), [5, 0]);
    let store = u32::try_from(Op::StoreI64.number()).unwrap();
    let (g, l) = (global(&wide, "g"), global(&wide, "l"));
    assert_eq!(
        body(&wide, "f"),
        [
            Statement {
                op: store,
                a: global(&wide, "XC"),
                b: l,
                c: 0
            },
            Statement {
                op: store,
                a: l,
                b: g,
                c: 0
            },
            Statement {
                op: store,
                a: global(&wide, "XB"),
                b: g,
                c: 0
            },
            st(Done, 0, 0, 0),
        ]
    );
    // Each scalar's own number, and two words for the 64-bit ones and a double.
    let each = fte_progs(
        "#pragma target fte\nint i;\nunsigned u;\n__int64 a;\n__uint64 b;\n__double d;\n\
         float after;\n",
    );
    let found: Vec<(u32, i32)> = ["i", "u", "a", "b", "d", "after"]
        .iter()
        .map(|name| {
            (
                type_of(&each, name),
                global(&each, name) - global(&each, "i"),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (0x8008, 0),
            (0x8009, 1),
            (0x800a, 2),
            (0x800b, 4),
            (0x800c, 6),
            (0x8002, 8),
        ]
    );
    let narrow = fte_progs(&source("int"));
    assert_eq!(type_of(&narrow, "g"), 0x8008);
    assert_eq!(type_of(&narrow, "l"), 8);
    assert_eq!(
        global(&narrow, "l") - global(&narrow, "g"),
        2,
        "one word, then f"
    );
    assert_eq!(global_words(&narrow, "XC", 1), [5]);
    let store = u32::try_from(Op::StoreI.number()).unwrap();
    assert!(body(&narrow, "f").iter().take(3).all(|s| s.op == store));
}

// spec FTEF-19.81: a 64-bit integer or a double is two words as a field, a parameter, a
// struct's member and an initialised global, each numbered by its own type, through a
// typedef and an enum's base, as the pinned FTEQCC writes them
#[test]
fn a_wide_scalar_is_two_words_wherever_it_is_held() {
    let p = fte_progs(
        "#pragma target fte\ntypedef __uint64 u64_t;\nenum e_t : u64_t { EA, EB };\ne_t ge;\n\
         __int64 a = 5;\n__double d = 1.5;\nint arr[2];\n\
         typedef struct { int m; __int64 w; float f; } s_t;\ns_t st;\n.__int64 big;\n\
         .float next;\n.int count;\nfloat after;\n\
         __int64 f(__int64 x, float y) { if (y) return; return x; }\n",
    );
    let record = |name: &str| {
        p.global_defs
            .iter()
            .find(|def| string(&p, def.s_name) == name)
            .unwrap()
    };
    let number = |name: &str| record(name).type_bits & !PROGS_DEF_SAVEGLOBAL;
    // An enum whose base is a typedef of a 64-bit integer.
    assert_eq!(number("ge"), 0xb);
    assert_eq!(global(&p, "a") - global(&p, "ge"), 2);
    // A literal is the value it names.
    assert_eq!(global_words(&p, "a", 2), [5, 0]);
    assert_eq!(global_words(&p, "d", 2), [0, 0x3ff8_0000]);
    assert_eq!((number("a"), number("d")), (0xa, 0xc));
    // An array's elements and a struct's members are numbered by their own types.
    assert_eq!((number("arr[0]"), number("arr[1]")), (8, 8));
    assert_eq!(
        (number("st.m"), number("st.w"), number("st.f")),
        (8, 0xa, 2)
    );
    assert_eq!(record("st.f").ofs - record("st.w").ofs, 2);
    // A field: its global holds each word's offset, and the table its own type.
    assert_eq!(global_words(&p, "big", 2), [0, 1]);
    assert_eq!(global_words(&p, "next", 1), [2]);
    assert_eq!(global_words(&p, "count", 1), [3]);
    let fields: Vec<(String, u32, u32)> = p
        .field_defs
        .iter()
        .skip(1)
        .map(|def| (string(&p, def.s_name), def.ofs, def.type_bits))
        .collect();
    assert_eq!(
        fields,
        [
            ("big".to_owned(), 0, 0xa),
            ("next".to_owned(), 2, 2),
            ("count".to_owned(), 3, 8),
        ]
    );
    assert_eq!(p.entityfields, 4);
    // A parameter's size is its own words, and a bare return's `ret*` is two.
    let f = function(&p, "f");
    assert_eq!(f.parm_size.get(..2), Some(&[2, 1][..]));
    assert_eq!(global(&p, "y") - global(&p, "x"), 2);
    assert_eq!(number("ret*"), 0xa);
}

// spec FTE-18.7: a call stops before an `optional` parameter though it has a default, and
// passes the defaults before it, as the pinned FTEQCC's program does
#[test]
fn an_optional_parameter_s_default_is_not_passed() {
    let p = fte_progs(
        "#pragma target fte\n\
         float(vector position, string pic, vector size, vector rgb='1 1 1', float alpha=1, \
         optional float drawflag=7) drawpic = #322;\n\
         void() f = {\n\
         \tdrawpic('1 2 3', \"a\", '4 5 6', '7 8 9', 2);\n\
         \tdrawpic('1 2 3', \"a\", '4 5 6');\n\
         };\n",
    );
    let ops: Vec<u32> = body(&p, "f").iter().map(|s| s.op).collect();
    // STORE_V, STORE_V, STORE_F and the call by operands, twice: nothing stored for drawflag.
    assert_eq!(ops, [32, 32, 31, 109, 32, 32, 31, 109, 0]);
    let stored: Vec<i32> = body(&p, "f").iter().map(|s| s.b).collect();
    assert_eq!(stored.get(..3), Some(&[10, 13, 16][..]));
    assert_eq!(stored.get(4..7), Some(&[10, 13, 16][..]));
}

// spec FTEF-29.18: `|=` and `&~=` of a float field in place have no result, and the
// assignment's value is the value given, as the pinned FTEQCC's program has it
#[test]
fn a_bit_update_in_place_has_no_result() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float flags;\nfloat g;\nfloat x;\n\
         void end_sys_fields;\n\
         void t(void) {\n\tx = (self.flags |= g);\n\tself.flags &~= 2;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (this, flags) = (global(&p, "self"), global(&p, "flags"));
    let (g, x) = (global(&p, "g"), global(&p, "x"));
    let statements = body(&p, "t");
    let temp = statements[0].c;
    let two = statements[4].a;
    assert_eq!(
        statements,
        [
            Statement {
                op: number(Op::Address),
                a: this,
                b: flags,
                c: temp
            },
            Statement {
                op: number(Op::BitsetstorepF),
                a: g,
                b: temp,
                c: 0
            },
            Statement {
                op: number(Op::StoreF),
                a: g,
                b: x,
                c: 0
            },
            Statement {
                op: number(Op::Address),
                a: this,
                b: flags,
                c: temp
            },
            Statement {
                op: number(Op::BitclrstorepF),
                a: two,
                b: temp,
                c: 0
            },
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-10.14: an accessor member's read is a call of its `get` function with the accessor
// and the index, a chained read passing the return global, as the pinned FTEQCC writes them
#[test]
fn an_accessor_read_calls_its_get_function() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\ntypedef struct json_s *json_t;\naccessor jsonnode : json_t;\n\
         string(jsonnode node) json_get_string = #1;\n\
         jsonnode(jsonnode node, string) json_find_object_child = #2;\n\
         jsonnode(jsonnode node, int childindex) json_get_child_at_index = #3;\n\
         accessor jsonnode : json_t\n{\n\
         \tinline get string s = json_get_string;\n\
         \tinline get jsonnode a[__int key] = json_get_child_at_index;\n\
         \tinline get jsonnode[string key] = json_find_object_child;\n};\n\
         jsonnode n;\nstring g;\n\
         void t(void) {\n\tg = n.s;\n\tg = n[\"k\"].s;\n\tg = n.a[7].s;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (get, find, child) = (
        global(&p, "json_get_string"),
        global(&p, "json_find_object_child"),
        global(&p, "json_get_child_at_index"),
    );
    let (n, g) = (global(&p, "n"), global(&p, "g"));
    let statements = body(&p, "t");
    let (key, seven) = (statements[2].c, statements[5].c);
    let read = |a: i32, b: i32, c: i32, op: Op| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    assert_eq!(
        statements,
        [
            read(get, n, 0, Op::Call1h),
            read(1, g, 0, Op::StoreS),
            read(find, n, key, Op::Call2h),
            read(get, 1, 0, Op::Call1h),
            read(1, g, 0, Op::StoreS),
            read(child, n, seven, Op::Call2h),
            read(get, 1, 0, Op::Call1h),
            read(1, g, 0, Op::StoreS),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-10.14: an accessor member's store is a call of its `set` function with the value
// last, and a call's value stored is copied out of the return global before it
#[test]
fn an_accessor_store_calls_its_set_function() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\naccessor strbuf : float;\n\
         string(strbuf bufhandle, float string_index) bufstr_get = #1;\n\
         void(strbuf bufhandle, float string_index, string str) bufstr_set = #2;\n\
         accessor strbuf : float\n{\n\
         \tget string[float] = bufstr_get;\n\tset string[float] = bufstr_set;\n};\n\
         strbuf sb;\nstring g;\nfloat h;\n\
         void t(void) {\n\tsb[6] = g;\n\tsb[h] = sb[h + 1];\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (get, set) = (global(&p, "bufstr_get"), global(&p, "bufstr_set"));
    let (sb, g, h) = (global(&p, "sb"), global(&p, "g"), global(&p, "h"));
    let statements = body(&p, "t");
    let (six, one, sum) = (statements[1].c, statements[2].b, statements[2].c);
    // The third parameter's slot: `OFS_PARM0` is 4 and each parameter takes three words.
    let third = 10;
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    assert_eq!(
        statements,
        [
            made(Op::StoreF, g, third, 0),
            made(Op::Call3h, set, sb, six),
            made(Op::AddF, h, one, sum),
            made(Op::Call2h, get, sb, sum),
            made(Op::StoreF, 1, third, 0),
            made(Op::StoreF, 1, sum, 0),
            made(Op::Call3h, set, sb, h),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-10.15: a definition of an accessor type is `ev_accessor`, and a store to it is
// `STORE_F` whatever its base, as the pinned FTEQCC writes them
#[test]
fn an_accessor_s_definition_has_its_own_type_and_store() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\ntypedef struct json_s *json_t;\naccessor jsonnode : json_t;\n\
         jsonnode(string) json_parse = #1;\njsonnode keep;\n\
         void t(string d) {\n\tjsonnode n = json_parse(d);\n\tkeep = n;\n}\n",
    );
    let type_of = |name: &str| {
        p.global_defs
            .iter()
            .find(|def| string(&p, def.s_name) == name)
            .map(|def| def.type_bits)
            .unwrap()
    };
    assert_eq!(type_of("keep"), 0x8010);
    assert_eq!(type_of("n"), 0x10);
    let store = u32::try_from(Op::StoreF.number()).unwrap();
    let statements = body(&p, "t");
    assert_eq!(
        (statements[1].op, statements[1].a, statements[1].b),
        (store, 1, global(&p, "n"))
    );
    assert_eq!(
        (statements[2].op, statements[2].a, statements[2].b),
        (store, global(&p, "n"), global(&p, "keep"))
    );
}

// spec FTEF-31.25: a component of a vector through a pointer is the float at the vector's word
// plus the index, loaded and stored through the pointer, as the pinned FTEQCC writes them
#[test]
fn a_vector_s_component_through_a_pointer_is_its_word() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { float m_x; vector m_v; float m_y; } seat_t;\n\
         seat_t *pSeat;\nseat_t *seats;\nfloat gf;\n\
         void t(void) {\n\tgf = pSeat->m_v[2] + 16;\n\tpSeat->m_v[1] = gf;\n\
         \tgf = seats[3].m_v[0];\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (seat, seats, gf) = (global(&p, "pSeat"), global(&p, "seats"), global(&p, "gf"));
    let statements = body(&p, "t");
    let word = |ofs: i32| words(&p, ofs, 1)[0];
    assert_eq!(
        (statements[0].op, statements[0].a, word(statements[0].b)),
        (number(Op::LoadpF), seat, 3)
    );
    assert_eq!(
        (statements[1].op, statements[1].a, statements[1].c),
        (number(Op::AddF), statements[0].c, gf)
    );
    assert_eq!(
        (
            statements[2].op,
            statements[2].a,
            statements[2].b,
            word(statements[2].c)
        ),
        (number(Op::StorepF), gf, seat, 2)
    );
    assert_eq!(
        (
            statements[3].op,
            statements[3].a,
            word(statements[3].b),
            statements[3].c
        ),
        (number(Op::LoadpF), seats, 16, gf)
    );
    assert_eq!(statements.len(), 5);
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

// spec FTEF-6.18: an integer is stored through a pointer by `OP_STOREP_I`
// spec FTEF-29.19: a postfix through a pointer loads the old value, which is its value, and
// stores the sum through the pointer, as the pinned FTEQCC writes them
#[test]
fn a_postfix_through_a_pointer_stores_through_it() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\ntypedef struct { vector o; float r; int a; int n; } node_t;\n\
         int gi;\nvoid t(node_t *p) {\n\tint idx = p->n ++;\n\tgi = idx;\n\tp->a = gi;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let pointer = statements[0].a;
    let word = |ofs: i32| words(&p, ofs, 1)[0];
    let (old, sum) = (statements[0].c, statements[1].c);
    assert_eq!(
        (statements[0].op, word(statements[0].b)),
        (number(Op::LoadpI), 5)
    );
    assert_eq!(
        (statements[1].op, statements[1].a, word(statements[1].b)),
        (number(Op::AddI), old, 1)
    );
    assert_eq!(
        (
            statements[2].op,
            statements[2].a,
            statements[2].b,
            word(statements[2].c)
        ),
        (number(Op::StorepI), sum, pointer, 5)
    );
    assert_eq!(
        (statements[3].op, statements[3].a),
        (number(Op::StoreI), old)
    );
    let last = statements[statements.len() - 2];
    assert_eq!(
        (last.op, last.a, last.b, word(last.c)),
        (number(Op::StorepI), global(&p, "gi"), pointer, 4)
    );
}

// spec FTEF-31.4: the address of a pointer's element is `OP_ADD_PIW` of the pointer and the
// index in words, which a call then passes, as the pinned FTEQCC writes it
#[test]
fn the_address_of_a_pointer_s_element_adds_to_the_pointer() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\ntypedef struct { vector o; float r; int a; int b; } node_t;\n\
         node_t *graph;\nint i;\nvoid link(node_t *a, node_t *b) = #1;\n\
         void t(node_t *new) {\n\tlink(new, &graph[i]);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    assert_eq!(
        (
            statements[0].op,
            statements[0].a,
            words(&p, statements[0].b, 1)[0]
        ),
        (number(Op::MulI), global(&p, "i"), 6)
    );
    assert_eq!(
        (statements[1].op, statements[1].a, statements[1].b),
        (number(Op::AddPiw), global(&p, "graph"), statements[0].c)
    );
    assert_eq!(
        (statements[2].op, statements[2].a, statements[2].c),
        (number(Op::Call2h), global(&p, "link"), statements[1].c)
    );
}

// spec FTEF-31.26: a vector field at an index that is no constant is the float field loaded
// from the vector field at the index, read through the entity, as the pinned FTEQCC writes it
#[test]
fn a_vector_field_at_a_variable_index_loads_its_component_s_field() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.vector fv;\nvoid end_sys_fields;\n\
         int i;\nfloat f;\nvoid t(void) {\n\tf = self.fv[i];\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (this, fv, i, f) = (
        global(&p, "self"),
        global(&p, "fv"),
        global(&p, "i"),
        global(&p, "f"),
    );
    let statements = body(&p, "t");
    let field = statements[1].c;
    assert_eq!(
        statements,
        [
            Statement {
                op: number(Op::Boundcheck),
                a: i,
                b: 3,
                c: 0
            },
            Statement {
                op: number(Op::LoadaFld),
                a: fv,
                b: i,
                c: field
            },
            Statement {
                op: number(Op::LoadF),
                a: this,
                b: field,
                c: f
            },
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.20: on a target with `OP_STOREF_*` a store to an entity's field is one
// statement of the entity, the field and the value, as the pinned FTEQCC writes it
#[test]
fn a_field_store_is_one_statement_where_the_target_has_it() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float health;\n.vector origin;\n\
         .string classname;\n.entity enemy;\n.int n;\nvoid end_sys_fields;\n\
         vector gv;\nint r;\n\
         void t(entity e, entity o) {\n\te.health = 5;\n\te.origin = gv;\n\
         \te.classname = \"x\";\n\te.enemy = o;\n\tr = e.n++;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let (e, o) = (statements[0].a, statements[3].c);
    let stored: Vec<(u32, i32, i32)> = statements.iter().map(|s| (s.op, s.a, s.b)).collect();
    assert_eq!(
        stored.get(..4),
        Some(
            &[
                (number(Op::StorefF), e, global(&p, "health")),
                (number(Op::StorefV), e, global(&p, "origin")),
                (number(Op::StorefS), e, global(&p, "classname")),
                (number(Op::StorefI), e, global(&p, "enemy")),
            ][..]
        )
    );
    assert_eq!(statements[1].c, global(&p, "gv"));
    assert_ne!(e, o);
    // The postfix: the load's temporary is the value, and the sum is stored to the field.
    let (old, sum) = (statements[4].c, statements[5].c);
    assert_eq!(
        (statements[4].op, statements[4].a, statements[4].b),
        (number(Op::LoadI), e, global(&p, "n"))
    );
    assert_eq!((statements[5].op, statements[5].a), (number(Op::AddI), old));
    assert_eq!(
        statements[6],
        Statement {
            op: number(Op::StorefI),
            a: e,
            b: global(&p, "n"),
            c: sum
        }
    );
    assert_eq!(
        statements[7],
        Statement {
            op: number(Op::StoreI),
            a: old,
            b: global(&p, "r"),
            c: 0
        }
    );
}

// spec FTE-6.4: on id's opcodes, which have no `OP_STOREF_*`, a field is stored through its
// address
#[test]
fn a_field_store_is_through_its_address_on_id_s_opcodes() {
    let p = fte_progs(
        "entity self;\n.float health;\nvoid end_sys_fields;\n\
         void t(entity e) {\n\te.health = 5;\n}\n",
    );
    let statements = body(&p, "t");
    assert_eq!(
        statements[0].op,
        u32::from(Opcode::Address.number()),
        "{statements:?}"
    );
    assert_eq!(statements[1].op, u32::from(Opcode::StorepF.number()));
}

// spec FTEF-29.20: a 64-bit field is stored by `OP_STOREF_I64`, a constant from an immediate
// of two words, as the pinned FTEQCC writes it
#[test]
fn a_wide_field_store_is_one_statement() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.__uint64 big;\n.__double d;\n\
         void end_sys_fields;\n__uint64 g;\n\
         void t(entity e) {\n\te.big = g;\n\te.d = 2;\n\tg = e.big;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let e = statements[0].a;
    assert_eq!(
        statements[0],
        Statement {
            op: number(Op::StorefI64),
            a: e,
            b: global(&p, "big"),
            c: global(&p, "g")
        }
    );
    assert_eq!(
        (statements[1].op, statements[1].a, statements[1].b),
        (number(Op::StorefI64), e, global(&p, "d"))
    );
    // 2.0 as a double, the low word first.
    assert_eq!(words(&p, statements[1].c, 2), [0, 0x4000_0000]);
    assert_eq!(
        statements[2],
        Statement {
            op: number(Op::LoadI64),
            a: e,
            b: global(&p, "big"),
            c: global(&p, "g")
        }
    );
}

// spec FTEF-32.12: an `autocvar` whose default is a vector written in brackets holds the
// vector the default folds to
#[test]
fn an_autocvar_s_bracketed_default_is_its_value() {
    let p = fte_progs(
        "#pragma target fte\nvector out;\n\
         void t(void) {\n\tout = autocvar(pm_angle, [1, 2, 3]);\n}\n",
    );
    assert_eq!(
        global_words(&p, "autocvar_pm_angle", 3),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
}

// spec FTEF-32.24: a function stores its out parameters to their slots where it returns, and
// before its last `DONE` only when its last statement is no `RETURN`, as the pinned FTEQCC does
#[test]
fn a_function_stores_its_out_parameters_where_it_returns() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         float f(float a, __out float b, __inout vector c) {\n\tb = a;\n\tif (a)\n\
         \t\treturn 1;\n\tc = c * 2;\n\treturn 2;\n}\n\
         void g(float a, __inout float b) {\n\tif (a)\n\t\treturn;\n\tb = b + 1;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let ops =
        |name: &str| -> Vec<(u32, i32)> { body(&p, name).iter().map(|s| (s.op, s.b)).collect() };
    let (store_f, store_v) = (number(Op::StoreF), number(Op::StoreV));
    let f = ops("f");
    // `b` to the second parameter's slot and `c` to the third's, before each `RETURN`.
    assert_eq!(
        f.get(2..5),
        Some(&[(store_f, 7), (store_v, 10), (number(Op::Return), 0)][..])
    );
    assert_eq!(
        f.get(6..9),
        Some(&[(store_f, 7), (store_v, 10), (number(Op::Return), 0)][..])
    );
    assert_eq!(f.len(), 10, "no store before the last DONE: {f:?}");
    let g = ops("g");
    assert_eq!(
        g.get(1..3),
        Some(&[(store_f, 7), (number(Op::Return), 0)][..])
    );
    assert_eq!(g.get(4..), Some(&[(store_f, 7), (number(Op::Done), 0)][..]));
}

// spec FTEF-32.24: a call passes nothing for an `__out` argument and stores each out argument
// from its slot after the call, before the call's own value is read, as the pinned FTEQCC does
#[test]
fn a_call_stores_its_out_arguments_back() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float health;\n.vector origin;\n\
         void end_sys_fields;\nfloat gf;\n\
         float f(float a, __out float b, __inout vector c) = #1;\n\
         void t(entity e) {\n\tfloat lf;\n\tvector lv;\n\tgf = f(1, lf, lv);\n\
         \tf(3, e.health, e.origin);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let (lf, lv) = (statements[2].b, statements[0].a);
    let e = statements[5].a;
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let one = statements[1].b;
    let three = statements[6].b;
    assert_eq!(
        statements,
        [
            made(Op::StoreV, lv, 10, 0),
            made(Op::Call3h, global(&p, "f"), one, 0),
            made(Op::StoreF, 7, lf, 0),
            made(Op::StoreV, 10, lv, 0),
            made(Op::StoreF, 1, global(&p, "gf"), 0),
            made(Op::LoadV, e, global(&p, "origin"), 10),
            made(Op::Call3h, global(&p, "f"), three, 0),
            made(Op::StorefF, e, global(&p, "health"), 7),
            made(Op::StorefV, e, global(&p, "origin"), 10),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.18: the value of a float bit update in place is the value given, stored by a
// statement of its own, not folded into the one that made it
// spec FTEF-29.20: a field of an accessor type is stored through its address, and an
// `enum class` field by `OP_STOREF_I`
// spec FTEF-10.15: a definition of an accessor over an `int` is `ev_accessor`
#[test]
fn field_stores_follow_the_type_s_own_kind() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float flags;\nvoid end_sys_fields;\n\
         accessor handle : int { };\nhandle gh;\n.handle hf;\n\
         enum class kind : int { KA, KB };\n.kind ke;\nfloat a;\nfloat b;\nfloat x;\n\
         void t(entity e) {\n\tx = (self.flags |= a + b);\n\te.hf = gh;\n\
         \te.ke = kind::KB;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let statements = body(&p, "t");
    let (sum, address) = (statements[0].c, statements[1].c);
    let (e, through, item) = (statements[4].a, statements[4].c, statements[6].c);
    assert_eq!(
        statements,
        [
            made(Op::AddF, global(&p, "a"), global(&p, "b"), sum),
            made(
                Op::Address,
                global(&p, "self"),
                global(&p, "flags"),
                address
            ),
            made(Op::BitsetstorepF, sum, address, 0),
            made(Op::StoreF, sum, global(&p, "x"), 0),
            made(Op::Address, e, global(&p, "hf"), through),
            made(Op::StorepI, global(&p, "gh"), through, 0),
            made(Op::StorefI, e, global(&p, "ke"), item),
            st(Done, 0, 0, 0),
        ]
    );
    let gh = p
        .global_defs
        .iter()
        .find(|def| string(&p, def.s_name) == "gh")
        .unwrap();
    assert_eq!(gh.type_bits, 0x8010);
}

// spec FTEF-32.24: an out parameter is found by its name, so one with no name before it does
// not shift it
#[test]
fn an_out_parameter_after_one_with_no_name_is_stored_from_its_own_local() {
    let p = fte_progs("#pragma target fte\nvoid f(float, __out float o) = { o = 1; };\n");
    let statements = body(&p, "f");
    let o = statements[0].b;
    assert_eq!((statements[1].a, statements[1].b), (o, 7), "{statements:?}");
}

// spec FTE-6.4: on id's opcodes an `int` field is stored through its address by
// `OP_STOREP_FLD`, `QCC_StoreToPointer`'s opcode with no `OP_STOREP_I` (FTEF-6.18)
#[test]
fn an_int_field_is_stored_by_storep_fld_on_id_s_opcodes() {
    let p = fte_progs(
        "entity self;\n.int count;\nvoid end_sys_fields;\n\
         void t(entity e) {\n\te.count = 5i;\n}\n",
    );
    let statements = body(&p, "t");
    assert_eq!(statements[0].op, u32::from(Opcode::Address.number()));
    assert_eq!(
        statements[1].op,
        u32::from(Opcode::StorepFld.number()),
        "{statements:?}"
    );
}

// spec FTEF-10.14: a member marked `&` passes the accessor back, which the lowering does not
// cover yet: the body is refused, not compiled as a plain call
#[test]
fn a_reference_accessor_member_is_not_compiled_as_a_plain_call() {
    let compiled = compile_fteqcc(
        "#pragma target fte\naccessor info : string;\n\
         void(info &this, string key, string value) info_set = #1;\n\
         accessor info : string\n{\n\tset& string[string] = info_set;\n};\n\
         info s;\nvoid t(void) {\n\ts[\"k\"] = \"v\";\n}\n",
    );
    assert!(
        matches!(
            compiled,
            Err(CompileError::Internal {
                internal: Internal::Uncovered(_),
                ..
            })
        ),
        "{:?}",
        compiled.err()
    );
}

// spec FTEF-31.27: a call's vector or a statement's result at a constant index is that word of
// the return global or of the temporary, as the pinned FTEQCC writes it
#[test]
fn a_vector_value_at_a_constant_index_is_its_word() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nvector size(void) = #1;\nvector gv;\nfloat w;\nfloat h;\n\
         void t(void) {\n\tw = size()[1] - 120;\n\tw = (gv * 2)[2];\n\
         \th = size()[0] + size()[1];\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let (size, w, h) = (global(&p, "size"), global(&p, "w"), global(&p, "h"));
    let statements = body(&p, "t");
    let (many, two, product) = (statements[1].b, statements[2].b, statements[2].c);
    let copy = statements[5].b;
    assert_eq!(
        statements,
        [
            made(Op::Call0, size, 0, 0),
            made(Op::SubF, 2, many, w),
            made(Op::MulVf, global(&p, "gv"), two, product),
            made(Op::StoreF, product + 2, w, 0),
            made(Op::Call0, size, 0, 0),
            made(Op::StoreV, 1, copy, 0),
            made(Op::Call0, size, 0, 0),
            made(Op::AddF, copy, 2, h),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.25: a struct of more than a vector's words takes a slot for each three words:
// in the function's record, in the call's pieces and count, and where an out parameter of its
// type is stored and stored back, as the pinned FTEQCC writes them
#[test]
fn a_wide_struct_is_passed_a_slot_for_each_three_words() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { int a; int b; int c; vector v; float f; int g; string s; } font_s;\n\
         font_s g_font;\nfloat gf;\n\
         void load(string f, font_s &fnt) {\n\tfnt.a = 0;\n}\n\
         float id(font_s fnt) {\n\treturn (float)fnt.a;\n}\n\
         void t(void) {\n\tload(\"a\", g_font);\n\tgf = id(g_font);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let record = |name: &str| {
        let f = function(&p, name);
        (f.numparms, f.parm_size)
    };
    assert_eq!(record("load"), (4, [1, 3, 3, 3, 0, 0, 0, 0]));
    assert_eq!(record("id"), (3, [3, 3, 3, 0, 0, 0, 0, 0]));
    // The out parameter's nine words to the second, third and fourth slots before `DONE`.
    let load: Vec<(u32, i32)> = body(&p, "load").iter().map(|s| (s.op, s.b)).collect();
    let store_v = number(Op::StoreV);
    assert_eq!(
        load.get(1..),
        Some(
            &[
                (store_v, 7),
                (store_v, 10),
                (store_v, 13),
                (number(Op::Done), 0)
            ][..]
        )
    );
    let font = global(&p, "g_font");
    let statements = body(&p, "t");
    let (text, first, second) = (statements[3].b, statements[0].b, statements[8].b);
    assert_eq!(
        statements,
        [
            made(Op::StoreV, font, first, 0),
            made(Op::StoreV, font + 3, 10, 0),
            made(Op::StoreV, font + 6, 13, 0),
            made(Op::Call4h, global(&p, "load"), text, first),
            made(Op::StoreV, 7, font, 0),
            made(Op::StoreV, 10, font + 3, 0),
            made(Op::StoreV, 13, font + 6, 0),
            made(Op::StoreV, font, statements[7].b, 0),
            made(Op::StoreV, font + 3, second, 0),
            made(Op::StoreV, font + 6, 10, 0),
            made(Op::Call3h, global(&p, "id"), statements[7].b, second),
            made(Op::StoreF, 1, global(&p, "gf"), 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-19.83: designated braces give each member they name its value where the member is,
// a number in an `int`'s place the integer and a bracketed vector the vector
// spec FTEF-19.82: a `var` struct with a value has each member's record saved
#[test]
fn designated_braces_place_each_member_s_value() {
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { string s; float y; int n; vector v; float f; } titles_t;\n\
         var titles_t g = { .f = 0.5f, .v = [1, 2, 3], .n = 3, .y = -1.0f };\n\
         titles_t k = { \"a\", 2, 3, [4, 5, 6], 7 };\n\
         vector gv;\nvoid t(void) { gv = g.v; }\n",
    );
    let record = |name: &str| {
        let def = p
            .global_defs
            .iter()
            .find(|def| string(&p, def.s_name) == name)
            .unwrap_or_else(|| panic!("no {name}"));
        (def.type_bits, i32::try_from(def.ofs).unwrap())
    };
    let (y_bits, y) = record("g.y");
    let (n_bits, n) = record("g.n");
    let (v_bits, v) = record("g.v");
    let (f_bits, f) = record("g.f");
    assert_eq!(
        (y_bits, n_bits, v_bits, f_bits),
        (0x8002, 0x8008, 0x8003, 0x8002)
    );
    assert_eq!(words(&p, y, 1), [(-1.0_f32).to_bits()]);
    assert_eq!(words(&p, n, 1), [3]);
    assert_eq!(words(&p, v, 3), [1.0_f32, 2.0, 3.0].map(f32::to_bits));
    assert_eq!(words(&p, f, 1), [0.5_f32.to_bits()]);
    // A constant struct's members are not saved; its `int` holds the integer too.
    let (kn_bits, kn) = record("k.n");
    assert_eq!(kn_bits, 0x8);
    assert_eq!(words(&p, kn, 1), [3]);
    let (_, kv) = record("k.v");
    assert_eq!(words(&p, kv, 3), [4.0_f32, 5.0, 6.0].map(f32::to_bits));
}

// spec FTEF-19.82: a global is saved when FTEQCC was asked to save it and does not hold it
// constant, each record but a field's and a struct's header, as the pinned FTEQCC writes them
#[test]
fn a_global_is_saved_by_how_it_is_declared() {
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float health;\nvoid end_sys_fields;\n\
         typedef struct { float x; .float fld; } mix_t;\n\
         typedef struct { string s; float y; } tt_t;\n\
         nosave var float nsv = 3;\nnosave float nsu;\nvar float vf = 4;\nfloat cf = 5;\n\
         const float cu;\nfloat plain;\nvoid fa(void) {}\nvar void(void) fp = fa;\n\
         float arru[3];\nmix_t g;\nvar tt_t ga[2] = { {\"a\", 1}, {\"b\", 2} };\n\
         float out;\n\
         void t(void) {\n\tout = autocvar(baz, 3) + nsv + nsu + vf + cf + cu + plain + arru[1] \
         + g.x + ga[1].y;\n\tfp();\n\tself.(g.fld) = 1;\n}\n",
    );
    let bits = |name: &str| {
        p.global_defs
            .iter()
            .find(|def| string(&p, def.s_name) == name)
            .map_or_else(|| panic!("no {name}"), |def| def.type_bits)
    };
    for (name, expected) in [
        ("plain", 0x8002),
        ("vf", 0x8002),
        ("fp", 0x8006),
        ("arru[1]", 0x8002),
        ("end_sys_fields", 0x8000),
        ("cf", 0x2),
        ("cu", 0x2),
        ("nsu", 0x2),
        ("nsv", 0x2),
        ("autocvar_baz", 0x2),
        ("g.x", 0x8002),
        ("g.fld", 0x5),
        ("ga[1]", 0xe),
        ("ga[1].s", 0x8001),
        ("ga[1].y", 0x8002),
    ] {
        assert_eq!(bits(name), expected, "{name}");
    }
}

// spec FTEF-32.26: a slot past the eighth is a `$parmN` global, which the function copies its
// parameter from first, the call is `CALL8H`, and the record sizes eight parameters
#[test]
fn slots_past_the_eighth_are_copied_from_their_globals() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { int a; int b; int c; vector v; float f; int g; string s; } font_s;\n\
         font_s g1;\nfloat gf;\n\
         float nine(float a, float b, float c, float d, float e, float f, float g, float h, \
         float i, vector j) {\n\treturn a + i + j_y;\n}\n\
         float take7(float a, float b, float c, float d, float e, float f, float g, \
         font_s fnt) {\n\treturn fnt.f + a;\n}\n\
         void t(void) {\n\tgf = nine(1, 2, 3, 4, 5, 6, 7, 8, 9, \'1 2 3\');\n\
         \tgf = take7(1, 2, 3, 4, 5, 6, 7, g1);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (store_f, store_v) = (number(Op::StoreF), number(Op::StoreV));
    assert_eq!(function(&p, "nine").numparms, 8);
    assert_eq!(function(&p, "take7").parm_size, [1, 1, 1, 1, 1, 1, 1, 3]);
    let nine = body(&p, "nine");
    let (eighth, ninth) = (nine[0].a, nine[1].a);
    assert_eq!((nine[0].op, nine[1].op), (store_f, store_v));
    // The struct's second and third pieces come from the same two globals.
    let take7 = body(&p, "take7");
    assert_eq!(
        [(take7[0].op, take7[0].a), (take7[1].op, take7[1].a)],
        [(store_v, eighth), (store_v, ninth)]
    );
    let t = body(&p, "t");
    let calls: Vec<usize> = (0..t.len())
        .filter(|&at| t[at].op == number(Op::Call8h))
        .collect();
    assert_eq!(calls.len(), 2, "{t:?}");
    // The ninth and tenth arguments are stored to the globals, last before the call.
    let first = calls[0];
    assert_eq!(
        [
            (t[first - 2].op, t[first - 2].b),
            (t[first - 1].op, t[first - 1].b)
        ],
        [(store_f, eighth), (store_v, ninth)]
    );
    // The struct's pieces are copied first, to the eighth slot and the two globals.
    let font = global(&p, "g1");
    let pieces: Vec<(i32, i32)> = t[first + 2..first + 5].iter().map(|s| (s.a, s.b)).collect();
    assert_eq!(pieces, [(font, 25), (font + 3, eighth), (font + 6, ninth)]);
}

// spec FTEF-19.83: a member named again in designated braces is already initialised
#[test]
fn a_member_named_twice_is_already_initialised() {
    let compiled = compile_fteqcc(
        "#pragma target fte\ntypedef struct { float x; float y; } pair_t;\n\
         var pair_t g = { .y = 1, .y = 2 };\n",
    );
    let Err(CompileError::Diagnostics(diagnostics)) = compiled else {
        panic!("it compiled");
    };
    assert!(
        diagnostics.iter().any(|d| d
            .diagnostic
            .message
            .ends_with(".y was already ininitialised")),
        "{diagnostics:?}"
    );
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

/// The record type of the global `name`, its save bit left out.
fn record_type(progs: &ProgsFile, name: &str) -> u32 {
    let def = progs
        .global_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .unwrap();
    def.type_bits & 0x7fff
}

// spec FTEF-19.84: a `__variant`, a truth value and an integer narrower than a word are written
// with their own type numbers, 13, 19 and 20, a `__variant` in three words and the others in one
#[test]
fn a_variant_a_truth_value_and_a_narrow_integer_have_their_own_records() {
    let progs = compile_fteqcc(
        "#pragma target fte\n__variant v;\n_Bool b;\n__bfloat bf;\n__int8 c;\n__uint16 h;\n\
         typedef __variant any;\nany w;\nfloat tail;\n",
    )
    .unwrap()
    .progs;
    let types = ["v", "b", "bf", "c", "h", "w"].map(|name| record_type(&progs, name));
    assert_eq!(types, [13, 19, 19, 20, 20, 13]);
    let offsets = ["v", "b", "bf", "c", "h", "w", "tail"].map(|name| global(&progs, name));
    let steps: Vec<i32> = offsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(steps, [3, 1, 1, 1, 1, 3]);
}

// spec FTEF-11.5: a store to a `__variant` is `OP_STORE_V` whatever the value, and a value
// read from one is stored by the target's type; a parameter and a local of it are three words
#[test]
fn a_variant_is_stored_whole_and_read_by_the_targets_type() {
    use qc_progs::Op::{StoreEnt, StoreF, StoreV};
    let progs = compile_fteqcc(
        "#pragma target fte\nfloat x;\nvector w;\nstring s;\nentity e;\nint i;\n\
         __variant v;\n__variant u;\n\
         void() f = { v = x; v = w; v = s; v = i; u = v; x = v; w = v; e = v; v = 0; };\n\
         void(__variant p, float q) g = { local __variant l; l = p; x = q; };\n",
    )
    .unwrap()
    .progs;
    let stores: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    let expected = numbers([
        StoreV, StoreV, StoreV, StoreV, StoreV, StoreF, StoreV, StoreEnt,
    ]);
    assert_eq!(stores.get(..8), Some(&expected[..]));
    // A constant 0 is stored from the zero vector's three words.
    let zero = body(&progs, "f")[8];
    assert_eq!(zero.op, numbers([StoreV])[0]);
    assert_eq!(zero.a, immediate_vector(&progs, [0.0; 3]));
    let g = function(&progs, "g");
    assert_eq!(g.parm_size[..2], [3, 1]);
    assert_eq!(g.locals, 7, "p, q and l");
}

// spec FTEF-2.13: a store to an 8- or 16-bit integer definition that folds into no statement is
// `OP_STORE_F`, through a typedef too, a 32-bit one's `OP_STORE_I`, a 64-bit one's
// `OP_STORE_I64`, and a double's a copy by its size: `OP_STORE_I64` where the target has it,
// from the 64-bit zero for a constant 0, and two `OP_STORE_F` where it has not
#[test]
fn each_width_is_stored_by_its_size() {
    use qc_progs::Op::{Call0, StoreF, StoreI, StoreI64};
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__int8 c;\n__uint16 h;\n__uint u;\n__int64 l;\n\
         __int64 m;\n__double d;\n__double k;\ntypedef __int8 small;\nsmall t;\n\
         void() f = { c = a; h = a; u = a; l = m; d = k; t = a; };\n",
    )
    .unwrap()
    .progs;
    let stores: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    let expected = numbers([StoreF, StoreF, StoreI, StoreI64, StoreI64, StoreF]);
    assert_eq!(stores.get(..6), Some(&expected[..]));
    // The standard target has no `OP_STORE_I64`: a double is two words, from a definition,
    // an immediate and a call's value alike.
    let standard = compile_fteqcc(
        "__double d;\n__double k;\n__double() g = { return k; };\n\
         void() f = { d = k; d = 2.5d; d = g(); };\n",
    )
    .unwrap()
    .progs;
    let copy = body(&standard, "f");
    let ops: Vec<u32> = copy.iter().map(|s| s.op).collect();
    let expected = numbers([StoreF, StoreF, StoreF, StoreF, Call0, StoreF, StoreF]);
    assert_eq!(ops.get(..7), Some(&expected[..]));
    let (d, k) = (global(&standard, "d"), global(&standard, "k"));
    assert_eq!((copy[0].a, copy[0].b), (k, d));
    assert_eq!((copy[1].a, copy[1].b), (k + 1, d + 1));
    assert_eq!(copy[3].a, copy[2].a + 1, "the immediate's second word");
    assert_eq!(
        (copy[5].a, copy[6].a),
        (1, 2),
        "the return global's two words"
    );
}

// spec FTEF-6.15, FTEF-2.13: a store to an 8- or 16-bit member packs its value into the
// member's word and is no copy by size: the word's other members keep their bits
#[test]
fn a_narrow_member_is_packed_not_copied() {
    let progs = compile_fteqcc(
        "#pragma target fte\ntypedef struct { __int8 c; __int8 d; float f; } nar_t;\n\
         nar_t ns;\nint ri;\nvoid() f = { ns.c = ri; };\n",
    )
    .unwrap()
    .progs;
    let store_f = numbers([qc_progs::Op::StoreF])[0];
    let statements = body(&progs, "f");
    assert!(
        statements.iter().all(|s| s.op != store_f),
        "no whole-word store: {statements:?}"
    );
}

// spec FTEF-9.25: a class's data member and virtual member function are entity fields the
// field table lists, a member given 0 is not, and a definition of a class type is written as an
// entity
#[test]
fn a_classes_fields_are_listed_and_its_objects_are_entities() {
    let progs = compile_fteqcc(
        "#pragma target fte\nentity self;\nentity() spawn = #14;\n\
         class base { float m; float z = 0; vector w; vector n = 0; virtual void() think;\n\
         virtual void() pure = 0; };\n\
         void() base::think = { m = m + z; w_x = m; n_x = m; };\n\
         base *bp;\ntypedef base *bptr;\nbptr tp;\n\
         void() f = { local base b; b = spawn(base); b.think(); bp = &b; };\n",
    )
    .unwrap()
    .progs;
    let fields: Vec<(String, u32)> = progs
        .field_defs
        .iter()
        .map(|d| (string(&progs, d.s_name), d.type_bits))
        .filter(|(name, _)| name.starts_with("base::"))
        .collect();
    let listed = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, ty)| *ty);
    assert_eq!(listed("base::__mm"), Some(2));
    assert_eq!(listed("base::__mw"), Some(3));
    assert_eq!(listed("base::__mw_x"), Some(2));
    assert_eq!(listed("base::__mthink"), Some(6));
    for given_0 in ["base::__mz", "base::__mn", "base::__mn_x", "base::__mpure"] {
        assert_eq!(listed(given_0), None, "{given_0}: {fields:?}");
    }
    assert_eq!(record_type(&progs, "b"), 4);
    assert_eq!(
        record_type(&progs, "bp"),
        7,
        "a pointer to a class is a pointer"
    );
    assert_eq!(record_type(&progs, "tp"), 7, "through a typedef too");
}

// spec FTEF-6.31: a struct stored to a definition is `OP_STORE_V` for each three words, then
// `OP_STORE_I64` for each two where the target has it, then `OP_STORE_F` for the rest
#[test]
fn a_struct_is_copied_by_threes_then_pairs_where_the_target_has_them() {
    use qc_progs::Op::{StoreF, StoreI64, StoreV};
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  typedef struct { vector a; vector b; float c; } seven;\n\
                  five g5;\nseven g7;\n\
                  void() f = { local five l5; local seven l7; l5 = g5; l7 = g7; };\n";
    let stores = |source: &str| -> Vec<u32> {
        let progs = compile_fteqcc(source).unwrap().progs;
        let mut ops: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
        ops.pop();
        ops
    };
    assert_eq!(
        stores(&format!("#pragma target fte\n{source}")),
        numbers([StoreV, StoreI64, StoreV, StoreV, StoreF])
    );
    assert_eq!(
        stores(source),
        numbers([StoreV, StoreF, StoreF, StoreV, StoreV, StoreF])
    );
}

/// A program with a struct, a sized array, a typedef, an enum and a class, each used.
const EVERY_CONSTRUCT: &str = "typedef struct { float a; vector b; } s_t;\n\
     enumflags { EA, EB };\ntypedef float num;\ns_t gs;\nfloat arr[4];\nnum n;\n\
     entity self;\nentity() spawn = #14;\n\
     class C { float m; virtual void() v; };\nvoid() C::v = { m = 1; };\n\
     void() f = { local C c; gs.a = EB; arr[1] = n; c = spawn(C); c.v(); };\n";

// spec FTEF-1.5: no construct chooses the progs format: a program of structs, arrays, typedefs,
// enums and classes is version 6 on the standard target and version 7 on an FTE one
#[test]
fn the_target_chooses_the_format_whatever_the_constructs() {
    let standard = compile_fteqcc(EVERY_CONSTRUCT).unwrap();
    assert_eq!(standard.progs.format, qc_progs::Format::V6);
    let fte = compile_fteqcc(&format!("#pragma target fte\n{EVERY_CONSTRUCT}")).unwrap();
    assert_eq!(fte.progs.format, qc_progs::Format::Fte16);
}

// spec FTEF-3.6: a typed literal is an immediate of its type's size holding its value: an
// integer one word, a 64-bit integer and a double two, a float one; `6i` and `6u` are one
// immediate, and so are `6` and `6.0f`
#[test]
fn a_typed_literal_is_an_immediate_of_its_size() {
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__uint u;\n__int64 l;\n__double d;\nfloat x;\nfloat y;\n\
         void() f = { a = 6i; u = 6u; a = 0x10i; l = 6l; d = 2.5d; x = 6; y = 6.0f; x = 0x10; };\n",
    )
    .unwrap()
    .progs;
    let stores = body(&progs, "f");
    let value = |at: usize, n: usize| words(&progs, stores[at].a, n);
    assert_eq!(value(0, 1), [6]);
    assert_eq!(stores[0].a, stores[1].a, "6i and 6u");
    assert_eq!(value(2, 1), [16]);
    assert_eq!(value(3, 2), [6, 0]);
    let bits = 2.5_f64.to_bits();
    let (low, high) = (bits & 0xffff_ffff, bits >> 32);
    assert_eq!(
        value(4, 2),
        [u32::try_from(low).unwrap(), u32::try_from(high).unwrap()]
    );
    assert_eq!(value(5, 1), [6.0_f32.to_bits()]);
    assert_eq!(stores[5].a, stores[6].a, "6 and 6.0f");
    assert_eq!(value(7, 1), [16.0_f32.to_bits()]);
}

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

// spec FTEF-5.5: an element at a constant index is its definition's word; at any other index a
// target with the opcodes converts and checks the index, stores by `OP_GLOBALADDRESS` and
// `OP_STOREP_*` and reads by `OP_LOADA_*`, and the standard target calls the array's functions
#[test]
fn an_element_is_a_word_or_an_indexed_store_and_fetch() {
    use qc_progs::Op::{Boundcheck, ConvFtoi, Globaladdress, LoadaF, StoreF, StorepF};
    let source = "void(string s) error = #10;\nfloat arr[4];\nfloat x;\nfloat i;\n\
                  void() f = { arr[2] = x; x = arr[1]; arr[i] = x; x = arr[i]; };\n";
    let progs = compile_fteqcc(&format!("#pragma target fte\n{source}"))
        .unwrap()
        .progs;
    let statements = body(&progs, "f");
    let arr = global(&progs, "arr");
    assert_eq!(statements[0].b, arr + 2);
    assert_eq!(statements[1].a, arr + 1);
    let ops: Vec<u32> = statements.iter().map(|s| s.op).collect();
    let expected = numbers([
        StoreF,
        StoreF,
        ConvFtoi,
        Boundcheck,
        Globaladdress,
        StorepF,
        ConvFtoi,
        Boundcheck,
        LoadaF,
    ]);
    assert_eq!(ops.get(..9), Some(&expected[..]));
    let standard = compile_fteqcc(source).unwrap().progs;
    let written: Vec<String> = standard
        .functions
        .iter()
        .map(|function| string(&standard, function.s_name))
        .collect();
    assert!(
        written.iter().any(|name| name == "ArrayGet*arr"),
        "{written:?}"
    );
    assert!(
        written.iter().any(|name| name == "ArraySet*arr"),
        "{written:?}"
    );
}

// spec FTEF-7.7: a typedef writes nothing: a program that names a type through one is the
// program that names the type itself
#[test]
fn a_typedef_writes_nothing() {
    let through = compile_fteqcc(
        "typedef float num;\ntypedef num *nump;\nnum x;\nvoid(num v) f = { x = v; };\n",
    )
    .unwrap()
    .progs;
    let plain = compile_fteqcc("float x;\nvoid(float v) f = { x = v; };\n")
        .unwrap()
        .progs;
    assert_eq!(through.statements, plain.statements);
    assert_eq!(through.globals, plain.globals);
    assert_eq!(through.global_defs, plain.global_defs);
    assert_eq!(through.functions, plain.functions);
}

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

/// The opcodes of `f`'s statements but its last, the `DONE`.
fn ops_of(source: &str) -> Vec<u32> {
    let progs = compile_fteqcc(source).unwrap().progs;
    let mut ops: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    ops.pop();
    ops
}

// spec FTE-14.9: a local's initialiser is stored three words at a time by `OP_STORE_V`, two
// left by `OP_STORE_I64`, which the standard target writes as `OP_STORE_FLD` of each, and one
// left by the local's own type
#[test]
fn a_locals_initialiser_is_stored_by_threes_a_pair_and_a_word() {
    use qc_progs::Op::{StoreF, StoreFld, StoreI64, StoreS, StoreV};
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  typedef struct { vector a; float b; } four;\n\
                  five g5;\nfour g4;\n__double k;\nstring s;\nfloat *gp;\n\
                  void() f = { local five l5 = g5; local four l4 = g4; local __double d = k;\n\
                  local string ls = s; local float *lp = gp; };\n";
    assert_eq!(
        ops_of(source),
        numbers([
            StoreV, StoreFld, StoreFld, StoreV, StoreF, StoreFld, StoreFld, StoreS, StoreF
        ])
    );
    assert_eq!(
        ops_of(&format!("#pragma target fte\n{source}")),
        numbers([StoreV, StoreI64, StoreV, StoreF, StoreI64, StoreS, StoreF])
    );
}

// spec FTE-14.10: a local struct's braces store each value to its member in turn, by the
// store of the member's type, in the members' order or the one a `.name =` gives; then each
// member no value was stored at is stored a zero, a union's other members not, and of an
// array member only its first element; a value of another type is cast to its member's, a
// float for a vector `'1 1 1'` times it or a vector constant, and an array member's braces are
// its elements', each braces of its own type. The opcodes are the pinned FTEQCC's for these
// bodies (`-Tid`), recorded on 2026-11-21
#[test]
fn a_local_structs_braces_store_each_member() {
    use qc_progs::Op::{AddF, Call0, MulF, MulFv, MulVf, StoreF, StoreFld, StoreS, StoreV};
    let progs = compile_fteqcc(
        "struct In { float x; float y; };\n\
         struct Out { float a; struct In in; vector v; float xs[2]; };\n\
         struct Pair { float a; vector b; string s; };\n\
         struct Two { float a; float b; };\n\
         union U { float a; float b; };\n\
         float() two = { return 2; };\n\
         void() d_two = { struct Two p = { 1, 2 }; };\n\
         void() d_mixed = { struct Pair p = { 1, '0 0 1', \"x\" }; };\n\
         void() d_designated = { struct Pair q = { .s = \"y\" }; };\n\
         void() d_values = { float n = 3; struct Two p = { n + 1, two() }; struct Two q = { 5 }; };\n\
         void() d_union = { union U u = { 3 }; };\n\
         void() d_nested = { float n = 9; struct Out o = { 1, { 2, 3 }, { 4, 5, n }, { 7, 8 } }; };\n\
         void() d_partial = { struct Out o = { 1 }; };\n\
         struct SA { float a[2]; float b; };\n\
         struct SV { vector v[2]; float c; };\n\
         void() d_exact = { struct SA s = { {1, 2}, 3 }; };\n\
         void() d_fewer = { struct SA s = { {1}, 3 }; };\n\
         void() d_vecs = { struct SV s = { { '1 2 3', {4, 5, 6} }, 7 }; };\n\
         void(vector v) d_wide = { struct Pair s = { 1, v * 2 }; };\n\
         void(float x) d_narrow = { struct Pair s = { 1, x * 2 }; };\n\
         void() d_lit = { struct Pair s = { 1, 2 }; };\n\
         void(float x) d_name = { struct Pair s = { 1, x }; };\n\
         void() d_short = { struct Pair s = { 1, {1, 2} }; };\n\
         void(float x) d_vl = { vector v = { x + 1, 2, 3 }; };\n\
         void(float x) d_vm = { struct Pair p = { 1, { x * 2, 5, 6 }, \"q\" }; };\n\
         void(float x) d_vs = { vector v = { x, 2 }; };\n\
         void() d_const = { const struct Pair p = { 1, '0 0 1', \"x\" }; };\n",
    )
    .unwrap()
    .progs;
    let ops = |name: &str| -> Vec<u32> {
        let mut ops: Vec<u32> = body(&progs, name).iter().map(|s| s.op).collect();
        ops.pop();
        ops
    };
    assert_eq!(ops("d_two"), numbers([StoreF, StoreF]));
    assert_eq!(ops("d_mixed"), numbers([StoreF, StoreV, StoreS]));
    assert_eq!(ops("d_designated"), numbers([StoreS, StoreF, StoreV]));
    assert_eq!(
        ops("d_values"),
        numbers([StoreF, AddF, Call0, StoreF, StoreF, StoreF])
    );
    assert_eq!(ops("d_union"), numbers([StoreF]));
    assert_eq!(ops("d_nested"), numbers([StoreF; 9]));
    assert_eq!(
        ops("d_partial"),
        numbers([StoreF, StoreFld, StoreFld, StoreV, StoreF])
    );
    // An array member's braces, as many as its elements or fewer, the rest not filled.
    assert_eq!(ops("d_exact"), numbers([StoreF, StoreF, StoreF]));
    assert_eq!(ops("d_fewer"), numbers([StoreF, StoreF]));
    // Each element of an array of vectors, a value or its own braces of three floats.
    assert_eq!(
        ops("d_vecs"),
        numbers([StoreV, StoreF, StoreF, StoreF, StoreF])
    );
    // The member's own type folded into it; a float cast to a vector member, then folded.
    assert_eq!(ops("d_wide"), numbers([StoreF, MulVf, StoreS]));
    assert_eq!(ops("d_narrow"), numbers([StoreF, MulF, MulFv, StoreS]));
    assert_eq!(ops("d_lit"), numbers([StoreF, StoreV, StoreS]));
    assert_eq!(ops("d_name"), numbers([StoreF, MulFv, StoreS]));
    // A vector's braces of fewer than three floats store those, and fill no other word.
    assert_eq!(ops("d_short"), numbers([StoreF, StoreF, StoreF, StoreS]));
    // A vector's braces, a local's or a member's, each value folded into what made it.
    assert_eq!(ops("d_vl"), numbers([AddF, StoreF, StoreF]));
    assert_eq!(ops("d_vm"), numbers([StoreF, MulF, StoreF, StoreF, StoreS]));
    assert_eq!(ops("d_vs"), numbers([StoreF, StoreF]));
    let vl = body(&progs, "d_vl");
    assert_eq!((vl[1].b, vl[2].b), (vl[0].c + 1, vl[0].c + 2));
    // A `const` local's braces are its value at compile time: no statement.
    assert_eq!(ops("d_const"), Vec::<u32>::new());
    // Each value goes to its member's own words.
    let p = body(&progs, "d_two");
    assert_eq!(p[1].b, p[0].b + 1);
    let mixed = body(&progs, "d_mixed");
    assert_eq!((mixed[1].b, mixed[2].b), (mixed[0].b + 1, mixed[0].b + 4));
    let named = body(&progs, "d_designated");
    assert_eq!((named[1].b, named[2].b), (named[0].b - 4, named[0].b - 3));
    let nested = body(&progs, "d_nested");
    let first = nested[1].b;
    let stored: Vec<i32> = nested[1..9].iter().map(|s| s.b).collect();
    assert_eq!(stored, (first..first + 8).collect::<Vec<i32>>());
    // The sum is folded into the member, and the call's value stored from the return global.
    let values = body(&progs, "d_values");
    assert_eq!(values[1].c + 1, values[3].b);
}

// spec FTE-14.10: braces of a struct with a member that starts at no word, a bitfield, are not
// followed and are refused, not stored to the wrong members; nor are designated and positional
// parts mixed
#[test]
fn braces_the_model_cannot_place_are_refused() {
    for body in [
        "struct Bits { float a; int b:4; float c; };\nvoid() f = { struct Bits p = { 1, 2 }; };\n",
        "struct P { float a; string s; };\nvoid() f = { struct P p = { 1, .s = \"y\" }; };\n",
    ] {
        assert!(compile_fteqcc(body).is_err(), "{body}");
    }
}

// spec FTEF-18.7: `return = e;` stores the value to the `ret*` local, by the store of the
// return type or folded into the statement that made it, and does not return; a bare
// `return;` and the body's end then return the local (FTE-18.10). The opcodes are the pinned
// FTEQCC's for these bodies (`-Tid`), recorded on 2026-11-21
// spec FTEF-34.1: `return = e;` stores a value of another type with no cast
#[test]
fn return_equals_stores_the_value_the_function_returns() {
    use qc_progs::Op::{AddF, MulF, Return, StoreEnt, StoreF, StoreS, StoreV};
    let progs = compile_fteqcc(
        "entity world;\n\
         float(float x) d_pick = { return = 4; return; };\n\
         float() d_str = { local string s; s = \"a\"; return = s; };\n\
         float() d_wide = { local vector v; v = '1 2 3'; return = v; };\n\
         vector() d_narrow = { local float f; f = 2; return = f; };\n\
         float() d_ent = { local entity e; e = world; return = e; return; };\n\
         float(float x) d_end = { return = x + 1; };\n\
         vector() d_vec = { return = '1 2 3'; return; };\n\
         float(float x) d_twice = { return = 1; if (x) return = x * 2; };\n\
         float(float x) d_early = { return = 1; if (x) return 9; };\n\
         struct T3 { float a; float b; float c; };\nT3 gt;\n\
         T3() d_struct = { local T3 t; t = gt; return = t; };\n",
    )
    .unwrap()
    .progs;
    let ops = |name: &str| -> Vec<u32> {
        let mut ops: Vec<u32> = body(&progs, name).iter().map(|s| s.op).collect();
        ops.pop();
        ops
    };
    assert_eq!(ops("d_pick"), numbers([StoreF, Return, Return]));
    assert_eq!(ops("d_end"), numbers([AddF, Return]));
    assert_eq!(ops("d_vec"), numbers([StoreV, Return, Return]));
    // FTEF-34.1: a value of another type is stored with no cast, by the return type's store.
    assert_eq!(ops("d_str"), numbers([StoreS, StoreF, Return]));
    assert_eq!(ops("d_wide"), numbers([StoreV, StoreF, Return]));
    assert_eq!(ops("d_narrow"), numbers([StoreF, StoreV, Return]));
    assert_eq!(ops("d_ent"), numbers([StoreEnt, StoreF, Return, Return]));
    // A struct is stored whole, by its size's store.
    assert_eq!(ops("d_struct"), numbers([StoreV, StoreV, Return]));
    let if_not = u32::from(Opcode::IfNot as u16);
    let [store, mul, ret] = numbers([StoreF, MulF, Return])[..] else {
        panic!("three opcodes");
    };
    assert_eq!(ops("d_twice"), [store, if_not, mul, ret]);
    assert_eq!(ops("d_early"), [store, if_not, ret, ret]);
    // The store's target is what both returns return, and the folded sum's result too.
    let pick = body(&progs, "d_pick");
    assert_eq!((pick[1].a, pick[2].a), (pick[0].b, pick[0].b));
    let end = body(&progs, "d_end");
    assert_eq!(end[1].a, end[0].c);
    // An early `return e;` returns its own value, the end the local.
    let early = body(&progs, "d_early");
    assert_ne!(early[2].a, early[0].b);
    assert_eq!(early[3].a, early[0].b);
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

// spec FTEF-29.21: a number stored to a truth value is compared with zero by the cast and
// again by the store, a truth value among them; a constant is folded, and a truth value read
// is stored as its parent
#[test]
fn a_store_to_a_truth_value_compares_twice() {
    use qc_progs::Op::{ConvFtoi, NeF, NeI, StoreI};
    assert_eq!(
        ops_of(
            "#pragma target fte\nint a;\nfloat x;\n_Bool b;\n_Bool c;\n\
             void() f = { b = a; b = x; b = c; b = 1i; b = 0; a = b; };\n"
        ),
        numbers([
            NeI, NeI, NeF, ConvFtoi, NeI, NeI, NeI, StoreI, StoreI, StoreI
        ])
    );
    let standard =
        compile_fteqcc("float x;\n__bfloat t;\n__bfloat u;\nvoid() f = { t = x; t = u; };\n")
            .unwrap()
            .progs;
    let statements = body(&standard, "f");
    let ne = numbers([NeF])[0];
    assert!(statements[..4].iter().all(|s| s.op == ne), "{statements:?}");
    let t = global(&standard, "t");
    assert_eq!((statements[1].a, statements[1].c), (statements[0].c, t));
    assert_eq!((statements[3].a, statements[3].c), (statements[2].c, t));
}

// spec FTEF-6.31: a struct stored to an element at a constant index, and one read from it, is
// the copy to a definition's words
#[test]
fn a_struct_is_copied_to_and_from_an_element_at_a_constant_index() {
    use qc_progs::Op::{StoreF, StoreI64, StoreV};
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  five g;\nfive arr[3];\nvoid() f = { arr[1] = g; g = arr[2]; };\n";
    assert_eq!(
        ops_of(&format!("#pragma target fte\n{source}")),
        numbers([StoreV, StoreI64, StoreV, StoreI64])
    );
    assert_eq!(
        ops_of(source),
        numbers([StoreV, StoreF, StoreF, StoreV, StoreF, StoreF])
    );
    let progs = compile_fteqcc(source).unwrap().progs;
    let (g, arr) = (global(&progs, "g"), global(&progs, "arr"));
    let statements = body(&progs, "f");
    assert_eq!((statements[0].a, statements[0].b), (g, arr + 5));
    assert_eq!((statements[2].a, statements[2].b), (g + 4, arr + 9));
    assert_eq!((statements[3].a, statements[3].b), (arr + 10, g));
}

// spec FTEF-3.6: immediates of one size share one table by their bits whatever their types, and
// one is written with the type that first made it: `7u` then `7i` are one immediate written
// unsigned, a 64-bit literal of either sign one, and the float 0 the integer 0's
#[test]
fn immediates_are_shared_by_size_and_bits() {
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__uint u;\n__int64 l;\n__uint64 ul;\nfloat x;\n\
         void() f = { u = 7u; a = 7i; a = 6i; u = 6u; l = 6l; ul = 6ul; a = 0i; x = 0; };\n",
    )
    .unwrap()
    .progs;
    let stores = body(&progs, "f");
    let source = |at: usize| stores[at].a;
    assert_eq!(source(0), source(1), "7u and 7i");
    assert_eq!(source(2), source(3), "6i and 6u");
    assert_eq!(source(4), source(5), "6l and 6ul");
    assert_eq!(source(6), source(7), "0i and 0");
    let type_at = |ofs: i32| {
        let def = progs
            .global_defs
            .iter()
            .find(|d| i32::try_from(d.ofs).ok() == Some(ofs))
            .unwrap();
        def.type_bits & 0x7fff
    };
    let types = [source(0), source(2), source(4), source(6)].map(type_at);
    assert_eq!(types, [9, 8, 10, 8], "each written as its first use");
}

// spec FTEF-6.18, FTEF-31.20: a struct stored through a pointer, or through an array's address
// at an index that is no constant, is `OP_STOREP_V` of its first three words and `OP_STOREP_I`
// of each word after, at the word's index: the word itself with no index, else `OP_ADD_I` of
// the index and the word
// spec FTEF-6.14, FTEF-31.19: one read through a pointer is `OP_LOADP_V` and `OP_LOADP_I` of
// each word after, and one read from an array `OP_LOADA_V` and `OP_LOADA_I64`, into a block
// that is then copied
#[test]
fn a_struct_is_stored_and_read_word_by_word_through_an_address() {
    use qc_progs::Op::{
        AddI, Boundcheck, Globaladdress, LoadaI64, LoadaV, LoadpI, LoadpV, MulI, StoreI64, StoreV,
        StorepI, StorepV,
    };
    let of = |statement: &str| {
        ops_of(&format!(
            "#pragma target fte\ntypedef struct {{ float a; vector b; int c; }} w_t;\n\
             w_t g;\nw_t arr[3];\nw_t *p;\nint i;\nvoid() f = {{ {statement} }};\n"
        ))
    };
    assert_eq!(of("*p = g;"), numbers([StorepV, StorepI, StorepI]));
    assert_eq!(
        of("p[i] = g;"),
        numbers([MulI, StorepV, AddI, StorepI, AddI, StorepI])
    );
    assert_eq!(
        of("arr[i] = g;"),
        numbers([
            Boundcheck,
            MulI,
            Globaladdress,
            StorepV,
            AddI,
            StorepI,
            AddI,
            StorepI
        ])
    );
    assert_eq!(
        of("g = *p;"),
        numbers([LoadpV, LoadpI, LoadpI, StoreV, StoreI64])
    );
    assert_eq!(
        of("g = p[i];"),
        numbers([MulI, LoadpV, AddI, LoadpI, AddI, LoadpI, StoreV, StoreI64])
    );
    assert_eq!(
        of("g = arr[i];"),
        numbers([Boundcheck, MulI, LoadaV, LoadaI64, StoreV, StoreI64])
    );
}

// spec FTEF-32.25, FTEF-19.78: on the standard target a struct of more than a vector's words
// stored to an element at an index that is no constant is the array's setter's argument in
// pieces, a slot each from the second, stored before the index, and the call counts the slots
#[test]
fn a_wide_struct_is_the_setters_argument_in_pieces() {
    let progs = compile_fteqcc(
        "void(string s) error = #10;\ntypedef struct { float a; vector b; } w_t;\n\
         w_t g;\nw_t arr[3];\nfloat i;\nvoid() f = { arr[i] = g; };\n",
    )
    .unwrap()
    .progs;
    let g = global(&progs, "g");
    let t = body(&progs, "f");
    assert_eq!(
        t[0].op,
        u32::from(MulF.number()),
        "the index scaled by the words"
    );
    assert_eq!(t[1], st(StoreV, g, 7, 0));
    assert_eq!(t[2], st(StoreF, g + 3, 10, 0));
    assert_eq!(t[3], st(StoreF, t[0].c, 4, 0));
    assert_eq!(t[4].op, u32::from(Opcode::Call3.number()));
    assert_eq!(t[4].a, global(&progs, "ArraySet*arr"));
}

// spec FTE-14.9: each element of a local array's initialiser is stored as a local's initialiser
// is: a double's or a 64-bit integer's by `OP_STORE_FLD` of each word on the standard target
#[test]
fn an_array_initialisers_elements_are_stored_as_initialisers() {
    use qc_progs::Op::{StoreF, StoreFld, StoreI64};
    let source = "__double k;\nfloat x;\n\
                  void() f = { local __double da[2] = {k, k}; local float fa[2] = {x, x}; };\n";
    assert_eq!(
        ops_of(source),
        numbers([StoreFld, StoreFld, StoreFld, StoreFld, StoreF, StoreF])
    );
    assert_eq!(
        ops_of(&format!("#pragma target fte\n{source}")),
        numbers([StoreI64, StoreI64, StoreF, StoreF])
    );
}

// spec FTEF-32.27: an argument is stored to its slot by its size: `OP_STORE_V` for three words,
// for two `OP_STORE_I64` or else `OP_STORE_V`, `OP_STORE_F` for one; one of more than a
// vector's words is stored first, in pieces, each to its word of its slot
#[test]
fn an_argument_is_stored_by_its_size() {
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  typedef struct { float a; float b; } two;\n\
                  __double k;\nfive g5;\ntwo g2;\nfloat x;\n\
                  void(__double p, five q, two r, float s) take = { x = s; };\n\
                  void() f = { take(k, g5, g2, x); };\n";
    let progs = compile_fteqcc(source).unwrap().progs;
    let (k, g5, g2, x) = (
        global(&progs, "k"),
        global(&progs, "g5"),
        global(&progs, "g2"),
        global(&progs, "x"),
    );
    let t = body(&progs, "f");
    assert_eq!(
        t[..6],
        [
            st(StoreV, g5, 7, 0),
            st(StoreF, g5 + 3, 10, 0),
            st(StoreF, g5 + 4, 11, 0),
            st(StoreV, k, 4, 0),
            st(StoreV, g2, 13, 0),
            st(StoreF, x, 16, 0),
        ]
    );
    assert_eq!(
        t[6].op,
        u32::from(Opcode::Call5.number()),
        "the call counts the slots"
    );
    let fte = compile_fteqcc(&format!("#pragma target fte\n{source}"))
        .unwrap()
        .progs;
    // Where the target has `OP_STORE_I64`, the struct of two words is stored by it.
    let store_i64 = numbers([qc_progs::Op::StoreI64])[0];
    let g2 = global(&fte, "g2");
    let pair = body(&fte, "f").into_iter().find(|s| s.a == g2).unwrap();
    assert_eq!(pair.op, store_i64);
}

// spec FTEF-32.27, FTEF-32.24: an `__out` parameter of two words is stored to its slot's two
// words where the function returns, and back from them after the call
#[test]
fn an_out_parameter_of_two_words_uses_its_slots_words() {
    let progs = compile_fteqcc(
        "__double k;\n__double d;\nvoid(__out __double p) o = { p = k; };\n\
         void() f = { o(d); };\n",
    )
    .unwrap()
    .progs;
    let o = body(&progs, "o");
    assert_eq!((o[2].op, o[2].b), (u32::from(StoreF.number()), 4));
    assert_eq!((o[3].op, o[3].b), (u32::from(StoreF.number()), 5));
    assert_eq!(o[3].a, o[2].a + 1);
    let d = global(&progs, "d");
    let f = body(&progs, "f");
    assert_eq!(f[1], st(StoreF, 4, d, 0));
    assert_eq!(f[2], st(StoreF, 5, d + 1, 0));
}

// spec FTEF-32.27, FTEF-19.78: a struct of two words stored to an element at an index that is
// no constant on the standard target is the setter's second argument, one `OP_STORE_V`
#[test]
fn a_struct_of_two_words_is_the_setters_argument() {
    let progs = compile_fteqcc(
        "void(string s) error = #10;\ntypedef struct { float a; float b; } two;\n\
         two g;\ntwo arr[3];\nfloat i;\nvoid() f = { arr[i] = g; };\n",
    )
    .unwrap()
    .progs;
    let t = body(&progs, "f");
    let stores: Vec<&Statement> = t.iter().filter(|s| s.b == 7).collect();
    assert_eq!(stores.len(), 1);
    assert_eq!(*stores[0], st(StoreV, global(&progs, "g"), 7, 0));
    assert!(t.iter().any(|s| s.op == u32::from(Call2.number())));
}

// spec FTE-14.9, FTEF-32.15: a local array of vectors' braces are its elements', each stored
// by `OP_STORE_V`, however many there are; a vector's own are its components'
#[test]
fn an_array_of_vectors_is_initialised_an_element_at_a_time() {
    let progs = compile_fteqcc(
        "vector w;\nvector u;\n\
         void() f = { local vector va[2] = {w, u}; local vector vb[3] = {w, u, w}; };\n",
    )
    .unwrap()
    .progs;
    let (w, u) = (global(&progs, "w"), global(&progs, "u"));
    let t = body(&progs, "f");
    let sources: Vec<i32> = t[..5].iter().map(|s| s.a).collect();
    assert_eq!(sources, [w, u, w, u, w]);
    assert!(t[..5].iter().all(|s| s.op == u32::from(StoreV.number())));
    assert_eq!(t[1].b, t[0].b + 3);
}

/// The opcodes of `f`'s body in `source`, its `DONE` left out, each by its FTEQCC name.
fn names_of(source: &str) -> Vec<&'static str> {
    ops_of(source)
        .into_iter()
        .map(|op| {
            qc_progs::Op::ALL
                .iter()
                .find(|known| u32::try_from(known.number()).unwrap() == op)
                .map_or("?", |known| known.name())
        })
        .collect()
}

// spec FTEF-30.19: where the target has `OP_IFNOT_F` a float's condition jumps by it and by
// `OP_IF_F`, a `NOT_F` it shortens an `OP_IF_F`; a truth value's, a string's and an entity's
// jump as integers
#[test]
fn a_float_condition_jumps_by_the_float_jumps_where_the_target_has_them() {
    let fte = "#pragma target fte\nfloat c, x;\nstring s;\nentity e;\n";
    let of = |body: &str| names_of(&format!("{fte}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (c) x = 1;"), ["IFNOT_F", "STORE_F"]);
    assert_eq!(of("if (!c) x = 1;"), ["IF_F", "STORE_F"]);
    assert_eq!(of("do { x = 1; } while (c);"), ["STORE_F", "IF_F"]);
    assert_eq!(of("do { x = 1; } while (!c);"), ["STORE_F", "NOT_F", "IF"]);
    assert_eq!(of("if (c == 2) x = 1;"), ["EQ_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (c && x) x = 1;"), ["AND_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (s) x = 1;"), ["IFNOT", "STORE_F"]);
    assert_eq!(of("if (!e) x = 1;"), ["IF", "STORE_F"]);
    assert_eq!(of("if (c & 1) x = 1;"), ["BITAND", "IFNOT_F", "STORE_F"]);
    // The standard target has neither jump.
    let id = names_of("float c, x;\nvoid() f = { if (c) x = 1; if (!c) x = 2; };\n");
    assert_eq!(id, ["IFNOT", "STORE_F", "IF", "STORE_F"]);
}

// spec FTEF-30.19, FTEF-21.27: under `iffloat` and `ifstring` a target without the float's and
// the string's jumps compares the value with 0 by `OP_NE_F` or `OP_NE_S` and jumps on that as an
// integer; a `NOT_F` the float's jump shortened is compared too, a `NOT_S` kept
#[test]
fn a_jump_the_target_lacks_is_a_comparison_with_zero() {
    let flags =
        "#pragma flag enable iffloat\n#pragma flag enable ifstring\nfloat c, x;\nstring s;\n";
    let of = |body: &str| names_of(&format!("{flags}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (c) x = 1;"), ["NE_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (!c) x = 1;"), ["IF", "STORE_F"]);
    assert_eq!(of("do { x = 1; } while (c);"), ["STORE_F", "NE_F", "IF"]);
    assert_eq!(of("if (s) x = 1;"), ["NE_S", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (!s) x = 1;"), ["NOT_S", "IFNOT", "STORE_F"]);
    // The comparison is with the float 0, the string's too.
    let progs = fte_progs(&format!(
        "{flags}void() f = {{ if (s) x = 1; if (c) x = 2; }};\n"
    ));
    let t = body(&progs, "f");
    assert_eq!(t[0].b, t[3].b);
    // With the target's jumps a string's is `OP_IFNOT_S` and its `NOT_S` is kept.
    let fte = "#pragma target fte\n#pragma flag enable ifstring\nfloat x;\nstring s;\n";
    let of = |body: &str| names_of(&format!("{fte}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (s) x = 1;"), ["IFNOTS", "STORE_F"]);
    assert_eq!(of("if (!s) x = 1;"), ["NOT_S", "IFNOT", "STORE_F"]);
}

// spec FTEF-30.20: the last arm of `?:` is stored by its type as an assignment is, a type
// copied by its size by its pieces: a `__variant`'s by `OP_STORE_V`, a struct's of two words by
// `OP_STORE_I64` where the target has it
#[test]
fn the_last_arm_of_a_ternary_is_stored_as_an_assignment_is() {
    let variant = names_of("__variant v1, v2, r;\nfloat c;\nvoid() f = { r = c ? v1 : v2; };\n");
    assert_eq!(variant, ["IFNOT", "STORE_V", "GOTO", "STORE_V", "STORE_V"]);
    let two = names_of(
        "#pragma target fte\ntypedef struct { float a; float b; } two;\ntwo v1, v2, r;\n\
         float c;\nvoid() f = { r = c ? v1 : v2; };\n",
    );
    assert_eq!(
        two,
        ["IFNOT_F", "STORE_I64", "GOTO", "STORE_I64", "STORE_I64"]
    );
    let progs = fte_progs(
        "#pragma target fte\ntypedef struct { float a; float b; } two;\ntwo v1, v2, r;\n\
         float c;\nvoid() f = { r = c ? v1 : v2; };\n",
    );
    let t = body(&progs, "f");
    assert_eq!(
        (t[1].a, t[3].a),
        (global(&progs, "v1"), global(&progs, "v2"))
    );
    assert_eq!(t[1].b, t[3].b);
    assert_eq!((t[4].a, t[4].b), (t[1].b, global(&progs, "r")));
}

// spec FTEF-6.32: arithmetic on a pointer to a `__variant` is in its three words, as for any
// type by the words of its layout: an integer added is multiplied by 3 and a difference divided
#[test]
fn a_pointer_to_a_variant_steps_three_words() {
    let source = "#pragma target fte\n__variant *p, *q;\nint n;\n";
    let of = |body: &str| names_of(&format!("{source}void() f = {{ {body} }};\n"));
    assert_eq!(of("p += n;"), ["MUL_I", "ADD_PIW"]);
    assert_eq!(of("n = p - q;"), ["SUB_I", "DIV_I"]);
    let progs = fte_progs(&format!("{source}void() f = {{ p += n; }};\n"));
    let t = body(&progs, "f");
    assert_eq!(words(&progs, t[0].b, 1), [3]);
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

// spec FTEF-29.21: a truth type named by a typedef is the truth type, so a store to it compares
// as a store to `_Bool` does
#[test]
fn a_typedef_of_a_truth_type_is_stored_as_the_truth_type() {
    let body = "void() f = { b = a; b = x; if (b) x = 1; };\n";
    let named = ops_of(&format!(
        "#pragma target fte\ntypedef _Bool flag;\nflag b;\nint a;\nfloat x;\n{body}"
    ));
    let plain = ops_of(&format!(
        "#pragma target fte\n_Bool b;\nint a;\nfloat x;\n{body}"
    ));
    assert_eq!(named, plain);
    assert_eq!(
        names_of(&format!(
            "#pragma target fte\n_Bool b;\nint a;\nfloat x;\n{body}"
        ))[0],
        "NE_I"
    );
}

// spec FTEF-32.34: a `__variant` called in a body is an ordinary call of its arguments as they
// are, its value a variant read from `RETURN`; the opcodes are the pinned FTEQCC's (`-Tfte`).
// spec FTEF-24.19: a variant field is loaded by `OP_LOAD_FLD`.
#[test]
fn a_variant_is_called_as_a_function_of_any_arguments() {
    let p = fte_progs(
        "#pragma target fte\nvoid end_sys_globals;\n.__variant fv; entity e; float g; \
         __variant v; vector w;\n\
         void() t = { v(1, 2); g = v(3); w = v(g); e.fv(1); v = e.fv; g = e.fv(w); \
         w = e.fv(); };\n",
    );
    assert_eq!(
        names_in(&p, "t"),
        [
            "CALL2H",
            "CALL1H",
            "STORE_F",
            "CALL1H",
            "STORE_V",
            "LOADF_FLD",
            "CALL1H",
            "LOADF_FLD",
            "LOADF_FLD",
            "CALL1H",
            "STORE_F",
            "LOADF_FLD",
            "CALL0",
            "STORE_V"
        ]
    );
}

/// The opcodes of the function `name` in `progs`, its `DONE` left out, by their FTEQCC names.
pub(super) fn names_in(progs: &ProgsFile, name: &str) -> Vec<&'static str> {
    let mut ops: Vec<u32> = body(progs, name).iter().map(|s| s.op).collect();
    ops.pop();
    ops.into_iter()
        .map(|op| {
            qc_progs::Op::ALL
                .iter()
                .find(|known| u32::try_from(known.number()).unwrap() == op)
                .map_or("?", |known| known.name())
        })
        .collect()
}

const CLASS_HEADER: &str = "#pragma target fte\nentity self;\nvoid end_sys_globals;\n\
    .float modelindex;\nvoid end_sys_fields;\nfloat x;\n";

// spec FTEF-9.26: in a class's function a virtual method named bare, or through `self`, is
// called with `self` kept, stored to itself and restored; through the keyword `this` with
// nothing kept, until the function has read a member; a nonvirtual one is a plain call
#[test]
fn a_method_named_bare_keeps_and_restores_self() {
    let class = "class base { float m; virtual void() Init; nonvirtual void() Plain; \
                 virtual void() Run; };\nvoid base::Init(void) { m = 1; }\n\
                 void base::Plain(void) { m = 2; }\n";
    let of = |run: &str| {
        let progs = fte_progs(&format!(
            "{CLASS_HEADER}{class}void base::Run(void) {{ {run} }}\n"
        ));
        (names_in(&progs, "base::Run"), progs)
    };
    let kept = ["LOADF_FNC", "STORE_ENT", "STORE_ENT", "CALL0", "STORE_ENT"];
    let (bare, progs) = of("Init();");
    assert_eq!(bare, kept);
    let t = body(&progs, "base::Run");
    let this = global(&progs, "self");
    // `oself = self; self = self; ...; self = oself`.
    assert_eq!((t[1].a, t[2].a, t[2].b), (this, this, this));
    assert_eq!((t[4].a, t[4].b), (t[1].b, this));
    assert_eq!(of("self.Init();").0, kept);
    assert_eq!(of("this.Init();").0, ["LOADF_FNC", "CALL0"]);
    assert_eq!(of("Plain(); this.Plain();").0, ["CALL0", "CALL0"]);
    // After a member is read the name `this` is the alias it was read through.
    let after = of("x = m; this.Init();").0;
    assert_eq!(after[..1], ["LOADF_F"]);
    assert_eq!(after[1..], kept);
}

// spec FTEF-9.27: the function table stores each class's function fields from the root down
// in declaration order: a member a class below declares again by each class in turn, one
// declared twice twice; then each constructor is called, a virtual one too
#[test]
fn a_spawn_function_stores_each_classs_fields_in_turn() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}class base {{ float m; virtual void() Init; virtual void() Respawn; \
         void() base; virtual void() Init; }};\nvoid base::Init(void) {{ m = 1; }}\n\
         void base::Respawn(void) {{ m = 2; }}\nvoid base::base(void) {{ m = 3; }}\n\
         class kid : base {{ float k; virtual void() Init; virtual void() Extra; \
         virtual void() kid; }};\nvoid kid::Init(void) {{ k = 1; }}\n\
         void kid::Extra(void) {{ k = 2; }}\nvoid kid::kid(void) {{ k = 3; }}\n"
    ));
    let stored = |name: &str| -> Vec<String> {
        body(&progs, name)
            .iter()
            .filter(|s| {
                s.op == u32::from(Opcode::StorepFnc.number())
                    || s.op == u32::from(Opcode::Call0.number())
            })
            .map(|s| {
                progs
                    .global_defs
                    .iter()
                    .find(|d| i64::from(d.ofs) == i64::from(s.a))
                    .map(|d| string(&progs, d.s_name))
                    .unwrap()
            })
            .collect()
    };
    assert_eq!(
        stored("spawnfunc_base"),
        ["base::Init", "base::Respawn", "base::Init", "base::base"]
    );
    assert_eq!(
        stored("spawnfunc_kid"),
        [
            "base::Init",
            "base::Respawn",
            "base::Init",
            "kid::Init",
            "kid::Extra",
            "kid::kid",
            "kid::kid",
            "base::base"
        ]
    );
    // Each override is stored to the field its parent's function was.
    let t = body(&progs, "spawnfunc_kid");
    assert_eq!(t[0].b, t[6].b);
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

// spec FTEF-6.44: a byte or a 16-bit integer stored or read through a pointer is the body's own
// statements, the store at the index or none, as the pinned FTEQCC writes them
#[test]
fn narrow_values_are_stored_and_read_through_a_pointer() {
    let head = "#pragma target fte\n__int8 *bp; __int16 *hp; int i; float f;\n";
    let p = fte_progs(&format!(
        "{head}void() main = {{ *bp = i; bp[i] = 3; f = bp[i]; bp[i] += 1; }};\n"
    ));
    assert_eq!(
        names_in(&p, "main"),
        [
            "STOREP_I8",
            "STOREP_I8",
            "LOADP_U8",
            "LSHIFT_I",
            "RSHIFT_I",
            "CONV_IF",
            "LOADP_U8",
            "LSHIFT_I",
            "RSHIFT_I",
            "ADD_IF",
            "CONV_FI",
            "STOREP_I8"
        ]
    );
    let statements = body(&p, "main");
    let (bp, i) = (global(&p, "bp"), global(&p, "i"));
    assert_eq!(
        [statements[0].a, statements[0].b, statements[0].c],
        [i, bp, 0]
    );
    assert_eq!([statements[1].b, statements[1].c], [bp, i]);
    assert_eq!([statements[2].a, statements[2].b], [bp, i]);
    assert_eq!([statements[11].b, statements[11].c], [bp, i]);
    // A 16-bit store the FTE target has no opcode for: the word read through the pointer at
    // the index's word, masked, and stored back there.
    let p = fte_progs(&format!("{head}void() main = {{ hp[i] = f; }};\n"));
    assert_eq!(
        names_in(&p, "main"),
        [
            "CONV_FI", "BITAND_I", "RSHIFT_I", "LOADP_I", "MUL_I", "BITAND_I", "LSHIFT_I",
            "LSHIFT_I", "SUB_I", "BITAND_I", "BITOR_I", "STOREP_I"
        ]
    );
    let statements = body(&p, "main");
    let hp = global(&p, "hp");
    assert_eq!([statements[3].a, statements[3].b], [hp, statements[2].c]);
    assert_eq!([statements[11].b, statements[11].c], [hp, statements[2].c]);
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

// spec FTEF-32.28: a field argument of another type than its parameter's is loaded by its own
// type's opcode where it is written, a class's member passed as an `entity` by `OP_LOAD_ENT`;
// one of the parameter's type is loaded by size into the slot
#[test]
fn a_field_argument_of_another_type_is_loaded_by_its_own_type() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}void(float a, float b, entity c) take = #2;\n\
         class base {{ base peer; entity plain; virtual void() Run; }};\n\
         void base::Run(void) {{ take(1, 2, peer); take(1, 2, plain); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "base::Run"),
        ["LOADF_ENT", "CALL3H", "LOADF_F", "CALL3H"]
    );
}

// spec FTEF-32.28: the program's `ftoi` stands for `OP_CONV_FTOI` only where the target has no
// such opcode
#[test]
fn ftoi_is_called_only_without_the_conversion_opcode() {
    let source = "int(float f) ftoi = #1;\nvoid(float a, float b, int c) take = #2;\n\
                  class base { float m; virtual void() Run; };\n\
                  void base::Run(void) { take(1, 2, m); }\n";
    let fte = fte_progs(&format!("{CLASS_HEADER}{source}"));
    assert_eq!(
        names_in(&fte, "base::Run"),
        ["LOADF_F", "CONV_FI", "CALL3H"]
    );
}

// spec FTEF-31.33: a member array's element at an index no constant is the field
// `OP_LOADA_FLD` loads, after the index is checked and scaled, read or stored by the held
// type's opcode; a vector element's component adds its word to the index before the one load
#[test]
fn a_member_array_is_an_array_of_fields() {
    let of = |run: &str| {
        let progs = fte_progs(&format!(
            "{CLASS_HEADER}int i;\nentity e;\nvector v;\n\
             class base {{ int ammo[4]; entity ents[4]; float fl[4]; vector vs[4]; \
             virtual void() Run; }};\nvoid base::Run(void) {{ {run} }}\n"
        ));
        names_in(&progs, "base::Run")
    };
    assert_eq!(of("i = ammo[i];"), ["BOUNDCHECK", "LOADA_FLD", "LOADF_I"]);
    assert_eq!(of("e = ents[i];"), ["BOUNDCHECK", "LOADA_FLD", "LOADF_ENT"]);
    assert_eq!(of("fl[i] = x;"), ["BOUNDCHECK", "LOADA_FLD", "STOREF_F"]);
    assert_eq!(
        of("v = vs[i];"),
        ["BOUNDCHECK", "MUL_I", "LOADA_FLD", "LOADF_V"]
    );
    assert_eq!(
        of("x = vs[i].y;"),
        ["BOUNDCHECK", "MUL_I", "ADD_I", "LOADA_FLD", "LOADF_F"]
    );
    assert_eq!(
        of("vs[i].z = x;"),
        ["BOUNDCHECK", "MUL_I", "ADD_I", "LOADA_FLD", "STOREF_F"]
    );
}

// spec FTEF-31.33: a member array has a global for each word of each element, each the offset
// of a field of its own, so an element at a constant index and a vector element's component
// are read at their own fields, and what is declared after the array has its own
#[test]
fn a_member_arrays_elements_have_their_own_fields() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}vector v;\nclass base {{ float fl[4]; vector vs[4]; float after; \
         virtual void() Run; }};\nvoid base::Run(void) {{ x = fl[0]; x = fl[2]; v = vs[0]; \
         v = vs[1]; x = vs[2].y; vs[3].z = x; x = after; }}\n"
    ));
    let t = body(&progs, "base::Run");
    let (fl, vs) = (
        global(&progs, "base::__mfl[0]"),
        global(&progs, "base::__mvs[0]"),
    );
    let fields: Vec<i32> = t[..7].iter().map(|s| s.b).collect();
    assert_eq!(fields[..6], [fl, fl + 2, vs, vs + 3, vs + 7, vs + 11]);
    // Each global holds the offset of its own field, the array's in turn.
    let first = words(&progs, fl, 1)[0];
    assert_eq!(
        words(&progs, fl, 4),
        [first, first + 1, first + 2, first + 3]
    );
    let first = words(&progs, vs, 1)[0];
    assert_eq!(
        words(&progs, vs, 12),
        (first..first + 12).collect::<Vec<_>>()
    );
    let after = words(&progs, fields[6], 1)[0];
    assert!(!(first..first + 12).contains(&after));
    assert!(!words(&progs, fl, 4).contains(&after));
    // The records name each element at its own words.
    assert_eq!(global(&progs, "base::__mvs[1]"), vs + 3);
    assert_eq!(global(&progs, "base::__mfl[3]"), fl + 3);
}

// spec FTEF-31.33: a member array's size is the integer its suffix folds to, `16i` and `0x4`
// as their numbers and a constant's name or an expression of constants as its value, so its
// index is checked against it; one sized by no constant is refused, not written as one field
#[test]
fn a_member_arrays_size_is_its_integer_constant() {
    let source = |sizes: &str| {
        format!(
            "{CLASS_HEADER}int i;\nconst float N = 4;\nclass base {{ {sizes} \
             virtual void() Run; }};\nvoid base::Run(void) {{ i = ammo[i]; x = fl[i]; }}\n"
        )
    };
    let progs = fte_progs(&source("int ammo[16i]; float fl[0x4];"));
    let t = body(&progs, "base::Run");
    assert_eq!(
        names_in(&progs, "base::Run"),
        [
            "BOUNDCHECK",
            "LOADA_FLD",
            "LOADF_I",
            "BOUNDCHECK",
            "LOADA_FLD",
            "LOADF_F"
        ]
    );
    assert_eq!((t[0].b, t[3].b), (16, 4));
    let named = fte_progs(&source("int ammo[N * 2 + 1]; float fl[N];"));
    let t = body(&named, "base::Run");
    assert_eq!((t[0].b, t[3].b), (9, 4));
    assert!(compile_fteqcc(&source("int ammo[i]; float fl[4];")).is_err());
}

// spec FTEF-32.29: an array element argument at an index no constant is loaded after `self`
// is set for the call, its index checked where it is written; one of the call's operands by
// its element's opcode, any other by its size into the slot
#[test]
fn an_array_element_argument_is_loaded_as_the_arguments_are_stored() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}int i;\nstring names[4];\nvoid(float a, float b, string c) three = #2;\n\
         class base {{ int id; virtual void(string m) SetModel; virtual void() Run; }};\n\
         void base::SetModel(string m) {{ }}\n\
         void base::Run(void) {{ SetModel(names[id]); three(1, 2, names[i]); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "base::Run"),
        [
            "LOADF_FNC",
            "LOADF_I",
            "BOUNDCHECK",
            "STORE_ENT",
            "STORE_ENT",
            "LOADA_S",
            "CALL1H",
            "STORE_ENT",
            "BOUNDCHECK",
            "LOADA_F",
            "CALL3H"
        ]
    );
}

// spec FTEF-34.19: an integer constant whose initialiser folded is its value wherever it is
// named, another constant's initialiser among them
#[test]
fn a_folded_integer_constant_is_its_value() {
    let source = "#pragma target fte\nint i;\nconst int A = 0x02000000i;\nconst int B = 1i;\n\
                  const int D = A | B;\nconst int E = D | 0x10i;\n\
                  void() f = { i = D | A; i = E | 4i; };\n";
    let progs = fte_progs(source);
    let t = body(&progs, "f");
    assert_eq!(names_of(source), ["STORE_I", "STORE_I"]);
    assert_eq!(words(&progs, t[0].a, 1), [0x0200_0001]);
    assert_eq!(words(&progs, t[1].a, 1), [0x0200_0015]);
}

// spec FTEF-34.20: a `const` local's constant value is its initial data, with no statement to
// store it; a value that is no constant is stored as the function runs
#[test]
fn a_constant_locals_constant_value_is_its_initial_data() {
    let head = "float x;\nvector v;\nstring s;\n";
    let progs = fte_progs(&format!(
        "{head}void() f = {{ const float a = 2; const float b = 2 * 3; \
         const vector c = [1, 2, 3]; const string d = \"abc\"; x = a; x = b; v = c; s = d; }};\n"
    ));
    let t = body(&progs, "f");
    assert_eq!(opcodes(&t), ops(&[StoreF, StoreF, StoreV, StoreS, Done]));
    assert_eq!(words(&progs, t[0].a, 1), [2.0_f32.to_bits()]);
    assert_eq!(words(&progs, t[1].a, 1), [6.0_f32.to_bits()]);
    assert_eq!(
        words(&progs, t[2].a, 3),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
    assert_eq!(
        string(&progs, i32::try_from(words(&progs, t[3].a, 1)[0]).unwrap()),
        "abc"
    );
    let stored = fte_progs(&format!(
        "{head}void() f = {{ const float a = x; x = a; }};\n"
    ));
    assert_eq!(opcodes(&body(&stored, "f")), ops(&[StoreF, StoreF, Done]));
}

// spec FTEF-29.24: a compound assignment through a pointer is the in-place opcode through the
// pointer, or through `OP_ADD_PIW` at an index other than 0; a store of its value folds into
// none of them, a field's among them
#[test]
fn a_compound_assignment_through_a_pointer_updates_in_place() {
    let head = "#pragma target fte\nentity e;\n.float health;\nfloat x, d;\nint i;\nvector v;\n\
                typedef struct { float t; float amp; vector pos; int n; } seat_t;\n\
                seat_t *p;\nfloat *fp;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(of("p->t -= d;"), ["SUBSTOREP_F"]);
    assert_eq!(of("p->amp *= 2;"), ["ADD_PIW", "MULSTOREP_F"]);
    assert_eq!(of("p->pos += v;"), ["ADD_PIW", "ADDSTOREP_V"]);
    assert_eq!(of("*fp += 1;"), ["ADDSTOREP_F"]);
    assert_eq!(of("fp[i] -= x;"), ["ADD_PIW", "SUBSTOREP_F"]);
    assert_eq!(of("x = (p->t -= 1);"), ["SUBSTOREP_F", "STORE_F"]);
    assert_eq!(
        of("x = (e.health += 1);"),
        ["FLDADDRESS", "ADDSTOREP_F", "STORE_F"]
    );
    // An integer's has no in-place opcode on this target.
    assert_eq!(
        of("i = (p->n += 2i);"),
        ["LOADP_I", "ADD_I", "STOREP_I", "STORE_I"]
    );
    let progs = fte_progs(&format!("{head}void() f = {{ p->t -= d; }};\n"));
    let t = body(&progs, "f");
    assert_eq!((t[0].a, t[0].b), (global(&progs, "d"), global(&progs, "p")));
}

// spec FTEF-32.29, FTEF-9.26: what a pointer points at, passed to a method, is loaded after
// `self` is set, and an argument's store folds into no statement before the stores of `self`
#[test]
fn a_methods_arguments_are_stored_after_self_is_set() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}float time;\nentity e;\nint i;\n\
         typedef struct {{ string name; float n; }} rec_t;\nrec_t *recs;\n\
         class base {{ virtual void(string m) SetModel; \
         virtual void(float a, float b, float c) Three; virtual void() Run; }};\n\
         void base::SetModel(string m) {{ }}\nvoid base::Three(float a, float b, float c) {{ }}\n\
         void base::Run(void) {{ base o = (base)e; SetModel(recs[i].name); \
         o.Three(1, 2, time - x); }}\n"
    ));
    let names = names_in(&progs, "base::Run");
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    // The dereference follows the two stores of `self`.
    assert_eq!(
        names[at("LOADP_S") - 2..=at("LOADP_S")],
        ["STORE_ENT", "STORE_ENT", "LOADP_S"]
    );
    // The difference is stored to its slot after them, not made in it.
    let tail = &names[at("SUB_F")..];
    assert_eq!(
        tail[..5],
        ["SUB_F", "STORE_ENT", "STORE_ENT", "STORE_F", "CALL3H"]
    );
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

// spec FTEF-31.34: a pointer member indexed is loaded after the whole index is computed, the
// member's word of what it points at added first; a vector member's component through a
// pointer is one load of a float
#[test]
fn a_pointer_is_read_after_its_whole_index() {
    let head = "#pragma target fte\nfloat x;\nint i, j;\n\
                typedef struct { int id; float cost; vector at; } nb_t;\n\
                typedef struct { vector origin; float radius; nb_t *list; } node_t;\n\
                node_t *g;\nnb_t *n;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(
        of("x = g[i].list[j].cost;"),
        ["MUL_I", "ADD_I", "MUL_I", "ADD_I", "LOADP_I", "LOADP_F"]
    );
    assert_eq!(of("x = n->at.y;"), ["LOADP_F"]);
    assert_eq!(of("x = n[j].at.y;"), ["MUL_I", "ADD_I", "ADD_I", "LOADP_F"]);
    // The pointer loaded is the one the last load reads through.
    let progs = fte_progs(&format!("{head}void() f = {{ x = g[i].list[j].cost; }};\n"));
    let t = body(&progs, "f");
    assert_eq!((t[4].a, t[5].a), (global(&progs, "g"), t[4].c));
    assert_eq!((t[4].b, t[5].b), (t[1].c, t[3].c));
}

// spec FTEF-29.23: the value of an assignment folded into an element is that element, which a
// second assignment stores from
#[test]
fn a_chained_assignment_through_an_element_stores_the_element() {
    let progs = fte_progs(
        "#pragma target fte\nfloat x, y;\nvector v;\nfloat arr[4];\n\
         void() f = { v[0] = v[1] = 16 * x; y = arr[2] = 2 * x; };\n",
    );
    let t = body(&progs, "f");
    assert_eq!(opcodes(&t), ops(&[MulF, StoreF, MulF, StoreF, Done]));
    let (v, arr) = (global(&progs, "v"), global(&progs, "arr"));
    assert_eq!((t[0].c, t[1].a, t[1].b), (v + 1, v + 1, v));
    assert_eq!(
        (t[2].c, t[3].a, t[3].b),
        (arr + 2, arr + 2, global(&progs, "y"))
    );
}

// spec FTEF-32.29: an array passed bare has its address made as the arguments are stored,
// after a field argument before it is loaded, straight into its parameter's slot
#[test]
fn an_arrays_address_is_made_as_the_arguments_are_stored() {
    let source = "#pragma target fte\nentity world;\n.float modelindex;\nvector faces[6];\n\
                  float dists[6];\nvoid(float a, vector *b, float *c, float d) take = #1;\n\
                  void() f = { take(world.modelindex, faces, dists, 2); };\n";
    assert_eq!(
        names_of(source),
        [
            "LOADF_F",
            "GLOBALADDRESS",
            "GLOBALADDRESS",
            "STORE_F",
            "CALL4H"
        ]
    );
}

// spec FTE-18.13: a call's value a vector constructor's store or `OP_RAND*` read is out of the
// return global, so the call after it copies nothing
#[test]
fn a_calls_value_read_by_a_store_is_not_copied_again() {
    let head = "#pragma target fte\nfloat() random = #7;\nfloat(float a) one = #5;\n\
                void(vector a) setsize = #2;\nvoid(float a, float b) two = #3;\nfloat x, y;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(
        of("setsize([one(x), 16]);"),
        ["CALL1H", "STORE_F", "STORE_F", "STORE_F", "CALL1H"]
    );
    assert_eq!(
        of("two(x, random(0, one(y)));"),
        ["CALL1H", "RAND2", "CALL2H"]
    );
}

// spec FTEF-9.27: a function member given 0 is stored in the table as it is
#[test]
fn a_function_member_given_null_is_stored_in_the_table() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}class base {{ virtual void(void) changed = 0; virtual void() Run; }};\n\
         void base::Run(void) {{ if (changed) changed(); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "spawnfunc_base"),
        ["FLDADDRESS", "STOREP_FNC", "FLDADDRESS", "STOREP_FNC"]
    );
}

// spec FTEF-9.28: a nonvirtual member read through an object is its function, with no load; a
// virtual one is loaded from the object
#[test]
fn a_nonvirtual_member_read_through_an_object_is_its_function() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}entity e;\nclass base {{ nonvirtual void(void) Plain; \
         virtual void() Run; }};\nvoid base::Plain(void) {{ }}\nvoid base::Run(void) {{ }}\n\
         void() f = {{ base t = (base)e; void() fn = t.Plain; fn = t.Run; }};\n"
    ));
    assert_eq!(
        names_in(&progs, "f"),
        ["STORE_ENT", "STORE_FNC", "LOADF_FNC"]
    );
    assert_eq!(body(&progs, "f")[1].a, global(&progs, "base::Plain"));
}

// spec FTEF-16.9: a `for`'s first clause may hold expressions and then a declaration, each
// read in its turn: the expressions' stores come before the local's
#[test]
fn a_for_clause_of_expressions_and_a_declaration_keeps_both() {
    let progs = fte_progs(
        "#pragma target fte\nint n;\n\
         void() f = { int v; for (v = 5, n = 2, int i = 1; i <= n; i++) { v++; } n = v; };\n",
    );
    let t = body(&progs, "f");
    let store = u32::try_from(qc_progs::Op::StoreI.number()).unwrap();
    assert_eq!(opcodes(&t)[..3], [store; 3]);
    assert_eq!(words(&progs, t[0].a, 1), [5]);
    assert_eq!(
        (words(&progs, t[1].a, 1), t[1].b),
        (vec![2], global(&progs, "n"))
    );
    assert_eq!(words(&progs, t[2].a, 1), [1]);
}

// spec FTEF-30.11: the operand of `sizeof` generates no statement
#[test]
fn a_sizeof_operand_generates_no_statement() {
    let source = "#pragma target fte\nint i;\ntypedef struct { int id; float cost; } nb_t;\n\
                  typedef struct { vector o; nb_t *list; } node_t;\nnode_t *n1;\n\
                  void() f = { i = sizeof(*n1->list); };\n";
    assert_eq!(names_of(source), ["STORE_I"]);
    let progs = fte_progs(source);
    assert_eq!(words(&progs, body(&progs, "f")[0].a, 1), [8]);
}

// spec FTEF-15.5: a weak definition of a function already defined is left out, its body's
// statements with it; one before the function's own is written and replaced
#[test]
fn a_weak_body_after_the_functions_own_writes_no_statement() {
    let after = fte_progs(
        "float x;\nvoid() f = { x = 1; x = 2; };\n__weak void() f = { x = 3; };\n\
         void() g = { f(); };\n",
    );
    assert_eq!(opcodes(&body(&after, "f")), ops(&[StoreF, StoreF, Done]));
    // Statement 0, `f`'s three and `g`'s two.
    assert_eq!(after.statements.len(), 6);
    let before = fte_progs(
        "float x;\n__weak void() f = { x = 3; };\nvoid() f = { x = 1; x = 2; };\n\
         void() g = { f(); };\n",
    );
    // The definition holds the number of its own body's record, the later one.
    let number = usize::try_from(words(&before, global(&before, "f"), 1)[0]).unwrap();
    let start = usize::try_from(before.functions[number].first_statement).unwrap();
    assert_eq!(
        opcodes(&before.statements[start..start + 3]),
        ops(&[StoreF, StoreF, Done])
    );
    assert_eq!(before.statements.len(), 8);
}

// spec FTEF-32.30: a call through a value of a function type passes the type's default for an
// argument left out
#[test]
fn a_typed_call_passes_its_types_defaults() {
    let progs = fte_progs(
        "#pragma target fte\nfloat x;\nint i;\ntypedef struct { int GetClip(entity w = __NULL__); \
         float Two(float a, float b = 5); } api_t;\napi_t weapon;\n\
         void() f = { i = weapon.GetClip(); x = weapon.Two(1); };\n",
    );
    assert_eq!(
        names_in(&progs, "f"),
        ["CALL1H", "STORE_I", "CALL2H", "STORE_F"]
    );
    let t = body(&progs, "f");
    assert_eq!(words(&progs, t[0].b, 1), [0]);
    assert_eq!(
        (words(&progs, t[2].b, 1), words(&progs, t[2].c, 1)),
        (vec![1.0_f32.to_bits()], vec![5.0_f32.to_bits()])
    );
}

const MENU_SOURCE: &str = "\
    .int len; vector out;\n\
    void() va = { out = [self.len, 24]; };\n\
    string(string fmt, ...) sprintf = #1;\n\
    string(string m, float i) vb = { return sprintf(\"%c%c\", m[i], m[i + 1]); };\n\
    void(string r, float i) vc = { r[i] = x; };\n\
    class L { string m_entries[4]; int m_selected; };\n\
    class C { L m_list; virtual string() Get; };\n\
    string() C::Get = { return m_list.m_entries[m_list.m_selected]; };\n\
    float(string s) strlen = #2; float(string s) stof = #3;\n\
    float(float a, float b) pow = #4;\n\
    const string N = \"abc\"; const int KI = 3;\n\
    float() fa = { return strlen(N) + strlen(\"a\" \"b\\n\"); };\n\
    float() fb = { return stof(\"1e2\") + stof(\" -0x1.8p1z\") + stof(\"12.5x\") + stof(\"abc\"); };\n\
    float() fc = { return pow(2, 3i) + pow(2, KI); };\n\
    float() fd = { return strlen(\"a\\x80\"); };\n\
    void(C c) use = { c.Get(); va(); vb(\"a\", 1); vc(\"a\", 1); fa(); fb(); fc(); fd(); };\n";

fn menu_progs() -> ProgsFile {
    fte_progs(&format!("{CLASS_HEADER}{MENU_SOURCE}"))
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

// spec FTEF-32.29: a string's character passed as an argument is loaded as the arguments are
// stored, after every argument is read
#[test]
fn a_character_argument_is_loaded_as_the_arguments_are_stored() {
    assert_eq!(
        names_in(&menu_progs(), "vb"),
        ["ADD_F", "LOADP_C", "LOADP_C", "CALL3H", "RETURN"]
    );
}

// spec FTEF-31.5: a string's character is stored by `OP_STOREP_C`, the float value at the
// index made an integer
#[test]
fn a_string_character_store_is_written() {
    let p = menu_progs();
    assert_eq!(names_in(&p, "vc"), ["CONV_FI", "STOREP_C"]);
    let vc = body(&p, "vc");
    assert_eq!(vc[1].a, global(&p, "x"));
    assert_eq!(vc[1].c, vc[0].c, "at the index made an integer");
}

// spec FTEF-31.34: the entity a member array is read through is loaded after its index is
// read and checked
#[test]
fn a_member_array_entity_is_loaded_after_its_index() {
    assert_eq!(
        names_in(&menu_progs(), "C::Get"),
        [
            "LOADF_ENT",
            "LOADF_I",
            "BOUNDCHECK",
            "LOADF_ENT",
            "LOADA_FLD",
            "LOADF_S",
            "RETURN"
        ]
    );
}

// spec FTEF-32.32: `strlen` and `stof` of a string constant fold, adjacent parts joined and
// escapes read; a byte with its high bit set leaves `strlen` called
// spec FTEF-32.32: two arguments are floats as they are passed, cast to their parameters' types
#[test]
fn a_call_of_a_string_constant_folds() {
    let p = menu_progs();
    let returned = |name: &str| {
        let f = body(&p, name);
        assert_eq!(names_in(&p, name), ["RETURN"], "{name}");
        f[0].a
    };
    assert_eq!(returned("fa"), immediate(&p, 6.0));
    assert_eq!(returned("fb"), immediate(&p, 109.5));
    assert_eq!(returned("fc"), immediate(&p, 16.0));
    assert_eq!(names_in(&p, "fd"), ["CALL1H", "RETURN"]);
}

/// The entity field the field definition `name` records.
fn field_offset(progs: &ProgsFile, name: &str) -> u32 {
    progs
        .field_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .unwrap_or_else(|| panic!("no field definition {name}"))
        .ofs
}

const POOL_SOURCE: &str = "#pragma target fte\n\
    entity self; entity other; entity world; float time;\n\
    void end_sys_globals;\n\
    .float modelindex; .vector origin; .float health;\n\
    void end_sys_fields;\n\
    .float later;\n\
    class A { float a1; vector av; float a2; string as; float health; float arr[3];\n\
              virtual void() Think; void() A; };\n\
    class B : A { float b1; float a2; entity be; vector bv[2]; };\n\
    class C { float c1; float c2; float c3; int ci; };\n\
    .float last;\n\
    void() A::Think = { a1 = a2 + health + arr[1]; };\n\
    void() A::A = { };\n\
    void(A x, B y, C z) use = { x.a1 = y.b1 + z.c3; y.bv[1] = x.av; z.ci = 1; x.Think();\n\
                               self.last = self.later; };\n";

// spec FTEF-9.29: a member is held in its basic type's pool at the first word past its class's
// and the classes' above it, so classes apart share fields; the pools' fields follow every
// field the program declares, in the order the pools were made
#[test]
fn class_members_are_laid_into_shared_pools() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!((at("later"), at("last")), (5, 6), "declared fields first");
    assert_eq!((at("A::__ma1"), at("A::__ma2")), (7, 8));
    assert_eq!(
        (at("C::__mc1"), at("C::__mc2"), at("C::__mc3")),
        (7, 8, 9),
        "a class apart shares the pool's words"
    );
    assert_eq!(at("B::__mb1"), 13, "after every float of the class above");
    assert_eq!((at("::float[0]"), at("::float[6]")), (7, 13));
    assert_eq!((at("A::__mas"), at("A::__mThink")), (32, 33));
    assert_eq!((at("B::__mbe"), at("C::__mci")), (34, 35));
    assert_eq!(p.entityfields, 36);
    // A member no body names is a field too.
    assert_eq!(at("C::__mc2"), 8);
}

// spec FTEF-9.29: a member a class above has is that member's field, with no definition of
// its own, and a member named as an entity field is that field, counted among its class's
// words
#[test]
fn a_member_above_or_an_entity_field_is_not_pooled() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!(at("A::__mhealth"), at("health"));
    assert_eq!(
        global(&p, "A::__mhealth"),
        global(&p, "health"),
        "the entity field's own global"
    );
    assert_eq!(
        at("::float[2]"),
        9,
        "the pool's word the entity field counts for"
    );
    assert!(
        !p.field_defs
            .iter()
            .any(|d| string(&p, d.s_name) == "B::__ma2"),
        "the member above's field"
    );
}

// spec FTEF-9.29: an array member takes its elements' words in turn, and a pool's fields are
// its length times its element's words, a vector's counted twice over
// spec FTEF-31.33: an array of fields has a record for each element
#[test]
fn a_pool_of_vectors_takes_its_length_times_three() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!(
        (at("A::__marr[0]"), at("A::__marr[1]"), at("A::__marr[2]")),
        (10, 11, 12)
    );
    assert_eq!((at("A::__mav"), at("A::__mav_y")), (14, 15));
    assert_eq!((at("B::__mbv[0]"), at("B::__mbv[1]")), (17, 20));
    assert_eq!((at("::vector[0]"), at("::vector[1]")), (14, 17));
    assert_eq!(
        at("A::__mas"),
        32,
        "eighteen fields for six words of vectors"
    );
}

// spec FTEF-9.29: a class is an entity and a pointer to one a pointer; an enum is its base
// type; each basic type has its pool, of its own element's words; a member that is itself a
// field is in the field pool; a member named as a vector entity field has the field's
// components
// spec FTEF-9.25: a member given 0 is no constant and has no field record
#[test]
fn each_basic_type_has_its_pool() {
    let p = fte_progs(
        "#pragma target fte\n\
         entity self; entity other; entity world; float time;\n\
         void end_sys_globals;\n\
         .float modelindex; .vector origin; .float health;\n\
         void end_sys_fields;\n\
         typedef enum { E_A, E_B } en_t;\n\
         class Z { };\n\
         class A { float f; en_t e; int i; unsigned int u; __double d; __int64 q; float *p;\n\
                   __variant v; Z z; string s; __double da[2]; vector origin; float f2 = 0;\n\
                   Z *zp; .float fld; };\n\
         class B : A { float f; int i2; };\n\
         void(A x, B y) use = { x.f = y.f; x.d = 1; x.q = 2; x.da[1] = 3; y.i2 = x.i; };\n",
    );
    let at = |name: &str| field_offset(&p, name);
    assert_eq!((at("A::__mf"), at("A::__me")), (5, 6));
    assert_eq!((at("A::__mi"), at("B::__mi2"), at("A::__mu")), (8, 9, 10));
    assert_eq!(
        (at("A::__md"), at("A::__mda[0]"), at("A::__mda[1]")),
        (11, 13, 15)
    );
    assert_eq!(
        at("A::__mq"),
        19,
        "the doubles' four words take eight fields"
    );
    assert_eq!((at("A::__mp"), at("A::__mzp")), (23, 24));
    assert_eq!(at("::pointer[1]"), 24, "a pointer to a class is a pointer");
    assert_eq!(at("A::__mv"), 25);
    assert_eq!(at("A::__mz"), at("::entity[0]"));
    assert_eq!(at("A::__mfld"), at("::field[0]"));
    assert_eq!(
        (
            at("A::__morigin"),
            at("A::__morigin_y"),
            at("A::__morigin_z")
        ),
        (at("origin"), at("origin_y"), at("origin_z"))
    );
    assert!(
        !p.field_defs
            .iter()
            .any(|d| string(&p, d.s_name) == "A::__mf2"),
        "a member given 0 has no field record"
    );
    assert!(global(&p, "A::__mf2") > 0);
}

// spec FTEF-9.29: a member of a type with no pool, a struct, is not laid out, and a member the
// model cannot size leaves no later member a place, whether or not a body names it
#[test]
fn a_member_with_no_pool_is_refused() {
    let class = |members: &str| {
        format!(
            "{CLASS_HEADER}struct S {{ float a; float b; }};\nconst float N = 4;\n\
             class A {{ float f; {members} }};\nvoid(A o) use = {{ o.f = 1; }};\n"
        )
    };
    assert!(compile_fteqcc(&class("float g;")).is_ok());
    let refused = compile_fteqcc(&class("S s;"));
    assert!(refused.is_err(), "{:?}", refused.map(drop));
    let refused = compile_fteqcc(&class("float sized[x]; float g;"));
    assert!(refused.is_err(), "{:?}", refused.map(drop));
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

// spec FTEF-9.30: a virtual member named with a class, `this` or `super` before it is its
// function, read as a value or called; named bare it is loaded from its field
#[test]
fn a_class_scoped_virtual_member_is_its_function() {
    let p = fte_progs(&format!(
        "{CLASS_HEADER}.void() think;\n\
         class T {{ virtual void() Tick; void() Set; }};\n\
         class U : T {{ virtual void() Tick; void() Up; }};\n\
         void() T::Tick = {{ x = 1; }};\nvoid() U::Tick = {{ x = 3; }};\n\
         void() T::Set = {{ think = T::Tick; think = this::Tick; think = Tick; }};\n\
         void() U::Up = {{ think = super::Tick; think = U::Tick; }};\n\
         void(T t, U u) use = {{ t.Set(); u.Up(); t.think = T::Tick; }};\n"
    ));
    let (base, derived) = (global(&p, "T::Tick"), global(&p, "U::Tick"));
    assert_eq!(
        names_in(&p, "T::Set"),
        ["STOREF_I", "STOREF_I", "LOADF_FNC", "STOREF_I"]
    );
    let set = body(&p, "T::Set");
    assert_eq!((set[0].c, set[1].c), (base, base));
    assert_eq!(set[2].b, global(&p, "T::__mTick"), "bare, its field");
    let up = body(&p, "U::Up");
    assert_eq!((up[0].c, up[1].c), (base, derived));
    let stored = body(&p, "use")
        .into_iter()
        .rfind(|s| s.op == u32::try_from(qc_progs::Op::StorefI.number()).unwrap())
        .unwrap();
    assert_eq!(stored.c, base);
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

// spec FTEF-14.82: `__FUNC__` and `__func__` are the string of the function's name, a member
// function's `CLASS::NAME`, through a macro too, and "<NO FUNCTION>" outside every function
#[test]
fn the_function_name_constant_is_the_functions_name() {
    for target in ["#pragma target fte\n", ""] {
        let p = fte_progs(&format!(
            "{target}entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
             void end_sys_fields;\nfloat x;\n\
             void(string s) say = #1;\nfloat(string s) strlen = #2;\n\
             #define LOG() say(__FUNC__)\n\
             string outside = __FUNC__;\n\
             class T {{ virtual void() Tick; }};\n\
             void() T::Tick = {{ LOG(); say(__func__); }};\n\
             void() plain = {{ LOG(); say(\"plain\"); x = strlen(__FUNC__); say(outside); }};\n\
             void(T t) use = {{ t.Tick(); plain(); }};\n"
        ));
        let said = |function: &str| -> Vec<i32> {
            let say = global(&p, "say");
            body(&p, function)
                .windows(2)
                .filter(|pair| pair[1].a == say || pair[0].a == say)
                .map(|pair| {
                    if pair[0].a == say {
                        pair[0].b
                    } else {
                        pair[0].a
                    }
                })
                .collect()
        };
        let method = immediate_string(&p, "T::Tick");
        assert!(said("T::Tick").contains(&method), "{target}");
        assert!(
            said("plain").contains(&immediate_string(&p, "plain")),
            "{target}"
        );
        let outside = usize::try_from(global(&p, "outside")).unwrap();
        let text = i32::try_from(p.globals[outside].bits()).unwrap();
        assert_eq!(string(&p, text), "<NO FUNCTION>", "{target}");
        let folded = body(&p, "plain")
            .into_iter()
            .find(|s| s.op == u32::from(StoreF.number()) && s.b == global(&p, "x"))
            .unwrap();
        assert_eq!(folded.a, immediate(&p, 5.0), "strlen of the name folds");
    }
}

// spec FTEF-6.33: a struct's member record is `GLOBAL.MEMBER`, a function member's
// `GLOBAL.__function` whatever it is called
#[test]
fn a_function_members_record_is_named_after_its_type() {
    let p = fte_progs(
        "#pragma target fte\ntypedef void() cb_t;\n\
         typedef struct { float(entity) Player; cb_t typed; float n; } api_t;\n\
         api_t is;\nvoid() f = { is.n = 1; };\n",
    );
    let names: Vec<String> = p
        .global_defs
        .iter()
        .map(|d| string(&p, d.s_name))
        .filter(|name| name.starts_with("is."))
        .collect();
    assert_eq!(names, ["is.__function", "is.__function", "is.n"]);
    // A typedef'd member's record has the type the typedef stands for.
    let functions = p
        .global_defs
        .iter()
        .filter(|d| string(&p, d.s_name) == "is.__function")
        .filter(|d| d.type_bits & 0x7fff == 6)
        .count();
    assert_eq!(functions, 2);
}

// spec FTEF-16.8: adjacent string literals are one string, as an argument, a global's value
// and a local's
#[test]
fn adjacent_string_literals_are_one_string() {
    let p = fte_progs(
        "void(string s) say = #1;\nstring g = \"one \" \"two\";\n\
         void() f = { say(\"a \"\n   \"b\\n\"); string l = \"e \" \"f\"; say(l); say(g); };\n",
    );
    let f = body(&p, "f");
    assert_eq!(f[0], st(StoreF, immediate_string(&p, "a b\n"), 4, 0));
    assert!(f.iter().any(|s| s.a == immediate_string(&p, "e f")));
    let g = usize::try_from(global(&p, "g")).unwrap();
    assert_eq!(
        string(&p, i32::try_from(p.globals[g].bits()).unwrap()),
        "one two"
    );
}

// spec FTEF-21.28: a null is returned as the zero vector from a function of a vector and as
// the float 0 from any other
#[test]
fn a_returned_null_is_a_zero_of_the_return_type() {
    for target in ["#pragma target fte\n", ""] {
        let p = fte_progs(&format!(
            "{target}float x;\nvector() rv = {{ if (x) return 0; return __NULL__; }};\n\
             entity() re = {{ return 0; }};\nstring() rs = {{ return __NULL__; }};\n\
             void() use = {{ rv(); re(); rs(); }};\n"
        ));
        let returns = |name: &str| -> Vec<i32> {
            body(&p, name)
                .into_iter()
                .filter(|s| s.op == u32::from(Opcode::Return.number()))
                .map(|s| s.a)
                .collect()
        };
        let vector = immediate_vector(&p, [0.0; 3]);
        assert_eq!(returns("rv"), [vector, vector], "{target}");
        let float = immediate(&p, 0.0);
        assert_eq!(returns("re"), [float], "{target}");
        assert_eq!(returns("rs"), [float], "{target}");
    }
}

// spec FTEF-6.55: a struct of 8 or 16 bits stored through a pointer is one small store of its
// word, the opcode itself or its emulation
// spec QCD-4.86: E0382 "Underwrote" for one of 24 bits, which no small store takes
#[test]
fn a_struct_of_narrow_members_through_a_pointer_is_a_small_store() {
    let source = |members: &str| {
        format!(
            "#pragma target fte\ntypedef struct {{ {members} }} s_t;\ns_t g;\n\
             void(s_t *p) f = {{ *p = g; }};\n"
        )
    };
    assert!(compile_fteqcc(&source("int a; int b;")).is_ok());
    let p = fte_progs(&source("__int8 a;"));
    assert_eq!(names_in(&p, "f"), ["STOREP_I8"]);
    // The struct's one word is the first global after the system's.
    let g = body(&p, "f")[0].a;
    assert!(g > 0);
    for members in ["__int8 a; __int8 b;", "__int16 a;"] {
        let p = fte_progs(&source(members));
        assert_eq!(
            names_in(&p, "f"),
            [
                "LOADP_I", "BITAND_I", "LSHIFT_I", "BITAND_I", "BITOR_I", "STOREP_I"
            ],
            "{members}"
        );
        let f = body(&p, "f");
        assert_eq!(f[1].a, g, "{members}");
        assert_eq!(words(&p, f[1].b, 1), [0xffff], "{members}");
        assert_eq!(words(&p, f[3].b, 1), [!0xffff_u32], "{members}");
        assert_eq!((f[3].a, f[4].a, f[4].b), (f[0].c, f[3].c, f[2].c));
        assert_eq!((f[5].a, f[5].b), (f[4].c, f[0].a), "{members}");
    }
    assert_eq!(
        super::errors_fteqcc(&source("__int8 a; __int8 b; __int8 c;")),
        ["Underwrote"]
    );
}

/// The FTE program of `members`, a struct `s_t` of them, and a body `t` of `statement`.
fn narrow_struct(members: &str, statement: &str) -> ProgsFile {
    fte_progs(&format!(
        "#pragma target fte\ntypedef struct {{ {members} }} s_t;\n\
         typedef struct {{ float x; s_t sarr[4]; }} h_t;\n\
         typedef struct {{ float x; s_t m; s_t n; }} o_t;\n\
         s_t g; s_t *p; s_t *r; h_t *ph; h_t gh; s_t arr[4]; o_t oarr[3]; int i; int k;\n\
         void() t = {{ {statement} }};\n"
    ))
}

// spec FTEF-6.53: through a pointer an element of a struct of narrow members is counted in its
// alignment's units, the index times `bits/align`, which a read, an address, a member and a
// member array then take as FTEQCC writes them
#[test]
fn an_index_through_a_pointer_counts_a_narrow_structs_units() {
    let pair = "__int8 a; __int8 b;";
    let p = narrow_struct(pair, "g = p[i];");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t")[..2], ["MUL_I", "LOADP_I"]);
    assert_eq!((t[0].a, t[0].b), (global(&p, "i"), immediate_int(&p, 2)));
    assert_eq!((t[1].a, t[1].b), (global(&p, "p"), t[0].c));
    let p = narrow_struct(pair, "g = p[2];");
    let t = body(&p, "t");
    assert_eq!((t[0].a, t[0].b), (global(&p, "p"), immediate_int(&p, 4)));
    // `&p[i]` adds the units, a byte each, by `OP_ADD_I`.
    let p = narrow_struct(pair, "r = &p[i];");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t"), ["MUL_I", "ADD_I"]);
    assert_eq!(
        (t[1].a, t[1].b, t[1].c),
        (global(&p, "p"), t[0].c, global(&p, "r"))
    );
    // A member of the struct's alignment adds its byte to the index unscaled.
    let p = narrow_struct(pair, "k = p[i].b;");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t")[..2], ["MUL_I", "ADD_I"]);
    assert_eq!((t[1].a, t[1].b), (t[0].c, immediate_int(&p, 1)));
    // A 16-bit member of a struct aligned to 16 bits, its byte 2 a unit of 8 bits: the index
    // multiplied by 16/8 first.
    let p = narrow_struct("__int16 a; __int8 b;", "k = p[i].b;");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t")[..3], ["MUL_I", "MUL_I", "ADD_I"]);
    assert_eq!(t[1].b, immediate_int(&p, 2));
    assert_eq!(t[2].b, immediate_int(&p, 2));
    // A member array through the pointer: the index in its elements' units, and its word too.
    let p = narrow_struct(pair, "g = ph->sarr[i];");
    let t = body(&p, "t");
    assert_eq!(
        names_in(&p, "t"),
        ["BOUNDCHECK", "MUL_I", "ADD_I", "LOADP_I"]
    );
    assert_eq!((t[1].a, t[1].b), (global(&p, "i"), immediate_int(&p, 2)));
    assert_eq!((t[2].a, t[2].b), (immediate_int(&p, 4), t[1].c));
    assert_eq!((t[3].a, t[3].b), (global(&p, "ph"), t[2].c));
}

// spec FTEF-6.55: at an index the pointer is moved to the element, the index times `32/align`
// added by `OP_ADD_I`, and stored through at no index; a struct wider than a word is its whole
// words and then a small store of the bits left, at the index of the whole words counted in them
#[test]
fn a_narrow_struct_at_an_index_is_stored_through_the_moved_pointer() {
    let p = narrow_struct("__int8 a; __int8 b;", "p[i] = g;");
    let t = body(&p, "t");
    assert_eq!(
        names_in(&p, "t"),
        [
            "MUL_I", "MUL_I", "ADD_I", "LOADP_I", "BITAND_I", "LSHIFT_I", "BITAND_I", "BITOR_I",
            "STOREP_I"
        ]
    );
    assert_eq!((t[0].a, t[0].b), (global(&p, "i"), immediate_int(&p, 2)));
    assert_eq!((t[1].a, t[1].b), (t[0].c, immediate_int(&p, 4)));
    assert_eq!((t[2].a, t[2].b), (global(&p, "p"), t[1].c));
    assert_eq!((t[3].a, t[8].b), (t[2].c, t[2].c));
    let p = narrow_struct("__int8 a; __int8 b;", "p[2] = g;");
    let t = body(&p, "t");
    assert_eq!((t[0].a, t[0].b), (global(&p, "p"), immediate_int(&p, 16)));
    // Three 16-bit members: a word, then the emulated 16 bits at word 1.
    let p = narrow_struct("__int16 a; __int16 b; __int16 c;", "*p = g;");
    let t = body(&p, "t");
    assert_eq!(
        names_in(&p, "t"),
        [
            "STOREP_I", "LOADP_I", "BITAND_I", "LSHIFT_I", "BITAND_I", "BITOR_I", "STOREP_I"
        ]
    );
    assert_eq!(words(&p, t[1].b, 1), [1]);
    assert_eq!(words(&p, t[6].c, 1), [1]);
    assert_eq!(t[2].a, t[0].a + 1);
    // Five 8-bit members: a word, then `OP_STOREP_I8` of the fifth byte at index 4.
    let p = narrow_struct(
        "__int8 a; __int8 b; __int8 c; __int8 d; __int8 e;",
        "*p = g;",
    );
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t"), ["STOREP_I", "STOREP_I8"]);
    assert_eq!((t[1].a, t[1].c), (t[0].a + 1, immediate_int(&p, 4)));
    // Nine: two whole words, no `OP_STOREP_V` of the third, which holds only the ninth byte.
    let nine = "__int8 a; __int8 b; __int8 c; __int8 d; __int8 e; __int8 f; __int8 h; \
                __int8 j; __int8 l;";
    let p = narrow_struct(nine, "*p = g;");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t"), ["STOREP_I", "STOREP_I", "STOREP_I8"]);
    assert_eq!((t[2].a, t[2].c), (t[0].a + 2, immediate_int(&p, 8)));
}

// spec FTEF-6.54: an array definition of a struct of narrow members keeps a word for each
// element: its index counts words, four bytes to the element through its address; a member
// that is such a struct of a definition or of an entity's field is reached at its word, and one
// that does not start it is refused
#[test]
fn a_narrow_structs_array_definition_keeps_a_word_for_each() {
    let pair = "__int8 a; __int8 b;";
    // Four bytes to the word whatever the alignment, 8 or 16 bits.
    for members in [pair, "__int16 a;"] {
        let p = narrow_struct(members, "arr[i] = g;");
        let t = body(&p, "t");
        assert_eq!(
            names_in(&p, "t")[..4],
            ["BOUNDCHECK", "GLOBALADDRESS", "MUL_I", "ADD_I"],
            "{members}"
        );
        assert_eq!(
            (t[2].a, t[2].b),
            (global(&p, "i"), immediate_int(&p, 4)),
            "{members}"
        );
    }
    // A member array of a definition keeps a word for each element too: its index plus the
    // array's word counts words, with no units of the struct's alignment.
    let p = narrow_struct(pair, "gh.sarr[i] = g;");
    let t = body(&p, "t");
    assert_eq!(
        names_in(&p, "t")[..5],
        ["BOUNDCHECK", "ADD_I", "GLOBALADDRESS", "MUL_I", "ADD_I"]
    );
    assert_eq!((t[1].a, t[1].b), (immediate_int(&p, 1), global(&p, "i")));
    assert_eq!((t[3].a, t[3].b), (t[1].c, immediate_int(&p, 4)));
    let p = narrow_struct(pair, "g = gh.sarr[i];");
    assert_eq!(names_in(&p, "t"), ["BOUNDCHECK", "ADD_I", "LOADA_I"]);
    let p = narrow_struct(pair, "g = arr[i];");
    let t = body(&p, "t");
    assert_eq!(names_in(&p, "t")[..2], ["BOUNDCHECK", "LOADA_I"]);
    assert_eq!(t[1].b, global(&p, "i"));
    // `m` starts the element's second word: the element's two words times the index, plus one.
    let p = narrow_struct(pair, "oarr[i].m = g;");
    let t = body(&p, "t");
    assert_eq!(
        names_in(&p, "t")[..4],
        ["BOUNDCHECK", "MUL_I", "ADD_I", "GLOBALADDRESS"]
    );
    assert_eq!(
        (t[1].b, t[2].b),
        (immediate_int(&p, 2), immediate_int(&p, 1))
    );
    // A member of the struct that starts its word keeps its own members' bits.
    let p = narrow_struct(pair, "k = oarr[i].m.b;");
    assert!(names_in(&p, "t").contains(&"LOADP_U8"));
    for statement in [
        "oarr[i].n = g;",
        "g = oarr[i].n;",
        "g = oarr[1].n;",
        "go.n = g;",
        "go.n.b = 1;",
        "self.fld.n = g;",
    ] {
        let source = format!(
            "#pragma target fte\ntypedef struct {{ {pair} }} s_t;\n\
             typedef struct {{ float x; s_t m; s_t n; }} o_t;\n\
             entity self; .o_t fld;\n\
             s_t g; o_t go; o_t oarr[3]; int i;\nvoid() t = {{ {statement} }};\n"
        );
        assert!(
            matches!(
                compile_fteqcc(&source),
                Err(CompileError::Internal {
                    internal: Internal::Uncovered(_),
                    ..
                })
            ),
            "{statement}"
        );
    }
}

// spec FTEF-24.17: a selector in parentheses that is no definition is read where it is
// written, and the field is its value, for a read, a store and a compound assignment
// spec FTEF-9.29: a class's member that is itself a field is read and stored as any member
#[test]
fn a_computed_field_selector_is_read_and_is_the_field() {
    let p = fte_progs(&format!(
        "{CLASS_HEADER}entity other;\n.float health;\nclass A {{ float f; .float fld; }};\n\
         void(A a) t = {{ a.fld = health; x = self.(a.fld); other.(a.fld) = x;\n\
                         self.(a.fld) += 3; }};\n\
         void(A a) use = {{ t(a); }};\n"
    ));
    assert_eq!(
        names_in(&p, "t"),
        [
            "STOREF_I",
            "LOADF_FLD",
            "LOADF_F",
            "LOADF_FLD",
            "STOREF_F",
            "LOADF_FLD",
            "FLDADDRESS",
            "ADDSTOREP_F"
        ]
    );
    let t = body(&p, "t");
    let member = global(&p, "A::__mfld");
    assert_eq!((t[1].b, t[3].b, t[5].b), (member, member, member));
    assert_eq!(
        (t[2].a, t[2].b, t[2].c),
        (global(&p, "self"), t[1].c, global(&p, "x"))
    );
    assert_eq!(t[4].b, t[3].c, "stored through the field read");
    assert_eq!(t[6].b, t[5].c);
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

// spec FTEF-31.33: an array of fields declared at file level has a global and a field for each
// word of each element, the fields taken in turn, and is indexed as a member array is
#[test]
fn a_global_array_of_fields_is_laid_out_and_indexed() {
    let p = fte_progs(&format!(
        "{CLASS_HEADER}float i;\n.float slots[4]; .vector vs[2]; .float after;\n\
         void() f = {{ self.slots[2] = 1; x = self.slots[i]; x = self.vs[1].y; self.after = x; }};\n"
    ));
    let at = |name: &str| field_offset(&p, name);
    assert_eq!((at("slots[0]"), at("slots[3]")), (1, 4));
    assert_eq!((at("vs[0]"), at("vs[1]"), at("after")), (5, 8, 11));
    assert_eq!(p.entityfields, 12);
    assert_eq!(
        names_in(&p, "f"),
        [
            "STOREF_F",
            "CONV_FI",
            "BOUNDCHECK",
            "LOADA_FLD",
            "LOADF_F",
            "LOADF_F",
            "STOREF_F"
        ]
    );
    let f = body(&p, "f");
    let slots = global(&p, "slots");
    assert_eq!((f[0].b, f[2].b, f[3].a), (slots + 2, 4, slots));
    assert_eq!(f[5].b, global(&p, "vs") + 4, "the second vector's y");
}

// spec FTEF-30.19: a constant condition whose comparison with 0 folds is no statement, so the
// statement before it keeps its own operand
#[test]
fn a_folded_condition_leaves_the_statement_before_it() {
    let p = fte_progs(
        "#pragma flag enable iffloat\nfloat x; float y; float a; float b;\n\
         void() f = { y = 2; x = 1 ? a : b; };\n",
    );
    assert_eq!(
        body(&p, "f")[0],
        st(StoreF, immediate(&p, 2.0), global(&p, "y"), 0)
    );
}

const INDEXED_HEADER: &str = "#pragma target fte\nentity self;\nvoid end_sys_globals;\n\
    .float modelindex; .entity owner;\nvoid end_sys_fields;\nfloat x; float n;\n\
    .float slots[4];\nfloat() pick = #1;\nfloat() other = #2;\n";

// spec FTEF-6.39: an element of a struct field's member array is a field, which takes no
// further index: "expected ;, found [" (the pinned FTEQCC's message for the same source)
#[test]
fn a_member_arrays_element_takes_no_second_index() {
    let errors = super::errors_fteqcc(
        "#pragma target fte\nstruct S { float b; float a[3]; };\nentity e; .S sf; float f;\n\
         void() main = { f = e.sf.a[1][0]; };\n",
    );
    assert_eq!(errors, ["expected ;, found ["]);
}

// spec FTEF-31.34: the entity an array of fields is read through is loaded after the whole
// index, a vector's scaled to words and its component's word added, and a struct field's member
// array's after its word is added (the pinned FTEQCC's statements for the same source)
#[test]
fn an_entity_is_loaded_after_the_index_is_scaled_and_offset() {
    let p = fte_progs(
        "#pragma target fte\nentity self; .entity owner; .vector va[2]; float x; float i;\n\
         struct S { float b; float a[3]; }; .S sf;\n\
         void() f = { x = self.owner.va[i].y; };\nvoid() g = { x = self.owner.sf.a[i]; };\n",
    );
    assert_eq!(
        names_in(&p, "f"),
        [
            "CONV_FI",
            "BOUNDCHECK",
            "MUL_I",
            "ADD_I",
            "LOADF_ENT",
            "LOADA_FLD",
            "LOADF_F"
        ]
    );
    assert_eq!(
        names_in(&p, "g"),
        [
            "CONV_FI",
            "BOUNDCHECK",
            "ADD_I",
            "LOADF_ENT",
            "LOADA_FLD",
            "LOADF_F"
        ]
    );
    // The field is read from the entity the moved load gives, at the field the index selects.
    let f = body(&p, "f");
    assert_eq!((f[6].a, f[6].b), (f[4].c, f[5].c));
    let g = body(&p, "g");
    assert_eq!((g[5].a, g[5].b), (g[3].c, g[4].c));
}

// spec FTEF-31.34: the entity an array of fields is read through is loaded after an index that
// calls, the call's value still read from the return global, and after one that branches,
// whose jumps land where they did
#[test]
fn an_entity_is_loaded_after_an_index_that_calls() {
    let p = fte_progs(&format!(
        "{INDEXED_HEADER}void() f = {{ self.owner.slots[pick()] = 5; }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        [
            "CALL0",
            "CONV_FI",
            "BOUNDCHECK",
            "LOADF_ENT",
            "LOADA_FLD",
            "STOREF_F"
        ]
    );
    let f = body(&p, "f");
    assert_eq!(f[1].a, 1, "the call's value");
    assert_eq!((f[5].a, f[5].b), (f[3].c, f[4].c));
    let p = fte_progs(&format!(
        "{INDEXED_HEADER}void() f = {{ while (n) {{ n = self.owner.slots[(n > 2) ? 0 : 1]; }} }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        [
            "IFNOT_F",
            "GT_F",
            "IFNOT",
            "STORE_F",
            "GOTO",
            "STORE_F",
            "CONV_FI",
            "BOUNDCHECK",
            "LOADF_ENT",
            "LOADA_FLD",
            "LOADF_F",
            "GOTO"
        ]
    );
    let f = body(&p, "f");
    // The loop's jumps past and back over the whole body, the `?:`'s over its arms.
    let jumps = [f[0].b, f[2].b, f[4].a, f[11].a];
    assert_eq!(jumps, [12, 3, 2, 65525]);
}

// spec FTEF-30.11: `sizeof` of an operand that calls drops the call, and a later call copies
// no value of it out of the return global
#[test]
fn sizeof_of_a_call_leaves_no_call_to_copy() {
    let p = fte_progs(&format!(
        "{INDEXED_HEADER}void() f = {{ x = sizeof(pick()) + other(); }};\n"
    ));
    assert_eq!(names_in(&p, "f"), ["CALL0", "ADD_F"]);
}

// spec FTEF-6.31: a value copied by its size from a call's value reads the return global, and
// the next call copies nothing out of it
#[test]
fn a_copy_of_a_calls_value_is_not_copied_again() {
    let p = fte_progs(&format!(
        "{INDEXED_HEADER}__double d;\n__double() wide = #3;\n\
         void() f = {{ d = wide(); x = other(); }};\n"
    ));
    let names = names_in(&p, "f");
    assert_eq!(names.iter().filter(|n| n.starts_with("CALL")).count(), 2);
    assert_eq!(names.len(), 4, "{names:?}");
}

// spec FTEF-9.29: a member of a type FTEQCC has no pool for, an accessor's, a truth value's or
// a narrow integer's, is refused where its class is declared
#[test]
fn a_member_of_a_type_with_no_pool_is_refused_at_its_class() {
    for member in ["_Bool b;", "__int8 c;", "__int16 s;"] {
        let source = format!(
            "{CLASS_HEADER}float before;\nclass A {{ float f; {member} }};\n\
             void(A a) use = {{ a.f = 1; }};\n"
        );
        let class = source.find("class A").unwrap();
        match compile_fteqcc(&source) {
            Err(CompileError::Internal {
                internal: Internal::Unsupported,
                span,
                ..
            }) => assert!(span.start >= class, "{member}: at {span:?}"),
            other => panic!("{member}: {:?}", other.map(drop)),
        }
    }
}

const HEXEN2_ARRAYS: &str = "entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
    void end_sys_fields;\nfloat x; float n; vector v; string s; entity e;\n\
    typedef struct { float a; float b; vector c; } st_t;\nst_t one;\n\
    float arr[4]; vector vs[3]; string ss[2]; entity es[2]; st_t sts[2];\n\
    void(string m) error = #10;\nvoid(st_t taken) take = #20;\n";

// spec FTEF-31.35: on a target with `OP_FETCH_GBL_*` an element at an index that is no constant
// is fetched by its type, a vector's index divided by 3 and a struct's words one at a time
#[test]
fn hexen2_fetches_an_element_by_its_type() {
    let p = fte_progs(&format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}\
         void() f = {{ x = arr[n]; v = vs[n]; s = ss[n]; e = es[n]; }};\n\
         void() g = {{ one = sts[n]; }};\nvoid() h = {{ x = sts[n].b; v = sts[n].c; }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        [
            "FETCH_GBL_F",
            "MUL_F",
            "DIV_F",
            "FETCH_GBL_V",
            "FETCH_GBL_S",
            "FETCH_GBL_E"
        ]
    );
    let f = body(&p, "f");
    assert_eq!(
        (f[0].a, f[0].b, f[0].c),
        (global(&p, "arr"), global(&p, "n"), global(&p, "x"))
    );
    assert_eq!(
        names_in(&p, "g"),
        [
            "MUL_F",
            "FETCH_GBL_F",
            "ADD_F",
            "FETCH_GBL_F",
            "ADD_F",
            "FETCH_GBL_F",
            "ADD_F",
            "FETCH_GBL_F",
            "ADD_F",
            "FETCH_GBL_F",
            "STORE_V",
            "STORE_F",
            "STORE_F"
        ]
    );
    let g = body(&p, "g");
    // Each word is fetched from the array's start, at the index plus the word.
    assert!(g.iter().skip(1).step_by(2).take(5).all(|s| s.a == g[1].a));
    assert_eq!((g[3].c, g[9].c), (g[1].c + 1, g[1].c + 4));
    assert_eq!(
        names_in(&p, "h"),
        [
            "MUL_F",
            "ADD_F",
            "FETCH_GBL_F",
            "MUL_F",
            "ADD_F",
            "DIV_F",
            "FETCH_GBL_V"
        ]
    );
}

// spec FTEF-31.35: where calls take their first two arguments as operands, the setter is called
// with the index and the value, and a struct's first three words through a value of their own
#[test]
fn hexen2_calls_a_setter_by_its_operands() {
    let p = fte_progs(&format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}\
         void() f = {{ arr[n] = 3; vs[n] = v; }};\nvoid() g = {{ sts[n] = one; }};\n"
    ));
    assert_eq!(names_in(&p, "f"), ["CALL2", "MUL_F", "DIV_F", "CALL2"]);
    let f = body(&p, "f");
    assert_eq!(
        (f[0].a, f[0].b, f[0].c),
        (
            global(&p, "ArraySet*arr"),
            global(&p, "n"),
            immediate(&p, 3.0)
        )
    );
    assert_eq!((f[3].b, f[3].c), (f[2].c, global(&p, "v")));
    assert_eq!(
        names_in(&p, "g"),
        ["MUL_F", "STORE_V", "STORE_F", "STORE_F", "CALL3"]
    );
    let g = body(&p, "g");
    let one = global(&p, "one");
    assert_eq!((g[1].a, g[2].a, g[3].a), (one, one + 3, one + 4));
    // The words left after the three are the third parameter's slot.
    assert_eq!((g[2].b, g[3].b), (10, 11));
    assert_eq!((g[4].b, g[4].c), (g[0].c, g[1].b));
    // The setter's bounds error is called by its operand too.
    let setter = body(&p, "ArraySet*arr");
    let error = setter[setter.len() - 2];
    assert_eq!(names_in(&p, "ArraySet*arr")[setter.len() - 2], "CALL1");
    assert_eq!(error.a, global(&p, "error"));
    assert!(error.b > 0);
}

// spec FTEF-32.33: a struct's words left for a slot that is the call's operand are stored a
// word at a time to the words of one value, which is the operand
#[test]
fn a_structs_last_words_are_stored_to_the_operands_value() {
    let p = fte_progs(&format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}void() f = {{ take(one); }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        ["STORE_V", "STORE_F", "STORE_F", "CALL2"]
    );
    let f = body(&p, "f");
    let one = global(&p, "one");
    assert_eq!((f[0].a, f[1].a, f[2].a), (one, one + 3, one + 4));
    assert_eq!(f[2].b, f[1].b + 1);
    assert_eq!((f[3].b, f[3].c), (f[0].b, f[1].b));
}

// spec FTEF-31.36: the index of an array's getter and setter is divided by 3 for an array of
// vectors only, so a vector member of an array of structs is stored at its word and read a
// word at a time
#[test]
fn a_vector_member_of_an_element_is_not_divided() {
    let p = fte_progs(&format!(
        "{HEXEN2_ARRAYS}void() f = {{ sts[n].c = v; }};\nvoid() g = {{ v = sts[n].c; }};\n\
         void() h = {{ vs[n] = v; v = vs[n]; }};\n"
    ));
    assert_eq!(names_in(&p, "f"), ["MUL_F", "ADD_F", "STORE_V", "CALL2"]);
    assert_eq!(
        names_in(&p, "g"),
        [
            "MUL_F", "ADD_F", "STORE_F", "CALL1", "STORE_F", "ADD_F", "CALL1", "STORE_F", "ADD_F",
            "CALL1", "STORE_F", "STORE_V"
        ]
    );
    assert_eq!(
        names_in(&p, "h"),
        [
            "MUL_F", "DIV_F", "STORE_V", "CALL2", "MUL_F", "DIV_F", "CALL1", "STORE_V"
        ]
    );
}

// spec FTEF-31.35: with no `error` defined the bounds error calls the function an integer
// constant of every bit set numbers
#[test]
fn a_bounds_error_with_no_error_function_calls_minus_one() {
    let p = fte_progs(
        "void end_sys_globals;\nvoid end_sys_fields;\nfloat n;\nfloat arr[4];\n\
         void() f = { arr[n] = 3; };\n",
    );
    let setter = body(&p, "ArraySet*arr");
    let call = setter[setter.len() - 2];
    assert_eq!(names_in(&p, "ArraySet*arr")[setter.len() - 2], "CALL1");
    assert_eq!(words(&p, call.a, 1), [u32::MAX]);
}

const STRUCT_FIELDS: &str = "entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
    void end_sys_fields;\nfloat x; vector v; entity e;\n\
    typedef struct { float a; float b; } two_t;\ntwo_t pair; two_t pairs[3];\n\
    typedef struct { float a; float b; vector c; } st_t;\nst_t one;\n\
    .two_t pf; .st_t sf;\nvoid(__out two_t o) give = #40;\n";

// spec FTEF-6.34: a struct that is an entity's field is loaded in pieces from the field's
// words, and a member of it is the field at the member's word
#[test]
fn a_struct_field_is_loaded_in_pieces() {
    let p = fte_progs(&format!(
        "{STRUCT_FIELDS}void() f = {{ one = e.sf; }};\nvoid() g = {{ pair = self.pf; }};\n\
         void() h = {{ x = e.sf.b; v = e.sf.c; }};\n"
    ));
    let (sf, pf) = (global(&p, "sf"), global(&p, "pf"));
    assert_eq!(
        names_in(&p, "f"),
        [
            "LOADF_V", "LOADF_F", "LOADF_F", "STORE_V", "STORE_F", "STORE_F"
        ]
    );
    let f = body(&p, "f");
    assert_eq!((f[0].b, f[1].b, f[2].b), (sf, sf + 3, sf + 4));
    assert_eq!((f[1].c, f[2].c), (f[0].c + 3, f[0].c + 4));
    assert_eq!((f[3].a, f[4].a, f[5].a), (f[0].c, f[1].c, f[2].c));
    assert_eq!(
        names_in(&p, "g"),
        ["LOADF_F", "LOADF_F", "STORE_F", "STORE_F"]
    );
    let g = body(&p, "g");
    assert_eq!((g[0].b, g[1].b), (pf, pf + 1));
    assert_eq!((g[2].a, g[3].a), (g[0].c, g[1].c));
    assert_eq!(names_in(&p, "h"), ["LOADF_F", "LOADF_V"]);
    let h = body(&p, "h");
    assert_eq!((h[0].b, h[1].b), (sf + 1, sf + 2));
}

// spec FTEF-6.34: a store to a struct that is an entity's field is its pieces, each through the
// address of the field at the piece's word, or by `OP_STOREF_*` where the target has it; an
// out parameter comes back to one from its slot's words, and to an element at its own words
#[test]
fn a_struct_field_is_stored_in_pieces() {
    let p = fte_progs(&format!(
        "{STRUCT_FIELDS}void() f = {{ self.sf = one; }};\nvoid() g = {{ e.sf.c = v; }};\n\
         void() h = {{ give(self.pf); }};\nvoid() k = {{ give(pairs[2]); }};\n"
    ));
    let (sf, pf, one) = (global(&p, "sf"), global(&p, "pf"), global(&p, "one"));
    assert_eq!(
        names_in(&p, "f"),
        [
            "FLDADDRESS",
            "STOREP_V",
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    let f = body(&p, "f");
    assert_eq!((f[0].b, f[2].b, f[4].b), (sf, sf + 3, sf + 4));
    assert_eq!((f[1].a, f[3].a, f[5].a), (one, one + 3, one + 4));
    assert_eq!((f[1].b, f[3].b, f[5].b), (f[0].c, f[2].c, f[4].c));
    assert_eq!(names_in(&p, "g"), ["FLDADDRESS", "STOREP_V"]);
    assert_eq!(body(&p, "g")[0].b, sf + 2);
    assert_eq!(
        names_in(&p, "h"),
        ["CALL1", "FLDADDRESS", "STOREP_F", "FLDADDRESS", "STOREP_F"]
    );
    let h = body(&p, "h");
    assert_eq!((h[1].b, h[3].b), (pf, pf + 1));
    assert_eq!((h[2].a, h[4].a), (4, 5));
    assert_eq!(names_in(&p, "k"), ["CALL1", "STORE_F", "STORE_F"]);
    let k = body(&p, "k");
    let pairs = global(&p, "pairs");
    assert_eq!((k[1].b, k[2].b), (pairs + 4, pairs + 5));
    let p = fte_progs(&format!(
        "#pragma target fte\n{STRUCT_FIELDS}void() f = {{ self.sf = one; one = e.sf; }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        [
            "STOREF_V",
            "STOREF_I64",
            "LOADF_V",
            "LOADF_I64",
            "STORE_V",
            "STORE_I64"
        ]
    );
}

// spec FTEF-14.81: `__FUNC__` beside a string literal, or another of itself, is a part of the
// one string they make: the function's name inside one, `<NO FUNCTION>` outside
#[test]
fn func_beside_a_string_is_part_of_it() {
    let p = fte_progs(
        "void end_sys_globals;\nvoid end_sys_fields;\nstring s;\nstring g = \"g:\" __FUNC__;\n\
         void() fname = { s = \"pre:\" __FUNC__; s = __FUNC__ \":post\"; \
         s = \"a\" __func__ \"b\"; s = __FUNC__ __FUNC__; s = __FUNC__; };\n",
    );
    let text = |ofs: i32| {
        let word = i32::try_from(words(&p, ofs, 1)[0]).unwrap();
        super::string(&p, word)
    };
    let stored: Vec<String> = body(&p, "fname")
        .iter()
        .take(5)
        .map(|s| text(s.a))
        .collect();
    assert_eq!(
        stored,
        ["pre:fname", "fname:post", "afnameb", "fnamefname", "fname"]
    );
    assert_eq!(text(global(&p, "g")), "g:<NO FUNCTION>");
}

const FIELD_FORMS: &str = "float sf_y;\ntypedef struct { float a; float b; float c; } s3_t;\n\
    s3_t three; .s3_t f3; st_t sts[2];\nvoid(st_t t) take = #51;\n\
    void(__out st_t o) give5 = #42;\nvoid(__out st_t o, float f) give5f = #43;\n";

// spec FTEF-6.34: a struct field of one load's words is loaded into the definition it is stored
// to, a component of a vector member is the field at its word whatever other definition has
// the component's name, and a struct field as an argument is not written
#[test]
fn a_struct_field_of_one_load_folds_into_its_store() {
    let p = fte_progs(&format!(
        "{STRUCT_FIELDS}{FIELD_FORMS}void() f = {{ three = e.f3; }};\n\
         void() g = {{ x = e.sf.c.y; }};\n"
    ));
    assert_eq!(names_in(&p, "f"), ["LOADF_V"]);
    assert_eq!(body(&p, "f")[0].c, global(&p, "three"));
    assert_eq!(body(&p, "g")[0].b, global(&p, "sf") + 3);
    let refused = compile_fteqcc(&format!(
        "{STRUCT_FIELDS}{FIELD_FORMS}void() f = {{ take(e.sf); }};\n"
    ));
    assert!(refused.is_err());
}

// spec FTEF-32.24: an `__out` argument takes one slot whatever its words, so the call counts
// it once and the argument after it is in the second slot
#[test]
fn an_out_struct_takes_one_slot() {
    let p = fte_progs(&format!(
        "{STRUCT_FIELDS}{FIELD_FORMS}void() f = {{ give5(self.sf); give5(sts[1]); }};\n\
         void() g = {{ give5f(one, 3); }};\n"
    ));
    let names = names_in(&p, "f");
    assert_eq!(names.iter().filter(|n| **n == "CALL1").count(), 2);
    assert!(!names.contains(&"CALL2"));
    assert_eq!(
        names_in(&p, "g"),
        ["STORE_F", "CALL2", "STORE_V", "STORE_F", "STORE_F"]
    );
    assert_eq!(body(&p, "g")[0].b, 7);
}

// spec FTEF-31.19: a vector field an index selected is stored by its one statement
#[test]
fn a_selected_vector_field_is_stored_by_one_statement() {
    let p = fte_progs(
        "#pragma target fte\nentity self;\nvoid end_sys_globals;\n.float modelindex;\n\
         void end_sys_fields;\nfloat n; vector v;\n.vector vslots[4];\n\
         void() f = { self.vslots[n] = v; };\n",
    );
    assert_eq!(names_in(&p, "f").last().copied(), Some("STOREF_V"));
}

// spec FTEF-31.35: a value still in the return global is copied out before the setter's call,
// which reads the copy, and a member array of a struct, which has no length prefix, is not
// fetched
#[test]
fn hexen2_copies_a_calls_value_before_the_setters_call() {
    let p = fte_progs(&format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}float() pick = #53;\nfloat() other = #54;\n\
         void() f = {{ arr[pick()] = other(); }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        ["CALL0", "STORE_F", "CALL0", "STORE_F", "CALL2"]
    );
    let f = body(&p, "f");
    assert_eq!((f[4].b, f[4].c), (f[1].b, f[3].b));
    let member = format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}typedef struct {{ float a; float m[2]; }} ms_t;\n\
         ms_t mone;\nvoid() f = {{ x = mone.m[n]; }};\n"
    );
    assert!(compile_fteqcc(&member).is_err());
}

// spec FTEF-14.81: a constant fold reads the joined string, and inside a function a constant's
// initialiser that joins `__FUNC__` is not written; spec FTEF-6.55: a small store is written
// only where the target stores at an offset
#[test]
fn a_fold_reads_the_string_joined_with_func() {
    let p = fte_progs(
        "void end_sys_globals;\nvoid end_sys_fields;\nfloat x; float y;\n\
         float(string s) strlen = #2;\n\
         void() plain = { x = strlen(\"pre:\" __FUNC__); y = sizeof(\"ab\" __FUNC__); };\n",
    );
    let f = body(&p, "plain");
    assert_eq!(f[0].a, immediate(&p, 9.0));
    assert_eq!(f[1].a, immediate(&p, 8.0));
    assert!(
        compile_fteqcc(
            "void(string s) say = #1;\n\
             void() g = { const string cs = \"C:\" __FUNC__; say(cs); };\n"
        )
        .is_err()
    );
    assert!(
        compile_fteqcc(
            "typedef struct { __int8 a; } s_t;\ns_t g;\nvoid(s_t *p) f = { *p = g; };\n"
        )
        .is_err()
    );
}

// spec FTEF-12.23: a global's literal value is read with the flags in force where it stands:
// under `qccx` a hexadecimal number is the float whose bits it is
#[test]
fn a_literal_value_is_read_with_its_flags() {
    let progs = super::fte_progs(
        "#pragma flag enable qccx\nfloat f = 0x3f800000;\nfloat h;\nvoid() g = { h = f; };\n",
    );
    let ofs = usize::try_from(super::global(&progs, "f")).unwrap();
    assert_eq!(progs.globals[ofs].bits(), 0x3f80_0000);
}

/// Where each `STORE_F` of a float constant stores it, by the constant: the oracle's annotation
/// of the same programs names each target `NAME+N`.
fn float_stores(progs: &ProgsFile) -> Vec<(f32, i32)> {
    let store = u32::try_from(qc_progs::Op::StoreF.number()).unwrap();
    progs
        .statements
        .iter()
        .filter(|s| s.op == store)
        .map(|s| {
            let value = f32::from_bits(progs.globals[usize::try_from(s.a).unwrap()].bits());
            (value, s.b)
        })
        .collect()
}

// spec FTEF-6.36: a struct member's size that is a constant's name, another expression or a
// `sizeof` is folded, and the struct's layout counts it
#[test]
fn a_member_array_sized_by_an_expression_is_folded() {
    for size in ["N", "3*4", "sizeof(vector)"] {
        let compiled = compile_fteqcc(&format!(
            "#pragma target fte\nconst float N = 12;\nstruct S {{ float m[{size}]; }};\nS s;\n\
             float after;\nvoid() t = {{ s.m[11] = 2; after = sizeof(S); }};\n"
        ))
        .unwrap();
        let p = &compiled.progs;
        let stores = float_stores(p);
        assert!(
            stores.contains(&(2.0, global(p, "s") + 11)),
            "{size}: {stores:?}"
        );
        assert!(
            stores.contains(&(48.0, global(p, "after"))),
            "{size}: {stores:?}"
        );
    }
}

// spec FTEF-6.38: an anonymous member's members are stored at its place and their own, and
// their records are named after its empty name
#[test]
fn an_anonymous_members_members_are_the_structs() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nfloat r;\nstruct S { float k; struct { float a; float b[3]; }; \
         union { float c; struct { float x; float y; }; }; };\nS s;\nvoid() t = { s.b[2] = 4; \
         s.a = 1; s.y = 5; r = s.x; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let k = global(p, "s.k");
    for (name, word) in [
        ("s..a", 1),
        ("s..b[0]", 2),
        ("s..b[2]", 4),
        ("s..c", 5),
        ("s...x", 5),
        ("s...y", 6),
    ] {
        assert_eq!(global(p, name), k + word, "{name}");
    }
    let stores = float_stores(p);
    for (value, word) in [(4.0, 4), (1.0, 1), (5.0, 6)] {
        assert!(stores.contains(&(value, k + word)), "{word}: {stores:?}");
    }
}

// spec FTEF-19.88: of the records at one word only the first is saved, a union's first member
#[test]
fn a_unions_later_members_are_not_saved() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nunion U { float a; float b; vector v; };\nU u;\n\
         struct S { float k; union { struct { float x; float y; }; float c; }; };\nS s;\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let saved = |name: &str| {
        p.global_defs
            .iter()
            .find(|d| string(p, d.s_name) == name)
            .map(|d| d.type_bits & PROGS_DEF_SAVEGLOBAL != 0)
            .unwrap()
    };
    for (name, expected) in [
        ("u.a", true),
        ("u.b", false),
        ("u.v", false),
        ("s.k", true),
        ("s...x", true),
        ("s...y", true),
        ("s..c", false),
    ] {
        assert_eq!(saved(name), expected, "{name}");
    }
}

/// The field records of `p`, each its name and field, in the order written.
fn field_records(p: &ProgsFile) -> Vec<(String, u32)> {
    p.field_defs
        .iter()
        .map(|d| (string(p, d.s_name), d.ofs))
        .collect()
}

/// The field records `expected` names, each its name and field.
fn named_fields(expected: &[(&str, u32)]) -> Vec<(String, u32)> {
    expected
        .iter()
        .map(|(name, field)| ((*name).to_owned(), *field))
        .collect()
}

// spec FTEF-6.39: a field of a struct type takes its words of fields, written as its members'
// fields, an array member's elements and a union member's first member alone, each global
// holding its field
#[test]
fn a_struct_fields_members_are_fields() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity self;\n.float health;\nstruct S { float a; float b[2]; \
         union { float u; string w; } n; };\n.S fs;\n.float after;\nvoid() g = { float i = 1; \
         self.fs.a = 1; self.fs.b[1] = 2; self.fs.b[i] = 3; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let expected = [
        ("", 0),
        ("health", 0),
        ("fs.a", 1),
        ("fs.b[0]", 2),
        ("fs.b[1]", 3),
        ("fs.n.u", 4),
        ("after", 5),
    ];
    assert_eq!(field_records(p), named_fields(&expected));
    for (name, field) in expected.iter().skip(2) {
        assert_eq!(words(p, global(p, name), 1), [*field], "{name}");
    }
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let fields: Vec<i32> = p.statements.iter().map(|s| s.b).collect();
    // A constant index is the element's own field.
    for name in ["fs.a", "fs.b[1]"] {
        assert!(fields.contains(&global(p, name)), "{name}: {fields:?}");
    }
    // A variable index reads the field from the field's global at the member's word.
    let load = p
        .statements
        .iter()
        .find(|s| s.op == number(qc_progs::Op::LoadaFld))
        .unwrap();
    assert_eq!(load.a, global(p, "fs.a"));
    for op in [
        qc_progs::Op::ConvFtoi,
        qc_progs::Op::Boundcheck,
        qc_progs::Op::AddI,
    ] {
        assert!(p.statements.iter().any(|s| s.op == number(op)), "{op:?}");
    }
}

// spec FTEF-6.40: `.union { ... };` and `.struct { ... };` make their named members fields at
// the next words, a union's each at its start, an anonymous member's expanded in turn, the
// next field past the furthest
#[test]
fn a_union_of_fields_is_expanded() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity self;\n.float health;\n.union { float ua; vector ub; struct \
         { float c; string d; }; };\n.struct { float sa; float sb[2]; };\n.float after;\n\
         void() g = { self.ua = 1; self.sb[1] = 2; self.d = \"x\"; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    // spec FTEF-19.89: the records are written sorted by their field, those of one field in
    // order
    let expected = [
        ("", 0),
        ("health", 0),
        ("ua", 1),
        ("ub", 1),
        ("ub_x", 1),
        ("c", 1),
        ("ub_y", 2),
        ("d", 2),
        ("ub_z", 3),
        ("sa", 4),
        ("sb[0]", 5),
        ("sb[1]", 6),
        ("after", 7),
    ];
    assert_eq!(field_records(p), named_fields(&expected));
    for (name, field) in [("ua", 1), ("c", 1), ("d", 2), ("sa", 4), ("sb[1]", 6)] {
        assert_eq!(words(p, global(p, name), 1), [field], "{name}");
    }
    assert_eq!(p.entityfields, 8);
}

// spec FTEF-6.40: a bitfield or `void` member of a struct of fields makes no field, and takes
// no word (the pinned FTEQCC's records for the same source)
#[test]
fn a_bitfield_or_void_member_makes_no_field() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity e; float x;\n.struct { float a; int b : 3; void c; float d; };\n\
         void() main = { x = e.a + e.d; };\n",
    )
    .unwrap();
    let expected = [("", 0), ("a", 0), ("d", 1)];
    assert_eq!(field_records(&compiled.progs), named_fields(&expected));
}

// spec FTEF-19.89: a record whose field is before every record's from the second goes to the
// very front, ahead of the empty record: a class's pool, numbered after every other field, is
// written before a later field
#[test]
fn a_first_field_written_late_goes_to_the_front() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity self;\nclass C : entity { float m; };\n.float x;\n\
         void() g = { C c = (C)self; c.m = 1; self.x = 2; };\n",
    )
    .unwrap();
    let expected = [("x", 0), ("", 0), ("::float[0]", 1), ("C::__mm", 1)];
    assert_eq!(field_records(&compiled.progs), named_fields(&expected));
}

// spec FTEF-6.40: in a body the fields are the function's locals, each holding its field
#[test]
fn a_bodys_union_of_fields_is_locals() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity self;\n.float health;\nvoid() g = { .union { float la; \
         float lb; }; self.la = 1; };\n.float after;\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let g = function(p, "g");
    let (la, lb) = (global(p, "la"), global(p, "lb"));
    let start = g.parm_start;
    assert!(la >= start && lb == la + 1, "{la} {lb} {start}");
    assert_eq!(words(p, la, 2), [1, 1]);
    assert_eq!(
        field_records(p),
        named_fields(&[("", 0), ("health", 0), ("after", 2)])
    );
}

// spec FTEF-6.40: a body's union of fields takes its place among the other locals
#[test]
fn a_bodys_union_of_fields_is_in_its_place_among_the_locals() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nentity self;\n.float health;\nvoid() g = { float l0; .union { \
         float la; float lb; }; float lc; self.la = 1; lc = 2; l0 = 3; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let at = |name: &str| global(p, name);
    // Read from the pinned FTEQCC's progs of the same source: l0, la, lb, lc in that order.
    let l0 = at("l0");
    assert_eq!([at("la"), at("lb"), at("lc")], [l0 + 1, l0 + 2, l0 + 3]);
}

// spec FTEF-6.37: a struct a block writes is a type of its own to the block's end, whose
// members a local of it is stored to, and another block's struct of its tag is another type
#[test]
fn a_blocks_struct_is_its_own_type() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nfloat r;\nvoid() t = { if (r) { struct S { float a; }; S s; s.a = 2; \
         r = s.a; } if (r) { struct S { string q; float b; }; S u; u.b = 3; r = u.b; } };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let stores = float_stores(p);
    assert_eq!(global(p, "u.b"), global(p, "u.q") + 1);
    for (value, name) in [(2.0, "s.a"), (3.0, "u.b")] {
        assert!(
            stores.contains(&(value, global(p, name))),
            "{name}: {stores:?}"
        );
    }
}

// spec FTEF-19.87: each later dimension of a definition's array, a global's or a local's, is
// folded as its first, a constant's name, an expression or a fraction
#[test]
fn a_later_dimension_written_as_an_expression_is_folded() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nconst float N = 3;\nfloat g[2][N];\nfloat h[N][2*2];\n\
         float k[2][2.5];\nvoid() t = { g[1][2] = 4; h[2][3] = 5; k[1][1] = 6; \
         float l[2][N]; l[1][2] = 7; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let stores = float_stores(p);
    for (value, name, at) in [(4.0, "g", 5), (5.0, "h", 11), (6.0, "k", 3), (7.0, "l", 5)] {
        assert!(
            stores.contains(&(value, global(p, name) + at)),
            "{name}: {stores:?}"
        );
    }
}

// spec FTEF-6.49: a member array named bare through a pointer, or its address, is the pointer
// plus the words to the member by `OP_ADD_PIW`, the element's words included
#[test]
fn a_member_array_through_a_pointer_is_the_pointer_plus_its_words() {
    let source = |e: &str| {
        format!(
            "#pragma target fte\nstruct S {{ float b; float a[4]; }};\nS *sp;\nfloat *q;\n\
             float i;\nvoid() main = {{ q = {e}; }};\n"
        )
    };
    // Read from the pinned FTEQCC's progs of the same sources.
    for (e, words) in [("sp->a", 1), ("&sp->a", 1), ("sp[1].a", 6), ("&sp[1].a", 6)] {
        let p = fte_progs(&source(e));
        assert_eq!(names_in(&p, "main"), ["ADD_PIW"], "{e}");
        let main = body(&p, "main");
        assert_eq!((main[0].a, main[0].c), (global(&p, "sp"), global(&p, "q")));
        assert_eq!(super::words(&p, main[0].b, 1), [words], "{e}");
    }
    let p = fte_progs(&source("sp[i].a"));
    assert_eq!(
        names_in(&p, "main"),
        ["MUL_F", "CONV_FI", "ADD_I", "ADD_PIW"]
    );
    let main = body(&p, "main");
    assert_eq!(super::words(&p, main[2].b, 1), [1]);
    assert_eq!((main[3].b, main[3].c), (main[2].c, global(&p, "q")));
}

// spec FTEF-31.37: a pointer store's float index is made an integer once, where the store is
// written, and before the `OP_ADD_PIW` of an update in place
#[test]
fn a_pointer_stores_index_is_made_an_integer_once() {
    let source =
        |s: &str| format!("#pragma target fte\nfloat *p;\nfloat i, x;\nvoid() main = {{ {s} }};\n");
    // Read from the pinned FTEQCC's progs of the same sources.
    for (statement, expected) in [
        ("p[i * 2] = x;", &["MUL_F", "CONV_FI", "STOREP_F"][..]),
        (
            "p[i * 2] += x;",
            &["MUL_F", "CONV_FI", "ADD_PIW", "ADDSTOREP_F"][..],
        ),
        (
            "p[i * 2] *= x;",
            &["MUL_F", "CONV_FI", "ADD_PIW", "MULSTOREP_F"][..],
        ),
        (
            "p[i * 2]++;",
            &[
                "MUL_F", "CONV_FI", "LOADP_F", "ADD_F", "CONV_FI", "STOREP_F",
            ][..],
        ),
    ] {
        assert_eq!(
            names_in(&fte_progs(&source(statement)), "main"),
            expected,
            "{statement}"
        );
    }
    let p = fte_progs(&source("p[i * 2] += x;"));
    let main = body(&p, "main");
    assert_eq!((main[1].a, main[2].b), (main[0].c, main[1].c));
    assert_eq!((main[2].a, main[3].b), (global(&p, "p"), main[2].c));
}

// spec FTEF-6.41: a member array of a pointer's element is read through the pointer from the
// element's word plus the member's, its index added as an integer when either is one
#[test]
fn a_pointer_elements_member_array_is_read_through_the_pointer() {
    let source = |e: &str| {
        format!(
            "#pragma target fte\nstruct S {{ float a[4]; float b; }};\nS *sp;\nfloat x, i;\n\
             void() main = {{ x = {e}; }};\n"
        )
    };
    // Read from the pinned FTEQCC's progs of the same sources.
    let p = fte_progs(&source("sp[1].a[2]"));
    assert_eq!(names_in(&p, "main"), ["LOADP_F"]);
    let main = body(&p, "main");
    assert_eq!(main[0].a, global(&p, "sp"));
    assert_eq!(super::words(&p, main[0].b, 1), [7]);
    let p = fte_progs(&source("sp[1].a[i]"));
    assert_eq!(
        names_in(&p, "main"),
        ["CONV_FI", "BOUNDCHECK", "ADD_I", "LOADP_F"]
    );
    let main = body(&p, "main");
    assert_eq!(super::words(&p, main[2].a, 1), [5]);
    assert_eq!((main[2].b, main[3].b), (main[0].c, main[2].c));
    assert_eq!(
        names_in(&fte_progs(&source("sp[i].a[2]")), "main"),
        ["MUL_F", "ADD_F", "CONV_FI", "LOADP_F"]
    );
    assert_eq!(
        names_in(&fte_progs(&source("sp[i].a[i]")), "main"),
        [
            "MUL_F",
            "CONV_FI",
            "BOUNDCHECK",
            "CONV_FI",
            "ADD_I",
            "LOADP_F"
        ]
    );
}

/// The names of the opcodes of `t`'s body, `statement`, on `target` with `NARROW_STORES`'
/// definitions.
fn op_names(target: &str, statement: &str) -> Vec<&'static str> {
    let source =
        format!("#pragma target {target}\n{NARROW_STORES}void t(void) {{ {statement} }};\n");
    statement_names(&body(&compile_fteqcc(&source).unwrap().progs, "t"))
}

/// The names of the opcodes of `statements`.
fn statement_names(statements: &[Statement]) -> Vec<&'static str> {
    statements
        .iter()
        .map(|s| {
            qc_progs::Op::ALL
                .iter()
                .find(|op| u32::try_from(op.number()).unwrap() == s.op)
                .unwrap()
                .name()
        })
        .collect()
}

const NARROW_STORES: &str = "typedef struct { __int8 c; __int8 d; float f; } nar_t;\n\
    nar_t nsarr[3];\ntypedef struct { float a; float b; } two_t;\ntwo_t st;\ntwo_t sarr[3];\n\
    two_t *ps;\n__int64 *pl;\n__int64 l;\nfloat farr[4];\nfloat f;\nint k;\nint ri;\n\
    entity self;\ntypedef struct { float a; float b; float c; } three_t;\n.three_t tfield;\n\
    three_t tt;\n.two_t sfield;\nenum class E : float { EA, EB };\nE *pe;\nE earr[4];\n\
    typedef struct { int b8:8; int c16:16; float g; } bf_t;\nbf_t bfarr[3];\nfloat *pp[2];\n\
    float *q;\ntypedef struct { float a; float b; float c; float d; float e; float g; float h; }\
    seven_t;\nseven_t *p7;\nseven_t s7;\ntypedef struct { int a:3; int b:3; } pk_t;\npk_t gs;\n\
    int x;\nnar_t ns;\nvector cv = [1, 2, 3];\nfloat *pf;\n\
    typedef struct { float a; float b; float c; float d; float e; } five_t;\nfive_t *p5;\n\
    five_t s5;\nfloat *gp;\nfloat *getp(void) = { return gp; };\n";

// spec FTEF-6.45: a 64-bit value through a pointer is `OP_STOREP_I64`, or two `OP_STOREP_FLD`
// through the pointer moved to the index and on a word where the target has neither
#[test]
fn a_64_bit_value_is_stored_through_a_pointer() {
    assert_eq!(
        op_names("fte_5768", "pl[k] = l;"),
        ["MUL_I", "STOREP_I64", "DONE"]
    );
    assert_eq!(
        op_names("fte_5529", "pl[k] = l;"),
        [
            "MUL_I",
            "ADD_PIW",
            "STOREP_FLD",
            "ADD_PIW",
            "STOREP_FLD",
            "DONE"
        ]
    );
}

// spec FTEF-6.46: a narrow member of an element at an index that is no constant is read through
// the array's address at the index counted in the member's units
#[test]
fn a_narrow_member_of_an_element_is_read_through_the_address() {
    assert_eq!(
        op_names("fte_5768", "ri = nsarr[k].d;"),
        [
            "BOUNDCHECK",
            "MUL_I",
            "ADD_PIW",
            "GLOBALADDRESS",
            "ADD_I",
            "LOADP_U8",
            "LSHIFT_I",
            "RSHIFT_I",
            "DONE"
        ]
    );
}

// spec FTEF-6.50: a struct through a pointer on a target whose stores take no offset is stored
// piece by piece through the pointer moved to the index and to each piece's word
#[test]
fn a_struct_is_stored_through_a_moved_pointer() {
    assert_eq!(
        op_names("fte_5529", "ps[k] = st;"),
        [
            "MUL_I", "ADD_PIW", "STOREP_F", "ADD_PIW", "STOREP_F", "DONE"
        ]
    );
    assert_eq!(
        op_names("fte_5768", "ps[k] = st;"),
        ["MUL_I", "STOREP_I", "ADD_I", "STOREP_I", "DONE"]
    );
    // An index of 0 adds nothing to the pointer.
    assert_eq!(
        op_names("fte_5529", "ps[0] = st;"),
        ["STOREP_F", "ADD_PIW", "STOREP_F", "DONE"]
    );
    // Seven words are two `OP_STOREP_V` and an `OP_STOREP_F`, each through the pointer moved.
    assert_eq!(
        op_names("fte_5529", "p7[k] = s7;"),
        [
            "MUL_I", "ADD_PIW", "STOREP_V", "ADD_PIW", "STOREP_V", "ADD_PIW", "STOREP_F", "DONE"
        ]
    );
    let source = format!("#pragma target fte_5529\n{NARROW_STORES}void t(void) {{ *p7 = s7; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    assert_eq!(statements[0].a, global(&progs, "s7.a"));
    assert_eq!(statements[0].b, global(&progs, "p7"));
    assert_eq!(statements[2].a, global(&progs, "s7.d"));
    assert_eq!(statements[4].a, global(&progs, "s7.h"));
}

// spec FTEF-6.18: a value of no word type, a strict enum, is stored through a pointer and
// through an element's address word by word, as a struct is
#[test]
fn a_strict_enum_is_stored_through_a_pointer_word_by_word() {
    assert_eq!(op_names("fte", "*pe = E::EB;"), ["STOREP_I", "DONE"]);
    assert_eq!(op_names("fte_5768", "pe[k] = E::EB;"), ["STOREP_I", "DONE"]);
    assert_eq!(
        op_names("fte_5529", "earr[k] = E::EB;"),
        ["BOUNDCHECK", "GLOBALADDRESS", "STOREP_F", "DONE"]
    );
    let source = format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ *pe = E::EB; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let store = body(&progs, "t")[0];
    assert_eq!(store.b, global(&progs, "pe"));
    let value = progs.globals[usize::try_from(store.a).unwrap()].bits();
    assert_eq!(f32::from_bits(value), 1.0);
}

// spec FTEF-6.51: a bitfield of an element at an index that is no constant is stored through
// the element's address as it is, not packed
#[test]
fn a_bitfield_of_an_element_is_stored_through_its_address() {
    assert_eq!(
        op_names("fte", "bfarr[k].b8 = 1;"),
        ["BOUNDCHECK", "MUL_I", "GLOBALADDRESS", "STOREP_I8", "DONE"]
    );
    assert_eq!(
        op_names("fte_5529", "bfarr[k].b8 = 1;"),
        [
            "BOUNDCHECK",
            "MUL_I",
            "GLOBALADDRESS",
            "LOADP_I",
            "BITAND_I",
            "BITOR_I",
            "STOREP_I",
            "DONE"
        ]
    );
}

// spec FTEF-31.39: on a target whose stores take no offset an element is stored through its own
// address, `OP_GLOBALADDRESS` of the array and the index, not by `ArraySet`
#[test]
fn an_element_is_stored_through_its_own_address() {
    assert_eq!(
        op_names("fte_5529", "farr[k] = f;"),
        ["BOUNDCHECK", "GLOBALADDRESS", "STOREP_F", "DONE"]
    );
    let source =
        format!("#pragma target fte_5529\n{NARROW_STORES}void t(void) {{ farr[k] = f; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    assert_eq!(statements[1].b, global(&progs, "k"));
    assert_eq!(statements[2].c, 0);
}

// spec FTEF-31.43: a struct a field holds, read by one statement, is stored by it
#[test]
fn a_struct_field_read_by_one_statement_is_stored_by_it() {
    assert_eq!(op_names("fte", "tt = self.tfield;"), ["LOADF_V", "DONE"]);
    let source =
        format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ tt = self.tfield; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    assert_eq!(body(&progs, "t")[0].c, global(&progs, "tt.a"));
    // Two `OP_LOAD_F` are read into a block and copied.
    assert_eq!(
        op_names("fte_5529", "st = self.sfield;"),
        ["LOADF_F", "LOADF_F", "STORE_F", "STORE_F", "DONE"]
    );
}

// spec FTEF-6.49: `&p[0]` of a pointer an element holds is the pointer itself, whose load a
// store folds into
#[test]
fn the_address_of_a_loaded_pointers_first_element_is_the_pointer() {
    assert_eq!(
        op_names("fte", "q = &(pp[k])[0];"),
        ["BOUNDCHECK", "LOADA_I", "DONE"]
    );
    let source =
        format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ q = &(pp[k])[0]; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    assert_eq!(body(&progs, "t")[1].c, global(&progs, "q"));
}

// spec FTEF-6.48: a packed compound assignment reads the member's bits, steps them and packs
// them back into the word
#[test]
fn a_packed_compound_assignment_packs_into_the_word() {
    assert_eq!(
        op_names("fte", "gs.b += 1;"),
        [
            "LSHIFT_I", "RSHIFT_I", "ADD_IF", "CONV_FI", "BITAND_I", "BITAND_I", "LSHIFT_I",
            "BITOR_I", "DONE"
        ]
    );
    let source = format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ gs.b += 1; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    // The joined word is written to the word the member was read from.
    let statements = body(&progs, "t");
    assert_eq!(statements[7].c, statements[0].a);
}

// spec FTEF-6.48: the value of a packed assignment is read from the member's own bits, where
// FTEQCC reads bit 0 (`x = (gs.b = 2)` shifts left by 26, FTEQCC by 29)
#[test]
fn a_packed_assignments_value_is_read_from_its_own_bits() {
    let source =
        format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ x = (gs.b = 2); }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    assert_eq!(
        op_names("fte", "x = (gs.b = 2);"),
        ["BITAND_I", "BITOR_I", "LSHIFT_I", "RSHIFT_I", "DONE"]
    );
    let shift = |at: usize| progs.globals[usize::try_from(statements[at].b).unwrap()].bits();
    assert_eq!(shift(2), 26);
    assert_eq!(shift(3), 29);
    assert_eq!(statements[3].c, global(&progs, "x"));
}

// spec FTEF-6.49: `&p[0]` is the pointer itself whatever holds it: a definition, a parameter or
// a call's return value
#[test]
fn the_address_of_a_first_element_is_the_pointer_wherever_it_is() {
    let source = format!(
        "#pragma target fte\n{NARROW_STORES}void u(float *a) = {{ q = &a[0]; }};\n\
         void t(void) {{ q = &gp[0]; q = &getp()[0]; }};\n"
    );
    let progs = compile_fteqcc(&source).unwrap().progs;
    let t = body(&progs, "t");
    assert_eq!(statement_names(&t), ["STORE_P", "CALL0", "STORE_P", "DONE"]);
    assert_eq!(
        (t[0].a, t[0].b),
        (global(&progs, "gp"), global(&progs, "q"))
    );
    // The return value, `OFS_RETURN`.
    assert_eq!((t[2].a, t[2].b), (1, global(&progs, "q")));
    let u = body(&progs, "u");
    assert_eq!(statement_names(&u), ["STORE_P", "DONE"]);
    let parameter = function(&progs, "u").parm_start;
    assert_eq!((u[0].a, u[0].b), (parameter, global(&progs, "q")));
}

// spec FTEF-31.43: a load a store folded into keeps no block of temporaries: the body's shared
// temporaries are the bounds check's and the index's, three words, where a block left behind
// would add the struct's two
#[test]
fn a_folded_struct_load_takes_no_temporary() {
    // A five-word struct is read into a block and copied, which keeps its block beside the
    // folded one's dropped: its five words and the folded load's three.
    for (statement, words) in [
        ("st = sarr[k];", 3),
        ("sarr[1] = sarr[k];", 3),
        ("s5 = *p5; st = sarr[k];", 8),
    ] {
        let source =
            format!("#pragma target fte_5768\n{NARROW_STORES}void t(void) {{ {statement} }};\n");
        let progs = compile_fteqcc(&source).unwrap().progs;
        let blocks = progs
            .functions
            .iter()
            .map(|f| f.parm_start.saturating_add(f.locals))
            .max()
            .unwrap();
        let temporaries = progs.globals.len() - usize::try_from(blocks).unwrap();
        assert_eq!(temporaries, words, "{statement}");
    }
}

// spec FTEF-31.43: a struct one statement reads is stored by it into an element at a constant
// index too
#[test]
fn a_struct_read_by_one_statement_is_stored_into_an_element() {
    assert_eq!(
        op_names("fte_5768", "sarr[1] = sarr[k];"),
        ["BOUNDCHECK", "MUL_I", "LOADA_I64", "DONE"]
    );
    let source =
        format!("#pragma target fte_5768\n{NARROW_STORES}void t(void) {{ sarr[1] = sarr[k]; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    assert_eq!(body(&progs, "t")[2].c, global(&progs, "sarr") + 2);
}

// spec FTEF-31.48: the address of a component of a constant vector named by member is the
// vector's word, and its value is read from that word
#[test]
fn a_constant_vectors_component_is_addressed_in_the_vector() {
    let source = format!(
        "#pragma target fte\n{NARROW_STORES}void t(void) {{ pf = &cv.y; f = cv[1]; f = cv.z; }};\n"
    );
    let progs = compile_fteqcc(&source).unwrap().progs;
    let t = body(&progs, "t");
    assert_eq!(
        statement_names(&t),
        ["GLOBALADDRESS", "STORE_F", "STORE_F", "DONE"]
    );
    assert_eq!(
        (t[0].a, t[0].c),
        (global(&progs, "cv"), global(&progs, "pf"))
    );
    // The vector is its own immediate, so each value is read from the vector's word, as the
    // pinned FTEQCC reads it.
    let cv = global(&progs, "cv");
    assert_eq!((t[1].a, t[2].a), (cv + 1, cv + 2));
}

// spec FTEF-6.48: a narrow member read directly, or of an element at a constant index, is read at
// its own byte of the word: the second byte shifted left by 16 and right by 24
#[test]
fn a_narrow_member_is_read_at_its_own_byte() {
    for statement in ["ri = ns.d;", "ri = nsarr[1].d;"] {
        let source =
            format!("#pragma target fte\n{NARROW_STORES}void t(void) {{ {statement} }};\n");
        let progs = compile_fteqcc(&source).unwrap().progs;
        let t = body(&progs, "t");
        assert_eq!(
            statement_names(&t),
            ["LSHIFT_I", "RSHIFT_I", "DONE"],
            "{statement}"
        );
        let shift = |at: usize| progs.globals[usize::try_from(t[at].b).unwrap()].bits();
        assert_eq!((shift(0), shift(1)), (16, 24), "{statement}");
    }
}

// spec FTEF-6.50: a target whose stores take no offset but which has `OP_STOREP_I64` stores each
// two words left by it, after the three-word pieces
#[test]
fn a_struct_through_a_moved_pointer_pairs_words_where_it_can() {
    let target = "fte_5529\n#pragma opcode enable STOREP_I64";
    assert_eq!(op_names(target, "*ps = st;"), ["STOREP_I64", "DONE"]);
    assert_eq!(
        op_names(target, "*p5 = s5;"),
        ["STOREP_V", "ADD_PIW", "STOREP_I64", "DONE"]
    );
}

// spec FTEF-31.43: a struct one statement reads is stored by that statement
#[test]
fn a_struct_read_by_one_statement_is_stored_by_it() {
    assert_eq!(
        op_names("fte_5768", "st = sarr[k];"),
        ["BOUNDCHECK", "MUL_I", "LOADA_I64", "DONE"]
    );
    let source =
        format!("#pragma target fte_5768\n{NARROW_STORES}void t(void) {{ st = sarr[k]; }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    assert_eq!(body(&progs, "t")[2].c, global(&progs, "st.a"));
    // A struct read by two statements is read into a block and copied.
    assert_eq!(
        op_names("fte_5529", "st = sarr[k];"),
        [
            "BOUNDCHECK",
            "MUL_I",
            "LOADA_I",
            "LOADA_I",
            "STORE_F",
            "STORE_F",
            "DONE"
        ]
    );
}

// spec FTEF-6.18, FTE-18.13: `*pf() = gf()` copies the pointer out of `RETURN` before `gf` is
// called, and stores through the copy, as the pinned FTEQCC writes it
#[test]
fn a_pointer_a_call_made_is_stored_through_its_copy() {
    let p = fte_progs(
        "#pragma target fte\nfloat*() pf = #1; float() gf = #2;\nvoid() t = { *pf() = gf(); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            Opcode::Call0,
            Opcode::StoreF,
            Opcode::Call0,
            Opcode::StorepF,
            Done
        ])
    );
    // The return value, `OFS_RETURN`.
    assert_eq!(t[1], st(Opcode::StoreF, 1, t[1].b, 0));
    assert_eq!(t[3], st(Opcode::StorepF, 1, t[1].b, 0));
}

// spec FTEF-18.31: `until (e) s` repeats `s` while `e` is false, and `do s until (e);` loops
// back while `e` is false; a constant test is no test (FTEF-34.3). FTEQCC's output for this
// body under `#pragma target fte`.
#[test]
fn until_loops_repeat_while_their_test_fails() {
    let p = fte_progs(
        "#pragma target fte\n#pragma keyword enable until\nfloat g;\n\
         void() t = { until (g) g = 1; do g = 2; until (g); until (1) g = 3; \
         until (0) { if (g) break; } do g = 4; until (0); do g = 5; until (1); };\n",
    );
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let g = global(&p, "g");
    let statements = body(&p, "t");
    let shape: Vec<(u32, i32, i32)> = statements.iter().map(|s| (s.op, s.a, s.b)).collect();
    // A backward jump is its 16-bit word: -2 is 65534.
    let back = |n: i32| 0x1_0000 - n;
    assert_eq!(
        shape,
        [
            (number(qc_progs::Op::IfF), g, 3),
            (number(qc_progs::Op::StoreF), immediate(&p, 1.0), g),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 2.0), g),
            (number(qc_progs::Op::IfnotF), g, back(1)),
            (number(qc_progs::Op::Goto), 3, 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 3.0), g),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::IfnotF), g, 2),
            (number(qc_progs::Op::Goto), 2, 0),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 4.0), g),
            (number(qc_progs::Op::Goto), back(1), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 5.0), g),
            (number(qc_progs::Op::Done), 0, 0),
        ]
    );
}

// spec FTEF-6.18: a pointer is stored through a pointer by `OP_STOREP_P` or `OP_STOREP_I`
// where the target has one, else by `OP_STOREP_FLD`; `OP_STOREP_P` is written as
// `OP_STOREP_I` (FTEF-27.9). FTEQCC's output for this body under each target.
#[test]
fn a_pointer_is_stored_through_a_pointer_by_the_targets_opcode() {
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    for (target, store) in [
        ("fte", qc_progs::Op::StorepI),
        ("fte_6614", qc_progs::Op::StorepI),
        ("qss", qc_progs::Op::StorepFld),
    ] {
        let p = fte_progs(&format!(
            "#pragma target {target}\nint *p; int **pp; int i;\n\
             void() t = {{ *p = i; *pp = p; }};\n"
        ));
        let (p_at, pp, i) = (global(&p, "p"), global(&p, "pp"), global(&p, "i"));
        let shape: Vec<(u32, i32, i32)> = body(&p, "t").iter().map(|s| (s.op, s.a, s.b)).collect();
        assert_eq!(
            shape,
            [
                (number(store), i, p_at),
                (number(store), p_at, pp),
                (number(qc_progs::Op::Done), 0, 0),
            ],
            "{target}"
        );
    }
    // A pointer field on a target with no field stores, through the field's address.
    for (target, store) in [
        ("fte_5529", qc_progs::Op::StorepI),
        ("standard", qc_progs::Op::StorepFld),
    ] {
        let p = fte_progs(&format!(
            "#pragma target {target}\n.int *pf; entity e; int *p;\nvoid() t = {{ e.pf = p; }};\n"
        ));
        let (e, pf, from) = (global(&p, "e"), global(&p, "pf"), global(&p, "p"));
        let t = body(&p, "t");
        let address = t[0].c;
        let shape: Vec<(u32, i32, i32, i32)> = t.iter().map(|s| (s.op, s.a, s.b, s.c)).collect();
        assert_eq!(
            shape,
            [
                (number(qc_progs::Op::Address), e, pf, address),
                (number(store), from, address, 0),
                (number(qc_progs::Op::Done), 0, 0, 0),
            ],
            "{target}"
        );
    }
}

// spec FTEF-6.36: a member's size folded from a `__double` constant is that double's value:
// FTEQCC lays `m[E + E]` and `k[E * E]` out as 6 and 9 floats, `sizeof(S)` 60.
// spec FTEF-19.81: a double constant's value is its two words.
#[test]
fn a_member_size_folded_from_a_double_constant_is_its_value() {
    let p = fte_progs(
        "#pragma target fte\nconst __double E = 3; struct S { float m[E + E]; float k[E * E]; };\n\
         S s; float x; void() t = { x = sizeof(S); };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 60.0), global(&p, "x"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.9: an argument to a `__variant` parameter, or a field of one, is stored by its
// three words, `STORE_V`, whatever its own type (FTEQCC's output, `#pragma target standard`).
#[test]
fn an_argument_to_a_variant_parameter_is_stored_by_three_words() {
    let p = fte_progs(
        "#pragma target standard\nvoid(__variant a) f = #1; .__variant vf;\n\
         void(.__variant a) h = #2; float g;\nvoid() t = { f(g); f(1); h(vf); };\n",
    );
    // OFS_PARM0.
    let parm0 = 4;
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreV, global(&p, "g"), parm0, 0),
            st(Call1, global(&p, "f"), 0, 0),
            st(StoreV, immediate(&p, 1.0), parm0, 0),
            st(Call1, global(&p, "f"), 0, 0),
            st(StoreV, global(&p, "vf"), parm0, 0),
            st(Call1, global(&p, "h"), 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.29: only a load is held back until the arguments are stored: a 16-bit element
// read by its word, shifted and masked where the target has no 16-bit load, is made where it
// is, before the next argument's statements (FTEQCC's opcodes, `#pragma target fte_5744`).
#[test]
fn only_a_load_is_held_back_past_the_next_argument() {
    let p = fte_progs(
        "#pragma target fte_5744\n__int16 a[4]; float g; void(int x, float y) f = #1;\n\
         void() t = { f(a[g], g * 2); };\n",
    );
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    assert_eq!(
        opcodes(&body(&p, "t")),
        [
            qc_progs::Op::ConvFtoi,
            qc_progs::Op::Boundcheck,
            qc_progs::Op::Globaladdress,
            qc_progs::Op::MulI,
            qc_progs::Op::AddI,
            qc_progs::Op::LoadpI,
            qc_progs::Op::LshiftI,
            qc_progs::Op::RshiftI,
            qc_progs::Op::MulF,
            qc_progs::Op::Call2h,
            qc_progs::Op::Done,
        ]
        .map(number)
    );
}

// spec FTEF-31.26: an entity's `.vector` field at an index that is no constant, on a target
// with no `LOADA_FLD`, is the float field the field's getter reads at the index, loaded from the
// entity: FTEQCC's `STORE_F i, parm0`, `CALL1 ArrayGet*absmin` and `LOAD_F goal, return, x`.
#[test]
fn vector_fields_at_a_variable_index_lower() {
    let p = fte_progs(
        "entity goal; .vector absmin; float x; float i;\nvoid() t = { x = goal.absmin[i]; };\n",
    );
    let (goal, x, i) = (global(&p, "goal"), global(&p, "x"), global(&p, "i"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, i, 4, 0),
            st(Call1, global(&p, "ArrayGet*absmin"), 0, 0),
            st(LoadF, goal, 1, x),
            st(Done, 0, 0, 0),
        ]
    );
}
