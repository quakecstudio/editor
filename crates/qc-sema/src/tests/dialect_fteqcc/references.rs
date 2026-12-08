// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-31 References: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-31.

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::fixtures::classes::class_messages;
use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::fixtures::emulation::typed;
use crate::tests::fixtures::pointers::{id, mul, pointer_diags, refused};
use crate::tests::recorded::{PreludeCase, Table, TargetCase, table};
use crate::tests::{FILE, d, diags, fte_index_of, helper, not_valid, one};

// spec FTEF-31.38: an array of fields with no index is its head, whose address the id target
// refuses
#[test]
fn a_field_array_with_no_index_is_its_head() {
    let refused = one(
        Code::E0331,
        "Address-of operator is not supported in this form without extensions. Consider the use \
         of either '#pragma target fte' or '#pragma flag enable brokenarray'",
    );
    for source in [
        "class C { float a[2]; }; C c; void() g = { c.a = 1; };",
        "class C { float a[2]; }; C c; void() g = { local float f = c.a; };",
        ".float a[2]; entity c; void() g = { c.a = 1; };",
    ] {
        assert_eq!(class_messages(source), refused, "{source}");
    }
    assert_eq!(
        class_messages(
            ".float a[2]; entity c; void() g = { c.a[0] = 1; local float f = c.a[1]; };"
        ),
        []
    );
}

// spec FTEF-31.38: off the id target an array of fields' head is "NAME is not a field", NAME the
// field type's and `*`, or a class member's name and `*` "of class C"; `e.(a[i])` is the element
// and `e.a.length` the constant "IMMEDIATE" (each the pinned FTEQCC's message for the source)
#[test]
fn a_field_array_head_is_not_a_field() {
    let fte = |body: &str| {
        class_messages(&format!(
            "#pragma target fte\nstruct S {{ float b; float a[3]; }};\n.S sf; .vector va[2];\n\
             entity e; .float fa[3]; float f; vector v; class C {{ float ca[2]; }}; C c;\n\
             void() g = {{ {body} }};\n"
        ))
    };
    let field = |name: &str| {
        let message = if name.contains(" of class ") {
            name.to_owned()
        } else {
            format!("{name} is not a field")
        };
        one(Code::E0318, &message)
    };
    assert_eq!(fte("f = e.fa;"), field(".float*"));
    assert_eq!(fte("e.fa = 3;"), field(".float*"));
    assert_eq!(fte("f = e.(fa);"), field(".float*"));
    assert_eq!(fte("v = e.va;"), field(".vector*"));
    assert_eq!(fte("f = e.sf.a;"), field(".float*"));
    assert_eq!(fte("e.sf.a();"), field(".float*"));
    assert_eq!(fte("f = c.ca;"), field("ca* is not a field of class C"));
    assert_eq!(fte("f = e.fa.length;"), field("IMMEDIATE"));
    assert_eq!(fte("f = e.fa[1] + e.(fa[f]) + e.sf.a[2] + c.ca[1];"), []);
}

// spec FTEF-31.2: an array of fields read through an entity at an index that is no constant is
// recorded whole in the tree, as one at a constant index is
#[test]
fn a_field_array_element_by_its_getter_is_recorded_whole() {
    let index = fte_index_of(
        "#pragma target fte\n.float arr[4];\nentity e;\nfloat r;\n\
         void f(int i) = { r = e.arr[i]; };\nvoid g() = { r = e.arr[1]; };\n",
    );
    let body = |name: &str| index.body(defs_named(&index, name)[0]).unwrap();
    assert_eq!(body("f").omitted(), None);
    assert_eq!(body("g").omitted(), None);
}

// spec FTEF-31.9: a constant vector's component at a constant index, `v[0]` or `v.x`, is a
// constant as an immediate is, so the comparison warnings read it as one (FTEF-28.3)
#[test]
fn a_constant_vectors_component_compares_as_a_constant() {
    for statement in ["a = a || X;", "a = X < 3;"] {
        let immediate = typed(&statement.replace('X', "3"));
        assert_eq!(
            immediate,
            [d(Code::W0239, "Result of comparison is constant")],
            "{statement}"
        );
        for component in ["('3 0 0')[0]", "('3 0 0').x"] {
            assert_eq!(
                typed(&statement.replace('X', component)),
                immediate,
                "{component}"
            );
        }
    }
}

