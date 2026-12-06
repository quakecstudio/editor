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
use qc_sema::{DefId, Folded, FunctionType, ModuleIndex, SimpleType, Type, fold};
use qc_syntax::c_scalar::CScalar;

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
            Stmt::If => self.if_stmt(node)?,
            Stmt::Return
            | Stmt::Case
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

    /// FTEF-34.2: `if (c) a; else b;`, the jump the check chose past `a` when `c` does not
    /// hold, and a `GOTO` past `b` after `a`. A condition read through other statements, as a
    /// `NOT` the jump drops or a constant, is not covered yet.
    fn if_stmt(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::If);
        let op = node.typed.opcode.ok_or(gap)?;
        let (condition, then, otherwise) = match node.children.as_slice() {
            [condition, then] => (*condition, *then, None),
            [condition, then, otherwise] => (*condition, *then, Some(*otherwise)),
            _ => return Err(gap.into()),
        };
        let tested = self.value(self.node(condition)?)?;
        let test = self.jump(op, Some(tested));
        self.statement(self.node(then)?)?;
        let Some(otherwise) = otherwise else {
            self.land(test);
            return Ok(());
        };
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        self.statement(self.node(otherwise)?)?;
        self.land(skip);
        Ok(())
    }

    /// Emits the jump `op`, of `tested` if it is conditional, its target to be set by
    /// [`Fteqcc::land`]; its index.
    fn jump(&mut self, op: Op, tested: Option<Name>) -> usize {
        let at = self.body.statements.len();
        self.push(BodyStatement {
            a: tested,
            ..BodyStatement::bare(op)
        });
        at
    }

    /// Sets the target of the jump at `at` to the next statement.
    fn land(&mut self, at: usize) {
        let next = Some(Name::Jump(self.next()));
        if let Some(jump) = self.body.statements.get_mut(at) {
            if jump.op == Op::Goto {
                jump.a = next;
            } else {
                jump.b = next;
            }
        }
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
        // A value of another type than the target's is converted first (FTEF-29.21); a truth
        // value is a float's.
        let (Some(to), Some(from)) = (&target.typed.ty, &value.typed.ty) else {
            return Err(Gap::Store.into());
        };
        let truth = matches!(from.fteqcc_scalar(), Some(CScalar::BFloat))
            && *to == Type::Simple(SimpleType::Float);
        if to != from && !truth {
            return Err(Gap::Store.into());
        }
        if target.kind == Kind::Expr(Expr::Member) {
            return self.field_store(target, value, store);
        }
        let target = self.place(target)?;
        let value = self.value(value)?;
        // `opt_assignments`: a value the statement before made is made in the target instead.
        if let Some(made) = self.made_last(value) {
            made.c = Some(target);
            return Ok(target);
        }
        self.push(BodyStatement {
            a: Some(value),
            b: Some(target),
            ..BodyStatement::bare(store)
        });
        Ok(value)
    }

    /// FTEF-29.13: `e.f = v`, the value, then `ADDRESS` of the entity's field and the
    /// `OP_STOREP_*` through it of the store the check chose. An entity read through other
    /// statements is not covered yet.
    fn field_store(&mut self, target: &Node, value: &Node, store: Op) -> Lowered<Name> {
        let base = self.only_child(target)?;
        let def = target.typed.def.ok_or(Gap::Store)?;
        let field = self.function.index.def(def).ok_or(Gap::Store)?;
        let held = matches!(
            (&field.ty, &target.typed.ty),
            (Type::Field(held), Some(ty)) if **held == *ty
        );
        let entity = base.typed.ty == Some(Type::Simple(SimpleType::Entity));
        if !held || !entity || base.kind != Kind::Expr(Expr::Name) {
            return Err(Gap::Store.into());
        }
        let through = match store {
            Op::StoreF => Op::StorepF,
            Op::StoreV => Op::StorepV,
            Op::StoreS => Op::StorepS,
            Op::StoreEnt => Op::StorepEnt,
            Op::StoreFld => Op::StorepFld,
            Op::StoreFnc => Op::StorepFnc,
            _ => return Err(Gap::Store.into()),
        };
        let value = self.value(value)?;
        let entity = self.operand(base)?;
        let address = self.made(Op::Address, entity, Name::Def(def, 0));
        self.push(BodyStatement {
            a: Some(value),
            b: Some(address),
            ..BodyStatement::bare(through)
        });
        Ok(value)
    }

    /// The last statement, when it made `value`, a temporary.
    fn made_last(&mut self, value: Name) -> Option<&mut BodyStatement> {
        let last = self.body.statements.len().checked_sub(1)?;
        let made = Name::Made(u32::try_from(last).ok()?);
        let statement = self.body.statements.get_mut(last)?;
        (value == made && statement.c == Some(made)).then_some(statement)
    }

    /// What a value names once the statements that make it are emitted: an operand, a binary
    /// operator's temporary or a field's load.
    fn value(&mut self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Binary(Some(_))) => self.binary(node),
            Kind::Expr(Expr::Member) => self.member(node),
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.value(inner)
            }
            _ => self.operand(node),
        }
    }

    /// FTEF-23.4: a binary operator, the opcode the check chose of its operands, each of the
    /// opcode's own type, into a temporary. Operands of other types, which are converted first,
    /// and constants, which fold, are not covered yet.
    fn binary(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        let gap = Gap::Expr(expr);
        let [lhs, rhs] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (lhs, rhs) = (self.node(*lhs)?, self.node(*rhs)?);
        let op = node.typed.opcode.ok_or(gap)?;
        let (a, b) = operand_types(op).ok_or(gap)?;
        let simple = |node: &Node, ty: SimpleType| node.typed.ty == Some(Type::Simple(ty));
        if !simple(lhs, a) || !simple(rhs, b) {
            return Err(gap.into());
        }
        // FTEF-26.2: an operand a constant leaves unchanged is the value, with no statement; a
        // constant folded is not covered yet. The warnings folding gives are the check's.
        let (lhs_constant, rhs_constant) = (lhs.typed.constant, rhs.typed.constant);
        match fold(op, lhs_constant, rhs_constant, &mut Vec::new()) {
            Some(Folded::Left) => self.value(lhs),
            Some(Folded::Right) => self.value(rhs),
            Some(Folded::Constant(_)) => Err(gap.into()),
            None => {
                let lhs = self.value(lhs)?;
                let rhs = self.value(rhs)?;
                Ok(self.made(op, lhs, rhs))
            }
        }
    }

    /// FTEF-24.2: `e.f`, the field `f` of the entity `e` loaded by its type into a temporary.
    fn member(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Member);
        let base = self.only_child(node)?;
        let (Some(def), Some(ty)) = (node.typed.def, &node.typed.ty) else {
            return Err(gap.into());
        };
        let field = self.function.index.def(def).ok_or(gap)?;
        let held = matches!(&field.ty, Type::Field(held) if **held == *ty);
        let load = match ty {
            Type::Simple(SimpleType::Float) => Op::LoadF,
            Type::Simple(SimpleType::Vector) => Op::LoadV,
            Type::Simple(SimpleType::String) => Op::LoadS,
            Type::Simple(SimpleType::Entity) => Op::LoadEnt,
            _ => return Err(gap.into()),
        };
        if !held || base.typed.ty != Some(Type::Simple(SimpleType::Entity)) {
            return Err(gap.into());
        }
        let entity = self.value(base)?;
        Ok(self.made(load, entity, Name::Def(def, 0)))
    }

    /// Emits `op` of `a` and `b` into a temporary, which it names.
    fn made(&mut self, op: Op, a: Name, b: Name) -> Name {
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(a),
            b: Some(b),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        made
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
            // A field read as an argument is loaded to its slot (FTE-18.11).
            if arg.kind == Kind::Expr(Expr::Member) {
                return Err(gap.into());
            }
            let value = self.value(arg)?;
            let slot = u8::try_from(slot).map_err(|_| Internal::TooLarge)?;
            stores.push((value, slot, store));
        }
        // FTE-18.12: only the first store can fold, into the statement that made its value.
        let mut first = true;
        for (value, slot, store) in stores {
            let to = Some(Name::Parameter(slot));
            if first && let Some(made) = self.made_last(value) {
                made.c = to;
            } else {
                self.push(BodyStatement {
                    a: Some(value),
                    b: to,
                    ..BodyStatement::bare(store)
                });
            }
            first = false;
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

/// The operand types of the binary operator `op`, where the lowering covers it.
const fn operand_types(op: Op) -> Option<(SimpleType, SimpleType)> {
    use SimpleType::{Entity, Float, String, Vector};
    Some(match op {
        Op::AddF
        | Op::SubF
        | Op::MulF
        | Op::DivF
        | Op::BitandF
        | Op::BitorF
        | Op::EqF
        | Op::NeF
        | Op::LeF
        | Op::GeF
        | Op::LtF
        | Op::GtF => (Float, Float),
        Op::AddV | Op::SubV | Op::MulV | Op::EqV | Op::NeV => (Vector, Vector),
        Op::MulFv => (Float, Vector),
        Op::MulVf => (Vector, Float),
        Op::EqS | Op::NeS => (String, String),
        Op::EqE | Op::NeE => (Entity, Entity),
        _ => return None,
    })
}

/// Whether `op` is a store of one value to a definition of its type, with no conversion.
const fn plain_store(op: Op) -> bool {
    matches!(
        op,
        Op::StoreF | Op::StoreV | Op::StoreS | Op::StoreEnt | Op::StoreFld | Op::StoreFnc
    )
}
