// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_PR_ParseImmediateStatements, QCC_StoreSRefToRef

//! The statements FTEQCC emits for a body, lowered from its typed tree (ADR-0032).
//!
//! The lowering covers the constructs ported so far. A body with any other stops at a [`Gap`],
//! which the compiler reports as an internal error, until the lowering covers every construct
//! (L-109).

mod accessor;
mod address;
mod arguments;
mod array_functions;
mod assign;
mod call;
mod constants;
mod convert;
mod element;
mod emitted;
mod field;
mod flow;
mod frame;
mod function;
mod gap;
mod jumps;
mod locals;
mod logic;
mod opcodes;
mod operator;
mod packed;
mod pointer;
mod random;
mod recovery;
mod sizes;
mod state;
mod tree;
mod update;
mod value;
mod variadic;

use flow::{Case, Loop};
pub(crate) use function::{Function, Part, RetLocal};
pub use gap::Gap;
use gap::Lowered;
use sizes::VECTOR_WORDS;

use crate::ir::{BodyStatement, Immediate, ImmediateKind, Name};
use qc_progs::Op;
use qc_sema::tree::{Constant, Kind, Node, Stmt, Tree};
use qc_sema::{DefId, Etype, Type};

use crate::Internal;
use crate::lower::{Body, Recovery};

/// The slot an `ArraySet*` function takes its value in, after the index's.
const SETTER_VALUE_SLOT: usize = 1;

/// Whether an expression's value is read or discarded (`QCC_PR_DiscardExpression`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueUse {
    /// Read by what holds it.
    Read,
    /// Discarded, as a statement's expression.
    Discarded,
}

/// The lowering of one body.
struct Fteqcc<'t, 'f> {
    tree: &'t Tree,
    /// FTEF-17.14: in a class's member function, the global `self` that `this` is.
    this: Option<DefId>,
    function: &'f Function<'f>,
    body: Body,
    /// The words of a call's value still to be read from `RETURN`, which a later call
    /// overwrites (FTE-18.13).
    live: Option<u32>,
    /// The words of a call's value an operator read word by word and freed not, which the
    /// next statement copies out of `RETURN` (FTE-19.12, FTE-18.13).
    unfreed: Option<u32>,
    /// The words of the call's value the last `NOT_*`, of it or of a word of it, read: live
    /// again if a short `IF` drops the `NOT` (FTEF-34.16).
    not_of_return: Option<u32>,
    /// Each copy of a call's value out of `RETURN`, in order.
    copies: Vec<Name>,
    /// The loops the statement is in, the innermost last; a `switch` is one for its `break`s.
    loops: Vec<Loop>,
    /// The `case`s of each `switch` the statement is in, the innermost last (FTEF-16.16).
    switches: Vec<Vec<Case>>,
    /// Whether a bare `return` returned the `ret*` local, which the body returns once more
    /// before its `DONE` (FTE-18.10).
    ret_local: RetLocal,
    /// What it does with a statement it cannot lower.
    recovery: Recovery,
    /// Each label read, by its name, and the statement it stands at, in order (FTEF-18.23).
    labels: Vec<(String, u32)>,
    /// Each `goto` read, the jump and the label it names, set once the body is read.
    gotos: Vec<(usize, String)>,
}

impl Fteqcc<'_, '_> {
    /// `QCC_PR_ParseImmediateStatements`: the body's statements, then its `DONE` (QC-13.7).
    fn body(&mut self) -> Lowered<()> {
        let part = self.function.part;
        if part.opens() {
            self.extra_parameters()?;
            self.arg_count()?;
            if self.function.ty.variadic {
                self.variadic_prologue();
            }
        }
        for &id in self.tree.statements() {
            let node = self.node(id)?;
            if node.kind == Kind::Stmt(Stmt::State) {
                self.state(node)?;
            } else {
                self.statement(node)?;
            }
        }
        self.land_gotos()?;
        // FTEF-15.5, GMQ-16.2: the next part runs on from this one, and the function's end
        // follows its last.
        if !part.closes() {
            return Ok(());
        }
        // FTEF-32.24: `QCC_PR_FinaliseFunction` writes the out parameters back before the
        // `ret*` local's `RETURN`, or else before the `DONE` of a body whose last statement is
        // neither a `RETURN` nor a `DONE` (`needsdone`).
        let ended = self
            .body
            .statements
            .last()
            .is_some_and(|last| matches!(last.op, Op::Return | Op::Done));
        if self.ret_local == RetLocal::Returned || !ended {
            self.return_outs()?;
        }
        if self.ret_local == RetLocal::Returned {
            self.push(BodyStatement {
                a: Some(Name::RetLocal),
                ..BodyStatement::bare(Op::Return)
            });
        }
        self.push(BodyStatement::bare(Op::Done));
        Ok(())
    }