// spec FTEF-31.5: a string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`
#[test]
fn characters_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CHARACTERS.rows()[0..250]);
}

// spec FTEF-31.5: a string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`
#[test]
fn characters_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CHARACTERS.rows()[250..]);
}

/// A string's characters read, stored and updated on the standard, FTE, newest FTE, Hexen II
/// and DarkPlaces targets: the pinned FTEQCC's diagnostics for each.
const CHARACTERS: Table = table!("characters.jsonl");

// spec FTEF-31.7: a pointer's index is multiplied by the size in words of what it points at
#[test]
fn a_pointers_index_is_scaled_by_its_pointee() {
    let vector = "local vector *pv; w = pv[i];";
    assert_eq!(
        id(vector),
        [&mul()[..], &[refused("=", "LOADP_V")][..]].concat()
    );
    assert_eq!(id("f = p[i];"), memgetval_f());
    assert_eq!(id("w = pt[2].v;"), [refused("=", "LOADP_V")]);
}

fn memgetval_f() -> Vec<(Code, String)> {
    vec![helper("memgetval", "OP_LOADP_*"), refused("=", "LOADP_F")]
}

// spec FTEF-31.14: a string's character index, and the value stored to it, are supplied as
// FTEQCC converts them, a type that does not convert refused
// spec FTEF-6.14: a struct of two words is read through a pointer by `OP_LOADP_I` twice
// spec FTEF-31.2: a `.vector` field's component at a constant index past 2 is fatal, and
// another field type takes no index
#[test]
fn characters_vector_fields_and_two_word_structs() {
    let defs = "#pragma target fte\nstring txt; entity e; .vector fv; .float ff; vector v; \
                float farr[4];";
    let found = |statement: &str| -> Vec<String> {
        pointer_diags(defs, statement)
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    };
    let mismatch = |got: &str| format!("Implicit type mismatch. Needed integer, got {got}.");
    assert_eq!(found("local float q = txt[\"a\"];"), [mismatch("string")]);
    assert_eq!(found("local float q = txt[v];"), [mismatch("vector")]);
    assert_eq!(found("txt[e] = 1;"), [mismatch("entity")]);
    assert_eq!(
        found("txt[1] = \"b\";"),
        ["Cannot cast from string to float"]
    );
    assert!(found("txt[1] = 1; local float q = txt[1];").is_empty());
    assert!(found("local .float q = fv[1];").is_empty());
    assert_eq!(
        found("local .float q = fv[3];"),
        ["(.vector) array index out of bounds"]
    );
    assert_eq!(
        found("local string q = fv[1];"),
        ["Cannot cast from .float to string"]
    );
    assert_eq!(
        found("local .float q = ff[1];"),
        [
            "Missing semicolon at end of definition",
            "Statement does not do anything"
        ]
    );
    let unevaluated = "Unable to evaluate to numeric constant";
    assert_eq!(
        found("local float q = farr[\"a\"];"),
        [unevaluated, unevaluated]
    );
    assert_eq!(
        found("local float q = v[\"a\"];"),
        [unevaluated, unevaluated]
    );
    let two = "struct t2 { float a, b; }; t2 *p2; t2 x2;";
    assert_eq!(
        pointer_diags(two, "x2 = *p2;"),
        [(
            Code::E0320,
            "Opcode \"=|LOADP_I\" not valid for target. Consider the use of: #pragma target fte"
                .to_owned()
        )]
    );
}

