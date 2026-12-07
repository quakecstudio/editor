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

use qc_sema::ir::{BodyStatement, Effect, StatementIndex, StringIndex};
use qc_sema::{ModuleIndex, Type, TypedBody};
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
    /// Lowered to other statements than the checker's: the first that differs, as lowered and
    /// as checked.
    Diverged(Option<BodyStatement>, Option<BodyStatement>),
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
                if lowered == checked {
                    return Ok(Self::Lowered(lowered));
                }
                let first = lowered
                    .statements
                    .iter()
                    .zip(&checked.statements)
                    .position(|(a, b)| a != b)
                    .unwrap_or_else(|| lowered.statements.len().min(checked.statements.len()));
                Ok(Self::Diverged(
                    lowered.statements.get(first).copied(),
                    checked.statements.get(first).copied(),
                ))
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
    /// The bodies with a construct the lowering does not cover yet, by the first such, as
    /// [`Gap`] prints it: the names of their functions.
    pub gaps: std::collections::BTreeMap<String, Vec<String>>,
    /// The bodies the checker did not follow, which no lowering writes.
    pub unfollowed: usize,
    /// Each body lowered to other statements: its function's name and the first statement that
    /// differs, as lowered and as checked.
    pub diverged: Vec<(String, Option<BodyStatement>, Option<BodyStatement>)>,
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
                    let functions = report.gaps.entry(format!("{gap:?}")).or_default();
                    functions.push(def.name.clone());
                }
            }
            Ok(Lowering::Diverged(lowered, checked)) => {
                report.diverged.push((def.name.clone(), lowered, checked));
            }
            Err(_) => report.unfollowed = report.unfollowed.saturating_add(1),
        }
    }
    report
}

/// The statements of a body, with what it makes between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Body {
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

    /// Its statements, in order.
    pub(crate) fn statements(&self) -> &[BodyStatement] {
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
    pub(crate) fn string(&self, index: StringIndex) -> Option<&[u8]> {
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