    /// `QCC_PR_ParseStatement`: the statements of `node`, each recorded at its start.
    fn statement_of(&mut self, node: &Node) -> Lowered<()> {
        // A value the statement before left is discarded with it (FTE-18.13).
        self.live = None;
        let at = self.next();
        self.body.origins.push((at, node.span.start));
        // One the statement before read word by word and freed not is copied out of `RETURN`
        // by this statement's `QCC_ClobberDef(NULL)`.
        if let Some(words) = self.unfreed.take() {
            self.push(BodyStatement {
                a: Some(Name::Return),
                b: Some(Name::Made(at)),
                ..BodyStatement::bare(if words == VECTOR_WORDS {
                    Op::StoreV
                } else {
                    Op::StoreF
                })
            });
        }
        let Kind::Stmt(stmt) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        match stmt {
            Stmt::Block => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.statement(child)?;
                }
            }
            Stmt::Empty | Stmt::Using | Stmt::Extern => {}
            // `QCC_PR_DiscardExpression`: the value is discarded, never read.
            Stmt::Expr => {
                let expr = self.only_child(node)?;
                self.discarded(expr)?;
            }
            // FTEF-34.1: `return;` from a function of no value is `RETURN` of nothing.
            // FTEF-32.24: the out parameters are written back before any `RETURN`.
            Stmt::Return if node.children.is_empty() && self.returns_void() => {
                self.return_outs()?;
                self.push(BodyStatement::bare(Op::Return));
            }
            // FTE-18.10: a bare `return` in a function that returns a value returns its `ret*`
            // local.
            Stmt::Return if node.children.is_empty() => {
                if self.function.ty.ret == Type::Unknown {
                    return Err(Gap::Stmt(stmt).into());
                }
                self.return_outs()?;
                self.push(BodyStatement {
                    a: Some(Name::RetLocal),
                    ..BodyStatement::bare(Op::Return)
                });
                self.ret_local = RetLocal::Returned;
            }
            // FTEF-34.1: `return e;` is `RETURN` of its value, as it is when its basic type is
            // the function's or the function returns `void`, else cast to the function's type.
            // FTEF-21.28: a null is returned as the zero of a vector, or of a float.
            Stmt::Return if node.typed.opcode == Some(Op::Return) => {
                let gap = Gap::Stmt(stmt);
                let value = self.only_child(node)?;
                let ret = &self.function.ty.ret;
                let null = value.typed.constant.is_some_and(Constant::null);
                let to = self.function.index.etype(ret).ok_or(gap)?;
                let returns_void = self.returns_void();
                let mut returned = self.value(value)?;
                if !null && !returns_void {
                    returned = self.converted(node, value, returned, to, gap)?.0;
                }
                if null {
                    let kind = if to == Etype::Vector {
                        ImmediateKind::Vector
                    } else {
                        ImmediateKind::Float
                    };
                    returned = Name::Immediate(Immediate {
                        kind,
                        words: [0, 0, 0],
                    });
                }
                self.return_outs()?;
                self.push(BodyStatement {
                    a: Some(returned),
                    ..BodyStatement::bare(Op::Return)
                });
            }
            Stmt::ReturnSet => self.return_set(node)?,
            // FTEF-35.8: `exit;` is a `DONE`, the out parameters written back first.
            Stmt::Exit => {
                self.return_outs()?;
                self.push(BodyStatement::bare(Op::Done));
            }
            // FTEF-35.8: `loop s` is `s`, then a `GOTO` back to it; a `break` leaves the loop
            // and a `continue` goes to its top.
            Stmt::Loop => {
                let top = self.next();
                self.loops.push(Loop::default());
                self.statement(self.only_child(node)?)?;
                let back = self.jump(Op::Goto, None);
                self.target(back, top);
                self.close_loop(top)?;
            }
            // FTEF-20.5: `state [frame, next];` generates what a body's state header does.
            Stmt::State => self.state(node)?,
            Stmt::Thinktime => self.thinktime(node)?,
            Stmt::If(test) => self.if_stmt(node, test)?,
            Stmt::While(outcome) => self.while_stmt(node, outcome)?,
            Stmt::Do(outcome) => self.do_stmt(node, outcome)?,
            Stmt::For => self.for_stmt(node)?,
            // FTEF-34.3: `break` and `continue` are `GOTO`s out of the loop and to its test.
            Stmt::Break | Stmt::Continue => {
                let at = self.jump(Op::Goto, None);
                let inner = self.loops.last_mut().ok_or(Gap::Stmt(stmt))?;
                if stmt == Stmt::Break {
                    inner.breaks.push(at);
                } else {
                    inner.continues.push(at);
                }
            }
            Stmt::Local => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.local(child)?;
                }
            }
            Stmt::Switch => self.switch(node)?,
            Stmt::Case => {
                // A case's value is read where its label stands, its strings numbered there.
                let at = self.next();
                let names = node
                    .children
                    .iter()
                    .map(|&id| self.value(self.node(id)?))
                    .collect::<Result<Vec<_>, _>>()?;
                let cases = self.switches.last_mut().ok_or(Gap::Stmt(stmt))?;
                cases.push(Case {
                    values: node.children.clone(),
                    names,
                    op: node.typed.opcode,
                    at,
                });
            }
            // FTEF-18.23: a label stands at the next statement; the first of a name is kept,
            // a later one being "Duplicate label".
            Stmt::Label => {
                let name = self.tree.label(node).ok_or(Gap::Stmt(stmt))?;
                let at = self.next();
                self.labels.push((name.to_owned(), at));
            }
            // FTEF-18.23, GMQ-19.1: `goto name;` is a `GOTO` to the label, which may stand after
            // it.
            Stmt::Goto => match node.children.as_slice() {
                [target] => self.computed_goto(self.node(*target)?)?,
                _ => {
                    let name = self.tree.label(node).ok_or(Gap::Stmt(stmt))?;
                    let at = self.jump(Op::Goto, None);
                    self.gotos.push((at, name.to_owned()));
                }
            },
            Stmt::Return | Stmt::Asm => {
                return Err(Gap::Stmt(stmt).into());
            }
        }
        self.live = None;
        Ok(())
    }
}