// spec FTEF-31.15: an array's element read through `OP_FETCH_GBL_*` with an index that is no
// float frees the index twice; a local array has the length prefix too
// spec FTEF-31.2: an element at an index that is no constant is read as the target allows, the
// index converted for it
#[test]
fn array_reads_by_target() {
    let defs = "float farr[4]; vector varr[3]; vector v; float qf; vector wv; float fi; int ii; \
                __int8 narr[4]; int n;";
    let found = |target: &str, statement: &str| -> Vec<String> {
        pointer_diags(&format!("#pragma target {target}\n{defs}"), statement)
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    };
    let itof = |name: &str| format!("itof emulation: denormals are unsafe {name}");
    let freed = |name: &str| format!("INTERNAL: over-freed refcount to {name}");
    let address = "Address-of operator is not supported in this form without extensions. \
                   Consider the use of: #pragma target fte";
    assert_eq!(found("hexen2", "qf = farr[ii];"), [itof("ii"), freed("ii")]);
    assert_eq!(
        found("hexen2", "local float la[3]; qf = la[ii];"),
        [itof("ii"), freed("ii")]
    );
    assert_eq!(
        found("hexen2", "local int li = 1; qf = farr[li];"),
        [itof("li"), freed("li")]
    );
    assert_eq!(found("id", "qf = farr[ii];"), [itof("ii")]);
    assert_eq!(found("id", "qf = v[ii];"), [itof("ii")]);
    assert_eq!(found("hexen2", "qf = v[ii];"), [itof("ii")]);
    assert_eq!(
        found("id", "n = narr[fi];"),
        ["ftoi emulation: denormals are unsafe", address]
    );
    assert_eq!(found("dp", "n = narr[ii];"), [address]);
    for target in ["id", "hexen2", "dp", "fte"] {
        for statement in [
            "qf = farr[fi];",
            "wv = varr[fi];",
            "local float la[3]; qf = la[fi];",
            "qf = v[fi];",
        ] {
            assert!(found(target, statement).is_empty(), "{target}: {statement}");
        }
    }
    for statement in [
        "qf = farr[ii];",
        "wv = varr[ii];",
        "qf = v[ii];",
        "n = narr[ii];",
    ] {
        assert!(found("fte", statement).is_empty(), "fte: {statement}");
        assert!(
            found("dp", statement).iter().all(|m| m == address),
            "dp: {statement}"
        );
    }
}

fn reference_body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "entity e; .float fl; .vector fv;\nvoid() g = {{ local float a, arr[4]; \
         local vector v, varr[4]; local string s; local int i; local float *p; local int *q; \
         local vector *vp; {statement} }};\n"
    ))
}

fn itof(name: &str) -> (Code, String) {
    d(
        Code::E0125,
        &format!("itof emulation: denormals are unsafe {name}"),
    )
}

// spec FTEF-31.2: a constant index is checked against an array's length and a vector's 3
// spec QCD-7.91: W0249 for a constant index past an array's end
// spec QCD-4.40: E0333 for a vector's index out of bounds
#[test]
fn constant_indexes() {
    for quiet in ["a = arr[1];", "a = v[1];", "a = e.fv[1];", "v = varr[1];"] {
        assert_eq!(reference_body(quiet), [], "{quiet}");
    }
    assert_eq!(
        reference_body("a = arr[5];"),
        [d(
            Code::W0249,
            "(constant) array index out of bounds (0 <= 5 < 4)"
        )]
    );
    assert_eq!(
        reference_body("a = v[3];"),
        [d(Code::E0333, "(vector) array index out of bounds")]
    );
    assert_eq!(
        reference_body("a = e.fv[4];"),
        [d(Code::E0333, "(.vector) array index out of bounds")]
    );
}

