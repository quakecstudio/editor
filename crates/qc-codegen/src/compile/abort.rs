// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a declaration's code stopped, and where.

use qc_diag::Span;
use qc_sema::FileId;

use crate::{CompileError, Internal};

/// Why a declaration's code stopped, and where: the compiler met something the semantic model
/// should have refused.
#[derive(Debug)]
pub(crate) struct Abort {
    internal: Internal,
    span: Span,
}

impl Abort {
    /// The code at `span` stopped for `internal`.
    pub(super) const fn new(internal: Internal, span: Span) -> Self {
        Self { internal, span }
    }

    /// The module's error, the code being of the file `file`.
    pub(super) const fn in_file(self, file: FileId) -> CompileError {
        CompileError::Internal {
            file,
            span: self.span,
            internal: self.internal,
        }
    }
}

/// What compiling a part of a declaration gives, or where it stopped.
pub(super) type Lowered<T> = Result<T, Abort>;

/// Attaches `span` to an [`Internal`] error.
pub(super) trait At<T> {
    /// The value, or the error at `span`.
    fn at(self, span: Span) -> Lowered<T>;
}

impl<T> At<T> for Result<T, Internal> {
    fn at(self, span: Span) -> Lowered<T> {
        self.map_err(|internal| Abort::new(internal, span))
    }
}

impl<T> At<T> for Option<T> {
    fn at(self, span: Span) -> Lowered<T> {
        self.ok_or(Internal::Unlowered).at(span)
    }
}
