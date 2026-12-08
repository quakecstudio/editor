// SPDX-License-Identifier: GPL-3.0-or-later

//! The lowering of a body's typed tree to the statements of the intermediate layer (ADR-0032):
//! the code generator's own account of each body, which the writer reads.
//!
//! Each dialect's lowering walks the tree `qc-sema` records as it checks the body and makes the
//! statements its compiler emits, with what the body makes between them. A body with a construct
//! the FTEQCC lowering does not cover yet (L-109) is refused, as is one whose tree the checker
//! left incomplete.

mod fteqcc;
mod vanilla;
mod zeroes;

use std::collections::HashMap;

use crate::ir::{BodyStatement, Effect, Name, StatementIndex, StringIndex};
use qc_progs::Op;
use qc_sema::{DefId, ModuleIndex, SpawnFunction, Type, TypedBody};
use qc_syntax::Dialect;

use crate::Internal;

pub(crate) use fteqcc::Function;
pub use fteqcc::Gap;
pub(crate) use vanilla::vanilla;

/// How far the lowering of the typed tree covers a module's bodies (ADR-0032, L-109): how many
/// it lowers, and each it does not cover yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoweringReport {
    /// The bodies lowered.
    pub lowered: usize,
    /// The bodies with a construct the lowering does not cover yet, by the first such: the
    /// names of their functions.
    pub gaps: std::collections::HashMap<Gap, Vec<String>>,
    /// The bodies whose tree the checker left incomplete, which no lowering writes.
    pub incomplete: usize,
    /// Each body whose tree the lowering could not read: its function's name and why.
    pub failed: Vec<(String, Internal)>,
}

/// [`LoweringReport`] of each body of `index` written from source, read in `dialect`.
#[must_use]
pub fn lowering_report(index: &ModuleIndex, dialect: Dialect) -> LoweringReport {
    let mut report = LoweringReport::default();
    for (id, def) in index.definitions() {
        let (Some(typed), Some(_), Type::Function(ty)) =
            (index.body(id), index.body_start(id), &def.ty)
        else {
            continue;
        };
        match Body::lowered(typed, dialect, &Function { ty, def: id, index }) {
            Ok(_) => report.lowered = report.lowered.saturating_add(1),
            Err(Internal::Uncovered(gap)) => {
                report.gaps.entry(gap).or_default().push(def.name.clone());
            }
            Err(Internal::Incomplete(_)) => report.incomplete = report.incomplete.saturating_add(1),
            Err(internal) => report.failed.push((def.name.clone(), internal)),
        }
    }
    report
}

/// Every function body of a module lowered to its statements (ADR-0032): the code the compiler
/// writes for each, which other crates read as the code as generated (`qc-entities`).
#[derive(Clone, Debug, Default)]
pub struct Code {
    /// Each body the lowering covers, by its function; a class's spawn function too.
    bodies: HashMap<DefId, Body>,
}

impl Code {
    /// The bodies of `index`, read in `dialect`: each written from source that the lowering
    /// covers, and each class's spawn function (FTEF-9.27).
    #[must_use]
    pub fn of(index: &ModuleIndex, dialect: Dialect) -> Self {
        let mut bodies = HashMap::new();
        for (id, def) in index.definitions() {
            let (Some(typed), Type::Function(ty)) = (index.body(id), &def.ty) else {
                continue;
            };
            let function = Function { ty, def: id, index };
            if let Ok(body) = Body::lowered(typed, dialect, &function) {
                bodies.insert(id, body);
            }
        }
        for (id, spawn) in index.spawn_functions() {
            bodies.insert(*id, Body::spawn(spawn));
        }
        Self { bodies }
    }

    /// The body of `function`, when it has one the lowering covers.
    #[must_use]
    pub fn body(&self, function: DefId) -> Option<&Body> {
        self.bodies.get(&function)
    }
}

