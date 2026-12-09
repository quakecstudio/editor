// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-6 struct and union: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-6.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::resolve::MemberShape;
use crate::symbol::FileId;
use crate::tests::fixtures::aggregates::aggregate_messages;
use crate::tests::fixtures::emulation::{BITAND_I, BITOR_I, DIV_I, MEMGETVAL, MUL_I, SUB_I, loadp};
use crate::tests::fixtures::pointers::{
    add, and, id, memgetval, mul, or, pointer_diags, pointer_fte,
};
use crate::tests::fixtures::shapes::named;
use crate::tests::fixtures::statements::lined;
use crate::tests::fixtures::type_declarations::{check, declared_errors};
use crate::tests::{FLOAT, d, diags, fte_index_of as index, helper, not_valid};
use crate::tests::{ModuleSpec, resolve};
use crate::ty::{SimpleType, Type};

// spec FTEF-6.12: a struct is cast to and from nothing else, named `struct NAME` in the message
#[test]
fn a_struct_cast_names_the_struct() {
    assert_eq!(
        aggregate_messages("struct S { float a; }; S x = 1;"),
        [d(Code::E0213, "Cannot cast from float to struct S")]
    );
    assert_eq!(
        aggregate_messages("struct S { float a; }; S s; float x = s;"),
        [d(Code::E0213, "Cannot cast from struct S to float")]
    );
}

// spec FTEF-6.16: a struct's static member is the global `S::NAME`, and an array of structs has
// only its length
#[test]
fn a_struct_static_member_is_a_global() {
    assert_eq!(
        aggregate_messages("struct S { static float a; float b; }; void() g = { S::a = 1; };"),
        []
    );
    assert_eq!(
        aggregate_messages("struct S { static float a; float b; }; float x = S::a;"),
        [d(Code::E0214, "initializer for 'x' is not constant")]
    );
    assert_eq!(
        aggregate_messages("struct S { float b; }; void() g = { S::b = 1; };"),
        [d(Code::E0301, "Unknown value \"S::b\"")]
    );
    assert_eq!(
        aggregate_messages(
            "struct S { float a; }; void() g = { local S x[2]; local float n = x.length; };"
        ),
        []
    );
    assert_eq!(
        aggregate_messages("struct S { float a; }; S x[2]; void() g = { local float n = x.a; };"),
        [d(Code::E0204, "expected length, found a")]
    );
}

// spec FTEF-6.36: a struct member's array size is an integer constant and no 0
// spec QCD-3.61: E0356 "cannot cope with 0-sized arrays"
#[test]
fn a_member_array_size_is_a_nonzero_integer() {
    let zero = [d(Code::E0356, "cannot cope with 0-sized arrays")];
    for size in ["[0]", "[0x0]", "[2][0]"] {
        assert_eq!(
            aggregate_messages(&format!("struct S {{ float a{size}; }};")),
            zero,
            "{size}"
        );
    }
    let not_integer = d(Code::E0262, "Value is not an integer constant");
    assert_eq!(
        aggregate_messages("struct S { float a[1.5]; };"),
        std::slice::from_ref(&not_integer)
    );
    let unknown = [d(Code::E0301, "Unknown value \"A\"."), not_integer];
    assert_eq!(aggregate_messages("struct S { float a[A]; };"), unknown);
    assert_eq!(aggregate_messages("struct S { int a : A; };"), unknown);
    for source in [
        "float A = 2; struct S { float a[A]; };",
        "struct S { float a[2.0]; };",
        "struct S { float a[-1]; };",
    ] {
        assert_eq!(aggregate_messages(source), [], "{source}");
    }
}

// spec FTEF-6.36: a member's size that is no constant, or folds to no integer, is "Value is not
// an integer constant", once, after any statement it would generate at global scope
#[test]
fn a_member_size_that_folds_to_no_integer_is_refused() {
    let not_integer = [d(Code::E0262, "Value is not an integer constant")];
    assert_eq!(
        aggregate_messages("float n; struct S { float m[n*2]; };"),
        [
            d(
                Code::E0345,
                "Unable to generate statements at global scope (MUL_F)."
            ),
            not_integer[0].clone(),
        ]
    );
    for source in [
        "float n; struct S { float m[n]; };",
        "struct S { float m[5/2]; };",
        "struct S { float m[\"a\"]; };",
        "struct S { float k[2][5/2]; };",
        "#pragma target fte\nconst __double D = 2.5; struct S { float m[D]; };",
        "#pragma target fte\nconst __double D = 2.5; struct S { float m[D * 1]; };",
    ] {
        assert_eq!(aggregate_messages(source), not_integer, "{source}");
    }
    for source in [
        "const float N = 6; struct S { float m[N*2]; };",
        "struct S { float m[6/2]; float k[2][sizeof(float)]; };",
        "#pragma target fte\nconst __double E = 3; struct S { float m[E]; };",
        "#pragma target fte\nconst __double E = 3; struct S { float m[E * 1]; };",
    ] {
        assert_eq!(aggregate_messages(source), [], "{source}");
    }
}

