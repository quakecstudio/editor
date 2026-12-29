// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_RefExpression, QCC_StoreSRefToRef, QCC_StoreToSRef, QCC_StoreToPointer, QCC_PR_GenerateInitializerType, QCC_PR_StatementFlags, QCC_SupplyConversionForAssignment, opcodes_addstore

//! Assignments, `=` and the compound ones, and postfix `++` and `--`, as FTEQCC checks them
//! (FTEF-29).

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, BinaryOp};
use qc_syntax::c_scalar::CScalar;
use qc_syntax::{SyntaxKind, SyntaxNode};

use crate::cast::{Source, Supply};
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::opcodes;
use crate::check::opcodes::row;
use crate::check::reference::word_type;
use crate::check::truth::{Test, is_truth};
use crate::check::{Constness, Fold, Omission, RefStore, Reference, Sym, Value, ValueUse};
use crate::tree;

use crate::VECTOR_WORDS_FLOAT;
use crate::lower::Qualifier;
use crate::ty::{SimpleType, Type};

/// One part of an initialiser's braces: a value, or braces of its own.
enum Part {
    /// An expression.
    Value(ast::Expr),
    /// `{ ... }`.
    Braces(ast::AggregateInit),
}

impl Part {
    /// The part `node` of some braces is, none for a node that is neither.
    fn of(node: SyntaxNode) -> Option<Self> {
        match ast::AggregateInit::cast(node.clone()) {
            Some(braces) => Some(Self::Braces(braces)),
            None => ast::Expr::cast(node).map(Self::Value),
        }
    }
}