/// The statements of a body, with what it makes between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body {
    /// Its statements, in order.
    statements: Vec<BodyStatement>,
    /// What it makes without a statement that reads it, each with the index of the statement
    /// it is made before.
    effects: Vec<(u32, Effect)>,
    /// The bytes of each string literal a statement names, by its [`StringIndex`].
    strings: Vec<Vec<u8>>,
    /// Each translated string, by its index, with where its literal starts in the file.
    translated: Vec<(u32, usize)>,
    /// Where each source statement starts, a byte offset, with the index of the first statement
    /// made for it.
    origins: Vec<(u32, usize)>,
}

impl Body {
    /// FTEF-9.27: the body of a class's spawn function, as `QCC_PR_EmitClassFromFunction`
    /// writes it: each word stored through `self` by `OP_ADDRESS` and `OP_STOREP_FNC`, the
    /// class's name to `classname` first, then each virtual member's function; then each
    /// constructor called by `OP_CALL0`, and `OP_DONE`.
    pub(crate) fn spawn(spawn: &SpawnFunction) -> Self {
        let mut body = Self::default();
        let mut store = |field: DefId, value: Name| {
            let point = u32::try_from(body.statements.len()).unwrap_or(u32::MAX);
            body.statements.push(BodyStatement {
                a: Some(Name::Def(spawn.this, 0)),
                b: Some(Name::Def(field, 0)),
                c: Some(Name::Made(point)),
                ..BodyStatement::bare(Op::Address)
            });
            body.statements.push(BodyStatement {
                a: Some(value),
                b: Some(Name::Made(point)),
                ..BodyStatement::bare(Op::StorepFnc)
            });
        };
        if let Some((classname, _)) = &spawn.classname {
            store(*classname, Name::String(StringIndex::new(0)));
        }
        for &(member, function) in &spawn.table {
            store(member, Name::Def(function, 0));
        }
        for &constructor in &spawn.constructors {
            body.statements.push(BodyStatement {
                a: Some(Name::Def(constructor, 0)),
                ..BodyStatement::bare(Op::Call0)
            });
        }
        body.statements.push(BodyStatement::bare(Op::Done));
        body.strings
            .extend(spawn.classname.iter().map(|(_, name)| name.clone()));
        body
    }

    /// The statements of `typed`, of `function`, in `dialect`, lowered from its tree;
    /// [`Internal::Uncovered`] for a body with a construct the lowering does not cover yet.
    pub(crate) fn lowered(
        typed: &TypedBody,
        dialect: Dialect,
        function: &Function<'_>,
    ) -> Result<Self, Internal> {
        match dialect {
            Dialect::Vanilla => vanilla(typed.tree()),
            Dialect::Fteqcc | Dialect::Gmqcc => {
                if let Some(omission) = typed.omitted() {
                    return Err(Internal::Incomplete(omission));
                }
                function.fteqcc(typed.tree())?.map_err(Internal::Uncovered)
            }
        }
    }

    /// Its statements, in order.
    #[must_use]
    pub fn statements(&self) -> &[BodyStatement] {
        &self.statements
    }

    /// What it makes without a statement that reads it, in order, each with the index of the
    /// statement it is made before.
    pub(crate) fn effects(&self) -> &[(u32, Effect)] {
        &self.effects
    }

    /// Where the source statement the statement `at` was made for starts, a byte offset;
    /// `None` before the body's first statement, which the function's name is.
    pub(crate) fn origin(&self, at: StatementIndex) -> Option<usize> {
        let index = at.get();
        let at = self.origins.partition_point(|&(first, _)| first <= index);
        self.origins
            .get(at.checked_sub(1)?)
            .map(|&(_, origin)| origin)
    }

    /// The bytes of the string literal `index` names.
    #[must_use]
    pub fn string(&self, index: StringIndex) -> Option<&[u8]> {
        self.strings
            .get(usize::try_from(index.get()).ok()?)
            .map(Vec::as_slice)
    }

    /// Where the literal of the translated string `index` starts in the body's file, a byte
    /// offset (FTEF-21.41).
    pub(crate) fn translated_at(&self, index: StringIndex) -> Option<usize> {
        self.translated
            .iter()
            .find(|(at, _)| *at == index.get())
            .map(|&(_, start)| start)
    }
}
