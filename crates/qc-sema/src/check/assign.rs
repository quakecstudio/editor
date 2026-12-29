// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_RefExpression, QCC_StoreSRefToRef, QCC_StoreToSRef, QCC_StoreToPointer, QCC_PR_StatementFlags, opcodes_addstore

//! Assignments, `=` and the compound ones, and postfix `++` and `--`, as FTEQCC checks them
//! (FTEF-29).

mod aggregate;
mod by_size;
mod compound;
mod conversion;
pub(super) mod local;
pub(super) mod text;

use compound::Compounded;
use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, BinaryOp};
use qc_syntax::{SyntaxKind, SyntaxNode};

use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::reference::word_type;
use crate::check::{Fold, RefStore, Reference, Sym, Value, ValueUse};
use crate::ty::Type;

pub(crate) use text::joined_string;

/// What an assignment operator stores (FTEF-29.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Assign {
    /// `=`: the value cast to the target's type.
    Store,
    /// A compound assignment: its spelling, the opcodes it may be given in order
    /// (`opcodes_addstore` and the others), and those that update a field or pointer in place
    /// (`opcodes_addstorep`).
    Compound(&'static str, &'static [Op], &'static [Op]),
}

/// The assignment `op` is, if it is one.
pub(super) const fn assign_spelling(op: BinaryOp) -> Option<Assign> {
    use Assign::{Compound, Store};
    Some(match op {
        BinaryOp::Assign => Store,
        BinaryOp::AddAssign => Compound(
            "+=",
            ADD,
            &[
                Op::AddstorepF,
                Op::AddstorepV,
                Op::AddstorepI,
                Op::AddstorepIf,
                Op::AddstorepFi,
            ],
        ),
        BinaryOp::SubAssign => Compound(
            "-=",
            SUB,
            &[
                Op::SubstorepF,
                Op::SubstorepV,
                Op::SubstorepI,
                Op::SubstorepIf,
                Op::SubstorepFi,
            ],
        ),
        BinaryOp::MulAssign => Compound(
            "*=",
            MUL,
            &[
                Op::MulstorepF,
                Op::MulstorepVf,
                Op::MulstorepVi,
                Op::MulstorepI,
                Op::MulstorepIf,
                Op::MulstorepFi,
            ],
        ),
        BinaryOp::DivAssign => Compound("/=", DIV, &[Op::DivstorepF]),
        BinaryOp::BitOrAssign => Compound("|=", OR, &[Op::BitsetstorepF]),
        BinaryOp::BitAndAssign => Compound("&=", AND, &[]),
        BinaryOp::BitClearAssign => Compound("&~=", CLEAR, &[Op::BitclrstorepF]),
        BinaryOp::BitXorAssign => Compound("^=", XOR, &[]),
        BinaryOp::ShlAssign => Compound("<<=", SHL, &[]),
        BinaryOp::ShrAssign => Compound(">>=", SHR, &[]),
        _ => return None,
    })
}

/// `opcodes_addstore`.
const ADD: &[Op] = &[
    Op::AddF,
    Op::AddV,
    Op::AddI,
    Op::AddU,
    Op::AddI64,
    Op::AddU64,
    Op::AddD,
    Op::AddFi,
    Op::AddIf,
    Op::AddSf,
    Op::AddPi,
    Op::AddIp,
    Op::AddPu,
    Op::AddUp,
    Op::AddPf,
    Op::AddFp,
    Op::AddSi,
    Op::AddIs,
    Op::AddEi,
    Op::AddEf,
];
/// `opcodes_substore`.
const SUB: &[Op] = &[
    Op::SubF,
    Op::SubV,
    Op::SubI,
    Op::SubU,
    Op::SubFi,
    Op::SubIf,
    Op::SubS,
    Op::SubPp,
    Op::SubPi,
    Op::SubPu,
    Op::SubPf,
    Op::SubSi,
    Op::SubEi,
    Op::SubEf,
    Op::SubI64,
    Op::SubU64,
    Op::SubD,
];
/// `opcodes_mulstore`.
const MUL: &[Op] = &[
    Op::MulF,
    Op::MulV,
    Op::MulFv,
    Op::MulIv,
    Op::MulVf,
    Op::MulVi,
    Op::MulI,
    Op::MulU,
    Op::MulFi,
    Op::MulIf,
    Op::MulI64,
    Op::MulU64,
    Op::MulD,
];
/// `opcodes_divstore`.
const DIV: &[Op] = &[
    Op::DivF,
    Op::DivI,
    Op::DivU,
    Op::DivFi,
    Op::DivIf,
    Op::DivVf,
    Op::DivI64,
    Op::DivU64,
    Op::DivD,
];
/// `opcodes_orstore`.
const OR: &[Op] = &[
    Op::BitorF,
    Op::BitorI,
    Op::BitorU,
    Op::BitorIf,
    Op::BitorFi,
    Op::BitorV,
    Op::BitorI64,
    Op::BitorU64,
    Op::BitorD,
];
/// `opcodes_andstore`.
const AND: &[Op] = &[
    Op::BitandF,
    Op::BitandI,
    Op::BitandU,
    Op::BitandIf,
    Op::BitandFi,
    Op::BitandV,
    Op::BitandI64,
    Op::BitandU64,
    Op::BitandD,
];
/// `opcodes_clearstore`.
const CLEAR: &[Op] = &[
    Op::BitclrF,
    Op::BitclrI,
    Op::BitclrU,
    Op::BitclrV,
    Op::BitclrI64,
    Op::BitclrU64,
    Op::BitclrD,
];
/// `opcodes_xorstore`.
const XOR: &[Op] = &[
    Op::BitxorI,
    Op::BitxorU,
    Op::BitxorF,
    Op::BitxorV,
    Op::BitxorI64,
    Op::BitxorU64,
    Op::BitxorD,
];
/// `opcodes_shlstore`.
const SHL: &[Op] = &[
    Op::LshiftF,
    Op::LshiftI,
    Op::LshiftU,
    Op::LshiftIf,
    Op::LshiftFi,
    Op::LshiftI64i,
    Op::LshiftU64i,
    Op::LshiftDi,
];
/// `opcodes_shrstore`.
const SHR: &[Op] = &[
    Op::RshiftF,
    Op::RshiftI,
    Op::RshiftU,
    Op::RshiftIf,
    Op::RshiftFi,
    Op::RshiftI64i,
    Op::RshiftU64i,
    Op::RshiftDi,
];

