// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! FTEQCC's constructs on the vanilla opcodes: `docs/spec/dialect-fteqcc-rerelease.md`. The
//! expected statements follow FTEQCC's lowering as each statement quotes it; a temporary is
//! read from the statement that made it.

use qc_progs::opcode::Opcode;
use qc_progs::{ProgsFile, Statement};

use crate::tests::{body, compile_fteqcc, fte_progs, global, string, words};

/// The opcodes of `statements`, in order.
pub(in crate::tests) fn opcodes(statements: &[Statement]) -> Vec<u32> {
    statements.iter().map(|s| s.op).collect()
}

pub(in crate::tests) fn ops(list: &[Opcode]) -> Vec<u32> {
    list.iter().map(|o| u32::from(o.number())).collect()
}

/// The words of the global `name`.
pub(in crate::tests) fn global_words(p: &ProgsFile, name: &str, n: usize) -> Vec<u32> {
    words(p, global(p, name), n)
}

/// The string table offset of `text`, as a word.
pub(in crate::tests) fn string_word(p: &ProgsFile, text: &str) -> u32 {
    let mut at = 0;
    while at < p.strings.len() {
        if string(p, i32::try_from(at).unwrap()) == text {
            return u32::try_from(at).unwrap();
        }
        at += 1;
    }
    panic!("no string {text}");
}

pub(in crate::tests) const STRUCT: &str = "typedef struct { string m; float f; } P;\n";

