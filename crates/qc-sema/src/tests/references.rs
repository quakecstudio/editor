// SPDX-License-Identifier: GPL-3.0-or-later

//! References as FTEQCC indexes, reads, stores and takes the address of them
//! (`docs/spec/dialect-fteqcc.md` FTEF-31). Each case's diagnostics are the pinned FTEQCC's on
//! the standard target unless it sets another (2026-10-27); a warning its settings make an error
//! is `E0125` (F313).

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

use super::recorded::{Table, TargetCase, table};

const FILE: FileId = FileId::new(0);

fn diags(source: &str) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

fn body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "entity e; .float fl; .vector fv;\nvoid() g = {{ local float a, arr[4]; \
         local vector v, varr[4]; local string s; local int i; local float *p; local int *q; \
         local vector *vp; {statement} }};\n"
    ))
}

fn d(code: Code, message: &str) -> (Code, String) {
    (code, message.to_owned())
}

fn itof(name: &str) -> (Code, String) {
    d(
        Code::E0125,
        &format!("itof emulation: denormals are unsafe {name}"),
    )
}

fn not_valid(op: &str) -> (Code, String) {
    d(
        Code::E0320,
        &format!("Opcode \"{op}\" not valid for target. Consider the use of: #pragma target fte"),
    )
}

// spec FTEF-5.6: each index of an array of two dimensions is checked against its own size, a
// row's `length` is its size, and a subscript of a row reads its member array
#[test]
fn each_dimension_of_an_array_checks_its_own_bounds() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "float g[2][3]; float k;\nvoid() f = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let out = |i: u32, of: u32| format!("(constant) array index out of bounds (0 <= {i} < {of})");
    assert_eq!(messages("k = g[1][2];"), Vec::<String>::new());
    assert_eq!(messages("k = g[0][5];"), [out(5, 3)]);
    assert_eq!(messages("k = g[2][0];"), [out(2, 2)]);
    assert_eq!(messages("k = g[2][3];"), [out(2, 2), out(3, 3)]);
}

// spec FTEF-31.2: a constant index is checked against an array's length and a vector's 3
// spec QCD-7.91: W0249 for a constant index past an array's end
// spec QCD-4.40: E0333 for a vector's index out of bounds
#[test]
fn constant_indexes() {
    for quiet in ["a = arr[1];", "a = v[1];", "a = e.fv[1];", "v = varr[1];"] {
        assert_eq!(body(quiet), [], "{quiet}");
    }
    assert_eq!(
        body("a = arr[5];"),
        [d(
            Code::W0249,
            "(constant) array index out of bounds (0 <= 5 < 4)"
        )]
    );
    assert_eq!(
        body("a = v[3];"),
        [d(Code::E0333, "(vector) array index out of bounds")]
    );
    assert_eq!(
        body("a = e.fv[4];"),
        [d(Code::E0333, "(.vector) array index out of bounds")]
    );
}

