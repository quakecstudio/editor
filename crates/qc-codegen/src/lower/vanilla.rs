// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_Expression, PR_Term, PR_ParseFunctionCall, PR_ParseStatement

//! The statements id's `qcc` emits for a body, lowered from its typed tree (QC-13 to QC-18):
//! each operator its opcode's one statement into a new temporary, each argument stored to its
//! parameter slot as it is read, and the jumps of `if`, `while` and `do`.

use crate::ir::{BodyStatement, Effect, Immediate, ImmediateKind, Name, StringIndex};
use qc_progs::Op;
use qc_sema::tree::{BinaryOp, ConstType, Expr, Init, Kind, Node, NodeId, Stmt, Tree};
use qc_sema::{SimpleType, Type};

use super::{Body, Recovery};
use crate::Internal;

/// QC-13 to QC-18: the statements id's `qcc` emits for the body whose typed tree is `tree`,
/// each statement it cannot lower dealt with as `recovery` says; refused,
/// [`Internal::Unwritable`] for a construct `qcc` has no statements of.
pub(crate) fn vanilla(tree: &Tree, recovery: Recovery) -> Result<Body, Internal> {
    let mut lowering = Vanilla {
        tree,
        body: Body::default(),
        recovery,
    };
    for &id in tree.statements() {
        let node = lowering.node(id)?;
        if node.kind == Kind::Stmt(Stmt::State) {
            lowering.state(node)?;
        } else {
            lowering.statement(node)?;
        }
    }
    // QC-13.7: the body ends with `DONE`.
    lowering.push(Op::Done, [None, None, None]);
    Ok(lowering.body)
}

/// The lowering of one body.
struct Vanilla<'t> {
    tree: &'t Tree,
    body: Body,
    /// What it does with a statement it cannot lower.
    recovery: Recovery,
}

