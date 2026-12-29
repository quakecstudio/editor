// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_BitfieldToDef, QCC_PR_Statement_BitCopy, QCC_PR_Statement_SmallStore

//! Bitfields and 8- and 16-bit values, read from the bits of a word and packed into them.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Kind, Node, UnaryOp};
use qc_sema::{Bitfield, DefId, Etype, Type};

use super::constants::{Val, element_bytes, int_immediate, int_value, uint_value};
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::opcodes::small_store_op;
use super::sizes::{BYTE_BITS, SHORT_BITS, WORD_BITS, WORD_BYTES};
use super::{Fteqcc, ValueUse};
use crate::Internal;
use crate::ir::{BodyStatement, Name};

/// The low byte of a word.
pub(super) const BYTE_MASK: u32 = 0xff;

/// The bits of an index that place a byte in its word, `(32/8)-1`.
const BYTE_PLACE: u32 = 3;

/// The shift that makes an index of bytes an index of words.
const BYTE_SHIFT: u32 = 2;

/// What an index of a struct with bits of its own counts, which a store through a pointer
/// scales to bytes (FTEF-6.55).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexUnits {
    /// The units of the struct's alignment, as an index through a pointer counts (FTEF-6.53).
    Aligned,
    /// Words, as an index into a definition's array counts (FTEF-6.54).
    Words,
}