/// What a compound assignment updates in place through an address (FTEF-29.17, FTEF-29.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Through {
    /// An entity's field, through `OP_ADDRESS` of the two.
    Field,
    /// What a pointer points at.
    Pointer,
    /// Neither: the left side is read, the operator applied and the result stored.
    Nothing,
}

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
    fn compound(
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

    /// `QCC_EvaluateCast(value, to, true)`: the implicit cast's diagnostics, a refusal fatal,
    /// then the conversion opcodes it emits (FTEF-27.8); the value cast is a `to`, under `lax`
    /// too.
    pub(super) fn cast_to(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
        if self.env.cast(self.cast_source(value), to, span) {
            return Err(Fatal);
        }
        let converted = self.convert_to(value, to, span)?;
        // FTEF-23.8: a value cast to a boolean is of the boolean's parent type.
        if matches!(to.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat)) {
            return Ok(converted);
        }
        // FTEF-31.18: a float cast to an unsigned integer is what `OP_CONV_FU` gives, which
        // `QCC_TryEvaluateCast` does not recast.
        if self.etype(&value.ty) == Some(Etype::Float) && self.etype(to) == Some(Etype::Uint) {
            return Ok(converted);
        }
        Ok(Value {
            ty: to.clone(),
            ..converted
        })
    }

    /// `value` converted to a `to` by the conversion opcodes for their basic types, each folded,
    /// emitted or emulated (FTEF-27.8).
    pub(super) fn convert_to(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
        // FTEF-23.8: a cast to a `__bint` or `__bfloat` is `QCC_PR_GenerateLogicalTruth`'s
        // comparison with zero, then that cast to the boolean's parent type.
        let parent = match to.fteqcc_scalar() {
            Some(CScalar::Bool) => Some(Type::Named(CScalar::Integer.name().into())),
            Some(CScalar::BFloat) => Some(Type::Simple(SimpleType::Float)),
            _ => None,
        };
        if let Some(parent) = parent.clone()
            && let Some((op, zero)) = self
                .etype(&value.ty)
                .and_then(|e| Test::Truth.opcode(e, self.env.flags_at(span.start)))
        {
            let zero = Value {
                ty: value.ty.clone(),
                ..zero.map_or_else(Value::unknown, Value::constant)
            };
            let truth = self.emit(op, value, &zero, span)?;
            // `QCC_TryEvaluateCast(src, tmp->parentclass, implicit)`: the comparison's truth
            // value is read as its parent (`while (src.cast->type == ev_boolean) src.cast =
            // src.cast->parentclass;`), so the value is of the parent's type.
            let converted = self.convert_to(&truth, &parent, span)?;
            return Ok(Value {
                ty: parent,
                ..converted
            });
        }
        // `t == ev_void && flag_laxcasts`: "cast to boolean", then `OP_NE_F` (FTEF-23.11).
        if let Some(parent) = parent
            && self.etype(&value.ty) == Some(Etype::Void)
            && self.env.flags_at(span.start).has(FteFlag::Laxcasts)
        {
            let truth = self.test(Test::Truth, value, span, "cast to boolean")?;
            return self.convert_to(&truth, &parent, span);
        }
        // FTEF-19.55: a float or an integer cast to a vector is multiplied by `'1 1 1'`
        // (`OP_MUL_FV`, `OP_MUL_IV`).
        if self.etype(to) == Some(Etype::Vector) {
            let op = match self.etype(&value.ty) {
                Some(Etype::Float) => Some(Op::MulFv),
                Some(Etype::Integer) => Some(Op::MulIv),
                _ => None,
            };
            if let Some(op) = op {
                let ones = Value::constant(Constant::vector([1.0; 3]));
                return self.emit(op, value, &ones, span);
            }
        }
        let mut converted = value.clone();
        if let (Some(from), Some(to)) = (self.etype(&value.ty), self.etype(to)) {
            for &conv in conversion_opcodes(from, to) {
                converted = self.emit(conv, &converted, &Value::unknown(), span)?;
            }
        }
        Ok(converted)
    }

    /// FTEF-29.7: `QCC_StoreSRefToRef`'s check of the value stored: unless it is null, or its type
    /// or a parent's is the target's by `typecmp_lax`, or one is a `variant` or the value a
    /// `void*` or `variant*` stored into a pointer, a number is converted to the target's type and
    /// anything else is the warning "type mismatch: A NAME to B TARGET".
    pub(super) fn store_mismatch(
        &mut self,
        value: &Value,
        place: &str,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        if value.known().is_some_and(Constant::null) || self.env.typecmp_lax(&value.ty, target) {
            return Ok(());
        }
        let (Some(from), Some(to)) = (self.env.shape(&value.ty), self.env.shape(target)) else {
            return Ok(());
        };
        let untyped_pointer = from.etype == Etype::Pointer
            && to.etype == Etype::Pointer
            && matches!(from.holds, Some(Etype::Void | Etype::Variant));
        if untyped_pointer || from.etype == Etype::Variant || to.etype == Etype::Variant {
            return Ok(());
        }
        // A number is converted before it is stored ([`Checker::store_converted`]).
        if from.etype.is_number() && to.etype.is_number() {
            return Ok(());
        }
        let message = format!(
            "type mismatch: {} {} to {} {}",
            self.env.type_name(&value.ty),
            value.label(),
            self.env.type_name(target),
            place
        );
        self.env.report(Code::W0240, span, message);
        Ok(())
    }

    /// FTEF-29.21: `QCC_StoreSRefToRef`'s conversion of the value it stores: a number whose
    /// type, or a parent's, is not the target's by `typecmp_lax` is converted to the target's
    /// type (`QCC_SupplyConversion(source, dest->cast->type, true)`), and to a truth value by
    /// its comparison with zero and then to the truth value's parent
    /// (`QCC_SupplyConversion(QCC_PR_GenerateLogicalTruth(source, "cannot convert to
    /// boolean"), dest->cast->parentclass->type, true)`). A value the cast already made a
    /// number of the truth value's parent is compared again here, as FTEQCC compares it.
    pub(super) fn store_converted(&mut self, value: Value, target: &Type, span: Span) -> Checked {
        if value.known().is_some_and(Constant::null) {
            return Ok(value);
        }
        let (Some(from), Some(to)) = (self.env.shape(&value.ty), self.env.shape(target)) else {
            return Ok(value);
        };
        // `typecmp_lax`'s `if (a->type != b->type) ... return 1;`: a number the cast left of
        // a truth value's parent type is no truth value.
        let to_truth = is_truth(target) && !is_truth(&value.ty);
        if !to_truth && self.env.typecmp_lax(&value.ty, target) {
            return Ok(value);
        }
        if from.etype.is_number() && to.etype.is_number() {
            return self.convert_to(&value, target, span);
        }
        Ok(value)
    }

    /// FTEF-29.5: a postfix `++` or `--`: an operand that is read-only is a fatal error, and the
    /// update is the operator's `+` or `-` of 1 of the operand's type.
    pub(super) fn postfix(&mut self, postfix: &ast::PostfixExpr) -> Checked {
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
    fn step(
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

    /// Whether `ty` is a struct or a union.
    fn aggregate_type(&self, ty: &Type) -> bool {
        matches!(self.etype(ty), Some(Etype::Struct | Etype::Union))
    }

    /// FTE-13.1: `vector v = {x, y, z};` of a local not `static`, each element read and
    /// stored to its component in turn by `STORE_F`, as `QCC_PR_ParseInitializerType` stores an
    /// aggregate's elements; the tree leaves any other aggregate out ([`Omission::Braces`]).
    fn vector_aggregate(
        &mut self,
        declarator: &ast::Declarator,
        aggregate: &ast::AggregateInit,
    ) -> Result<(), Fatal> {
        let Some(name) = declarator.name() else {
            return Ok(());
        };
        let start = name.span().start;
        if self.global {
            return Ok(());
        }
        let local = self.env.reference(start);
        let array = local.is_some_and(|def| self.env.is_array(def));
        let ty = self.env.local_type(start);
        // A vector's own braces are its components'; an array of vectors' are its elements'.
        let vector = !array
            && ty
                .as_ref()
                .is_some_and(|ty| self.etype(ty) == Some(Etype::Vector));
        if array && !self.env.local_static(start) {
            let parts = aggregate.syntax().children().map(Part::of).collect();
            return self.array_aggregate(declarator, parts);
        }
        // FTEF-32.21: a `static` local's aggregate is its initial value, written with the
        // globals, and generates no statement.
        if self.env.local_static(start) {
            return Ok(());
        }
        if let Some(ty) = ty.filter(|ty| !array && self.aggregate_type(ty)) {
            // A `const` local's braces are its value at compile time, as an array's are.
            if declarator
                .syntax()
                .parent()
                .is_some_and(|decl| Qualifier::Const.declares(&decl))
            {
                return Ok(());
            }
            return self.struct_aggregate(aggregate, &ty);
        }
        if !vector {
            self.record.omit(Omission::Braces);
            return Ok(());
        }
        let parts: Vec<Option<Part>> = aggregate.syntax().children().map(Part::of).collect();
        self.vector_parts(parts)
    }

    /// A vector's braces, read as an array of up to three floats ("vectors can be treated as
    /// an array of 3 floats", FTE-14.10): each value cast to a float and stored to its word,
    /// or folded into the statement that made it; a word none is given is not filled. The tree
    /// leaves out more parts, or braces of their own ([`Omission::Braces`]).
    fn vector_parts(&mut self, parts: Vec<Option<Part>>) -> Result<(), Fatal> {
        if parts.len() > qc_types::PROGS_VECTOR_SLOTS {
            self.record.omit(Omission::Braces);
            return Ok(());
        }
        let float = Type::Simple(SimpleType::Float);
        for part in parts {
            if let Some(Part::Value(element)) = part {
                self.store_part(&element, &float)?;
            }
        }
        Ok(())
    }

    /// DIFF-14.11: whether the last statement's result is of more words than a value of type
    /// `target`, which a store of it does not fold into.
    fn wider_than(&self, target: &Type) -> bool {
        self.emission.last_op.is_some_and(|last| {
            let made = opcodes::row(last).map(|row| row.types[2].etype());
            // A struct's or a union's words are its layout's.
            let stored = match self.etype(target) {
                Some(Etype::Struct | Etype::Union) => {
                    self.env.layout(target).map_or(1, |layout| layout.words)
                }
                stored => stored.map_or(1, Etype::words),
            };
            made.map_or(1, Etype::words) > stored
        })
    }

    /// FTE-6.4: a store to the field `lhs`, a compound one's and a postfix's too: its
    /// `ADDRESS` and `STOREP_*` of the field's type through it (FTEF-6.18), or on a target with
    /// `OP_STOREF_*` that one statement (FTEF-29.20), the value's words three at a time, then
    /// two where the target stores a pair, then one (FTEF-6.34). It makes no temporary a store
    /// folds into.
    pub(super) fn field_store(&mut self, lhs: &Value) {
        if self.global || !matches!(lhs.reference, Reference::Field(_)) {
            return;
        }
        self.wrote();
        self.emission.last_temp = None;
    }

    /// FTEF-31.37: `target` as a store writes it, a pointer's index made an integer once
    /// (`QCC_StoreSRefToRef`'s `QCC_SupplyConversion(dest->index, ev_integer, true)`), by
    /// [`Checker::store_to_ref`]. An index converted by emulation is not modelled: such a target
    /// has no store at an offset to write.
    pub(super) fn store_target(&mut self, target: &Value, span: Span) -> Result<Value, Fatal> {
        let Reference::Pointer(pointer) = &target.reference else {
            return Ok(target.clone());
        };
        let Some(index) = pointer
            .index
            .as_ref()
            .filter(|index| self.etype_of(&index.ty) != Some(Etype::Integer))
        else {
            return Ok(target.clone());
        };
        let index = self.supplied(index, &Type::Named("__int32".into()), span)?;
        let mut pointer = pointer.clone();
        pointer.index = Some(index);
        Ok(Value {
            reference: Reference::Pointer(pointer),
            ..target.clone()
        })
    }

    /// FTEF-29.13: the store of `stored` to the definition `lhs` of type `target` by a compound
    /// assignment or a postfix: folded into the statement that made the value
    /// (`opt_assignments`), else its `OP_STORE_*`.
    pub(super) fn definition_store(
        &mut self,
        lhs: &Value,
        stored: &Value,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        if self.global || lhs.reference != Reference::Global {
            return Ok(());
        }
        if stored.temp.is_some() && stored.temp == self.emission.last_temp {
            return Ok(());
        }
        let store = self.store_of(target, span);
        self.emit(store, stored, &Value::unknown(), span)?;
        Ok(())
    }

    /// FTEF-31.10: the store of `stored` to an element at a constant index, a word of
    /// the array's definition, stored as a definition is unless the value folds into the
    /// statement that made it (`folded`).
    pub(super) fn element_store(
        &mut self,
        stored: &Value,
        (target, span): (&Type, Span),
        fold: Fold,
    ) {
        let folded = fold == Fold::Folded;
        if self.global {
            return;
        }
        if folded {
            return;
        }
        // The element is its definition's words, stored as a definition is
        // ([`Checker::store_steps`]): a struct, or a 64-bit value where the target has no
        // `OP_STORE_I64`, by more statements than one.
        let by_size = self.copied_by_size(target);
        if self.store_steps(by_size, target, span).len() == 1 {
            self.wrote();
            self.emission.last_temp = None;
        } else {
            self.copy_steps(stored);
        }
    }

    /// A store of more statements than one, or of a type copied by its size, to a definition:
    /// its statements, each a word of [`Checker::store_steps`], read `stored`, whose temporary
    /// they free (FTEF-27.16), and make no temporary a store folds into (FTE-14.6, FTEF-6.31).
    pub(super) fn copy_steps(&mut self, stored: &Value) {
        if self.global {
            return;
        }
        if let Some(offset) = stored.temp {
            self.env.temps().free(offset);
        }
        self.emission.last_temp = None;
        self.wrote();
    }

    /// A local array's aggregate initialiser: a constant one is its value at compile time, as a
    /// global's is (FTEF-32.13), which the code generator writes; any other stores each element's
    /// value to its element in turn by the `STORE_*` of its type, or folds it into the statement
    /// that made it (FTEF-32.15, FTEF-29.13).
    fn array_aggregate(
        &mut self,
        declarator: &ast::Declarator,
        parts: Vec<Option<Part>>,
    ) -> Result<(), Fatal> {
        let constant = declarator
            .syntax()
            .parent()
            .is_some_and(|decl| Qualifier::Const.declares(&decl));
        // Its words are its value at compile time, which the code generator writes.
        if constant {
            return Ok(());
        }
        let Some(ty) = declarator
            .name()
            .and_then(|name| self.env.local_type(name.span().start))
        else {
            self.record.omit(Omission::Braces);
            return Ok(());
        };
        let vector = self.etype(&ty) == Some(Etype::Vector);
        for part in parts {
            // An element's braces are read as its type's: a struct's, an array type's or a
            // vector's.
            match part {
                Some(Part::Value(element)) => self.store_part(&element, &ty)?,
                Some(Part::Braces(braces)) if self.aggregate_type(&ty) => {
                    let open = self.record.tree.open();
                    self.struct_aggregate(&braces, &ty)?;
                    self.close_braces(open, &braces);
                }
                Some(Part::Braces(braces)) if vector => {
                    let parts = braces.syntax().children().map(Part::of).collect();
                    let open = self.record.tree.open();
                    self.vector_parts(parts)?;
                    self.close_braces(open, &braces);
                }
                Some(Part::Braces(_)) | None => {}
            }
        }
        Ok(())
    }

    /// `value`, read from the initialiser `init`, converted to `ty` with the cast's warning
    /// (FTEF-32.4); the resolver reports the cast of a literal, a name, a cast of a literal and
    /// `_()` itself ([`resolver_casts`]), so here they are only converted.
    fn initialiser_cast(&mut self, value: &Value, init: &ast::Expr, ty: &Type) -> Checked {
        let span = init.syntax().span();
        if resolver_casts(init) {
            self.convert_to(value, ty, span)
        } else {
            self.cast_to(value, ty, span)
        }
    }

    /// One value of a local's braces, `part`, read and stored to its words of the local, of
    /// type `ty`: by `QCC_PR_GenerateInitializerType`'s `STORE_*`, as a local's initialiser
    /// is (FTE-14.9), or folded into the statement that made it (FTEF-29.13). A value of
    /// another type is cast to `ty` first, with the cast's warning, as a local's initialiser's
    /// is (FTEF-32.4): a float for a vector member is `'1 1 1'` times it, or a vector constant.
    fn store_part(&mut self, part: &ast::Expr, ty: &Type) -> Result<(), Fatal> {
        let value = self.value(Some(part.clone()))?;
        if value.ty == Type::Unknown {
            return Ok(());
        }
        let value = if self.etype(&value.ty) == self.etype(ty) {
            value
        } else {
            self.initialiser_cast(&value, part, ty)?
        };
        // DIFF-14.11: no store folds into a statement whose result is wider than the member.
        if value.temp.is_none() || value.temp != self.emission.last_temp || self.wider_than(ty) {
            self.wrote();
        }
        self.emission.last_temp = None;
        Ok(())
    }

    /// A local struct's or union's braces, as `QCC_PR_ParseInitializerType` reads them
    /// (FTE-14.10): each part is its member's, in the
    /// members' order or the one a `.name =` gives it, a value read and stored to the member's
    /// words and a member's own braces read as its type's; then each member at a word no
    /// part was stored at is stored a zero, so a union's other members are not. The tree
    /// leaves out braces of more parts than members, and a value for a member that is an array
    /// ([`Omission::Braces`]).
    fn struct_aggregate(&mut self, aggregate: &ast::AggregateInit, ty: &Type) -> Result<(), Fatal> {
        let Some(members) = self.env.members(ty) else {
            self.record.omit(Omission::Braces);
            return Ok(());
        };
        // FTEF-5.2: an array type's braces are its one unnamed member's elements.
        if let [member] = members.as_slice()
            && member.name.is_empty()
        {
            return self.member_braces(aggregate, member);
        }
        let names = aggregate.designated_names();
        // "designated initialisers require all members to be initialised the same way".
        if !names.is_empty() && names.len() != aggregate.syntax().children().count() {
            self.record.omit(Omission::Braces);
            return Ok(());
        }
        // `isinited`: the words a part has been stored at, a union's members sharing one.
        let mut set: Vec<u32> = Vec::new();
        for (place, part) in aggregate.syntax().children().enumerate() {
            let at = match names.get(place) {
                Some(name) => members.iter().position(|member| member.name == *name),
                None if names.is_empty() => Some(place),
                None => None,
            };
            let member = at.and_then(|at| members.get(at));
            // A designated part is a node of the tree of its member's name, the part its child.
            let designated = names.get(place).map(|name| (self.record.tree.open(), name));
            let part_span = part.span();
            match (member, Part::of(part)) {
                (Some(member), Some(Part::Value(element))) if member.elements.is_none() => {
                    set.push(member.word);
                    self.store_part(&element, &member.ty)?;
                }
                (Some(member), Some(Part::Braces(braces))) => {
                    set.push(member.word);
                    let open = self.record.tree.open();
                    self.member_braces(&braces, member)?;
                    self.close_braces(open, &braces);
                }
                // A part with no member is still read, for what the check reports of it.
                (_, Some(Part::Value(element))) => {
                    self.value(Some(element))?;
                    self.record.omit(Omission::Braces);
                }
                (None, _) | (_, None) => self.record.omit(Omission::Braces),
            }
            if let Some((open, name)) = designated {
                let typed = tree::Typed {
                    member: Some(name.clone()),
                    ..tree::Typed::default()
                };
                let kind = tree::Kind::Expr(tree::Expr::Designated);
                self.record.tree.close(open, kind, part_span, typed);
            }
        }
        // "anything not already set needs to be filled with a default value": one store of the
        // member's type, an array's too, as FTEQCC's fill gives
        // `QCC_PR_GenerateInitializerType` the member's type and no array size.
        if members.iter().any(|member| !set.contains(&member.word)) {
            self.wrote();
        }
        self.emission.last_temp = None;
        Ok(())
    }

    /// Ends the node `open` started as the braces `braces`, its parts its children (FTE-14.10).
    fn close_braces(&mut self, open: tree::Open, braces: &ast::AggregateInit) {
        let kind = tree::Kind::Expr(tree::Expr::Braces);
        let span = braces.syntax().span();
        self.record
            .tree
            .close(open, kind, span, tree::Typed::default());
    }

    /// The braces of one member of a struct's braces: a struct's or a union's are its own members' ([`Checker::struct_aggregate`]),
    /// a vector's up to three floats, each stored by `STORE_F` (FTE-13.1), and an array's its
    /// elements, each a value or braces of the element's type. The tree leaves any other out
    /// ([`Omission::Braces`]).
    fn member_braces(
        &mut self,
        braces: &ast::AggregateInit,
        member: &crate::MemberShape,
    ) -> Result<(), Fatal> {
        let parts: Vec<Option<Part>> = braces.syntax().children().map(Part::of).collect();
        if let Some(count) = member.elements {
            let element = crate::MemberShape {
                elements: None,
                ..member.clone()
            };
            for part in parts
                .into_iter()
                .take(usize::try_from(count).unwrap_or(usize::MAX))
            {
                match part {
                    Some(Part::Value(value)) => {
                        self.store_part(&value, &member.ty)?;
                    }
                    Some(Part::Braces(inner)) => {
                        let open = self.record.tree.open();
                        self.member_braces(&inner, &element)?;
                        self.close_braces(open, &inner);
                    }
                    None => self.record.omit(Omission::Braces),
                }
            }
            return Ok(());
        }
        if self.aggregate_type(&member.ty) {
            return self.struct_aggregate(braces, &member.ty);
        }
        if self.etype(&member.ty) != Some(Etype::Vector) {
            self.record.omit(Omission::Braces);
            return Ok(());
        }
        self.vector_parts(parts)
    }

    /// FTEF-19.78: a store to the element `lhs` at an index that is no constant, by the
    /// array's `ArraySet*` function: the index stored to its first parameter unless it folds,
    /// the value to its second, then `CALL2`.
    pub(super) fn array_set(
        &mut self,
        lhs: &Value,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        let Reference::Element(element) = &lhs.reference else {
            return Ok(());
        };
        if element.index.known().is_some() || self.global {
            return Ok(());
        }
        // FTEF-31.20, FTEF-31.39, FTEF-31.45: a target with `OP_GLOBALADDRESS` stores through
        // the array's address, and one with `OP_GSTOREP_F` through its global's number, not by
        // `ArraySet*`, as [`Checker::store_to_ref`] writes.
        let opcodes = self.env.target_at(span.start);
        if opcodes.valid(Op::Globaladdress) || opcodes.valid(Op::GstorepF) {
            return Ok(());
        }
        if element.vector {
            return Ok(());
        }
        // FTEF-32.25: a struct of more than a vector's words is the setter's argument in
        // pieces. A vector array's setter takes the element's index, its words' divided by 3:
        // the array's own type decides (`if (base.sym->type->type == ev_vector)`).
        if self.wide_words(target).is_none() && self.array_of_vectors(lhs) {
            let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
            self.emit(Op::DivF, &element.index, &three, span)?;
        }
        // The index and the value stored to the setter's parameters, or with `OP_CALL1H` its
        // operands (FTEF-32.19), then its call, which clobbers the return global.
        self.clobber_return();
        self.wrote();
        self.emission.last_temp = None;
        Ok(())
    }

    /// FTEF-29.3: a store to an array named bare, its head, is "left operand must be an
    /// l-value (did you mean NAME[0]?)" (`QCC_StoreSRefToRef`, `REF_ARRAYHEAD`).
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

    /// The words of a value of type `ty` when `QCC_StoreToSRef` has no case for its type and
    /// its `default:` copies it by its size: a struct, a union, a `__variant`, a double, an
    /// integer narrower than a word, which is `ev_bitfld` (its layout says so through a
    /// typedef), and an accessor (FTEF-2.13, FTEF-6.31, FTEF-10.15, FTEF-11.5). `None` for a
    /// type with a case of its own.
    pub(super) fn copied_by_size(&self, ty: &Type) -> Option<u32> {
        let layout = self.env.layout(ty)?;
        let narrow = layout.bits != 0 && layout.bits < WORD_ALIGNMENT;
        let no_case = self.env.is_accessor(ty)
            || match self.etype(ty) {
                Some(
                    Etype::Struct | Etype::Union | Etype::Enum | Etype::Variant | Etype::Double,
                ) => true,
                Some(Etype::Integer | Etype::Uint) => narrow,
                _ => false,
            };
        no_case.then_some(layout.words)
    }

    /// FTEF-32.25: the pieces a value of `words` words is copied in, each its opcode and the
    /// word it starts at: three words by `OP_STORE_V`, and what is left by `OP_STORE_I64` for
    /// two on a target with it, else a word at a time by `OP_STORE_F` (`asz = 3-(ofs%3)`,
    /// lowered while the target has no opcode of the size).
    pub(super) fn pieces(&self, words: u32, span: Span) -> Vec<(Op, u32)> {
        self.env.target_at(span.start).store_pieces(words)
    }

    /// The statements that store a value to a definition on this target, each its opcode and
    /// the word it starts at. A type copied by its size, `by_size` its words, is its pieces
    /// ([`Checker::pieces`]); any other is its type's case of `QCC_StoreToSRef`, one
    /// statement, but `OP_STORE_I64` on a target without it, which `QCC_PR_StatementFlags`
    /// writes as `OP_STORE_FLD` of each of its two words (FTEF-27.20).
    pub(super) fn store_steps(
        &self,
        by_size: Option<u32>,
        ty: &Type,
        span: Span,
    ) -> Vec<(Op, u32)> {
        if let Some(words) = by_size {
            return self.pieces(words, span);
        }
        match Checker::store_op(self.etype(ty)) {
            Op::StoreI64 if !self.env.target_at(span.start).valid(Op::StoreI64) => {
                vec![(Op::StoreFld, 0), (Op::StoreFld, 1)]
            }
            op => vec![(op, 0)],
        }
    }

    /// The one statement of [`Checker::store_steps`]; where there are more, `OP_STORE_F`
    /// stands for them all, since a site that writes one statement does not model the others.
    fn one_store(&mut self, by_size: Option<u32>, ty: &Type, span: Span) -> Op {
        match self.store_steps(by_size, ty, span).as_slice() {
            [(op, _)] => *op,
            _ => Op::StoreF,
        }
    }

    /// The one statement that stores a value of type `ty` to a definition
    /// ([`Checker::one_store`]).
    pub(super) fn store_of(&mut self, ty: &Type, span: Span) -> Op {
        let by_size = self.copied_by_size(ty);
        self.one_store(by_size, ty, span)
    }

    /// FTEF-32.4: a local's initialiser, `QCC_PR_ParseDefs`'s store to the new local: the value
    /// read and converted to the local's type, its cast reported here for an expression the
    /// resolver's initialiser check does not read (a literal, `_()`, a name, a cast of a
    /// literal or an element it reports itself, FTEF-19.31).
    pub(super) fn local(&mut self, local: &ast::LocalDecl) -> Result<(), Fatal> {
        // FTEF-6.40: a `.union { ... };`'s fields are the function's locals, made here.
        if let Some(ty) = local.ty()
            && let span = ty.syntax().span()
            && self.env.field_expansion(span).is_some()
        {
            // The fields are a node of the tree as a declarator is, of no definition.
            let kind = tree::Kind::Local(tree::Init::Other);
            self.record.tree.leaf(kind, span, tree::Typed::default());
        }
        for declarator in local.declarators() {
            // The declarator is a node of the tree, its initialiser's its child.
            let open = self.record.tree.open();
            let checked = self.local_declarator(&declarator);
            let def = declarator
                .name()
                .and_then(|name| self.env.reference(name.span().start));
            // The local's basic type, which its value is converted to.
            let etype = declarator
                .name()
                .and_then(|name| self.env.local_type(name.span().start))
                .and_then(|ty| self.etype(&ty));
            // A helper the initialiser's conversion called, at the initialiser's span.
            let helper = match declarator.initializer() {
                Some(ast::Initializer::Value(init)) => {
                    let span = init.syntax().span();
                    self.record.helpers.get(&(span.start, span.end)).copied()
                }
                _ => None,
            };
            let typed = tree::Typed {
                def,
                etype,
                helper,
                ..tree::Typed::default()
            };
            let init = checked.as_ref().map_or(tree::Init::Other, |&init| init);
            let kind = tree::Kind::Local(init);
            self.record
                .tree
                .close(open, kind, declarator.syntax().span(), typed);
            let stray = self.held.stray.take();
            checked?;
            // FTEF-18.38: the definition ends at the `[`, which starts a statement of its own.
            if let Some((span, _)) = stray {
                let message = "Missing semicolon at end of definition".to_owned();
                self.env.report(Code::W0203, span, message);
                let message = "Statement does not do anything".to_owned();
                self.env.report(Code::W0313, span, message);
                return Err(Fatal);
            }
        }
        Ok(())
    }

    /// Whether `declarator`'s local is static: written so, or made so by `#pragma
    /// defaultstatic` (`isstatic=defaultstatic`, FTEF-21.14), as the resolver records it.
    fn is_static(&self, declarator: &ast::Declarator) -> bool {
        declarator
            .name()
            .is_some_and(|name| self.env.local_static(name.span().start))
    }

    /// FTEF-34.20: a constant local's constant value is its initial value too, copied when
    /// the program is written (`if (basedef && (!basedef->scope || basedef->constant ||
    /// basedef->isstatic))`, with a value that is `constant`); one whose value is no constant
    /// is stored as the function runs (`goto finalnotconst;`). Whether `value`, the
    /// initialiser of `declarator`'s local, was such a value.
    fn constant_local_value(&mut self, declarator: &ast::Declarator, value: &Value) -> bool {
        let local = declarator
            .name()
            .and_then(|name| self.env.reference(name.span().start));
        let constant = !self.global
            && value.known().is_some()
            && declarator.array_suffixes().next().is_none()
            && local.is_some_and(|def| self.env.constant(def));
        if !constant {
            return false;
        }
        self.emission.last_temp = None;
        true
    }

    /// [`Checker::local`] of one declarator: its size, then its value cast to its type; how it
    /// was initialised.
    fn local_declarator(&mut self, declarator: &ast::Declarator) -> Result<tree::Init, Fatal> {
        // The local is declared before its value is read, where the next statement goes.
        self.local_size(declarator)?;
        match declarator.initializer() {
            Some(ast::Initializer::Aggregate(aggregate)) => {
                return self
                    .vector_aggregate(declarator, &aggregate)
                    .map(|()| tree::Init::Other);
            }
            // FTEF-18.2: a nested function is compiled after this one, its number stored to its
            // local each time the function runs, or a `static` local's value.
            Some(ast::Initializer::Body(_))
                if self.env.fteqcc() && !self.global && !self.is_static(declarator) =>
            {
                self.wrote();
            }
            // A builtin local and a nested function elsewhere are compiled from the syntax tree.
            Some(ast::Initializer::Body(_) | ast::Initializer::Builtin(_)) => {}
            Some(ast::Initializer::Value(_)) | None => {}
        }
        let Some(ast::Initializer::Value(init)) = declarator.initializer() else {
            return Ok(match declarator.initializer() {
                Some(ast::Initializer::Body(_)) if self.is_static(declarator) => {
                    tree::Init::StaticBody
                }
                Some(ast::Initializer::Body(_)) => tree::Init::Body,
                Some(_) => tree::Init::Other,
                None => tree::Init::Absent,
            });
        };
        let value = self.value(Some(init.clone()))?;
        let Some(ty) = declarator
            .name()
            .and_then(|name| self.env.local_type(name.span().start))
        else {
            return Ok(tree::Init::Other);
        };
        if value.ty == Type::Unknown {
            return Ok(tree::Init::Other);
        }
        // FTE-14.9: a struct's or a union's initialiser of its own type is copied by
        // `QCC_PR_GenerateInitializerType`'s statements; any
        // other is not modelled.
        if matches!(self.etype(&ty), Some(Etype::Struct | Etype::Union)) {
            let local = declarator
                .name()
                .filter(|name| !self.env.local_static(name.span().start))
                .and_then(|name| self.env.reference(name.span().start));
            // The value a definition holds, or a statement made, whose words are its own; a
            // call's value in the return global is not modelled yet.
            let own_words = !value.returned && matches!(value.sym, Sym::Def(..) | Sym::Temp);
            if local.is_some()
                && self.env.typecmp(&value.ty, &ty)
                && !self.global
                && own_words
                && declarator.array_suffixes().next().is_none()
            {
                self.wrote();
                self.emission.last_temp = None;
                return Ok(tree::Init::Copied);
            }
        }
        let span = init.syntax().span();
        let resolver_casts = resolver_casts(&init);
        let value = self.initialiser_cast(&value, &init, &ty)?;
        // FTEF-19.70: a `static` local's value is a constant, which the resolver checks of a
        // name and an element of one.
        let element = matches!(
            &init,
            ast::Expr::Index(index)
                if matches!(index.base(), Some(ast::Expr::Name(base)) if base.scope().is_none())
        );
        if let Some(name) = declarator.name()
            && !resolver_casts
            && !element
            && self.env.local_static(name.span().start)
        {
            self.constant_initialiser(&value, &name.text_lossless(), span);
        }
        // FTEF-29.13: a local's value is stored to it unless it folds into the statement that
        // made it (`opt_assignments`); a `static` one is its initial value instead.
        let is_static = declarator
            .name()
            .is_some_and(|name| self.env.local_static(name.span().start));
        if !is_static && self.constant_local_value(declarator, &value) {
            return Ok(tree::Init::Value);
        }
        // FTEF-19.91: a `static` local's constant value is its initial value, converted to its
        // type, and no statement.
        if is_static
            && declarator.array_suffixes().next().is_none()
            && value.known().is_some()
            && self.narrow_local(&ty, 0).is_none()
        {
            return Ok(tree::Init::Value);
        }
        let mut init_kind = tree::Init::Other;
        if !self.global && !is_static && declarator.array_suffixes().next().is_none() {
            // Stored as the function runs, converted to the local's type.
            init_kind = tree::Init::Stored;
            if value.returned {
                self.emission.live_return = false;
            }
            if value.temp.is_none() || value.temp != self.emission.last_temp {
                self.wrote();
                self.emission.last_temp = None;
            }
        }
        // FTEF-2.12: an 8- or 16-bit local is initialised as a bitfield at bit 0
        // (`QCC_PR_GenerateInitializerType`), packed into its word; an array of 8-bit ones
        // by a string, a character, then zeros, to each element.
        let mut suffixes = declarator.array_suffixes();
        let flags = self.env.lex_flags_at(init.syntax().span().start);
        match (
            suffixes.next(),
            string_bytes(&init, self.function_name(), (self.env.lex_dialect(), flags)),
        ) {
            (None, _) => {
                if let Some(local) = self.narrow_local(&ty, 0) {
                    init_kind = tree::Init::Other;
                    self.bit_copy(&value, &local, span)?;
                }
            }
            (Some(suffix), Some(bytes)) if self.narrow_local(&ty, 0).is_some() => {
                let size = array_size(&suffix).unwrap_or_else(|| bytes.len().saturating_add(1));
                let mut offset: u32 = 0;
                for at in 0..size {
                    let byte = bytes.get(at).copied().unwrap_or(0);
                    let character = Value::constant(Constant::int(i32::from(byte)));
                    if let Some(element) = self.narrow_local(&ty, offset) {
                        self.bit_copy(&character, &element, span)?;
                    }
                    offset = offset.wrapping_add(8);
                }
            }
            (Some(_), _) => {}
        }
        Ok(init_kind)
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

/// The bytes of the string literal `expr` as FTEQCC's lexer reads them with the flags `flags`
/// it was lexed with (FTEF-12.12), `pr_immediate_string`.
pub(super) fn string_bytes(
    expr: &ast::Expr,
    function: &str,
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let ast::Expr::Literal(literal) = expr else {
        return None;
    };
    if literal.kind() != Some(ast::LiteralKind::String) {
        return None;
    }
    joined_string(literal.syntax(), function, (dialect, flags))
}

/// FTEF-16.8: the bytes of the string literal whose node is `literal`, its adjacent parts
/// joined into the one string `QCC_PR_LexString` reads them as; `None` when a part is no string.
///
/// FTEF-14.81: a part that is `__FUNC__` is `function`, the name of the function it is written
/// in. Each part is read with `flags`, the flags it was lexed with (FTEF-12.12).
pub(crate) fn joined_string(
    literal: &SyntaxNode,
    function: &str,
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for part in literal.child_tokens() {
        if part.kind() == SyntaxKind::Name {
            bytes.extend_from_slice(function.as_bytes());
        } else if !part.kind().is_trivia() {
            bytes.extend(lexed_string(part.text(), (dialect, flags))?);
        }
    }
    Some(bytes)
}

/// The bytes of the one quoted string `text`, with its escapes read as FTEQCC's lexer reads them
/// with the flags `flags` (FTEF-12.12), whose `macroinstrings` the preprocessor has applied, in
/// `dialect`'s extended lexing ([`qc_lexer::Dialect::extended_lexing`]).
pub(super) fn lexed_string(
    text: &[u8],
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let flags = flags.with(qc_lexer::LexFlag::MacroInStrings, false);
    let lexed = qc_lexer::lex_flagged(text, dialect.extended_lexing(), flags, &|_| None);
    match lexed.tokens.as_slice() {
        [token] => match &token.kind {
            qc_lexer::TokenKind::String(bytes) => Some(bytes.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The size an array suffix `[N]` writes, when N is an integer literal.
fn array_size(suffix: &SyntaxNode) -> Option<usize> {
    let Some(ast::Expr::Literal(literal)) = suffix.children().find_map(ast::Expr::cast) else {
        return None;
    };
    literal.token()?.text_lossless().parse().ok()
}

/// What a compound assignment leaves to the assignment around it (FTEF-29.2).
enum Compounded {
    /// The value to store to the target.
    Store(Value),
    /// FTEF-29.17: the update written in place, whose value is the assignment's.
    InPlace(Value),
    /// Nothing more is checked.
    Unchecked,
}

/// Whether the resolver's initialiser check reports the cast of `init`: a literal, a name, a
/// cast of a literal or `_()` (FTEF-32.4).
fn resolver_casts(init: &ast::Expr) -> bool {
    match init {
        ast::Expr::Literal(_) | ast::Expr::Name(_) => true,
        ast::Expr::Cast(cast) => matches!(cast.operand(), Some(ast::Expr::Literal(_))),
        ast::Expr::Call(call) => matches!(
            call.callee(),
            Some(ast::Expr::Name(name)) if name.name().is_some_and(|t| t.text_lossless() == "_")
        ),
        _ => false,
    }
}
