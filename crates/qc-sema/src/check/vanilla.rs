// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_Expression, PR_Term, PR_ParseFunctionCall, PR_ParseStatement

//! The types of a body's expressions as id's `qcc` checks them (QC-16, QC-18): each operator
//! takes the operand types of a row of `pr_opcodes` exactly, a call its parameters' types
//! exactly; any other is an error that ends the statement (`PR_ParseError`).

use std::collections::HashMap;

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, BinaryOp, LiteralKind};

use crate::check::assign::text::lexed_string;
use crate::check::constant::Constant;
use crate::check::expr::Fatal;
use crate::check::{Env, TypedBody};
use crate::ty::{SimpleType, Type};
use crate::{DefId, tree};

/// A basic type as `pr_opcodes` names its operands' (`etype_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Basic {
    Void,
    String,
    Float,
    Vector,
    Entity,
    Field,
    Function,
}

impl Basic {
    /// The basic type of `ty`, `None` for a type the model does not follow.
    fn of(ty: &Type) -> Option<Self> {
        Some(match ty {
            Type::Simple(SimpleType::Void) => Self::Void,
            Type::Simple(SimpleType::String) => Self::String,
            Type::Simple(SimpleType::Float) => Self::Float,
            Type::Simple(SimpleType::Vector) => Self::Vector,
            Type::Simple(SimpleType::Entity) => Self::Entity,
            Type::Field(_) => Self::Field,
            Type::Function(_) => Self::Function,
            Type::Pointer(_) | Type::Named(_) | Type::Unknown => return None,
        })
    }
}

/// The rows of `pr_opcodes` an operator of `spelling` has, each its operand types, its
/// result's and its opcode, in the table's order.
fn rows(spelling: &str) -> &'static [(Basic, Basic, Basic, Op)] {
    use Basic::{Entity, Float, Function, String, Vector};
    match spelling {
        "*" => &[
            (Float, Float, Float, Op::MulF),
            (Vector, Vector, Float, Op::MulV),
            (Float, Vector, Vector, Op::MulFv),
            (Vector, Float, Vector, Op::MulVf),
        ],
        "/" => &[(Float, Float, Float, Op::DivF)],
        "<=" => &[(Float, Float, Float, Op::LeF)],
        ">=" => &[(Float, Float, Float, Op::GeF)],
        "<" => &[(Float, Float, Float, Op::LtF)],
        ">" => &[(Float, Float, Float, Op::GtF)],
        "&&" => &[(Float, Float, Float, Op::AndF)],
        "||" => &[(Float, Float, Float, Op::OrF)],
        "&" => &[(Float, Float, Float, Op::BitandF)],
        "|" => &[(Float, Float, Float, Op::BitorF)],
        "+" => &[
            (Float, Float, Float, Op::AddF),
            (Vector, Vector, Vector, Op::AddV),
        ],
        "-" => &[
            (Float, Float, Float, Op::SubF),
            (Vector, Vector, Vector, Op::SubV),
        ],
        "==" => &[
            (Float, Float, Float, Op::EqF),
            (Vector, Vector, Float, Op::EqV),
            (String, String, Float, Op::EqS),
            (Entity, Entity, Float, Op::EqE),
            (Function, Function, Float, Op::EqFnc),
        ],
        "!=" => &[
            (Float, Float, Float, Op::NeF),
            (Vector, Vector, Float, Op::NeV),
            (String, String, Float, Op::NeS),
            (Entity, Entity, Float, Op::NeE),
            (Function, Function, Float, Op::NeFnc),
        ],
        _ => &[],
    }
}

/// The spelling `pr_opcodes` gives a binary operator, `None` for one vanilla has no row of.
const fn spelling(op: BinaryOp) -> Option<&'static str> {
    Some(match op {
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        _ => return None,
    })
}

/// The type of an expression, `None` where an earlier error or a name with no definition left
/// none, on which nothing more is checked.
type Typed = Result<Option<Type>, Fatal>;

/// The checker of one body under id's rules.
struct Vanilla<'e> {
    env: &'e mut dyn Env,
    /// The opcode of each binary operator, by its token's span (QC-16.1).
    opcodes: HashMap<(usize, usize), Op>,
    /// The return value's type, `def_ret.type`, which each call sets (QC-18.9).
    returned: Option<Type>,
    /// The typed tree of the body (ADR-0032).
    tree: tree::Builder,
}

