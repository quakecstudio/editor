// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_PR_ParseFunctionBody, QCC_StoreToRef

//! The statements FTEQCC emits for a body, lowered from its typed tree (ADR-0032).
//!
//! The lowering covers the constructs ported so far. A body with any other stops at a [`Gap`],
//! and its statements are still the ones the checker generated, until the lowering covers every
//! construct (L-109).

use qc_progs::Op;
use qc_sema::ir::{BodyStatement, Immediate, ImmediateKind, Name, StringIndex};
use qc_sema::tree::{BinaryOp, ConstType, Expr, Kind, Node, NodeId, Stmt, Tree};
use qc_sema::ty::Passing;
use qc_sema::{DefId, FunctionType, ModuleIndex, SimpleType, Type};

use super::Body;
use crate::Internal;

/// The parameter slots the engine copies a call's arguments to (FTEF-32.26); a parameter past
/// them is copied by the body's first statements.
const ENGINE_SLOTS: usize = 8;

/// The function a body belongs to, as the lowering reads it.
pub(crate) struct Function<'i> {
    /// Its type.
    pub(crate) ty: &'i FunctionType,
    /// Its definition.
    pub(crate) def: DefId,
    /// The module it is in.
    pub(crate) index: &'i ModuleIndex,
}

/// What the lowering does not cover yet, which stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// The function's frame: a `__va_list` prologue, a parameter past the engine's slots, an
    /// out parameter or a class's member function.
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
}

/// Why the lowering stopped: a construct it does not cover yet, or a tree it cannot lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// A construct not covered yet.
    Gap(Gap),
    /// A tree no construct has.
    Internal(Internal),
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
type Lowered<T> = Result<T, Stop>;

impl Function<'_> {
    /// The statements FTEQCC emits for the function's body whose typed tree is `tree`, or the
    /// [`Gap`] of the first construct the lowering does not cover yet.
    pub(crate) fn fteqcc(&self, tree: &Tree) -> Result<Result<Body, Gap>, Internal> {
        let mut lowering = Fteqcc {
            tree,
            function: self,
            body: Body::default(),
        };
        match lowering.body() {
            Ok(()) => Ok(Ok(lowering.body)),
            Err(Stop::Gap(gap)) => Ok(Err(gap)),
            Err(Stop::Internal(internal)) => Err(internal),
        }
    }

    /// Whether the lowering covers the frame of the function's body: no `__va_list` prologue
    /// (FTE-18.6), no parameter past the engine's slots (FTEF-32.26), no out parameter stored
    /// back where it returns (FTEF-32.24), and no class's member function, which reads `self`
    /// as its `this` (FTEF-17.14).
    fn frame_covered(&self) -> bool {
        let ty = self.ty;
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
        let member = self
            .index
            .def(self.def)
            .is_none_or(|def| def.member_of.is_some());
        !ty.variadic && simple && ins && !member && ty.params.len() <= ENGINE_SLOTS
    }
}

/// The lowering of one body.
struct Fteqcc<'t, 'f> {
    tree: &'t Tree,
    function: &'f Function<'f>,
    body: Body,
}

