// SPDX-License-Identifier: GPL-3.0-or-later

//! The code FTEQCC's flags change (FTEF-21.29 onward): each program was compiled with the
//! pinned FTEQCC (`fteqcc -Tid`), and its progs read as these tests read ours.

use super::{body, fte_progs, global, st, words};
use qc_progs::opcode::Opcode;

// spec FTEF-21.29: under `nullemptystr` an empty string immediate is string offset 0, and an
// immediate of the text made before the flag keeps its offset
#[test]
fn nullemptystr_makes_empty_strings_null() {
    let out = fte_progs(
        "#pragma flag enable nullemptystr\nstring s;\nstring b = \"\";\n\
         void() main = { s = \"\"; s = b; };\n",
    );
    assert_eq!(words(&out, global(&out, "b"), 1), [0]);
    let main = body(&out, "main");
    assert_eq!(words(&out, main[0].a, 1), [0]);
    let before = fte_progs(
        "string s;\nvoid() main = { s = \"\"; };\n#pragma flag enable nullemptystr\n\
         void() m2 = { s = \"\"; };\n",
    );
    let first = body(&before, "main")[0];
    assert_ne!(words(&before, first.a, 1), [0]);
    assert_eq!(body(&before, "m2")[0], first);
}

// spec FTEF-21.30: under `brokenarray` an array named with no index is its first element, and
// an index still selects its element
#[test]
fn brokenarray_names_the_first_element() {
    let out = fte_progs(
        "#pragma flag enable brokenarray\nfloat a[3];\nfloat x;\n\
         void() main = { x = a; a = 5; x = a[1]; };\n",
    );
    let a = global(&out, "a[0]");
    let x = global(&out, "x");
    let main = body(&out, "main");
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(main[0], st(Opcode::StoreF, a, x, 0));
    assert_eq!(
        (main[1].b, words(&out, main[1].a, 1)),
        (a, vec![5.0f32.to_bits()])
    );
    assert_eq!(main[2], st(Opcode::StoreF, global(&out, "a[1]"), x, 0));
    let refused = super::errors_fteqcc("float a[3];\nfloat x;\nvoid() main = { x = a; };\n");
    assert!(
        refused.iter().any(|m| m.contains("brokenarray")),
        "{refused:?}"
    );
}

// spec FTEF-21.31: a spawn function calls the class's own constructor first, then its
// parents'; under `rootconstructor` at the end of the last file the root's comes first
#[test]
fn rootconstructor_calls_the_root_first() {
    let classes = ".string classname;\nentity self;\nclass A { void() A = { }; };\n\
                   class B : A { void() B = { }; };\n";
    let calls = |out: &qc_progs::ProgsFile| {
        body(out, "spawnfunc_B")
            .iter()
            .filter(|s| s.op == u32::from(Opcode::Call0.number()))
            .map(|s| s.a)
            .collect::<Vec<_>>()
    };
    let plain = fte_progs(classes);
    let (a, b) = (global(&plain, "A::A"), global(&plain, "B::B"));
    assert_eq!(calls(&plain), [b, a]);
    let root = fte_progs(&format!("{classes}#pragma flag enable rootconstructor\n"));
    assert_eq!(calls(&root), [a, b]);
}

/// The opcodes of `main`'s statements in `source` under `lo`, without its `DONE`.
fn logic_ops(source: &str) -> Vec<u32> {
    let out = fte_progs(&format!(
        "#pragma flag enable lo\nfloat() f = #1;\nentity self;\n.float y;\nfloat x;\n\
         vector v;\nstring s;\nvoid() main = {{ {source} }};\n"
    ));
    let main = body(&out, "main");
    main.iter()
        .take(main.len().saturating_sub(1))
        .map(|s| s.op)
        .collect()
}

