// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromArray, QCC_StoreToArray

//! Elements of an array read and stored by calls of its `ArrayGet*` and `ArraySet*` functions, on a
//! target with no opcodes for them.

use qc_progs::{Op, OpcodeTarget};
use qc_sema::tree::{Expr, Kind, Node};
use qc_sema::{DefId, Etype, SimpleType, Type};

use super::constants::float_immediate;
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::sizes::{PAIR_WORDS, VECTOR_WORDS};
use super::{Fteqcc, SETTER_VALUE_SLOT, ValueUse};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

/// [`VECTOR_WORDS`] as the float a vector array's index is scaled by (FTEF-31.2).
pub(super) const VECTOR_WORDS_FLOAT: f32 = 3.0;

/// How often an accessor's index is read (FTEF-29.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexRead {
    /// By the one call, which may take it from the statement that made it.
    Once,
    /// By the getter and then the setter, so it stays where it was made.
    Twice,
}

/// What an array an accessor function reads or stores holds (FTEF-19.78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArrayOf {
    /// Values of a word.
    Words,
    /// Vectors, whose index the accessor takes divided by 3.
    Vectors,
    /// Values of two or three words in an array of another type than vectors, a vector in a
    /// row of an array type or a struct: the index counts words, the value is read a word at a
    /// time into a block (FTE-13.12) and stored to a setter by `OP_STORE_V` (FTEF-32.27).
    Wide(u32),
}

impl ArrayOf {
    /// The words of an element.
    pub(super) const fn words(self) -> u32 {
        match self {
            Self::Words => 1,
            Self::Vectors => VECTOR_WORDS,
            Self::Wide(words) => words,
        }
    }

    /// The store of an element by its size.
    pub(super) const fn store(self) -> Op {
        match self {
            Self::Words => Op::StoreF,
            Self::Vectors | Self::Wide(_) => Op::StoreV,
        }
    }
}

