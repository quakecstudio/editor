// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-13 Arrays: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-13.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    AddF, BitAnd, Call1, Call2, Call3, DivF, Done, If, IfNot, Lt, MulF, Return, StoreF, StoreS,
    StoreV,
};

use crate::tests::fixtures::fteqcc::{STRUCT, global_words, opcodes, ops, string_word};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, compile_fteqcc, fte_progs, function, global, immediate, immediate_string,
    immediate_vector, st, string,
};
use crate::{CompileError, Internal};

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

// spec FTE-13.1: a local's braces store each part to its word in turn, a vector's components
// by `STORE_F`, folded into the statement that made it, a null from a zero.
// spec FTEF-32.13: a `const` local's braces are its value at compile time.
// spec FTEF-32.21: a `static` local's braces are its initial value, and generate nothing.
#[test]
fn local_aggregates_lower() {
    let report = fteqcc_report(
        b"float g, h; entity e, world; float(float x) r = #1;\n\
          void() t = { vector v = {r(1), g, r(3)}; vector w = {1, g, 3}; vector x = {g * 2, 0}; \
          string s[3] = {\"a\", \"b\", \"c\"}; float a[4] = {g, h, g * 2, 0}; \
          const float c[2] = {1, 2}; static float d[2] = {1, 2}; \
          vector u[2] = {[g, 1, 2], [0, 0, 0]}; entity n[2] = {e, world}; \
          g = v_x + w_x + x_x + a[1] + c[1] + d[1]; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
    // A declarator the check made no definition of makes nothing.
    let report = fteqcc_report(
        b"#pragma target hexen2\nentity self; .entity owner;\n\
          void() k = { if (self.owner) { thinktime self.owner : 0; } };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTE-13.12: an element of more than one word at an index that is no constant is read
// through the getter a word at a time; FTE-13.11: a store through the setter is read as the
// value it stores.
#[test]
fn getters_and_setters_values_lower() {
    let report = fteqcc_report(
        b"typedef struct { float a; float b; float c; float d; } s_t;\n\
          s_t sa[4]; s_t g; vector va[4]; vector v; float fa[4]; float k, x;\n\
          void() t = { g = sa[k]; v = va[k]; x = (fa[k] = 3); };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTE-13.17: a member or an element as a statement of its own computes its index and reads
// nothing, a constant chain of them nothing at all.
#[test]
fn discarded_members_and_elements_lower() {
    let report = fteqcc_report(
        b"typedef struct { float a; vector v; } s_t;\ns_t sa[4]; s_t g; float fa[4]; float k;\n\
          void() t = { sa[k].a; (sa[2].v); fa[k & 3]; g.v; sa[1].v.y; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}
