// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseState, QCC_PR_StatementFlags

//! The statements of a state header, `[frame, next]` or a frame cycle `[++ first .. last]`, as
//! `QCC_PR_ParseState` generates them (FTEF-18.3, FTEF-18.43), and the `OP_STATE` and
//! `OP_WSTATE` that `QCC_PR_StatementFlags` writes out at a frame rate the engine's opcode does
//! not run at (FTEF-14.88). Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::SyntaxKind;
use qc_syntax::ast::{self, AstNode};

use super::constant::Constant;
use super::etype::Etype;
use super::expr::{Checked, Checker, Fatal};
use super::flow::Step;
use super::truth::Jump;
use super::{Value, ir};
use crate::DefId;
use crate::tree::{self, Animated};
use crate::ty::{SimpleType, Type};

/// Which way a cycle's two constant frames run: `dir`, 1 when the last is at least the first,
/// else -1; 0, both ways checked, when either frame is no constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    /// `dir == 1`.
    Forwards,
    /// `dir == -1`.
    Backwards,
    /// `dir == 0`.
    Either,
}

impl Direction {
    /// `dir >= 0`.
    const fn forwards(self) -> bool {
        matches!(self, Self::Forwards | Self::Either)
    }

    /// `dir <= 0`.
    const fn backwards(self) -> bool {
        matches!(self, Self::Backwards | Self::Either)
    }
}

/// The definitions `QCC_PR_GetSRef` finds by name for a state the opcode cannot set.
struct StateDefs {
    /// `self`.
    entity: DefId,
    /// `time`.
    time: DefId,
    /// `.frame` or `.weaponframe`.
    frame: DefId,
    /// `.think`.
    think: DefId,
    /// `.nextthink`.
    nextthink: DefId,
}