impl Checker<'_> {
    /// The assignment `binary` with the operator `op` (FTEF-29).
    pub(super) fn assign(&mut self, binary: &ast::BinaryExpr, op: BinaryOp) -> Checked {
        let Some(kind) = assign_spelling(op) else {
            return Ok(Value::unknown());
        };
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        let in_condition = self.in_condition;
        let lhs = self.expr_of(binary.lhs())?;
        self.assignable(&lhs, span)?;
        #[expect(
            clippy::question_mark,
            reason = "QC-27.16: `?` adds a copy of the value to the frame each nested `=` adds"
        )]
        let rhs = match self.value(binary.rhs()) {
            Ok(rhs) => rhs,
            Err(fatal) => return Err(fatal),
        };
        self.store_assigned(binary, (kind, span, in_condition), lhs, &rhs)
    }

    /// FTEF-29.1: `lhsr->postinc` and `lhsr->readonly`, before the value is read.
    fn assignable(&mut self, lhs: &Value, span: Span) -> Result<(), Fatal> {
        if lhs.postinc {
            let message = "Assignment to post-inc result".to_owned();
            return self.fatal(Code::E0322, span, message).map(drop);
        }
        if lhs.readonly && lhs.ty != Type::Unknown {
            self.env
                .report(Code::W0241, span, "Assignment to const".to_owned());
        }
        Ok(())
    }

    /// The store of an assignment's value `rhs` to `lhs`, of `kind` at `span`; a function of
    /// its own, so that what it holds is not in the frame each nested `=` adds (QC-27.16).
    #[inline(never)]
    fn store_assigned(
        &mut self,
        binary: &ast::BinaryExpr,
        (kind, span, in_condition): (Assign, Span, bool),
        lhs: Value,
        rhs: &Value,
    ) -> Checked {
        if in_condition {
            let message = "suggest parenthesis for assignment used as truth value".to_owned();
            self.env.report(Code::W0242, span, message);
        }
        if lhs.ty == Type::Unknown || rhs.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        // An array named bare is a pointer to its elements (`REF_ARRAYHEAD`).
        let target = if lhs.is_array_head() {
            Type::Pointer(lhs.ty.clone().into())
        } else {
            lhs.ty.clone()
        };
        let stored = match kind {
            Assign::Store => self.cast_to(rhs, &target, span)?,
            Assign::Compound(spelling, ops, in_place) => {
                // `lhsd = QCC_RefToDef(lhsr, false)`: an array named bare is read as its address.
                let place = Value {
                    ty: target.clone(),
                    ..lhs.clone()
                };
                match self.compound(&place, rhs, spelling, ops, in_place, span)? {
                    Compounded::Store(value) => value,
                    Compounded::InPlace(value) => return Ok(value),
                    Compounded::Unchecked => return Ok(Value::of(lhs.ty)),
                }
            }
        };
        // FTEF-29.21: `QCC_StoreSRefToRef` converts a number that is not of the target's type
        // before it stores it, a truth value's by its comparison with zero.
        let stored = match kind {
            Assign::Store => self.store_converted(stored, &target, span)?,
            Assign::Compound(..) => stored,
        };
        // FTEF-29.13: a store to a definition is its `OP_STORE_*`, unless it folds into the
        // statement that made the value's temporary (`opt_assignments`).
        // DIFF-14.11: not into a statement whose result is wider than the value, a vector whose
        // first word is stored.
        let wider = self.wider_than(&target);
        let folded = stored.temp.is_some() && stored.temp == self.emission.last_temp && !wider;
        // `QCC_StoreToSRef`'s `default:`: a type it has no case for is copied by its size.
        let by_size = self.copied_by_size(&target);
        // FTEF-6.15: a bitfield, or an 8- or 16-bit element at a constant index, is stored by
        // packing the value into its word, which is the only statement that writes it.
        let packs = lhs.packs();
        // FTE-14.6, FTEF-6.31: a struct stored to a definition is copied piece by piece from a
        // definition's or a block's words, and so is any other type copied by its size whose
        // store folds into no statement.
        // A store that packs its value into a word is no store of the member's own type.
        let steps = self.store_steps(by_size, &target, span);
        let copied = matches!(kind, Assign::Store)
            && !packs
            && lhs.reference == Reference::Global
            && !folded
            && (by_size.is_some() || steps.len() > 1);
        if copied {
            self.copy_steps(&stored);
        }
        if matches!(kind, Assign::Store) && !packs {
            // The store chosen for the `=`, which the code generator reads: its first
            // statement's.
            let store = steps.first().map_or(Op::StoreF, |&(op, _)| op);
            self.record.opcodes.insert((span.start, span.end), store);
        }
        if matches!(kind, Assign::Store) && !copied && !packs {
            let store = steps.first().map_or(Op::StoreF, |&(op, _)| op);
            if lhs.reference == Reference::Global && !folded {
                self.emit(store, &stored, &Value::unknown(), span)?;
                // An assignment whose value is read is still the call's, in the return global
                // (FTE-18.13).
                if stored.returned && !self.global && value_use(binary.syntax()) == ValueUse::Read {
                    self.emission.live_return = true;
                }
            }
        }
        // FTEF-29.3: `QCC_StoreSRefToRef`.
        if lhs.readonly {
            let message = format!("Assignment to constant {}", lhs.label());
            self.env.report(Code::W0241, span, message);
        }
        self.store_mismatch(&stored, &lhs.place(), &target, span)?;
        let fold = if folded { Fold::Folded } else { Fold::Stored };
        let how = match kind {
            // A packed value's only store is the pack into its word (FTEF-6.48).
            _ if packs => RefStore::Packed,
            Assign::Store => RefStore::Assigned(fold),
            Assign::Compound(..) => RefStore::Updated(Some(fold)),
        };
        let stored = self.pack(&lhs, &stored, span)?;
        self.store_to_ref(&lhs, &stored, (&target, how), span)?;
        self.not_an_lvalue(&lhs, span);
        if matches!(kind, Assign::Compound(..)) {
            self.freed_again(&lhs, span);
        }
        // A store folded into the statement that made the value leaves the value in the
        // definition, which a store of the assignment's own value reads and no store folds
        // into again.
        // The definition is the target's own, or the word of it an element at a constant index
        // or a vector's component is: a fold into `v[1]` leaves the value in `v_y`, not in
        // the temporary the statement would have made.
        let place = match &lhs.reference {
            Reference::Global => Some(lhs.sym),
            Reference::Element(_) => lhs
                .definition_place()
                .and_then(|place| place.sym())
                .filter(|sym| matches!(sym, Sym::Def(..))),
            _ => None,
        };
        let stored = if let (true, Some(sym), false) = (folded, place, self.global) {
            Value {
                sym,
                temp: None,
                returned: false,
                ..stored
            }
        } else {
            stored
        };
        // FTEF-6.15: the value of a packed store is the bitfield, read from its word again.
        if packs {
            return Ok(Value {
                readonly: true,
                postinc: false,
                ..lhs
            });
        }
        Ok(Value {
            ty: lhs.ty,
            readonly: true,
            reference: Reference::Global,
            postinc: false,
            ..stored
        })
    }

    /// FTEF-6.15, FTEF-2.12: `value` as a store to `lhs` writes it: a bitfield, an 8- or
    /// 16-bit element at a constant index, or such a field, packed into the word that holds
    /// it ([`Checker::bit_copy`]), which a packed value's word is then written as; any other
    /// value as it is.
    pub(super) fn pack(&mut self, lhs: &Value, value: &Value, span: Span) -> Checked {
        let packed = self
            .narrow_bitfield(lhs, span)
            .unwrap_or_else(|| lhs.clone());
        self.bit_copy(value, &packed, span)
    }

    /// FTEF-6.15: a store to a bitfield, but through a pointer, reads the word that holds it and
    /// packs the value into it (`QCC_PR_Statement_BitCopy`): by `OP_BITCOPY_I` when the target
    /// has it, a plain statement, else the word's bits cleared by `OP_BITAND_I`, the value's
    /// masked by `OP_BITAND_I` and shifted by `OP_LSHIFT_I`, and the two joined by `OP_BITOR_I`.
    pub(super) fn bit_copy(&mut self, value: &Value, lhs: &Value, span: Span) -> Checked {
        let Some(bitfield) = lhs.bitfield.filter(|_| lhs.packs()) else {
            return Ok(value.clone());
        };
        let word = Value {
            ty: word_type(&lhs.ty),
            bitfield: None,
            ..lhs.clone()
        };
        let old = self.read(word, span)?;
        if self.env.target_at(span.start).valid(Op::BitcopyI) {
            self.simple_statement(Op::BitcopyI, span)?;
            return Ok(old);
        }
        let mask = |bits: u32| Value::constant(Constant::uint(bits));
        // `(1u<<bits)-1u`, and `~(((1u<<bits)-1u)<<bitofs)` to clear the word's bits.
        let width = 1_u32
            .checked_shl(bitfield.bits)
            .map_or(u32::MAX, |b| b.wrapping_sub(1));
        let placed = width.checked_shl(bitfield.offset).unwrap_or(0);
        let cleared = self.emit(Op::BitandI, &old, &mask(!placed), span)?;
        let masked = self.emit(Op::BitandI, value, &mask(width), span)?;
        let shifted = self.emit(Op::LshiftI, &masked, &mask(bitfield.offset), span)?;
        self.emit(Op::BitorI, &cleared, &shifted, span)
    }

    /// FTEF-29.3: a store to an array named bare, its head, is "left operand must be an
    /// l-value (did you mean NAME\[0\]?)" (`QCC_StoreSRefToRef`, `REF_ARRAYHEAD`).
    pub(super) fn not_an_lvalue(&mut self, lhs: &Value, span: Span) {
        if lhs.is_array_head() {
            let message = format!(
                "left operand must be an l-value (did you mean {}[0]?)",
                lhs.label()
            );
            self.env.report(Code::E0325, span, message);
        }
    }

    /// FTEF-29.12: a compound assignment or an increment of an array named bare, after
    /// [`Checker::not_an_lvalue`]: `QCC_PR_DiscardRef` has freed the head it read, which is then
    /// freed again, "INTERNAL: over-freed refcount to NAME" (`QCC_FreeTemp`).
    /// A struct's member array frees its offset constants too, which the model does not follow.
    pub(super) fn freed_again(&mut self, lhs: &Value, span: Span) {
        if lhs.reference == Reference::ArrayHead(None) {
            let message = format!("INTERNAL: over-freed refcount to {}", lhs.label());
            self.env.report(Code::W0319, span, message);
        }
    }

    /// The basic type of `ty`, if the model follows it.
    fn etype(&self, ty: &Type) -> Option<Etype> {
        self.env.shape(ty).map(|s| s.etype)
    }
}