/// QC-16, QC-18: checks `body` as id's `qcc` does, reporting through `env`, and returns its
/// types.
pub(super) fn check_body(env: &mut dyn Env, body: &ast::FunctionBody) -> TypedBody {
    let mut checker = Vanilla {
        env,
        opcodes: HashMap::new(),
        returned: None,
        tree: tree::Builder::default(),
    };
    // QC-13.6: `STATE` of the frame number and the think function, the body's first.
    if let Some(state) = body.state() {
        let open = checker.tree.open();
        if let Some(frame) = state.frame()
            && let Some(read) = Vanilla::literal(&frame)
        {
            let typed = tree::Typed {
                ty: Some(Type::Simple(SimpleType::Float)),
                ..read
            };
            let kind = tree::Kind::Expr(tree::Expr::Literal);
            checker.tree.leaf(kind, frame.syntax().span(), typed);
        }
        if let Some(next) = state.next()
            && let Some(def) = checker.env.reference(next.span().start)
        {
            let typed = tree::Typed {
                ty: checker.env.definition(def).map(|think| think.ty.clone()),
                def: Some(def),
                ..tree::Typed::default()
            };
            checker
                .tree
                .leaf(tree::Kind::Expr(tree::Expr::Name), next.span(), typed);
        }
        checker.tree.close(
            open,
            tree::Kind::Stmt(tree::Stmt::State),
            state.syntax().span(),
            tree::Typed::default(),
        );
    }
    if let Some(block) = body.block() {
        checker.block(&block);
    }
    TypedBody {
        start: body.syntax().span().start,
        omitted: None,
        tree: checker.tree.finish(tree::Context::default()),
    }
}

