// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_RefToDef

//! References as FTEQCC builds, reads and stores them (FTEF-31): an index into an array, a
//! vector, a pointer or a string; the read that loads what a reference names; the address of a
//! reference; and the stores to an array's element and a string's character.

mod address;
pub(super) mod array;
pub(super) mod index;
mod load;
pub(super) mod narrow;
mod store;

pub(super) use index::{f32_index, f64_index};
pub(super) use narrow::narrow_bits;

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::SyntaxKind;
use qc_syntax::ast::{self, AstNode as _, BinaryOp, UnaryOp};
use qc_syntax::c_scalar::CScalar;

use crate::VECTOR_WORDS;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker};
use crate::check::{FieldRef, Reference, Sym, Value};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// The value of `expr`, read (`QCC_PR_Expression`, `QCC_RefToDef`).
    pub(super) fn value(&mut self, expr: Option<ast::Expr>) -> Checked {
        let Some(expr) = expr else {
            return Ok(Value::unknown());
        };
        // `match` rather than `?`, which keeps the frame every nested expression adds small
        // (QC-27.15).
        match self.expr(&expr) {
            Ok(reference) => self.read(reference, expr.syntax().span()),
            Err(fatal) => Err(fatal),
        }
    }

    /// FTEF-31.1: `QCC_RefToDef`, what a reference names, read: an array named bare is its
    /// address (FTEF-31.4); an element at an index that is no constant is loaded as the target
    /// allows (FTEF-31.2); what a pointer points at is loaded by the `OP_LOADP_*` of its type,
    /// a `void` or `variant` "ptr-to-variants must be cast to a different type before being
    /// read" (FTEF-31.3); a string's character by `OP_LOADP_C` or `OP_LOADP_U8`.
    pub(super) fn read(&mut self, value: Value, span: Span) -> Checked {
        if value.ty == Type::Unknown {
            return Ok(value);
        }
        // FTEF-6.15: a bitfield's word is read, then its bits by `OP_BITEXTEND_*`
        // (`QCC_BitfieldToDef`); through a pointer it is loaded by its width.
        if let Some(bitfield) = value.bitfield
            && !matches!(value.reference, Reference::Pointer(_))
        {
            // FTEF-31.46: DarkPlaces' `QCC_LoadFromArray(ref->base, ref->index, ref->cast, ...)`
            // reads the bitfield's own type, which no `OP_GLOAD_*` reads.
            if let Reference::Element(element) = &value.reference
                && element.index.known().is_none()
                && !self.global
                && self.reads_by_global_number(span)
            {
                self.global_load(&value, span)?;
            }
            let word = self.read(
                Value {
                    ty: word_type(&value.ty),
                    bitfield: None,
                    ..value
                },
                span,
            )?;
            let op = if bitfield.signed {
                Op::BitextendI
            } else {
                Op::BitextendU
            };
            // `QCC_MakeUIntConst((bitofs<<8)|bits)`.
            let mask = bitfield
                .offset
                .checked_shl(8)
                .map_or(bitfield.bits, |high| high | bitfield.bits);
            let mask = Value::constant(Constant::uint(mask));
            let extended = self.emit(op, &word, &mask, span)?;
            return Ok(Value {
                ty: word.ty,
                ..extended
            });
        }
        match value.reference.clone() {
            Reference::Global => self.extend_narrow(value, span),
            Reference::Accessor(accessor) => self.accessor_get(&value, &accessor, span),
            // FTEF-9.28: a nonvirtual member read through an object is its function, the
            // constant `CLASS::NAME` (`REF_NONVIRTUAL`), which has no field to load.
            Reference::Field(field)
                if let Some(def) = field.def
                    && self.env.definition(def).is_some_and(|d| {
                        d.member_of.is_some() && d.kind == crate::DefKind::Function
                    }) =>
            {
                Ok(Value {
                    constness: self.env.constness(def),
                    sym: Sym::Def(def, true, 0),
                    readonly: true,
                    reference: Reference::Global,
                    ..Value::of(value.ty)
                })
            }
            Reference::Field(_) => {
                // FTEF-2.12: `QCC_PR_ExpandField` has no load of an 8- or 16-bit integer.
                if narrow_bits(&value.ty).is_some() {
                    let message = format!(
                        "QCC_PR_ExpandField: invalid field type {}",
                        self.env.type_name(&value.ty)
                    );
                    return self.fatal(Code::E0358, span, message);
                }
                // FTEF-6.34: a struct's or a union's is loaded in pieces into a temporary; one
                // that is one piece is the load of its size, as any field's.
                let structured =
                    matches!(self.etype_of(&value.ty), Some(Etype::Struct | Etype::Union));
                let one_load = self.one_field_load(&value.ty, span).filter(|_| structured);
                if structured
                    && one_load.is_none()
                    && !self.global
                    && let Reference::Field(field) = &value.reference
                {
                    let field = field.as_ref().clone();
                    self.load_field_words(&field);
                    return Ok(Value {
                        reference: Reference::Global,
                        sym: Sym::Temp,
                        temp: None,
                        returned: false,
                        ..value
                    });
                }
                // FTEF-34.9: an entity's field is loaded by `OP_LOAD_*` of its type.
                let load = match self.etype_of(&value.ty) {
                    Some(Etype::Vector) => Op::LoadV,
                    Some(Etype::String) => Op::LoadS,
                    Some(Etype::Entity) => Op::LoadEnt,
                    // A variant's by `OP_LOAD_FLD` (`case ev_variant:`).
                    Some(Etype::Field | Etype::Variant) => Op::LoadFld,
                    Some(Etype::Function) => Op::LoadFnc,
                    Some(Etype::Integer | Etype::Uint) => Op::LoadI,
                    Some(Etype::Pointer) => Op::LoadP,
                    Some(Etype::Int64 | Etype::Uint64 | Etype::Double) => Op::LoadI64,
                    _ => one_load.unwrap_or(Op::LoadF),
                };
                // Emitted, or on a target without it as `QCC_PR_StatementFlags` replaces it:
                // `OP_LOAD_I` and `OP_LOAD_P` as `OP_LOAD_F`, `OP_LOAD_I64` as two plain
                // `OP_LOAD_FLD`s (FTEF-27.9, FTEF-27.11).
                // The value read is the load's temporary (FTEF-27.16).
                let loaded = self.emit(load, &Value::unknown(), &Value::unknown(), span)?;
                // A load of a call's entity reads it out of the return global.
                if let Reference::Field(field) = &value.reference
                    && field.entity_returned
                {
                    self.emission.live_return = false;
                }
                // The loaded value is the load's, which no later read loads again.
                Ok(Value {
                    temp: loaded.temp,
                    reference: Reference::Global,
                    ..value
                })
            }
            Reference::ArrayHead(_) => {
                let address = self.address_of(&value, span)?;
                Ok(address)
            }
            Reference::Element(element) => self.read_element(value, &element, span),
            Reference::Pointer(pointer) => {
                // `QCC_SupplyConversion(ref->index, ev_integer, true)`.
                let index = match &pointer.index {
                    Some(index) if self.etype_of(&index.ty) != Some(Etype::Integer) => {
                        let int = Type::Named("__int32".into());
                        Some(self.supplied(index, &int, span)?)
                    }
                    index => index.clone(),
                };
                self.load_from_pointer(value, index.as_ref(), span)
            }
            Reference::Character(index) => {
                let float_index = self.etype_of(&index.ty) == Some(Etype::Float);
                // `QCC_SupplyConversion(ref->index, ev_integer, true)` for `OP_LOADP_U8`.
                let index = if float_index {
                    *index
                } else {
                    self.supplied(&index, &Type::Named("__int32".into()), span)?
                };
                let op = if float_index { Op::LoadpC } else { Op::LoadpU8 };
                let string = Value {
                    ty: Type::Simple(SimpleType::String),
                    reference: Reference::Global,
                    ..value.clone()
                };
                // FTEF-31.18: the load's own type, an emulated `OP_LOADP_U8`'s the `__uint32` of
                // its last shift.
                self.emit(op, &string, &index, span)
            }
        }
    }

    /// FTEF-6.34: the one load that reads a struct or a union of `ty`'s words from a field:
    /// `OP_LOAD_V` for three, `OP_LOAD_I64` for two where the target has it, `OP_LOAD_F` for
    /// one; `None` for one read in more pieces.
    fn one_field_load(&self, ty: &Type, span: Span) -> Option<Op> {
        match self.env.layout(ty).map_or(1, |layout| layout.words) {
            VECTOR_WORDS => Some(Op::LoadV),
            2 if self.env.target_at(span.start).valid(Op::LoadI64) => Some(Op::LoadI64),
            1 => Some(Op::LoadF),
            _ => None,
        }
    }

    /// FTEF-6.34: `QCC_PR_ExpandField` of a struct or a union: its words loaded from the
    /// entity into a temporary, statements that make no temporary a store folds into.
    fn load_field_words(&mut self, field: &FieldRef) {
        if field.entity_returned {
            self.emission.live_return = false;
        }
        self.wrote();
        self.emission.last_temp = None;
    }

    /// FTEF-18.37: where FTEQCC's expression ends at the `[` or `.` after `base`, its statement
    /// is `base` alone when `base` starts it, which "does not do anything" unless it calls or
    /// stores. The parser, which reads the whole statement, warns of it only when the whole does
    /// nothing; here it is warned of when the whole does something.
    pub(super) fn statement_before(
        &mut self,
        node: &qc_syntax::SyntaxNode,
        base: Option<ast::Expr>,
    ) {
        let Some(base) = base else {
            return;
        };
        let Some(statement) = node.ancestors().find(|n| n.kind() == SyntaxKind::ExprStmt) else {
            return;
        };
        let start = |n: &qc_syntax::SyntaxNode| first_token_start(n);
        if start(&statement) != start(base.syntax()) || does_something(base.syntax()) {
            return;
        }
        if does_something(&statement) {
            let message = "Statement does not do anything".to_owned();
            self.env.report(Code::W0313, base.syntax().span(), message);
        }
    }
}

