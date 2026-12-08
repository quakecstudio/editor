// SPDX-License-Identifier: GPL-3.0-or-later

//! The lowering of a body's typed tree (ADR-0032): every body's statements, effects, strings
//! and origins against those recorded for it under `src/tests/lowering/`, first recorded where
//! they equalled the statements the checker generated, and each refusal.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::PathBuf;

use qc_sema::{Db, FileId, ModuleIndex, ModuleInput, Type};

use crate::ir::Name;
use crate::lower::{self, Body};

/// The directory of each test's expected lowering, a file per call of [`expect_lowered`].
const EXPECTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/tests/lowering");

thread_local! {
    /// How many times the running test has called [`expect_lowered`].
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// Asserts each body of `bodies`, by its function's name, lowers as the running test's expected
/// file records it; with `QS_BLESS_LOWERING` set, records it there instead.
fn expect_lowered(bodies: &[(String, Result<Body, crate::Internal>)]) {
    let thread = std::thread::current();
    let test = thread.name().unwrap().rsplit("::").next().unwrap();
    let call = CALLS.with(|calls| calls.replace(calls.get() + 1));
    let path = PathBuf::from(EXPECTED).join(format!("{test}.{call}.txt"));
    let mut text = String::new();
    for (name, body) in bodies {
        let listed = format!("{body:?}")
            .replace("[BodyStatement {", "[\n    BodyStatement {")
            .replace("}, BodyStatement {", "},\n    BodyStatement {");
        writeln!(text, "{name}: {listed}").unwrap();
    }
    if std::env::var_os("QS_BLESS_LOWERING").is_some() {
        std::fs::create_dir_all(EXPECTED).unwrap();
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; record it with QS_BLESS_LOWERING=1",
            path.display()
        )
    });
    assert_eq!(text, expected, "{}", path.display());
}

/// The module index of `source`, one file under the vanilla dialect.
fn index(source: &str) -> ModuleIndex {
    let mut db = Db::new();
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let analysis = db.analyze_module(&input);
    analysis.index.clone()
}

/// Each body of `source` lowered from its tree.
fn lowered(source: &str) -> Vec<(String, Body)> {
    let index = index(source);
    let mut bodies = Vec::new();
    for (id, def) in index.definitions() {
        let Some(typed) = index.body(id) else {
            continue;
        };
        bodies.push((
            def.name.clone(),
            lower::vanilla(typed.tree(), lower::Recovery::Refuse).unwrap(),
        ));
    }
    bodies
}

/// Asserts every body of `source` lowers as recorded for the running test, and that there is at
/// least one.
fn assert_lowered_as_recorded(source: &str) {
    let bodies: Vec<_> = lowered(source)
        .into_iter()
        .map(|(name, body)| (name, Ok(body)))
        .collect();
    assert!(!bodies.is_empty());
    expect_lowered(&bodies);
}