// spec FTEF-31.2: a variable index is read as a float by the standard target's `ArrayGet`, and
// stored by its `ArraySet`, so an integer index is converted for each
#[test]
fn variable_indexes() {
    for case in ["a = arr[i];", "arr[i] = 1;", "a = v[i];", "a = e.fv[i];"] {
        assert_eq!(body(case), [itof("i")], "{case}");
    }
    assert_eq!(body("a = v[a];"), []);
    for twice in ["arr[i] += 1;", "arr[i]++;"] {
        assert_eq!(body(twice), [itof("i"), itof("i")], "{twice}");
    }
    assert_eq!(
        body("arr[i] = s;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
}

// spec FTEF-31.2: an element of more than one word scales its index, `OP_MUL_I` on the
// standard target needing `MulInt`
#[test]
fn a_vector_arrays_index_is_scaled() {
    assert_eq!(
        body("v = varr[i];")[..2],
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
    assert_eq!(body("a = a[1];"), [d(Code::E0204, "expected ;, found [")]);
    assert_eq!(body("a = (a[1]);"), [d(Code::E0204, "expected ), found [")]);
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
        assert_eq!(body(case), loadp_f, "{case}");
    }
    assert_eq!(body("v = vp[1];"), [not_valid("=|LOADP_V")]);
    for quiet in ["p[1] = 2;", "*q = 1;", "p[i] = 2;", "vp[1] = v;"] {
        assert_eq!(body(quiet), [], "{quiet}");
    }
}

// spec FTEF-6.55: a struct of 8- and 16-bit members stored through a pointer ends in one small
// store of the bits past its whole words, emulated on the standard target as the word read,
// the bits masked, the word's bits cleared and the two joined, each step's opcode checked; the
// pinned FTEQCC's diagnostics, in its order (2026-12-08). The FTE target has `OP_STOREP_I8`.
#[test]
fn a_narrow_structs_store_through_a_pointer_checks_its_small_store() {
    let emulated = [
        d(
            Code::W0235,
            "memgetval function not defined: cannot emulate OP_LOADP_*",
        ),
        not_valid("=|LOADP_I"),
        d(
            Code::W0235,
            "BitandInt function not defined: cannot emulate int&int",
        ),
        not_valid("&|BITAND_I"),
        d(
            Code::W0235,
            "BitandInt function not defined: cannot emulate int&int",
        ),
        not_valid("&|BITAND_I"),
        d(
            Code::W0235,
            "BitorInt function not defined: cannot emulate int|int",
        ),
        not_valid("||BITOR_I"),
    ];
    for members in ["__int8 a;", "__int16 a;", "__int8 a; __int8 b;"] {
        let source = format!(
            "typedef struct {{ {members} }} s_t;\ns_t g;\nvoid(s_t *p) t = {{ *p = g; }};\n"
        );
        assert_eq!(diags(&source), emulated, "{members}");
        assert_eq!(
            diags(&format!("#pragma target fte\n{source}")),
            [],
            "{members}"
        );
    }
}

// spec FTEF-31.1: a string's character is read by `OP_LOADP_C` for a float index
// spec FTEF-31.2: a string's character is read by `OP_LOADP_C` for a float index, and stored
// by `OP_STOREP_I8`, emulated as a word's load, mask and or
#[test]
fn string_characters() {
    assert_eq!(
        body("a = s[1];"),
        [d(
            Code::E0320,
            "Opcode \"<LOADP_C>|LOADP_C\" not valid for target. Consider the use of: #pragma \
             target fte"
        )]
    );
    assert_eq!(
        body("s[1] = 65;"),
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
    assert_eq!(body("p = &a;"), [d(Code::E0331, unsupported)]);
    assert_eq!(body("p = &arr[1];"), [d(Code::E0331, unsupported)]);
    let array = "Address-of operator is not supported in this form without extensions. \
                 Consider the use of either '#pragma target fte' or '#pragma flag enable \
                 brokenarray'";
    assert_eq!(body("p = &arr;"), [d(Code::E0331, array)]);
    assert_eq!(body("arr = arr;"), [d(Code::E0331, array)]);
    assert_eq!(body("p = &e.fl;"), []);
    assert_eq!(
        body("p = &p[1];"),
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

// spec FTEF-6.38, FTEF-6.42: a member of the name in two anonymous members is more than one,
// one of one type in each too, and a name no member of the struct or its anonymous members has
// is no member
#[test]
fn an_anonymous_members_names_are_searched() {
    let fte = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let shape = "struct S { float k; union { float a; float b; }; struct { float a; }; }; S s;";
    assert_eq!(
        fte(&format!("{shape} void() g = {{ s.a = 1; }};")),
        ["multiple members found matching S.a"]
    );
    assert!(fte(&format!("{shape} void() g = {{ s.b = 1; }};")).is_empty());
    assert_eq!(
        fte(&format!("{shape} void() g = {{ s.q = 1; }};")),
        ["q is not a member of S"]
    );
    assert_eq!(
        fte(
            "struct S { float k; union { float a; vector v; }; }; S s; float r; \
             void() g = { r = s.v_y; };"
        ),
        ["v_y is not a member of S"]
    );
}

// spec FTEF-6.40: only a union or struct of fields declares its members in a body; one of values
// declares none
#[test]
fn a_bodys_struct_of_values_declares_no_member() {
    for body in [
        "union { float q; }; q = 1;",
        "struct T { float q; }; q = 1;",
        "struct { float q; }; q = 1;",
    ] {
        let found = diags(&format!(
            "#pragma target fte\nvoid() main = {{ {body} }};\n"
        ));
        // Read from the pinned FTEQCC: "Unknown value "q"." for each.
        assert!(
            found
                .iter()
                .any(|(code, message)| *code == Code::E0301 && message == "Unknown value \"q\"."),
            "{body}: {found:?}"
        );
    }
    // A local after the union is declared after its fields: "Type mismatch on redeclaration".
    let found = diags(
        "#pragma target fte\nentity self;\nvoid() g = { .union { float la; float lb; }; \
         float la; self.lb = 1; };\n",
    );
    assert_eq!(
        found,
        [(
            Code::E0205,
            "Type mismatch on redeclaration of la. float, should be .float".to_owned()
        )]
    );
}

// spec FTEF-6.40: a union's expansion warns of a member whose name a local or a global has,
// and of a member with no name that is no struct, as warnings with no name; its fields are found
#[test]
fn a_union_expansions_conflicts_are_warned() {
    let fte = |source: &str| diags(&format!("#pragma target fte\nentity self;\n{source}\n"));
    let conflict = |name: &str| {
        (
            Code::W0117,
            format!(
                "conflicting offsets for nameless union/struct expansion of {name}. Ignoring new def."
            ),
        )
    };
    assert_eq!(
        fte(".float health; .union { float health; float fa; }; void() g = { self.fa = 1; };"),
        [conflict("health")]
    );
    assert_eq!(
        fte("float la; void() g = { .union { float la; vector lb; }; self.lb_y = 1; };"),
        [conflict("la")]
    );
    assert_eq!(
        fte("void() g = { float la; .union { float la; float lb; }; self.lb = 1; };"),
        [conflict("la")]
    );
    let nameless = fte(".union { float; float b; }; void() g = { self.b = 1; };");
    assert!(
        nameless.contains(&(
            Code::W0117,
            "nameless field union/struct generating nameless def.".to_owned()
        )),
        "{nameless:?}"
    );
    assert!(
        fte(
            ".union { float a; union { float b; string c; }; int d:3; }; .struct { float e[2]; }; \
             void() g = { self.c = \"x\"; self.e[1] = 2; };"
        )
        .is_empty()
    );
}

// spec FTEF-6.37, FTEF-6.42: a struct a body writes prints as its tag, in a member's message
// and a cast's
#[test]
fn a_blocks_struct_prints_as_its_tag() {
    let fte = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        fte("float r; void() g = { if (r) { struct S { float a; vector v; }; S s; r = s.v_y; } };"),
        ["v_y is not a member of S"]
    );
    assert_eq!(
        fte("float r; void() g = { struct S { float a; }; S s; r = s; };"),
        ["Cannot cast from struct S to float"]
    );
}

// spec FTEF-6.22: a struct or union with no tag has its members, its layout and its name
#[test]
fn a_struct_with_no_tag_is_a_type_of_its_own() {
    let fte = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        fte("typedef struct { float a; vector v; } T; T t; void() g = { t.a = \"s\"; };"),
        ["Cannot cast from string to float"]
    );
    assert_eq!(
        fte("typedef struct { float a; vector v; } T; T t; void() g = { t.zz = 1; };"),
        ["zz is not a member of <struct>"]
    );
    assert_eq!(
        fte("union { float a; vector v; } u; void() g = { u.q = 1; };"),
        ["q is not a member of <union>"]
    );
    assert_eq!(
        fte("union { float a; vector v; } uu; float arr[1]; void() g = { arr[sizeof(uu)] = 1; };"),
        ["(constant) array index out of bounds (0 <= 12 < 1)"]
    );
    assert_eq!(
        fte(
            "struct { float a; vector v; } anon; float arr[1]; void() g = { arr[sizeof(anon)] = \
             1; anon.a = \"s\"; };"
        ),
        [
            "(constant) array index out of bounds (0 <= 16 < 1)",
            "Cannot cast from string to float"
        ]
    );
    assert_eq!(
        fte(
            "typedef union { float a; vector v; } U; float arr[1]; void() g = { arr[sizeof(U)] = 1; };"
        ),
        ["(constant) array index out of bounds (0 <= 12 < 1)"]
    );
    let two = |a: &str, b: &str| {
        fte(&format!(
            "typedef {a} A; typedef {b} B; A a; B b; void() g = {{ a = b; }};"
        ))
    };
    assert_eq!(
        two("struct { float a; }", "struct { float a; }"),
        Vec::<String>::new()
    );
    assert_eq!(
        two("struct { float a; }", "struct { vector a; }"),
        ["Cannot cast from struct <struct> to struct <struct>"]
    );
    assert_eq!(
        two("union { float a; }", "struct { float a; }"),
        ["Cannot cast from struct <struct> to union <union>"]
    );
}

// spec FTEF-6.23: an 8- or 16-bit struct member is a bitfield at bit 0 of its word
#[test]
fn a_narrow_member_is_a_bitfield_at_bit_zero() {
    let defs = "struct S { int a : 3; int b : 5; __int8 c; __uint16 h; float f; }; S st; S *ps;";
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!("{defs}\nvoid() g = {{ {statement} }};\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let bitcopy = [
        "BitandInt function not defined: cannot emulate int&int",
        "Opcode \"&|BITAND_I\" not valid for target. Consider the use of: #pragma target fte",
        "BitorInt function not defined: cannot emulate int|int",
        "Opcode \"||BITOR_I\" not valid for target. Consider the use of: #pragma target fte",
    ];
    assert_eq!(messages("st.h = 1;"), bitcopy);
    assert_eq!(messages("st.c = 1;"), bitcopy);
    let mut pointer = vec![
        "memgetval function not defined: cannot emulate OP_LOADP_*",
        "Opcode \"=|LOADP_I\" not valid for target. Consider the use of: #pragma target fte",
    ];
    pointer.extend(bitcopy);
    assert_eq!(messages("ps->h = 2;"), pointer);
}

// spec FTEF-6.25: a call through a struct's function member reads the member type's parameters
#[test]
fn a_struct_function_member_is_called_by_its_type() {
    let found: Vec<String> = diags(
        "#pragma target fte\ntypedef struct { float(entity e = __NULL__) get; float(float a) two; } \
         api_t; api_t w; float x; void() g = { x = w.get(); x = w.two(); };\n",
    )
    .into_iter()
    .map(|(_, message)| message)
    .collect();
    assert_eq!(
        found,
        ["too few parameters on call to w, a will be UNDEFINED"]
    );
}

// spec FTEF-6.28: a member of a struct or union of size 0 is the fatal error "NAME was not
// defined yet"
// spec QCD-4.63: E0362 for a member of a struct of size 0
// spec FTEF-6.27: a bitfield's width is a signed integer, its layout C's unsigned arithmetic
#[test]
fn a_struct_of_no_size_has_no_members() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        messages("struct T; T *pt; float x; void() g = { x = pt->a; };"),
        ["T was not defined yet"]
    );
    assert_eq!(
        messages("struct T2 { }; T2 t; float x; void() g = { x = t.a; };"),
        ["struct T2 has no members", "T2 was not defined yet"]
    );
    assert_eq!(
        messages("struct S { int a : -1; }; S s; void() g = { s.a = 1; };"),
        ["S was not defined yet"]
    );
    assert_eq!(
        messages("struct S { int a : -3; int b : 2; }; S s; float x; void() g = { x = s.b; };"),
        ["S was not defined yet"]
    );
    assert_eq!(
        messages("struct S { int a : -1; int b; }; S s; float x; void() g = { x = s.b; };"),
        Vec::<String>::new()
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