impl<'t> Fteqcc<'t, '_> {
    /// `QCC_PR_ParseFunctionBody`: the body's statements, then its `DONE` (QC-13.7).
    fn body(&mut self) -> Lowered<()> {
        if !self.function.frame_covered() {
            return Err(Gap::Frame.into());
        }
        for &id in self.tree.statements() {
            let node = self.node(id)?;
            if node.kind == Kind::Stmt(Stmt::State) {
                self.state(node)?;
            } else {
                self.statement(node)?;
            }
        }
        self.push(BodyStatement::bare(Op::Done));
        Ok(())
    }

    /// FTEF-18.3: the state header `[frame, think]`, `OP_STATE` of the frame and the think
    /// function where the target's frame rate needs no other statements.
    fn state(&mut self, node: &Node) -> Lowered<()> {
        let (Some(Op::State), [frame, think]) = (node.typed.opcode, node.children.as_slice())
        else {
            return Err(Gap::Stmt(Stmt::State).into());
        };
        let (frame, think) = (self.node(*frame)?, self.node(*think)?);
        let frame = self.operand(frame)?;
        let think = self.operand(think)?;
        self.push(BodyStatement {
            a: Some(frame),
            b: Some(think),
            ..BodyStatement::bare(Op::State)
        });
        Ok(())
    }

    /// The node `id` of the tree.
    fn node(&self, id: NodeId) -> Result<&'t Node, Internal> {
        self.tree.node(id).ok_or(Internal::Unlowered)
    }

    /// The only child of `node`.
    fn only_child(&self, node: &Node) -> Result<&'t Node, Internal> {
        match node.children.as_slice() {
            [child] => self.node(*child),
            _ => Err(Internal::Unlowered),
        }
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
    fn statement(&mut self, node: &Node) -> Lowered<()> {
        let at = self.next();
        self.body.origins.push((at, node.span.start));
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
            Stmt::Return if node.children.is_empty() && self.returns_void() => {
                self.push(BodyStatement::bare(Op::Return));
            }
            Stmt::Return
            | Stmt::Case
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
            | Stmt::Asm => return Err(Gap::Stmt(stmt).into()),
        }
        Ok(())
    }

    /// An expression whose value is discarded: an assignment's store.
    fn discarded(&mut self, node: &Node) -> Lowered<()> {
        match node.kind {
            Kind::Expr(Expr::Assign(BinaryOp::Assign)) => self.assign(node).map(drop),
            Kind::Expr(Expr::Call) => self.call(node).map(drop),
            Kind::Expr(expr) => Err(Gap::Discarded(expr).into()),
            Kind::Stmt(_) | Kind::Local(_) => Err(Internal::Unlowered.into()),
        }
    }

    /// FTEF-29.13: `a = b`, the `OP_STORE_*` the check chose of the value to a definition of its
    /// type; the assignment's value is the value stored.
    fn assign(&mut self, node: &Node) -> Lowered<Name> {
        let [target, value] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (target, value) = (self.node(*target)?, self.node(*value)?);
        let store = node
            .typed
            .opcode
            .filter(|&op| plain_store(op))
            .ok_or(Gap::Store)?;
        // A value of another type than the target's is converted first (FTEF-29.21).
        if target.typed.ty.is_none() || target.typed.ty != value.typed.ty {
            return Err(Gap::Store.into());
        }
        let target = self.place(target)?;
        let value = self.operand(value)?;
        self.push(BodyStatement {
            a: Some(value),
            b: Some(target),
            ..BodyStatement::bare(store)
        });
        Ok(value)
    }

    /// FTEF-32.27: a call of a function by its name, each argument of its parameter's type
    /// stored to its slot by its size, then `OP_CALLn` of the function; the call's value is in
    /// `RETURN`. A parameter with a default, an out parameter, a variadic function and a
    /// target that passes arguments as the call's operands (FTEF-32.19) are not covered yet.
    fn call(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Discarded(Expr::Call);
        let [callee, args @ ..] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let callee = self.node(*callee)?;
        let (Kind::Expr(Expr::Name), Some(Type::Function(function))) =
            (callee.kind, &callee.typed.ty)
        else {
            return Err(gap.into());
        };
        let plain = function.labels.0.iter().all(|label| {
            label.passing == Passing::In && !label.optional && label.default.is_none()
        });
        let op = node.typed.opcode.ok_or(gap)?;
        if function.variadic
            || !plain
            || function.params.len() != args.len()
            || Op::CALLS.get(args.len()) != Some(&op)
        {
            return Err(gap.into());
        }
        let callee = self.place(callee).map_err(|_| gap)?;
        let mut stores = Vec::with_capacity(args.len());
        for (slot, (&arg, param)) in args.iter().zip(&function.params).enumerate() {
            let arg = self.node(arg)?;
            // An argument of another type is converted first (FTEF-29.21).
            if arg.typed.ty.as_ref() != Some(param) {
                return Err(gap.into());
            }
            let store = match param {
                Type::Simple(SimpleType::Vector) => Op::StoreV,
                Type::Simple(SimpleType::Float | SimpleType::String | SimpleType::Entity)
                | Type::Field(_)
                | Type::Function(_) => Op::StoreF,
                _ => return Err(gap.into()),
            };
            let value = self.operand(arg).map_err(|_| gap)?;
            let slot = u8::try_from(slot).map_err(|_| Internal::TooLarge)?;
            stores.push(BodyStatement {
                a: Some(value),
                b: Some(Name::Parameter(slot)),
                ..BodyStatement::bare(store)
            });
        }
        for store in stores {
            self.push(store);
        }
        self.push(BodyStatement {
            a: Some(callee),
            ..BodyStatement::bare(op)
        });
        Ok(Name::Return)
    }

    /// A definition a store names: a name of a definition that is no array.
    fn place(&self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Name) => {
                let def = node.typed.def.ok_or(Gap::Store)?;
                if self.function.index.array_len(def).is_some() {
                    return Err(Gap::Store.into());
                }
                Ok(Name::Def(def, 0))
            }
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.place(inner)
            }
            _ => Err(Gap::Store.into()),
        }
    }

    /// What an operand that needs no statement names: a definition, or a literal's immediate
    /// or string.
    fn operand(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        match expr {
            Expr::Name => self.place(node).map_err(|_| Gap::Expr(expr).into()),
            Expr::Literal => self.literal(node),
            Expr::Paren => {
                let inner = self.only_child(node)?;
                self.operand(inner)
            }
            _ => Err(Gap::Expr(expr).into()),
        }
    }

    /// A literal's immediate, or its string's bytes, which the writer places.
    fn literal(&mut self, node: &Node) -> Lowered<Name> {
        if let Some(bytes) = &node.typed.string {
            let index = u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
            self.body.strings.push(bytes.clone());
            return Ok(Name::String(StringIndex::new(index)));
        }
        let constant = node.typed.constant.ok_or(Gap::Expr(Expr::Literal))?;
        let kind = match constant.const_type() {
            ConstType::Float => ImmediateKind::Float,
            ConstType::Vector => ImmediateKind::Vector,
            ConstType::Integer => ImmediateKind::Integer,
            ConstType::Uint => ImmediateKind::Uint,
            ConstType::Int64 => ImmediateKind::Int64,
            ConstType::Uint64 => ImmediateKind::Uint64,
            ConstType::Double => ImmediateKind::Double,
            ConstType::String => return Err(Gap::Expr(Expr::Literal).into()),
        };
        Ok(Name::Immediate(Immediate {
            kind,
            words: constant.words(),
        }))
    }

    /// Whether the function returns no value.
    fn returns_void(&self) -> bool {
        self.function.ty.ret == Type::Simple(SimpleType::Void)
    }
}

/// Whether `op` is a store of one value to a definition of its type, with no conversion.
const fn plain_store(op: Op) -> bool {
    matches!(
        op,
        Op::StoreF | Op::StoreV | Op::StoreS | Op::StoreEnt | Op::StoreFld | Op::StoreFnc
    )
}
