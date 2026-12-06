// SPDX-License-Identifier: GPL-3.0-or-later

//! The lowering of a body's typed tree to the statements of the intermediate layer (ADR-0032):
//! the code generator's own account of each body, which the writer reads.
//!
//! Each dialect's lowering walks the tree `qc-sema` records as it checks the body and makes the
//! statements its compiler emits, with what the body makes between them. A body whose dialect
//! has no lowering yet is copied from the statements the checker generated.

mod vanilla;

use qc_sema::TypedBody;
use qc_sema::ir::{BodyStatement, Effect, StatementIndex, StringIndex};

use crate::Internal;

pub(crate) use vanilla::vanilla;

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