impl Checker<'_> {
    /// FTEF-18.3, FTEF-18.43: the state header `state` of the body or of a `state` statement.
    pub(super) fn state_header(&mut self, state: &ast::State) -> Result<(), Fatal> {
        let span = state.syntax().span();
        if state.is_cycle() {
            return self.frame_cycle(state, span);
        }
        let mut exprs = state.exprs();
        let frame = self.state_frame(exprs.next())?;
        // `def = QCC_PR_Expression (TOP_PRIORITY, EXPR_DISALLOW_COMMA);`: a name alone is the
        // function resolution declared; another expression is read as one.
        // Resolution reports a literal and a name of a function (FTEF-19.14, FTEF-19.42).
        let (reported, at, think) = match state.next() {
            Some(token) => {
                let def = self.env.reference(token.span().start);
                let think = match def {
                    Some(def) => self.def_value(def, &token, false),
                    None => Value::unknown(),
                };
                // The name is a token, not an expression, but a node of the tree as one.
                let typed = tree::Typed {
                    ty: Some(think.ty.clone()),
                    constant: think.known(),
                    def,
                    opcode: None,
                    string: None,
                    member: None,
                    etype: self.etype_of(&think.ty),
                    helper: None,
                    bitfield: None,
                    accessor: None,
                };
                let kind = tree::Kind::Expr(tree::Expr::Name);
                self.tree.leaf(kind, token.span(), typed);
                let function = self.etype_of(&think.ty) == Some(Etype::Function);
                (function, token.span(), think)
            }
            None => {
                let next = exprs.next();
                let literal = matches!(next, Some(ast::Expr::Literal(_)));
                let at = next.as_ref().map_or(span, |next| next.syntax().span());
                (literal, at, self.value(next)?)
            }
        };
        // `if (typecmp(def.cast, type_function)) { if (!QCC_SRef_IsNull(def))
        // QCC_PR_ParseErrorPrintSRef (ERR_TYPEMISMATCH, ...`, of a name the program defines as of
        // any other expression (FTEF-19.90).
        let void_fn = Type::void_function();
        if !reported
            && think.ty != Type::Unknown
            && !self.env.typecmp(&think.ty, &void_fn)
            && !think.null()
        {
            let message = format!(
                "Type mismatch: {}, should be {}",
                self.env.type_name(&think.ty),
                self.env.type_name(&void_fn)
            );
            self.env.report(Code::E0309, at, message);
            return Err(Fatal);
        }
        // The opcode chosen, which the state header's node records.
        if let Some(op) = self.state_statement(Animated::Frame, &frame, &think, span)? {
            self.opcodes.insert((span.start, span.end), op);
        }
        Ok(())
    }

    /// A frame, `QCC_SupplyConversion(s1, ev_float, true)`: resolution reports a literal's
    /// conversion (FTEF-19.14), so only its value is converted here.
    fn state_frame(&mut self, expr: Option<ast::Expr>) -> Checked {
        let Some(expr) = expr else {
            return Ok(Value::unknown());
        };
        let span = expr.syntax().span();
        let literal = matches!(expr, ast::Expr::Literal(_));
        let value = self.value(Some(expr))?;
        if literal {
            self.converted(&value, Etype::Float, span)
        } else {
            self.supplied(&value, &Type::Simple(SimpleType::Float), span)
        }
    }

    /// FTEF-18.43: `[++ first .. last]` or `[-- first .. last]`, `(W)` cycling `weaponframe`:
    /// `OP_CSTATE` or `OP_CWSTATE` where the target has it, else the frame read, moved on by
    /// one within the range or set to its start, and given to `OP_STATE` or `OP_WSTATE`.
    ///
    /// Its node holds the two frames, then, where it is emulated, the names it reads: `self`,
    /// the field, and `cycle_wrapped` when it is defined; its opcode is the target's own.
    fn frame_cycle(&mut self, state: &ast::State, span: Span) -> Result<(), Fatal> {
        let node = state.syntax();
        let animated = if node.token_of(SyntaxKind::LParen).is_some() {
            Animated::WeaponFrame
        } else {
            Animated::Frame
        };
        let open = self.tree.open();
        let cycled = self.cycle(state, animated, span);
        let typed = tree::Typed {
            opcode: self.opcodes.get(&(span.start, span.end)).copied(),
            ..tree::Typed::default()
        };
        self.tree
            .close(open, tree::Kind::Cycle(animated), span, typed);
        cycled
    }

    /// The statements of the frame cycle `state` of `animated`.
    fn cycle(&mut self, state: &ast::State, animated: Animated, span: Span) -> Result<(), Fatal> {
        let node = state.syntax();
        let mut exprs = state.exprs();
        let (first_expr, last_expr) = (exprs.next(), exprs.next());
        let literals = [&first_expr, &last_expr].map(|e| matches!(e, Some(ast::Expr::Literal(_))));
        let first = self.state_frame(first_expr)?;
        let last = self.state_frame(last_expr)?;
        if first.ty == Type::Unknown || last.ty == Type::Unknown {
            return Ok(());
        }
        // `if (s1.cast->type != ev_float || def.cast->type != ev_float) QCC_PR_ParseError
        // (ERR_STATETYPEMISMATCH, "state type mismatch");`, which resolution reports when a
        // literal is the one `lax` let through (FTEF-19.14).
        let floats = [&first, &last].map(|v| self.etype_of(&v.ty) == Some(Etype::Float));
        if floats != [true, true] {
            let literal_lax = floats
                .iter()
                .zip(literals)
                .any(|(&float, lit)| !float && lit);
            if !literal_lax {
                self.env
                    .report(Code::E0238, span, "state type mismatch".to_owned());
            }
            return Err(Fatal);
        }
        let direction = match (first.known(), last.known()) {
            (Some(first), Some(last)) => {
                let forwards = node.token_of(SyntaxKind::PlusPlus).is_some();
                // `if (first->_float > last->_float)` after `++`, `<` after `--`: the parser
                // reports two frames written as single numbers (FTEF-18.43).
                let backwards_range = if forwards {
                    first.f() > last.f()
                } else {
                    first.f() < last.f()
                };
                if backwards_range && literals != [true, true] {
                    let message = "Forwards State Cycle with backwards range".to_owned();
                    self.env.report(Code::E0212, span, message);
                }
                if last.f() >= first.f() {
                    Direction::Forwards
                } else {
                    Direction::Backwards
                }
            }
            _ => Direction::Either,
        };
        let op = match animated {
            Animated::Frame => Op::Cstate,
            Animated::WeaponFrame => Op::Cwstate,
        };
        if self.env.target_at(span.start).valid(op) {
            self.emit(op, &first, &last, span)?;
            self.opcodes.insert((span.start, span.end), op);
            return Ok(());
        }
        self.cycled(animated, direction, [&first, &last], span)
    }

    /// FTEF-18.43: a cycle on a target without `OP_CSTATE`: `frame = self.frame`, `cycle_wrapped
    /// = 0` when it is defined, then for each direction the frame set to the range's start when
    /// outside it, else moved on by one and set to the start past the end, `cycle_wrapped = 1`
    /// then; then `OP_STATE` or `OP_WSTATE` of the frame and the function itself.
    fn cycled(
        &mut self,
        animated: Animated,
        direction: Direction,
        [first, last]: [&Value; 2],
        span: Span,
    ) -> Result<(), Fatal> {
        let line = self.env.line(span);
        // `QCC_PR_GetSRef(..., false, ...)`: none is made, and one not defined names nothing.
        let (Some(entity), Some(field), Some(own)) = (
            self.env.helper("self"),
            self.env.helper(animated.field()),
            self.function.def,
        ) else {
            self.followed = false;
            return Ok(());
        };
        let wrapped = self.env.helper("cycle_wrapped");
        for def in [Some(entity), Some(field), wrapped].into_iter().flatten() {
            let typed = tree::Typed {
                def: Some(def),
                ..tree::Typed::default()
            };
            self.tree
                .leaf(tree::Kind::Expr(tree::Expr::Name), span, typed);
        }
        let entity = self.global(entity);
        let field = self.global(field);
        let frame = self.emit(Op::LoadF, &entity, &field, span)?;
        let frame_name = self.name_of(&frame);
        // `STFL_PRESERVEA|STFL_PRESERVEB`: the frame's temporary is kept through each statement.
        let held = Value {
            temp: None,
            ..frame
        };
        let zero = self.float_constant(0.0);
        let one = self.float_constant(1.0);
        if let Some(wrapped) = wrapped {
            self.made(Constant::float(0.0));
            self.store_float(self.name_of(&zero), Some(ir::Name::Def(wrapped, 0)));
        }
        // `t1 = QCC_PR_StatementFlags(&pr_opcodes[OP_GE_F], def, s1, ...); fwd =
        // QCC_Generate_OP_IFNOT(t1, false);`
        let fwd = if direction == Direction::Either {
            let ordered = self.emit(Op::GeF, last, first, span)?;
            self.branch(&ordered, Jump::IfNot, span)?;
            Some(self.branch_jump(None, line))
        } else {
            None
        };
        let mut entered = Vec::new();
        for (runs, outside, step, past) in [
            (direction.forwards(), [Op::LtF, Op::GtF], Op::AddF, Op::GtF),
            (direction.backwards(), [Op::GtF, Op::LtF], Op::SubF, Op::LtF),
        ] {
            if !runs {
                continue;
            }
            // Outside the range: `frame < s1 || frame > def` forwards, `frame > s1 || frame
            // < def` backwards; the frame set to the start, and on to the state.
            let before = self.emit(outside[0], &held, first, span)?;
            let after = self.emit(outside[1], &held, last, span)?;
            let out = self.emit(Op::OrF, &before, &after, span)?;
            self.branch(&out, Jump::IfNot, span)?;
            let inside = self.branch_jump(None, line);
            self.store_float(self.name_of(first), frame_name);
            entered.push(self.jump(Step::Goto, Op::Goto, None, line));
            let here = self.here();
            self.layout.patch(inside, here);
            // `QCC_PR_SimpleStatement(&pr_opcodes[OP_ADD_F], frame, QCC_MakeFloatConst(1),
            // frame, false);`: the frame moved on in its own temporary.
            self.made(Constant::float(1.0));
            self.generated.push(ir::BodyStatement {
                a: frame_name,
                b: self.name_of(&one),
                c: frame_name,
                ..ir::BodyStatement::bare(step)
            });
            self.last_temp = None;
            let beyond = self.emit(past, &held, last, span)?;
            self.branch(&beyond, Jump::IfNot, span)?;
            let within = self.branch_jump(None, line);
            self.store_float(self.name_of(first), frame_name);
            if let Some(wrapped) = wrapped {
                self.made(Constant::float(1.0));
                self.store_float(self.name_of(&one), Some(ir::Name::Def(wrapped, 0)));
            }
            let here = self.here();
            self.layout.patch(within, here);
            // `if (fwd) { back = QCC_Generate_OP_GOTO(); fwd->b.jumpofs = ...; }`, between
            // the two directions.
            if let Some(fwd) = fwd
                && step == Op::AddF
            {
                entered.push(self.jump(Step::Goto, Op::Goto, None, line));
                let here = self.here();
                self.layout.patch(fwd, here);
            }
        }
        let end = self.here();
        for jump in entered {
            self.layout.patch(jump, end);
        }
        let own = self.global(own);
        self.state_statement(animated, &held, &own, span).map(drop)
    }

    /// `OP_STORE_F` of `from` to `to`, which makes no value.
    fn store_float(&mut self, from: Option<ir::Name>, to: Option<ir::Name>) {
        self.generated.push(ir::BodyStatement {
            a: from,
            b: to,
            ..ir::BodyStatement::bare(Op::StoreF)
        });
        self.last_temp = None;
    }

    /// The float constant `value`, as `QCC_MakeFloatConst` gives it.
    fn float_constant(&self, value: f32) -> Value {
        Value::constant(Constant::float(value))
    }

    /// The global definition `def`, as `QCC_PR_GetSRef` names it.
    fn global(&self, def: DefId) -> Value {
        let ty = self
            .env
            .definition(def)
            .map_or(Type::Unknown, |definition| {
                self.env.typedef_free(&definition.ty)
            });
        Value {
            sym: super::Sym::Def(def, self.env.constant(def), 0),
            ..Value::of(ty)
        }
    }

    /// FTEF-14.88: `OP_STATE` of `frame` and `think`, or `OP_WSTATE`, as
    /// `QCC_PR_StatementFlags` writes them: `OP_STATE` itself at the engine's rate, else, and
    /// always for `OP_WSTATE`, `self.frame = frame; self.think = think; self.nextthink = time +
    /// 1/rate;` through the fields' addresses. The opcode, when the state is that one statement.
    fn state_statement(
        &mut self,
        animated: Animated,
        frame: &Value,
        think: &Value,
        span: Span,
    ) -> Result<Option<Op>, Fatal> {
        let format = self.env.target_at(span.start).format();
        let rate = self.env.frame_rate_at(span.start);
        let interval = match animated {
            Animated::WeaponFrame => rate.weapon_interval(format),
            Animated::Frame => match rate.state_interval(format) {
                Some(interval) => interval,
                None => {
                    self.emit(Op::State, frame, think, span)?;
                    return Ok(Some(Op::State));
                }
            },
        };
        // `QCC_PR_GetSRef(type_entity, "self", NULL, true, 0, false)` and the others, each of
        // the type it names; one not defined so is made there, which this model does not
        // follow.
        let Some(defs) = self.state_defs(animated) else {
            self.followed = false;
            return Ok(None);
        };
        let entity = self.global(defs.entity);
        let float = Type::Simple(SimpleType::Float);
        let void_fn = Type::void_function();
        let field = |def: DefId, name: &str, ty: &Type| {
            Value::field_of(&entity, name.to_owned(), ty.clone(), Some(def))
        };
        self.field_store(
            &field(defs.frame, animated.field(), &float),
            frame,
            &float,
            span,
        );
        self.field_store(&field(defs.think, "think", &void_fn), think, &void_fn, span);
        let time = self.global(defs.time);
        let step = self.float_constant(interval);
        self.made(Constant::float(interval));
        let next = self.emit(Op::AddF, &time, &step, span)?;
        self.field_store(
            &field(defs.nextthink, "nextthink", &float),
            &next,
            &float,
            span,
        );
        Ok(None)
    }

    /// The definitions a state the opcode cannot set names, each of the type FTEQCC asks for:
    /// `self` an entity, `time` a float, the frame and `nextthink` float fields, `think` a
    /// field of a function.
    fn state_defs(&self, animated: Animated) -> Option<StateDefs> {
        let typed = |name: &str, wanted: &dyn Fn(&Type) -> bool| {
            self.env.helper(name).filter(|&def| {
                self.env
                    .definition(def)
                    .is_some_and(|d| wanted(&self.env.typedef_free(&d.ty)))
            })
        };
        let float = Type::Simple(SimpleType::Float);
        let float_field = Type::Field(std::rc::Rc::new(float.clone()));
        Some(StateDefs {
            entity: typed("self", &|ty| *ty == Type::Simple(SimpleType::Entity))?,
            time: typed("time", &|ty| *ty == float)?,
            frame: typed(animated.field(), &|ty| *ty == float_field)?,
            think: typed(
                "think",
                &|ty| matches!(ty, Type::Field(held) if held.is_function()),
            )?,
            nextthink: typed("nextthink", &|ty| *ty == float_field)?,
        })
    }
}