impl Vanilla<'_> {
    fn block(&mut self, block: &ast::Block) {
        for stmt in block.statements() {
            // A `PR_ParseError` ends the statement.
            let _ended: Result<(), Fatal> = self.statement(&stmt);
        }
    }

    fn statement_of(&mut self, stmt: Option<ast::Stmt>) -> Result<(), Fatal> {
        match stmt {
            Some(stmt) => self.statement(&stmt),
            None => Ok(()),
        }
    }

    /// `PR_ParseStatement`: the expressions of a statement are typed; a condition is any type
    /// (QC-14.3 to QC-14.6).
    fn statement(&mut self, stmt: &ast::Stmt) -> Result<(), Fatal> {
        let open = self.tree.open();
        let ended = self.statement_parts(stmt);
        self.tree.close(
            open,
            tree::Kind::Stmt(tree::Stmt::of(stmt)),
            stmt.syntax().span(),
            tree::Typed::default(),
        );
        ended
    }

    /// [`Self::statement`]'s statement, read by its kind.
    fn statement_parts(&mut self, stmt: &ast::Stmt) -> Result<(), Fatal> {
        match stmt {
            ast::Stmt::Block(block) => self.block(block),
            ast::Stmt::Expr(s) => {
                self.expr_of(s.expr())?;
            }
            ast::Stmt::Return(s) => {
                self.expr_of(s.value())?;
            }
            ast::Stmt::If(s) => {
                self.expr_of(s.condition())?;
                let _then: Result<(), Fatal> = self.statement_of(s.then_branch());
                if let Some(else_branch) = s.else_branch() {
                    let _else: Result<(), Fatal> = self.statement(&else_branch);
                }
            }
            ast::Stmt::While(s) => {
                self.expr_of(s.condition())?;
                let _body: Result<(), Fatal> = self.statement_of(s.body());
            }
            ast::Stmt::Do(s) => {
                let _body: Result<(), Fatal> = self.statement_of(s.body());
                self.expr_of(s.condition())?;
            }
            ast::Stmt::Local(local) => self.local(local),
            ast::Stmt::Empty(_) => {}
            _ => {}
        }
        Ok(())
    }

    /// A `local` declaration: each local declared where it is (QC-11.10); one with an
    /// initialiser is initialised once, as a global is, which the code generator writes.
    pub(in crate::check) fn local(&mut self, local: &ast::LocalDecl) {
        for declarator in local.declarators() {
            let def = declarator
                .name()
                .and_then(|name| self.env.reference(name.span().start));
            let init = match declarator.initializer() {
                None => tree::Init::Absent,
                Some(ast::Initializer::Value(_)) => tree::Init::Value,
                Some(_) => tree::Init::Other,
            };
            let typed = tree::Typed {
                ty: def
                    .and_then(|def| self.env.definition(def))
                    .map(|local| local.ty.clone()),
                def,
                ..tree::Typed::default()
            };
            let kind = tree::Kind::Local(init);
            self.tree.leaf(kind, declarator.syntax().span(), typed);
        }
    }

    /// The definition `expr` names, in parentheses or not, or an assignment's value names
    /// (QC-17.6).
    fn def_of(&self, expr: &ast::Expr) -> Option<DefId> {
        match expr {
            ast::Expr::Name(name) => self.env.reference(name.name()?.span().start),
            ast::Expr::Paren(paren) => self.def_of(&paren.expr()?),
            ast::Expr::Binary(binary) if binary.op() == Some(BinaryOp::Assign) => {
                self.def_of(&binary.rhs()?)
            }
            _ => None,
        }
    }

    /// QC-4, QC-5, QC-6: what a literal's node records, as the lexer reads its text
    /// (`PR_ParseImmediate`): the constant a float or a vector is, or a string's bytes.
    fn literal(literal: &ast::Literal) -> Option<tree::Typed> {
        let token = literal.token()?;
        let lexed = qc_lexer::lex_with(token.text(), qc_syntax::Dialect::Vanilla);
        let [lexed] = lexed.tokens.as_slice() else {
            return None;
        };
        match &lexed.kind {
            qc_lexer::TokenKind::Float(value) => Some(tree::Typed {
                constant: Some(Constant::float(*value)),
                ..tree::Typed::default()
            }),
            qc_lexer::TokenKind::Vector(value) => Some(tree::Typed {
                constant: Some(Constant::vector(*value)),
                ..tree::Typed::default()
            }),
            // QC-5: the vanilla dialect reads no compiler flag.
            qc_lexer::TokenKind::String(_) => Some(tree::Typed {
                string: Some(lexed_string(
                    token.text(),
                    (qc_lexer::Dialect::Fteqcc, qc_lexer::LexFlags::default()),
                )?),
                ..tree::Typed::default()
            }),
            _ => None,
        }
    }

    fn expr_of(&mut self, expr: Option<ast::Expr>) -> Typed {
        match expr {
            Some(expr) => self.expr(&expr),
            None => Ok(None),
        }
    }

    /// The type of `expr`, recorded, and what its value names.
    fn expr(&mut self, expr: &ast::Expr) -> Typed {
        let open = self.tree.open();
        let (typed, read) = match self.typed_expr(expr) {
            Ok((ty, read)) => (Ok(ty), read),
            Err(fatal) => (Err(fatal), tree::Typed::default()),
        };
        let span = expr.syntax().span();
        let def = match expr {
            ast::Expr::Name(name) => name
                .name()
                .and_then(|token| self.env.reference(token.span().start)),
            _ => None,
        };
        let assign = match expr {
            ast::Expr::Binary(binary) if binary.op() == Some(BinaryOp::Assign) => {
                tree::Assignment::Assigns
            }
            _ => tree::Assignment::Not,
        };
        let node = tree::Typed {
            ty: typed.as_ref().ok().cloned().flatten(),
            def,
            opcode: tree::recorded_at(expr, &self.opcodes),
            ..read
        };
        self.tree.close(
            open,
            tree::Kind::Expr(tree::Expr::of(expr, assign, tree::Intrinsic::Not)),
            span,
            node,
        );
        typed
    }

    /// [`Self::expr`]'s type and what a literal's node records.
    fn typed_expr(&mut self, expr: &ast::Expr) -> Result<(Option<Type>, tree::Typed), Fatal> {
        let ty = self.term(expr)?;
        let read = match expr {
            ast::Expr::Literal(literal) => Self::literal(literal).unwrap_or_default(),
            _ => tree::Typed::default(),
        };
        Ok((ty, read))
    }

    fn term(&mut self, expr: &ast::Expr) -> Typed {
        match expr {
            ast::Expr::Literal(literal) => Ok(match literal.kind() {
                Some(LiteralKind::String) => Some(Type::Simple(SimpleType::String)),
                Some(LiteralKind::Vector) => Some(Type::Simple(SimpleType::Vector)),
                Some(LiteralKind::Float | LiteralKind::FrameRef) => {
                    Some(Type::Simple(SimpleType::Float))
                }
                None => None,
            }),
            ast::Expr::Name(name) => Ok(name
                .name()
                .and_then(|token| self.env.reference(token.span().start))
                .and_then(|def| self.env.definition(def))
                .map(|def| def.ty.clone())),
            ast::Expr::Paren(paren) => self.expr_of(paren.expr()),
            ast::Expr::Not(not) => self.not(not),
            ast::Expr::Binary(binary) => self.binary(binary),
            ast::Expr::Field(field) => self.field(field),
            ast::Expr::Call(call) => self.call(call),
            _ => {
                for child in expr.syntax().children().filter_map(ast::Expr::cast) {
                    self.expr(&child)?;
                }
                Ok(None)
            }
        }
    }

    /// The fatal error "type mismatch for OP" (QCD-4.2) at `span`.
    fn mismatch<T>(&mut self, op: &str, span: Span) -> Result<T, Fatal> {
        self.env
            .report(Code::E0302, span, format!("type mismatch for {op}"));
        Err(Fatal)
    }

    /// QC-16.4: `!` of a float, vector, string, entity or function is a float.
    fn not(&mut self, not: &ast::NotExpr) -> Typed {
        let Some(ty) = self.expr_of(not.operand())? else {
            return Ok(None);
        };
        match Basic::of(&ty) {
            Some(
                Basic::Float | Basic::Vector | Basic::String | Basic::Entity | Basic::Function,
            ) => Ok(Some(Type::Simple(SimpleType::Float))),
            _ => self.mismatch("!", not.syntax().span()),
        }
    }

    /// QC-16.1, QC-16.2, QC-17: a binary operator's row by its operands' basic types, an
    /// assignment's by the target's and the value's, the same.
    fn binary(&mut self, binary: &ast::BinaryExpr) -> Typed {
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        let Some(op) = binary.op() else {
            return Ok(None);
        };
        let lhs = self.expr_of(binary.lhs())?;
        let rhs = self.expr_of(binary.rhs())?;
        // QC-18.9: a call's value is the one return global, retyped by each call, so an operand
        // that is a call has the type of the last call read, the other operand's included.
        let lhs = if binary.lhs().as_ref().is_some_and(is_call) {
            self.returned.clone()
        } else {
            lhs
        };
        let rhs = if binary.rhs().as_ref().is_some_and(is_call) {
            self.returned.clone()
        } else {
            rhs
        };
        let (Some(lhs), Some(rhs)) = (lhs, rhs) else {
            return Ok(None);
        };
        let (Some(a), Some(b)) = (Basic::of(&lhs), Basic::of(&rhs)) else {
            return Ok(None);
        };
        if op == BinaryOp::Assign {
            // `STORE_*` and `STOREP_*` take a value of the target's type, one of their six.
            let stored = matches!(
                a,
                Basic::Float
                    | Basic::Vector
                    | Basic::String
                    | Basic::Entity
                    | Basic::Field
                    | Basic::Function
            );
            if a != b || !stored {
                return self.mismatch("=", span);
            }
            // The `STORE_*` of the target's type, which the code generator reads.
            let store = match a {
                Basic::Vector => Op::StoreV,
                Basic::String => Op::StoreS,
                Basic::Entity => Op::StoreEnt,
                Basic::Field => Op::StoreFld,
                Basic::Function => Op::StoreFnc,
                Basic::Float | Basic::Void => Op::StoreF,
            };
            self.opcodes.insert((span.start, span.end), store);
            return Ok(Some(rhs));
        }
        let Some(spelling) = spelling(op) else {
            return Ok(None);
        };
        match rows(spelling)
            .iter()
            .find(|&&(x, y, _, _)| x == a && y == b)
        {
            Some(&(_, _, result, opcode)) => {
                self.opcodes.insert((span.start, span.end), opcode);
                Ok(Some(match result {
                    Basic::Vector => Type::Simple(SimpleType::Vector),
                    _ => Type::Simple(SimpleType::Float),
                }))
            }
            None => self.mismatch(spelling, span),
        }
    }

    /// QC-16.1: `e.f`, an entity and a field of a float, vector, string, entity, field or
    /// function, is what the field holds.
    fn field(&mut self, field: &ast::FieldExpr) -> Typed {
        // QCD-4.2: the error is at the `.`, where `PR_Expression` reads the operator.
        let span = field
            .syntax()
            .token_of(qc_syntax::SyntaxKind::Dot)
            .map_or_else(|| field.syntax().span(), |dot| dot.span());
        let base = self.expr_of(field.base())?;
        let selector = self.expr_of(field.field())?;
        let (Some(base), Some(selector)) = (base, selector) else {
            return Ok(None);
        };
        let loaded = match (Basic::of(&base), &selector) {
            (Some(Basic::Entity), Type::Field(held))
                if Basic::of(held).is_some_and(|b| b != Basic::Void) =>
            {
                held.as_ref().clone()
            }
            // QC-16.8: a `.void` field's `type_c` is `ev_void`, which the row loop does not
            // compare, so the first `.` row is taken, a float's (`PR_Expression`).
            (Some(Basic::Entity), Type::Field(held)) if Basic::of(held) == Some(Basic::Void) => {
                Type::Simple(SimpleType::Float)
            }
            (None, _) => return Ok(None),
            _ => return self.mismatch(".", span),
        };
        Ok(Some(loaded))
    }

    /// QC-18: `f(args)`: `f` a function, else "not a function"; with any arguments, one past a
    /// fixed list is "too many parameters" before it is read, each of exactly its parameter's
    /// type, else "type mismatch on parm N", and fewer than the list "too few parameters";
    /// nine or more "More than eight parameters". With none, no count is checked.
    fn call(&mut self, call: &ast::CallExpr) -> Typed {
        let span = call.syntax().span();
        let Some(callee) = self.expr_of(call.callee())? else {
            for arg in call
                .args()
                .into_iter()
                .flat_map(|a| a.args().collect::<Vec<_>>())
            {
                self.expr(&arg)?;
            }
            return Ok(None);
        };
        let Type::Function(function) = &callee else {
            self.env
                .report(Code::E0303, span, "not a function".to_owned());
            return Err(Fatal);
        };
        let args: Vec<ast::Expr> = call.args().map_or_default(|a| a.args().collect());
        let fixed = !function.variadic;
        for (at, arg) in args.iter().enumerate() {
            if fixed && at >= function.params.len() {
                self.env
                    .report(Code::E0304, span, "too many parameters".to_owned());
                return Err(Fatal);
            }
            let ty = self.expr(arg)?;
            // QC-11.12: a field component's type is none a parameter is declared with.
            let component = self
                .def_of(arg)
                .is_some_and(|def| self.env.field_component(def));
            if fixed
                && let (Some(ty), Some(param)) = (ty, function.params.get(at))
                && (ty != *param || param.holds_variadic() || component)
            {
                let message = format!("type mismatch on parm {at}");
                self.env.report(Code::E0306, arg.syntax().span(), message);
                return Err(Fatal);
            }
        }
        if fixed && !args.is_empty() && args.len() != function.params.len() {
            self.env
                .report(Code::E0305, span, "too few parameters".to_owned());
            return Err(Fatal);
        }
        if args.len() > 8 {
            self.env
                .report(Code::E0307, span, "More than eight parameters".to_owned());
            return Err(Fatal);
        }
        // QC-18.9: the call's value is the return global.
        self.returned = Some(function.ret.clone());
        Ok(Some(function.ret.clone()))
    }
}

/// Whether `expr` is a call, in parentheses or not, whose value is the return global.
fn is_call(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Call(_) => true,
        ast::Expr::Paren(paren) => paren.expr().as_ref().is_some_and(is_call),
        _ => false,
    }
}