// spec FTEF-6.26: an error about a braced element stands at its `{`
#[test]
fn a_braced_elements_error_stands_at_its_brace() {
    let lines = |source: &str| -> Vec<usize> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        db.set_file(
            FileId::new(0),
            PathBuf::from("t.qc"),
            source.as_bytes().to_vec(),
        );
        db.analyze_module(&ModuleInput {
            compiled: vec![FileId::new(0)],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| {
            source
                .get(..d.diagnostic.span.start)
                .map_or(0, |before| before.matches('\n').count() + 1)
        })
        .collect()
    };
    assert_eq!(
        lines(
            "struct P { float a; }; struct C : P { vector v; float w; }; C c = { {\n1 }, 2 \
             };\n"
        ),
        [1]
    );
    assert_eq!(
        lines("union U { float a; float b; }; U u = { 1,\n{\n2 } };\n"),
        [2]
    );
}

// spec FTEF-6.26: an element that should be braced is named by its first token, a comment before
// it aside
// spec FTEF-5.7: a value where a row of an array type's braces belong is "expected {"
#[test]
fn an_unbraced_element_is_named_by_its_first_token() {
    let expected = |found: &str| vec![d(Code::E0204, &format!("expected {{, found {found}"))];
    assert_eq!(
        aggregate_messages("#pragma target fte\nfloat x[2][2] = { /* c */ 1, 2 };"),
        expected("1")
    );
    assert_eq!(
        aggregate_messages("#pragma target fte\nfloat x[2][2] = { {1,2}, /* c */ 3 };"),
        expected("3")
    );
}

// spec FTEF-6.30: a member's size or width that names a variable is no integer constant, and an
// unknown name read there is a global `variant`
#[test]
fn a_member_size_names_a_constant() {
    let not_integer = d(Code::E0262, "Value is not an integer constant");
    for source in [
        "float y; struct S { int a : y; };",
        "float y; struct S { float a[y]; };",
    ] {
        assert_eq!(
            aggregate_messages(source),
            std::slice::from_ref(&not_integer),
            "{source}"
        );
    }
    assert_eq!(
        aggregate_messages(
            "const int k = 3; enum { E = 2 }; struct S { int a : k; float b[k]; int c : E; };"
        ),
        []
    );
    for source in [
        "struct S { float a[A]; }; float u = A;",
        "struct S { int a : A; }; float u = A;",
    ] {
        let mut found = aggregate_messages(source);
        found.sort();
        let mut expected = vec![
            d(Code::E0301, "Unknown value \"A\"."),
            not_integer.clone(),
            d(Code::E0214, "initializer for 'u' is not constant"),
        ];
        expected.sort();
        assert_eq!(found, expected, "{source}");
    }
}

// spec FTEF-6.14: a member through a pointer is loaded by its type at its offset, the pointer
// read first, and a struct through a pointer word by word, each word a statement the target
// must have
#[test]
fn struct_reads_through_a_pointer() {
    let member = [d(Code::W0235, MEMGETVAL), loadp("LOADP_F")];
    for read in ["p->a", "p.a", "(*p).a", "p[0].a"] {
        let source = format!(
            "struct S {{ float a; }}; void() g = {{ local S *p = 0; local float f = {read}; }};\n"
        );
        assert_eq!(diags(&source), member, "{read}");
    }
    assert_eq!(
        diags(
            "struct S { float a; }; void() g = { local S **pp = 0; local float f = (*pp)->a; };\n"
        ),
        [
            d(Code::W0235, MEMGETVAL),
            loadp("LOADP_I"),
            d(Code::W0235, MEMGETVAL),
            loadp("LOADP_F"),
        ]
    );
    for read in ["*p", "p[0]"] {
        let source = format!(
            "struct S {{ float a; }}; void() g = {{ local S *p = 0; local S y = {read}; }};\n"
        );
        assert_eq!(diags(&source), [loadp("LOADP_I")], "{read}");
    }
    assert_eq!(
        diags("struct S { float a; vector v; }; void() g = { local S *p = 0; local S y = *p; };\n"),
        [loadp("LOADP_V")]
    );
    assert_eq!(
        diags("struct S { float a; }; void() g = { local S *p = 0; p->a = 1; };\n"),
        []
    );
}

// spec FTEF-6.15: a bitfield store reads its word and packs the value in by `&`, `<<` and `|`,
// the shift by the member's bit offset
#[test]
fn a_bitfield_store_packs_its_word() {
    let pack = [
        helper("BitandInt", "int&int"),
        d(Code::E0320, BITAND_I),
        helper("BitorInt", "int|int"),
        d(Code::E0320, BITOR_I),
    ];
    assert_eq!(
        diags("struct S { int a : 3; } x; void() g = { x.a = 1; };\n"),
        pack
    );
    assert_eq!(
        diags("struct S { int a : 3; }; void() g = { S s; s.a = 1; };\n"),
        pack
    );
    assert_eq!(
        diags("struct S { int a : 3; int b : 3; } x; int i; void() g = { x.b = i; };\n"),
        [
            helper("BitandInt", "int&int"),
            d(Code::E0320, BITAND_I),
            helper("BitandInt", "int&int"),
            d(Code::E0320, BITAND_I),
            helper("MulInt", "int*int"),
            d(Code::E0320, MUL_I),
            helper("BitorInt", "int|int"),
            d(Code::E0320, BITOR_I),
        ]
    );
    assert_eq!(
        diags("struct S { int a : 32; } x; void() g = { x.a = 1; local int i = x.a; };\n"),
        []
    );
    assert_eq!(
        diags("#pragma target fte\nstruct S { int a : 3; } x; void() g = { x.a = 1; };\n"),
        []
    );
}

