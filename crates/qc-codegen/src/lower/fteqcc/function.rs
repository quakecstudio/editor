// SPDX-License-Identifier: GPL-3.0-or-later

//! The function a body belongs to, as the lowering reads it.

use qc_sema::tree::Tree;
use qc_sema::{DefId, FunctionType, ModuleIndex};

use super::Fteqcc;
use super::gap::{Gap, Stop};
use crate::Internal;
use crate::lower::{Body, Recovery};

/// The function a body belongs to, as the lowering reads it.
pub(crate) struct Function<'i> {
    /// Its type.
    pub(crate) ty: &'i FunctionType,
    /// Its definition.
    pub(crate) def: DefId,
    /// The module it is in.
    pub(crate) index: &'i ModuleIndex,
    /// Where the body starts in its file: which of the function's bodies it is.
    pub(crate) start: usize,
    /// Which part of the function's code the body is (FTEF-15.5, GMQ-16.2).
    pub(crate) part: Part,
    /// Whether a part before it returned the `ret*` local, which the last part returns
    /// (FTE-18.10).
    pub(crate) ret_local: RetLocal,
}

/// Which part of its function's code a body is: the whole of it, or one of the bodies of a
/// function `accumulate` marks, which run one after another as one function (FTEF-15.5,
/// GMQ-16.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The function's only body.
    Whole,
    /// The first of several: it copies the parameters past the engine's slots.
    First,
    /// One between the first and the last.
    Middle,
    /// The last: the function's `DONE` follows it.
    Last,
}

impl Part {
    /// The part at `at` of `count` bodies.
    pub(crate) const fn of(at: usize, count: usize) -> Self {
        match (at, count) {
            (_, 0 | 1) => Self::Whole,
            (0, _) => Self::First,
            _ if at.saturating_add(1) == count => Self::Last,
            _ => Self::Middle,
        }
    }

    /// Whether the function's code starts with it, so it copies the parameters.
    pub(super) const fn opens(self) -> bool {
        matches!(self, Self::Whole | Self::First)
    }

    /// Whether the function's code ends with it, so its `DONE` follows it.
    pub(super) const fn closes(self) -> bool {
        matches!(self, Self::Whole | Self::Last)
    }
}

impl<'i> Function<'i> {
    /// The function `def` of type `ty` in `index`, whose body starting at `start` is the whole
    /// of its code.
    pub(crate) const fn whole(
        ty: &'i FunctionType,
        def: DefId,
        index: &'i ModuleIndex,
        start: usize,
    ) -> Self {
        Self {
            ty,
            def,
            index,
            start,
            part: Part::Whole,
            ret_local: RetLocal::Unused,
        }
    }

    /// The statements FTEQCC emits for the function's body whose typed tree is `tree`, each
    /// statement it cannot lower dealt with as `recovery` says; refused, the [`Gap`] of the
    /// first construct the lowering does not cover yet, or of an opcode the target lacks.
    pub(crate) fn fteqcc(
        &self,
        tree: &Tree,
        recovery: Recovery,
    ) -> Result<Result<Body, Gap>, Internal> {
        let mut lowering = Fteqcc {
            tree,
            function: self,
            body: Body::default(),
            returned: None,
            live: None,
            unfreed: None,
            not_of_return: None,
            copies: Vec::new(),
            switches: Vec::new(),
            loops: Vec::new(),
            ret_local: self.ret_local,
            this: self.this(),
            recovery,
            labels: Vec::new(),
            gotos: Vec::new(),
        };
        match lowering.body() {
            Ok(()) => Ok(lowering
                .invalid_opcode()
                .filter(|_| recovery == Recovery::Refuse)
                .map_or(Ok(lowering.body), |op| Err(Gap::Target(op)))),
            Err(Stop::Gap(gap)) => Ok(Err(gap)),
            Err(Stop::Internal(internal)) => Err(internal),
        }
    }

    /// FTEF-17.14: the global `self` a class's member function reads as `this`; `None` for
    /// any other function.
    pub(super) fn this(&self) -> Option<DefId> {
        self.index.def(self.def)?.member_of?;
        self.index
            .definitions()
            .find(|(_, def)| def.name == "self" && def.owner.is_none() && def.member_of.is_none())
            .map(|(id, _)| id)
    }

    /// The body's own parameters in order, each its local, as its definition names them: a
    /// prototype's type may name none (FTEF-32.38).
    pub(super) fn own_parameters(&self) -> &'i [DefId] {
        self.index.body_params(self.def, self.start)
    }
}

/// Whether a body returned its `ret*` local (FTE-18.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RetLocal {
    /// No bare `return` in a function that returns a value.
    #[default]
    Unused,
    /// A bare `return` returned it.
    Returned,
}