// spec FTEF-31.2: a variable index is read as a float by the standard target's `ArrayGet`, and
// stored by its `ArraySet`, so an integer index is converted for each
#[test]
fn variable_indexes() {
    for case in ["a = arr[i];", "arr[i] = 1;", "a = v[i];", "a = e.fv[i];"] {
        assert_eq!(reference_body(case), [itof("i")], "{case}");
    }
    assert_eq!(reference_body("a = v[a];"), []);
    for twice in ["arr[i] += 1;", "arr[i]++;"] {
        assert_eq!(reference_body(twice), [itof("i"), itof("i")], "{twice}");
    }
    assert_eq!(
        reference_body("arr[i] = s;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
}

// spec FTEF-31.2: an element of more than one word scales its index, `OP_MUL_I` on the
// standard target needing `MulInt`
#[test]
fn a_vector_arrays_index_is_scaled() {
    assert_eq!(
        reference_body("v = varr[i];")[..2],
        [
            d(
                Code::W0235,
                "MulInt function not defined: cannot emulate int*int"
            ),
            not_valid("*|MUL_I"),
        ]
    );
}

// spec FTEF-31.2: a class's array member is an array of fields, its index converted once
#[test]
fn an_array_of_fields() {
    let source = "entity self;\nclass C { int arr[4]; nonvirtual void() m; };\n\
                  void() C::m = { local int i; arr[i] = 0i; arr[1] = 0i; };\n";
    assert_eq!(diags(source), [itof("i")]);
}

// spec FTEF-31.2: indexing what is no array is FTEQCC's parse error at the `[`, naming what
// was expected there
#[test]
fn indexing_no_array() {
    assert_eq!(
        reference_body("a = a[1];"),
        [d(Code::E0204, "expected ;, found [")]
    );
    assert_eq!(
        reference_body("a = (a[1]);"),
        [d(Code::E0204, "expected ), found [")]
    );
}

// spec FTEF-31.3: a read through a pointer is `OP_LOADP_*`, emulated by `memgetval` or
// refused; a store through one, by offset, needs no emulation
#[test]
fn pointer_access() {
    let loadp_f = [
        d(
            Code::W0235,
            "memgetval function not defined: cannot emulate OP_LOADP_*",
        ),
        not_valid("=|LOADP_F"),
    ];
    for case in ["a = *p;", "a = p[i];", "a = p[1];"] {
        assert_eq!(reference_body(case), loadp_f, "{case}");
    }
    assert_eq!(reference_body("v = vp[1];"), [not_valid("=|LOADP_V")]);
    for quiet in ["p[1] = 2;", "*q = 1;", "p[i] = 2;", "vp[1] = v;"] {
        assert_eq!(reference_body(quiet), [], "{quiet}");
    }
}

// spec FTEF-31.1: a string's character is read by `OP_LOADP_C` for a float index
// spec FTEF-31.2: a string's character is read by `OP_LOADP_C` for a float index, and stored
// by `OP_STOREP_I8`, emulated as a word's load, mask and or
#[test]
fn string_characters() {
    assert_eq!(
        reference_body("a = s[1];"),
        [d(
            Code::E0320,
            "Opcode \"<LOADP_C>|LOADP_C\" not valid for target. Consider the use of: #pragma \
             target fte"
        )]
    );
    assert_eq!(
        reference_body("s[1] = 65;"),
        [
            d(
                Code::W0235,
                "memgetval function not defined: cannot emulate OP_LOADP_*"
            ),
            not_valid("=|LOADP_I"),
            d(
                Code::W0235,
                "BitandInt function not defined: cannot emulate int&int"
            ),
            not_valid("&|BITAND_I"),
            d(
                Code::W0235,
                "BitorInt function not defined: cannot emulate int|int"
            ),
            not_valid("||BITOR_I"),
        ]
    );
}

// spec FTEF-31.4: the address of a definition, an element or an array needs
// `OP_GLOBALADDRESS`, which the standard target lacks; a field's and a pointer's element's do
// not
// spec QCD-4.39: E0331 for an address-of the target does not support
#[test]
fn addresses_on_the_standard_target() {
    let unsupported = "Address-of operator is not supported in this form without extensions. \
                       Consider the use of: #pragma target fte";
    assert_eq!(reference_body("p = &a;"), [d(Code::E0331, unsupported)]);
    assert_eq!(
        reference_body("p = &arr[1];"),
        [d(Code::E0331, unsupported)]
    );
    let array = "Address-of operator is not supported in this form without extensions. \
                 Consider the use of either '#pragma target fte' or '#pragma flag enable \
                 brokenarray'";
    assert_eq!(reference_body("p = &arr;"), [d(Code::E0331, array)]);
    assert_eq!(reference_body("arr = arr;"), [d(Code::E0331, array)]);
    assert_eq!(reference_body("p = &e.fl;"), []);
    assert_eq!(
        reference_body("p = &p[1];"),
        [
            d(
                Code::W0235,
                "AddInt function not defined: cannot emulate int+int"
            ),
            not_valid("+|ADD_I"),
        ]
    );
}

// spec FTEF-31.4: on the FTE target the address of a local warns once per local under
// `localptr`, and the address of a temporary is an error that leaves the value
// spec QCD-7.92: W0250 for the address of a local
// spec QCD-4.41: E0335 for the address of a temporary
#[test]
fn addresses_on_the_fte_target() {
    let source = "#pragma target fte\n#pragma warning enable localptr\n\
                  void() g = { local float a, arr[4]; local float *p; p = &a; p = &arr; \
                  p = &arr[1]; p = &(a+a); };\n";
    let local = |name: &str| {
        d(
            Code::W0250,
            &format!(
                "Address-of operator on local float {name} is unsafe if recursing (and still \
                 bloated when not). Consider use of 'static' or 'auto'."
            ),
        )
    };
    assert_eq!(
        diags(source),
        [
            local("a"),
            local("arr"),
            d(Code::E0335, "Address-of temp on line t.qc:3"),
            d(Code::E0213, "Cannot cast from float to float*"),
        ]
    );
}

// spec FTEF-31.3: a pointer to `void` must be cast before it is read
// spec QCD-4.42: E0336 for a read through a pointer to void
#[test]
fn a_void_pointer_is_not_read() {
    let source = "void() g = { local void *w; local float a; a = *w; };\n";
    assert_eq!(
        diags(source),
        [d(
            Code::E0336,
            "ptr-to-variants must be cast to a different type before being read"
        )]
    );
}

// spec FTEF-31.5: under `lax` a compound result of another type is stored by `ArraySet`, which
// refuses it, naming the element `base[index]`
// spec QCD-4.43: E0337 for a type mismatch on an indexed store
#[test]
fn an_indexed_store_of_another_type() {
    let source = "#pragma flag enable lax\nvoid() g = { local float arr[4]; local vector v; \
                  local int i; arr[i] *= v; };\n";
    assert_eq!(
        diags(source),
        [
            itof("i"),
            d(
                Code::W0243,
                "Implicit type mismatch on assignment to arr[i]. Needed float, got vector."
            ),
            d(Code::W0240, "type mismatch: vector vector to float arr[i]"),
            d(
                Code::E0337,
                "Type mismatch on indexed assignment of arr: vector vector, needed float."
            ),
        ]
    );
}

// spec FTEF-31.8: a constant index is `QCC_Eval_Int` of it; a vector or a string has no value
// spec QCD-4.82: E0360 "Unable to evaluate to numeric constant" for such an index
#[test]
fn a_constant_index_is_evaluated_as_an_integer() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat arr[1]; float x; vector v; float *p; entity e; .vector fv;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let out = |i: &str| format!("(constant) array index out of bounds (0 <= {i} < 1)");
    for (index, shown) in [
        ("13.0d", "13"),
        ("(__int64)13i", "13"),
        ("(__uint)13i", "13"),
        ("5000000000ll", "705032704"),
        ("(13.5 / 0.0)", "-1"),
    ] {
        assert_eq!(
            messages(&format!("x = arr[{index}];")),
            [out(shown)],
            "{index}"
        );
    }
    let unable = "Unable to evaluate to numeric constant".to_owned();
    for statement in ["x = arr[\"s\"];", "x = v[\"s\"];", "x = e.fv['1 2 3'];"] {
        assert_eq!(
            messages(statement),
            [unable.clone(), unable.clone()],
            "{statement}"
        );
    }
    assert_eq!(
        messages("x = p[\"s\"];"),
        ["Implicit type mismatch. Needed integer, got string."]
    );
}

// spec FTEF-31.12: a narrow element's address through a pointer is a byte offset by `OP_ADD_I`
#[test]
fn a_narrow_elements_address_is_a_byte_offset() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let add = [
        "AddInt function not defined: cannot emulate int+int",
        "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte",
    ];
    let mul = [
        "MulInt function not defined: cannot emulate int*int",
        "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte",
    ];
    assert_eq!(
        messages("__int8 *pc; int i; void() f = { local __int8 *q = &pc[i]; };"),
        add
    );
    assert_eq!(
        messages("__int8 *pc; void() f = { local __int8 *q = &pc[2i]; };"),
        add
    );
    assert_eq!(
        messages("__int16 *pc; int i; void() f = { local __int16 *q = &pc[i]; };"),
        [mul, add].concat()
    );
    assert!(messages("__uint16 *pc; void() f = { local __uint16 *q = &pc[0]; };").is_empty());
    assert_eq!(
        messages("__int16 *pc; void() f = { local __int16 *q = &pc[3]; };"),
        add
    );
    assert_eq!(
        messages("__int8 *pc; void() f = { local __int8 *q = &pc[1.5]; };"),
        [
            &["Numerical overflow. 1.500000 will be rounded to 1"][..],
            &add[..]
        ]
        .concat()
    );
    assert!(
        messages(
            "#pragma target fte\n__int16 *pc; int i; void() f = { local __int16 *q = &pc[i]; };"
        )
        .is_empty()
    );
}