impl Fteqcc<'_, '_> {
    /// FTEF-6.15, FTEF-2.12: the word `node` is packed in and its bits there, when it is a
    /// bitfield member of a struct a definition holds or of an element at a constant index (the
    /// struct's word plus the bitfield's), or an element of an array of 8- or 16-bit integers
    /// at a constant index (`index * bits` bits in, `ret.ofs += bitofs>>5`). `None` for any
    /// other value; a bitfield member of anything else is not covered yet.
    pub(super) fn packed(&mut self, node: &Node, gap: Gap) -> Lowered<Option<(Name, Bitfield)>> {
        if let Some(bitfield) = node.typed.bitfield {
            if node.kind != Kind::Expr(Expr::Member) {
                return Err(gap.into());
            }
            // An 8- or 16-bit member through a pointer is read and stored at its own units
            // (FTEF-6.53); a bitfield through one is not covered yet.
            if self.through_pointer(node)? {
                return match self.narrow(node) {
                    Some(_) => Ok(None),
                    None => Err(gap.into()),
                };
            }
            let of = self.unparenthesised(self.only_child(node)?)?;
            let start = match of.kind {
                Kind::Expr(Expr::Name) => self.place(of)?,
                Kind::Expr(Expr::Index) if !self.indexed_by_value(of)? => self.element(of)?,
                _ => return Err(gap.into()),
            };
            let Name::Def(def, at) = start else {
                return Err(gap.into());
            };
            return Ok(Some((
                Name::Def(def, at.saturating_add(bitfield.word)),
                bitfield,
            )));
        }
        let (Kind::Expr(Expr::Index), [base, index]) = (node.kind, node.children.as_slice()) else {
            return Ok(None);
        };
        let (base, index) = (self.unparenthesised(self.node(*base)?)?, self.node(*index)?);
        let (Some(def), Some(constant), Some(narrow)) =
            (base.typed.def, index.typed.constant, self.narrow(node))
        else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) || self.function.index.array_len(def).is_none() {
            return Ok(None);
        }
        // The index is made an integer, a float constant's conversion folded to a constant.
        if let Some(from) = index.typed.etype.filter(|&etype| etype != Etype::Integer) {
            let at = (
                Name::Immediate(constant.immediate().ok_or(gap)?),
                Some(constant),
            );
            self.convert(node, at, from, Etype::Integer, gap)?;
        }
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let bit = at.wrapping_mul(narrow.bits);
        let word = bit.checked_div(WORD_BITS).unwrap_or(0);
        let offset = bit.checked_rem(WORD_BITS).unwrap_or(0);
        Ok(Some((Name::Def(def, word), Bitfield { offset, ..narrow })))
    }

    /// FTEF-6.15, FTEF-2.12: a packed value `node` read: its word extended from its bits.
    pub(super) fn packed_read(&mut self, node: &Node, gap: Gap) -> Lowered<Option<Name>> {
        match self.packed(node, gap)? {
            Some((word, bitfield)) => self.extend(node, word, bitfield, gap).map(Some),
            None => Ok(None),
        }
    }

    /// `QCC_BitfieldToDef`: the bits `bitfield` of `word` by `OP_BITEXTEND_I` of a signed base,
    /// `OP_BITEXTEND_U` of an unsigned one, with `(bitofs<<8)|bits` (FTEF-6.15).
    pub(super) fn extend(
        &mut self,
        at: &Node,
        word: Name,
        bitfield: Bitfield,
        gap: Gap,
    ) -> Lowered<Name> {
        let operand = Constant::uint(bitfield.extend_operand());
        let operand = (
            Name::Immediate(operand.immediate().ok_or(gap)?),
            Some(operand),
        );
        let op = bitfield.extend_op();
        Ok(self.emit(at, None, op, (word, None), Some(operand), gap)?.0)
    }

    /// FTEF-6.15, `QCC_PR_Statement_BitCopy`: `a = b` to the bitfield member `target`: the
    /// value read and converted to the member's type, then the word's bits cleared by
    /// `OP_BITAND_I`, the value's masked by `OP_BITAND_I` and shifted by `OP_LSHIFT_I`, each
    /// folded as any operator is, and the two joined by `OP_BITOR_I` into the word itself. The
    /// assignment's value is the bitfield read from its word again. A target with
    /// `OP_BITCOPY_I`, and a join that folds, are not covered yet.
    pub(super) fn bit_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        (word, bitfield): (Name, Bitfield),
        used: ValueUse,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        if self.context_target(node).valid(Op::BitcopyI) {
            return Err(gap.into());
        }
        let read = self.value(value)?;
        let to = target.typed.etype.ok_or(gap)?;
        let read = self.converted(node, value, read, to, gap)?;
        self.pack(node, read, (word, bitfield), gap)?;
        if used == ValueUse::Read {
            return self.extend(target, word, bitfield, gap);
        }
        Ok(word)
    }

    /// FTEF-6.15, `QCC_PR_Statement_BitCopy`: `read` packed into `word` at `bitfield`'s bits:
    /// the word's bits cleared by `OP_BITAND_I`, the value's masked by `OP_BITAND_I` and
    /// shifted by `OP_LSHIFT_I`, each folded as any operator is, and the two joined by
    /// `OP_BITOR_I` into the word itself. A join that folds is not covered yet.
    pub(super) fn pack(
        &mut self,
        node: &Node,
        read: Val,
        (word, bitfield): (Name, Bitfield),
        gap: Gap,
    ) -> Lowered<()> {
        let mask = |bits: u32| {
            let constant = Constant::uint(bits);
            constant
                .immediate()
                .map(|immediate| (Name::Immediate(immediate), Some(constant)))
                .ok_or(gap)
        };
        let cleared = mask(bitfield.kept_mask())?;
        let cleared = self.emit(node, None, Op::BitandI, (word, None), Some(cleared), gap)?;
        let masked = mask(bitfield.width_mask())?;
        let masked = self.emit(node, None, Op::BitandI, read, Some(masked), gap)?;
        let offset = mask(bitfield.offset)?;
        let shifted = self.emit(node, None, Op::LshiftI, masked, Some(offset), gap)?;
        let joined = self.emit(node, None, Op::BitorI, cleared, Some(shifted), gap)?;
        let made = self.made_last(joined.0).ok_or(gap)?;
        made.c = Some(word);
        Ok(())
    }

    /// FTEF-6.18: `QCC_PR_Statement_SmallStore`, `value` stored by `op`, `OP_STOREP_I8` or
    /// `OP_STOREP_I16`, through `pointer` at `index`: the opcode itself where the target has
    /// it; else the index (0 with none) split into its word, `>>` 2 or 1, and its place in it,
    /// `& 3` or `& 1`, the word read by `OP_LOADP_I`, the value masked and shifted to its place,
    /// the word's bits there cleared and the two or-ed, and the word stored by `OP_STOREP_I`,
    /// or `OP_STOREP_F` where the target lacks it.
    pub(super) fn small_store(
        &mut self,
        target: &Node,
        op: Op,
        value: Val,
        (pointer, index): (Name, Option<Val>),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        if opcodes.valid(op) {
            self.push(BodyStatement {
                a: Some(value.0),
                b: Some(pointer),
                c: index.map(|(at, _)| at),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        let (bits, place, shift) = if op == Op::StorepI16 {
            (SHORT_BITS, 1, 1)
        } else {
            (BYTE_BITS, BYTE_PLACE, BYTE_SHIFT)
        };
        let uint = |value: u32| uint_value(value).ok_or(gap);
        let index = match index {
            Some(index) => index,
            None => uint(0)?,
        };
        let place = self.emit(target, None, Op::BitandI, index, Some(uint(place)?), gap)?;
        let word_index = self.emit(target, None, Op::RshiftI, index, Some(uint(shift)?), gap)?;
        let word = self.emit(
            target,
            None,
            Op::LoadpI,
            (pointer, None),
            Some(word_index),
            gap,
        )?;
        let bit = self.emit(target, None, Op::MulI, place, Some(uint(bits)?), gap)?;
        let mask = uint(
            1_u32
                .checked_shl(bits)
                .map_or(u32::MAX, |high| high.wrapping_sub(1)),
        )?;
        let shifted = self.emit(target, None, Op::BitandI, value, Some(mask), gap)?;
        let shifted = self.emit(target, None, Op::LshiftI, shifted, Some(bit), gap)?;
        let mask = self.emit(target, None, Op::LshiftI, mask, Some(bit), gap)?;
        let mask = self.emit(target, None, Op::BitnotI, mask, None, gap)?;
        let word = self.emit(target, None, Op::BitandI, word, Some(mask), gap)?;
        let joined = self.emit(target, None, Op::BitorI, word, Some(shifted), gap)?;
        let store = if opcodes.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.push(BodyStatement {
            a: Some(joined.0),
            b: Some(pointer),
            c: Some(word_index.0),
            ..BodyStatement::bare(store)
        });
        Ok(())
    }

    /// FTEF-6.55: `value`, a struct of 8- and 16-bit members of `words` words, `bits` bits and
    /// alignment `align`, stored through `pointer` at `index`, of `units` (`QCC_StoreToPointer`'s
    /// `case ev_struct:`). With an index and an alignment narrower than a word, the pointer is
    /// moved to it first: the index times `32/align`, or a word's bytes for words, added by
    /// `OP_ADD_I`, and stored through at no index. On a target whose stores take an offset, its
    /// whole words by [`OpcodeTarget::offset_store_pieces`](qc_progs::OpcodeTarget::offset_store_pieces), each at its word's index, then the
    /// 16 or 8 bits left by one small store at the index of the whole words in its units; on
    /// one whose stores take none, by [`OpcodeTarget::moved_store_pieces`](qc_progs::OpcodeTarget::moved_store_pieces) of its words through
    /// the pointer moved to the index by `OP_ADD_PIW` and on to each word. Any other bits left
    /// are the check's error "Underwrote".
    pub(super) fn narrow_struct_store(
        &mut self,
        target: &Node,
        (pointer, index, units): (Name, Option<Val>, IndexUnits),
        value: Name,
        (words, bits, align): (u32, u32, u32),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        let (pointer, index) = match index {
            Some(index) if align != WORD_BITS => {
                let per_word = match units {
                    IndexUnits::Aligned => WORD_BITS.checked_div(align).unwrap_or(1),
                    IndexUnits::Words => WORD_BYTES,
                };
                let per_word = int_value(per_word).ok_or(gap)?;
                let bytes = self.emit(target, None, Op::MulI, index, Some(per_word), gap)?;
                let moved = self.emit(target, None, Op::AddI, (pointer, None), Some(bytes), gap)?;
                (moved.0, None)
            }
            index => (pointer, index),
        };
        if !opcodes.stores_at_offset() {
            let base = match index {
                None => pointer,
                Some((_, Some(constant))) if constant.eval_int() == Some(0) => pointer,
                Some((at, _)) => self.made(Op::AddPiw, pointer, at),
            };
            for (offset, op) in opcodes.moved_store_pieces(words) {
                let moved = match offset {
                    0 => base,
                    offset => self.made(Op::AddPiw, base, int_immediate(offset).ok_or(gap)?),
                };
                self.push(BodyStatement {
                    a: value.word(offset),
                    b: Some(moved),
                    ..BodyStatement::bare(op)
                });
            }
            return Ok(());
        }
        let full = bits.checked_div(WORD_BITS).unwrap_or(0);
        let rest = bits.checked_rem(WORD_BITS).unwrap_or(0);
        for (offset, op) in opcodes.offset_store_pieces(full) {
            let place = match index {
                None => int_immediate(offset).ok_or(gap)?,
                Some((at, _)) if offset == 0 => at,
                Some((_, Some(constant))) => {
                    let first = constant.eval_int().ok_or(gap)?;
                    let sum = u32::from_le_bytes(first.to_le_bytes()).wrapping_add(offset);
                    int_immediate(sum).ok_or(gap)?
                }
                Some((at, None)) => self.made(Op::AddI, at, int_immediate(offset).ok_or(gap)?),
            };
            self.push(BodyStatement {
                a: value.word(offset),
                b: Some(pointer),
                c: Some(place),
                ..BodyStatement::bare(op)
            });
        }
        let op = match rest {
            0 => return Ok(()),
            SHORT_BITS => Op::StorepI16,
            BYTE_BITS => Op::StorepI8,
            _ => return Err(gap.into()),
        };
        if index.is_some() {
            return Err(gap.into());
        }
        let from = value.word(full).ok_or(gap)?;
        if opcodes.valid(op) {
            // Its index counts its own units: two or four to a word.
            let in_word = WORD_BITS.checked_div(rest).unwrap_or(1);
            let at = int_immediate(full.saturating_mul(in_word)).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(from),
                b: Some(pointer),
                c: Some(at),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        // Emulated at the word itself: the word read, the value masked, shifted by nothing,
        // the word's bits cleared, the two joined and stored back, each constant unsigned.
        let uint = |value: u32| uint_value(value).map(|(name, _)| name).ok_or(gap);
        let mask = 1_u32
            .checked_shl(rest)
            .map_or(u32::MAX, |high| high.wrapping_sub(1));
        let at = uint(full)?;
        let word = self.made(Op::LoadpI, pointer, at);
        let masked = self.made(Op::BitandI, from, uint(mask)?);
        let shifted = self.made(Op::LshiftI, masked, uint(0)?);
        let cleared = self.made(Op::BitandI, word, uint(!mask)?);
        let joined = self.made(Op::BitorI, cleared, shifted);
        let store = if opcodes.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.push(BodyStatement {
            a: Some(joined),
            b: Some(pointer),
            c: Some(at),
            ..BodyStatement::bare(store)
        });
        Ok(())
    }

    /// FTEF-6.44, FTEF-6.53: the pointer and the index of `node`, the 8- or 16-bit integer
    /// `narrow` reached through a pointer, counted in its own units: of `*p` or `p[i]` as
    /// [`Self::pointer_index`] gives them; of a member of a struct of such integers, the
    /// struct's index times its alignment over the member's, plus the member's place in the
    /// member's units (`ofs*(32/align) + (mbitofs>>3)`), which alone is the index of a member
    /// of what the pointer points at. Any other place is not covered yet.
    pub(super) fn narrow_place(
        &mut self,
        node: &Node,
        narrow: Bitfield,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => self.pointer_index(node, gap),
            Kind::Expr(Expr::Index) => {
                let base = node.children.first().ok_or(Internal::Unlowered)?;
                let base = self.unparenthesised(self.node(*base)?)?;
                if base.typed.etype != Some(Etype::Pointer) || self.whole_member_array(base)? {
                    return Err(gap.into());
                }
                self.pointer_index(node, gap)
            }
            Kind::Expr(Expr::Member) => {
                let of = self.unparenthesised(self.only_child(node)?)?;
                let element = matches!(
                    of.kind,
                    Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                ) && of.typed.etype != Some(Etype::Pointer);
                let pointee = match of.typed.ty.as_ref().ok_or(gap)? {
                    Type::Pointer(pointee) => pointee.as_ref(),
                    ty => ty,
                };
                let align = self.narrow_shape(Some(pointee)).ok_or(gap)?.align;
                let place = node.typed.bitfield.ok_or(gap)?;
                let offset = place
                    .word
                    .checked_mul(WORD_BITS)
                    .and_then(|bits| bits.checked_add(place.byte.checked_mul(BYTE_BITS)?))
                    .and_then(|bits| bits.checked_div(narrow.bits))
                    .ok_or(gap)?;
                let (pointer, index) = if element {
                    self.pointer_index(of, gap)?
                } else {
                    (self.value(of)?, None)
                };
                let index = match self.integer_index(node, index, gap)? {
                    None => int_value(offset).ok_or(gap)?,
                    Some(mut index) => {
                        let scale = align.checked_div(narrow.bits).unwrap_or(1);
                        if scale > 1 {
                            let scale = int_value(scale).ok_or(gap)?;
                            index = self.emit(node, None, Op::MulI, index, Some(scale), gap)?;
                        }
                        if offset != 0 {
                            let offset = int_value(offset).ok_or(gap)?;
                            index = self.emit(node, None, Op::AddI, index, Some(offset), gap)?;
                        }
                        index
                    }
                };
                Ok((pointer, Some((index, IndexWord::Integer))))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-6.44, FTEF-27.10: `narrow`, an 8- or 16-bit integer, read through `pointer` at
    /// `index`: by its `OP_LOADP_*` where the target has it; a signed byte by `OP_LOADP_U8` and
    /// its sign extended where the target has that; else the word that holds it read by
    /// `OP_LOADP_I` at the index's word, shifted up to drop the bits above it and down to drop
    /// those below, the sign extended for a signed one.
    pub(super) fn narrow_load(
        &mut self,
        node: &Node,
        narrow: Bitfield,
        (pointer, index): (Name, Option<Val>),
        gap: Gap,
    ) -> Lowered<Name> {
        let op = match (narrow.bits, narrow.signed) {
            (BYTE_BITS, true) => Op::LoadpI8,
            (BYTE_BITS, false) => Op::LoadpU8,
            (_, true) => Op::LoadpI16,
            (_, false) => Op::LoadpU16,
        };
        let opcodes = self.context_target(node);
        // `*p` is read at the index `QCC_MakeUIntConst(0)`.
        let at = match index {
            Some((at, _)) => at,
            None => uint_value(0).ok_or(gap)?.0,
        };
        let mut load = |op: Op| {
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(pointer),
                b: Some(at),
                c: Some(made),
                ..BodyStatement::bare(op)
            });
            made
        };
        if opcodes.valid(op) {
            return Ok(load(op));
        }
        if op == Op::LoadpI8 && opcodes.valid(Op::LoadpU8) {
            let byte = load(Op::LoadpU8);
            return self.extend(node, byte, narrow, gap);
        }
        let index = match index {
            Some(index) => index,
            None => int_value(0).ok_or(gap)?,
        };
        // A byte's place in its word is two bits of the index, a 16-bit integer's one.
        let (place, shift) = if narrow.bits == BYTE_BITS {
            (BYTE_PLACE, BYTE_SHIFT)
        } else {
            (1, 1)
        };
        let (up, down) = if narrow.signed {
            (Op::LshiftI, Op::RshiftI)
        } else {
            (Op::LshiftU, Op::RshiftU)
        };
        let uint = |value: u32| uint_value(value).ok_or(gap);
        let within = self.emit(node, None, Op::BitandI, index, Some(uint(place)?), gap)?;
        let word_index = self.emit(node, None, Op::RshiftI, index, Some(uint(shift)?), gap)?;
        let word = self.emit(
            node,
            None,
            Op::LoadpI,
            (pointer, None),
            Some(word_index),
            gap,
        )?;
        let bit = self.emit(node, None, Op::MulI, uint(narrow.bits)?, Some(within), gap)?;
        let unused = WORD_BITS.saturating_sub(narrow.bits);
        let shift = self.emit(node, None, Op::SubI, uint(unused)?, Some(bit), gap)?;
        let high = self.emit(node, None, up, word, Some(shift), gap)?;
        Ok(self
            .emit(
                node,
                None,
                down,
                high,
                Some(int_value(unused).ok_or(gap)?),
                gap,
            )?
            .0)
    }

    /// FTEF-31.40: `&a[i]` of an array of 8- or 16-bit integers, which `OP_GLOBALADDRESS`'s
    /// index of words does not count: the index, checked against the array's length and made an
    /// integer, then the array's address, then `OP_ADD_I` of it and the index times the
    /// element's bytes, each folded. `None` for any other operand.
    pub(super) fn narrow_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let (Kind::Expr(Expr::Index), [base, index]) = (operand.kind, operand.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(narrow), Some(def)) = (self.narrow(operand), base.typed.def) else {
            return Ok(None);
        };
        let Some(length) = self.function.index.array_len(def) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) {
            return Ok(None);
        }
        let at = if let Some(constant) = index.typed.constant {
            let at = Constant::int(constant.eval_int().ok_or(gap)?);
            (Name::Immediate(at.immediate().ok_or(gap)?), Some(at))
        } else {
            let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
            let mut at = self.value(index)?;
            if self.checks_bounds(operand) {
                at = self.integer(at, &mut word);
                self.push(BodyStatement {
                    a: Some(at),
                    b: Some(Name::Count(length)),
                    ..BodyStatement::bare(Op::Boundcheck)
                });
            }
            (self.integer(at, &mut word), None)
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(Name::Def(def, 0)),
            c: Some(made),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        let bytes = element_bytes(narrow.bits, gap)?;
        let offset = self.emit(operand, None, Op::MulI, at, Some(bytes), gap)?;
        let address = self.emit(operand, None, Op::AddI, (made, None), Some(offset), gap)?;
        Ok(Some(address.0))
    }

    /// FTEF-31.48: `&s.m` of a bitfield or an 8- or 16-bit member (`QCC_PR_GenerateAddressOf`):
    /// of an 8- or 16-bit one, which `OP_GLOBALADDRESS`'s words do not count, the definition's
    /// address and `OP_ADD_I` of its bytes to the member's; of a wider one, the address at the
    /// member's word; then `OP_ADD_I` of the bytes into the word the member starts at, where
    /// there are any.
    pub(super) fn bitfield_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Name> {
        let Some((Name::Def(def, word), bitfield)) = self.packed(operand, gap)? else {
            return Err(gap.into());
        };
        let bytes = bitfield.offset.checked_div(BYTE_BITS).unwrap_or(0);
        let (index, bytes) = match self.narrow(operand) {
            Some(_) => (0, word.saturating_mul(WORD_BYTES).saturating_add(bytes)),
            None => (word, bytes),
        };
        let index = match index {
            0 => None,
            index => Some(int_immediate(index).ok_or(gap)?),
        };
        let address = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(Name::Def(def, 0)),
            b: index,
            c: Some(address),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        if bytes == 0 {
            return Ok(address);
        }
        Ok(self.made(Op::AddI, address, int_immediate(bytes).ok_or(gap)?))
    }

    /// FTEF-6.46: `a[i].m`, an 8- or 16-bit member of an element at an index that is no
    /// constant, or a bitfield of one, read through the array's address at its units
    /// ([`Self::narrow_element_offset`], [`Self::narrow_element_load`]). `None` for any other
    /// member.
    pub(super) fn narrow_element_member(&mut self, node: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let Some(at) = self.narrow_element_offset(node, gap)? else {
            return Ok(None);
        };
        self.narrow_element_load(node, at, gap).map(Some)
    }

    /// FTEF-6.46: the array, the index in the member's units from its start and the 8- or
    /// 16-bit integer of `node`, a member of an element at an index that is no constant:
    /// [`Self::path`] of the element, `OP_MUL_I` by the member's units in a word, then
    /// `OP_ADD_I` of the member's units in the struct. A bitfield member of such an element
    /// (FTEF-6.15) is the element's word index plus the bitfield's word, its bit offset
    /// dropped (FTEF-6.51), an 8- or 16-bit one's store taken as a narrow integer's. `None` for
    /// any other node, and on a target without `OP_GLOBALADDRESS`.
    pub(super) fn narrow_element_offset(
        &mut self,
        node: &Node,
        gap: Gap,
    ) -> Lowered<Option<(DefId, Name, Bitfield)>> {
        if node.kind == Kind::Expr(Expr::Index) {
            return self.narrow_array_index(node);
        }
        let Some(place) = node.typed.bitfield else {
            return Ok(None);
        };
        if node.kind != Kind::Expr(Expr::Member) {
            return Ok(None);
        }
        let of = self.unparenthesised(self.only_child(node)?)?;
        if !self.indexed_by_value(of)? || !self.context_target(node).valid(Op::Globaladdress) {
            return Ok(None);
        }
        let (def, at, mut word) = self.indexed(of, gap)?;
        let mut at = (self.integer(at, &mut word), None);
        let Some(narrow) = self.narrow(node) else {
            if place.word != 0 {
                let words = int_value(place.word).ok_or(gap)?;
                at = self.emit(node, None, Op::AddI, at, Some(words), gap)?;
            }
            return Ok(Some((def, at.0, place)));
        };
        // `OP_MUL_I` of the index and `t->align/p->type->align`: the element's words counted in the
        // member's units, then the member's own units added.
        let per_word = WORD_BITS.checked_div(narrow.bits).ok_or(gap)?;
        if per_word != 1 {
            let ratio = int_value(per_word).ok_or(gap)?;
            at = self.emit(node, None, Op::MulI, at, Some(ratio), gap)?;
        }
        let bytes = narrow.bits.checked_div(BYTE_BITS).ok_or(gap)?;
        let units = place
            .word
            .checked_mul(per_word)
            .and_then(|w| w.checked_add(place.byte.checked_div(bytes)?))
            .ok_or(gap)?;
        if units != 0 {
            let units = int_value(units).ok_or(gap)?;
            at = self.emit(node, None, Op::AddI, at, Some(units), gap)?;
        }
        Ok(Some((def, at.0, narrow)))
    }

    /// FTEF-6.46: the 8- or 16-bit integer `narrow` at `offset` of its units from the start of
    /// the array `def`, read through `OP_GLOBALADDRESS` of the array and `OP_ADD_I` of the
    /// offset's bytes, at no index as [`Self::narrow_load`] reads; a bitfield's word read by
    /// `OP_LOADA_I` at the offset, then its bits (FTEF-6.15).
    pub(super) fn narrow_element_load(
        &mut self,
        node: &Node,
        (def, offset, narrow): (DefId, Name, Bitfield),
        gap: Gap,
    ) -> Lowered<Name> {
        if self.narrow(node).is_none() {
            let word = self.made(Op::LoadaI, Name::Def(def, 0), offset);
            return self.extend(node, word, narrow, gap);
        }
        let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
        let bytes = element_bytes(narrow.bits, gap)?;
        let offset = self.emit(node, None, Op::MulI, (offset, None), Some(bytes), gap)?;
        let address = self.made(Op::AddI, address, offset.0);
        self.narrow_load(node, narrow, (address, None), gap)
    }

    /// FTEF-31.40: the array, the integer index and the 8- or 16-bit integer of `node`, `a[i]`
    /// of an array of them a name gives at an index that is no constant: the index, checked
    /// against the array's length where the target checks and made an integer. `None` for any
    /// other node, and on a target without `OP_GLOBALADDRESS`.
    fn narrow_array_index(&mut self, node: &Node) -> Lowered<Option<(DefId, Name, Bitfield)>> {
        let gap = Gap::Expr(Expr::Index);
        let [base, index] = node.children.as_slice() else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(narrow), Some(def)) = (self.narrow(node), base.typed.def) else {
            return Ok(None);
        };
        let Some(length) = self.function.index.array_len(def) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name)
            || index.typed.constant.is_some()
            || !self.context_target(node).valid(Op::Globaladdress)
        {
            return Ok(None);
        }
        let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
        let mut at = self.value(index)?;
        if self.checks_bounds(node) {
            at = self.integer(at, &mut word);
            self.push(BodyStatement {
                a: Some(at),
                b: Some(Name::Count(length)),
                ..BodyStatement::bare(Op::Boundcheck)
            });
        }
        Ok(Some((def, self.integer(at, &mut word), narrow)))
    }

    /// FTEF-31.20: `value` stored by [`Self::small_store`] to the 8- or 16-bit `narrow` at
    /// `offset` of its units from the start of the array `def`: through the array's address at
    /// the offset, or on a target whose stores take no offset through `OP_GLOBALADDRESS` of the
    /// array at it (FTEF-31.39).
    pub(super) fn element_small_store(
        &mut self,
        target: &Node,
        (def, offset, narrow): (DefId, Name, Bitfield),
        value: Val,
    ) -> Lowered<()> {
        // FTEF-6.18: a width but 8 and 16 is "ptr-to-bitfld has unsupported bit depth".
        if ![BYTE_BITS, SHORT_BITS].contains(&narrow.bits) {
            return Err(Gap::Store.into());
        }
        let op = small_store_op(narrow);
        if self.context_target(target).stores_at_offset() {
            let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
            return self.small_store(target, op, value, (address, Some((offset, None))));
        }
        let address = self.made(Op::Globaladdress, Name::Def(def, 0), offset);
        self.small_store(target, op, value, (address, None))
    }
}
