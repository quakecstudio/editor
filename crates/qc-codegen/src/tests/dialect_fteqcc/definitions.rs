// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-19 Definitions as FTEQCC makes them: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-19.

use qc_progs::opcode::Opcode::{
    AddF, Address, Done, LoadF, LoadFld, StoreF, StoreS, StoreV, StorepF,
};
use qc_progs::{Op, PROGS_DEF_SAVEGLOBAL, ProgsFile, Statement};

use crate::CompileError;
use crate::ir::Name;
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{
    field_records, float_stores, global_words, named_fields, record_type,
};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, compile_fteqcc, fte_progs, function, global, st, string, words};

// FTEF-19.78: an update of an element at a variable index reads it by `ArrayGet`, the index
// stored to its parameter and held for the store, and stores it by `ArraySet`: the index and
// the value to its parameters, then `CALL2`; a plain read folds the index into the parameter
#[test]
fn a_generated_body_updates_an_element_by_its_array_functions() {
    let source = "float i, k; float arr[4]; void() t = { arr[i * 2] -= 1; k = arr[i * 3]; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let ops: Vec<_> = generated.iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::MulF,
            Op::StoreF,
            Op::Call1,
            Op::SubF,
            Op::StoreF,
            Op::StoreF,
            Op::Call2,
            Op::MulF,
            Op::Call1,
            Op::StoreF,
            Op::Done,
        ]
    );
    let made = |at: u32| Some(Name::Made(at));
    let parameter = |slot| Some(Name::Parameter(slot));
    assert_eq!((generated[1].a, generated[1].b), (made(0), parameter(0)));
    assert_eq!((generated[4].a, generated[4].b), (made(0), parameter(0)));
    assert_eq!((generated[5].a, generated[5].b), (made(3), parameter(1)));
    assert_eq!(generated[7].c, parameter(0));
    let arr = index.id("arr");
    assert_eq!(generated[2].a, Some(Name::ArrayGet(arr)));
    assert_eq!(generated[6].a, Some(Name::ArraySet(arr)));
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
            .filter(|f| tests::string(&p, f.s_name) == "ArrayGet*a")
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

