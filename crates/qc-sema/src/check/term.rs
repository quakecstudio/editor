// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_RefTerm, QCC_PR_GenerateVector, QCC_EvaluateCast

//! The terms FTEQCC reads before an operator (FTEF-30): the prefix operators, casts, the vector
//! constructor, `sizeof` and `_length`.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, UnaryOp};
use qc_syntax::c_scalar::CScalar;

use crate::cast::ConstType;
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member;
use crate::check::pointer::{Pointee, int, opaque_int};
use crate::check::reference::{expected_after, in_definition};
use crate::check::truth::Test;
use crate::check::{Constness, RefStore, Reference, Value};
use crate::ir;
use crate::symbol::DefId;
use crate::ty::{SimpleType, Type};

/// `VMWORDSIZE`: the bytes of a word, by which `sizeof` counts a type of whole words.
const WORD_BYTES: u32 = 4;

/// Which way `++` or `--` steps its operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// `++`.
    Increment,
    /// `--`.
    Decrement,
}

impl Checker<'_> {
    /// A prefix operator and its operand (FTEF-30.4, FTEF-30.5).
    pub(super) fn unary(&mut self, unary: &ast::UnaryExpr) -> Checked {
        let span = unary.syntax().span();
        let Some(op) = unary.op() else {
            self.expr_of(unary.operand())?;
            return Ok(Value::unknown());
        };
        let operand = self.expr_of(unary.operand())?;
        if operand.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        // `++`, `--`, `&` and `@` take the reference; the rest read it (`QCC_PR_Expression`).
        let operand = match op {
            UnaryOp::PreIncrement
            | UnaryOp::PreDecrement
            | UnaryOp::AddressOf
            | UnaryOp::AsString => operand,
            UnaryOp::BitNot | UnaryOp::Neg | UnaryOp::Plus | UnaryOp::Deref => {
                let operand_span = unary.operand().map_or(span, |e| e.syntax().span());
                self.read(operand, operand_span)?
            }
        };
        match op {
            UnaryOp::BitNot | UnaryOp::Neg => {
                if op == UnaryOp::Neg {
                    self.negate(&operand, span)
                } else {
                    self.test(Test::BitNot, &operand, span, "Type mismatch: ~%s")
                }
            }
            UnaryOp::Plus => {
                if self.etype_of(&operand.ty).is_some_and(signed_arithmetic) {
                    return Ok(operand);
                }
                self.fatal(Code::E0302, span, "type mismatch for +".to_owned())
            }
            UnaryOp::PreIncrement => self.prefix_step(&operand, Step::Increment, span),
            UnaryOp::PreDecrement => self.prefix_step(&operand, Step::Decrement, span),
            UnaryOp::Deref => self.dereference(operand, span),
            UnaryOp::AsString => {
                if matches!(
                    self.etype_of(&operand.ty),
                    Some(Etype::Float | Etype::Integer)
                ) {
                    return Ok(Value {
                        ty: Type::Simple(SimpleType::String),
                        ..operand
                    });
                }
                let message = "'@' operator only functions on floats and ints. go figure.";
                self.fatal(Code::E0330, span, message.to_owned())
            }
            UnaryOp::AddressOf => self.address_term(operand, span),
        }
    }

    /// `!e`, which `ast::NotExpr` holds: `QCC_PR_GenerateLogicalNot(e, "Type mismatch: !%s")`.
    pub(super) fn not(&mut self, not: &ast::NotExpr) -> Checked {
        let operand = self.value(not.operand())?;
        if operand.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        let span = not.syntax().span();
        self.test(Test::Not, &operand, span, "Type mismatch: !%s")
    }

    /// FTEF-30.4: `-e`, `0 - e` of the operand's type, a truth value taken for its parent's;
    /// any other type is the fatal error "type mismatch for -".
    fn negate(&mut self, operand: &Value, span: Span) -> Checked {
        let Some(etype) = self.etype_of(&operand.ty) else {
            return Ok(Value::unknown());
        };
        // `switch(type->type)` strips only a truth value: an accessor is no number to it.
        let etype = if self.env.is_accessor(&operand.ty) {
            Etype::Void
        } else {
            etype
        };
        let (op, zero) = match etype {
            Etype::Float => (Op::SubF, Constant::float(0.0)),
            Etype::Double => (Op::SubD, Constant::double(0.0)),
            Etype::Vector => (Op::SubV, Constant::vector([0.0; 3])),
            Etype::Integer => (Op::SubI, Constant::int(0)),
            Etype::Uint => (Op::SubU, Constant::int(0)),
            Etype::Int64 => (Op::SubI64, Constant::int64(0)),
            Etype::Uint64 => (Op::SubU64, Constant::int64(0)),
            _ => return self.fatal(Code::E0302, span, "type mismatch for -".to_owned()),
        };
        // The zero is an immediate made before the subtraction (`QCC_MakeFloatConst(0)`), also
        // when the subtraction folds.
        self.made(zero);
        self.opcodes.insert((span.start, span.end), op);
        self.emit(op, &Value::constant(zero), operand, span)
    }

    /// FTEF-30.4: `++e` and `--e`: a read-only operand is the fatal error "++ operator on
    /// read-only value" (or `--`); the operand plus or minus 1 of its type, a pointer by its
    /// pointee's size with `OP_ADD_PIW`, is emitted and stored; any other type is "++ operator
    /// on unsupported type". The value is the operand stored to, read-only.
    fn prefix_step(&mut self, operand: &Value, step: Step, span: Span) -> Checked {
        let increment = step == Step::Increment;
        let spelling = if increment { "++" } else { "--" };
        if operand.readonly {
            let message = format!("{spelling} operator on read-only value");
            return self.fatal(Code::E0329, span, message);
        }
        // An array named bare is its head, a pointer to its first element.
        let (etype, ty) = if operand.is_array_head() {
            (
                Some(Etype::Pointer),
                Type::Pointer(operand.ty.clone().into()),
            )
        } else {
            (self.etype_of(&operand.ty), operand.ty.clone())
        };
        let Some(etype) = etype else {
            return Ok(Value::unknown());
        };
        let variable = Value {
            constness: Constness::Variable,
            ..self.read(operand.clone(), span)?
        };
        let step = if increment { 1 } else { -1 };
        let constant = |c: Constant| Value::constant(c);
        let (op, by) = match etype {
            Etype::Integer => (Op::AddI, constant(Constant::int(step))),
            Etype::Uint => (Op::AddU, constant(Constant::int(step))),
            // `QCC_MakeIntConst(preinc * aux_type->size)`, the size unsigned, so `--p` is "will
            // be truncated" as a subtraction's (FTEF-27.10).
            Etype::Pointer => {
                let words = match self.pointee(&ty) {
                    Pointee::Words(words) => words,
                    Pointee::Void | Pointee::Bits(_) => Some(1),
                };
                let by = if increment {
                    words.map_or_else(opaque_int, int)
                } else {
                    self.negated_size(words, span)
                };
                (Op::AddPiw, by)
            }
            Etype::Float => (Op::AddF, constant(Constant::float(step_f32(increment)))),
            Etype::Double => (
                Op::AddD,
                constant(Constant::double(step_f32(increment).into())),
            ),
            Etype::Int64 => (Op::AddI64, constant(Constant::int64(step.into()))),
            Etype::Uint64 => (Op::AddU64, constant(Constant::int64(step.into()))),
            _ => {
                let message = "++ operator on unsupported type".to_owned();
                return self.fatal(Code::E0329, span, message);
            }
        };
        // The step's opcode, which the code generator reads.
        self.opcodes.insert((span.start, span.end), op);
        let updated = self.emit(op, &variable, &by, span)?;
        // FTEF-6.48: a packed value's only store is the pack into its word.
        // Its value is the packed value read from its word again, as an assignment's is
        // (FTEF-6.15).
        // The operand is not read-only, which a step refuses above (FTEF-29.25).
        if operand.packs() {
            self.pack(operand, &updated, span)?;
            return Ok(operand.clone());
        }
        self.store_to_ref(operand, &updated, (&ty, RefStore::Updated(None)), span)?;
        self.not_an_lvalue(operand, span);
        self.freed_again(operand, span);
        // FTEF-31.42: an element at an index that is no constant, what a pointer points at and
        // an entity's field are stored to by a statement of their own, and the value is the
        // one stored.
        let through = match &operand.reference {
            Reference::Element(element) => element.index.known().is_none(),
            Reference::Pointer(_) | Reference::Field(_) => true,
            _ => false,
        };
        if through && updated.made.is_some() {
            return Ok(Value {
                readonly: true,
                reference: Reference::Global,
                ty: variable.ty,
                ..updated
            });
        }
        // `QCC_StoreSRefToRef` folds the store into the operand, which is the value:
        // `QCC_DefToRef`, read-only only when it is a constant or a temporary
        // (`!!def.sym->constant || def.sym->temp`, FTEF-29.25), which a step refuses above.
        Ok(Value {
            reference: Reference::Global,
            ..variable
        })
    }

    /// FTEF-30.5: `*e`: under `qccx` a float or integer is an entity; a pointer is what it
    /// points at, which may be assigned to; a string its first character, an integer; a function
    /// itself, the fatal error "attempt to dereference function type." under `qcfuncs`; anything
    /// else the fatal error "Unable to dereference non-pointer type.".
    fn dereference(&mut self, operand: Value, span: Span) -> Checked {
        let flags = self.env.flags_at(span.start);
        let etype = self.etype_of(&operand.ty);
        if flags.has(FteFlag::Qccx) && matches!(etype, Some(Etype::Float | Etype::Integer)) {
            return Ok(Value {
                readonly: false,
                ..Value::of(Type::Simple(SimpleType::Entity))
            });
        }
        match (etype, &operand.ty) {
            (Some(Etype::Pointer), Type::Pointer(pointee)) => Ok(Value {
                readonly: false,
                reference: Reference::dereferenced(operand.label(), self.name_of(&operand)),
                name: operand.name,
                ..Value::of(pointee.as_ref().clone())
            }),
            (Some(Etype::String), _) => Ok(Value {
                readonly: false,
                ..Value::of(Type::Named("__int32".into()))
            }),
            (Some(Etype::Function), _) if flags.has(FteFlag::Qcfuncs) => {
                let message = "attempt to dereference function type.".to_owned();
                self.fatal(Code::E0330, span, message)
            }
            (Some(Etype::Function), _) => Ok(operand),
            (None, _) => Ok(Value::unknown()),
            (Some(_), _) => {
                let message = "Unable to dereference non-pointer type.".to_owned();
                self.fatal(Code::E0330, span, message)
            }
        }
    }

    /// FTEF-16.15: `(x)` of a name that is no type is the value in parentheses, and what the
    /// parser read as the cast's operand follows it: `- e` is a subtraction, `(args)` a call,
    /// `[i]` an index the value does not take, and anything else "Expected punctuation" and
    /// the end of the expression.
    fn parenthesised(
        &mut self,
        cast: &ast::CastExpr,
        def: DefId,
        token: &qc_syntax::SyntaxToken,
    ) -> Checked {
        let value = self.def_value(def, token, false);
        let operand = cast.operand();
        let start = operand
            .as_ref()
            .map_or_else(|| cast.syntax().span(), |o| o.syntax().span());
        let negated = match &operand {
            Some(ast::Expr::Unary(unary)) if unary.op() == Some(UnaryOp::Neg) => {
                Some(self.value(unary.operand())?)
            }
            // `QCC_PR_IncludeChunk` splits a negative number after a value into `-` and the
            // number.
            Some(ast::Expr::Literal(literal)) if literal.syntax().text().starts_with(b"-") => {
                let literal = self.value(operand.clone())?;
                literal.known().map(|c| {
                    Value::constant(match c.ty {
                        ConstType::Float => Constant::float(-c.f()),
                        _ => Constant::int(c.i().wrapping_neg()),
                    })
                })
            }
            _ => None,
        };
        if let Some(rhs) = negated {
            let at = Span::new(start.start, start.start.saturating_add(1));
            return Ok(self
                .operator_at(ast::BinaryOp::Sub, at, &value, &rhs)?
                .unwrap_or_else(Value::unknown));
        }
        match operand {
            Some(ast::Expr::Paren(_)) if !value.ty.is_function() => {
                self.fatal(Code::E0256, start, "not a function".to_owned())
            }
            Some(other @ (ast::Expr::Vector(_) | ast::Expr::Literal(_) | ast::Expr::Name(_))) => {
                let found = first_token(other.syntax()).map_or_default(|t| t.text_lossless());
                if !matches!(other, ast::Expr::Vector(_)) {
                    self.env
                        .report(Code::W0205, start, "Expected punctuation".to_owned());
                }
                let expected = expected_after(cast.syntax());
                // FTEF-18.38: in a definition's value the value ends at the token.
                if expected == ";" && in_definition(cast.syntax()) {
                    if self.stray.is_none() {
                        self.stray = Some((start, found));
                    }
                    return Ok(value);
                }
                if matches!(other, ast::Expr::Vector(_)) {
                    self.statement_before(cast.syntax(), Some(ast::Expr::Cast(cast.clone())));
                }
                self.fatal(
                    Code::E0204,
                    start,
                    format!("expected {expected}, found {found}"),
                )
            }
            _ => Ok(Value::unknown()),
        }
    }

    /// FTEF-30.6: `(TYPE)e`, `QCC_EvaluateCast(e, TYPE, false)`: refused only as "Cannot cast",
    /// a fatal error, and converted by the cast's opcodes, an entity and a float by
    /// `OP_CONV_ITOF` and `OP_CONV_FTOI`. `(vector){x, y, z}` is the vector constructor.
    pub(super) fn cast(&mut self, cast: &ast::CastExpr) -> Checked {
        let span = cast.syntax().span();
        if let Some(ty) = cast.ty()
            && let Some(def) = self.env.reference(ty.syntax().span().start)
            && let Some(token) = first_token(ty.syntax())
        {
            return self.parenthesised(cast, def, &token);
        }
        let to = cast
            .ty()
            .and_then(|ty| self.env.written_type(ty.syntax().span().start));
        let elements: Vec<ast::Expr> = cast
            .syntax()
            .children()
            .filter_map(ast::AggregateInit::cast)
            .flat_map(|init| init.elements().collect::<Vec<_>>())
            .collect();
        let operand = self.value(cast.operand())?;
        if !elements.is_empty() {
            if to.as_ref().and_then(|ty| self.etype_of(ty)) == Some(Etype::Vector) {
                return self.vector(&elements, span);
            }
            for element in &elements {
                self.expr(element)?;
            }
            return Ok(to.map_or_else(Value::unknown, Value::of));
        }
        let Some(to) = to else {
            return Ok(Value::unknown());
        };
        if operand.ty == Type::Unknown {
            return Ok(Value::of(to));
        }
        if self
            .env
            .explicit_cast(self.cast_source(&operand), &to, span)
        {
            return Err(Fatal);
        }
        // FTEF-23.8: a cast to a boolean is its logical truth, of the boolean's parent type.
        if matches!(to.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat)) {
            // The tree records the comparison, which its parent type does not show.
            if let Some((test, _)) = self.etype_of(&operand.ty).and_then(Etype::truth) {
                self.opcodes.insert((span.start, span.end), test);
            }
            return self.convert_to(&operand, &to, span);
        }
        let conversions: &[Op] = match (self.etype_of(&operand.ty), self.etype_of(&to)) {
            (Some(Etype::Entity), Some(Etype::Float)) => &[Op::ConvItof],
            (Some(Etype::Float), Some(Etype::Entity)) => &[Op::ConvFtoi],
            (Some(from), Some(target)) => conversion_opcodes(from, target),
            _ => &[],
        };
        let mut value = operand;
        for &conv in conversions {
            value = self.emit(conv, &value, &Value::unknown(), span)?;
        }
        Ok(Value { ty: to, ..value })
    }

    /// `[x, y, z]`, the vector constructor.
    pub(super) fn vector_expr(&mut self, vector: &ast::VectorExpr) -> Checked {
        let elements: Vec<ast::Expr> = vector.elements().collect();
        self.vector(&elements, vector.syntax().span())
    }

    /// FTEF-30.7: `QCC_PR_GenerateVector`: a component that is no float or integer is cast to a
    /// float (`QCC_EvaluateCast(x, type_float, true)`), and one still not one is the fatal error
    /// "Argument not a single numeric value in vector constructor"; a component left out is a
    /// float 0; three constants are a vector constant; else each component is stored, an integer
    /// with `OP_STORE_IF`.
    fn vector(&mut self, elements: &[ast::Expr], span: Span) -> Checked {
        let float = Type::Simple(SimpleType::Float);
        let mut components = Vec::new();
        for element in elements {
            let value = self.value(Some(element.clone()))?;
            if value.ty == Type::Unknown {
                components.push(None);
                continue;
            }
            let numeric = matches!(
                self.etype_of(&value.ty),
                Some(Etype::Float | Etype::Integer)
            );
            if !numeric && self.env.cast(self.cast_source(&value), &float, span) {
                return Err(Fatal);
            }
            components.push(Some(if numeric {
                value
            } else {
                Value {
                    ty: float.clone(),
                    ..value
                }
            }));
        }
        let Some(values) = components.into_iter().collect::<Option<Vec<Value>>>() else {
            return Ok(Value::of(Type::Simple(SimpleType::Vector)));
        };
        self.vector_of(values, span)
    }

    /// [`Checker::vector`] of its components, each read and a float or an integer.
    fn vector_of(&mut self, mut values: Vec<Value>, span: Span) -> Checked {
        let float = Type::Simple(SimpleType::Float);
        // `[x]` and `[x, y]`: a component left out is `QCC_MakeFloatConst(0)`.
        while values.len() < 3 {
            self.made(Constant::float(0.0));
            values.push(Value::constant(Constant::float(0.0)));
        }
        let known: Option<Vec<Constant>> = values.iter().map(Value::known).collect();
        if let Some([x, y, z]) = known.as_deref() {
            let float_of = |c: &Constant| {
                if c.ty == ConstType::Integer {
                    int_f32(c.i())
                } else {
                    c.f()
                }
            };
            let vector = Constant::vector([float_of(x), float_of(y), float_of(z)]);
            self.made(vector);
            return Ok(Value::constant(vector));
        }
        // Two null components make the vector the third times an axis, `OP_MUL_VF`.
        let null = |at: usize| values.get(at).is_some_and(Value::null);
        for (at, axis) in [
            (0, [1.0, 0.0, 0.0]),
            (1, [0.0, 1.0, 0.0]),
            (2, [0.0, 0.0, 1.0]),
        ] {
            let others = [0, 1, 2].iter().filter(|&&i| i != at).all(|&i| null(i));
            if let Some(value) = values.get(at)
                && others
            {
                let value = value.clone();
                let float = self.supplied(&value, &float, span)?;
                let axis = Constant::vector(axis);
                self.made(axis);
                return self.emit(Op::MulVf, &Value::constant(axis), &float, span);
            }
        }
        // Each component stored to its word of a vector temporary (`QCC_GetTemp(type_vector)`),
        // taken before the first store (QC-21.5).
        // FTE-18.12: the first word's store folds into the statement that made its value when
        // that is the last one (`opt_assignments`), which then writes the word; every later
        // store follows a store. The vector is then taken before that statement.
        // FTEF-27.25: an integer's store is `OP_STORE_IF`, whose value's type is not the
        // word's, so it folds into nothing.
        let converts = values
            .first()
            .is_some_and(|value| self.etype_of(&value.ty) == Some(Etype::Integer));
        let folds = values.first().filter(|_| !converts).and_then(|value| {
            value.made.filter(|&made| {
                value.temp.is_some()
                    && value.temp == self.last_temp
                    && Some(made) == self.last_made()
                    && value.word == 0
                    // Only a statement that writes its value to `c` folds (`last.c != made`).
                    && self.generated.last().is_some_and(|last| last.c == Some(ir::Name::Made(made)))
            })
        });
        let first = folds.unwrap_or_else(|| self.next_made());
        if !self.global {
            let at = self.effects.partition_point(|&(at, _)| at <= first);
            self.effects.insert(at, (first, ir::Effect::Block(3)));
            if let Some(statement) = folds
                .and_then(|made| usize::try_from(made).ok())
                .and_then(|made| self.generated.get_mut(made))
            {
                statement.c = Some(ir::Name::MadeWord(first, 0));
            }
        }
        for (word, value) in (0_u8..).zip(&values) {
            if word == 0 && folds.is_some() {
                continue;
            }
            let to = ir::Name::MadeWord(first, u32::from(word));
            if self.etype_of(&value.ty) == Some(Etype::Integer) {
                self.emit(Op::StoreIf, value, &Value::operand(Some(to)), span)?;
            } else {
                self.generate(Op::StoreF, span);
                self.name_last(Op::StoreF, self.name_of(value), Some(to));
            }
            // The store reads a call's value out of the return global, which no later call
            // then copies (FTE-18.13).
            self.read_returned(value);
        }
        Ok(Value {
            made: (!self.global).then_some(first),
            ..Value::of(Type::Simple(SimpleType::Vector))
        })
    }

    /// FTEF-30.11: `sizeof(TYPE)` and `sizeof e`: an unsigned constant, a string immediate's
    /// length with its NUL, else the bytes of the type, an array's times its length; under
    /// `undefwordsize` the error "sizeof was disabled, use array.length instead." for a type and
    /// "sizeof was disabled." for an expression, whose statements are discarded.
    pub(super) fn sizeof(&mut self, sizeof: &ast::SizeofExpr) -> Checked {
        let span = sizeof.syntax().span();
        let undefined = self.env.flags_at(span.start).has(FteFlag::Undefwordsize);
        if let Some(ty) = sizeof.ty() {
            if undefined {
                let message = "sizeof was disabled, use array.length instead.".to_owned();
                self.env.report(Code::E0326, span, message);
            }
            let ty = self.env.written_type(ty.syntax().span().start);
            return Ok(ty.map_or_else(opaque_uint, |ty| self.size_of(&ty)));
        }
        // "the term should not have side effects, or generate any actual statements."
        // (`numstatements = oldstcount;`): what the operand's statements named is still made.
        let before = self.generated.len();
        // What the checker keeps of a call's value and its copies, by their statements.
        let kept = (
            self.live_return,
            self.live_call,
            self.not_of_return,
            self.unfreed,
            self.copies.len(),
            self.emitted,
        );
        let value = self.expr_of(sizeof.operand())?;
        if self.generated.len() > before {
            // A branch's steps are kept by its statements too, which are gone: an operand
            // that branches is not followed.
            let jumps = |name: Option<ir::Name>| matches!(name, Some(ir::Name::Jump(_)));
            if self
                .generated
                .iter()
                .skip(before)
                .any(|s| jumps(s.a) || jumps(s.b) || jumps(s.c))
            {
                self.followed = false;
            }
            let effects = self.dropped_effects(before);
            self.generated.truncate(before);
            let at = self.next_made();
            self.effects
                .extend(effects.into_iter().map(|effect| (at, effect)));
            self.last_temp = None;
            let (live_return, live_call, not_of_return, unfreed, copies, emitted) = kept;
            self.live_return = live_return;
            self.live_call = live_call;
            self.not_of_return = not_of_return;
            self.unfreed = unfreed;
            self.copies.truncate(copies);
            self.emitted = emitted;
        }
        if let Some(text) = sizeof
            .operand()
            .and_then(|e| string_immediate(&e, self.function_name()))
        {
            let bytes = u32::try_from(text.len()).unwrap_or(u32::MAX);
            return Ok(Value::constant(Constant::uint(bytes.saturating_add(1))));
        }
        if undefined {
            self.env
                .report(Code::E0326, span, "sizeof was disabled.".to_owned());
        }
        if value.ty == Type::Unknown {
            return Ok(opaque_uint());
        }
        // FTEF-30.11: an array's size is its length times its element's.
        if value.is_array_head() {
            let element = self.size_of(&value.ty).known();
            let bytes = self
                .head_length(&value)
                .zip(element)
                .and_then(|(length, element)| length.checked_mul(element.u()));
            return Ok(bytes.map_or_else(opaque_uint, |b| Value::constant(Constant::uint(b))));
        }
        Ok(self.size_of(&value.ty))
    }

    /// The bytes a value of `ty` takes as `sizeof` counts them: `bits / 8` for a type whose bits
    /// are no whole words, else `VMWORDSIZE` per word (FTEF-6.13); a type whose layout the model
    /// does not follow is no known constant.
    fn size_of(&self, ty: &Type) -> Value {
        let bytes = self.env.layout(ty).and_then(|layout| {
            if layout.bits & 31 == 0 {
                layout.words.checked_mul(WORD_BYTES)
            } else {
                Some(layout.bits >> 3)
            }
        });
        bytes.map_or_else(opaque_uint, |bytes| Value::constant(Constant::uint(bytes)))
    }

    /// FTEF-30.11: `_length(e)`: an array's length, a constant string's length without its NUL, a
    /// vector's 3; a string that is no constant is the fatal error "_length(string) requires an
    /// initialised constant", any other type "_length() unsupported argument type for
    /// intrinsic".
    pub(super) fn length(&mut self, operand: Option<ast::Expr>, span: Span) -> Checked {
        let text = operand
            .as_ref()
            .and_then(|e| string_immediate(e, self.function_name()));
        let value = self.expr_of(operand)?;
        if value.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        let length = |n: usize| Value::constant(Constant::int(i32::try_from(n).unwrap_or(0)));
        // FTEF-30.11: a definition's array is its constant length; a member array's is not.
        if value.is_array_head() {
            return Ok(match (&value.reference, self.head_length(&value)) {
                (Reference::ArrayHead(None), Some(n)) => length(usize::try_from(n).unwrap_or(0)),
                _ => member::length(),
            });
        }
        match self.etype_of(&value.ty) {
            Some(Etype::String) => match (text, value.constness) {
                (Some(text), _) => Ok(length(text.len())),
                (None, Constness::Variable) => {
                    let message = "_length(string) requires an initialised constant".to_owned();
                    self.fatal(Code::E0334, span, message)
                }
                (None, Constness::Known(_) | Constness::Opaque) => Ok(member::length()),
            },
            Some(Etype::Vector) => Ok(length(3)),
            _ => {
                let message = "_length() unsupported argument type for intrinsic".to_owned();
                self.fatal(Code::E0334, span, message)
            }
        }
    }
}

