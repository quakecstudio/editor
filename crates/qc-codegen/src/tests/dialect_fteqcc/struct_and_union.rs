// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-6 struct and union: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-6.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Done, StoreF};
use qc_progs::{Op, ProgsFile, Statement};

use crate::ir::{Immediate, ImmediateKind, Name};
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{
    FIELD_FORMS, INDEXED_HEADER, NARROW_STORES, STRUCT_FIELDS, addressed, field_records,
    float_stores, named_fields, names_in, names_of, numbers, op_names, opcodes, ops, ops_of,
    statement_names,
};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, compile_fteqcc, fte_progs, function, global, immediate, immediate_int, st, string, words,
};
use crate::{CompileError, Internal};

// FTEF-6, FTEF-19.78: a member of a struct array's element at an index no constant is read
// at the element's index plus the member's word, by `OP_ADD_F` of a float index
#[test]
fn a_generated_struct_element_member_adds_its_word_to_the_index() {
    let source = "struct { float a; float b; } arr[4]; float i, k; void() t = { k = arr[i].b; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let one = Some(Name::Immediate(Immediate {
        kind: ImmediateKind::Float,
        words: [1.0_f32.to_bits(), 0, 0],
    }));
    let add = generated.iter().position(|s| s.op == Op::AddF).unwrap();
    assert_eq!(generated[add].b, one);
    assert_eq!(generated[add.wrapping_add(1)].op, Op::Call1);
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

// spec FTEF-6.19: a member of an element at an index is added by `OP_ADD_F` of the index made a
// float on a target with no `OP_ADD_I`, whatever the index's type
#[test]
fn a_member_of_an_element_adds_by_the_target_s_opcode() {
    let errors = tests::errors_fteqcc(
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
        tests::errors_fteqcc(&source("__int8 a; __int8 b; __int8 c;")),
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

// spec FTEF-6.39: an element of a struct field's member array is a field, which takes no
// further index: "expected ;, found [" (the pinned FTEQCC's message for the same source)
#[test]
fn a_member_arrays_element_takes_no_second_index() {
    let errors = tests::errors_fteqcc(
        "#pragma target fte\nstruct S { float b; float a[3]; };\nentity e; .S sf; float f;\n\
         void() main = { f = e.sf.a[1][0]; };\n",
    );
    assert_eq!(errors, ["expected ;, found ["]);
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
        assert_eq!(tests::words(&p, main[0].b, 1), [words], "{e}");
    }
    let p = fte_progs(&source("sp[i].a"));
    assert_eq!(
        names_in(&p, "main"),
        ["MUL_F", "CONV_FI", "ADD_I", "ADD_PIW"]
    );
    let main = body(&p, "main");
    assert_eq!(tests::words(&p, main[2].b, 1), [1]);
    assert_eq!((main[3].b, main[3].c), (main[2].c, global(&p, "q")));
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
    assert_eq!(tests::words(&p, main[0].b, 1), [7]);
    let p = fte_progs(&source("sp[1].a[i]"));
    assert_eq!(
        names_in(&p, "main"),
        ["CONV_FI", "BOUNDCHECK", "ADD_I", "LOADP_F"]
    );
    let main = body(&p, "main");
    assert_eq!(tests::words(&p, main[2].a, 1), [5]);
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

// spec FTEF-30.16: `c ?: b` stores a struct condition by its size, `OP_STORE_V` for three words,
// after the struct's one `OP_STORE_F` copied it out of `RETURN` (FTE-18.5). The opcodes are the
// pinned FTEQCC's for this body, recorded on 2027-01-01
#[test]
fn a_struct_condition_is_kept_by_its_size() {
    let p = fte_progs(
        "#pragma target id\ntypedef struct { float a; float b; float c; } s_t;\n\
         s_t() f = #1; s_t() g = #2; void(s_t x) h = #3;\nvoid() t = { h(f() ?: g()); };\n",
    );
    assert_eq!(
        opcodes(&body(&p, "t")),
        ops(&[
            Opcode::Call0,
            Opcode::StoreF,
            Opcode::IfNot,
            Opcode::StoreV,
            Opcode::Goto,
            Opcode::Call0,
            Opcode::StoreV,
            Opcode::StoreV,
            Opcode::Call1,
            Done
        ])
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

// spec FTEF-6.18: an integer or a pointer is stored to a field through its address by
// `OP_STOREP_I` or `OP_STOREP_P` where the target has one, else `OP_STOREP_FLD`; FTEF-29.21: a
// value of another type is converted to the field's first.
#[test]
fn word_field_stores_lower() {
    let source = ".int fi; .__uint fu; .float hp; .float *fp; int k; float g, x; entity e;\n\
         float *pp;\n\
         void() t = { e.fi = k; e.fu = 3; e.fi = 3; e.fi = g; e.hp = k; e.fp = pp; \
         x = (e.fi = g); };\n";
    for pragma in [
        "#pragma target standard",
        "#pragma target fte",
        "#pragma target fte_5529",
        "#pragma target dp",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-6.18: `*p = v` is the pointer, then the value, then the `OP_STOREP_*` of the
// pointee's basic type through the pointer.
#[test]
fn stores_through_a_pointer_lower() {
    let source = "#pragma target fte\nfloat *p; float g; float*() pf = #1; float() gf = #2;\n\
         vector *vp; vector v; entity *ep; entity e; int *ip; int k; float **pp;\n\
         void() t1 = { *p = g; *vp = v; *ep = e; *p = 2; *ip = 2; };\n\
         void() t2 = { *p = gf(); *pf() = g; *p = k; };\n\
         void() t3 = { g = (*p = gf()); **pp = 1; *pp = p; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 3, "{report:?}");
}

// spec FTEF-6.47: the address of a narrow member is the definition's address plus the member's
// bytes.
#[test]
fn narrow_member_addresses_lower() {
    let report = fteqcc_report(
        b"#pragma target fte\ntypedef struct { float f; __int8 c; __int8 d; } n_t;\n\
          n_t ns; n_t nsarr[2]; __int8 *p;\n\
          void() t = { p = &ns.d; p = &nsarr[1].d; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}
