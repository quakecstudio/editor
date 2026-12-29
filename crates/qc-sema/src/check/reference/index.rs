// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseRefArrayPointer

//! An index in brackets, `base[index]`: into an array, a vector, a pointer, a string or a member's
//! array, with its bounds checked where they are known.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast;
use qc_syntax::ast::{AstNode as _, BinaryOp};
use qc_types::c_int;

use super::{expected_after, in_definition};
use crate::VECTOR_WORDS;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::pointer::Pointee;
use crate::check::{MemberArray, MemberStart, Reference, Sym, Value};
use crate::ty::{SimpleType, Type};

/// `(unsigned)QCC_Eval_Int` of a double index, as [`f32_index`] (FTEF-31.8).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEF-31.8: QCC_Eval_Int of a double is C's double to 64-bit conversion"
)]
pub(in crate::check) const fn f64_index(value: f64) -> i32 {
    c_int(value as i64)
}

/// `(unsigned)QCC_Eval_Int` of a float index: C's `(pint64_t)` of it, saturating on the arm64
/// build the differential is recorded on, then its low word (FTEF-31.8).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEF-31.8: QCC_Eval_Int of a float is C's float to 64-bit conversion"
)]
pub(in crate::check) const fn f32_index(value: f32) -> i32 {
    c_int(value as i64)
}

/// C's `(float)` of a small `int`.
#[expect(
    clippy::cast_precision_loss,
    reason = "spec FTEF-31.2: an element's size in words is exact as a float"
)]
const fn int_f32(value: i32) -> f32 {
    value as f32
}