pub(in crate::tests) const ADDRESSED: &str = "#pragma target fte_5768\n\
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
pub(in crate::tests) fn addressed(statement: &str) -> (ProgsFile, Vec<Statement>) {
    let source = format!("{ADDRESSED}void t(void) {{ {statement} }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    (progs, statements)
}

/// The definition and the index of the one `OP_GLOBALADDRESS` of `statement` in `ADDRESSED`:
/// the definition's name, and the index's value, or `None` when the statement has none.
pub(in crate::tests) fn address(statement: &str) -> (&'static str, Option<u32>) {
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

pub(in crate::tests) fn numbers<const N: usize>(ops: [qc_progs::Op; N]) -> [u32; N] {
    ops.map(|op| u32::try_from(op.number()).unwrap())
}

/// DarkPlaces' target, with an array of each type and a value of each to store.
pub(in crate::tests) const DARKPLACES: &str = "#pragma target dp\n\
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
pub(in crate::tests) fn darkplaces(statement: &str) -> (ProgsFile, Vec<Statement>) {
    let source = format!("{DARKPLACES}void t(void) {{ {statement} }};\n");
    let progs = compile_fteqcc(&source).unwrap().progs;
    let statements = body(&progs, "t");
    (progs, statements)
}

/// The global an integer immediate at `ofs` numbers.
pub(in crate::tests) fn number(progs: &ProgsFile, ofs: i32) -> i32 {
    i32::try_from(words(progs, ofs, 1)[0]).unwrap()
}

/// Whether `ADDRESSED` with `statement` as the body of `t` is refused.
pub(in crate::tests) fn refused(statement: &str) -> bool {
    compile_fteqcc(&format!("{ADDRESSED}void t(void) {{ {statement} }};\n")).is_err()
}

/// The record type of the global `name`, its save bit left out.
pub(in crate::tests) fn record_type(progs: &ProgsFile, name: &str) -> u32 {
    let def = progs
        .global_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .unwrap();
    def.type_bits & 0x7fff
}

/// The opcodes of `f`'s statements but its last, the `DONE`.
pub(in crate::tests) fn ops_of(source: &str) -> Vec<u32> {
    let progs = compile_fteqcc(source).unwrap().progs;
    let mut ops: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    ops.pop();
    ops
}

/// The opcodes of `f`'s body in `source`, its `DONE` left out, each by its FTEQCC name.
pub(in crate::tests) fn names_of(source: &str) -> Vec<&'static str> {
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

/// The opcodes of the function `name` in `progs`, its `DONE` left out, by their FTEQCC names.
pub(in crate::tests) fn names_in(progs: &ProgsFile, name: &str) -> Vec<&'static str> {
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

pub(in crate::tests) const CLASS_HEADER: &str = "#pragma target fte\nentity self;\nvoid end_sys_globals;\n\
    .float modelindex;\nvoid end_sys_fields;\nfloat x;\n";

pub(in crate::tests) const MENU_SOURCE: &str = "\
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

pub(in crate::tests) fn menu_progs() -> ProgsFile {
    fte_progs(&format!("{CLASS_HEADER}{MENU_SOURCE}"))
}

/// The entity field the field definition `name` records.
pub(in crate::tests) fn field_offset(progs: &ProgsFile, name: &str) -> u32 {
    progs
        .field_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .unwrap_or_else(|| panic!("no field definition {name}"))
        .ofs
}

pub(in crate::tests) const INDEXED_HEADER: &str = "#pragma target fte\nentity self;\nvoid end_sys_globals;\n\
    .float modelindex; .entity owner;\nvoid end_sys_fields;\nfloat x; float n;\n\
    .float slots[4];\nfloat() pick = #1;\nfloat() other = #2;\n";

pub(in crate::tests) const HEXEN2_ARRAYS: &str = "entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
    void end_sys_fields;\nfloat x; float n; vector v; string s; entity e;\n\
    typedef struct { float a; float b; vector c; } st_t;\nst_t one;\n\
    float arr[4]; vector vs[3]; string ss[2]; entity es[2]; st_t sts[2];\n\
    void(string m) error = #10;\nvoid(st_t taken) take = #20;\n";

pub(in crate::tests) const STRUCT_FIELDS: &str = "entity self;\nvoid end_sys_globals;\n.float modelindex;\n\
    void end_sys_fields;\nfloat x; vector v; entity e;\n\
    typedef struct { float a; float b; } two_t;\ntwo_t pair; two_t pairs[3];\n\
    typedef struct { float a; float b; vector c; } st_t;\nst_t one;\n\
    .two_t pf; .st_t sf;\nvoid(__out two_t o) give = #40;\n";

pub(in crate::tests) const FIELD_FORMS: &str = "float sf_y;\ntypedef struct { float a; float b; float c; } s3_t;\n\
    s3_t three; .s3_t f3; st_t sts[2];\nvoid(st_t t) take = #51;\n\
    void(__out st_t o) give5 = #42;\nvoid(__out st_t o, float f) give5f = #43;\n";

/// Where each `STORE_F` of a float constant stores it, by the constant: the oracle's annotation
/// of the same programs names each target `NAME+N`.
pub(in crate::tests) fn float_stores(progs: &ProgsFile) -> Vec<(f32, i32)> {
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

/// The field records of `p`, each its name and field, in the order written.
pub(in crate::tests) fn field_records(p: &ProgsFile) -> Vec<(String, u32)> {
    p.field_defs
        .iter()
        .map(|d| (string(p, d.s_name), d.ofs))
        .collect()
}

/// The field records `expected` names, each its name and field.
pub(in crate::tests) fn named_fields(expected: &[(&str, u32)]) -> Vec<(String, u32)> {
    expected
        .iter()
        .map(|(name, field)| ((*name).to_owned(), *field))
        .collect()
}

/// The names of the opcodes of `t`'s body, `statement`, on `target` with `NARROW_STORES`'
/// definitions.
pub(in crate::tests) fn op_names(target: &str, statement: &str) -> Vec<&'static str> {
    let source =
        format!("#pragma target {target}\n{NARROW_STORES}void t(void) {{ {statement} }};\n");
    statement_names(&body(&compile_fteqcc(&source).unwrap().progs, "t"))
}

/// The names of the opcodes of `statements`.
pub(in crate::tests) fn statement_names(statements: &[Statement]) -> Vec<&'static str> {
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

pub(in crate::tests) const NARROW_STORES: &str = "typedef struct { __int8 c; __int8 d; float f; } nar_t;\n\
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