impl<'t> Vanilla<'t> {
    /// The node `id` of the tree.
    fn node(&self, id: NodeId) -> Result<&'t Node, Internal> {
        self.tree.node(id).ok_or(Internal::Unlowered)
    }

    /// The child `at` of `node`.
    fn child(&self, node: &Node, at: usize) -> Result<&'t Node, Internal> {
        node.children
            .get(at)
            .ok_or(Internal::Unlowered)
            .and_then(|&id| self.node(id))
    }

    /// The index the next statement takes.
    fn next(&self) -> u32 {
        u32::try_from(self.body.statements.len()).unwrap_or(u32::MAX)
    }

    /// Emits `op` of the operands; its index.
    fn push(&mut self, op: Op, [a, b, c]: [Option<Name>; 3]) -> u32 {
        let at = self.next();
        self.body.statements.push(BodyStatement { op, a, b, c });
        at
    }

    /// Emits `op` of `a` and `b` into a new temporary (QC-21.5), which it names.
    fn made(&mut self, op: Op, a: Name, b: Option<Name>) -> Name {
        let made = Name::Made(self.next());
        self.push(op, [Some(a), b, Some(made)]);
        made
    }

    /// Points operand `slot` of the jump at `jump` at the next statement.
    fn target(&mut self, jump: u32, slot: Slot) {
        let next = Some(Name::Jump(self.next()));
        let statement = usize::try_from(jump)
            .ok()
            .and_then(|at| self.body.statements.get_mut(at));
        if let Some(statement) = statement {
            match slot {
                Slot::A => statement.a = next,
                Slot::B => statement.b = next,
            }
        }
    }

    /// QC-13.6: `STATE` of the frame number and the think function, the body's first.
    fn state(&mut self, node: &Node) -> Result<(), Internal> {
        let mut frame = None;
        let mut think = None;
        for &id in &node.children {
            let child = self.node(id)?;
            match child.kind {
                Kind::Expr(Expr::Literal) => frame = Some(self.literal(child)?),
                Kind::Expr(Expr::Name) => think = Some(self.name(child)?),
                _ => return Err(Internal::Unlowered),
            }
        }
        self.push(Op::State, [frame, think, None]);
        Ok(())
    }

    /// [`Self::statement_of`] `node`; one it cannot lower is left out when its recovery says
    /// so, what it made of it dropped.
    fn statement(&mut self, node: &Node) -> Result<(), Internal> {
        let mark = self.body.mark();
        match self.statement_of(node) {
            Err(_) if self.recovery == Recovery::LeaveOut => {
                self.body.rewind(mark);
                Ok(())
            }
            lowered => lowered,
        }
    }

    /// `PR_ParseStatement`: an `if`'s `IFNOT` past its branch, and a `GOTO` past an `else`; a
    /// `while`'s test, `IFNOT` past the loop and `GOTO` back; a `do`'s `IF` back; a `return`'s
    /// `RETURN` (QC-14.3 to QC-14.6).
    fn statement_of(&mut self, node: &Node) -> Result<(), Internal> {
        let at = self.next();
        self.body.origins.push((at, node.span.start));
        let Kind::Stmt(stmt) = node.kind else {
            return Err(Internal::Unlowered);
        };
        match stmt {
            Stmt::Block => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.statement(child)?;
                }
            }
            Stmt::Expr => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.expr(child)?;
                }
            }
            Stmt::Return => {
                let value = match node.children.first() {
                    Some(&id) => {
                        let child = self.node(id)?;
                        Some(self.expr(child)?)
                    }
                    None => None,
                };
                self.push(Op::Return, [value, None, None]);
            }
            Stmt::If(_) => {
                let condition = self.child(node, 0)?;
                let tested = self.expr(condition)?;
                let test = self.push(Op::IfnotI, [Some(tested), None, None]);
                if let Ok(then) = self.child(node, 1) {
                    self.statement(then)?;
                }
                match self.child(node, 2) {
                    Ok(otherwise) => {
                        let skip = self.push(Op::Goto, [None, None, None]);
                        self.target(test, Slot::B);
                        self.statement(otherwise)?;
                        self.target(skip, Slot::A);
                    }
                    Err(_) => self.target(test, Slot::B),
                }
            }
            Stmt::While(_) => {
                let top = self.next();
                let condition = self.child(node, 0)?;
                let tested = self.expr(condition)?;
                let test = self.push(Op::IfnotI, [Some(tested), None, None]);
                if let Ok(body) = self.child(node, 1) {
                    self.statement(body)?;
                }
                self.push(Op::Goto, [Some(Name::Jump(top)), None, None]);
                self.target(test, Slot::B);
            }
            Stmt::Do(_) => {
                let top = self.next();
                let (body, condition) = match node.children.as_slice() {
                    [body, condition] => (Some(*body), *condition),
                    [condition] => (None, *condition),
                    _ => return Err(Internal::Unlowered),
                };
                if let Some(body) = body {
                    let body = self.node(body)?;
                    self.statement(body)?;
                }
                let condition = self.node(condition)?;
                let tested = self.expr(condition)?;
                self.push(Op::IfI, [Some(tested), Some(Name::Jump(top)), None]);
            }
            Stmt::Local => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.local(child)?;
                }
            }
            Stmt::Empty => {}
            Stmt::Case
            | Stmt::ReturnSet
            | Stmt::Loop
            | Stmt::For
            | Stmt::Switch
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Label
            | Stmt::Goto
            | Stmt::Exit
            | Stmt::Extern
            | Stmt::State
            | Stmt::Thinktime
            | Stmt::Using
            | Stmt::Asm => return Err(Internal::Unwritable),
        }
        Ok(())
    }

    /// QC-11.10: a local declared where it is; one with an initialiser is initialised once, as
    /// a global is, which the writer writes.
    fn local(&mut self, node: &Node) -> Result<(), Internal> {
        let Kind::Local(init) = node.kind else {
            return Err(Internal::Unlowered);
        };
        let def = node.typed.def;
        if let Some(def) = def {
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Make(Name::Def(def, 0))));
        }
        match (init, def) {
            (Init::Absent, _) => {}
            (Init::Value, Some(def)) => {
                let at = self.next();
                self.body
                    .effects
                    .push((at, Effect::Constant(Name::Def(def, 0))));
            }
            (
                Init::Value
                | Init::Stored
                | Init::Body
                | Init::StaticBody
                | Init::Copied
                | Init::Other,
                _,
            ) => {
                return Err(Internal::Unwritable);
            }
        }
        Ok(())
    }

    /// What the value of the expression `node` names, its statements emitted.
    fn expr(&mut self, node: &Node) -> Result<Name, Internal> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered);
        };
        match expr {
            Expr::Literal => self.literal(node),
            Expr::Name => self.name(node),
            Expr::Paren => {
                let inner = self.child(node, 0)?;
                self.expr(inner)
            }
            Expr::Not => self.not(node),
            Expr::Binary(_) => self.binary(node),
            Expr::Assign(BinaryOp::Assign) => self.assign(node),
            Expr::Member => self.member(node),
            Expr::Call => self.call(node),
            Expr::Assign(_)
            | Expr::Postfix(_)
            | Expr::Ternary
            | Expr::Unary(_)
            | Expr::Cast
            | Expr::Vector
            | Expr::Sizeof
            | Expr::Length
            | Expr::Autocvar
            | Expr::Spawn
            | Expr::VaArg
            | Expr::Index
            | Expr::Empty
            | Expr::Braces
            | Expr::Designated
            | Expr::Prior => Err(Internal::Unwritable),
        }
    }

    /// QC-4, QC-5, QC-6: a literal's immediate, made where it is read (`PR_ParseImmediate`).
    fn literal(&mut self, node: &Node) -> Result<Name, Internal> {
        let name = match (&node.typed.string, node.typed.constant) {
            (Some(bytes), _) => {
                let index =
                    u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
                self.body.strings.push(bytes.clone());
                Name::String(StringIndex::new(index))
            }
            (None, Some(constant)) => {
                let kind = match constant.const_type() {
                    ConstType::Float => ImmediateKind::Float,
                    ConstType::Vector => ImmediateKind::Vector,
                    ConstType::Integer
                    | ConstType::Uint
                    | ConstType::Int64
                    | ConstType::Uint64
                    | ConstType::Double
                    | ConstType::String => return Err(Internal::Unwritable),
                };
                Name::Immediate(Immediate {
                    kind,
                    words: constant.words(),
                })
            }
            (None, None) => return Err(Internal::Unwritable),
        };
        let at = self.next();
        self.body.effects.push((at, Effect::Make(name)));
        Ok(name)
    }

    /// A name: the definition it resolves to.
    fn name(&self, node: &Node) -> Result<Name, Internal> {
        node.typed
            .def
            .map(|def| Name::Def(def, 0))
            .ok_or(Internal::Unwritable)
    }

    /// QC-16.4: `NOT_*` of the operand, by its type, into a new temporary.
    fn not(&mut self, node: &Node) -> Result<Name, Internal> {
        let operand = self.child(node, 0)?;
        let named = self.expr(operand)?;
        let opcode = match operand.typed.ty.as_ref() {
            Some(Type::Simple(SimpleType::Float)) => Op::NotF,
            Some(Type::Simple(SimpleType::Vector)) => Op::NotV,
            Some(Type::Simple(SimpleType::String)) => Op::NotS,
            Some(Type::Simple(SimpleType::Entity)) => Op::NotEnt,
            Some(Type::Function(_)) => Op::NotFnc,
            _ => return Err(Internal::Unwritable),
        };
        Ok(self.made(opcode, named, None))
    }

    /// QC-16.1: the operator is its opcode's one statement of its two operands, into a new
    /// temporary.
    fn binary(&mut self, node: &Node) -> Result<Name, Internal> {
        let lhs = self.child(node, 0)?;
        let left = self.expr(lhs)?;
        let rhs = self.child(node, 1)?;
        let right = self.expr(rhs)?;
        let opcode = node.typed.opcode.ok_or(Internal::Unwritable)?;
        Ok(self.made(opcode, left, Some(right)))
    }

    /// QC-17: `STORE_*` of the value to the target, or `STOREP_*` through the `ADDRESS` a field
    /// target's `LOAD_*` became (QC-17.3); its value is what it stored (QC-17.6).
    fn assign(&mut self, node: &Node) -> Result<Name, Internal> {
        let lhs = self.child(node, 0)?;
        let target = self.expr(lhs)?;
        let through = self.is_field(lhs)? && self.address_of_last();
        let rhs = self.child(node, 1)?;
        let value = self.expr(rhs)?;
        let store = node.typed.opcode.ok_or(Internal::Unwritable)?;
        let opcode = if through { store_through(store) } else { store };
        self.push(opcode, [Some(value), Some(target), None]);
        Ok(value)
    }

    /// Whether `node` is a field read, in parentheses or not.
    fn is_field(&self, node: &Node) -> Result<bool, Internal> {
        match node.kind {
            Kind::Expr(Expr::Member) => Ok(true),
            Kind::Expr(Expr::Paren) => {
                let inner = self.child(node, 0)?;
                self.is_field(inner)
            }
            _ => Ok(false),
        }
    }

    /// QC-17.3: turns the last statement, a `LOAD_*` of the assignment's target, into
    /// `ADDRESS`, whether it did; a vector's keeps the three words its value took (QC-17.7).
    fn address_of_last(&mut self) -> bool {
        let at = self.next();
        let Some(last) = self.body.statements.last_mut() else {
            return false;
        };
        let words = match last.op {
            Op::LoadV => VECTOR_EXTRA_WORDS,
            Op::LoadF | Op::LoadS | Op::LoadEnt | Op::LoadFld | Op::LoadFnc => 0,
            _ => return false,
        };
        last.op = Op::Address;
        if words > 0 {
            self.body.effects.push((at, Effect::Temp(words)));
        }
        true
    }

    /// QC-16.1: `e.f` is the `LOAD_*` of the field's type, of the entity and the field.
    fn member(&mut self, node: &Node) -> Result<Name, Internal> {
        let base = self.child(node, 0)?;
        let entity = self.expr(base)?;
        let selector = self.child(node, 1)?;
        let field = self.expr(selector)?;
        let opcode = match node.typed.ty.as_ref().ok_or(Internal::Unwritable)? {
            Type::Simple(SimpleType::Vector) => Op::LoadV,
            Type::Simple(SimpleType::String) => Op::LoadS,
            Type::Simple(SimpleType::Entity) => Op::LoadEnt,
            Type::Field(_) => Op::LoadFld,
            Type::Function(_) => Op::LoadFnc,
            _ => Op::LoadF,
        };
        Ok(self.made(opcode, entity, Some(field)))
    }

    /// QC-18.3, QC-18.4: each argument stored to its parameter slot as it is read, `STORE_V`
    /// whatever its type, then `CALLn` of the callee; the call's value is the return global.
    fn call(&mut self, node: &Node) -> Result<Name, Internal> {
        let (callee, args) = node.children.split_first().ok_or(Internal::Unlowered)?;
        let callee = self.node(*callee)?;
        let function = self.expr(callee)?;
        for (slot, &arg) in (0_u8..).zip(args) {
            let arg = self.node(arg)?;
            let value = self.expr(arg)?;
            self.push(Op::StoreV, [Some(value), Some(Name::Parameter(slot)), None]);
        }
        let call = Op::CALLS.get(args.len()).ok_or(Internal::Unwritable)?;
        self.push(*call, [Some(function), None, None]);
        Ok(Name::Return)
    }
}

/// An operand of a jump that [`Vanilla::target`] points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// `a`, a `GOTO`'s.
    A,
    /// `b`, an `IFNOT`'s.
    B,
}

/// QC-17.7: the words a vector's `LOAD_V` value took past the one `ADDRESS` writes.
const VECTOR_EXTRA_WORDS: u32 = 2;

/// `STOREP_*` of the type `store` stores, which stores through a pointer (QC-17.3).
const fn store_through(store: Op) -> Op {
    match store {
        Op::StoreV => Op::StorepV,
        Op::StoreS => Op::StorepS,
        Op::StoreEnt => Op::StorepEnt,
        Op::StoreFld => Op::StorepFld,
        Op::StoreFnc => Op::StorepFnc,
        _ => Op::StorepF,
    }
}