impl<'t> Fteqcc<'t, '_> {
    /// FTEF-31.15, FTEF-31.35: `a[i]` or `a[i].m` at an index that is no constant on a target
    /// with `OP_FETCH_GBL_*` (Hexen II's): [`Self::indexed`], the index in words, then the
    /// `OP_FETCH_GBL_*` of the element's type of the array at it, a vector's index divided by 3
    /// first; a struct's words fetched one at a time into a block, each at the index plus its
    /// word.
    pub(super) fn fetched(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let fetch = match node.typed.etype.ok_or(gap)? {
            Etype::Float | Etype::Integer | Etype::Pointer | Etype::Field => Some(Op::FetchGblF),
            Etype::Vector => Some(Op::FetchGblV),
            Etype::String => Some(Op::FetchGblS),
            Etype::Entity => Some(Op::FetchGblE),
            Etype::Function => Some(Op::FetchGblFnc),
            Etype::Struct | Etype::Union => None,
            _ => return Err(gap.into()),
        };
        let (def, at, word) = self.indexed(node, gap)?;
        let at = match word {
            IndexWord::Float => at,
            IndexWord::Integer => self.made_from(Op::ConvItof, at),
        };
        match fetch {
            Some(Op::FetchGblV) => {
                let at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
                Ok(self.made(Op::FetchGblV, Name::Def(def, 0), at))
            }
            Some(fetch) => Ok(self.made(fetch, Name::Def(def, 0), at)),
            None => {
                let ty = self.element_type(node).ok_or(gap)?;
                let words = self.shape_of(ty).ok_or(gap)?.words;
                let block = self.next();
                self.body.effects.push((block, Effect::Block(words)));
                for word in 0..words {
                    let index = match word {
                        0 => at,
                        word => {
                            let word = f32::from(u16::try_from(word).map_err(|_| gap)?);
                            self.made(Op::AddF, at, float_immediate(word))
                        }
                    };
                    self.push(BodyStatement {
                        a: Some(Name::Def(def, 0)),
                        b: Some(index),
                        c: Some(Name::MadeWord(block, word)),
                        ..BodyStatement::bare(Op::FetchGblF)
                    });
                }
                Ok(Name::Made(block))
            }
        }
    }

    /// FTEF-29.14: the array, the index and what the array holds of `target`, an element at
    /// an index that is no constant of an array a name gives, when its accessors read and store
    /// it; `None` for any other target.
    pub(super) fn accessed_element(
        &self,
        target: &Node,
    ) -> Lowered<Option<(DefId, &'t Node, ArrayOf)>> {
        // A struct's member of such an element is read and stored by them too (FTEF-31.36).
        let element = match target.kind {
            Kind::Expr(Expr::Member) => self.only_child(target)?,
            _ => target,
        };
        let (Kind::Expr(Expr::Index), [base, index]) = (element.kind, element.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let Some(def) = base
            .typed
            .def
            .filter(|_| base.kind == Kind::Expr(Expr::Name))
        else {
            return Ok(None);
        };
        if index.typed.constant.is_some() {
            return Ok(None);
        }
        let by = [Op::Globaladdress, Op::GstorepF, Op::Call1h];
        Ok(self.accessed(target, def, &by).map(|of| (def, index, of)))
    }

    /// The array `def` an element of `node`'s type is read from or stored to by its
    /// `ArrayGet*` or `ArraySet*` function at `node`: whether it holds vectors, whose index is
    /// divided by 3; `None` where the target reads or stores arrays by opcodes, or the element
    /// is not covered yet.
    fn accessed(&self, node: &Node, def: DefId, by: &[Op]) -> Option<ArrayOf> {
        let target = self.context_target(node);
        if by.iter().any(|&op| target.valid(op)) {
            return None;
        }
        let index = self.function.index;
        index.array_len(def)?;
        // A vector array's index is divided by 3: the array's own type decides (`if
        // (base.sym->type->type == ev_vector)`), whatever the type read from it.
        // FTEF-19.92: a typedef stands for the type it names; FTEF-9.3: a class is an entity.
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        let vectors = *base_of(&index.def(def)?.ty) == Type::Simple(SimpleType::Vector);
        match base_of(node.typed.ty.as_ref()?) {
            Type::Simple(SimpleType::Vector) if vectors => Some(ArrayOf::Vectors),
            Type::Simple(SimpleType::Vector) => Some(ArrayOf::Wide(VECTOR_WORDS)),
            Type::Simple(SimpleType::Float | SimpleType::String | SimpleType::Entity)
            | Type::Field(_)
            | Type::Function(_) => Some(ArrayOf::Words),
            Type::Named(_) if node.typed.etype == Some(Etype::Entity) => Some(ArrayOf::Words),
            // FTE-13.12: a struct of more than one word, a word at a time.
            ty if !vectors => self
                .shape_of(ty)
                .map(|shape| shape.words)
                .filter(|&words| words >= 2)
                .map(ArrayOf::Wide),
            _ => None,
        }
    }

    /// The float index an `ArrayGet*` or `ArraySet*` function of the array `of` takes for
    /// `node`, an element at `index` or a struct's member of one: a member's the element's
    /// index scaled to words and its word added ([`Self::indexed`], FTE-13.12); an element's
    /// the index, a vector array's scaled to words by 3.
    pub(super) fn accessor_index(
        &mut self,
        node: &Node,
        index: &Node,
        of: ArrayOf,
        gap: Gap,
    ) -> Lowered<Name> {
        if index.typed.ty != Some(Type::Simple(SimpleType::Float)) {
            return Err(gap.into());
        }
        // FTEF-5.2: an element of a row, the rows' index scaled to their words and the
        // element's added (FTE-13.12).
        let chained = node
            .children
            .first()
            .map(|&base| self.node(base))
            .transpose()?
            .is_some_and(|base| base.kind == Kind::Expr(Expr::Index));
        if node.kind == Kind::Expr(Expr::Index) && chained {
            return Ok(self.indexed(node, gap)?.1);
        }
        if node.kind == Kind::Expr(Expr::Member) {
            // A vector element's component is a word FTEQCC reaches by `OP_ADD_I`, which a
            // target reading arrays by accessors has not ("Opcode ADD_I not valid for target").
            let vector = self.only_child(node)?.typed.etype == Some(Etype::Vector);
            if of == ArrayOf::Vectors || vector {
                return Err(gap.into());
            }
            return Ok(self.indexed(node, gap)?.1);
        }
        let at = self.value(index)?;
        // An element of more words than one is at the index scaled to its words.
        match of {
            ArrayOf::Words => Ok(at),
            ArrayOf::Vectors => Ok(self.made(Op::MulF, at, float_immediate(VECTOR_WORDS_FLOAT))),
            ArrayOf::Wide(words) => {
                let words = f32::from(u8::try_from(words).map_err(|_| gap)?);
                Ok(self.made(Op::MulF, at, float_immediate(words)))
            }
        }
    }

    /// FTEF-32.25: `value`, a struct of `words` words, copied to the slots from `slot` in
    /// pieces, by the widest store `target` has for each, to the words of its slots: of a slot
    /// that is one of the call's `operands`, to a value of its own, made at its first piece,
    /// which `operand` names.
    pub(super) fn wide_pieces(
        &mut self,
        value: Name,
        (slot, operands): (usize, usize),
        (words, target): (u32, OpcodeTarget),
        operand: &mut [Option<Name>; 2],
    ) -> Lowered<()> {
        for (op, word) in target.store_pieces(words) {
            let at = usize::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                .map_err(|_| Internal::TooLarge)?;
            let at = slot.saturating_add(at);
            let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
            let to = match operand.get_mut(at).filter(|_| at < operands) {
                Some(register) => {
                    let made = match *register {
                        Some(Name::Made(made)) => made,
                        _ => self.next(),
                    };
                    // The words left for the slot: a piece of fewer is one of several that
                    // write the value's words.
                    let left = words.saturating_sub(word).min(VECTOR_WORDS);
                    let stored = match op {
                        Op::StoreV => VECTOR_WORDS,
                        Op::StoreI64 => PAIR_WORDS,
                        _ => 1,
                    };
                    let whole = within == 0 && stored == left;
                    if within == 0 {
                        *register = Some(Name::Made(made));
                        if !whole {
                            self.body.effects.push((made, Effect::Block(left)));
                        }
                    }
                    if whole {
                        Some(Name::Made(made))
                    } else {
                        Some(Name::MadeWord(made, within))
                    }
                }
                None => {
                    let at = u8::try_from(at).map_err(|_| Internal::TooLarge)?;
                    Name::Parameter(at).word(within)
                }
            };
            self.push(BodyStatement {
                a: value.word(word),
                b: to,
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }

    /// FTEF-19.78: `a[i]` of an index that is no constant, or a struct's member of it, on a
    /// target with no opcode to read an array by: [`Self::accessor_index`], a vector array's
    /// divided back by 3, stored to the getter's parameter unless it folds, or its own operand
    /// with `OP_CALL1H`, then the call of `ArrayGet*`; the value is the call's.
    pub(super) fn array_get(&mut self, node: &Node, def: DefId, index: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let of = self
            .accessed(node, def, &[Op::LoadaF, Op::GloadF, Op::FetchGblF])
            .ok_or(gap)?;
        let at = self.accessor_index(node, index, of, gap)?;
        Ok(self.getter_call(node, Name::ArrayGet(def), (at, of), IndexRead::Once))
    }

    /// FTEF-19.78: the call of an array's `ArrayGet*`, `getter`, at the index `at`, a vector
    /// array's divided back by 3: the index its own operand with `OP_CALL1H`, else stored to
    /// the getter's parameter, into the statement that made it when it is read once and that
    /// is the last; the value is the call's, live in `RETURN`.
    pub(super) fn getter_call(
        &mut self,
        node: &Node,
        getter: Name,
        (mut at, of): (Name, ArrayOf),
        read: IndexRead,
    ) -> Name {
        if let ArrayOf::Wide(words) = of {
            return self.getter_block(node, getter, (at, words));
        }
        let mut fold = read == IndexRead::Once;
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
            fold = true;
        }
        let getter = Some(getter);
        if self.context_target(node).valid(Op::Call1h) {
            if at == Name::Return {
                self.live = None;
            }
            self.clobber();
            self.push(BodyStatement {
                a: getter,
                b: Some(at),
                ..BodyStatement::bare(Op::Call1h)
            });
        } else {
            let parameter = Some(Name::Parameter(0));
            if let Some(made) = self.made_last(at).filter(|_| fold) {
                made.c = parameter;
            } else {
                self.store(at, Name::Parameter(0));
            }
            self.clobber();
            self.push(BodyStatement {
                a: getter,
                ..BodyStatement::bare(Op::Call1)
            });
        }
        self.live = Some(of.words());
        Name::Return
    }

    /// FTE-13.12: an element of `words` words read by an array's `ArrayGet*`, `getter`, a word
    /// at a time into a block taken first, at the word index `at`: the index stored to the
    /// getter's parameter and read again for the next words, so never folded, each word's index
    /// `ADD_F` of the word into the parameter, or with `OP_CALL1H` each the call's own
    /// operand, and each call's value stored to its word.
    fn getter_block(&mut self, node: &Node, getter: Name, (at, words): (Name, u32)) -> Name {
        let getter = Some(getter);
        let by_operands = self.context_target(node).valid(Op::Call1h);
        if at == Name::Return {
            self.live = None;
        }
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut offset = 0.0_f32;
        for word in 0..words {
            if by_operands {
                let index = if word == 0 {
                    at
                } else {
                    self.made(Op::AddF, at, float_immediate(offset))
                };
                self.push(BodyStatement {
                    a: getter,
                    b: Some(index),
                    ..BodyStatement::bare(Op::Call1h)
                });
            } else {
                self.push(if word == 0 {
                    BodyStatement {
                        a: Some(at),
                        b: Some(Name::Parameter(0)),
                        ..BodyStatement::bare(Op::StoreF)
                    }
                } else {
                    BodyStatement {
                        op: Op::AddF,
                        a: Some(at),
                        b: Some(float_immediate(offset)),
                        c: Some(Name::Parameter(0)),
                    }
                });
                self.push(BodyStatement {
                    a: getter,
                    ..BodyStatement::bare(Op::Call1)
                });
            }
            self.push(BodyStatement {
                a: Some(Name::Return),
                b: Some(Name::MadeWord(block, word)),
                ..BodyStatement::bare(Op::StoreF)
            });
            offset += 1.0;
        }
        Name::Made(block)
    }

    /// FTEF-29.14: the call of the array `def`'s `ArraySet*` storing `stored` at the index
    /// `at` an update read the element at: the index, a vector array's divided back by 3,
    /// stored to the setter's first parameter, the value to its second by the element's size.
    pub(super) fn setter_call(&mut self, def: DefId, (mut at, of): (Name, ArrayOf), stored: Name) {
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
        }
        if let Some(made) = self.made_last(at).filter(|_| of == ArrayOf::Vectors) {
            made.c = Some(Name::Parameter(0));
        } else {
            self.store(at, Name::Parameter(0));
        }
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(Name::Parameter(1)),
            ..BodyStatement::bare(of.store())
        });
        self.clobber();
        self.push(BodyStatement {
            a: Some(Name::ArraySet(def)),
            ..BodyStatement::bare(Op::Call2)
        });
    }

    /// FTEF-19.78: `a[i] = v` of an index that is no constant, or `a[i].m = v`, on a target
    /// with no opcode to store an array by: [`Self::accessor_index`], then the value, the
    /// index, a vector array's divided back by 3, stored to the setter's first parameter
    /// unless it folds, the value, converted to `to` when the assignment `node` converts it, to
    /// its second by its size `store`, then the call of `ArraySet*`. The assignment's value is
    /// the value stored; one still in `RETURN` that is `used` is copied before the call
    /// (FTE-18.13).
    pub(super) fn array_set(
        &mut self,
        (node, target): (&Node, &Node),
        value: &Node,
        (store, used): (Op, ValueUse),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let element = if target.kind == Kind::Expr(Expr::Member) {
            self.only_child(target)?
        } else {
            target
        };
        let [base, index] = element.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        // FTEF-5.2: an element of a row is the array's, at the chain's index.
        let def = match base.kind {
            Kind::Expr(Expr::Name) => base.typed.def,
            Kind::Expr(Expr::Index) => self.root_def(base),
            _ => None,
        }
        .ok_or(gap)?;
        let by = [Op::Globaladdress, Op::GstorepF];
        if let Some(words) = self.wide_element(target, def, &by) {
            return self.wide_set(target, (def, index), value, words);
        }
        let of = self.accessed(target, def, &by).ok_or(gap)?;
        // A vector array's index counts words, then its setter's counts vectors.
        let at = self.accessor_index(target, index, of, gap)?;
        let mark = self.copies.len();
        let stored = self.value(value)?;
        // FTEF-29.21: a value of another type than the element's is converted first.
        let stored = match to {
            Some(to) => self.converted(node, value, stored, to, gap)?.0,
            None => stored,
        };
        let returned = at == Name::Return;
        let mut at = self.renamed(at, mark);
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
        }
        // FTEF-31.35: with `OP_CALL1H` the index and the value are the call's own operands, a
        // value still in `RETURN` copied out of it first (`QCC_ClobberDef`) and the copy read.
        if self.context_target(target).valid(Op::Call1h) {
            let mark = self.copies.len();
            self.clobber();
            let stored = self.renamed(stored, mark);
            self.push(BodyStatement {
                op: Op::Call2h,
                a: Some(Name::ArraySet(def)),
                b: Some(at),
                c: Some(stored),
            });
            return Ok(stored);
        }
        if let Some(made) = self.made_last(at) {
            made.c = Some(Name::Parameter(0));
        } else {
            self.store(at, Name::Parameter(0));
            // An index that was a call's value is read, even from its copy, and the value
            // stored after it is no longer copied before the call.
            if returned {
                self.live = None;
            }
        }
        // FTEF-32.27: the value is the setter's second argument, stored by its size.
        let by_size = if store == Op::StoreV {
            Op::StoreV
        } else {
            of.store()
        };
        // FTE-18.13: the stored value is the assignment's, still live, which the call copies.
        let live = match (used, stored) {
            (ValueUse::Read, Name::Return) => {
                Some(if store == Op::StoreV { VECTOR_WORDS } else { 1 })
            }
            _ => self.live,
        };
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(Name::Parameter(1)),
            ..BodyStatement::bare(by_size)
        });
        self.live = live;
        let mark = self.copies.len();
        self.clobber();
        self.push(BodyStatement {
            a: Some(Name::ArraySet(def)),
            ..BodyStatement::bare(Op::Call2)
        });
        Ok(self.renamed(stored, mark))
    }

    /// The words of `target`, an element of the array `def` at an index that is no constant,
    /// when it is a struct or a union of more than a vector's words on a target with no opcode
    /// `by` stores an array by (FTEF-32.25).
    fn wide_element(&self, target: &Node, def: DefId, by: &[Op]) -> Option<u32> {
        let opcodes = self.context_target(target);
        if target.kind != Kind::Expr(Expr::Index) || by.iter().any(|&op| opcodes.valid(op)) {
            return None;
        }
        let index = self.function.index;
        if index.def(def)?.ty == Type::Simple(SimpleType::Vector) {
            return None;
        }
        target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.shape_of(ty))
            .map(|shape| shape.words)
            .filter(|&words| words > VECTOR_WORDS)
    }

    /// FTEF-32.25, FTEF-19.78, FTEF-31.35: `a[i] = v` of a struct of `words` words, more than a
    /// vector's: the index scaled to its words, then the value the setter's argument in pieces,
    /// a slot each from the second, then the index stored to the first slot unless it is the
    /// call's own operand, and the call, which counts the slots.
    fn wide_set(
        &mut self,
        target: &Node,
        (def, index): (DefId, &Node),
        value: &Node,
        words: u32,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let at = self.accessor_index(target, index, ArrayOf::Wide(words), gap)?;
        let mark = self.copies.len();
        let stored = self.value(value)?;
        if !matches!(stored, Name::Def(..) | Name::Made(_)) {
            return Err(gap.into());
        }
        let at = self.renamed(at, mark);
        let opcodes = self.context_target(target);
        let by_operands = opcodes.valid(Op::Call1h);
        let mut operand = [None; 2];
        let operands = if by_operands { operand.len() } else { 0 };
        self.wide_pieces(
            stored,
            (SETTER_VALUE_SLOT, operands),
            (words, opcodes),
            &mut operand,
        )?;
        if !by_operands {
            self.store(at, Name::Parameter(0));
        }
        if at == Name::Return {
            self.live = None;
        }
        self.clobber();
        let slots = usize::try_from(words.div_ceil(VECTOR_WORDS)).map_err(|_| gap)?;
        let calls = if by_operands {
            Op::CALLS_BY_OPERANDS
        } else {
            Op::CALLS
        };
        let call = *calls.get(slots.saturating_add(1)).ok_or(gap)?;
        self.push(BodyStatement {
            op: call,
            a: Some(Name::ArraySet(def)),
            b: by_operands.then_some(at),
            c: operand.get(SETTER_VALUE_SLOT).copied().flatten(),
        });
        Ok(stored)
    }
}