/// Whether `node` is in the value of a definition, local or global, with no statement between.
pub(super) fn in_definition(node: &qc_syntax::SyntaxNode) -> bool {
    node.ancestors()
        .map(|ancestor| ancestor.kind())
        .find(|&k| {
            matches!(k, SyntaxKind::LocalDecl | SyntaxKind::Declaration) || ast::Stmt::can_cast(k)
        })
        .is_some_and(|k| matches!(k, SyntaxKind::LocalDecl | SyntaxKind::Declaration))
}

/// Where the first token of `node` that is no trivia starts.
fn first_token_start(node: &qc_syntax::SyntaxNode) -> Option<usize> {
    node.descendants_with_tokens().find_map(|e| match e {
        qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t.span().start),
        qc_syntax::SyntaxElement::Token(_) | qc_syntax::SyntaxElement::Node(_) => None,
    })
}

/// Whether `node` calls a function or stores, which makes a statement of it do something
/// (`qcc_usefulstatement`).
fn does_something(node: &qc_syntax::SyntaxNode) -> bool {
    node.descendants().any(|n| match n.kind() {
        SyntaxKind::CallExpr | SyntaxKind::PostfixExpr => true,
        SyntaxKind::BinaryExpr => ast::BinaryExpr::cast(n)
            .and_then(|b| b.op())
            .is_some_and(|op| {
                matches!(
                    op,
                    BinaryOp::Assign
                        | BinaryOp::AddAssign
                        | BinaryOp::SubAssign
                        | BinaryOp::MulAssign
                        | BinaryOp::DivAssign
                        | BinaryOp::BitAndAssign
                        | BinaryOp::BitOrAssign
                        | BinaryOp::BitClearAssign
                        | BinaryOp::BitXorAssign
                        | BinaryOp::ShlAssign
                        | BinaryOp::ShrAssign
                )
            }),
        SyntaxKind::UnaryExpr => ast::UnaryExpr::cast(n)
            .and_then(|u| u.op())
            .is_some_and(|op| matches!(op, UnaryOp::PreIncrement | UnaryOp::PreDecrement)),
        _ => false,
    })
}

/// The token FTEQCC's parser expects where a `[` stands after what is no array: `)` inside
/// parentheses or a call's arguments, `]` inside an index, `;` otherwise.
pub(super) fn expected_after(node: &qc_syntax::SyntaxNode) -> &'static str {
    for node in node.ancestors() {
        match node.kind() {
            SyntaxKind::ParenExpr | SyntaxKind::ArgList => return ")",
            SyntaxKind::IndexExpr => return "]",
            k if ast::Stmt::can_cast(k) => return ";",
            _ => {}
        }
    }
    ";"
}

/// The type a bitfield's word is read as: an 8- or 16-bit integer's `parentclass`, `int` or
/// `uint` (FTEF-2.12), else the bitfield's own type.
pub(crate) fn word_type(ty: &Type) -> Type {
    match ty.fteqcc_scalar() {
        Some(CScalar::Int8 | CScalar::Int16) => Type::Named("__int32".into()),
        Some(CScalar::Uint8 | CScalar::Uint16) => Type::Named("__uint32".into()),
        _ => ty.clone(),
    }
}