// spec FTEF-6.15: a bitfield read is extended from its word, and through a pointer loaded by its
// width, any width but 8 and 16 refused
// spec QCD-4.57: E0353 "ptr-to-bitfld has unsupported bit depth"
#[test]
fn a_bitfield_read_is_extended() {
    let extended = [
        helper("MulInt", "int*int"),
        d(Code::E0320, MUL_I),
        d(Code::E0125, "itof emulation: denormals are unsafe temp_0"),
        helper("SubInt", "~int"),
        d(Code::E0320, SUB_I),
        helper("DivInt", "int/int"),
        d(Code::E0320, DIV_I),
        helper("SubInt", "~int"),
        d(Code::E0320, SUB_I),
        d(Code::E0320, DIV_I),
    ];
    assert_eq!(
        diags("struct S { int a : 3; } x; void() g = { local float f = x.a; };\n"),
        extended
    );
    let mut loaded = vec![d(Code::W0235, MEMGETVAL), loadp("LOADP_I")];
    loaded.extend(extended.iter().cloned());
    assert_eq!(
        diags("struct S { int a : 8; }; void() g = { local S *p = 0; local int i = p->a; };\n"),
        loaded
    );
    assert_eq!(
        diags("__int8 *q; void() g = { local int i = *q; };\n"),
        loaded
    );
    assert_eq!(
        diags("struct S { int a : 3; }; void() g = { local S *p = 0; local int i = p->a; };\n"),
        [d(Code::E0353, "ptr-to-bitfld has unsupported bit depth")]
    );
}

// spec FTEF-6.18: a store of 8 or 16 bits the target lacks is the word read, the value masked
// and shifted into it and the word stored; constants fold
// spec QCD-4.26: E0320 for each opcode the emulation emits and the target refuses
#[test]
fn a_narrow_store_is_emulated_on_its_word() {
    let word = memgetval();
    assert_eq!(
        id("*pc = c;"),
        [&word[..], &and()[..], &and()[..], &or()[..]].concat()
    );
    // The value 3 masked and shifted folds, its byte cleared and or-ed in.
    assert_eq!(id("*pc = 3;"), [&word[..], &and()[..], &or()[..]].concat());
    // A value of 0 leaves nothing to or in.
    assert_eq!(id("*pc = 0;"), [&word[..], &and()[..]].concat());
    // A float is made the integer the store takes, "Numerical overflow" for a fraction.
    assert_eq!(
        id("*pc = 3.5;")[0],
        d(
            Code::W0234,
            "Numerical overflow. 3.500000 will be rounded to 3"
        )
    );
    assert_eq!(pointer_fte("*pc = c;"), []);
    assert_eq!(pointer_fte("pc[i] = c;"), []);
}

// spec FTEF-6.18: through a pointer a bitfield stores by its bits, 8 or 16, else "ptr-to-bitfld
// has unsupported bit depth", one that does not start its word first "has a bit offset"
// spec QCD-4.57: E0353 for a bitfield of another width through a pointer
// spec QCD-4.58: E0357 "left operand (NAME) has a bit offset"
#[test]
fn a_bitfield_through_a_pointer_stores_by_its_bits() {
    let depth = d(Code::E0353, "ptr-to-bitfld has unsupported bit depth");
    assert_eq!(pointer_fte("ps->a = 1;"), std::slice::from_ref(&depth));
    assert_eq!(
        pointer_fte("ps->b = 1;"),
        [
            d(Code::E0357, "left operand (ps) has a bit offset"),
            depth.clone()
        ]
    );
    assert_eq!(id("ps->a += 1;"), [depth]);
}

// spec FTEF-6.51: a bitfield of an element at an index that is no constant is stored through the
// element's address as through a pointer, by its bits or "ptr-to-bitfld has unsupported bit
// depth", one that does not start its word first "has a bit offset"; at a constant index it is
// packed into its word
// spec QCD-4.58: E0357 for a bitfield of an element at an index that is no constant
#[test]
fn a_bitfield_of_an_element_stores_through_its_address() {
    let depth = d(Code::E0353, "ptr-to-bitfld has unsupported bit depth");
    assert_eq!(pointer_fte("sarr[i].a = 1;"), std::slice::from_ref(&depth));
    assert_eq!(
        pointer_fte("sarr[i].b = 1;"),
        [
            d(Code::E0357, "left operand (sarr) has a bit offset"),
            depth
        ]
    );
    assert_eq!(pointer_fte("sarr[1].b = 1;"), []);
}

// spec FTEF-6.18: a struct through a pointer at an index is stored word by word, each word's
// offset added to the index; a 64-bit value by two words when the target has no
// `OP_STOREP_I64`
// spec FTEF-31.7: the index is scaled by the size of what the pointer points at
#[test]
fn a_struct_through_a_pointer_stores_word_by_word() {
    assert_eq!(id("pt[i] = st;"), [&mul()[..], &add()[..]].concat());
    assert_eq!(id("pl[i] = l;"), [&mul()[..], &add()[..]].concat());
    assert_eq!(id("*pt = st;"), []);
    assert_eq!(id("*pl = l;"), []);
    assert_eq!(pointer_fte("pt[i] = st;"), []);
}

