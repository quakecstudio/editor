// SPDX-License-Identifier: GPL-3.0-or-later

//! The lowering of a body's typed tree to the statements of the intermediate layer (ADR-0032):
//! the code generator's own account of each body, which the writer reads.
//!
//! Each dialect's lowering walks the tree `qc-sema` records as it checks the body and makes the
//! statements its compiler emits, with what the body makes between them. Until the FTEQCC
//! lowering covers every construct (L-109), a body it does not cover is copied from the
//! statements the checker generated, and one it covers must equal them.

mod fteqcc;
mod vanilla;

use std::collections::HashMap;

use qc_progs::Op;
use qc_sema::ir::{BodyStatement, Effect, Name, StatementIndex, StringIndex};
use qc_sema::{DefId, ModuleIndex, SpawnFunction, Type, TypedBody};
use qc_syntax::Dialect;

use crate::Internal;

pub(crate) use fteqcc::Function;
pub use fteqcc::Gap;
pub(crate) use vanilla::vanilla;

/// How a body's statements were reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Lowering {
    /// Lowered from the typed tree.
    Lowered(Body),
    /// Copied from the checker's statements, the lowering not covering a construct of it yet:
    /// the first, if the lowering read the body.
    Copied(Body, Option<Gap>),
    /// Lowered to another body than the checker's.
    Diverged(Divergence),
}

/// Where a lowered body first differs from the checker's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divergence {
    /// A statement: the first that differs, as lowered and as checked; `None` past the end of
    /// a body with fewer.
    Statement(Option<BodyStatement>, Option<BodyStatement>),
    /// What the body makes between its statements.
    Effects,
    /// The bytes of its string literals.
    Strings,
    /// Its translated strings.
    Translated,
    /// Where its statements' source statements start.
    Origins,
}

impl Lowering {
    /// The statements of `typed`, of `function`, in `dialect`: lowered from its tree where the
    /// lowering covers it, held to the checker's own.
    pub(crate) fn of(
        typed: &TypedBody,
        dialect: Dialect,
        function: &Function<'_>,
    ) -> Result<Self, Internal> {
        match dialect {
            Dialect::Vanilla => vanilla(typed.tree()).map(Self::Lowered),
            Dialect::Fteqcc | Dialect::Gmqcc => {
                let checked = Body::checked(typed)?;
                let lowered = match function.fteqcc(typed.tree())? {
                    Ok(lowered) => lowered,
                    Err(gap) => return Ok(Self::Copied(checked, Some(gap))),
                };
                Ok(match lowered.divergence(&checked) {
                    None => Self::Lowered(lowered),
                    Some(divergence) => Self::Diverged(divergence),
                })
            }
        }
    }
}

/// How far the lowering of the typed tree covers a module's bodies (ADR-0032, L-109): how many
/// it lowers to the checker's own statements, how many it does not cover yet, and each it lowers
/// to other statements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoweringReport {
    /// The bodies lowered to the checker's statements.
    pub lowered: usize,
    /// The bodies with a construct the lowering does not cover yet, by the first such: the
    /// names of their functions.
    pub gaps: std::collections::HashMap<Gap, Vec<String>>,
    /// The bodies the checker did not follow, which no lowering writes.
    pub unfollowed: usize,
    /// Each body lowered to another body than the checker's: its function's name and where.
    pub diverged: Vec<(String, Divergence)>,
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
        match Lowering::of(typed, dialect, &Function { ty, def: id, index }) {
            Ok(Lowering::Lowered(_)) => report.lowered = report.lowered.saturating_add(1),
            Ok(Lowering::Copied(_, gap)) => {
                if let Some(gap) = gap {
                    let functions = report.gaps.entry(gap).or_default();
                    functions.push(def.name.clone());
                }
            }
            Ok(Lowering::Diverged(divergence)) => {
                report.diverged.push((def.name.clone(), divergence));
            }
            Err(Internal::Unfollowed) => report.unfollowed = report.unfollowed.saturating_add(1),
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
    /// The statements the checker generated for `typed`; [`Internal::Unfollowed`] when it did
    /// not follow every statement.
    pub(crate) fn checked(typed: &TypedBody) -> Result<Self, Internal> {
        if !typed.followed() {
            return Err(Internal::Unfollowed);
        }
        Ok(Self {
            statements: typed.generated().to_vec(),
            effects: typed.effects().to_vec(),
            strings: typed.strings().to_vec(),
            translated: typed.translated().to_vec(),
            origins: typed.origins().to_vec(),
        })
    }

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

    /// Where the body first differs from `checked`, `None` when it equals it.
    fn divergence(&self, checked: &Self) -> Option<Divergence> {
        if self.statements != checked.statements {
            let first = self
                .statements
                .iter()
                .zip(&checked.statements)
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| self.statements.len().min(checked.statements.len()));
            return Some(Divergence::Statement(
                self.statements.get(first).copied(),
                checked.statements.get(first).copied(),
            ));
        }
        if self.effects != checked.effects {
            return Some(Divergence::Effects);
        }
        if self.strings != checked.strings {
            return Some(Divergence::Strings);
        }
        if self.translated != checked.translated {
            return Some(Divergence::Translated);
        }
        (self.origins != checked.origins).then_some(Divergence::Origins)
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
                if !typed.followed() {
                    return Err(Internal::Unfollowed);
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

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed lookup is the failure"
    )]

    use qc_progs::Op;
    use qc_sema::ir::{BodyStatement, Effect};

    use super::{Body, Divergence};

    // A lowered body that differs from the checker's names the first part that differs.
    #[test]
    fn a_divergence_names_the_part_that_differs() {
        let body = Body {
            statements: vec![BodyStatement::bare(Op::Done)],
            ..Body::default()
        };
        assert_eq!(body.divergence(&body.clone()), None);
        let differs = |change: fn(&mut Body)| {
            let mut checked = body.clone();
            change(&mut checked);
            body.divergence(&checked).unwrap()
        };
        assert_eq!(differs(|b| b.origins.push((0, 0))), Divergence::Origins);
        assert_eq!(
            differs(|b| b.translated.push((0, 0))),
            Divergence::Translated
        );
        assert_eq!(differs(|b| b.strings.push(Vec::new())), Divergence::Strings);
        assert_eq!(
            differs(|b| b.effects.push((0, Effect::ForBegin))),
            Divergence::Effects
        );
        let done = Some(BodyStatement::bare(Op::Done));
        assert_eq!(
            differs(|b| b.statements.push(BodyStatement::bare(Op::Done))),
            Divergence::Statement(None, done)
        );
        assert_eq!(
            differs(|b| b.statements = vec![BodyStatement::bare(Op::Return)]),
            Divergence::Statement(done, Some(BodyStatement::bare(Op::Return)))
        );
    }
}
