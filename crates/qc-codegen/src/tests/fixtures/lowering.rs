// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The lowering of a body's typed tree (ADR-0032): every body's statements, effects, strings
//! and origins against those recorded for it under `src/tests/lowering/`, first recorded where
//! they equalled the statements the checker generated, and each refusal.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::PathBuf;

use qc_sema::{Db, FileId, ModuleIndex, ModuleInput, Type};

use crate::lower;
use crate::lower::Body;

/// The directory of each test's expected lowering, a file per call of [`expect_lowered`].
pub(in crate::tests) const EXPECTED: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/src/tests/lowering");

thread_local! {
    /// How many times the running test has called [`expect_lowered`].
    pub(in crate::tests) static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// Asserts each body of `bodies`, by its function's name, lowers as the running test's expected
/// file records it; with `QS_BLESS_LOWERING` set, records it there instead.
pub(in crate::tests) fn expect_lowered(bodies: &[(String, Result<Body, crate::Internal>)]) {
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
pub(in crate::tests) fn index(source: &str) -> ModuleIndex {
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
pub(in crate::tests) fn lowered(source: &str) -> Vec<(String, Body)> {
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

pub(in crate::tests) const PROGRAM: &str = "\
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

/// The lowering report of `source`, one file under the FTEQCC dialect.
pub(in crate::tests) fn fteqcc_report(source: &[u8]) -> crate::LoweringReport {
    let mut db = Db::new();
    db.set_dialect(qc_sema::Dialect::Fteqcc);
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
        let function = lower::Function::whole(ty, id, index, typed.start());
        let lowered = Body::lowered(
            typed,
            qc_sema::Dialect::Fteqcc,
            &function,
            lower::Recovery::Refuse,
        );
        bodies.push((def.name.clone(), lowered));
    }
    expect_lowered(&bodies);
    crate::lowering_report(index, qc_sema::Dialect::Fteqcc)
}

/// How the FTEQCC lowering of one body ended.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::tests) enum Outcome {
    /// It lowered the body.
    Lowered,
    /// It stopped at a construct it does not cover.
    Refused(lower::Gap),
}

/// How the FTEQCC lowering of the body of `name` in `source` ends: the lowering's own refusals,
/// whatever the checker recorded.
pub(in crate::tests) fn fteqcc_outcome(source: &str, name: &str) -> Outcome {
    let mut db = Db::new();
    db.set_dialect(qc_sema::Dialect::Fteqcc);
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
    let typed = index.body(id).unwrap();
    let function = lower::Function::whole(ty, id, index, typed.start());
    function
        .fteqcc(typed.tree(), lower::Recovery::Refuse)
        .unwrap()
        .map_or_else(Outcome::Refused, |_| Outcome::Lowered)
}