// spec FTEF-6.18: a target whose stores take no offset adds the index to the pointer by
// `OP_ADD_PIW`, which `undefwordsize` blocks
// spec QCD-4.32: E0326 "Making assumptions about pointer sizes was blocked."
#[test]
fn a_store_without_an_offset_adds_the_index_to_the_pointer() {
    let blocked = d(
        Code::E0326,
        "Making assumptions about pointer sizes was blocked.",
    );
    let dp = |statement: &str| pointer_diags("#pragma target dp_20240101", statement);
    assert_eq!(dp("p[i] = 1;"), std::slice::from_ref(&blocked));
    assert_eq!(dp("*pl = l;"), std::slice::from_ref(&blocked));
    assert_eq!(dp("pl[i] = l;"), [blocked.clone(), blocked.clone()]);
    assert_eq!(dp("pt[i] = st;"), [blocked.clone(), blocked.clone()]);
    assert_eq!(dp("*pt = st;"), [blocked]);
}

// spec FTEF-6.19: a member through a pointer is at an index: its offset, added to an index before
// it by `OP_ADD_I`, or `OP_ADD_F` on a target without it; a narrower member's index counted in
// its units
#[test]
fn a_member_through_a_pointer_is_at_its_offset() {
    // F313 makes the emulation's warnings errors.
    let itof = d(Code::E0125, "itof emulation: denormals are unsafe temp_0");
    let ftoi = d(Code::E0125, "ftoi emulation: denormals are unsafe");
    assert_eq!(id("pt[i].v = w;"), [&mul()[..], &[itof, ftoi][..]].concat());
    let blocked = d(
        Code::E0326,
        "Making assumptions about pointer sizes was blocked.",
    );
    assert_eq!(
        pointer_diags("#pragma target dp_20240101", "pt->v = w;"),
        [blocked]
    );
    assert_eq!(pointer_fte("pq[i].h = 1;"), []);
    assert_eq!(id("pq[i].h = 1;")[..4], [&mul()[..], &mul()[..]].concat());
}