impl Checker<'_> {
    /// FTEF-31.2: `base[index]` (`QCC_PR_ParseRefArrayPointer`): an array's element, with the
    /// warning "(constant) array index out of bounds (0 <= I < N)" for a constant index past
    /// its end and the index scaled by an element of more than one word; what a pointer points
    /// at; a string's character, or under `qccx` the string offset; a vector's or a `.vector`
    /// field's component, a constant index past 2 the fatal error "(vector) array index out of
    /// bounds" or "(.vector) ..."; anything else is no array, and FTEQCC's parser stops at the
    /// `[`, "expected ;, found [".
    pub(in crate::check) fn index(&mut self, index: &ast::IndexExpr) -> Checked {
        let span = index.syntax().span();
        let base = self.expr_of(index.base())?;
        let base = self.array_type_member(base, span)?;
        // FTEF-24.18: under `qccx` an entity's `[` or `^[` selects a field.
        let bracket = index
            .caret()
            .or_else(|| index.syntax().token_of(qc_syntax::SyntaxKind::LBracket))
            .map_or(span, |token| token.span());
        if let Some(field) = self.qccx_field(&base, index, bracket)? {
            return Ok(field);
        }
        // `e^[x]` of a value that is no entity is `^` of it and the vector `[x]`.
        if index.caret().is_some() {
            let lhs = self.read(base, span)?;
            let rhs = self.value(index.index())?;
            let value = self.operator_at(BinaryOp::BitXor, bracket, &lhs, &rhs)?;
            return Ok(value.unwrap_or_else(Value::unknown));
        }
        let at = self.value(index.index())?;
        self.end_of_construct()?;
        if base.ty == Type::Unknown || at.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        let constant = match at.known() {
            Some(c) => Some(match c.eval_int() {
                Some(i) => i,
                None => {
                    // `QCC_Eval_Int`'s default, once for the bounds and once as the element is
                    // read, for an array's, a vector's and a `.vector` field's index (FTEF-31.8).
                    let evaluated = base.is_array_head()
                        || matches!(self.etype_of(&base.ty), Some(Etype::Vector))
                        || matches!(&base.ty, Type::Field(held) if self.etype_of(held) == Some(Etype::Vector));
                    if evaluated {
                        for _ in 0..2 {
                            let message = "Unable to evaluate to numeric constant".to_owned();
                            self.env.report(Code::E0360, span, message);
                        }
                    }
                    0
                }
            }),
            None => None,
        };
        let label = base.label();
        // FTEF-10.7: an accessor member's index, or an accessor's indexer, `get T[index]`.
        if let Some(element) = self.accessor_index(&base, &at, index.syntax().span())? {
            return Ok(element);
        }
        if let Reference::Field(field) = &base.reference
            && let Some(array) = field.array.clone()
            && let Some(def) = field.def
        {
            let field = (field.as_ref().clone(), array, def);
            return self.struct_field_element(&base, field, (at, constant), span);
        }
        // An array of fields, `this.arr[i]`: the field the index selects, an entity's field to
        // read or store.
        if let Reference::Field(field) = &base.reference
            && let Some(def) = field.def
            && self.env.is_array(def)
        {
            let length = self.env.array_length(def);
            self.bounds(constant, length, span);
            let at = self.bound_checked(at, constant, length, span)?;
            // The index counts elements of the field's type, a vector's three words each.
            let at = self.scaled_index(&base.ty, at, span)?;
            return self.field_array_element(base.clone(), def, &at, span);
        }
        if base.is_array_head() {
            let length = self.head_length(&base);
            self.bounds(constant, length, span);
            let at = self.bound_checked(at, constant, length, span)?;
            let at = match &base.reference {
                Reference::ArrayHead(Some(member)) if member.through.is_some() => {
                    let at = self.pointer_index(&base.ty, at, span)?;
                    self.member_array_index(member, &at, &base.ty, span)?
                }
                Reference::ArrayHead(Some(member)) => {
                    let at = self.scaled_index(&base.ty, at, span)?;
                    self.member_array_index(member, &at, &base.ty, span)?
                }
                _ => self.scaled_index(&base.ty, at, span)?,
            };
            if let Reference::ArrayHead(Some(MemberArray {
                through: Some(pointer),
                ..
            })) = &base.reference
            {
                return Ok(Value {
                    readonly: false,
                    reference: Reference::pointer(label, Some(at), Some(pointer)),
                    ..Value::of(base.ty)
                });
            }
            return Ok(Value {
                reference: Reference::element(label, at, false),
                ..base
            });
        }
        match (self.etype_of(&base.ty), &base.ty) {
            (Some(Etype::Pointer), Type::Pointer(pointee)) => {
                let at = self.pointer_index(pointee, at, span)?;
                let pointer = self.read(base.clone(), span)?;
                Ok(Value {
                    readonly: false,
                    reference: Reference::pointer(label, Some(at), Some(&pointer)),
                    ..Value::of(pointee.as_ref().clone())
                })
            }
            (Some(Etype::String), _) => {
                let string = self.read(base, span)?;
                self.string_index(string, at, span)
            }
            // An entity's `.vector` field indexed is the field's component, `e.(fv[i])`.
            (Some(Etype::Vector), _) if matches!(base.reference, Reference::Field(_)) => {
                let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
                self.field_vector_index(&base, label, at, constant, span)
            }
            (Some(Etype::Vector), _) => {
                // A vector in parentheses is read before it is indexed (FTEF-31.27).
                let element = matches!(&base.reference, Reference::Element(e) if !e.vector);
                let base = if element && matches!(index.base(), Some(ast::Expr::Paren(_))) {
                    self.read(base, span)?
                } else {
                    base
                };
                self.vector_index(base, label, at, constant, span)
            }
            (Some(Etype::Field), Type::Field(held))
                if self.etype_of(held) == Some(Etype::Vector) =>
            {
                if constant.is_some_and(|i| u32::from_le_bytes(i.to_le_bytes()) >= VECTOR_WORDS) {
                    let message = "(.vector) array index out of bounds".to_owned();
                    return self.fatal(Code::E0333, span, message);
                }
                let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
                Ok(Value {
                    reference: Reference::element(label, at, false),
                    ..Value {
                        name: base.name,
                        sym: base.sym,
                        readonly: base.readonly,
                        ..Value::of(Type::Field(Type::Simple(SimpleType::Float).into()))
                    }
                })
            }
            _ => {
                // FTEF-18.38: in a definition's value the value ends before the `[`.
                if expected_after(index.syntax()) == ";" && in_definition(index.syntax()) {
                    if self.held.stray.is_none() {
                        self.held.stray = Some((span, "[".to_owned()));
                    }
                    return Ok(base);
                }
                self.statement_before(index.syntax(), index.base());
                let expected = expected_after(index.syntax());
                let message = format!("expected {expected}, found [");
                self.fatal(Code::E0204, span, message)
            }
        }
    }

    /// The length of the array `head` names bare: a member array's as its struct declares it,
    /// else its definition's.
    pub(in crate::check) fn head_length(&self, head: &Value) -> Option<u32> {
        match &head.reference {
            Reference::ArrayHead(Some(member)) => member.length,
            _ => head.sym.def().and_then(|def| self.env.array_length(def)),
        }
    }

    /// FTEF-31.24: an index that is no constant, on a target with `OP_BOUNDCHECK` and with the
    /// `boundchecks` flag on, as it is by default, is made an integer and checked against `length`
    /// by `OP_BOUNDCHECK` of the index and the length written as the operand itself; the
    /// integer is the index from then on.
    pub(super) fn bound_checked(
        &mut self,
        at: Value,
        constant: Option<i32>,
        length: Option<u32>,
        span: Span,
    ) -> Checked {
        if length.is_none() {
            return Ok(at);
        }
        if constant.is_some()
            || self.global
            || !self.env.target_at(span.start).valid(Op::Boundcheck)
            || !self.env.flags_at(span.start).has(FteFlag::Boundchecks)
        {
            return Ok(at);
        }
        let at = self.converted(&at, Etype::Integer, span)?;
        self.wrote();
        Ok(at)
    }

    /// "(constant) array index out of bounds (0 <= I < N)" for a constant index past an array's
    /// end.
    pub(super) fn bounds(&mut self, constant: Option<i32>, length: Option<u32>, span: Span) {
        if let (Some(i), Some(length)) = (constant, length)
            && u32::from_le_bytes(i.to_le_bytes()) >= length
        {
            let message = format!("(constant) array index out of bounds (0 <= {i} < {length})");
            self.env.report(Code::W0249, span, message);
        }
    }

    /// FTEF-6.49: a member array's index added to the member's word, `idx` an `int` on a target
    /// with `OP_ADD_I` and else a float: `OP_ADD_F` of two floats, else `OP_ADD_I` of both made
    /// integers. Through a pointer the word is counted in the units of `element`, the array's
    /// element type, `ofs*=(32/p->type->align)` (FTEF-6.53).
    pub(super) fn member_array_index(
        &mut self,
        member: &MemberArray,
        at: &Value,
        element: &Type,
        span: Span,
    ) -> Checked {
        let int_target = self.env.target_at(span.start).valid(Op::AddI);
        let word = match &member.start {
            // The struct an element at an index that is no constant: that index plus this, both
            // integers when either is one and the target adds them, else as floats.
            MemberStart::Index(outer)
                if int_target
                    && [&outer.ty, &at.ty]
                        .into_iter()
                        .any(|ty| self.etype_of(ty) == Some(Etype::Integer)) =>
            {
                let outer = self.converted(outer, Etype::Integer, span)?;
                let at = self.converted(at, Etype::Integer, span)?;
                return self.emit(Op::AddI, &outer, &at, span);
            }
            MemberStart::Index(outer) => return self.joined_index(outer, at, span),
            MemberStart::Word(word) => {
                let units = if member.through.is_some() {
                    WORD_ALIGNMENT
                        .checked_div(self.align_of(element))
                        .unwrap_or(1)
                } else {
                    1
                };
                i32::try_from(word.saturating_mul(units)).unwrap_or(i32::MAX)
            }
        };
        let offset = if int_target {
            Value::constant(Constant::int(word))
        } else {
            Value::constant(Constant::float(int_f32(word)))
        };
        if !int_target && self.etype_of(&at.ty) == Some(Etype::Float) {
            return self.emit(Op::AddF, &offset, at, span);
        }
        let offset = self.converted(&offset, Etype::Integer, span)?;
        let at = self.converted(at, Etype::Integer, span)?;
        self.emit(Op::AddI, &offset, &at, span)
    }

    /// An index `by` further on than `index` (`/*calc the new index*/`): `OP_ADD_F` when both
    /// are floats, else `OP_ADD_I` of both made integers, `index` first.
    pub(super) fn joined_index(&mut self, index: &Value, by: &Value, span: Span) -> Checked {
        let float = Some(Etype::Float);
        if self.etype_of(&index.ty) == float && self.etype_of(&by.ty) == float {
            return self.emit(Op::AddF, index, by, span);
        }
        let index = self.converted(index, Etype::Integer, span)?;
        let by = self.converted(by, Etype::Integer, span)?;
        self.emit(Op::AddI, &index, &by, span)
    }

    /// FTEF-31.7: an array's or a pointer's index scaled to words by the size of what it
    /// selects (`t->size`) when that is more than one word, `OP_MUL_F` for a float index, else
    /// the index made an integer and `OP_MUL_I`; an index of a narrow type (`t->bits`) is made an
    /// integer and multiplied by one, which emits nothing.
    pub(super) fn scaled_index(&mut self, element: &Type, at: Value, span: Span) -> Checked {
        let words = match self.pointee(&Type::Pointer(element.clone().into())) {
            Pointee::Bits(_) => return self.converted(&at, Etype::Integer, span),
            Pointee::Words(Some(words)) if words > 1 => words,
            Pointee::Void | Pointee::Words(_) => return Ok(at),
        };
        if self.etype_of(&at.ty) == Some(Etype::Float) {
            let size = Value::constant(Constant::float(int_f32(words)));
            return self.emit(Op::MulF, &at, &size, span);
        }
        let at = self.converted(&at, Etype::Integer, span)?;
        self.emit(Op::MulI, &at, &Value::constant(Constant::int(words)), span)
    }

    /// FTEF-6.53: the index of an element reached through a pointer: of a type with bits of
    /// its own (`t->bits`), a struct or union of 8- and 16-bit members, made an integer and
    /// counted in its alignment's units, `OP_MUL_I` by `t->bits/t->align`, which for one unit
    /// emits nothing; else [`Self::scaled_index`]. A definition's array keeps a word for each
    /// such element, as FTEF-6.54 has it.
    fn pointer_index(&mut self, element: &Type, at: Value, span: Span) -> Checked {
        let Some(layout) = self.env.layout(element).filter(|l| l.bits != 0) else {
            return self.scaled_index(element, at, span);
        };
        let at = self.converted(&at, Etype::Integer, span)?;
        let units = layout.bits.checked_div(layout.align).unwrap_or(1);
        if units == 1 {
            return Ok(at);
        }
        let units = Value::constant(Constant::int(i32::try_from(units).unwrap_or(i32::MAX)));
        self.emit(Op::MulI, &at, &units, span)
    }

    /// FTEF-31.2: a string's index: under `qccx` the string offset, a float index the warning
    /// "string offsetting emulation: denormals are unsafe" and `OP_ADD_F`, else `OP_ADD_I`; else
    /// its character, a float for a float index and an integer otherwise.
    fn string_index(&mut self, string: Value, at: Value, span: Span) -> Checked {
        let float_index = self.etype_of(&at.ty) == Some(Etype::Float);
        if self.env.flags_at(span.start).has(FteFlag::Qccx) {
            let offset = if float_index {
                let message = "string offsetting emulation: denormals are unsafe".to_owned();
                self.env.report(Code::W0237, span, message);
                self.emit(Op::AddF, &string, &at, span)?
            } else {
                let at = self.converted(&at, Etype::Integer, span)?;
                self.emit(Op::AddI, &string, &at, span)?
            };
            return Ok(Value {
                ty: Type::Simple(SimpleType::String),
                ..offset
            });
        }
        let ty = if float_index {
            Type::Simple(SimpleType::Float)
        } else {
            Type::Named("__int32".into())
        };
        // The character keeps what names the string, which its load reads (FTEF-31.18).
        let plain = Value::of(ty.clone());
        Ok(Value {
            ty,
            constness: plain.constness,
            reference: Reference::Character(Box::new(at)),
            ..string
        })
    }

    /// FTEF-6.49: the pointer `pointer` itself as the address `&p[0]` or `&ps->arr` at no
    /// words, a pointer to `pointee` ([`Value::named_pointer`]). The result of the last
    /// statement keeps its temporary, which a store folds into as into the pointer's own
    /// (`opt_assignments`).
    pub(super) fn pointer_itself(&self, pointee: &Type, pointer: Option<&Value>) -> Value {
        let last = pointer.is_some_and(|p| p.temp.is_some() && p.temp == self.emission.last_temp);
        Value {
            temp: if last { self.emission.last_temp } else { None },
            ..Value::named_pointer(pointee.clone(), pointer)
        }
    }

    /// A vector that is no entity's field at the index `at`, `constant` when it is one: its
    /// component, a float (FTEF-31.9, FTEF-31.25, FTEF-31.27, FTEF-31.47).
    fn vector_index(
        &mut self,
        base: Value,
        label: String,
        at: Value,
        constant: Option<i32>,
        span: Span,
    ) -> Checked {
        if constant.is_some_and(|i| u32::from_le_bytes(i.to_le_bytes()) >= VECTOR_WORDS) {
            let message = "(vector) array index out of bounds".to_owned();
            return self.fatal(Code::E0333, span, message);
        }
        // FTEF-31.47: a vector that is an array's element is indexed from the element.
        if let Some(component) = self.element_component(&base, &label, &at, constant, span)? {
            return Ok(component);
        }
        let base = base.placed();
        // FTEF-31.25: through a pointer, the float at the vector's word plus the index.
        if let (Reference::Pointer(_), Some(word)) = (
            &base.reference,
            constant.and_then(|i| u32::try_from(i).ok()),
        ) {
            return self.pointer_component(base, word, span);
        }
        // FTEF-31.27: a call's vector, or one a statement made, is that word of it.
        if let Some(component) = self.value_component(&base, constant) {
            return Ok(component);
        }
        // FTEF-31.9: a constant vector's component at a constant index is a constant,
        // read through the vector at the index (`REF_ARRAY`), which a call does not fold
        // (FTEF-32.17).
        let component = base.known().zip(constant).and_then(|(vector, i)| {
            usize::try_from(i)
                .ok()
                .filter(|&i| vector.v().get(i).is_some())
                .map(|i| (vector, i))
        });
        if let Some((vector, word)) = component {
            let reference = Reference::element(label, at, true);
            return Ok(self.constant_component(&base, vector, word, reference));
        }
        let at = self.bound_checked(at, constant, Some(VECTOR_WORDS), span)?;
        // FTEF-31.47: a vector at a word of its definition past the first, a struct's member,
        // indexed at an index that is no constant is the definition whole at that word plus the
        // index (`idx = QCC_PR_Statement(&pr_opcodes[OP_ADD_I], idx, tmp, NULL)`), where the
        // target indexes an array's words.
        if let Sym::Def(def, constant_def, word) = base.sym
            && word != 0
            && constant.is_none()
            && !self.global
            && self.env.target_at(span.start).indexes_words()
        {
            let word = Value::constant(Constant::int(i32::try_from(word).unwrap_or(i32::MAX)));
            let index = self.joined_index(&word, &at, span)?;
            return Ok(Value {
                reference: Reference::element(label, index, false),
                name: base.name,
                sym: Sym::Def(def, constant_def, 0),
                readonly: base.readonly,
                ..Value::of(Type::Simple(SimpleType::Float))
            });
        }
        Ok(Value {
            reference: Reference::element(label, at, true),
            ..Value {
                name: base.name,
                sym: base.sym,
                readonly: base.readonly,
                ..Value::of(Type::Simple(SimpleType::Float))
            }
        })
    }

    /// FTEF-31.47: the component at `at` of the vector `base` that is an array's element at an
    /// index that is no constant: the float at that index plus this one. `None` for any other
    /// vector.
    fn element_component(
        &mut self,
        base: &Value,
        label: &str,
        at: &Value,
        constant: Option<i32>,
        span: Span,
    ) -> Result<Option<Value>, Fatal> {
        let index = match &base.reference {
            Reference::Element(element) if !element.vector && element.index.known().is_none() => {
                &element.index
            }
            _ => return Ok(None),
        };
        if self.global {
            return Ok(None);
        }
        // A target that reads elements by the array's functions divides the index by the
        // element's words for them (`OP_DIV_F`), which is not modelled.
        if !self.env.target_at(span.start).indexes_words() {
            return Ok(None);
        }
        let at = self.bound_checked(at.clone(), constant, Some(VECTOR_WORDS), span)?;
        let index = self.joined_index(index, &at, span)?;
        Ok(Some(Value {
            reference: Reference::element(label.to_owned(), index, false),
            name: base.name.clone(),
            sym: base.sym,
            readonly: base.readonly,
            ..Value::of(Type::Simple(SimpleType::Float))
        }))
    }
}
