// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_RefExpression, QCC_StoreSRefToRef, QCC_PR_GenerateAddressOf

//! Assignments that read their target first: the compound ones, and postfix `++` and `--`.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast;
use qc_syntax::ast::AstNode as _;
use qc_syntax::c_scalar::CScalar;

use super::by_size::Through;
use super::value_use;
use crate::cast::{Source, Supply};
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::opcodes::row;
use crate::check::{Constness, RefStore, Reference, Value, ValueUse, opcodes};
use crate::ty::Type;

/// What a compound assignment leaves to the assignment around it (FTEF-29.2).
pub(super) enum Compounded {
    /// The value to store to the target.
    Store(Value),
    /// FTEF-29.17: the update written in place, whose value is the assignment's.
    InPlace(Value),
    /// Nothing more is checked.
    Unchecked,
}

impl Checker<'_> {
    /// FTEF-29.17, FTEF-29.24: a compound assignment whose target has the in-place opcode
    /// `op` for its types, to an entity's field or to what a pointer points at (`if (ops_ptr
    /// && (lhsr->type == REF_FIELD || lhsr->type == REF_POINTER))`): the address, `OP_ADDRESS`
    /// of the entity and the field, the pointer itself, or `OP_ADD_PIW` of the pointer and an
    /// index (`QCC_PR_GenerateAddressOf`), then `op` of the value through it, whose result is
    /// the assignment's value. `None` for any other target, which is read, operated on and
    /// stored.
    fn update_in_place(
        &mut self,
        lhs: &Value,
        rhs: &Value,
        op: Op,
        span: Span,
    ) -> Result<Option<Compounded>, Fatal> {
        let through = match &lhs.reference {
            Reference::Field(_) if !self.global => Through::Field,
            Reference::Field(_) => return Ok(Some(Compounded::Unchecked)),
            // What is narrower than a word is addressed in bytes, which is not modelled here.
            Reference::Pointer(pointer)
                if !self.global
                    && pointer.pointer.is_some()
                    && self
                        .env
                        .layout(&lhs.ty)
                        .is_some_and(|l| l.bits == 0 || l.bits >= WORD_ALIGNMENT) =>
            {
                Through::Pointer
            }
            _ => Through::Nothing,
        };
        match (&lhs.reference, through) {
            (Reference::Field(field), Through::Field) => {
                if field.selected.is_none() && field.def.is_none() {
                    return Ok(Some(Compounded::Unchecked));
                }
                self.generate(Op::Address, span);
            }
            // An index of 0 adds nothing: the address is the pointer.
            // `QCC_PR_GenerateAddressOf`: the index made an integer for `OP_ADD_PIW`.
            (Reference::Pointer(pointer), Through::Pointer) => {
                if let Some(index) = pointer.index.as_ref().filter(|index| !index.null()) {
                    let int = Type::Named("__int32".into());
                    self.supplied(index, &int, span)?;
                    self.generate(Op::AddPiw, span);
                }
            }
            _ => return Ok(None),
        }
        // The in-place opcode, which the code generator reads.
        self.record.opcodes.insert((span.start, span.end), op);
        // FTEF-29.18: an `ASSOC_RIGHT` opcode, `|=` and `&~=` of floats, has no result: the
        // assignment's value is the value it was given.
        if row(op).is_some_and(|r| r.assoc == opcodes::Assoc::Right) {
            self.generate(op, span);
            self.env.temps().take(1);
            // `OpAssignsToC` is false of it, so no store folds into what came before.
            self.emission.last_temp = None;
            return Ok(Some(Compounded::InPlace(rhs.clone())));
        }
        self.generate(op, span);
        let temp = Some(self.env.temps().take(1));
        // `OpAssignsToC`: `if(op >= OP_MULSTORE_F && op <= OP_SUBSTOREP_V) return false;`, so
        // no store folds into one of those.
        let folds = !(Op::MulstoreF.number()..=Op::SubstorepV.number()).contains(&op.number());
        self.emission.last_temp = temp.filter(|_| folds);
        Ok(Some(Compounded::InPlace(Value {
            temp,
            ..Value::of(lhs.ty.clone())
        })))
    }

    /// FTEF-29.2: a compound assignment's opcode, the first of `ops` whose operands are the
    /// target's and the value's basic types, else after the value is cast to the target's type;
    /// "Type mismatch on assignment" when none. A field updated in place by an opcode of
    /// `in_place` the target has is written in place.
    pub(super) fn compound(
        &mut self,
        lhs: &Value,
        rhs: &Value,
        spelling: &str,
        ops: &[Op],
        in_place: &[Op],
        span: Span,
    ) -> Result<Compounded, Fatal> {
        let (Some(to), Some(from)) = (self.etype(&lhs.ty), self.etype(&rhs.ty)) else {
            return Ok(Compounded::Unchecked);
        };
        let target = self.env.target_at(span.start);
        let updates_in_place = in_place.iter().copied().find(|&op| {
            target.valid(op)
                && row(op).is_some_and(|r| {
                    r.types[1].etype() == from
                        && r.types[0].etype() == Etype::Pointer
                        && r.types[2].etype() == to
                })
        });
        if let Some(op) = updates_in_place
            && let Some(updated) = self.update_in_place(lhs, rhs, op, span)?
        {
            return Ok(updated);
        }
        // `lhsd = QCC_RefToDef(lhsr, false)`: the left side read, which for a string's character
        // is the load's own type (FTEF-31.18).
        let read = self.read(lhs.clone(), span)?;
        let (to, read_ty) = match lhs.reference {
            Reference::Character(_) => (self.etype(&read.ty).unwrap_or(to), read.ty.clone()),
            _ => (to, lhs.ty.clone()),
        };
        let find = |from: Etype| {
            ops.iter().copied().find(|&op| {
                row(op).is_some_and(|r| r.types[1].etype() == from && r.types[0].etype() == to)
            })
        };
        let (op, rhs) = match find(from) {
            Some(op) => (op, rhs.clone()),
            None => {
                let cast = self.cast_to(rhs, &read_ty, span)?;
                let Some(op) = self.etype(&cast.ty).and_then(find) else {
                    // FTEF-24.11: the types' own names. An array's address is `T*`
                    // (`QCC_PR_PointerType`), and a cast to the type the value has already
                    // leaves the value's.
                    let left = if lhs.is_array_head() {
                        self.env.type_name(&read_ty)
                    } else {
                        self.own_name(&read_ty)
                    };
                    // A cast that keeps a type of its own, `OP_CONV_FU`'s, names that one.
                    let right = if rhs.ty == read_ty {
                        self.own_name(&rhs.ty)
                    } else if cast.ty == read_ty {
                        left.clone()
                    } else {
                        self.own_name(&cast.ty)
                    };
                    let message = format!(
                        "Type mismatch on assignment. {left} {spelling} {right} is not supported"
                    );
                    return self
                        .fatal(Code::E0323, span, message)
                        .map(Compounded::Store);
                };
                (op, cast)
            }
        };
        // The opcode reads the value read, `lhsd`, and frees its temporary (FTEF-27.16).
        let read = Value {
            ty: read_ty.clone(),
            ..read
        };
        // The opcode on the value read and the right side, the one chosen as a binary operator's
        // is (FTEF-23.4).
        self.record.opcodes.insert((span.start, span.end), op);
        let value = self.emit(op, &read, &rhs, span)?;
        let flags = self.env.flags_at(span.start);
        let supply = Source::Typed(&value.ty).supply_for_assignment(&lhs.ty, flags);
        let message = || {
            format!(
                "Implicit type mismatch on assignment to {}. Needed {}, got {}.",
                lhs.ref_name(),
                self.env.type_name(&lhs.ty),
                self.env.type_name(&value.ty)
            )
        };
        match supply {
            Supply::Converted => {}
            Supply::Lax => {
                self.env.report(Code::W0243, span, message());
                return Ok(Compounded::Store(value));
            }
            Supply::Explicit | Supply::Mismatch => {
                let message = message();
                return self
                    .fatal(Code::E0324, span, message)
                    .map(Compounded::Store);
            }
        }
        self.convert_to(&value, &lhs.ty, span).map(|converted| {
            Compounded::Store(Value {
                ty: lhs.ty.clone(),
                ..converted
            })
        })
    }

    /// FTEF-29.5: a postfix `++` or `--`: an operand that is read-only is a fatal error, and the
    /// update is the operator's `+` or `-` of 1 of the operand's type.
    pub(in crate::check) fn postfix(&mut self, postfix: &ast::PostfixExpr) -> Checked {
        let operand = self.expr_of(postfix.operand())?;
        let increment = postfix
            .syntax()
            .child_tokens()
            .any(|t| t.kind() == qc_syntax::SyntaxKind::PlusPlus);
        let span = postfix.syntax().span();
        if operand.readonly && operand.ty != Type::Unknown {
            let message = if increment {
                "postincrement: lhs is readonly"
            } else {
                "postdecrement: lhs is readonly"
            };
            return self.fatal(Code::E0322, span, message.to_owned());
        }
        // An array named bare is its head, a pointer to its first element.
        let etype = if operand.is_array_head() {
            Some(Etype::Pointer)
        } else {
            self.etype(&operand.ty)
        };
        if let Some(etype) = etype {
            let step = if increment { 1 } else { -1 };
            self.step(&operand, etype, step, value_use(postfix.syntax()), span)?;
        }
        // The value before the update, a temporary, named by its type (`QCC_GetSRefName`); an
        // array's head is the pointer it reads as.
        let ty = if operand.is_array_head() {
            Type::Pointer(operand.ty.clone().into())
        } else {
            operand.ty.clone()
        };
        Ok(Value {
            ty,
            postinc: true,
            reference: Reference::Global,
            name: None,
            ..operand
        })
    }

    /// FTEF-29.5: the update of a postfix's operand of basic type `etype` by `step`, one of its
    /// type added by the opcode for it and stored back as an assignment is: `QCC_PR_DiscardRef`'s
    /// when its value is `discarded`, else `QCC_RefToDef`'s.
    pub(super) fn step(
        &mut self,
        operand: &Value,
        etype: Etype,
        step: i8,
        value_use: ValueUse,
        span: Span,
    ) -> Result<(), Fatal> {
        let discarded = value_use == ValueUse::Discarded;
        if operand.bit_offset() != 0 {
            let message = "post increment operator on bitfield".to_owned();
            return self.fatal(Code::E0322, span, message).map(drop);
        }
        let old = Value {
            constness: Constness::Variable,
            ..self.read(operand.clone(), span)?
        };
        // FTEF-29.13: a value the postfix gives is the old one, copied to a temporary first.
        // The old value is copied first: a definition's, and an element's the getter left in
        // the return global.
        // FTEF-31.42: an element at a constant index is a word of its definition.
        let placed = match &operand.reference {
            Reference::Global => true,
            Reference::Element(element) => element.index.known().is_some(),
            _ => false,
        };
        if !discarded && (placed || old.returned) {
            let store = self.store_of(&operand.ty, span);
            self.emit(store, &old, &Value::unknown(), span)?;
        }
        // `switch(ref->cast->type)`: a bitfield, or an 8- or 16-bit integer, is `ev_bitfld`,
        // which only a discarded value steps, by the type it is read as.
        let narrow = matches!(
            operand.ty.fteqcc_scalar(),
            Some(CScalar::Int8 | CScalar::Uint8 | CScalar::Int16 | CScalar::Uint16)
        );
        let etype = if (operand.bitfield.is_some() || narrow) && !discarded {
            Etype::Void
        } else {
            etype
        };
        let updated = match (etype, etype.step(step)) {
            (Etype::Pointer, _) => self.pointer_step(&old, step, value_use, span)?,
            (_, Some((op, by))) => {
                // The step's opcode, which the code generator reads.
                self.record.opcodes.insert((span.start, span.end), op);
                self.emit(op, &old, &Value::constant(by), span)?
            }
            (_, None) => {
                let message = "post increment operator not supported with this type".to_owned();
                return self.fatal(Code::E0322, span, message).map(drop);
            }
        };
        // `QCC_StoreSRefToRef`: an integer stepping a string warns of the store; an array's
        // head is stored as the pointer it reads as.
        let target = if operand.is_array_head() {
            Type::Pointer(operand.ty.clone().into())
        } else {
            operand.ty.clone()
        };
        self.store_mismatch(&updated, &operand.place(), &target, span)?;
        // FTEF-6.48: a packed value's only store is the pack into its word.
        if operand.packs() {
            self.pack(operand, &updated, span)?;
        } else {
            self.store_to_ref(operand, &updated, (&target, RefStore::Updated(None)), span)?;
        }
        self.not_an_lvalue(operand, span);
        self.freed_again(operand, span);
        Ok(())
    }
}