// spec FTEF-19.95: a `shared` global's own record is marked, not a field's, an element's or a
// member's
#[test]
fn a_shared_global_is_marked() {
    let p = fte_progs(
        "#pragma target fte\nentity self;\nfloat a;\nshared float common;\nshared vector way;\n\
         shared nosave float ns;\nshared void() h;\nshared .float fl;\n\
         typedef struct { float x; vector y; } s_t;\nshared s_t gs;\nshared float arr[2];\n\
         void() f = { a = common + way_x + ns + gs.x + arr[1]; self.fl = 1; h(); };\n",
    );
    let bits = |name: &str| {
        let mut defs = p.global_defs.iter();
        defs.find(|def| string(&p, def.s_name) == name)
            .map(|def| def.type_bits)
    };
    for (name, expected) in [
        ("a", 0x8002),
        ("common", 0xc002),
        ("way", 0xc003),
        ("ns", 0x4002),
        ("h", 0x4006),
        ("fl", 0x5),
        ("gs.x", 0x8002),
        ("arr[1]", 0x8002),
    ] {
        assert_eq!(bits(name), Some(expected), "{name}");
    }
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

// spec FTEF-19.55: a float or an integer stored to a vector is multiplied by `'1 1 1'`, a
// constant's folded; FTEF-29.7: a null stored to a type it has no conversion to is stored as it
// is.
#[test]
fn stored_conversions_lower() {
    let source = ".void() touch; entity self; void() f; string s; vector v; .vector vv; \
         .string ss; float x; int k;\n\
         void() t = { self.touch = __NULL__; f = __NULL__; s = __NULL__; v = 0; v = 2; \
         self.vv = 1; self.ss = __NULL__; v = x; v = k; self.vv = x; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-19.55: a float operand of a vector operator is cast to a vector, each component
// the float, so a constant's operation folds over all three components
#[test]
fn a_float_operand_of_a_vector_operator_is_cast_to_each_component() {
    let p = fte_progs("vector v, w;\nvoid() f = { v = '5 2 5' ^ 10; w = '1 2 3' ^ 6 ^ 3; };\n");
    let stored: Vec<_> = body(&p, "f")
        .iter()
        .filter(|s| s.op == u32::from(StoreV.number()))
        .map(|s| words(&p, s.a, 3))
        .collect();
    let expected = [[15.0_f32, 8.0, 15.0], [4.0, 7.0, 6.0]].map(|v| v.map(f32::to_bits).to_vec());
    assert_eq!(stored, expected);
}

// spec FTEF-13.14: a character constant of a UTF-8 sequence, in an expression or a global's
// initialiser, is the sequence's code, as the lexer reads the source's bytes
#[test]
fn a_utf8_character_constant_is_its_code() {
    let p = fte_progs("float g, h = '\u{2211}';\nvoid() f = { g = '\u{2211}' + 0; };\n");
    let f = body(&p, "f");
    let store = f
        .iter()
        .find(|s| s.op == u32::from(StoreF.number()))
        .unwrap();
    let code = [8721.0_f32.to_bits()];
    assert_eq!(words(&p, store.a, 1), code);
    assert_eq!(words(&p, global(&p, "h"), 1), code);
}

// spec FTEF-19.69: the variant FTEQCC defines for an unknown name, after the error, is read as
// nothing; the lowering stops at it.
#[test]
fn unknown_names_are_not_lowered() {
    let source = "#pragma target fte\nfloat g;\nvoid() t = { g = g - (unknown * 0.5); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 0, "{report:?}");
}

// spec FTEF-19.91: a `static` local's constant value is its initial value, converted to its
// type, and the function stores nothing to it
#[test]
fn a_static_locals_value_is_its_initial_value() {
    let p = fte_progs(
        "float g; string t;\nvoid() f = { static float x = 5; static string s = \"a\"; \
         static float y = 2i; g = x + y; t = s; };\n",
    );
    let (x, s, y) = (global(&p, "x"), global(&p, "s"), global(&p, "y"));
    assert_eq!(words(&p, x, 1), [5.0_f32.to_bits()]);
    assert_eq!(words(&p, y, 1), [2.0_f32.to_bits()]);
    assert_eq!(string(&p, i32::try_from(words(&p, s, 1)[0]).unwrap()), "a");
    assert_eq!(
        body(&p, "f"),
        [
            st(AddF, x, y, global(&p, "g")),
            st(StoreS, s, global(&p, "t"), 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-19.94: a typedef in a body names its type to its block's end, before the file's
// typedef of the name, and a definition made before it keeps its type
#[test]
fn a_bodys_typedef_names_its_type_in_its_block() {
    let p = fte_progs(
        "typedef string(float a) F; F g = #2; string s; vector r;\n\
         void() f = { typedef float F; F a; a = 0; s = g(a); \
         { typedef vector V; V v; v = '1 2 3'; r = v; } };\n",
    );
    let f = body(&p, "f");
    let (a, v) = (global(&p, "a"), global(&p, "v"));
    assert!(f.contains(&st(StoreF, a, 4, 0)), "{f:?}");
    assert!(f.contains(&st(StoreV, v, global(&p, "r"), 0)), "{f:?}");
}

// spec FTEF-18.44: `...T` is a field of a field of a field, read through three times
#[test]
fn a_field_of_a_field_of_a_field_is_read_through() {
    let p = fte_progs(
        "entity self; .float f; ..float fp; ...float fpp; float g;\n\
         void(entity e, ...float pp) t = { g = e.(e.(e.pp)); };\n",
    );
    let loads = body(&p, "t")
        .iter()
        .filter(|s| s.op == u32::from(LoadFld.number()) || s.op == u32::from(LoadF.number()))
        .count();
    assert_eq!(loads, 3);
}

// spec FTEF-19.92: a vector, a vector local and a `.vector` field declared through a typedef
// have their components, as `QCC_PR_DummyDef` tests the type the typedef names.
#[test]
fn a_typedef_of_a_vector_has_its_components() {
    let p = fte_progs(
        "typedef vector T;\nT w;\n.T v;\nentity e;\n\
         void() f = { local T l; w_y = 1; e.v_z = 2; l_x = 3; w = l; };\n",
    );
    let (w, l, e, v) = (
        global(&p, "w"),
        global(&p, "l"),
        global(&p, "e"),
        global(&p, "v"),
    );
    let f = body(&p, "f");
    let (one, field, pointer, two, three) = (f[0].a, f[1].b, f[1].c, f[2].a, f[3].a);
    // The `.vector` field's `v_z` is its third word.
    assert_eq!(
        words(&p, field, 1),
        words(&p, v, 1).iter().map(|z| z + 2).collect::<Vec<_>>()
    );
    assert_eq!(
        f,
        [
            st(StoreF, one, w + 1, 0),
            st(Address, e, field, pointer),
            st(StorepF, two, pointer, 0),
            st(StoreF, three, l, 0),
            st(StoreV, l, w, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-19.92: a field of a typedef of a function type is called, and an array of fields
// of a typedef of `entity` read and stored, as the type the typedef names
#[test]
fn a_field_of_a_typedef_is_a_field_of_its_type() {
    let compiled = |types: &str| {
        let source = format!(
            "{types}\nentity e; vector v; float s;\n\
             void() f = {{ v = e.ev(e); e.lw[s] = e; if (e.lw[s]) s = 1; }};\n"
        );
        body(&fte_progs(&source), "f")
    };
    let named = compiled("typedef vector(entity a) fn_t; typedef entity W; .fn_t ev; .W lw[4];");
    assert!(named.len() > 8, "{named:?}");
    assert_eq!(
        named,
        compiled(
            "typedef vector(entity a) fn_t; typedef entity W; .vector(entity a) ev; .entity lw[4];"
        )
    );
}

// spec FTEF-19.93: an unnamed parameter of a body is the local `$arg_N`, before the parameters
// after it
#[test]
fn an_unnamed_parameter_takes_its_words_before_the_next() {
    let compiled = |first: &str| {
        let progs = fte_progs(&format!(
            "float g; float f(float{first}, float b) {{ g = b; return 1; }}\n"
        ));
        let names: Vec<String> = progs
            .global_defs
            .iter()
            .map(|d| string(&progs, d.s_name))
            .collect();
        (body(&progs, "f"), names)
    };
    let (unnamed, names) = compiled("");
    assert!(names.iter().any(|n| n == "$arg_0"), "{names:?}");
    assert_eq!(unnamed, compiled(" a").0);
}