/// Whether `-` and `+` take a value of basic type `etype`.
const fn signed_arithmetic(etype: Etype) -> bool {
    matches!(
        etype,
        Etype::Float
            | Etype::Double
            | Etype::Vector
            | Etype::Integer
            | Etype::Uint
            | Etype::Int64
            | Etype::Uint64
    )
}

/// 1 or -1 as a float.
const fn step_f32(increment: bool) -> f32 {
    if increment { 1.0 } else { -1.0 }
}

/// C's `(float)` of an `int`.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEF-30.7: QCC_Eval_Float of an integer constant is C's int to float"
)]
const fn int_f32(value: i32) -> f32 {
    value as f32
}

/// The text of a string literal `expr` is, without its quotes, with adjacent parts joined.
///
/// FTEF-14.81: a part that is `__FUNC__` is `function`.
pub(super) fn string_immediate(expr: &ast::Expr, function: &str) -> Option<String> {
    let ast::Expr::Literal(literal) = expr else {
        return None;
    };
    if literal.kind() != Some(ast::LiteralKind::String) {
        return None;
    }
    let mut text = String::new();
    for token in literal.syntax().child_tokens() {
        if token.kind() == qc_syntax::SyntaxKind::Name {
            text.push_str(function);
            continue;
        }
        let part = token.text_lossless();
        text.push_str(
            part.get(1..part.len().saturating_sub(1))
                .unwrap_or_default(),
        );
    }
    Some(text)
}

/// An unsigned constant whose value the model does not know.
fn opaque_uint() -> Value {
    Value {
        constness: Constness::Opaque,
        ..Value::constant(Constant::uint(0))
    }
}

/// The first token of `node` that is no trivia.
fn first_token(node: &qc_syntax::SyntaxNode) -> Option<qc_syntax::SyntaxToken> {
    node.descendants_with_tokens().find_map(|e| match e {
        qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t),
        qc_syntax::SyntaxElement::Token(_) | qc_syntax::SyntaxElement::Node(_) => None,
    })
}
