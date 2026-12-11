// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-31 References: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-31.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Call1, Done, LoadF, StoreF};
use qc_progs::{Op, ProgsFile, Statement};

use crate::ir::Name;
use crate::program::OFS_RETURN;
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{
    CLASS_HEADER, DARKPLACES, HEXEN2_ARRAYS, INDEXED_HEADER, NARROW_STORES, address, addressed,
    darkplaces, field_offset, menu_progs, names_in, names_of, number, numbers, op_names, opcodes,
    ops, refused, statement_names,
};
use crate::tests::fixtures::lowering::{Outcome, fteqcc_outcome, fteqcc_report};
use crate::tests::fixtures::multi_arrays::multi_array_ops;
use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, immediate_int, st, words};

// FTEF-31.4, FTEF-31.3: `&e.f` is `ADDRESS` of the entity and the field, into which a store
// to a pointer folds, and `*p = v` is `STOREP_*` of the value through the pointer
#[test]
fn a_generated_body_takes_a_fields_address_and_stores_through_it() {
    let source = "entity world; .float sounds; float *cd; float k; \
        void() t = { cd = &world.sounds; *cd = k; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b, s.c))
        .collect();
    let named = |name| Some(Name::Def(def(name), 0));
    assert_eq!(
        statements[..2],
        [
            (Op::Address, named("world"), named("sounds"), named("cd")),
            (Op::StorepF, named("k"), named("cd"), None),
        ]
    );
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
    tests::errors_fteqcc(&format!("{DARKPLACES}void t(void) {{ {statement} }};\n"))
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

// spec FTEF-31.20: a value of another basic type stored to an element at an index that is no
// constant, or to a member of one, is converted as soon as it is read, a constant where it is
// made, then stored through `OP_GLOBALADDRESS` of the array as the pinned FTEQCC writes it
#[test]
fn converted_values_are_stored_at_an_index() {
    let p = fte_progs(
        "#pragma target fte\nint ia[8]; string sa[4]; int i; string s;\n\
         typedef struct { int count; float x; } item_t; item_t items[4];\n\
         void() a = { ia[i] = 0.0; };\nvoid() b = { sa[i] = 0i; };\n\
         void() c = { items[i].count = 0.0; };\nvoid() d = { ia[i] = s[1]; };\n",
    );
    let ops = |name: &str| -> Vec<u32> { body(&p, name).iter().map(|s| s.op).collect() };
    let numbers = |list: &[Op]| -> Vec<u32> {
        list.iter()
            .map(|op| u32::try_from(op.number()).unwrap())
            .collect()
    };
    assert_eq!(
        ops("a"),
        numbers(&[Op::Boundcheck, Op::Globaladdress, Op::StorepI, Op::Done])
    );
    assert_eq!(
        ops("b"),
        numbers(&[Op::Boundcheck, Op::Globaladdress, Op::StorepS, Op::Done])
    );
    assert_eq!(
        ops("c"),
        numbers(&[
            Op::Boundcheck,
            Op::MulI,
            Op::Globaladdress,
            Op::StorepI,
            Op::Done
        ])
    );
    assert_eq!(
        ops("d"),
        numbers(&[
            Op::Boundcheck,
            Op::LoadpC,
            Op::ConvFtoi,
            Op::Globaladdress,
            Op::StorepI,
            Op::Done
        ])
    );
}

// spec FTEF-31.24: on a target with `OP_BOUNDCHECK` an index that is no constant is made an
// integer and checked against the array's length.
// spec FTEF-31.7: the index is scaled by the element's words, a struct's as it is laid out.
// spec FTEF-31.19: an element is read by `OP_LOADA_*` of its type at the integer index.
// spec FTEF-31.20: an element is stored by `OP_STOREP_*` through `OP_GLOBALADDRESS` of the
// array at the index.
// spec FTEF-6.19: a struct's member is the definition's or the element's word plus its own, a
// union's every member at its start.
// spec FTE-13.12: without `OP_LOADA_*` a member of an element is read and stored by the
// array's accessor at the element's word plus the member's.
// spec FTEF-6.53: a struct of 8- and 16-bit members has bits of its own, read and stored by
// them.
// spec FTEF-27.24: `OP_MUL_I` by 4 then `OP_ADD_I` is `OP_ADD_PIW`, unless the word's size is
// undefined.
#[test]
fn struct_members_and_indexed_elements_lower() {
    let source = "typedef struct { string name; string bsp; float n; } sm_t;\n\
         typedef struct { float x; sm_t in; } out_t;\n\
         typedef struct { float a; float b; } two_t;\n\
         typedef struct { float a; float b; float c; float d; float e; } five_t;\n\
         typedef struct { float n; vector vec; } vm_t;\n\
         typedef union { float a; string s; } u_t;\n\
         typedef struct { float n; float ma[2]; } ma_t;\n\
         typedef struct { __int8 a; __int8 b; } n_t;\n\
         sm_t arr[8]; sm_t one; out_t o; float farr[4]; vector varr[4]; vector v; string s;\n\
         float g; int k; two_t tw; two_t tarr[4]; five_t f5; five_t farr5[3]; vm_t marr[4];\n\
         u_t un; u_t uarr[4]; ma_t mo; n_t ng; n_t narr[4];\n\
         float(string a, string b) eq; float(float x) r = #9;\n\
         void() t = { s = arr[g].bsp; arr[g].bsp = s; g = arr[g].n + 1; s = arr[g].name; \
         s = arr[2].bsp; arr[2].n = g; arr[g + 1].n = g * 2; one.bsp = s; g = one.n; \
         one.n = one.n + 1; g = eq(arr[g].name, s); g = eq(s, one.name); };\n\
         void() un_t = { g = un.a; un.s = s; g = uarr[g].a; uarr[g].s = s; };\n\
         void() u = { g = farr[g]; farr[g] = g + 1; v = varr[g]; varr[g] = v; \
         g = farr[g] = g; farr[3] = farr[g]; g = farr[g + 1] + 2; g = farr[k]; \
         farr[k] = g; s = arr[k].bsp; };\n\
         void() w = { g = o.in.n; };\n\
         void() x = { arr[g] = one; };\n\
         void() y = { tarr[g] = tw; };\n\
         void() f = { farr5[g] = f5; };\n\
         void() vm = { v = marr[g].vec; };\n\
         void() mh = { if (mo.ma) g = 1; };\n\
         void() nw = { narr[k] = ng; };\n\
         #pragma flag disable boundchecks\n\
         void() z = { farr[r(1)] = r(2); g = farr[r(g)]; };\n\
         #pragma flag enable boundchecks\n\
         #pragma flag enable undefwordsize\n\
         void() vw = { v = marr[g].vec; };\n";
    // On the standard target an assignment's value read is not covered yet; on FTE's a struct
    // of three words is stored as a vector is, and one at an index that is no constant word by
    // word through the element's address. A target whose stores through a pointer take no
    // offset stores an element by its address alone, a struct of narrow members too.
    for (pragma, gapped) in [
        ("#pragma target standard", &["mh", "nw", "u"][..]),
        ("#pragma target fte", &[][..]),
        ("#pragma target fte_5529", &[][..]),
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        let mut gaps: Vec<&str> = report.gaps.values().flatten().map(String::as_str).collect();
        gaps.sort_unstable();
        assert_eq!(gaps, gapped, "{pragma}: {report:?}");
    }
}

// spec FTEF-31.2: an element at a constant index is the word of the array or vector it names,
// a constant vector's its immediate's, a vector array's index scaled by 3 as a constant made
// where it is.
// spec FTEF-19.78: an element at an index that is no constant is read and stored by the
// array's `ArrayGet*` and `ArraySet*`, a vector array's index scaled to words and back.
#[test]
fn array_elements_lower() {
    let report = fteqcc_report(
        b"string tab[4] = {\"a\",\"b\",\"c\",\"d\"}; float nums[3]; vector vs[2]; float g;\n\
          string s; vector v; float(float x) r = #9; vector cv = [1, 2, 3];\n\
          void() t = { g = cv[1]; local float la[4]; g = nums[0]; v = vs[0]; g = vs[1][2]; la[2] = 5; \
          g = la[3]; v[1] = 3; g = nums[1 + 1]; s = tab[2]; v = vs[1]; g = v[1]; nums[1] = 3; \
          g = nums[1.5]; s = tab[g]; g = nums[g + 1]; nums[g] = 4; v = vs[g]; vs[g] = v; \
          nums[r(1)] = r(2); g = nums[r(g)]; g = r(nums[g]); la[g] = 1; g = la[g]; \
          nums[g] = nums[g]; };\n",
    );
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-31.4: `&e.f` is `OP_ADDRESS` of the entity's field, and `&a` of a definition or an
// array's element `OP_GLOBALADDRESS`, which a target without it refuses.
// spec FTEF-31.48: an element's address is the array's and its words from the start, a constant
// integer, the index scaled to words made where it folds.
// spec FTEF-30.11: `sizeof` is an unsigned constant, read as its immediate.
#[test]
fn addresses_and_sizes_lower() {
    let source = "typedef struct { float a, b; } st; float x; float a[4]; int n; float *p;\n\
         entity e; .float fl; __variant *q; int c; void*(int s) memalloc = #384;\n\
         vector va[3]; vector *vp; st sa[3]; st *sp; void(float *z) f = #1;\n\
         void() t1 = { n = sizeof(st); }; void() t2 = { q = &e.fl; };\n\
         void() t3 = { p = &x; }; void() t4 = { local float l; p = &l; };\n\
         void() t5 = { p = &a[2]; }; void() t6 = { vp = &va[1]; }; void() t7 = { sp = &sa[1]; };\n\
         void() t8 = { f(&x); }; void() t9 = { p = memalloc(sizeof(st) * c); };\n";
    for (pragma, lowered) in [("#pragma target fte", 9), ("#pragma target standard", 2)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
    // An address under `qccx` is a pointer's load, not covered; under `pointerrelocs` it is
    // the same `OP_GLOBALADDRESS`.
    let source = "float x; float *p; entity e; .float fl;\n\
         void() t1 = { if (&x) x = 1; }; void() t2 = { if (&e.fl) x = 1; };\n\
         void() t3 = { p = &x; };\n";
    for (flag, lowered) in [("qccx", 0), ("pointerrelocs", 3)] {
        let pragma = format!("#pragma target fte\n#pragma flag enable {flag}");
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-31.21: `p[i]`, `p->m` and `p[i].m` are read by `OP_LOADP_*` of the pointer and the
// integer index; FTEF-6.19: a member's offset is added to the index by `OP_ADD_I`, else
// `OP_ADD_F` of it made a float; FTEF-4.6: `*p` is `OP_LOADP_*` with no index.
#[test]
fn pointer_reads_lower() {
    let source = "typedef struct { string a; int b; vector v; } s_t; typedef struct { float f; \
         vector v; } w_t;\n\
         s_t *p; w_t *pw; float *pf; vector *pv; entity *pe; int **pp; int *pi; __int8 *pb;\n\
         int i; float f; string g; int k; vector vv; entity en;\n\
         void() t1 = { g = p[f].a; k = p[f].b; g = p[2].a; k = p[2].b; };\n\
         void() t2 = { f = pf[i]; f = pf[f]; f = *pf; f = pf[3]; f = pw[f].f; };\n\
         void() t3 = { en = *pe; k = *pi; f = pf[i] + pf[f]; pi = pp[1]; };\n\
         void() t4 = { g = p.a; k = p->b; g = (*p).a; k = ((p)).b; vv = pw.v; };\n\
         void() t5 = { g = p[i].a; k = p[i].b; vv = p[i].v; vv = pv[i]; };\n\
         void() t6 = { k = pb[1]; }; void() t7 = { k = *pb; };\n\
         typedef struct { float a, b; } two; two *p2; s_t **ppp; s_t *ps[2]; int *pps[2];\n\
         float*() pfg = #9;\n\
         void() t8 = { f = p2[i].b; f = p2[f].b; };\n\
         void() t9 = { g = ppp[i].a; g = (*ppp).a; k = ppp[1].b; g = ps[1].a; };\n\
         void() t10 = { pi = pps[1]; k = pps[1][i]; f = (pf)[1]; f = pfg()[1]; f = *pfg(); \
         k = pp[1][1]; k = **pp; };\n\
         void() t11 = { f = pfg()[i]; k = pp[i][i]; };\n\
         void() t12 = { k = ps[1][i].b; };\n\
         typedef struct { float arr[2]; float c; } a_t; a_t *pa;\n\
         void() t13 = { f = *pa.arr; }; void() t14 = { if (pa.arr) f = 1; };\n\
         typedef struct { float a; string m[4]; } m_t; m_t *pm;\n\
         void() t15 = { g = pm->m[2]; g = pm[1].m[f]; pm->m[i] = g; g = pm[f].m[2]; \
         g = pm[i].m[i]; };\n";
    // spec FTEF-27.5: the id target has no `OP_LOADP_*`, so only the body that reads through no
    // pointer is lowered there. A pointer read by statements before an index's is not covered
    // yet.
    for (pragma, lowered) in [("#pragma target fte", 14), ("#pragma target id", 1)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-31.20: an element at an index that is no constant is updated by its load and a
// store through the array's address; FTEF-31.45: on DarkPlaces' target through its global's
// number, taken again for the store
#[test]
fn element_updates_lower() {
    let source = "float arr[4]; int iarr[4]; vector varr[3]; float r; float i; int k;\n\
         float(float x) rf = #9;\n\
         void() t1 = { arr[i] += r; arr[k] *= 2; iarr[k] += 1; };\n\
         void() t2 = { r = arr[i]++; r = ++arr[k]; arr[i]--; };\n\
         void() t3 = { varr[k] += '1 2 3'; arr[k] += rf(r); iarr[k] = k; };\n";
    for pragma in ["fte_5768", "fte_5529", "fte", "dp"] {
        let report = fteqcc_report(format!("#pragma target {pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 3, "{pragma}: {report:?}");
    }
}

// spec FTEF-31.8: a constant index is `QCC_Eval_Int` of it: `-0.0` is element 0, an integer of
// another kind is its value, and an index past 65535 into a large array is its element.
#[test]
fn constant_indices_are_evaluated_as_integers() {
    let source = "#pragma target fte\nfloat a[4]; float big[70001]; float f; vector v;\n\
         void() t1 = { f = a[-0.0]; }; void() t2 = { f = big[70000]; };\n\
         void() t3 = { f = a[2u]; }; void() t4 = { f = v[1i]; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 4, "{report:?}");
}

// spec FTEF-31.35: on Hexen II a struct's element at an index that is no constant is fetched a
// word at a time, and a vector's divided by 3 first.
#[test]
fn hexen2_fetches_lower() {
    let report = fteqcc_report(
        b"#pragma target hexen2\ntypedef struct { float a; float b; } s_t;\n\
          s_t sa[4]; s_t g; vector va[4]; vector v; float k, x;\n\
          void() t = { g = sa[k]; v = va[k]; x = sa[k].b; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-31.7: a constant index into an array of more than one word is scaled at compile
// time, its immediates made where FTEQCC makes them.
#[test]
fn scaled_constant_indexes_lower() {
    let report = fteqcc_report(
        b"#pragma target fte\nvector va[4]; vector v; float x;\n\
          void() t = { v = va[2]; x = va[3].y; va[1] = v; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-31.47: on a target that reads elements by the array's functions, a vector element's
// component by index is refused where it is read or stored; spec FTEF-26.12: a function's
// definition read as another type by an opcode the target lacks is refused; spec FTEF-6.34: a
// struct an entity's field holds is refused as an argument; spec FTE-14.10: braces of a struct
// with a member no word places, or of designated and positional parts mixed, are refused
#[test]
fn the_lowering_refuses_what_it_does_not_follow_itself() {
    let cases = [
        "vector varr[3]; float i, r;\nvoid() t = { r = varr[i][1]; };\n",
        "vector varr[3]; float i, r;\nvoid() t = { varr[i][1] = r; };\n",
        "float x_f; void() fn = {};\nvoid() t = { x_f = (int)fn; };\n",
        "float x_f; void() fn = {};\nvoid() t = { x_f = (__uint)fn; };\n",
        "entity e; typedef struct { float a; float b; vector c; } st_t;\n.st_t sf;\n\
         void(st_t s) take = #51;\nvoid() t = { take(e.sf); };\n",
        "#pragma target fte\nstruct Bits { float a; int b:4; float c; };\n\
         void() t = { struct Bits p = { 1, 2 }; };\n",
    ];
    for source in cases {
        assert!(
            matches!(fteqcc_outcome(source, "t"), Outcome::Refused(_)),
            "{source}"
        );
    }
    // What the rules leave alone still lowers: a function's definition kept an integer, a
    // whole vector element, and braces of members every word places.
    for source in [
        "int x_i; void() fn = {};\nvoid() t = { x_i = (int)fn; };\n",
        "vector varr[3]; float i; vector w;\nvoid() t = { w = varr[i]; };\n",
        "struct P { float a; float c; };\nvoid() t = { struct P p = { 1, 2 }; };\n",
    ] {
        assert_eq!(fteqcc_outcome(source, "t"), Outcome::Lowered, "{source}");
    }
}

/// The numbers of FTE's opcodes `ops`.
fn fte_numbers(ops: &[qc_progs::Op]) -> Vec<u32> {
    ops.iter()
        .map(|op| u32::try_from(op.number()).unwrap())
        .collect()
}

// spec FTEF-31.32: on a target with the opcodes, a struct's member array, of one dimension or
// two, is the definition's own words from the member's, which its index counts from the
// definition's start: the address of the struct's first word and the index plus the member's
// word, each dimension's index checked by its own size
#[test]
fn a_member_array_is_indexed_from_its_struct() {
    use qc_progs::Op::{AddI, Boundcheck, ConvFtoi, Done, Globaladdress, LoadaF, MulI, StorepF};
    let p = fte_progs(
        "#pragma target fte\nstruct S { float x; float a[3]; float g[2][2]; };\nS s;\nfloat k;\n\
         void(float i) f = { s.a[i] = 3; };\n\
         void(float i, float j) h = { k = s.g[i][j]; };\n",
    );
    assert_eq!(
        multi_array_ops(&p, "f"),
        fte_numbers(&[ConvFtoi, Boundcheck, AddI, Globaladdress, StorepF, Done])
    );
    let f = body(&p, "f");
    assert_eq!(f[3].a, global(&p, "s"));
    assert_eq!(p.globals[usize::try_from(f[2].a).unwrap()].bits(), 1);
    assert_eq!(
        multi_array_ops(&p, "h"),
        fte_numbers(&[
            ConvFtoi, Boundcheck, MulI, AddI, ConvFtoi, Boundcheck, AddI, LoadaF, Done
        ])
    );
    let h = body(&p, "h");
    assert_eq!((h[1].b, h[5].b), (2, 2));
    assert_eq!(p.globals[usize::try_from(h[3].a).unwrap()].bits(), 4);
    assert_eq!(h[7].a, global(&p, "s"));
}

// spec FTEF-31.49: on id's target an element of an entity's array of fields at an index that is
// no constant is the field `ArrayGet*` gives, read, stored and updated there
#[test]
fn a_field_array_element_on_ids_target_is_the_getters_field() {
    let compiled = compile_fteqcc(
        ".float arr[4];\nentity e;\nfloat i;\nfloat x;\nfloat() r = #5;\n\
         void() read = { x = e.arr[i]; };\nvoid() write = { e.arr[i] = 3; };\n\
         void() update = { e.arr[i] += r(); };\n",
    )
    .unwrap();
    let progs = &compiled.progs;
    let ops = |name: &str| body(progs, name).iter().map(|s| s.op).collect::<Vec<_>>();
    let op = |o: Opcode| o as u32;
    let getter = global(progs, "ArrayGet*arr");
    let call = st(Call1, getter, 0, 0);
    assert_eq!(body(progs, "read")[1], call);
    assert_eq!(ops("read"), [op(StoreF), op(Call1), op(LoadF), op(Done)]);
    assert_eq!(
        ops("write"),
        [
            op(StoreF),
            op(Call1),
            op(Opcode::Address),
            op(Opcode::StorepF),
            op(Done)
        ]
    );
    let update = body(progs, "update");
    assert_eq!(
        update.iter().map(|s| s.op).collect::<Vec<_>>(),
        [
            op(StoreF),
            op(Call1),
            op(StoreF),
            op(Opcode::Call0),
            op(LoadF),
            op(Opcode::AddF),
            op(Opcode::Address),
            op(Opcode::StorepF),
            op(Done)
        ]
    );
    // The field `RETURN` held is copied before `r` is called, and read from the copy.
    let copy = update[2];
    assert_eq!(copy.a, i32::try_from(OFS_RETURN).unwrap());
    assert_eq!(update[4].b, copy.b);
    assert_eq!(update[6].b, copy.b);
}

// spec FTEF-31.50: a definition's name in parentheses, indexed, is the definition indexed: an
// array of floats or of vectors, read, stored and updated at a constant or a variable index.
#[test]
fn a_parenthesised_definition_is_indexed_as_its_name() {
    for (element, value) in [("float", "1"), ("vector", "'1 2 3'")] {
        let statements = |base: &str| {
            format!(
                "{element} g; float i; {element} a[3];\nvoid() f = {{ {base}[0] = {value}; \
                 g = {base}[1]; {base}[i] = {value}; g = {base}[i]; {base}[i] += {value}; \
                 {base}[1] -= {value}; }};\n"
            )
        };
        let (parenthesised, plain) = (fte_progs(&statements("(a)")), fte_progs(&statements("a")));
        let parens = body(&parenthesised, "f");
        assert!(parens.len() > 6, "{parens:?}");
        assert_eq!(parens, body(&plain, "f"), "{element}");
    }
}

// spec FTEF-31.51: an element of an entity's array of fields of a class, at an index that is
// no constant, is read and stored as an array of `.entity`'s
#[test]
fn an_array_of_fields_of_a_class_is_one_of_entities() {
    let compiled = |held: &str| {
        let source = format!(
            "class W {{ }};\n.{held} lw[4]; entity e; float s;\n\
             void() f = {{ e.lw[s] = e; if (e.lw[s] && e.lw[s] != e) s = 1; }};\n"
        );
        body(&fte_progs(&source), "f")
    };
    let class = compiled("W");
    assert!(class.len() > 8, "{class:?}");
    assert_eq!(class, compiled("entity"));
}

// spec FTEF-31.52: on Hexen II's target an array is laid out after a word holding the index of
// its last word, of its last element for a vector array, a field's and a local's too
#[test]
fn a_hexen2_array_follows_its_last_index() {
    let p = fte_progs(
        "#pragma target h2\nentity self;\n.float fa[4];\n.vector va[2];\nvector vv[3];\n\
         float k;\nvoid() main = { local float x; local float la[5]; local vector v; \
         v = vv[k]; x = la[k]; };\n",
    );
    let before = |name| words(&p, global(&p, name) - 1, 1)[0];
    assert_eq!(
        [before("fa"), before("va"), before("vv"), before("la")],
        [3, 5, 2, 4]
    );
}

// spec FTEF-31.52: on FTE's target, which has OP_FETCH_GBL_*, an array follows its length
// prefix; on id's, which has not, the global before it is the size's immediate (FTE-13.16)
#[test]
fn an_array_has_a_length_prefix_only_with_fetches() {
    let before = |target: &str| {
        let p = fte_progs(&format!(
            "#pragma target {target}\nfloat arr[4] = {{1, 2, 3, 4}};\n"
        ));
        words(&p, global(&p, "arr") - 1, 1)[0]
    };
    assert_eq!(before("fte"), 3);
    assert_eq!(before("id"), 4.0_f32.to_bits());
}

// spec FTEF-31.19: an index of an enum's type is read as the type the enum stands for, a float
// made an integer, and the element loaded at it
#[test]
fn an_enum_index_is_its_base_type_s() {
    let p = fte_progs(
        "#pragma target fte\nentity self;\n\
         typedef enum { MODE_A, MODE_B, MODE_C } mode_t;\n\
         string g_modes[] = { \"a\", \"b\", \"c\" };\n\
         class S { void S(void); mode_t m_mode; };\nvoid S::S(void) {}\n\
         string() l = { S s = (S)self; return (g_modes[s.m_mode]); };\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&p, "l").iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::StoreEnt,
            Op::LoadF,
            Op::ConvFtoi,
            Op::Boundcheck,
            Op::LoadaS,
            Op::Return,
            Op::Done
        ]
        .map(number)
    );
}

// spec FTEF-24.5: a function member of a struct a pointer points at is loaded through the
// pointer, `OP_LOADP_FNC`, and called
#[test]
fn a_function_member_through_a_pointer_is_loaded_and_called() {
    let p = fte_progs(
        "#pragma target fte\nentity self;\n\
         struct { float x; void(void) m_call; } g_seats[4], *pSeat;\n\
         void() e = { pSeat->m_call(); };\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&p, "e").iter().map(|s| s.op).collect();
    assert_eq!(ops, [Op::LoadpFnc, Op::Call0, Op::Done].map(number));
}