/// The definitions every case of [`REFERENCES`] reads.
const REFERENCE_DEFS: &str = "struct S { int a : 3; int b : 5; __int8 c; __uint16 h; float f; vector v; }; S st; S *ps; S sarr[3]; S **pps; struct S4 { float b; float a[3]; vector av[2]; }; S4 s4; S4 *ps4; typedef struct { float q; int r[2]; } T; T t; float f; int i; __uint u; __int64 l; vector v; string s; entity e; float b; float farr[4]; vector varr[3]; int iarr[4]; __int8 carr[4]; __uint8 ucarr[4]; __int16 harr[2]; float *p; int *pi; vector *pv; __int8 *pc; __uint16 *ph; void *pw; .float fl; .vector fv; .int fi; float x_f; int x_i; vector x_v; string x_s;";

/// Reads, comparisons, stores, steps and addresses of each kind of reference, on the standard,
/// FTE, Hexen II, DarkPlaces and KK7 targets: the pinned FTEQCC's diagnostics for each.
const REFERENCES: Table = table!("references.jsonl");

/// Each case of `cases`, read in a body after [`REFERENCE_DEFS`] on its target.
fn check_references(cases: &[TargetCase]) {
    for case in cases {
        case.check(REFERENCE_DEFS);
    }
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_1() {
    check_references(&REFERENCES.rows()[0..300]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_2() {
    check_references(&REFERENCES.rows()[300..600]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_3() {
    check_references(&REFERENCES.rows()[600..900]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_4() {
    check_references(&REFERENCES.rows()[900..1200]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_5() {
    check_references(&REFERENCES.rows()[1200..1500]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_6() {
    check_references(&REFERENCES.rows()[1500..1800]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_7() {
    check_references(&REFERENCES.rows()[1800..2100]);
}

// spec FTEF-31.1: each reference read, compared, stored to, stepped and addressed as FTEQCC does
// spec FTEF-6.20: a struct value's member is its struct's definition at the member's word
// spec FTEF-6.21: an 8- or 16-bit integer loaded through its address is an `int` or `uint`
// spec FTEF-31.10: a constant index is the array's definition at that word
// spec FTEF-31.11: the address of a string's character is the fatal error E0361
// spec QCD-4.62: E0361 for the address of a string's character
// spec FTEF-29.10: an array's head steps as a pointer and is no l-value
// spec FTEF-6.49: a struct's member array is indexed at the member's word
#[test]
fn every_reference_is_read_as_fteqcc_reads_it_8() {
    check_references(&REFERENCES.rows()[2100..]);
}

// spec FTEF-31.2: an element keeps what its base is: a variable's component and an entity's
// `.vector` component store, a constant's and a field's are constants, and a field's components
// are the same symbol
// spec FTEF-34.15: a vector constant built by `[1, 2, 3]` folds, so its element is the immediate,
// and a store to it names the vector
#[test]
fn elements_keep_their_bases() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n.vector fv; .float ff; vector v; const vector cv = [1, 2, 3]; \
             float *p; float q; float *pp; string s; float i;\nvoid() g = {{ local entity e; \
             local .vector lf; {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for quiet in [
        "e.fv[1] = 2;",
        "e.fv[1]++;",
        "v[1] = 2;",
        "p[1] = 2;",
        "q = v[0] < v[1];",
        "lf[1] = ff;",
        "local .float lq = lf[1];",
        "pp = &cv[1];",
        "pp = &v[1];",
        "q = e.(fv[1]);",
        "q = e.(lf[1]);",
        "q = s[1] < s[1];",
        "s[1] = 3;",
        "q = lf[i] == lf[i];",
        "q = fv[i] == fv[i];",
    ] {
        assert!(found(quiet).is_empty(), "{quiet}");
    }
    assert_eq!(
        found("cv[1] = 2;"),
        ["Assignment to const", "Assignment to constant cv"]
    );
    assert_eq!(
        found("fv[1] = ff;"),
        ["Assignment to const", "Assignment to constant fv"]
    );
    assert_eq!(found("p[1]();"), ["not a function"]);
    for same in [
        "q = fv[1] == fv[1];",
        "q = v[1] < v[1];",
        "q = v[0] < v[0];",
    ] {
        assert_eq!(found(same), ["Result of comparison is constant"], "{same}");
    }
    assert_eq!(found("cv[1]++;"), ["postincrement: lhs is readonly"]);
    assert_eq!(
        found("lf[1]++;"),
        ["post increment operator not supported with this type"]
    );
    assert_eq!(
        found("pp = &fv[1];"),
        ["Implicit cast from .float* to float*"]
    );
    // An entity's array of fields is read as the array's own definition, with its length
    // before it on hexen2 (FTEF-31.15).
    let fields = diags(
        "#pragma target hexen2\n.float fa[4]; float q; int ii;\n\
         void() g = { local entity e; q = e.fa[ii]; };\n",
    );
    assert_eq!(
        fields,
        [
            itof("ii"),
            d(Code::W0319, "INTERNAL: over-freed refcount to ii")
        ]
    );
    // Under `qccx` a string's index is the string offset, a string.
    let offset = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n#pragma flag enable qccx\nstring s, s2; float q, i;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let denormals = "string offsetting emulation: denormals are unsafe";
    assert_eq!(offset("s2 = s[i];"), [denormals]);
    assert_eq!(
        offset("q = s[i];"),
        [denormals, "Implicit cast from string to float"]
    );
}

// spec FTEF-31.16: an array of fields is indexed in elements of the field's type, and a class's
// member array has no length prefix
#[test]
fn arrays_of_fields_count_their_elements() {
    let found = |target: &str, statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target {target}\nentity self; float q; int ii; vector v; .float fa[4]; \
             .vector gv[2];\nclass C : entity {{ float arr[4]; vector varr[2]; \
             nonvirtual void() m = {{ local entity e; {statement} }}; }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let itof = "itof emulation: denormals are unsafe ii";
    let over_freed = "INTERNAL: over-freed refcount to ii";
    assert_eq!(found("hexen2", "q = this.arr[ii];"), [itof]);
    assert_eq!(found("hexen2", "this.arr[ii] = 1;"), [itof]);
    assert_eq!(found("hexen2", "q = e.fa[ii];"), [itof, over_freed]);
    let scaled = [
        "MulInt function not defined: cannot emulate int*int",
        "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte",
    ];
    for statement in ["v = this.varr[ii];", "v = e.gv[ii];"] {
        for target in ["standard", "hexen2"] {
            let messages = found(target, statement);
            assert_eq!(
                messages.get(..2),
                Some(&scaled.map(String::from)[..]),
                "{target} {statement}"
            );
            assert_eq!(messages.len(), 3, "{target} {statement}");
        }
    }
    assert!(found("fte", "v = this.varr[ii]; v = e.gv[ii];").is_empty());
}

// spec FTEF-31.17: under `qccx` the first field's address is null, which casts to any type
#[test]
fn the_first_fields_address_is_null_under_qccx() {
    let found = |fields: &str, statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma flag enable qccx\n{fields} string s; entity e1; float *fp;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for statement in ["s = &fl;", "e1 = &fl;", "fp = &fl;"] {
        assert!(
            found(".float fl; .float a;", statement).is_empty(),
            "{statement}"
        );
    }
    let later = ".vector v; .float fl;";
    assert_eq!(
        found(later, "s = &fl;"),
        ["Implicit cast from float to string"]
    );
    assert_eq!(
        found(later, "e1 = &fl;"),
        ["Implicit cast from float to entity"]
    );
    assert_eq!(
        found(later, "fp = &fl;"),
        ["Cannot cast from float to float*"]
    );
}

// spec FTEF-31.18: a character is the value its load gives, an emulated one's `__uint32`, and a
// float cast to an unsigned type keeps its conversion's type
#[test]
fn a_character_is_what_its_load_gives() {
    let found = |target: &str, statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target {target}\nstring s; float x; int ii; __uint u;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let read = found("dp", "x = s[ii];");
    assert!(
        read.last()
            .is_some_and(|m| m.starts_with("utof emulation: will break if")),
        "{read:?}"
    );
    assert!(found("fte", "x = s[ii];").is_empty());
    let compound = found("dp", "s[ii] += x;");
    assert_eq!(
        compound.last().map(String::as_str),
        Some("Type mismatch on assignment. __uint32 += __int32 is not supported")
    );
    for target in ["dp", "fte"] {
        assert_eq!(
            found(target, "u += x;"),
            ["Type mismatch on assignment. __uint += __int32 is not supported"],
            "{target}"
        );
    }
}

// spec FTEF-31.4: "Address-of temp on line FILE:LINE" names the file as the compiler was given it
// and follows `#pragma file` and `#pragma line`
// spec FTEF-34.6: the line of unreachable code follows `#pragma line`
#[test]
fn messages_name_the_file_and_line_fteqcc_has() {
    let analyze = |source: &str| -> Vec<String> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        db.set_file(FILE, PathBuf::from("/x/y/t.qc"), source.as_bytes().to_vec());
        let mut names = std::collections::BTreeMap::new();
        names.insert(FILE, "t.qc".to_owned());
        db.analyze_module(&ModuleInput {
            compiled: vec![FILE],
            names,
            dir: PathBuf::from("/x/y"),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| d.diagnostic.message.clone())
        .collect()
    };
    let address = "float a; void() g = { local float *p; p = &(a+a); };\n";
    assert_eq!(
        analyze(&format!("#pragma target fte\n{address}")),
        [
            "Address-of temp on line t.qc:2",
            "Cannot cast from float to float*"
        ]
    );
    assert_eq!(
        analyze(&format!(
            "#pragma target fte\n#pragma file foo.qc\n#pragma line 40\n{address}"
        )),
        [
            "Address-of temp on line foo.qc:40",
            "Cannot cast from float to float*"
        ]
    );
    assert_eq!(
        analyze("#pragma line 40\nvoid() g = { return; g(); };\n"),
        ["g: contains unreachable code (line 40)"]
    );
}

// spec FTEF-31.13: under qccx `&` of a float is a float read through it as an address
#[test]
fn a_qccx_address_of_a_float_is_read_through() {
    let found: Vec<String> =
        diags("#pragma flag enable qccx\nfloat f; string x_s; void() g = { x_s = &f; };\n")
            .into_iter()
            .map(|(_, message)| message)
            .collect();
    assert_eq!(
        found,
        [
            "memgetval function not defined: cannot emulate OP_LOADP_*",
            "Opcode \"=|LOADP_F\" not valid for target. Consider the use of: #pragma target fte",
            "Implicit cast from float to string",
        ]
    );
}