// spec FTEF-6.15: a bitfield is read as its own type, `__uint` for an unsigned one
// spec FTEF-2.12: an 8- or 16-bit integer, an element of an array of them included, is read as
// its word and stored as its own type
// spec FTEF-31.1: a string's character is a float at a float index, else an `__int32`
#[test]
fn reads_and_stores_of_bitfields_characters_and_narrow_integers() {
    let defs = "#pragma target fte\nstruct B { __uint b:4; int a:4; }; B bf; string txt; \
                __uint8 narr[4]; __uint8 un8;";
    let found = |statement: &str| -> Vec<String> {
        pointer_diags(defs, statement)
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    };
    for (statement, message) in [
        (
            "local string q = bf.b;",
            "Implicit cast from __uint to string",
        ),
        (
            "local entity q = bf.a;",
            "Implicit cast from __int32 to entity",
        ),
        (
            "local string q = txt[1];",
            "Cannot cast from float to string",
        ),
        (
            "local string q = txt[1.5];",
            "Cannot cast from float to string",
        ),
        (
            "local string q = txt[i];",
            "Implicit cast from __int32 to string",
        ),
        (
            "local string q = narr[1];",
            "Implicit cast from __uint32 to string",
        ),
        (
            "local string q = un8;",
            "Implicit cast from __uint32 to string",
        ),
        ("narr[1] = \"a\";", "Implicit cast from string to __uint8"),
        ("narr[i] = \"a\";", "Implicit cast from string to __uint8"),
        (
            "narr[1] = 1.5;",
            "Numerical overflow. 1.500000 will be rounded to 1",
        ),
    ] {
        assert_eq!(found(statement), [message], "{statement}");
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

// spec FTEF-6.13: a struct's words and each member's word, a parent's members first, a static
// member and a bitfield left out
#[test]
fn struct_layouts_are_recorded() {
    let i = index(
        "typedef struct { string m; vector v; float f; } P;\nP p;\n\
         struct base { float a; };\nstruct child : base { float b; static float s; int bits : 3; };\n\
         struct child c;\n",
    );
    let p = &i.struct_shape(&named("P")).unwrap();
    assert_eq!(p.words, 5);
    let member = |name: &str, ty: Type, word: u32| MemberShape {
        name: name.to_owned(),
        ty,
        word,
        elements: None,
    };
    assert_eq!(
        p.members,
        [
            member("m", Type::Simple(SimpleType::String), 0),
            member("v", Type::Simple(SimpleType::Vector), 1),
            member("f", FLOAT, 4),
        ]
    );
    let c = &i.struct_shape(&named("struct child")).unwrap();
    assert_eq!(c.words, 3);
    assert_eq!(c.members, [member("a", FLOAT, 0), member("b", FLOAT, 1)]);
}

// spec FTEF-6.13: a member array's elements are recorded, and a struct a member is of too
#[test]
fn member_arrays_and_nested_structs_are_recorded() {
    let i = index(
        "typedef struct { float x[2]; } In;\ntypedef struct { In i; float y; } Out;\nOut o;\n",
    );
    let out = &i.struct_shape(&named("Out")).unwrap();
    assert_eq!(out.words, 3);
    assert_eq!(out.members[0].word, 0);
    assert_eq!(out.members[1].word, 2);
    let inner = &i.struct_shape(&named("In")).unwrap();
    assert_eq!(inner.members[0].elements, Some(2));
}

// spec FTEF-6.13: the struct a typedef stands for, which a value of it is typed as, has the
// typedef's layout, and a member's pointer target and field struct are laid out as a
// definition's are
#[test]
fn a_typedefs_struct_and_a_members_targets_are_recorded() {
    let i = index(
        "typedef struct { int id; float cost; } nb_t;\ntypedef struct { float x; vector y; } fs_t;\n\
         typedef struct { vector o; nb_t *list; .fs_t f; } node_t;\nnode_t ns[2];\n",
    );
    let node = i.struct_shape(&named("node_t")).unwrap();
    let anonymous = i.alias(&named("node_t")).unwrap();
    assert_ne!(anonymous, &named("node_t"));
    assert_eq!(i.struct_shape(anonymous), Some(node));
    assert_eq!(i.struct_shape(&named("nb_t")).unwrap().words, 2);
    assert_eq!(i.struct_shape(&named("fs_t")).unwrap().words, 4);
}

// spec FTEF-6.12: a struct with no tag is a type of its own, so two files' written at one offset
// are two types, each typedef with its own members
#[test]
fn structs_with_no_tag_in_two_files_are_two_types() {
    let i = resolve(&ModuleSpec {
        files: &[
            "typedef struct { string materials; int members; } decal_t;\ndecal_t *d;\n",
            "typedef struct { string name; string title; int max; } ammo_t;\nammo_t a[2];\n",
        ],
        dialect: Dialect::Fteqcc,
        ..ModuleSpec::default()
    });
    let names = |ty: &str| -> Vec<String> {
        i.struct_shape(&named(ty))
            .unwrap()
            .members
            .iter()
            .map(|m| m.name.clone())
            .collect()
    };
    assert_eq!(names("decal_t"), ["materials", "members"]);
    assert_eq!(names("ammo_t"), ["name", "title", "max"]);
    assert_ne!(i.alias(&named("decal_t")), i.alias(&named("ammo_t")));
}

// spec FTEF-6.13: a bitfield and a narrow integer are left out of a struct's members, even at
// the start of a word
#[test]
fn bitfields_and_narrow_members_are_left_out() {
    let i = index(
        "typedef struct { int b : 3; float f; } B;\nB bb;\n\
         typedef struct { __int8 c; float g; } N;\nN nn;\n",
    );
    let names = |ty: &str| -> Vec<String> {
        i.struct_shape(&named(ty))
            .unwrap()
            .members
            .iter()
            .map(|m| m.name.clone())
            .collect()
    };
    assert_eq!(names("B"), ["f"]);
    assert_eq!(names("N"), ["g"]);
}

// spec FTEF-6.53: a struct of 8- and 16-bit members records its bits and its alignment; one of
// whole words a word's alignment
// spec FTEF-6.54: a member that is such a struct and starts a word is reached at its word, kept
// apart from the members copied as words
#[test]
fn a_narrow_structs_bits_alignment_and_place_are_recorded() {
    let i = index(
        "typedef struct { __int8 a; __int8 b; } s_t;\n\
         typedef struct { float x; s_t m; s_t n; } o_t;\ns_t g;\no_t o;\n",
    );
    let s = i.struct_shape(&named("s_t")).unwrap();
    assert_eq!((s.words, s.bits, s.align), (1, 16, 8));
    let o = i.struct_shape(&named("o_t")).unwrap();
    assert_eq!(o.align, 32);
    assert_eq!(o.members.len(), 1);
    // `n` starts at the second byte of `m`'s word, so only `m` is placed at a word.
    assert_eq!(o.packed.len(), 1);
    assert_eq!((o.packed[0].name.as_str(), o.packed[0].word), ("m", 1));
    assert_eq!(o.member("m").map(|m| m.word), Some(1));
    assert_eq!(o.member("x").map(|m| m.word), Some(0));
    assert!(o.member("n").is_none());
}

// spec FTEF-6.38: an anonymous struct's or union's members are reached as the struct's own, at
// their words from its start, nested ones too
#[test]
fn an_anonymous_members_members_are_reached() {
    let i = index(
        "struct S { float k; struct { float a; float b[3]; }; \
         union { float c; struct { float x; float y; }; }; };\nS s;\n",
    );
    let s = i.struct_shape(&named("S")).unwrap();
    let word = |name: &str| s.member(name).map(|m| (m.word, m.elements));
    assert_eq!(word("k"), Some((0, None)));
    assert_eq!(word("a"), Some((1, None)));
    assert_eq!(word("b"), Some((2, Some(3))));
    assert_eq!(word("c"), Some((5, None)));
    assert_eq!(word("x"), Some((5, None)));
    assert_eq!(word("y"), Some((6, None)));
    assert!(s.members.iter().all(|m| m.name != "a"));
}

// spec FTEF-6.7: a struct member followed by a token that starts no `;`, `,` or `}` is "missing
// semi-colon", and a `}` while the member is open is too
#[test]
fn a_struct_member_needs_its_semicolon() {
    for source in [
        "typedef union { float string b; } S1;\n",
        "struct S { float a vector b; };\n",
        "struct S { float a };\n",
    ] {
        let first = lined(source).into_iter().next().map(|(_, m)| m);
        assert_eq!(first.as_deref(), Some("missing semi-colon"), "{source}");
    }
}

// spec FTEF-6.13: a struct's members are laid out bit by bit, each aligned to its type, a
// bitfield only where it would cross its alignment, a union's all at 0, the tail padded to the
// largest alignment; `sizeof` is the bits over 8 when they are no whole words, else 4 a word
#[test]
fn struct_layouts() {
    for (st, size) in [
        ("struct s {float a; vector b;}", 16),
        ("struct s {__int8 a; __int8 b; float c;}", 8),
        ("struct s {__int8 a; __int16 b;}", 4),
        ("struct s {int a:3; int b:5;}", 4),
        ("struct s {int a:30; int b:5;}", 8),
        ("union s {float a; vector b;}", 12),
        ("struct s {float a[4]; __int8 c[3];}", 20),
        ("struct s {int a:40;}", 8),
        ("struct s {__int16 a; int b:20;}", 8),
        ("struct s {__int8 a; int b:20;}", 4),
        ("struct s {__int8 a[3];}", 3),
    ] {
        let source =
            format!("{st}; float arr[1]; void() g = {{ local float n; n = arr[sizeof(s)]; }};\n");
        let message = format!("(constant) array index out of bounds (0 <= {size} < 1)");
        assert_eq!(diags(&source), [d(Code::W0249, &message)], "{st}");
    }
}

// spec FTEF-6.12: a struct is cast to and from nothing but itself, in a body as in an
// initialiser: an operand, a value stored and a written cast
// spec FTEF-30.21: a struct's test is "conditional type mismatch"
#[test]
fn struct_values_in_bodies() {
    let source = |statement: &str| {
        format!("float a; struct st {{float x, y;}}; st t;\nvoid() g = {{ {statement} }};\n")
    };
    let cannot = d(Code::E0213, "Cannot cast from struct st to float");
    assert_eq!(
        diags(&source("a = t + a;")),
        [
            d(Code::E0302, "type mismatch for + (struct st and float)"),
            cannot.clone()
        ]
    );
    assert_eq!(diags(&source("a = t;")), std::slice::from_ref(&cannot));
    assert_eq!(
        diags(&source("a = (float)t;")),
        std::slice::from_ref(&cannot)
    );
    assert_eq!(
        diags(&source("t = 0;")),
        [d(Code::E0213, "Cannot cast from float to struct st")]
    );
    assert_eq!(diags(&source("local st u = t; u = t;")), []);
    for test in ["a = (t ? 1 : 2);", "if (t) a = 1;", "while (t) a = 1;"] {
        assert_eq!(
            diags(&source(test)),
            [d(Code::W0247, "conditional type mismatch: struct")],
            "{test}"
        );
    }
}

// spec FTEF-6.37, QCD-3.44: a struct given a body again is compared with the first
#[test]
fn a_struct_redefined_differently_is_refused() {
    check(
        Code::E0246,
        &[
            "struct S { float a; }; struct S { float b; };",
            "struct S { float a; }; struct S { float a; float b; };",
            "struct S { float a; }; struct S { vector a; };",
            "struct S { float a; }; struct S { float a[2]; };",
            "struct S { float a; float b; }; struct S { float b; float a; };",
            "struct float { float a; };",
            "union U { float a; }; union U { vector a; };",
        ],
        &[
            "struct S { float a; }; struct S { float a; };",
            "union U { float a; }; struct U { float a; };",
            "struct S { float a; }; struct S;",
            "struct S; struct S { float a; };",
        ],
    );
}

// spec FTEF-6.37, QCD-3.45, QCD-3.46, QCD-3.47: a struct's parent is a struct defined before,
// and the same one each time
#[test]
fn a_structs_parent_is_checked() {
    check(
        Code::E0247,
        &["struct S : P { float b; };"],
        &["struct P { float a; }; struct S : P { float b; };"],
    );
    check(
        Code::E0248,
        &[
            "class E { float e; }; struct S : E { float b; };",
            "struct S : float { float b; };",
        ],
        &[],
    );
    check(
        Code::E0249,
        &[
            "struct P { float a; }; struct Q { float a; }; struct S : P { float b; }; \
             struct S : Q { float b; };",
            "struct P { float a; }; struct S; struct S : P { float b; }; struct S : P { float b; };",
        ][..1],
        &[],
    );
}

// spec FTEF-6.9, QCD-3.48: a bitfield is an integer's, at most 64 bits wide
#[test]
fn a_bitfield_is_an_integers() {
    check(
        Code::E0250,
        &[
            "struct S { float a : 3; };",
            "struct S { string a : 3; };",
            "struct S { int a : 65; };",
            "struct S { __int8 a : 3; };",
            "struct S { __double a : 3; };",
        ],
        &[
            "struct S { int a : 3; };",
            "struct S { __uint a : 3; };",
            "struct S { __int64 a : 3; };",
            "struct S { int a : 40; };",
        ],
    );
}

// spec FTEF-6.37, QCD-3.52: a member of the struct's own type, or of one with no body so far,
// is "not fully defined yet", a pointer to it is not
#[test]
fn a_member_of_an_incomplete_struct_is_refused() {
    check(
        Code::E0255,
        &[
            "struct S { struct S next; };",
            "struct S { struct T t; };",
            "struct T; struct S { struct T t; };",
        ],
        &[
            "struct S { struct S *next; };",
            "struct S { struct T *t; };",
            "struct T { float a; }; struct S { struct T t; };",
        ],
    );
}

// spec FTEF-6.42, QCD-4.16: a name found twice among a struct's members is "multiple members",
// in any case under `-Fcaseinsens`
#[test]
fn a_member_found_twice_is_refused() {
    let union = "union U { float a; float A; }; U x; void() g = { x.A = 1; };";
    assert_eq!(declared_errors(union, &["-Fcaseinsens"]), [Code::E0252]);
    assert_eq!(declared_errors(union, &[]), []);
    let twice = "struct S { float a; vector a; }; S x; void() g = { x.a = 1; };";
    assert_eq!(declared_errors(twice, &[]), [Code::E0252]);
    let same = "struct S { float a; float a; }; S x; void() g = { x.a = 1; };";
    assert_eq!(declared_errors(same, &[]), [Code::E0252]);
    let redeclared = "struct S { float a; }; struct S { float a; }; S x; void() g = { x.a = 1; };";
    assert_eq!(declared_errors(redeclared, &[]), []);
}

// No spec statement: FTEF-19.41 is silent on a `var` member function, which the resolver keeps
// as a field of function type that no body defines, so it has none to miss; `__var` is the same.
#[test]
fn a_var_member_function_needs_no_body() {
    for source in ["class C { var void() m; };", "class C { __var void() m; };"] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}

// spec FTEF-6.12: a struct is cast to and from nothing but itself; an aggregate or a value of
// the struct initialises one
#[test]
fn a_struct_is_cast_to_and_from_nothing() {
    check(
        Code::E0213,
        &[
            "struct S { float a; }; S s = 1;",
            "struct S { float a; }; S s = 0;",
            "struct S { float a; }; S s; float x = s;",
            "struct S { float a; }; void() g = { (struct S)0; };",
        ],
        &[
            "struct S { float a; }; S s = { 1 };",
            "struct S { float a; }; S s = { 1 }; S t = s;",
            "struct S { float a; }; S s; void() g = { local S t = s; };",
        ],
    );
}

// spec FTEF-6.8, FTEF-6.37: under `-Fcaseinsens` a struct's tag in another case is the struct,
// whose body given again in that case is "redeclared differently" (the names differ); without
// it the tag is a new struct, and the name alone no type
#[test]
fn a_struct_tag_is_found_in_any_case() {
    let by_name = "struct S { float a; }; s x;";
    assert_eq!(declared_errors(by_name, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(by_name, &[]), [Code::E0203]);
    let by_tag = "struct S { float a; }; struct s x;";
    assert_eq!(declared_errors(by_tag, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(by_tag, &[]), []);
    for again in [
        "struct S { float a; }; struct s { float a; };",
        "struct S { float a; }; struct s { float b; };",
    ] {
        assert_eq!(
            declared_errors(again, &["-Fcaseinsens"]),
            [Code::E0246],
            "{again}"
        );
        assert_eq!(declared_errors(again, &[]), [], "{again}");
    }
    let parent = "struct P { float p; }; struct S : p { float a; };";
    assert_eq!(declared_errors(parent, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(parent, &[]), [Code::E0247]);
}

// spec FTEF-6.42, QCD-4.19: a member no struct of the chain has is "not a member", and an
// array takes `.length` alone
#[test]
fn a_missing_member_and_an_arrays_member_are_refused() {
    assert_eq!(
        declared_errors("struct S { float a; }; void() g = { S s; s.b = 1; };", &[]),
        [Code::E0261]
    );
    assert_eq!(
        declared_errors(
            "struct P { float a; }; struct S : P { float b; }; void() g = { S s; s.a = 1; };",
            &[]
        ),
        []
    );
    assert_eq!(
        declared_errors(
            "struct S { struct { float a; }; float b; }; void() g = { S s; s.a = 1; };",
            &[]
        ),
        []
    );
    assert_eq!(
        declared_errors(
            "struct S { float a; }; S x[2]; void() g = { x.a = 1; };",
            &[]
        ),
        [Code::E0204]
    );
    assert_eq!(
        declared_errors("float x[2]; void() g = { local float n = x.length; };", &[]),
        []
    );
}

// spec FTEF-6.9, QCD-3.56: a width's names are values and its literal is an integer
#[test]
fn a_bitfields_width_is_an_integer_constant() {
    assert_eq!(
        declared_errors("struct S { int a : b; };", &[]),
        [Code::E0301, Code::E0262]
    );
    assert_eq!(
        declared_errors("struct S { int a : 1.5; };", &[]),
        [Code::E0262]
    );
    assert_eq!(
        declared_errors("float b = 2; struct S { int a : b; };", &[]),
        []
    );
    assert_eq!(declared_errors("struct S { int a : (1 + 2); };", &[]), []);
}

// spec FTEF-6.37, QCD-3.52: a field of a struct with no body so far is "not fully defined"
#[test]
fn a_field_of_an_incomplete_struct_is_refused() {
    assert_eq!(declared_errors(".struct S fl;", &[]), [Code::E0255]);
    assert_eq!(
        declared_errors("struct S; .struct S fl;", &[]),
        [Code::E0255]
    );
    assert_eq!(
        declared_errors("struct S { float a; }; .struct S fl;", &[]),
        []
    );
}

// spec FTEF-6.8: `struct float` names `float`, the type the name finds
#[test]
fn a_struct_keyword_before_a_types_name_names_that_type() {
    assert_eq!(declared_errors("struct float x = 1;", &[]), []);
    assert_eq!(declared_errors("class O { struct float x; };", &[]), []);
}

// spec FTEF-6.37, QCD-3.43: a parent named through a typedef is the struct, and a body whose
// members the parent has already has none of its own
#[test]
fn a_parent_through_a_typedef_and_a_parents_members() {
    assert_eq!(
        declared_errors(
            "typedef struct P { float a; } PP; struct S : PP { float b; };",
            &[]
        ),
        []
    );
    assert_eq!(
        declared_errors("struct P { float a; }; struct S : P { float a; };", &[]),
        [Code::E0243]
    );
    assert_eq!(
        declared_errors(
            "struct P { float a; }; struct S : P { float a; float b; };",
            &[]
        ),
        []
    );
}

// spec FTEF-6.42: a struct's name is no scope of its members or nested enum values
#[test]
fn a_struct_name_is_no_scope() {
    assert_eq!(
        declared_errors("struct S { enum { A }; float a; }; float y = S::A;", &[]),
        [Code::E0301]
    );
    assert_eq!(
        declared_errors("struct S { enum { A }; float a; }; float y = A;", &[]),
        []
    );
}

// spec FTEF-6.37: a struct's own name is no parent of it, and a struct a body writes is a type
// from there on
#[test]
fn a_struct_is_no_parent_of_itself() {
    assert_eq!(
        declared_errors("struct S : S { float a; };", &[]),
        [Code::E0247]
    );
    assert_eq!(
        declared_errors(
            "void() g = { struct S { struct T { float a; }; } i; };",
            &[]
        ),
        []
    );
}

// spec FTEF-6.12: a body with no tag is a struct type of its own
#[test]
fn an_anonymous_struct_takes_no_number() {
    assert_eq!(
        declared_errors("struct { float a; } x = 1;", &[]),
        [Code::E0213]
    );
    assert_eq!(
        declared_errors("union { float a; } x = 1;", &[]),
        [Code::E0213]
    );
    assert_eq!(declared_errors("struct { float a; } x = { 1 };", &[]), []);
}

// spec FTEF-6.37: a struct a body writes lasts to the body's end; a struct of its name after it
// is another
#[test]
fn a_bodys_struct_ends_with_the_body() {
    assert_eq!(
        declared_errors(
            "void() g = { struct S { float a; } s; }; struct S { float b; }; S x; float y; \
             void() h = { y = x.b; };",
            &[]
        ),
        []
    );
    // The struct is gone at the first byte after the body's `}` (the pinned FTEQCC's errors).
    assert_eq!(
        declared_errors(
            "void k() { struct S { float a; } x; x.a = 1; }S z;\nvoid() g = { z.a = 1; };",
            &[]
        ),
        [Code::E0203, Code::E0301, Code::E0204]
    );
}

// spec FTEF-6.37: a struct an inner block writes ends with that block, in the same body, and
// another block may write a struct of its name with other members
#[test]
fn a_blocks_struct_ends_with_the_block() {
    assert_eq!(
        declared_errors(
            "float r; void() g = { if (1) { struct S { float a; }; S s; s.a = 1; r = s.a; } \
             S t; };",
            &[]
        ),
        [Code::E0301, Code::E0204]
    );
    assert_eq!(
        declared_errors(
            "float r; void() g = { if (1) { struct S { float a; }; S s; r = s.a; } \
             if (r) { struct S { string q; float b; }; S u; r = u.b; } };",
            &[]
        ),
        []
    );
}

// spec FTEF-6.9: a negative width is a width the model does not follow, and no error
#[test]
fn a_negative_width_is_accepted() {
    assert_eq!(declared_errors("struct S { int a : -1; };", &[]), []);
}

// spec FTEF-6.42: an anonymous member's members are searched, in any case under `-Fcaseinsens`
#[test]
fn an_anonymous_members_members_are_matched() {
    let program = "struct S { union { float a; vector v; }; float A; }; S x; \
                   void() g = { x.a = 1; };";
    assert_eq!(declared_errors(program, &["-Fcaseinsens"]), [Code::E0252]);
    assert_eq!(declared_errors(program, &[]), []);
}

// spec FTEF-6.37: a struct's redeclaration with another parent is reported at its tag
#[test]
fn a_structs_redeclaration_stands_at_its_tag() {
    let source = "struct P { float a; }; struct Q { float b; }; struct S : P { float c; }; \
                  struct\nS : Q { float d; };\n";
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let found: Vec<(Code, usize)> = db
        .analyze_module(&ModuleInput {
            compiled: vec![FileId::new(0)],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| {
            let line = source
                .get(..d.diagnostic.span.start)
                .map_or(0, |before| before.matches('\n').count() + 1);
            (d.diagnostic.code, line)
        })
        .collect();
    assert_eq!(found, [(Code::E0249, 2)]);
}

// spec FTEF-6.29: a member with no name declares nothing; a virtual member must be a function
// spec QCD-4.70: E0369 "[non]virtual members must be functions"
#[test]
fn struct_members_that_declare_nothing() {
    let messages = |source: &str| -> Vec<(Code, String)> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        db.set_file(
            FileId::new(0),
            PathBuf::from("t.qc"),
            source.as_bytes().to_vec(),
        );
        db.analyze_module(&ModuleInput {
            compiled: vec![FileId::new(0)],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
    };
    assert_eq!(
        messages("struct S { vector; float a; };\n"),
        [(
            Code::W0204,
            "declaration does not declare anything (vector)".to_owned()
        )]
    );
    assert!(messages("struct S { struct { float a; }; };\n").is_empty());
    assert_eq!(
        messages("struct S { virtual float x; };\n"),
        [(
            Code::E0369,
            "[non]virtual members must be functions".to_owned()
        )]
    );
    // A typedef of a function type is a function.
    assert!(messages("typedef void() fn; struct S { virtual fn m = { return; }; };\n").is_empty());
    assert_eq!(
        messages("typedef void() fn; struct S { virtual fn m; };\n"),
        [(Code::E0211, "function S::m has no body".to_owned())]
    );
}
