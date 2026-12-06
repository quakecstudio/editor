// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_PR_ParseFunctionBody

//! The statements FTEQCC emits for a body, lowered from its typed tree (ADR-0032).
//!
//! The lowering covers the constructs ported so far. A body with any other answers `None`, and
//! its statements are still the ones the checker generated, until the lowering covers every
//! construct (L-109).

use qc_progs::Op;
use qc_sema::ir::BodyStatement;
use qc_sema::tree::{Kind, Node, NodeId, Stmt, Tree};
use qc_sema::ty::Passing;
use qc_sema::{FunctionType, SimpleType, Type};

use super::Body;
use crate::Internal;

/// The parameter slots the engine copies a call's arguments to (FTEF-32.26); a parameter past
/// them is copied by the body's first statements.
const ENGINE_SLOTS: usize = 8;

/// The function a body belongs to, as the lowering reads it.
pub(crate) struct Function<'i> {
    /// Its type.
    pub(crate) ty: &'i FunctionType,
}

impl Function<'_> {
    /// The statements FTEQCC emits for the function's body whose typed tree is `tree`; `None`
    /// for a body with a construct the lowering does not cover yet.
    pub(crate) fn fteqcc(&self, tree: &Tree) -> Result<Option<Body>, Internal> {
        if !Fteqcc::frame_covered(self) {
            return Ok(None);
        }
        let mut lowering = Fteqcc {
            tree,
            function: self,
            body: Body::default(),
        };
        for &id in tree.statements() {
            let node = lowering.node(id)?;
            if lowering.statement(node)?.is_none() {
                return Ok(None);
            }
        }
        // QC-13.7: the body ends with `DONE`.
        lowering.push(BodyStatement::bare(Op::Done));
        Ok(Some(lowering.body))
    }
}

/// The lowering of one body.
struct Fteqcc<'t, 'f> {
    tree: &'t Tree,
    function: &'f Function<'f>,
    body: Body,
}

/// A construct lowered, `None` when the lowering does not cover it yet.
type Covered = Result<Option<()>, Internal>;

impl<'t> Fteqcc<'t, '_> {
    /// Whether the lowering covers the frame of `function`'s body: no `__va_list` prologue
    /// (FTE-18.6), no parameter past the engine's slots (FTEF-32.26) and no out parameter
    /// stored back where it returns (FTEF-32.24).
    fn frame_covered(function: &Function<'_>) -> bool {
        let ty = function.ty;
        let simple = ty.params.iter().all(|param| {
            matches!(
                param,
                Type::Simple(
                    SimpleType::Float
                        | SimpleType::Vector
                        | SimpleType::String
                        | SimpleType::Entity
                ) | Type::Field(_)
                    | Type::Function(_)
            )
        });
        let ins = ty.labels.0.iter().all(|label| label.passing == Passing::In);
        !ty.variadic && simple && ins && ty.params.len() <= ENGINE_SLOTS
    }

    /// The node `id` of the tree.
    fn node(&self, id: NodeId) -> Result<&'t Node, Internal> {
        self.tree.node(id).ok_or(Internal::Unlowered)
    }

    /// The index the next statement takes.
    fn next(&self) -> u32 {
        u32::try_from(self.body.statements.len()).unwrap_or(u32::MAX)
    }

    /// Emits `statement`.
    fn push(&mut self, statement: BodyStatement) {
        self.body.statements.push(statement);
    }

    /// `QCC_PR_ParseStatement`: the statements of `node`, each recorded at its start.
    fn statement(&mut self, node: &Node) -> Covered {
        let at = self.next();
        self.body.origins.push((at, node.span.start));
        let Kind::Stmt(stmt) = node.kind else {
            return Err(Internal::Unlowered);
        };
        match stmt {
            Stmt::Block => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    if self.statement(child)?.is_none() {
                        return Ok(None);
                    }
                }
            }
            Stmt::Empty | Stmt::Using | Stmt::Extern => {}
            // FTEF-34.1: `return;` from a function of no value is `RETURN` of nothing.
            Stmt::Return if node.children.is_empty() && self.returns_void() => {
                self.push(BodyStatement::bare(Op::Return));
            }
            Stmt::Return
            | Stmt::Case
            | Stmt::Expr
            | Stmt::If
            | Stmt::While
            | Stmt::Do
            | Stmt::Loop
            | Stmt::For
            | Stmt::Switch
            | Stmt::Local
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Label
            | Stmt::Goto
            | Stmt::Exit
            | Stmt::State
            | Stmt::Thinktime
            | Stmt::Asm => return Ok(None),
        }
        Ok(Some(()))
    }

    /// Whether the function returns no value.
    fn returns_void(&self) -> bool {
        self.function.ty.ret == Type::Simple(SimpleType::Void)
    }
}