// spec FTEF-21.32: under `lo` the left operand of `&&` is tested by `IFNOT` and of `||` by
// `IF` before the right one is read, the jump landing on the operator; a jump to the next
// statement, or past one statement with no side effect, is dropped; a constant true left
// operand is not tested; a vector is its dot product with itself; an operator that folds drops
// every statement from the jump on
#[test]
fn logicops_test_the_left_operand_first() {
    let op = |op: Opcode| u32::from(op.number());
    let out = fte_progs(
        "#pragma flag enable lo\nfloat() f = #1;\nfloat x;\nvoid() main = { x = (x || f()); };\n",
    );
    let main = body(&out, "main");
    let x = global(&out, "x");
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(main[0], st(Opcode::If, x, 2, 0));
    assert_eq!(main[1].op, op(Opcode::Call0));
    assert_eq!(main[2], st(Opcode::Or, x, 1, x));
    assert_eq!(
        logic_ops("x = (!x && f());"),
        [
            op(Opcode::NotF),
            op(Opcode::IfNot),
            op(Opcode::Call0),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (f() && y);"),
        [op(Opcode::Call0), op(Opcode::StoreF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && self.y);"),
        [op(Opcode::LoadF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (v && f());"),
        [
            op(Opcode::MulV),
            op(Opcode::IfNot),
            op(Opcode::Call0),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (1 && f());"),
        [op(Opcode::Call0), op(Opcode::And)]
    );
    assert_eq!(logic_ops("x = (0 && f());"), [op(Opcode::StoreF)]);
    assert_eq!(
        logic_ops("x = (s && f());"),
        [op(Opcode::IfNot), op(Opcode::Call0), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && v);"),
        [op(Opcode::MulV), op(Opcode::And)]
    );
    // One statement that writes a global, by operand b or c, is a side effect and keeps its jump.
    assert_eq!(
        logic_ops("x = (x && (self.y = x));"),
        [
            op(Opcode::IfNot),
            op(Opcode::Address),
            op(Opcode::StorepF),
            op(Opcode::And)
        ]
    );
    assert_eq!(
        logic_ops("x = (x && (s = \"a\"));"),
        [op(Opcode::IfNot), op(Opcode::StoreS), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && (x = x * 2));"),
        [op(Opcode::IfNot), op(Opcode::MulF), op(Opcode::And)]
    );
    assert_eq!(
        logic_ops("x = (x && (x * 2));"),
        [op(Opcode::MulF), op(Opcode::And)]
    );
}

// spec FTEF-21.32: on the FTE target one statement that writes a global by operand b or c is a
// side effect and keeps its jump, and a field store, which reads c, is none
#[test]
fn logicops_side_effects_on_the_fte_target() {
    use qc_progs::Op::{
        AndF, AndFi, BitorF, BitsetstorepF, ConvItof, IfnotF, MulstorepF, StoreI, StorefF, StorepF,
    };
    let ops = |source: &str| -> Vec<u32> {
        let out = fte_progs(&format!(
            "#pragma target fte\n#pragma flag enable lo\nentity self;\n.float y;\nfloat x;\n\
             int i;\nfloat *p;\nvoid() main = {{ {source} }};\n"
        ));
        let main = body(&out, "main");
        main.iter()
            .take(main.len().saturating_sub(1))
            .map(|s| s.op)
            .collect()
    };
    let numbers = |ops: &[qc_progs::Op]| -> Vec<u32> {
        ops.iter()
            .map(|op| u32::try_from(op.number()).unwrap())
            .collect()
    };
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(
        ops("x = (x && (i = 2));"),
        numbers(&[IfnotF, StoreI, AndFi, ConvItof])
    );
    assert_eq!(
        ops("x = (x && (x |= 4));"),
        numbers(&[IfnotF, BitorF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p = 2));"),
        numbers(&[IfnotF, StorepF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p |= 4));"),
        numbers(&[IfnotF, BitsetstorepF, AndF])
    );
    assert_eq!(
        ops("x = (x && (*p *= 2));"),
        numbers(&[IfnotF, MulstorepF, AndF])
    );
    assert_eq!(ops("x = (x && (self.y = 2));"), numbers(&[StorefF, AndF]));
}

// spec FTEF-21.33: under `reciprocal-math` a division by a constant float is a multiplication by
// its reciprocal, computed as a double, and a constant of exponent 0 is still divided by
#[test]
fn reciprocal_math_multiplies_by_the_reciprocal() {
    let out = fte_progs(
        "#pragma flag enable reciprocal-math\nfloat x;\nvector v;\n\
         void() main = { x = x / 4; x = x / 3; v = v / 2; x = x / 0; };\n",
    );
    let main = body(&out, "main");
    let (x, v) = (global(&out, "x"), global(&out, "v"));
    // Read from the pinned FTEQCC's progs of the same source, but the last.
    assert_eq!(
        (main[0].op, main[0].a, main[0].c),
        (u32::from(Opcode::MulF.number()), x, x)
    );
    assert_eq!(words(&out, main[0].b, 1), [1_048_576_000]);
    assert_eq!(words(&out, main[1].b, 1), [1_051_372_203]);
    assert_eq!(
        (main[2].op, main[2].a, main[2].c),
        (u32::from(Opcode::MulVf.number()), v, v)
    );
    assert_eq!(words(&out, main[2].b, 1), [1_056_964_608]);
    assert_eq!(main[3].op, u32::from(Opcode::DivF.number()));
    let plain = fte_progs("float x;\nvoid() main = { x = x / 4; };\n");
    assert_eq!(body(&plain, "main")[0].op, u32::from(Opcode::DivF.number()));
}

// spec FTEF-21.33: on a target with `OP_DIV_VF` and `OP_DIV_IF`, `reciprocal-math` makes each
// a multiplication by the reciprocal
#[test]
fn reciprocal_math_multiplies_a_vector_and_an_int() {
    let out = fte_progs(
        "#pragma target fte\n#pragma flag enable reciprocal-math\nfloat x;\nvector v;\nint i;\n\
         void() main = { v = v / 2; x = i / 4.0; };\n",
    );
    let main = body(&out, "main");
    // Read from the pinned FTEQCC's progs of the same source: `MUL_VF` by 0.5, `MUL_IF` by 0.25.
    assert_eq!(main[0].op, u32::from(Opcode::MulVf.number()));
    assert_eq!(words(&out, main[0].b, 1), [1_056_964_608]);
    let mul_if = u32::try_from(qc_progs::Op::MulIf.number()).unwrap();
    assert_eq!(main[1].op, mul_if);
    assert_eq!(words(&out, main[1].b, 1), [1_048_576_000]);
}

// spec FTEF-21.34: under `allowuninit` where a body ends its parameters and locals share the
// words after the private blocks with every other such body's, the globals ending after the
// longest, and have no definitions; the address of a local keeps the block private
#[test]
fn allowuninit_overlaps_the_locals() {
    let source = "float x;\nvoid(float p) a = { local float l, m; l = p; m = l; x = m; };\n\
                  void() b = { local float q; q = x; x = q; };\n\
                  void() c = { local float r = 5; x = r; };\n";
    let parm_starts = |out: &qc_progs::ProgsFile| {
        out.functions
            .iter()
            .skip(1)
            .map(|f| f.parm_start)
            .collect::<Vec<_>>()
    };
    let private = fte_progs(source);
    let shared = fte_progs(&format!("#pragma flag enable allowuninit\n{source}"));
    // Read from the pinned FTEQCC's progs of the same sources: 30, 33 and 34, then 30 for all.
    let first = parm_starts(&private)[0];
    assert_eq!(parm_starts(&private), [first, first + 3, first + 4]);
    assert_eq!(parm_starts(&shared), [first, first, first]);
    assert_eq!(shared.globals.len(), private.globals.len() - 2);
    let names = |out: &qc_progs::ProgsFile| {
        out.global_defs
            .iter()
            .map(|d| super::string(out, d.s_name))
            .collect::<Vec<_>>()
    };
    assert!(names(&private).iter().any(|n| n == "q"));
    assert!(
        !names(&shared)
            .iter()
            .any(|n| ["p", "l", "m", "q", "r"].contains(&n.as_str()))
    );
    let addressed = fte_progs(
        "#pragma flag enable allowuninit\n#pragma target fte\nfloat x;\nfloat *ptr;\n\
         void() a = { local float l; ptr = &l; };\nvoid() b = { local float q; q = x; };\n",
    );
    let starts = parm_starts(&addressed);
    assert_eq!(starts[1], starts[0] + 1);
}

// spec FTEF-21.35: under `fastarrays` a setter of more than six slots first stores through a
// pointer where the engine sets `__ext__fasttrackarrays`, a global made before its parameters;
// with `boundchecks` off neither array function tests the index
#[test]
fn fastarrays_store_through_a_pointer() {
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let out = fte_progs(
        "#pragma flag enable fastarrays\nfloat a[8];\nfloat i;\nvoid() main = { a[i] = 5; };\n",
    );
    let set = body(&out, "ArraySet*a");
    let (fast, index, value) = (
        global(&out, "__ext__fasttrackarrays"),
        global(&out, "indexs___"),
        global(&out, "value___"),
    );
    // Read from the pinned FTEQCC's progs of the same sources.
    assert_eq!(fast, global(&out, "ArraySet*a") + 1);
    let prologue: Vec<_> = set.iter().take(6).map(|s| (s.op, s.a, s.b, s.c)).collect();
    assert_eq!(
        prologue,
        [
            (number(qc_progs::Op::IfnotI), fast, 6, 0),
            (number(qc_progs::Op::ConvFtoi), index, 0, index),
            (number(qc_progs::Op::Boundcheck), index, 8, 0),
            (
                number(qc_progs::Op::Globaladdress),
                global(&out, "a"),
                index,
                index
            ),
            (number(qc_progs::Op::StorepF), value, index, 0),
            (number(qc_progs::Op::Return), value, 0, 0),
        ]
    );
    assert_eq!(set[6].op, u32::from(Opcode::Lt.number()));
    assert_eq!(set[7].op, u32::from(Opcode::If.number()));
    let vectors = fte_progs(
        "#pragma flag enable fastarrays\n#pragma flag disable boundchecks\nvector a[7];\n\
         float i;\nvector w;\nvoid() main = { a[i] = '1 2 3'; w = a[i]; };\n",
    );
    let set = body(&vectors, "ArraySet*a");
    let ops: Vec<_> = set.iter().take(8).map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            number(qc_progs::Op::IfnotI),
            number(qc_progs::Op::ConvFtoi),
            number(qc_progs::Op::MulI),
            number(qc_progs::Op::Globaladdress),
            number(qc_progs::Op::StorepV),
            number(qc_progs::Op::Return),
            u32::from(Opcode::Lt.number()),
            u32::from(Opcode::IfNot.number()),
        ]
    );
    let get = body(&vectors, "ArrayGet*a");
    assert_eq!(get[0].op, u32::from(Opcode::Lt.number()));
    assert_eq!(get[1].op, u32::from(Opcode::IfNot.number()));
    let small = fte_progs(
        "#pragma flag enable fastarrays\nfloat a[6];\nfloat i;\nvoid() main = { a[i] = 5; };\n",
    );
    assert_eq!(
        body(&small, "ArraySet*a")[0].op,
        u32::from(Opcode::Lt.number())
    );
}
// spec FTEF-21.36: under a target with `pointerrelocs` an address at global scope, or of an
// array's element, is a global whose word is the byte address with the top bit set, relocated
// by the definition's offset; a definition's first word has one such immediate
#[test]
fn pointerrelocs_relocate_addresses() {
    let out = fte_progs(
        "#pragma target fte_6614\nfloat x; float y[3];\nfloat *p = &x; float *r = &y[2];\n\
         void() main = { local float *q; q = &y[1]; *q = 3; q = &x; q = &y[1]; q = &y[0]; \
         q = &y[0]; q = &y; };\n",
    );
    let address = |def: i32| (u32::try_from(def).unwrap() * 4) | (1 << 31);
    let store_p = u32::try_from(qc_progs::Op::StoreP.number()).unwrap();
    let (x, y) = (global(&out, "x"), global(&out, "y[0]"));
    assert_eq!(words(&out, global(&out, "p"), 1), [address(x)]);
    assert_eq!(words(&out, global(&out, "r"), 1), [address(y + 2)]);
    // Read from the pinned FTEQCC's progs of the same source: the address is an immediate,
    // stored with `STORE_P`, made again for each but an offset of 0, and `&x` and `&y` are
    // `GLOBALADDRESS`.
    let main = body(&out, "main");
    let q = global(&out, "q");
    let globaladdress = u32::try_from(qc_progs::Op::Globaladdress.number()).unwrap();
    let ops: Vec<_> = main.iter().map(|s| s.op).collect();
    assert_eq!(
        ops[..7],
        [
            store_p,
            u32::from(Opcode::StorepF.number()),
            globaladdress,
            store_p,
            store_p,
            store_p,
            globaladdress
        ]
    );
    assert_eq!(main[0].b, q);
    assert_eq!(words(&out, main[0].a, 1), [address(y + 1)]);
    assert_ne!(main[3].a, main[0].a);
    assert_eq!(words(&out, main[3].a, 1), [address(y + 1)]);
    assert_eq!(words(&out, main[4].a, 1), [address(y)]);
    assert_eq!(main[5].a, main[4].a);
}
// spec FTEF-21.37: a float past the parameters of a function type read with `qcfuncs` off and
// `assumedouble` on is converted to a double, and one of a type read without them is not
#[test]
fn vargtodouble_converts_variadic_floats() {
    let source = "#pragma target fte\n#pragma flag disable qcfuncs\n\
                  #pragma flag enable assumedouble\nvoid pf(string s, ...) = #1;\nfloat f;\n\
                  void main() { pf(\"x\", f); }\n";
    let conv = u32::try_from(qc_progs::Op::ConvFd.number()).unwrap();
    let call = u32::try_from(qc_progs::Op::Call2h.number()).unwrap();
    // Read from the pinned FTEQCC's progs of the same source.
    let out = fte_progs(source);
    let main = body(&out, "main");
    let f = global(&out, "f");
    let at = main.iter().position(|s| s.op == call).unwrap();
    let (converted, called) = (main[at - 1], main[at]);
    assert_eq!((converted.op, converted.a), (conv, f));
    assert_eq!(called.c, converted.c);
    let floats = fte_progs(&source.replace("#pragma flag enable assumedouble\n", ""));
    let main = body(&floats, "main");
    let called = main.iter().find(|s| s.op == call).unwrap();
    assert_eq!(called.c, global(&floats, "f"));
}

// spec FTEF-21.37: a field read past the parameters is loaded where it is read and converted to
// a double there, before a later argument's call
#[test]
fn vargtodouble_loads_a_field_where_it_is_read() {
    let source = "#pragma target fte\n#pragma flag disable qcfuncs\n\
                  #pragma flag enable assumedouble\nvoid pf(string s, ...) = #1;\nentity self;\n\
                  .float a, b;\nfloat() g = { return 1; };\n\
                  void main() { pf(\"x\", self.a, g(), self.b); }\n";
    let out = fte_progs(source);
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&out, "main")
        .iter()
        .map(|s| s.op)
        .filter(|&op| op != number(qc_progs::Op::StoreV))
        .collect();
    // Read from the pinned FTEQCC's progs of the same source.
    let (load, conv) = (number(qc_progs::Op::LoadF), number(qc_progs::Op::ConvFd));
    assert_eq!(
        ops,
        [
            load,
            conv,
            number(qc_progs::Op::Call0),
            conv,
            load,
            conv,
            number(qc_progs::Op::StoreI64),
            number(qc_progs::Op::StoreI64),
            number(qc_progs::Op::Call4h),
            number(qc_progs::Op::Done),
        ]
    );
}

// spec FTEF-21.38: under `assumeint` `&&` or `||` of two constants of a float and an integer
// folds to an integer, so a vector multiplied by it is `MUL_IV`; without it, to a float
#[test]
fn assumeint_folds_logic_to_integers() {
    let source = "#pragma target fte\n#pragma flag enable assumeint\nvector v;\n\
                  void() main = { v = (1.5 && 2) * v; v = (2 || 1.5) * v; };\n";
    let mul_iv = u32::try_from(qc_progs::Op::MulIv.number()).unwrap();
    // Read from the pinned FTEQCC's progs of the same source.
    let out = fte_progs(source);
    let main = body(&out, "main");
    assert_eq!((main[0].op, main[1].op), (mul_iv, mul_iv));
    assert_eq!(words(&out, main[0].a, 1), [1]);
    let floats =
        fte_progs("#pragma target fte\nvector v;\nvoid() main = { v = (1.5 && 2i) * v; };\n");
    assert_eq!(
        body(&floats, "main")[0].op,
        u32::from(Opcode::MulFv.number())
    );
}

// spec FTEF-24.18: under `qccx` an entity's `[f]` is its float field at the value `f`, and its
// `^[f]` its vector field, read and stored as any field; the field's value is read first
#[test]
fn qccx_indexes_entities_by_field() {
    let out = fte_progs(
        "#pragma flag enable qccx\nentity e; float f; float o; .entity owner; entity self;\n\
         vector v;\nvoid() main = { f = e[o]; e[o] = 3; v = e^[o]; e^[o] = v; \
         f = self.owner[o + 1]; };\n",
    );
    let main = body(&out, "main");
    let (e, f, o, v) = (
        global(&out, "e"),
        global(&out, "f"),
        global(&out, "o"),
        global(&out, "v"),
    );
    let op = |op: Opcode| u32::from(op.number());
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(
        (main[0].op, main[0].a, main[0].b, main[0].c),
        (op(Opcode::LoadF), e, o, f)
    );
    assert_eq!(
        (main[1].op, main[1].a, main[1].b),
        (op(Opcode::Address), e, o)
    );
    assert_eq!((main[2].op, main[2].b), (op(Opcode::StorepF), main[1].c));
    assert_eq!(
        (main[3].op, main[3].a, main[3].b, main[3].c),
        (op(Opcode::LoadV), e, o, v)
    );
    assert_eq!(
        (main[4].op, main[4].a, main[4].b),
        (op(Opcode::Address), e, o)
    );
    assert_eq!((main[5].op, main[5].a), (op(Opcode::StorepV), v));
    assert_eq!((main[6].op, main[6].a), (op(Opcode::AddF), o));
    assert_eq!(main[7].op, op(Opcode::LoadEnt));
    assert_eq!(
        (main[8].op, main[8].a, main[8].b),
        (op(Opcode::LoadF), main[7].c, main[6].c)
    );
}

// spec FTE-18.13: under `qccx` the call `^[f(), h(2)]` discards is freed, so the call after it
// copies no return
#[test]
fn qccx_frees_a_discarded_calls_return() {
    let out = fte_progs(
        "#pragma flag enable qccx\nentity e; float() f = { return 1; };\n\
         float(float a) h = { return a; };\nvoid() main = { local vector x; x = e^[f(), h(2)]; };\n",
    );
    use qc_progs::Op::{Call0, Call1, Done, LoadV, StoreF};
    let op = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&out, "main").iter().map(|s| s.op).collect();
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(ops, [op(Call0), op(StoreF), op(Call1), op(LoadV), op(Done)]);
}

// spec FTEF-21.39: under `omitinternals` a global has no record unless it is a function, a
// field, an initialised string, an `autocvar_` global or `__used`
#[test]
fn omitinternals_drops_internal_records() {
    let source = "entity self, world;\nfloat x; float autocvar_foo; string s = \"hi\"; string e;\n\
                  __used float kept; .float fl; vector v; float arr[2];\nconst float c = 3;\n\
                  void() main = { local float l; l = x + c + kept + arr[1] + autocvar_foo; \
                  s = e; v = v * 2; self = world; self.fl = 1; static .float sf; self.sf = 2; };\n";
    let names = |out: &qc_progs::ProgsFile| -> Vec<String> {
        out.global_defs
            .iter()
            .map(|d| super::string(out, d.s_name))
            .collect()
    };
    let omitted = names(&fte_progs(&format!(
        "#pragma flag enable omitinternals\n{source}"
    )));
    // Read from the pinned FTEQCC's progs of the same source; its own stripping of what no
    // statement reads (`QCC_DetermineNeededSymbols`) is not modelled.
    for kept in ["autocvar_foo", "s", "kept", "fl", "main"] {
        assert!(omitted.iter().any(|n| n == kept), "{kept} in {omitted:?}");
    }
    // A static `.float` in a body is a variable of a field, no constant: no field record.
    for dropped in [
        "self", "world", "x", "e", "v", "arr[0]", "arr[1]", "c", "l", "sf",
    ] {
        assert!(
            !omitted.iter().any(|n| n == dropped),
            "{dropped} in {omitted:?}"
        );
    }
    let out = fte_progs(source);
    let all = names(&out);
    for name in ["self", "x", "e", "v", "arr[1]", "c", "l", "sf"] {
        assert!(all.iter().any(|n| n == name), "{name} in {all:?}");
    }
    let fields: Vec<String> = out
        .field_defs
        .iter()
        .map(|d| super::string(&out, d.s_name))
        .collect();
    assert!(!fields.iter().any(|n| n == "sf"), "{fields:?}");
}

// spec FTEF-21.7: with `qcfuncs` off a body's parameters are the list before its name
#[test]
fn a_body_takes_the_list_before_its_name() {
    let out = fte_progs(
        "#pragma flag disable qcfuncs\nfloat(float x, float y) g = { return x - y; };\n\
         float() h = { return g(5, 2); };\n",
    );
    let g = &out.functions[1];
    assert_eq!((g.numparms, g.parm_size[..2].to_vec()), (2, vec![1, 1]));
    // Read from the pinned FTEQCC's progs of the same source: `SUB_F x y`, then `RETURN`.
    let main = body(&out, "g");
    let (x, y) = (global(&out, "x"), global(&out, "y"));
    assert_eq!(
        (main[0].op, main[0].a, main[0].b),
        (u32::from(Opcode::SubF.number()), x, y)
    );
    assert_eq!(main[1].op, u32::from(Opcode::Return.number()));
}
