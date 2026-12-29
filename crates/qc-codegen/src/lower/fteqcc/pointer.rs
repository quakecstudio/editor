// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_RefToDef, QCC_StoreToPointer, QCC_SupplyConversion

//! Reading and storing what a pointer points at, characters of strings included.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Kind, Node, UnaryOp};
use qc_sema::{Etype, Type};

use super::Fteqcc;
use super::constants::{Val, element_index, int_immediate, int_value};
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::opcodes::small_store_op;
use super::packed::IndexUnits;
use super::sizes::{VECTOR_WORDS, WORD_BITS};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

impl<'t> Fteqcc<'t, '_> {
    /// Whether `node`, `*p`, `p[i]`, `p.m` or `p[i].m`, is reached through a pointer.
    pub(super) fn through_pointer(&self, node: &Node) -> Lowered<bool> {
        let base = match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => return Ok(true),
            // An array of pointers is indexed as an array; FTEF-6.49: a member array of a struct
            // reached through a pointer is indexed through it.
            Kind::Expr(Expr::Index) => match node.children.first() {
                Some(&base) => match self.unparenthesised(self.node(base)?)? {
                    base if self.whole_member_array(base)? => return self.through_pointer(base),
                    // FTEF-31.25: a component of a vector member read through one.
                    base if base.typed.etype == Some(Etype::Vector)
                        && base.kind == Kind::Expr(Expr::Member) =>
                    {
                        return self.through_pointer(base);
                    }
                    base if base
                        .typed
                        .def
                        .and_then(|def| self.function.index.array_len(def))
                        .is_some() =>
                    {
                        return Ok(false);
                    }
                    base => base,
                },
                None => return Ok(false),
            },
            // FTEF-24.1: a field an expression selects is an entity's.
            Kind::Expr(Expr::Member) if Self::selected(node) => return Ok(false),
            // FTEF-24.1: a member of an entity is its field, the entity read through a pointer
            // or not.
            Kind::Expr(Expr::Member) if node.typed.member.is_some() && !self.of_struct(node)? => {
                return Ok(false);
            }
            // A member of a pointer, or of an element read through one; FTEF-31.34: a component
            // of a vector member read through one.
            Kind::Expr(Expr::Member) => match self.unparenthesised(self.only_child(node)?)? {
                of if of.typed.etype == Some(Etype::Vector)
                    && of.kind == Kind::Expr(Expr::Member) =>
                {
                    return self.through_pointer(of);
                }
                of if of.typed.etype != Some(Etype::Pointer)
                    && matches!(
                        of.kind,
                        Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                    ) =>
                {
                    return self.through_pointer(of);
                }
                of => of,
            },
            _ => return Ok(false),
        };
        Ok(base.typed.etype == Some(Etype::Pointer))
    }

    /// FTEF-31.2: the string and the index of `node` when it is `s[i]`, a string's character,
    /// outside `qccx`, which offsets the string instead.
    pub(super) fn character(&self, node: &Node) -> Lowered<Option<(&'t Node, &'t Node)>> {
        let [base, index] = node.children.as_slice() else {
            return Ok(None);
        };
        let base = self.index_base(*base)?;
        let qccx = self
            .tree
            .context()
            .flags_at(node.span.start)
            .has(FteFlag::Qccx);
        // An array of strings, or a row of one, is indexed as an array.
        let array = base.kind == Kind::Expr(Expr::Index)
            || base
                .typed
                .def
                .is_some_and(|def| self.function.index.array_len(def).is_some());
        if base.typed.etype != Some(Etype::String) || qccx || array {
            return Ok(None);
        }
        Ok(Some((base, self.node(*index)?)))
    }

    /// FTEF-31.18: `s[i]`, the string, then the index, then `OP_LOADP_C` of them at a float
    /// index, else `OP_LOADP_U8` of the index made an integer, into a temporary.
    pub(super) fn character_load(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let (string, index) = self.character(node)?.ok_or(gap)?;
        let string = self.value(string)?;
        let at = (self.value(index)?, index.typed.constant);
        let from = index.typed.etype.ok_or(gap)?;
        let (load, at) = if from == Etype::Float {
            (Op::LoadpC, at.0)
        } else {
            (
                Op::LoadpU8,
                self.convert(index, at, from, Etype::Integer, gap)?.0,
            )
        };
        Ok(self.made(load, string, at))
    }

    /// FTEF-31.5: `s[i] = v`, a string's character stored (`QCC_StoreSRefToRef`, `case
    /// REF_STRING:`): the string and the index, then the value; `OP_STOREP_C` of a float where
    /// the target has it, or where it has no `OP_STOREP_I8`, else `OP_STOREP_I8`; the value
    /// made a float or an integer for it, then the index an integer. A target whose stores take
    /// no offset, or without the store, which is emulated, is not covered yet.
    pub(super) fn character_store(&mut self, target: &Node, value: &Node) -> Lowered<Name> {
        let gap = Gap::Store;
        let (string, index) = self.character(target)?.ok_or(gap)?;
        let opcodes = self.context_target(target);
        let from = value.typed.etype.ok_or(gap)?;
        let float = from == Etype::Float;
        let (op, to) = if (float && opcodes.valid(Op::StorepC))
            || (!opcodes.valid(Op::StorepI8) && opcodes.valid(Op::StorepC))
        {
            (Op::StorepC, Etype::Float)
        } else {
            (Op::StorepI8, Etype::Integer)
        };
        if !opcodes.valid(op) || !opcodes.stores_at_offset() {
            return Err(gap.into());
        }
        let string = self.value(string)?;
        let at = (self.value(index)?, index.typed.constant);
        let read = (self.value(value)?, value.typed.constant);
        let stored = self.convert(target, read, from, to, gap)?.0;
        let at_from = index.typed.etype.ok_or(gap)?;
        let at = self.convert(target, at, at_from, Etype::Integer, gap)?.0;
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(string),
            c: Some(at),
            ..BodyStatement::bare(op)
        });
        Ok(stored)
    }

    /// FTEF-31.21, FTEF-4.6: `*p`, `p[i]`, `p.m` or `p[i].m`, read by `OP_LOADP_*` of the
    /// value's type, of the pointer and [`Self::pointer_index`] made an integer
    /// (`QCC_SupplyConversion(ref->index, ev_integer, true)`), none for `*p`, into a temporary.
    /// A struct or a union read whole and an 8- or 16-bit integer or a bitfield are not covered
    /// yet.
    pub(super) fn pointer_load(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        let gap = Gap::Expr(expr);
        // FTEF-31.32, FTEF-6.49: a member array through a pointer read whole is its address,
        // `OP_ADD_PIW` of the pointer and the member's index; at no words the pointer itself.
        if self.whole_member_array(node)? {
            let (pointer, index) = self.pointer_index(node, gap)?;
            let (at, word) = index.ok_or(gap)?;
            if at.1.and_then(Constant::eval_int) == Some(0) {
                return Ok(pointer);
            }
            let at = self.index_integer(node, (at, word), gap)?;
            return Ok(self
                .emit(node, None, Op::AddPiw, (pointer, None), Some(at), gap)?
                .0);
        }
        let etype = node.typed.etype.ok_or(gap)?;
        if matches!(etype, Etype::Struct | Etype::Union) {
            return self.pointer_block(node, gap);
        }
        let load = self.pointer_load_op(node, etype).ok_or(gap)?;
        if let Some(narrow) = self.narrow(node) {
            let (pointer, index) = self.narrow_place(node, narrow, gap)?;
            let index = self.integer_index(node, index, gap)?;
            return self.narrow_load(node, narrow, (pointer, index), gap);
        }
        let (pointer, index) = self.pointer_index(node, gap)?;
        let index = self.integer_index(node, index, gap)?.map(|(at, _)| at);
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(pointer),
            b: index,
            c: Some(made),
            ..BodyStatement::bare(load)
        });
        Ok(made)
    }

    /// The index [`Self::pointer_index`] gave made an integer
    /// (`QCC_SupplyConversion(ref->index, ev_integer, true)`).
    pub(super) fn integer_index(
        &mut self,
        node: &Node,
        index: Option<(Val, IndexWord)>,
        gap: Gap,
    ) -> Lowered<Option<Val>> {
        Ok(match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(node, None, Op::ConvFtoi, at, None, gap)?)
            }
            Some((at, IndexWord::Integer)) => Some(at),
            None => None,
        })
    }

    /// FTEF-31.21: the `OP_LOADP_*` a value of basic type `etype` is read through a pointer by,
    /// a pointer's `OP_LOADP_I` on a target without `OP_LOADP_P`; `None` for a type with none.
    pub(super) fn pointer_load_op(&self, node: &Node, etype: Etype) -> Option<Op> {
        Some(match etype {
            Etype::Float => Op::LoadpF,
            Etype::String => Op::LoadpS,
            Etype::Vector => Op::LoadpV,
            Etype::Entity => Op::LoadpEnt,
            Etype::Field => Op::LoadpFld,
            Etype::Function => Op::LoadpFnc,
            Etype::Integer | Etype::Uint => Op::LoadpI,
            Etype::Pointer if self.context_target(node).valid(Op::LoadpP) => Op::LoadpP,
            Etype::Pointer => Op::LoadpI,
            _ => return None,
        })
    }

    /// FTEF-6.14: a struct or a union read through a pointer into a block, `OP_LOADP_V` for
    /// each three words and `OP_LOADP_I` for each word after them, each at its word's index:
    /// the word alone with no index, the index itself at the first word, a constant index's
    /// sum with the word, else `OP_ADD_I` of the index and the word. One of bits of its own is
    /// not covered yet.
    fn pointer_block(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let ty = node.typed.ty.as_ref().ok_or(gap)?;
        // FTEF-6.53: one of 8- and 16-bit members by its words too.
        let words = self.function.index.struct_shape(ty).ok_or(gap)?.words;
        let (pointer, index) = self.pointer_index(node, gap)?;
        let index = match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(node, None, Op::ConvFtoi, at, None, gap)?)
            }
            Some((at, IndexWord::Integer)) => Some(at),
            None => None,
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                (Op::LoadpV, VECTOR_WORDS)
            } else {
                (Op::LoadpI, 1)
            };
            let word = int_immediate(at).ok_or(gap)?;
            let place = match index {
                None => word,
                Some((index, _)) if at == 0 => index,
                Some((_, Some(constant))) => {
                    let sum = constant
                        .eval_int()
                        .and_then(|first| u32::try_from(first).ok())
                        .map(|first| first.wrapping_add(at))
                        .ok_or(gap)?;
                    int_immediate(sum).ok_or(gap)?
                }
                Some((index, None)) => self.made(Op::AddI, index, word),
            };
            self.push(BodyStatement {
                op,
                a: Some(pointer),
                b: Some(place),
                c: Some(Name::MadeWord(block, at)),
            });
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// FTEF-6.19, FTEF-6.14: the pointer `node` reads through and its index, if any: `p[i]`'s
    /// index scaled by its element's words when more than one, `OP_MUL_F` of a float and
    /// `OP_MUL_I` of an integer; a member's word added to it, `OP_ADD_I` of the index made an
    /// integer where the target has it, else `OP_ADD_F` of it made a float; with no index the
    /// word itself, an integer or a float as the addition would be. Each step folds. The
    /// pointer is read first; one read by statements of its own before an index's is not
    /// covered yet (FTEF-31.34).
    pub(super) fn pointer_index(
        &mut self,
        node: &Node,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => {
                Ok((self.value(self.only_child(node)?)?, None))
            }
            Kind::Expr(Expr::Index) => {
                let [base, at] = node.children.as_slice() else {
                    return Err(gap.into());
                };
                let (base, at) = (self.unparenthesised(self.node(*base)?)?, self.node(*at)?);
                if self.whole_member_array(base)? {
                    return self.member_array_index(node, base, at, gap);
                }
                // FTEF-31.25: a vector member's component at a constant index is the member's
                // index plus the component's word.
                if base.typed.etype == Some(Etype::Vector) && base.kind == Kind::Expr(Expr::Member)
                {
                    let constant = at.typed.constant.ok_or(gap)?;
                    let component = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
                    let (pointer, index) = self.pointer_index(base, gap)?;
                    let held = self.held_load(pointer);
                    let index = self.member_index(node, index, component, gap)?;
                    let pointer = self.push_held(held, pointer);
                    return Ok((pointer, Some(index)));
                }
                // FTEF-6.44: an 8- or 16-bit integer's index counts its own units; FTEF-6.53: a
                // struct of them is counted in its alignment's, `t->bits/t->align` of them.
                let units = self
                    .narrow_shape(node.typed.ty.as_ref())
                    .map(|shape| shape.bits.checked_div(shape.align).unwrap_or(1));
                let words = match (self.narrow(node), units) {
                    (Some(_), _) | (None, Some(_)) => 1,
                    (None, None) => self.element_words(node.typed.ty.as_ref()).ok_or(gap)?,
                };
                let mut word = IndexWord::of(at.typed.etype).ok_or(gap)?;
                let pointer = self.value(base)?;
                let held = self.held_load(pointer);
                let read = self.body.statements.len();
                let mut index = (self.value(at)?, at.typed.constant);
                if let Some(units) = units {
                    let from = at.typed.etype.ok_or(gap)?;
                    index = self.convert(node, index, from, Etype::Integer, gap)?;
                    word = IndexWord::Integer;
                    if units > 1 {
                        let units = int_value(units).ok_or(gap)?;
                        index = self.emit(node, None, Op::MulI, index, Some(units), gap)?;
                    }
                }
                if words > 1 {
                    index = match word {
                        IndexWord::Float => {
                            let size =
                                Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
                            let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                            self.emit(node, None, Op::MulF, index, Some(size), gap)?
                        }
                        IndexWord::Integer => {
                            let size = Constant::int(i32::try_from(words).map_err(|_| gap)?);
                            let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                            self.emit(node, None, Op::MulI, index, Some(size), gap)?
                        }
                    };
                }
                // FTEF-31.34: a pointer a load of its own reads is loaded after the whole index,
                // the load moved past the index's statements.
                if held.is_none()
                    && base.kind != Kind::Expr(Expr::Name)
                    && self.body.statements.len() != read
                {
                    return Err(gap.into());
                }
                let pointer = self.push_held(held, pointer);
                Ok((pointer, Some((index, word))))
            }
            Kind::Expr(Expr::Member) => {
                let of = self.unparenthesised(self.only_child(node)?)?;
                // FTEF-31.34: a vector member's component is the member's index plus its word.
                if of.typed.etype == Some(Etype::Vector) && of.kind == Kind::Expr(Expr::Member) {
                    let component = self.member_word(node, of).ok_or(gap)?;
                    let (pointer, index) = self.pointer_index(of, gap)?;
                    let held = self.held_load(pointer);
                    let index = self.member_index(node, index, component, gap)?;
                    let pointer = self.push_held(held, pointer);
                    return Ok((pointer, Some(index)));
                }
                let name = node.typed.member.as_deref().ok_or(gap)?;
                // `p[i].m` and `(*p).m` of the element, unless it is itself a pointer; `p.m`
                // and `p->m` of what the pointer `p` points at.
                let element = matches!(
                    of.kind,
                    Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                ) && of.typed.etype != Some(Etype::Pointer);
                let pointee = match of.typed.ty.as_ref().ok_or(gap)? {
                    Type::Pointer(pointee) => pointee.as_ref(),
                    ty => ty,
                };
                let shape = self.shape_of(pointee).ok_or(gap)?;
                let member = shape.member(name).ok_or(gap)?.word;
                let (pointer, index) = if element {
                    self.pointer_index(of, gap)?
                } else {
                    (self.value(of)?, None)
                };
                // FTEF-31.34: the member's word is added before the pointer is loaded.
                let held = self.held_load(pointer);
                let index = self.member_index(node, index, member, gap)?;
                let pointer = self.push_held(held, pointer);
                Ok((pointer, Some(index)))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-31.34: the last statement, taken out of the body, when it is the load that made
    /// `loaded`, a pointer or an entity, to be pushed again after the index it is read at: an
    /// entity's pointer field's `OP_LOAD_P` among them.
    pub(super) fn held_load(&mut self, loaded: Name) -> Option<BodyStatement> {
        let last = self.body.statements.last()?;
        let load = matches!(
            last.op,
            Op::LoadP
                | Op::LoadpI
                | Op::LoadpP
                | Op::LoadpFld
                | Op::LoadpEnt
                | Op::LoadEnt
                | Op::LoadaEnt
        );
        if !load || last.c != Some(loaded) {
            return None;
        }
        self.body.statements.pop()
    }

    /// FTEF-31.34: the load [`Self::held_load`] took out, pushed again, making the
    /// pointer where it now is; the pointer, `pointer` when nothing was held.
    pub(super) fn push_held(&mut self, held: Option<BodyStatement>, pointer: Name) -> Name {
        let Some(load) = held else {
            return pointer;
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            c: Some(made),
            ..load
        });
        made
    }

    /// FTEF-6.49, FTEF-31.24: `p->a[i]` or `p[j].a[i]`, an element of the member array `base`
    /// of a struct reached through a pointer: the pointer and the member's index, then the
    /// element's index, checked by `OP_BOUNDCHECK` against the member's length when it is no
    /// constant and the target checks, and scaled by the element's words, added to it: by
    /// `OP_ADD_F` where both are floats, else by `OP_ADD_I` of both made integers. An element of
    /// bits of its own (FTEF-6.53) is not covered yet.
    fn member_array_index(
        &mut self,
        node: &Node,
        base: &Node,
        at: &Node,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        let name = base.typed.member.as_deref().ok_or(gap)?;
        let count = self
            .element_type(self.only_child(base)?)
            .map(|ty| match ty {
                Type::Pointer(pointee) => pointee.as_ref(),
                ty => ty,
            })
            .and_then(|ty| self.shape_of(ty))
            .and_then(|shape| shape.member(name))
            .and_then(|member| member.elements)
            .ok_or(gap)?;
        // FTEF-6.53: an element of 8- and 16-bit members is counted in its alignment's units,
        // `bits/align` of them, the member's word too, `32/align` to a word.
        let narrow = self
            .narrow_shape(node.typed.ty.as_ref())
            .map(|shape| (shape.bits, shape.align));
        let words = match narrow {
            Some((bits, align)) => bits.checked_div(align).unwrap_or(1),
            None => self.element_words(node.typed.ty.as_ref()).ok_or(gap)?,
        };
        let (pointer, start) = self.pointer_index(base, gap)?;
        let (mut start, mut start_word) = start.ok_or(gap)?;
        if let Some((_, align)) = narrow {
            let first = start.1.and_then(Constant::eval_int).ok_or(gap)?;
            let per_word = WORD_BITS.checked_div(align).unwrap_or(1);
            let units = u32::try_from(first)
                .ok()
                .and_then(|first| first.checked_mul(per_word))
                .ok_or(gap)?;
            start = int_value(units).ok_or(gap)?;
            start_word = IndexWord::Integer;
        }
        let read = self.body.statements.len();
        let mut word = IndexWord::of(at.typed.etype).ok_or(gap)?;
        let mut index = (self.value(at)?, at.typed.constant);
        if at.typed.constant.is_none() && self.checks_bounds(node) {
            index = self.index_integer(node, (index, word), gap)?;
            word = IndexWord::Integer;
            self.push(BodyStatement {
                a: Some(index.0),
                b: Some(Name::Count(count)),
                ..BodyStatement::bare(Op::Boundcheck)
            });
        }
        if words > 1 {
            index = match word {
                IndexWord::Float => {
                    let size = Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
                    let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                    self.emit(node, None, Op::MulF, index, Some(size), gap)?
                }
                IndexWord::Integer => {
                    let size = Constant::int(i32::try_from(words).map_err(|_| gap)?);
                    let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                    self.emit(node, None, Op::MulI, index, Some(size), gap)?
                }
            };
        }
        // FTEF-31.34: a pointer read by statements of its own is read after the index's, which
        // moves them, not covered yet.
        if matches!(pointer, Name::Made(_) | Name::MadeWord(..))
            && self.body.statements.len() != read
        {
            return Err(gap.into());
        }
        let sum = if (start_word, word) == (IndexWord::Float, IndexWord::Float) {
            (
                self.emit(node, None, Op::AddF, start, Some(index), gap)?,
                IndexWord::Float,
            )
        } else {
            let start = self.index_integer(node, (start, start_word), gap)?;
            let index = self.index_integer(node, (index, word), gap)?;
            (
                self.emit(node, None, Op::AddI, start, Some(index), gap)?,
                IndexWord::Integer,
            )
        };
        Ok((pointer, Some(sum)))
    }

    /// FTEF-31.19: the index `at`, held as `word` says, made an integer by `OP_CONV_FTOI`
    /// when it is a float, a constant folded.
    pub(super) fn index_integer(
        &mut self,
        node: &Node,
        (at, word): (Val, IndexWord),
        gap: Gap,
    ) -> Lowered<Val> {
        match word {
            IndexWord::Integer => Ok(at),
            IndexWord::Float => self.convert(node, at, Etype::Float, Etype::Integer, gap),
        }
    }

    /// FTEF-6.19: `index` with the member's `word` added, as [`Self::pointer_index`] says.
    fn member_index(
        &mut self,
        node: &Node,
        index: Option<(Val, IndexWord)>,
        word: u32,
        gap: Gap,
    ) -> Lowered<(Val, IndexWord)> {
        if let (0, Some(index)) = (word, index) {
            return Ok(index);
        }
        let (add, conv, made, offset) = if self.context_target(node).valid(Op::AddI) {
            let offset = Constant::int(i32::try_from(word).map_err(|_| gap)?);
            (Op::AddI, Op::ConvFtoi, IndexWord::Integer, offset)
        } else {
            let offset = Constant::float(f32::from(u16::try_from(word).map_err(|_| gap)?));
            (Op::AddF, Op::ConvItof, IndexWord::Float, offset)
        };
        let offset = (
            Name::Immediate(offset.immediate().ok_or(gap)?),
            Some(offset),
        );
        let Some((at, held)) = index else {
            return Ok((offset, made));
        };
        let at = if held == made {
            at
        } else {
            self.emit(node, None, conv, at, None, gap)?
        };
        Ok((self.emit(node, None, add, at, Some(offset), gap)?, made))
    }

    /// FTEF-6.18: `*p = v`, `p[i] = v`, `p.m = v` or `p[i].m = v` (`QCC_StoreToPointer`): the
    /// pointer and its index ([`Self::pointer_index`]), then the value, converted `to` the
    /// pointee's type first (FTEF-29.21). A word type by its `OP_STOREP_*`; a 64-bit value by
    /// `OP_STOREP_I64`, or else two `OP_STOREP_FLD`; a struct or a union word by word, by
    /// [`OpcodeTarget::offset_store_pieces`](qc_progs::OpcodeTarget::offset_store_pieces) on a target whose stores take an offset, each at
    /// its word's index, `OP_ADD_I` of the index and the word, the word alone with no index;
    /// FTEF-6.45, FTEF-6.50: on one whose stores take none, through the pointer moved to the
    /// index by `OP_ADD_PIW`, then by [`OpcodeTarget::moved_store_pieces`](qc_progs::OpcodeTarget::moved_store_pieces) each through the
    /// pointer moved on to its word. A pointer that is a call's value is copied before a call
    /// the value makes (FTE-18.13). A pointee narrower than a word, or of bits of its own, is
    /// not covered yet.
    pub(super) fn pointer_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let etype = target.typed.etype.ok_or(gap)?;
        // FTEF-6.44: an 8- or 16-bit integer by `OP_STOREP_I8` or `OP_STOREP_I16`.
        if let Some(narrow) = self.narrow(target) {
            let (pointer, index) = self.narrow_place(target, narrow, gap)?;
            let index = self.integer_index(target, index, gap)?;
            let mark = self.copies.len();
            let read = (self.value(value)?, value.typed.constant);
            let read = match to {
                Some(to) => self.converted(node, value, read.0, to, gap)?,
                None => read,
            };
            let pointer = self.renamed(pointer, mark);
            let index = index.map(|(at, constant)| (self.renamed(at, mark), constant));
            self.small_store(target, small_store_op(narrow), read, (pointer, index))?;
            return Ok(read.0);
        }
        // FTEF-6.55: a struct of 8- and 16-bit members by its bits.
        if let Some(shape) = self.narrow_shape(target.typed.ty.as_ref()) {
            let shape = (shape.words, shape.bits, shape.align);
            let (pointer, index) = self.pointer_index(target, gap)?;
            let index = self.integer_index(target, index, gap)?;
            let mark = self.copies.len();
            let read = self.value(value)?;
            let pointer = self.renamed(pointer, mark);
            let index = index.map(|(at, constant)| (self.renamed(at, mark), constant));
            let at = (pointer, index, IndexUnits::Aligned);
            self.narrow_struct_store(target, at, read, shape)?;
            return Ok(read);
        }
        let words = self.stored_words(target, etype)?;
        let (pointer, index) = self.pointer_index(target, gap)?;
        let index = match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(target, None, Op::ConvFtoi, at, None, gap)?.0)
            }
            Some((at, IndexWord::Integer)) => Some(at.0),
            None => None,
        };
        let mark = self.copies.len();
        let read = self.value(value)?;
        let value = match to {
            Some(to) => self.converted(node, value, read, to, gap)?.0,
            None => read,
        };
        let pointer = self.renamed(pointer, mark);
        let index = index.map(|index| self.renamed(index, mark));
        self.store_through(target, (pointer, index), value, (etype, words))?;
        Ok(value)
    }

    /// FTEF-6.18, FTEF-6.45, FTEF-6.50: `value`, of basic type `etype` and `words` words when
    /// stored word by word, stored through `pointer` at `index` as [`Self::pointer_store`] says.
    pub(super) fn store_through(
        &mut self,
        target: &Node,
        (pointer, index): (Name, Option<Name>),
        value: Name,
        (etype, words): (Etype, Option<u32>),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        let offset = opcodes.stores_at_offset();
        let pieces = match (words, etype) {
            (Some(words), _) if offset => opcodes.offset_store_pieces(words),
            (Some(words), _) => opcodes.moved_store_pieces(words),
            (None, Etype::Double | Etype::Int64 | Etype::Uint64)
                if !opcodes.valid(Op::StorepI64) =>
            {
                vec![(0, Op::StorepFld), (1, Op::StorepFld)]
            }
            (None, Etype::Double | Etype::Int64 | Etype::Uint64) => vec![(0, Op::StorepI64)],
            (None, _) => vec![(0, etype.storep(&opcodes))],
        };
        // FTEF-6.45: a store with no offset goes through the pointer moved to the index.
        let through = match index {
            // No words leave the pointer where it is, the `OP_ADD_PIW` folded away.
            Some(at) if at == int_immediate(0).ok_or(gap)? => pointer,
            Some(at) if !offset => self.made(Op::AddPiw, pointer, at),
            _ => pointer,
        };
        for (word, op) in pieces {
            // A value of one store is stored whole.
            let a = match (words, word) {
                (None, 0) => Some(value),
                _ => value.word(word),
            };
            let (b, c) = if offset {
                let at = match (index, word) {
                    (Some(at), 0) => at,
                    (Some(at), word) => self.made(Op::AddI, at, int_immediate(word).ok_or(gap)?),
                    (None, 0) if words.is_none() => {
                        self.push(BodyStatement {
                            a,
                            b: Some(through),
                            ..BodyStatement::bare(op)
                        });
                        continue;
                    }
                    (None, word) => int_immediate(word).ok_or(gap)?,
                };
                (through, Some(at))
            } else if word == 0 {
                (through, None)
            } else {
                (
                    self.made(Op::AddPiw, through, int_immediate(word).ok_or(gap)?),
                    None,
                )
            };
            self.push(BodyStatement {
                op,
                a,
                b: Some(b),
                c,
            });
        }
        Ok(())
    }
}