const PROGRAM: &str = "\
void(string s) print = #1;
float(float x) half;
entity self; float time; vector origin_;
.float health; .vector velocity; .string netname; .entity enemy; .void() think;
.float frame_;
void() idle;
void() t = [3, idle] {
    local float a = 2, b;
    local vector v;
    local string s;
    a = 1.5 + time * 2 - 1 / 4;
    b = a < 2 && a > 1 || a <= 3 & a >= 4 | a == 5;
    v = '1 2 3' + '4 5 6' - origin_ * 2;
    a = v * v;
    v = 3 * v;
    a = v == origin_;
    b = v != origin_;
    s = \"text\";
    a = s == \"text\";
    a = !a; a = !v; a = !s; a = !self; a = !idle;
    a = self.health;
    v = self.velocity;
    s = self.netname;
    self.health = a;
    self.velocity = v;
    self.netname = s;
    self.enemy = self;
    (self.health) = 2;
    self.think = idle;
    print(s);
    a = half(half(a) + 1);
    if (a) print(\"yes\");
    if (!a) { print(\"no\"); } else { print(\"other\"); a = 0; }
    while (a < 10) a = a + 1;
    do { a = a - 1; } while (a);
    {
        local float c;
        c = (a + b) * (a - b);
    }
    if (a) return;
};
float(float x) half = { return x / 2; };
void() idle = {};
";

// spec QC-14.3: `if`, `while`, `do` and `return` lower to `qcc`'s jumps and `RETURN`.
// spec QC-16.1: each operator is its opcode's one statement into a new temporary.
// spec QC-17.3: a field target's `LOAD_*` becomes `ADDRESS`, stored through.
// spec QC-18.3: each argument is stored to its parameter slot as it is read.
#[test]
fn every_vanilla_construct_lowers_as_recorded() {
    let compiled = super::compile_source(PROGRAM);
    assert!(compiled.is_ok(), "{:?}", compiled.err());
    assert_lowered_as_recorded(PROGRAM);
}

// spec QC-13.6: the state header is the body's first statement.
#[test]
fn a_state_header_lowers_to_the_first_statement() {
    let bodies = lowered(PROGRAM);
    let (_, body) = bodies.iter().find(|(name, _)| name == "t").unwrap();
    assert_eq!(body.statements()[0].op, qc_progs::Op::State);
}

// spec FTE-2.1: `for` is FTEQCC's, which `qcc` reports and has no statements of.
#[test]
fn a_construct_qcc_has_no_statements_of_is_unwritable() {
    let index = index("float g;\nvoid() t = { for (g = 0; g < 2; g = g + 1) g = 1; };\n");
    let typed = index
        .definitions()
        .find_map(|(id, _)| index.body(id))
        .unwrap();
    assert_eq!(
        lower::vanilla(typed.tree(), lower::Recovery::Refuse),
        Err(crate::Internal::Unwritable)
    );
}

// spec FTEF-34.1: under FTEQCC an empty body and a bare `return` from a function of no value
// lower to their statements; a body with a construct not covered yet is refused.
// spec FTEF-32.27: each argument is stored to its slot by its size, then the call.
// spec FTEF-34.2: `if` is the jump the check chose, and a `GOTO` past `else`.
// spec FTEF-26.2: an operand a constant leaves unchanged is the operator's value.
// spec FTEF-29.13: a store folds into the statement that made its value; a field's is through
// its address.
// spec FTEF-34.16: an `IFNOT` of a `NOT`'s temporary drops the `NOT` and is an `IF` of its
// operand.
// spec FTE-18.13: a call's value still live is copied out of `RETURN` before a later call.
// spec FTEF-21.28: a null is returned as the float 0.
// spec FTEF-27.26: `random()` with no target opcode is a call of the function.
// spec FTEF-34.3: `while`, `do` and `for` loop by their jumps; `break` and `continue` are
// `GOTO`s; `for`'s step is read before its body and its statements moved after it.
// spec FTE-6.4: a compound store to a field reads its right side, then the field.
// spec FTEF-30.4: `-e` is `0 - e` of its type, the zero made where it is.
// spec FTE-18.10: a bare `return` from a function of a value returns its `ret*` local.
// spec FTEF-24.2: a field of a field's entity, and a function read from a field, are loaded.
// spec FTEF-27.6: `&&` and `||` of other types than floats are `OP_AND_F` and `OP_OR_F` on a
// target that has no other.
// spec FTEF-27.21: a local initialised to a null is stored from the integer 0.
// spec FTEF-32.31: optional parameters left out and variadic arguments are passed as given.
// spec FTE-18.7: a parameter after the arguments is given its default: the definition's when
// called by name, else its type's.
// spec FTEF-30.3: `?:` stores each arm to one temporary, the first by its size.
// spec FTEF-26.4: an update by a constant that leaves its target unchanged stores it back.
// spec FTEF-27.9: a bit clear on a target with no store of its own is `a - (a & b)`.
#[test]
fn fteqcc_bodies_lower() {
    let report = fteqcc_report(
        b"float g; entity e; .float fl;\nvoid(float a, vector b) f = #1;\nvoid() empty = {};\n\
          void() rest = { if (g < 2) e.fl = g * 1; else g = e.fl + g; f(g - 1, '0 0 0'); g++; g--; g += 2; e.fl |= g; g &~= 4; e.fl &~= g; };\n\
          float(float x) r = #2;\nfloat() random = #7;\n\
          float() values = { local float a = r(1) + r(2); if (!r(a)) return 0; f(e.fl, '1 1 1'); \
          if (r(1)) a = random(); g = a = r(2); a = (a < 1) + g; \
          while (a < 3) { if (g) break; if (!e) continue; a = a + 1; } \
          do a = a - 1; while (!r(a)); return a + 1; };\n\
          void() bare = { return; };\nvoid(float a, float b = 3, vector c = '1 2 3') fd = #4;\n\
          .void(float a, float b = 2) td; void() calls = { f(g, '1 2 3'); f(1, '0 0 0'); fd(g); \
          fd(g, 1); e.td(1); };\n\
          void() other = { local _Bool b = g; };\n\
          void() arms = { g = g ? 1 : 2; g = g ? r(1) : r(2); g = r(g ? e.fl : g * 2); \
          f((e.fl), '0 0 0'); e.fl |= 0; g += 0; };\n\
          .entity own; .void() th; .void(float a) th2; void() n = {}; entity() spawn = #14;\n\
          vector v; float(float x) more = { g = 2 * 3 + g; g = -g; v = -v; e.th(); \
          e.own.th2(g); e.own.fl = g; e.own.fl = r(1); spawn().fl = r(3); f(g); e.th = n; \
          e.th2 = n; g == 1; if (e.th == n) return; while (1) { if (g) break; } \
          do { if (g) break; } while (1); while (0) g = 1; do g = 2; while (0); return -1; };\n\
          void(string s, optional float a, ...) va = #3; float FALSE = 0;\n\
          void() logic = { local float b = FALSE; local vector z = '0 0 0'; \
          if (g && e.th) b = 1; if (e || g) b = 2; va(\"a\"); va(\"a\", 1, e, z); \
          va(\"b\", (e.fl)); for (g = 0; g < 3; g++) e.fl = g; \
          for (float i = r(1), j = 0; !r(i); i += r(2), j++) { if (i) continue; if (j) break; } \
          for (;;) { if (g) break; } };\n"
    );
    assert_eq!((report.lowered, report.incomplete), (10, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-34.2: a constant condition is no test: the branch it never takes is generated
// and dropped, what it made kept; `if !(c)` of a float or a string tests `!c`, a constant's
// folded; any other's is `if not`.
// spec FTE-3.6: a string constant holds, a float is compared as one.
// spec FTEF-30.21: a vector under `ifvector` is tested by its `NOT_V`.
#[test]
fn conditions_lower() {
    let report = fteqcc_report(
        b"float g; entity e; .float fl; .string s; vector v; float TRUE = 1, FALSE = 0;
          float(float x) r = #1; vector() vr = #2;
          void() k = { if (1) g = 1; if (0) g = 2; if (TRUE) g = 3; else g = 4;           if (FALSE) g = 5; else g = 6; if not (0) g = 7; if (\"\") g = 8;           if !(0) g = 9; else g = 10; if !(3) g = 11;           if (0) { while (g) { if (g) break; g = r(g); } } else g = r(1);           while (g) { if (0) break; if (0) continue; if (1) continue; g = '1 2 3' * v; }           if (0) for (g = 0; g < 3; g++) g = r(2); };
          void() b = { if !(e.fl) g = 1; if !(e.s) g = 2; else g = 3; if !(r(1)) g = 4;           if !(e) g = 5; if !(g == 1) g = 6; if not (g) g = 7; if !(\"a\") g = 8; };
          void() vec = { if (v) g = 1; if !(v) g = 2; if (vr()) g = 3; while (v) g = 4;           if (r(1)) g = r(2); };
",
    );
    assert_eq!((report.lowered, report.incomplete), (3, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-34.5: a switch jumps to its table after the body, `OP_SWITCH_*` where the target
// has it, else a `GOTO` and each case compared; a `GOTO` past the table unless the body ends
// by jumping away and nothing lands after it.
// spec FTEF-34.18: `OP_CASE` names its value and `OP_CASERANGE` its bounds.
// spec FTE-3.7: a case at the end of the body lands there.
// spec FTEF-16.16: a case at any depth is the innermost switch's.
// spec FTE-3.6: a case a dropped branch recorded is forgotten.
#[test]
fn switches_lower_on_every_target() {
    for pragma in ["", "#pragma target fte"] {
        let source = format!(
            "{pragma}\nfloat g; entity e, world; string s; float(float x) r = #1;\n\
             void() a = {{ switch (g) {{ case 1: g = 2; break; case 0: g = 3; \
             case 4 .. 6: default: g = 4; }} }};\n\
             void() b = {{ switch (r(1)) {{ case 1: g = 2; break; case 4 .. 6: return; }} }};\n\
             void() c = {{ switch (s) {{ case \"a\": g = 1; break; case \"\": g = 2; \
             default: return; }} s = \"b\"; }};\n\
             void() d = {{ while (g) {{ switch (g) {{ case 1: continue; case 2: break; }} \
             g = 3; }} }};\n\
             void() f = {{ switch (g) {{ case 1: if (0) {{ case 2: g = 1; }} g = 2; }} }};\n\
             void() h = {{ switch (g) {{ case 1: if (g) return; }} }};\n\
             void() i = {{ switch (g) {{ case 1: return; case 2: return; }} }};\n\
             void() j = {{ switch (e) {{ case world: g = 1; return; default: }} }};\n\
             void() k = {{ switch (g) {{ case 1: g = 1; }} switch (g) {{ }} }};\n\
             void() m = {{ switch (r) {{ case r: g = 1; }} }};\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 10, "{pragma}: {report:?}");
    }
}

// spec FTEF-30.7: a vector constructor fills what it leaves out with 0; three constants are a
// vector constant; two null components the third times its axis; else each component is
// stored to its word of a vector temporary.
// spec FTE-18.12: the first word's store folds into the statement that made its value when
// that is the last one, and an argument's store into the temporary taken last, which the
// vector's word stores do not change.
#[test]
fn vectors_lower() {
    let report = fteqcc_report(
        b"float g, h; entity e; .float fl; vector v; float(float x) r = #1; float K = 2;\n\
          void(vector a, vector b) f = #2;\n\
          void() t = { v = [g, 1, 2]; v = [0, 0, g]; v = [e.fl, g, 0]; v = [1, 2, 3]; v = [g]; \
          v = [r(1), r(2), 3]; v = v + [g, 0, 1]; v = [g * 2, r(1), K]; v = [K, 0]; \
          v = [0, r(1), 0]; v = [0, g, 0]; f(v + v, [h, 1]); f(v + v, [h * 2, 1]); \
          f([g * 2, 1], v); f([g, 1], v); f(v * 2, '1 1 1'); };\n\
          int i; void() u = { v = [i, g, 0]; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
    // An integer component is converted first, which is not covered.
    assert_eq!(
        report.gaps.values().map(Vec::len).sum::<usize>(),
        1,
        "{report:?}"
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

// spec FTEF-27.26: `randomv` on a target with no `OP_RANDV0` calls the function three times,
// each value written to a word of the return global, scaled by that word of the scale, `low`
// then added.
// spec FTEF-32.12: `autocvar(NAME, default)` is the `autocvar_NAME` global, given the default.
// spec FTEF-17.22: an intrinsic's global is made where its name is read, before its
// arguments.
#[test]
fn intrinsics_lower() {
    for pragma in ["", "#pragma target fte", "#pragma target hexen2"] {
        let source = format!(
            "{pragma}\nvector v, w; float g; string s; float(float x) r = #9; \
             vector() vf = #10;\n\
             void() t = {{ v = randomv(); v = randomv(v); v = randomv(v, '1 1 1'); \
             v = randomv(r(1) * v); v = randomv('0 0 0', '1 2 3'); v = randomv(vf()); \
             v = randomv(v, w) + randomv(); }};\n\
             void() u = {{ g = autocvar(foo, 3); g = autocvar(bar, 2, \"x\") + 1; \
             s = autocvar(s1, \"hello\"); v = autocvar(v1, [1, 2, 3]); \
             if (autocvar(k, 0)) g = 1; }};\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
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

/// The lowering report of `source`, one file under the FTEQCC dialect.
fn fteqcc_report(source: &[u8]) -> crate::LoweringReport {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(FileId::new(0), PathBuf::from("t.qc"), source.to_vec());
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let analysis = db.analyze_module(&input);
    let index = &analysis.index;
    let mut bodies = Vec::new();
    for (id, def) in index.definitions() {
        let (Some(typed), Type::Function(ty)) = (index.body(id), &def.ty) else {
            continue;
        };
        let function = lower::Function { ty, def: id, index };
        let lowered = Body::lowered(
            typed,
            qc_syntax::Dialect::Fteqcc,
            &function,
            lower::Recovery::Refuse,
        );
        bodies.push((def.name.clone(), lowered));
    }
    expect_lowered(&bodies);
    crate::lowering_report(index, qc_syntax::Dialect::Fteqcc)
}

/// Calls of every kind, `random` and `randomv` included, after `pragma`.
fn calls_under(pragma: &str) -> String {
    format!(
        "{pragma}\nfloat g; vector v; entity e; .float fl; .vector vl; .entity en;\n\
         float(...) random = #7; vector(...) randomv = #8; float(float x) r = #9;\n\
         void(float a, vector b, float c, float d = 4) f = #10;\n\
         void(vector a, float b = 2, float c = 3) h = #11;\n\
         void() t = {{ g = r(1); r(g); g = r(r(1)); f(r(1), '1 2 3', r(2)); f(g, v, 3); \
         f(e.fl, e.vl, e.fl); f(1, v, g, 5); h(v); h(e.vl); f(e.en.fl, v, 1); h(v, , 5); \
         g = random(); g = random(3); g = random(-30, -20); g = random(0, g); \
         g = random(r(1), r(2)); g = r(random()); g = random(r(2)) + random(); }};\n\
         void() u = {{ v = randomv(); v = randomv(v); v = randomv(v, '1 1 1'); }};\n"
    )
}

// spec FTEF-32.19: on a target with `OP_CALL1H` the first two arguments are the call's own
// operands, read where they are; a field's is its own load to a value.
// spec FTE-18.7: an argument left empty is its parameter's default.
// spec FTEF-27.26: `random` is the target's `OP_RAND*`, into `RETURN` on a Hexen II format,
// else a call of the function scaled by its arguments.
#[test]
fn calls_lower_on_every_target() {
    for (pragma, lowered) in [
        ("#pragma target hexen2", 2),
        ("#pragma target fte", 2),
        ("#pragma target standard", 2),
    ] {
        let report = fteqcc_report(calls_under(pragma).as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-18.43: a frame cycle is the target's `OP_CSTATE`, else the frame moved on within
// its range each way its frames may run, `cycle_wrapped` set when it wraps, then `OP_STATE`.
#[test]
fn frame_cycles_lower_on_every_target() {
    for (pragma, wrapped) in [
        ("", ""),
        ("", "float cycle_wrapped;"),
        ("#pragma target fte", ""),
    ] {
        let source = format!(
            "{pragma}\nentity self; .float frame; .void() think; .float nextthink; float time;\n\
             float g, h; {wrapped}\n\
             void a(void) [++ 1..4] {{ time = 1; }}\nvoid b(void) [-- 4..1] {{ }}\n\
             void c(void) [++ 4..1] {{ }}\nvoid d(void) [++ g..h] {{ }}\n\
             void e(void) [-- 2..2] {{ }}\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 5, "{pragma} {wrapped}: {report:?}");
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

// spec FTE-19.8: a float `%` the target lacks is `a - b * (a/b | a/b)`, each step folding, or
// a call of the program's `mod` of the two when it defines one.
// spec FTE-19.7: a `~` the target lacks is `-1 - a` of its type, the -1 made where it is.
// spec FTE-19.11: an operator's helper is called with its operands stored to the parameters,
// the first folded into the statement that made it, or as the call's operands where the
// target has `OP_CALL1H`.
#[test]
fn remainder_and_complement_lower() {
    let emulated = "float g, h; vector v; float() r; const float K = 2;\n\
         void() t = { g = g % h; g = ~h; g = 7 % 3; g = ~3; g = (g + 1) % (h * 2); v = ~v; \
         g = g % 2; g = 0 % h; g = r() % h; g = ~-K; g = ~K; g = ~(1 + 2); g = (1 + 2) % 2; \
         g = -K % 2; g = 7 % -K; };\n";
    let helper = "float g, h; float() r; float(float a, float b) mod = { return a - b; };\n\
         void() t = { g = g % h; g = (g + 1) % h; g = r() % h; g = h % r(); g = 7 % 2; \
         g = r() % r(); g = g % h + r(); };\n";
    for pragma in [
        "",
        "#pragma target standard",
        "#pragma target fte",
        "#pragma target fte_5529",
        "#pragma target hexen2",
    ] {
        for (source, bodies) in [(emulated, 1), (helper, 2)] {
            let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
            assert_eq!(report.lowered, bodies, "{pragma}: {report:?}");
        }
    }
}

// spec FTEF-27.8: an operand or a stored value of another basic type is converted by the
// conversion opcodes from its type, each folded, emitted or emulated in turn.
// spec FTEF-27.27: a conversion the target lacks is `a / 1i` or `a * 1i`.
// spec FTEF-27.2: an opcode the target lacks is emulated: an operand converted then another
// opcode, the operands swapped, or another opcode instead.
// spec FTEF-27.9: an `OP_STORE_I` the target lacks is written as `OP_STORE_F`.
#[test]
fn conversions_and_emulations_lower() {
    let source = "float g, h; int k, n; __uint u; vector v;\n\
         void() t = { g = k; k = g; k = 2; g = k = 3; local int j = 3; local int m = g; \
         local float f = k; n = k + 1; g = k * h; g = h / k; if (k < g) g = 1; \
         if (g >= k) g = 2; g = k / 2; v = v / g; u = k; k = u; g = u; };\n";
    // spec FTEF-27.5: the standard and Hexen II targets have no `OP_STORE_I`, so the body is
    // refused there.
    for (pragma, lowered) in [
        ("#pragma target standard", 0),
        ("#pragma target fte", 1),
        ("#pragma target fte_5529", 1),
        ("#pragma target hexen2", 0),
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
    // FTEF-27.24: an integer sum on a target that has one, `OP_ADD_PIW` after `OP_MUL_I` by
    // a word's size.
    let integers = "#pragma target fte\nint k, n; __uint u; float g;\n\
         void() t = { u = u + k; n = k + n; n = k * 4 + n; n = n + 1; };\n";
    let report = fteqcc_report(integers.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-32.27: each argument is stored to its slot by its parameter's size, the call's
// value in `RETURN` of its return type's words.
// spec FTEF-29.21: an argument of another basic type than its parameter's is converted first.
// spec FTE-18.13: a call's value an operation folding to a constant read is not copied before
// the next call.
#[test]
fn calls_of_any_one_slot_type_lower() {
    let source = "int k; float g; vector v; typedef float num;\n\
         float(int a, float b) fi = #1; int(float x) ri = #2; void(vector a, ...) va = #3;\n\
         num(num a) nn = #4;\n\
         void() t = { g = fi(k, k); g = fi(g, g); k = ri(k); g = ri(g); va(v, k, g); \
         fi(3, 4); g = nn(g); g = nn(k); g = nn(1 || nn(g)); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-24.2: a vector definition's component is the word its selector names, read and
// written in place.
#[test]
fn vector_components_lower() {
    let source = "vector v; float g;\n\
         void() t = { g = v.x; v.y = g; g = v_z; g = v.b + v.r; v.g = v.z * 2; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A constant vector's component is a constant, and an element's or a field's is read
    // through its base: none is a definition's word.
    for other in [
        "const vector c = '1 2 3'; float g; void() u = { g = c.y; };",
        "vector va[3]; float g; void() u = { g = va[1].y; va[2].z = g; };",
        "vector va[3]; float g, k; void() u = { g = va[k].z; va[k].x = g; };",
        "#pragma target fte\nvector va[3]; float g; int k; void() u = { g = va[k].z; };",
        "#pragma target fte_5529\nvector va[3]; float g; int k; void() u = { g = va[k].z; };",
        "#pragma target dp\nvector va[3]; float g; float k; void() u = { g = va[k].z; };",
        ".vector fv; entity e; float g; void() u = { g = e.fv.y; };",
    ] {
        fteqcc_report(other.as_bytes());
    }
}

// spec FTEF-24.8: an array's `length` is its size, a constant read from nothing.
#[test]
fn array_lengths_lower() {
    let source = "string sa[4]; float fa[3]; int k; float g;\n\
         void() t = { k = sa.length; g = fa.length + 1; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A struct's member named `length` is its word; an array named in parentheses is no
    // definition's name.
    let source = "struct { float w; float length; } s; string sa[4]; float g; int k;\n\
         void() t = { g = s.length; k = (sa).length; };\n\
         .float ff[3]; entity e; void() u = { k = e.ff.length; };\n\
         string() f = #1; void() v = { k = f().length; };\n";
    fteqcc_report(source.as_bytes());
    let report = fteqcc_report(
        b"struct { float w; float length; } s; float g; void() t = { g = s.length; };",
    );
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-18.2: a nested function's number is stored to its local each time the function
// runs, a `static` local's by no statement.
#[test]
fn nested_functions_lower() {
    let source = "float g;\n\
         void() t = { static void() inner = { g = 2; }; inner(); \
         void(float x) k = { g = x; }; k(3); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-9.3: a class's member is a field of the entity, read, stored, updated and
// compared as an entity's; FTEF-9.2: a virtual member function is called through its field,
// a nonvirtual one as the global it is.
#[test]
fn class_members_lower() {
    let source = "class CW { float m_x; CW m_next; nonvirtual void() Draw = {}; \
         virtual void(float v) SetX = { m_x = v; }; };\n\
         CW w; float g;\n\
         void() t = { g = w.m_x; w.m_next = w; w.m_x += 2; if (!w) g = 1; \
         if (w == w.m_next) g = 2; w.Draw(); w.SetX(2); g = w.m_x + 1; \
         w = g ? w : w.m_next; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A method's function is no field to load, and one of a call's value is not covered.
    let source = "class CW { nonvirtual void() Draw = {}; };\n\
         CW() fc = #1; void(void() fn) take = #2;\n\
         void(CW w) t = { take(w.Draw); };\nvoid() u = { fc().Draw(); };\n";
    fteqcc_report(source.as_bytes());
}

// spec FTEF-9.26: a method called through an object other than `self` is called with the
// object as `self`, kept before the arguments are passed, an argument naming `self` the kept
// one, and restored after the call.
#[test]
fn method_calls_swap_self() {
    let source = "entity self; float g;\n\
         class C { float m_x; virtual string() Get; nonvirtual void() Draw = {}; \
         virtual void(float v, entity e) SetX; virtual float(float v) Get2; };\n\
         .float hp;\n\
         void(C c) t = { c.Get(); c.Draw(); c.SetX(2, self); g = c.Get2(c.m_x); \
         g = c.Get2(self.hp); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-9.23: `spawn(Class)` calls `spawn`, keeps `self`, sets it to the new entity, calls
// `spawnfunc_Class` and restores it; the new entity, copied out of `RETURN` first, is the value.
#[test]
fn class_spawns_lower() {
    let source = "entity self; entity() spawn = #14; void(entity a, entity b) f = {};\n\
         entity() h = { return self; };\n\
         class CW { float a; };\n\
         void() spawnfunc_CW = {};\n\
         void() t = { local entity e; e = spawn(CW); spawn(CW); f(spawn(CW), spawn(CW)); \
         f(h(), spawn(CW)); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}

// spec FTEF-32.26: a parameter in a slot past the eighth is copied from its `$parmN` global
// by the body's first statements, a struct taking a slot for each three of its words.
#[test]
fn extra_parameters_lower() {
    let source = "typedef struct { float a, b, c, d; } s4; typedef struct { float a, b, c, d, e; } s5;\n\
         typedef struct { __int8 a, b, c, d, e, f, h, i, j, k, l, m, n; } n13; typedef struct { } e0;\n\
         float g; vector v;\n\
         void(float a, float b, float c, float d, float e, float f, float h, float i, \
         float j) t9 = { g = j; };\n\
         void(s4 s, float a, float b, float c, float d, float e, float f, vector w) ts = \
         { v = w; g = s.d; };\n\
         void(float a, float b, float c, float d, float e, float f, float h, s5 s) tw = \
         { g = s.e; };\n\
         void(n13 s, float a, float b, float c, float d, float e, float f, float h) tn = \
         { g = h; };\n\
         void(e0 z, float a, float b, float c, float d, float e, float f, float h, float i) te = \
         { g = i; };\n\
         void(float a, float b, float c, float d, float e, float f, float h, float) tu = \
         { g = a; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 6, "{pragma}: {report:?}");
    }
}

// spec FTEF-32.25: a struct of more words than a vector's, or a variant passed for one, is
// copied a piece to each of its slots before the other arguments are stored, into a value of
// its own where the slots are the call's operands.
#[test]
fn wide_arguments_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5;\n\
         typedef struct { int i; float f[7]; } s8; typedef struct { float a, b, c, d; } s4;\n\
         s5 x; s8 y; s4 z; __variant v;\n\
         void(s5 a) f1 = {}; void(float g, s5 a, float h) f2 = {};\n\
         void(s5 a, s8 b) f4 = {}; void(float a, s8 b) f6 = {}; void(s4 a, float b) f7 = {};\n\
         void() t1 = { f1(x); }; void() t2 = { f2(1, x, 2); }; void() t4 = { f4(x, y); };\n\
         void() t6 = { f6(1, y); }; void() t7 = { f7(z, 3); }; void() tv = { f1(v); };\n";
    // FTE before its 64-bit opcodes calls with operands but copies two words a word at a time.
    for pragma in [
        "#pragma target standard",
        "#pragma target fte",
        "#pragma target fte_5529",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 11, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTE-18.7: a parameter after a struct in pieces takes its default in the slot after the
// struct's, whether it is left empty or not written.
// spec FTEF-32.25: the struct takes a slot for each three of its words.
#[test]
fn defaults_after_wide_arguments_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5; s5 x;\n\
         void(float g, s5 a, float h = 7) f2 = {}; void(s5 a, float h = 2, float i = 3) f8 = {};\n\
         var void(s5 a, float h = 5) g;\n\
         void() t1 = { f2(1, x); }; void() t2 = { f2(1, x, ); }; void() t3 = { f8(x); };\n\
         void() t4 = { f8(x, , 4); }; void() t5 = { g(x); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 7, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTE-18.6: a call counts at most the engine's eight slots, its arguments past them stored to
// their `$parmN` globals, so one of all of them settles the defaults after its arguments only
// when none is left or every one left fits; a call whose defaults it cannot settle is not
// lowered.
#[test]
fn calls_past_the_engine_slots_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5; s5 x;\n\
         void(float a, float b, float c, float d, float e, float f, float g, s5 s) w = {};\n\
         void(float a, float b, float c, float d, float e, float f, s5 s, float h = 9) v = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h = 9) u = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h = 9, \
         float i = 8) y = {};\n\
         void() tw = { w(1, 2, 3, 4, 5, 6, 7, x); }; void() tu = { u(1, 2, 3, 4, 5, 6, 7); };\n\
         void() tv = { v(1, 2, 3, 4, 5, 6, x); }; void() ty = { y(1, 2, 3, 4, 5, 6, 7); };\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h, s5 s) w9 \
         = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h, float i, \
         float j = 3) n = {};\n\
         void() tw9 = { w9(1, 2, 3, 4, 5, 6, 7, 8, x); };\n\
         void() tn = { n(1, 2, 3, 4, 5, 6, 7, 8, 9, 10); };\n\
         void() tn9 = { n(1, 2, 3, 4, 5, 6, 7, 8, 9); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 10, "{pragma}: {report:?}");
        let mut gaps: Vec<&str> = report.gaps.values().flatten().map(String::as_str).collect();
        gaps.sort_unstable();
        assert_eq!(gaps, ["tn9", "tv", "ty"], "{pragma}: {report:?}");
    }
}

// spec FTE-19.10: `&&` and `||` read an operand of one word as it is, an integer, an unsigned
// integer, a pointer or an integer comparison's truth value as a float is, in a condition or as
// a value.
#[test]
fn integer_logic_lowers() {
    let source = "float g, f; int i, c; unsigned int u; int *p;\n\
         void() t1 = { if (i >= c || i < 0i) g = 1; };\n\
         void() t2 = { if (i >= 2 && i <= 28) g = 1; };\n\
         void() t3 = { g = (i >= c || i < 0i); }; void() t4 = { g = i && f; };\n\
         void() t5 = { g = f || i; }; void() t6 = { if (i && c) g = 2; };\n\
         void() t7 = { g = (u || i); }; void() t8 = { if (p && i) g = 1; };\n\
         void() t9 = { if (i || p) g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 9, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-27.22: on a target with no logic opcode but the float ones, a vector in `&&` or `||`
// under `vectorlogic` is first its dot product with itself, and then a float; without the flag
// it is read as it is.
#[test]
fn vector_logic_lowers() {
    let source = "float g, f; vector v; entity self; .vector angles, mangle, pos2, velocity;\n\
         vector VEC_ORIGIN = '0 0 0';\n\
         void() t1 = { if (self.angles && self.mangle == VEC_ORIGIN) g = 1; };\n\
         void() t2 = { if (self.pos2 && !self.velocity) g = 1; };\n\
         void() t3 = { g = f && v; }; void() t4 = { if (f || v) g = 2; };\n";
    for pragma in [
        "#pragma target standard",
        "#pragma target standard\n#pragma flag disable vectorlogic",
        "#pragma target fte",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-27.22: under `ifstring` a string in `&&` or `||` is first compared with `\"\"`, the
// left operand's first, and two strings are `!(!a || !b)` or `!(!a && !b)`; without it a string
// is read as it is.
#[test]
fn string_logic_lowers() {
    let source = "float g, f; string s; vector v;\n\
         void() t1 = { if (s && f) g = 1; }; void() t2 = { if (f || s) g = 1; };\n\
         void() t3 = { if (s || v) g = 1; }; void() t4 = { if (s && s) g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        for flag in ["enable", "disable"] {
            let source = format!("{pragma}\n#pragma flag {flag} ifstring\n{source}");
            let report = fteqcc_report(source.as_bytes());
            assert_eq!(report.lowered, 4, "{pragma} {flag}: {report:?}");
            assert!(report.gaps.is_empty(), "{pragma} {flag}: {report:?}");
        }
    }
}

// spec FTEF-30.21: `!` of an integer, an unsigned integer or a pointer is `OP_NOT_I` into a
// temporary, as a value or a condition, on a target that has it.
// spec FTEF-27.17: a target without it emulates it as `OP_EQ_FNC` of the int 0.
#[test]
fn integer_nots_lower() {
    let source = "float g; int i; int *p; unsigned int u;\n\
         void() t1 = { g = !i; }; void() t2 = { if (!i) g = 1; }; void() t3 = { g = !p; };\n\
         void() t4 = { g = !u; };\n";
    for pragma in ["#pragma target fte", "#pragma target standard"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.21: a pointer or a field passed for a parameter of another pointer or field type,
// a `__variant *` among them, is stored to its slot as it is.
// spec FTE-18.9: an argument or a default for a variant parameter, or a field of one, is stored by
// three words, whatever its type.
#[test]
fn reference_arguments_of_other_types_lower() {
    let source = "typedef struct { float a, b; } st; st *sp; int *ip; .float fl2; .vector vf;\n\
         .__variant xv; float f;\n\
         void(void *p) mf = #1; void(.__variant f) fv = #2; void(__variant *p) pv = #3;\n\
         void(float n, .__variant b = fl2) cd = #4; void(__variant x) va = #5;\n\
         void() t1 = { mf(sp); }; void() t2 = { mf(ip); }; void() t3 = { fv(fl2); };\n\
         void() t4 = { fv(vf); }; void() t5 = { pv(ip); }; void() t6 = { pv(sp); };\n\
         void() t7 = { fv(xv); }; void() t8 = { cd(1); }; void() t9 = { va(f); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 9, "{pragma}: {report:?}");
    }
}

// spec FTEF-34.1: `return e;` of another basic type than the function's is cast to it first; from
// a `void` function, or of the same basic type, it is returned as it is.
// spec FTEF-21.28: a null is returned as the zero of a vector or a float.
#[test]
fn returns_of_other_types_lower() {
    let source = "float f; int i; typedef struct { int ix, iy; } s_t; s_t st;\n\
         float() t1 = { return 1i; }; float() t2 = { return i; }; int() t3 = { return f; };\n\
         float() t4 = { return f > 2; }; void() t5 = { return f; };\n\
         entity() t6 = { return 0; }; float() t7 = { return st.iy; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 7, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-14.81: `__FUNC__` is read as a string, the function's name, as an argument or a value;
// a string definition is read as itself.
#[test]
fn function_names_lower() {
    let source = "void(string a, string b) ne = #1; string s;\n\
         void() t1 = { ne(__FUNC__, \"x\"); }; void() t2 = { s = __FUNC__; };\n\
         void() t3 = { local string l = __FUNC__; s = l; };\n\
         const string K = \"k\"; string V = \"v\"; void() t4 = { ne(K, V); s = K; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}

// spec QC-11.7: an entity's vector field at a constant index is its component's `.float` field,
// loaded, the first of the name at file level, as `e.f_y` is; a local of the name is not it.
// spec FTEF-9.29: a class's vector member's component is its class's member, not a global of the
// name.
#[test]
fn vector_field_components_lower() {
    let source = "entity self; float g; float(float x) fabs = #43;\n\
         void() e1 = { local float movedir_y = 1; g = movedir_y; }; .vector movedir;\n\
         void() t1 = { g = self.movedir[0]; }; void() t2 = { g = self.movedir[2]; };\n\
         void() t3 = { g = fabs(self.movedir[1]); };\n\
         void() t4 = { g = self.movedir[0] + self.movedir[1]; };\n\
         float mv_y; class C : entity { vector mv; }; C c; void() t5 = { g = c.mv[1]; };\n\
         void() t6 = { self.movedir[1] = 2; };\n";
    let report = fteqcc_report(format!("#pragma target fte\n{source}").as_bytes());
    // FTE-13.18: a store to a bare component is a store to its own field.
    assert_eq!(report.lowered, 7, "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-34.5: a case of another type than the switch's is converted to it where the table reads
// it, a constant made there, in an `OP_CASE`, an `OP_CASERANGE` or a comparison.
#[test]
fn converted_cases_lower() {
    let source = "enum : int { A, B, C }; entity self; .float state; float g;\n\
         void() t1 = { switch(self.state) { case A: g = 1; break; case C: g = 2; break; } };\n\
         void() t2 = { switch(self.state) { case B: g = 1; break; default: g = 3; } };\n\
         void() t3 = { switch(self.state) { case A..C: g = 1; } }; int iv, jv;\n\
         void() t4 = { switch(g) { case iv: g = 1; break; } };\n\
         void() t5 = { switch(g) { case iv..jv: g = 1; break; } };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 5, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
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

// spec FTE-18.6: a variadic function first stores each parameter slot after its named ones to
// its element of the function's `__va_list`.
#[test]
fn variadic_prologues_lower() {
    let source = "float g;\n\
         void(float a, ...) tv = { g = a; };\n\
         void(...) tn = { g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTEF-23.5: a cast converts its value by the conversion opcodes from its type, an entity
// and a float by `OP_CONV_ITOF` and `OP_CONV_FTOI`; of types with none the words are kept.
#[test]
fn casts_lower() {
    let source = "float f; int i; __uint u; entity e; float g; int k; entity n;\n\
         void() t = { k = (int)f; g = (float)i; n = (entity)f; g = (float)e; n = (entity)i; \
         k = (int)3.5; k = (int)u; g = (float)(int)f; };\n\
         double d; __int64 l;\n\
         void() tc = { d = (double)1.5; l = (__int64)2.5; k = (int)(double)2.5; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-23.8: a cast to a boolean is its comparison with zero, of the operand's type, the
// value read as the boolean's parent type; FTEF-27.12: on a target without `OP_NE_I` an
// integer's is `OP_NE_FNC`, whose value is a float.
#[test]
fn boolean_casts_lower() {
    let source = "float f; int k; __uint u; entity e; vector v; string s; float *p; float g;\n\
         void() fn = {};\n\
         void() t = { g = (_Bool)f; g = (__bfloat)e; k = (_Bool)v; k = (__bfloat)s; \
         k = (_Bool)k; g = (__bfloat)u; k = (_Bool)p; k = (_Bool)fn; g = (__bfloat)3; \
         k = (_Bool)0; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
    // A 64-bit integer's test, emulated word by word without `OP_NE_I64`, is not covered.
    let wide = "__int64 l; int k;\nvoid() t = { k = (_Bool)l; };\n";
    let report = fteqcc_report(format!("#pragma target standard\n{wide}").as_bytes());
    assert_eq!(report.lowered, 0, "{report:?}");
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

// spec FTEF-32.34: a `__variant` called in a body is lowered as a call of its arguments as they
// are, whose value is a variant's three words; FTEF-29.7: a variant stored is not converted.
#[test]
fn variant_calls_lower() {
    let source = "__variant v; float g; vector w; .__variant fv; entity e;\n\
         void(vector a, vector b) h = {}; void(__variant a) hv = {};\n\
         void() t = { v(1, 2); g = v(3); w = v(g); e.fv(1); g = e.fv(w); v = e.fv; \
         w = e.fv(); h(v(1), v(2)); hv(g); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 3, "{pragma}: {report:?}");
    }
}

// spec FTEF-19.69: the variant FTEQCC defines for an unknown name, after the error, is read as
// nothing; the lowering stops at it.
#[test]
fn unknown_names_are_not_lowered() {
    let source = "#pragma target fte\nfloat g;\nvoid() t = { g = g - (unknown * 0.5); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 0, "{report:?}");
}

// spec FTEF-29.20: on a target with `OP_STOREF_*` a field is stored, and updated, by that one
// statement of the entity, the field and the value; on one without, through its address.
#[test]
fn field_stores_by_storef_lower() {
    let source = "entity self; float x; .void() think; .float hp; .vector o; .string n;\n\
         void() f = {};\n\
         void(entity e) t = { e.think = f; e.hp = x; e.o = '1 2 3'; e.n = \"a\"; \
         x = (e.hp = 3); e.hp++; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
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

// spec FTEF-29.13: a postfix step whose value is read copies a definition's old value to a
// temporary first and steps the copy into the definition; a field's old value is its load.
#[test]
fn read_steps_lower() {
    let source = "float g; float f; int i; int k; entity e; .float fl; float va[3]; \
         float(float x) r = #9; string s; string s2;\n\
         void() t1 = { f = g++; f = e.fl++; f = va[1]++; r(g++); f = g++ + g++; f = e.fl--; };\n\
         void() t2 = { s2 = s++; };\n\
         void() t3 = { k = i--; };\n\
         float *p; float *q; void() t4 = { q = p++; p--; };\n";
    // An integer's copy is by `OP_STORE_I` on the fte target; the standard target has no
    // `OP_ADD_I`.
    for (pragma, lowered) in [("#pragma target fte", 4), ("#pragma target standard", 1)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.9: an integer's or a pointer's field is loaded for its update by its own load, or
// on a target without it by `OP_LOAD_F`, into a temporary
#[test]
fn field_updates_lower() {
    let source = "entity self;\n.int n;\n.float *fp;\nvoid end_sys_fields;\nint r;\n\
         void t(entity e) { r = e.n++; e.n++; e.n += 2; e.fp++; r = e.n; };\n";
    for pragma in ["fte", "qss"] {
        let report = fteqcc_report(format!("#pragma target {pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-24.18: under `qccx` an entity's `[f]` and `^[f]` are its field at the value `f`,
// the field read before the entity, read and stored as a field is
#[test]
fn qccx_fields_lower() {
    let source = "#pragma flag enable qccx\nentity e; float f; float o; .entity owner; entity self;\n\
         vector v; float() fc = { return 1; }; float(float a) h = { return a; };\n\
         void() t = { f = e[o]; e[o] = 3; v = e^[o]; e^[o] = v; f = self.owner[o + 1]; \
         v = e^[fc(), h(2)]; e[o] = fc(); };\n";
    for pragma in ["", "#pragma target fte\n"] {
        let report = fteqcc_report(format!("{pragma}{source}").as_bytes());
        assert_eq!(report.lowered, 3, "{pragma}: {report:?}");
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

// spec FTEF-16.7: `++e` and `--e` update their operand as `e++` and `e--` do, and `+e` is its
// operand unchanged; a parenthesised expression whose value is discarded is discarded whole.
#[test]
fn discarded_forms_lower() {
    let source = "float g; int k; entity e; .float fl; float(float x) r = #9;\n\
         void() t1 = { (g = 1); (r(1)); (e.fl = 2); (g += 1); (g++); };\n\
         void() t2 = { +g; +r(1); g = +g; g = -(+g); autocvar(cl_x, \"0\"); };\n\
         void() t3 = { --g; ++e.fl; --e.fl; };\n\
         void() t4 = { ++k; };\n";
    // The standard target has no `OP_ADD_I` to step an integer by.
    for (pragma, lowered) in [("#pragma target fte", 4), ("#pragma target standard", 3)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-18.5: `a, b` discards `a`, freeing a call's value, and is `b`'s value.
#[test]
fn commas_lower() {
    let source = "float g; float(float x) r = #9; void(float x) h = #10;\n\
         void() t1 = { g = (r(1), 2); h((r(1), g)); g = (g = 1, g + 1); g = (g++, g); };\n\
         void() t2 = { g; 2; g == 1; -g; !g; };\n";
    for pragma in ["#pragma target fte", "#pragma target standard"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.27: a float shift the target lacks is the integer shift of both operands made
// integers by `OP_CONV_FTOI`, its value an integer.
#[test]
fn float_shifts_lower() {
    let source = "int k; float g; float f; entity e; .float fl;\n\
         void() t1 = { f = f << 2; f = f >> g; f = 1 << f; f = (f << 2) + 1; k = f << 2; };\n\
         void() t2 = { f <<= 2; f >>= g; e.fl <<= 1; if (f << 1) f = 0; };\n";
    // The standard target has no integer shift; its float shift calls helpers, not covered.
    for (pragma, lowered) in [("#pragma target fte", 2), ("#pragma target standard", 0)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.25: an integer component of `[x, y, z]` is stored by `OP_STORE_IF`, which folds
// into no statement; FTEF-30.7: one with two null components beside it is made a float for
// `OP_MUL_VF`.
#[test]
fn integer_vector_components_lower() {
    let source = "int i; float f; vector v; int(float x) ri = #9;\n\
         void() t1 = { v = [i, 0, 0]; v = [i]; v = [ri(2), 0, 0]; v = [3i, 2, 1]; };\n\
         void() t2 = { v = [i, f, 0]; v = [f, i, i]; v = [3i, f, 0]; };\n\
         void() t3 = { v = [ri(1), f, 0]; v = [f, ri(1)]; v = [i + 1i, f, 0]; };\n";
    // The standard target emulates `OP_STORE_IF` by statements the check does not hold yet.
    for (pragma, lowered) in [("#pragma target fte", 3), ("#pragma target standard", 1)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.2: a compound assignment emits the operator the check chose on the target's
// value and the value converted to its right operand, converts the result to the target's
// type and stores it back; FTEF-29.17: an entity's field is updated in place through
// `OP_ADDRESS` where the target has the opcode; FTEF-27.9: a bit clear is `a - (a & b)` on a
// target with no opcode of its own.
#[test]
fn compound_assignments_lower() {
    let source = "entity e; .entity owner; .float fl; .vector fv; float f; int k; float va[3]; \
         vector v; entity(float x) r = #9;\n\
         void() t1 = { e.fl += f; e.fl *= f; e.fl |= f; e.fl &~= f; };\n\
         void() t2 = { e.owner.fl += f; e.owner.fl += e.fl; e.owner.fv += e.fv; };\n\
         void() t3 = { e.owner.fl++; r(2).fl += 1; };\n\
         void() t4 = { k += 1; k += f; f += k; k |= 4; f -= k; k -= 1; k *= 2; k /= 2; };\n\
         void() t5 = { va[1] -= 2; f += 0; v *= 2; v += v; };\n\
         void() t6 = { f &~= 3; };\n\
         void() t7 = { f ^= 3; };\n\
         float(float x) rf = #10; typedef struct { float a, b; } st; st sa[2]; st s;\n\
         void() t8 = { r(2).fl += rf(1); }; void() t9 = { e.fv[1] += 2; };\n\
         void() t10 = { sa[1].b += 2; s.b += 2; v += '0 0 0'; };\n";
    // The fte target clears in place by a statement the check does not hold yet.
    for (pragma, lowered) in [("#pragma target fte", 9), ("#pragma target standard", 10)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.5: a definition's integer, unsigned or string `++` and `--` add 1 and -1 of
// its type by the opcode the check chose, made in the definition.
#[test]
fn integer_steps_lower() {
    let source = "int i; __uint u; string s; float f;\n\
         void() t = { i++; i--; u++; u--; s++; f++; };\n";
    for pragma in [
        "#pragma target fte",
        "#pragma target fte_5529",
        "#pragma target dp",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
    // A field's or an element's integer step is not covered yet.
    let source = "#pragma target fte\n.int fi; entity e; int ia[2];\n\
         void() t = { e.fi++; };\nvoid() u = { ia[1]++; };\n";
    fteqcc_report(source.as_bytes());
}

// spec FTEF-32.29: an array's element at an index no constant, read as an argument, is loaded
// once every argument is read, as a field is: into its parameter's slot by its size, or by its
// own load where the call reads it as an operand.
#[test]
fn element_arguments_load_late() {
    let source = "string sa[4]; float fa[4]; vector va[4]; int i; float k;\n\
         string(string f, ...) sprintf = #1; void(string s) print = #2;\n\
         void(float a, float b, float c, vector d) f4 = #3;\n\
         void() t = { print(sprintf(\"%i %s\", i, sa[i])); f4(fa[k], fa[k + 1], fa[i], va[i]); };\n";
    for pragma in ["#pragma target fte", "#pragma target fte_5529"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
    // A load an earlier statement made, or an arm of a ternary made, is no argument's own, and
    // an element converted is not covered yet.
    let source = "#pragma target fte\nfloat fa[4]; int ia[4]; float x, k; int i;\n\
         void(float a, float b, float c) f3 = #1;\n\
         void() t = { x = fa[k]; f3(x, x, x); };\nvoid() u = { f3(1, 2, ia[i]); };\n\
         void() v = { f3(1, 2, x ? fa[k] : fa[i]); };\n\
         void() w = { fa[1] = fa[k]; f3(1, 2, fa[1]); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 3, "{report:?}");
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

// spec FTEF-18.31: an `until` loop repeats while its test fails, `while` and `do` alike.
#[test]
fn until_loops_lower() {
    let report = fteqcc_report(
        b"#pragma keyword enable until\nfloat g;\n\
          void() t = { until (g) g = 1; do g = 2; until (g); until (1) g = 3; \
          until (0) { if (g) break; } do g = 4; until (0); do g = 5; until (1); };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-18.3: a state header is `OP_STATE` of its frame and think function, the opcode the
// check emitted it as.
#[test]
fn state_headers_lower() {
    let report = fteqcc_report(
        b"entity self; .float frame; .void() think; .float nextthink; float time;\n\
          void() n; void() t = [1, n] { time = 1; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-27.27: a local's initialiser converted by the program's helper is a call of it,
// not the arithmetic a target with no helper is given.
#[test]
fn a_local_converted_by_a_helper_is_lowered_as_its_call() {
    let report = fteqcc_report(
        b"#pragma target standard\nint k; float(int i) itof = #1;\n\
          void() t = { local float f = k; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-26.14: a `switch` on a constant compares it with each case by an `EQ_F` that folds,
// as the check emits it.
#[test]
fn switches_on_a_constant_lower() {
    let report = fteqcc_report(
        b"float g;\nvoid() t = { switch (5) { case 5: g = 1; break; case 6: g = 2; break; \
          default: g = 3; } };\n",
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

// spec FTEF-24.1: the field an expression in parentheses selects is read, stored and updated on
// the entity.
#[test]
fn selected_fields_lower() {
    let report = fteqcc_report(
        b"#pragma target fte\nentity e; .float fl; var .float sel = fl; float x;\n\
          void() t = { e.(sel) = 1; x = e.(sel); e.(sel) += 2; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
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

// spec FTE-18.13: a call's value an update reads is copied out before the next call; one an
// argument reads, whole or a word of it, into its slot is not, and a copy's first word is the
// copy.
#[test]
fn call_values_read_by_updates_and_arguments_lower() {
    let report = fteqcc_report(
        b"vector(vector a, float b) f = { return a; };\nfloat(float a) h = { return a; };\n\
          vector va[4]; vector v; float g, k;\n\
          void() t = { va[k] += f(v, h(g)); v = f(v, (f(v, g)).y); \
          if ((f(v, g)).x) g = 1; g = (f(v, g)).x + h(g); };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (3, 0), "{report:?}");
}

// spec DIFF-14.11: an assignment or an update does not fold into the statement before it when
// that statement's result is wider than the value stored, a local's initialiser still does.
#[test]
fn stores_of_a_wider_result_do_not_fold() {
    let report = fteqcc_report(
        b"vector gv; float fa[4]; float f, k;\n\
          void() t = { fa[1] = (k * gv).x; f = (gv + gv).x; \
          f += (gv * k).x; local float l = (gv * k).x; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

/// How the FTEQCC lowering of one body ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// It lowered the body.
    Lowered,
    /// It stopped at a construct it does not cover.
    Refused(lower::Gap),
}

/// How the FTEQCC lowering of the body of `name` in `source` ends: the lowering's own refusals,
/// whatever the checker recorded.
fn fteqcc_outcome(source: &str, name: &str) -> Outcome {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    });
    let index = &analysis.index;
    let (id, def) = index
        .definitions()
        .find(|(_, def)| def.name == name)
        .unwrap();
    let qc_sema::Type::Function(ty) = &def.ty else {
        panic!("{name} is no function");
    };
    let function = lower::Function { ty, def: id, index };
    function
        .fteqcc(index.body(id).unwrap().tree(), lower::Recovery::Refuse)
        .unwrap()
        .map_or_else(Outcome::Refused, |_| Outcome::Lowered)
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

// spec FTEF-27.5: a body with a statement whose opcode the target lacks is refused, as FTEQCC
// reports it ("not valid for target"): a struct of a narrow member stored through a pointer is
// loaded by `OP_LOADP_I`, which the standard target has not; the FTE target has it
#[test]
fn a_statement_the_target_lacks_refuses_the_body() {
    let source = "typedef struct { __int8 a; } s_t;\ns_t g;\nvoid(s_t *p) t = { *p = g; };\n";
    assert_eq!(
        fteqcc_outcome(source, "t"),
        Outcome::Refused(lower::Gap::Target(qc_progs::Op::LoadpI))
    );
    assert_eq!(
        fteqcc_outcome(&format!("#pragma target fte\n{source}"), "t"),
        Outcome::Lowered
    );
}

/// The module index of `source`, one file in `dialect`, and its code as its readers take it
/// ([`crate::Code::of`]).
fn code_of(source: &str, dialect: qc_syntax::Dialect) -> (ModuleIndex, crate::Code) {
    let mut db = Db::new();
    db.set_dialect(dialect);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let index = db.analyze_module(&input).index.clone();
    let code = crate::Code::of(&index, dialect);
    (index, code)
}

/// The definition of `index` named `name`.
fn def_named(index: &ModuleIndex, name: &str) -> qc_sema::DefId {
    index
        .definitions()
        .find(|(_, def)| def.name == name)
        .map(|(id, _)| id)
        .unwrap()
}

// spec FTEF-23.6: the code a body with an error has for its readers leaves out each statement
// it cannot lower and keeps the rest, as the checker reads on to the next statement; under
// either dialect
#[test]
fn a_body_with_an_error_keeps_the_statements_it_can_lower() {
    let source = "float a, b;\nvoid() t = { a = 1; b = nosuch; a = 2; };\n";
    for dialect in [qc_syntax::Dialect::Vanilla, qc_syntax::Dialect::Fteqcc] {
        let (index, code) = code_of(source, dialect);
        let a = def_named(&index, "a");
        let body = code.body(def_named(&index, "t")).unwrap();
        let stores_to_a = body
            .statements()
            .iter()
            .filter(|statement| statement.b == Some(Name::Def(a, 0)))
            .count();
        assert_eq!(stores_to_a, 2, "{dialect:?}: {:?}", body.statements());
        let b = def_named(&index, "b");
        assert!(
            body.statements()
                .iter()
                .all(|statement| statement.b != Some(Name::Def(b, 0))),
            "{dialect:?}"
        );
    }
}

// spec FTEF-23.6: a statement left out after its parts were lowered takes them all with it: a
// `do` whose condition has an error drops its body, its `break` and its loop, and the next
// statement lowers as it would alone
#[test]
fn a_statement_left_out_takes_what_it_made() {
    let alone = code_of(
        "float a;\nvoid() t = { a = 2; };\n",
        qc_syntax::Dialect::Fteqcc,
    );
    let (index, code) = code_of(
        "float a;\nvoid() t = { do { a = 1; break; } while (nosuch); a = 2; };\n",
        qc_syntax::Dialect::Fteqcc,
    );
    let statements = |index: &ModuleIndex, code: &crate::Code| {
        code.body(def_named(index, "t"))
            .unwrap()
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>()
    };
    assert_eq!(statements(&index, &code), statements(&alone.0, &alone.1));
}