/// Whether the value of the postfix `node` is read or discarded (`QCC_PR_DiscardExpression`,
/// `QCC_PR_DiscardRef`): discarded as a statement's expression, a `for` header's first or last
/// clause, or a comma's left side, through parentheses and a comma's right side.
fn value_use(node: &SyntaxNode) -> ValueUse {
    let mut node = node.clone();
    while let Some(parent) = node.parent() {
        match parent.kind() {
            SyntaxKind::ParenExpr => {}
            SyntaxKind::BinaryExpr => {
                let Some(binary) = ast::BinaryExpr::cast(parent.clone()) else {
                    return ValueUse::Read;
                };
                if binary.op() != Some(BinaryOp::Comma) {
                    return ValueUse::Read;
                }
                if binary.lhs().is_some_and(|lhs| *lhs.syntax() == node) {
                    return ValueUse::Discarded;
                }
            }
            SyntaxKind::ExprStmt => return ValueUse::Discarded,
            SyntaxKind::ForClause => {
                let Some(header) = parent.parent().and_then(ast::ForStmt::cast) else {
                    return ValueUse::Read;
                };
                let clause = header.init().as_ref() == Some(&parent)
                    || header.step().as_ref() == Some(&parent);
                return if clause {
                    ValueUse::Discarded
                } else {
                    ValueUse::Read
                };
            }
            _ => return ValueUse::Read,
        }
        node = parent;
    }
    ValueUse::Read
}
