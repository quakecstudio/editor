// SPDX-License-Identifier: GPL-3.0-or-later

//! Why the lowering of a body stops: a construct it does not cover yet, or a tree no body has.

use qc_progs::Op;
use qc_sema::tree::{Expr, Stmt};

use crate::Internal;

/// What the lowering does not cover yet, which stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gap {
    /// The function's frame: an out parameter, a class's member function, or a parameter past
    /// the engine's slots of no known size or name.
    Frame,
    /// A statement of this kind.
    Stmt(Stmt),
    /// An expression of this kind where its value is read.
    Expr(Expr),
    /// An expression of this kind whose value is discarded.
    Discarded(Expr),
    /// A store the lowering does not cover: a conversion, a target that is no definition, or
    /// an opcode of another kind.
    Store,
    /// FTEF-27.5: a statement of this opcode, which the target where it is written lacks. The
    /// checker is to report such a statement ("not valid for target") from its model of the
    /// emitted code, so that the body has an error before it is lowered; this gap is a
    /// construct whose check does not.
    Target(Op),
}

impl std::fmt::Display for Gap {
    /// The construct, as the build names what it does not compile.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frame => f.write_str(
                "a function's frame: an out parameter, a class's member function, or a \
                 parameter past the engine's slots of no known size",
            ),
            Self::Stmt(kind) => write!(f, "a statement of kind {kind:?}"),
            Self::Expr(kind) => write!(f, "an expression of kind {kind:?} whose value is read"),
            Self::Discarded(kind) => {
                write!(f, "an expression of kind {kind:?} whose value is discarded")
            }
            Self::Store => f.write_str("a store of a conversion, or to a target that is no name"),
            Self::Target(op) => write!(f, "the opcode {op:?}, which the target lacks"),
        }
    }
}

/// Why the lowering stopped: a construct it does not cover yet, or a tree it cannot lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// A construct not covered yet.
    Gap(Gap),
    /// A tree no construct has.
    Internal(Internal),
}

impl Stop {
    /// A gap reported as `gap`, the construct that holds it; a tree no construct has stays as
    /// it is.
    pub(super) const fn within(self, gap: Gap) -> Self {
        match self {
            Self::Gap(_) => Self::Gap(gap),
            Self::Internal(_) => self,
        }
    }
}

impl From<Internal> for Stop {
    fn from(internal: Internal) -> Self {
        Self::Internal(internal)
    }
}

impl From<Gap> for Stop {
    fn from(gap: Gap) -> Self {
        Self::Gap(gap)
    }
}

/// A part of a body lowered, or why the lowering stopped.
pub(super) type Lowered<T> = Result<T, Stop>;
