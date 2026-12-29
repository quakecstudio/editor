// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromArray, QCC_StoreToArray

//! Elements of an array: finding one, and reading and storing it by the target's opcodes.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{ConstType, Constant, Expr, Kind, Node};
use qc_sema::{
    CScalar, DefId, Emulation, Etype, Folded, SimpleType, StructShape, Type, emulation, fold,
};

use super::Fteqcc;
use super::constants::{Val, element_index, float_immediate, int_immediate, int_value};
use super::field::vector_component;
use super::gap::{Gap, Lowered};
use super::opcodes::{array_load_op, field_load_op, global_load_op, global_store_op};
use super::packed::IndexUnits;
use super::sizes::{VECTOR_WORDS, WORD_BYTES};
use crate::ir::{BodyStatement, Effect, Name};

/// An element at an index that is no constant: the index, scaled to words, and the words before
/// it.
pub(super) type Element = (Name, IndexWord);

/// What an array's index is held as while it is scaled (FTEF-31.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexWord {
    /// The float it is written as.
    Float,
    /// An integer, as written or made by `OP_CONV_FTOI`.
    Integer,
}

impl IndexWord {
    /// What an index of the basic type `etype` is held as, an enum's or a typedef's that of
    /// the type it stands for; `None` for a type not covered yet.
    pub(super) const fn of(etype: Option<Etype>) -> Option<Self> {
        match etype {
            Some(Etype::Float) => Some(Self::Float),
            Some(Etype::Integer) => Some(Self::Integer),
            _ => None,
        }
    }
}

/// What the chain of elements and members a path reads starts at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    /// A definition, read as a global.
    Definition,
    /// An entity's field, or a definition (FTEF-31.33, FTEF-6.34).
    Field,
}

impl Fteqcc<'_, '_> {
    /// FTEF-31.47: whether `node` is a vector's component by index, the vector an array's
    /// element at an index that is no constant, on a target that reads and stores elements by
    /// the array's functions, which divide the index by the element's words (`OP_DIV_F`): not
    /// lowered, so refused where it is read or stored.
    pub(super) fn element_component_by_functions(&self, node: &Node) -> Lowered<bool> {
        let (Kind::Expr(Expr::Index), [base, _]) = (node.kind, node.children.as_slice()) else {
            return Ok(false);
        };
        let base = self.index_base(*base)?;
        let (Kind::Expr(Expr::Index), [_, index]) = (base.kind, base.children.as_slice()) else {
            return Ok(false);
        };
        Ok(base.typed.ty == Some(Type::Simple(SimpleType::Vector))
            && self.node(*index)?.typed.constant.is_none()
            && !self.context_target(node).indexes_words())
    }

    /// Whether a chain of elements and members, `node`, has an element at an index that is no
    /// constant.
    pub(super) fn indexed_by_value(&self, node: &Node) -> Lowered<bool> {
        let mut at = node;
        loop {
            match (at.kind, at.children.as_slice()) {
                (Kind::Expr(Expr::Index), [base, index]) => {
                    if self.node(*index)?.typed.constant.is_none() {
                        return Ok(true);
                    }
                    at = self.node(*base)?;
                }
                (Kind::Expr(Expr::Member | Expr::Paren), [base]) => at = self.node(*base)?,
                _ => return Ok(false),
            }
        }
    }

    /// The array `node` names alone, its head, outside `brokenarray` (FTEF-21.30).
    pub(super) fn array_head(&self, node: &Node) -> Option<DefId> {
        let def = node.typed.def?;
        (node.kind == Kind::Expr(Expr::Name)
            && self.function.index.array_len(def).is_some()
            && !self.broken_array(node))
        .then_some(def)
    }

    /// FTEF-31.2: `a[i]` of a constant index, the element of the array or the vector `a` it
    /// names, a word for each word before it; a vector array's index is scaled by 3 as a
    /// constant, made where it is. An index that is no constant, and an element of anything
    /// else, are not covered yet.
    pub(super) fn element(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let [base, index] = node.children.as_slice() else {
            return Err(gap.into());
        };
        if let Some(read) = self.packed_read(node, gap)? {
            return Ok(read);
        }
        if self.element_component_by_functions(node)? {
            return Err(gap.into());
        }
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        // FTEF-31.40: an element of an array of 8- or 16-bit integers at an index that is no
        // constant is read through its address.
        if index.typed.constant.is_none()
            && self.context_target(node).valid(Op::Globaladdress)
            && let Some(narrow) = self.narrow(node)
            && let Some(address) = self.narrow_address(node, gap)?
        {
            return self.narrow_load(node, narrow, (address, None), gap);
        }
        if let Some(read) = self.vector_field_element(node, (base, index), gap)? {
            return Ok(read);
        }
        let vector = Some(Type::Simple(SimpleType::Vector));
        // FTEF-26.13: a constant vector's element is a constant word of it, once the vector's
        // and the index's own statements are emitted.
        if let (Some(vector), Some(constant)) = (base.typed.constant, index.typed.constant) {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            self.value(base)?;
            self.value(index)?;
            return self.constant_word(vector, at, gap);
        }
        // FTEF-31.27: a vector value at a constant index, a call's or a statement's, is that
        // word of the return global or of the temporary.
        if !matches!(
            base.kind,
            Kind::Expr(Expr::Index | Expr::Name | Expr::Member)
        ) && base.typed.ty == vector
            && let Some(constant) = index.typed.constant
        {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            let value = self.value(base)?;
            return value.word(at).ok_or_else(|| gap.into());
        }
        if index.typed.constant.is_some()
            && let Some(entity) = self.field_rooted(node)?
        {
            return self.rooted_load(node, entity, gap);
        }
        // FTEF-31.33: an element of an entity's array of fields.
        if self.member_element(node)?.is_some() {
            return self.loaded(node, gap);
        }
        // FTEF-31.34: an element of a struct field's member array at an index that is no
        // constant.
        if let Some(entity) = self.field_rooted(node)? {
            return self.rooted_load(node, entity, gap);
        }
        // FTEF-31.32, FTEF-31.47: an element of a struct's member array, or of an element, at
        // an index that is no constant, is read at the definition's words.
        let chained = base.kind == Kind::Expr(Expr::Index)
            || (base.kind == Kind::Expr(Expr::Member) && self.of_struct(base)?);
        if chained && self.indexed_by_value(node)? {
            let target = self.context_target(node);
            return if target.valid(Op::LoadaF) {
                self.loaded(node, gap)
            } else if target.valid(Op::GloadF) {
                self.global_loaded(node, gap)
            } else {
                // FTEF-19.78: else by the array's getter, at the chain's index in words.
                let def = self.root_def(node).ok_or(gap)?;
                let index = self.node(*node.children.get(1).ok_or(gap)?)?;
                self.array_get(node, def, index)
            };
        }
        // FTEF-31.32: an element of an element, every index a constant, is the definition's
        // word the chain reaches.
        if base.kind == Kind::Expr(Expr::Index)
            && base.typed.ty != Some(Type::Simple(SimpleType::Vector))
            && let (def, None, word) = self.path(node, gap)?
        {
            return Ok(Name::Def(def, word));
        }
        // The base is read before the index.
        let inner = match base.kind {
            Kind::Expr(Expr::Index) => Some(self.element(base)?),
            Kind::Expr(Expr::Name) => None,
            Kind::Expr(Expr::Member) if self.of_struct(base)? => {
                return match self.path(node, gap)? {
                    (def, None, word) => Ok(Name::Def(def, word)),
                    (_, Some(_), _) => Err(gap.into()),
                };
            }
            _ => return Err(gap.into()),
        };
        let Some(constant) = index.typed.constant else {
            let target = self.context_target(node);
            let def = base.typed.def.filter(|_| inner.is_none()).ok_or(gap)?;
            return if target.valid(Op::LoadaF) {
                self.loaded(node, gap)
            } else if target.valid(Op::GloadF) {
                self.global_loaded(node, gap)
            } else if target.valid(Op::FetchGblF) && self.prefixed(def) {
                self.fetched(node, gap)
            } else {
                self.array_get(node, def, index)
            };
        };
        self.value(index)?;
        // A vector's word, of a vector or of a vector array's element, or an array's element.
        let (def, offset, array) = match (inner, base.typed.def) {
            (Some(Name::Def(def, offset)), _) if base.typed.ty == vector => (def, offset, false),
            (None, Some(def)) => match self.function.index.array_len(def) {
                Some(_) => (def, 0, true),
                None if base.typed.ty == vector => (def, 0, false),
                None => return Err(gap.into()),
            },
            _ => return Err(gap.into()),
        };
        if !array {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            if let (None, Some(vector)) = (inner, base.typed.constant) {
                return self.constant_word(vector, at, gap);
            }
            return Ok(Name::Def(def, offset.saturating_add(at)));
        }
        if base.typed.constant.is_some() {
            return Err(gap.into());
        }
        // FTE-13.6: an index outside the array is its word as FTEQCC reads it, which the
        // writer refuses.
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let words = self.element_words(self.element_type(node)).ok_or(gap)?;
        if words > 1 {
            // The index scaled by `OP_MUL_F` of the element's words, which folds.
            let size = Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
            if constant.const_type() != ConstType::Float {
                return Err(gap.into());
            }
            if let Some(Folded::Constant(scaled)) =
                fold(Op::MulF, Some(constant), Some(size), &mut Vec::new())
            {
                let made = Name::Immediate(scaled.immediate().ok_or(gap)?);
                let at = self.next();
                self.body.effects.push((at, Effect::Make(made)));
            }
        }
        Ok(Name::Def(def, at.wrapping_mul(words)))
    }

    /// FTEF-6.19: the word of the member `node` selects of the struct or union its child, a
    /// definition or an array's element, is, by the member's name: a union's members all at
    /// its start; a vector's component by its name. `None` for a member array, and
    /// for a bitfield or a narrow integer, which the layout leaves out.
    pub(super) fn member_word(&self, node: &Node, of: &Node) -> Option<u32> {
        let name = node.typed.member.as_deref()?;
        // FTEF-24.2: a vector's component, of a definition or an element, is its word by the
        // selector's name.
        if of.typed.etype == Some(Etype::Vector) && of.typed.constant.is_none() {
            return vector_component(name);
        }
        let shape = self.shape_of(self.element_type(of)?)?;
        // FTEF-6.38: an anonymous member's members are the struct's own.
        let member = shape
            .members
            .iter()
            .chain(&shape.reached)
            .find(|member| member.name == name && member.elements.is_none())?;
        Some(member.word)
    }

    /// FTEF-31.24, FTEF-31.7, FTEF-6.19, FTEF-31.32: the array and the word index of `a[i]`,
    /// `a[i].m` or `s.m[i]`, an element at an index that is no constant, or a member of one, on
    /// a target that reads and stores arrays by opcodes: [`Self::path`] with its one index.
    pub(super) fn indexed(&mut self, node: &Node, gap: Gap) -> Lowered<(DefId, Name, IndexWord)> {
        match self.path(node, gap)? {
            (def, Some((at, word)), _) => Ok((def, at, word)),
            (_, None, _) => Err(gap.into()),
        }
    }

    /// FTEF-31.24, FTEF-31.7, FTEF-6.19, FTEF-31.32: the definition `node` is in, a chain of
    /// elements and struct members from a definition, with the index of its one element at an
    /// index that is no constant and the words before it. The index is made an integer and
    /// checked against its array's length by `OP_BOUNDCHECK` when the target has it and
    /// `boundchecks` is on; scaled by the element's words when more than one, `OP_MUL_F` of a
    /// float and `OP_MUL_I` of an integer; then the words before it added at once, and each
    /// member's and constant element's after it in turn, `OP_ADD_I` of an integer when the
    /// target has it, else `OP_ADD_F` of a float. The index is a float or an integer as the
    /// last step left it. With no such index, the words of the whole chain.
    pub(super) fn path(&mut self, node: &Node, gap: Gap) -> Lowered<(DefId, Option<Element>, u32)> {
        self.path_from(node, Root::Definition, gap)
    }

    /// FTEF-31.33, FTEF-6.34: [`Self::path`] of a chain that may start at an entity's field:
    /// the field, the index and the words, as the field's words are counted.
    pub(super) fn field_path(
        &mut self,
        node: &Node,
        gap: Gap,
    ) -> Lowered<(DefId, Option<Element>, u32)> {
        self.path_from(node, Root::Field, gap)
    }

    /// [`Self::path`] of a chain starting at `root`; one that starts at a field where a
    /// definition is read is `gap`.
    fn path_from(
        &mut self,
        node: &Node,
        root: Root,
        gap: Gap,
    ) -> Lowered<(DefId, Option<Element>, u32)> {
        let mut steps = Vec::new();
        let mut at = self.unparenthesised(node)?;
        let def = loop {
            match at.kind {
                Kind::Expr(Expr::Name) => {
                    break at
                        .typed
                        .def
                        .filter(|_| at.typed.constant.is_none())
                        .ok_or(gap)?;
                }
                // FTEF-31.33: an entity's array of fields is the field's.
                Kind::Expr(Expr::Member) if !self.of_struct(at)? => {
                    if root == Root::Definition {
                        return Err(gap.into());
                    }
                    break self.field_of(at, gap)?.1;
                }
                Kind::Expr(Expr::Member) => {
                    steps.push(at);
                    at = self.unparenthesised(self.only_child(at)?)?;
                }
                Kind::Expr(Expr::Index) => {
                    steps.push(at);
                    let base = at.children.first().ok_or(gap)?;
                    at = self.unparenthesised(self.node(*base)?)?;
                }
                _ => return Err(gap.into()),
            }
        };
        let mut ty = self.function.index.def(def).ok_or(gap)?.ty.clone();
        // An entity's field holds its element's type.
        if at.kind == Kind::Expr(Expr::Member)
            && let Type::Field(held) = ty
        {
            ty = std::rc::Rc::unwrap_or_clone(held);
        }
        let mut length = self.function.index.array_len(def);
        let mut before: u32 = 0;
        let mut index: Option<(Name, IndexWord)> = None;
        let target = self.context_target(node);
        // Whether the step before was a struct's member array, which a constant index counts
        // from the definition's start (FTEF-6.49).
        let mut member_array = false;
        for step in steps.into_iter().rev() {
            let after_member_array = std::mem::take(&mut member_array);
            let (word, held, elements) = if step.kind == Kind::Expr(Expr::Member) {
                let name = step.typed.member.as_deref().ok_or(gap)?;
                if ty == Type::Simple(SimpleType::Vector) {
                    // FTEF-31.47: a vector element's component is a word at the index only
                    // where the target indexes words; elsewhere the vector is read whole.
                    if index.is_some() && !target.indexes_words() {
                        return Err(gap.into());
                    }
                    let word = vector_component(name).ok_or(gap)?;
                    (word, Type::Simple(SimpleType::Float), None)
                } else {
                    let shape = self.shape_of(&ty).ok_or(gap)?;
                    let member = shape.member(name).ok_or(gap)?;
                    member_array = member.elements.is_some();
                    (member.word, member.ty.clone(), member.elements)
                }
            } else {
                let [_, element] = step.children.as_slice() else {
                    return Err(gap.into());
                };
                let element = self.node(*element)?;
                // FTEF-5.2: an array type, a row of a later dimension, is indexed by its one
                // member's elements.
                if length.is_none()
                    && let Some(member) = self
                        .function
                        .index
                        .struct_shape(&ty)
                        .and_then(StructShape::array_member)
                {
                    length = member.elements;
                    ty = member.ty.clone();
                }
                // FTEF-31.47: a vector that is no array is indexed by its components.
                let component = length.is_none() && ty == Type::Simple(SimpleType::Vector);
                if component {
                    ty = Type::Simple(SimpleType::Float);
                    length = Some(VECTOR_WORDS);
                }
                let count = length.ok_or(gap)?;
                let words = self.element_words(Some(&ty)).ok_or(gap)?;
                if let Some(constant) = element.typed.constant {
                    let at = element_index(constant, count).ok_or(gap)?;
                    if after_member_array && root == Root::Definition && index.is_none() {
                        self.member_array_constant(node, constant, words, before, gap)?;
                    }
                    if index.is_some() && target.valid(Op::AddI) {
                        self.scaled_constant_index(constant, at, words, gap)?;
                    }
                    (at.saturating_mul(words), ty.clone(), None)
                } else {
                    let mut word = IndexWord::of(element.typed.etype).ok_or(gap)?;
                    let mut at = self.value(element)?;
                    if self.checks_bounds(node) {
                        at = self.integer(at, &mut word);
                        self.push(BodyStatement {
                            a: Some(at),
                            b: Some(Name::Count(count)),
                            ..BodyStatement::bare(Op::Boundcheck)
                        });
                    }
                    if words > 1 {
                        at = match word {
                            IndexWord::Float => {
                                let words = f32::from(u16::try_from(words).map_err(|_| gap)?);
                                self.made(Op::MulF, at, float_immediate(words))
                            }
                            IndexWord::Integer => {
                                self.made(Op::MulI, at, int_immediate(words).ok_or(gap)?)
                            }
                        };
                    }
                    // FTEF-5.2: a later dimension's index, scaled, is added to the rows'.
                    if let Some((rows, rows_word)) = index.as_mut() {
                        let sum = if *rows_word == IndexWord::Float && word == IndexWord::Float {
                            self.made(Op::AddF, *rows, at)
                        } else if target.valid(Op::AddI) {
                            let lhs = self.integer(*rows, rows_word);
                            let rhs = self.integer(at, &mut word);
                            self.made(Op::AddI, lhs, rhs)
                        } else {
                            return Err(gap.into());
                        };
                        *rows = sum;
                        (0, ty.clone(), None)
                    } else {
                        // The words before the index are added to it at once, the first operand.
                        if before != 0 {
                            at = if target.valid(Op::AddI) {
                                let at = self.integer(at, &mut word);
                                self.made(Op::AddI, int_immediate(before).ok_or(gap)?, at)
                            } else {
                                let before = f32::from(u16::try_from(before).map_err(|_| gap)?);
                                self.made(Op::AddF, float_immediate(before), at)
                            };
                        }
                        index = Some((at, word));
                        (0, ty.clone(), None)
                    }
                }
            };
            ty = held;
            length = elements;
            match &mut index {
                None => before = before.saturating_add(word),
                Some((at, index_word)) if word != 0 => {
                    *at = self.add_word(node, *at, index_word, word, gap)?;
                }
                Some(_) => {}
            }
        }
        Ok((def, index, before))
    }

    /// FTEF-31.7: the constants FTEQCC makes for the constant index `constant`, element `at`,
    /// of an element of `words` words after an index that is no constant, where it adds
    /// integers: the index scaled to the words when they are not 1, folded, then made an
    /// integer, folded; each made where the next statement is. An integer index of one word
    /// makes none.
    fn scaled_constant_index(
        &mut self,
        constant: Constant,
        at: u32,
        words: u32,
        gap: Gap,
    ) -> Lowered<()> {
        let scaled = at.checked_mul(words).ok_or(gap)?;
        let float = constant.const_type() == ConstType::Float;
        let made = self.next();
        if float && words != 1 {
            let scaled = f32::from(u16::try_from(scaled).map_err(|_| gap)?);
            self.body
                .effects
                .push((made, Effect::Make(float_immediate(scaled))));
        }
        if float || words != 1 {
            let scaled = int_immediate(scaled).ok_or(gap)?;
            self.body.effects.push((made, Effect::Make(scaled)));
        }
        Ok(())
    }

    /// FTEF-6.49, FTEF-31.7: the constants FTEQCC makes for a struct's member array at the
    /// constant index `constant`: the index scaled to the element's `words` (`OP_MUL_F` of a
    /// float, else `OP_MUL_I` of it made an integer), then the member's word `start` added
    /// (`OP_ADD_F` of floats on a target with no `OP_ADD_I`, else `OP_ADD_I` of both made
    /// integers), each folded; the word itself is known.
    fn member_array_constant(
        &mut self,
        node: &Node,
        constant: Constant,
        words: u32,
        start: u32,
        gap: Gap,
    ) -> Lowered<()> {
        let mut at: Val = (
            Name::Immediate(constant.immediate().ok_or(gap)?),
            Some(constant),
        );
        let float = |at: &Val| at.1.is_some_and(|c| c.const_type() == ConstType::Float);
        if words > 1 {
            at = if float(&at) {
                let size = f32::from(u16::try_from(words).map_err(|_| gap)?);
                let size = (float_immediate(size), Some(Constant::float(size)));
                self.emit(node, None, Op::MulF, at, Some(size), gap)?
            } else {
                let size = int_value(words).ok_or(gap)?;
                self.emit(node, None, Op::MulI, at, Some(size), gap)?
            };
        }
        let int_target = self.context_target(node).valid(Op::AddI);
        if !int_target && float(&at) {
            let offset = f32::from(u16::try_from(start).map_err(|_| gap)?);
            let offset = (float_immediate(offset), Some(Constant::float(offset)));
            self.emit(node, None, Op::AddF, offset, Some(at), gap)?;
            return Ok(());
        }
        let offset = if int_target {
            int_value(start).ok_or(gap)?
        } else {
            let offset = f32::from(u16::try_from(start).map_err(|_| gap)?);
            let offset = (float_immediate(offset), Some(Constant::float(offset)));
            self.convert(node, offset, Etype::Float, Etype::Integer, gap)?
        };
        let from = if float(&at) {
            Etype::Float
        } else {
            Etype::Integer
        };
        let at = self.convert(node, at, from, Etype::Integer, gap)?;
        self.emit(node, None, Op::AddI, offset, Some(at), gap)?;
        Ok(())
    }

    /// The index `at` with `word` words added, `OP_ADD_I` of an integer when the target has it,
    /// else `OP_ADD_F` of a float (FTEF-6.19).
    fn add_word(
        &mut self,
        node: &Node,
        at: Name,
        index: &mut IndexWord,
        word: u32,
        gap: Gap,
    ) -> Lowered<Name> {
        if self.context_target(node).valid(Op::AddI) {
            let at = self.integer(at, index);
            let word = int_immediate(word).ok_or(gap)?;
            return Ok(self.add_integer(node, at, word));
        }
        // Only a target with no array opcodes has no `OP_ADD_I`, and its index is the float its
        // accessor takes.
        let word = f32::from(u16::try_from(word).map_err(|_| gap)?);
        Ok(self.made(Op::AddF, at, float_immediate(word)))
    }

    /// FTEF-31.24: whether an index read at `node` is checked by `OP_BOUNDCHECK`: where the
    /// target has it and `boundchecks` is on.
    pub(super) fn checks_bounds(&self, node: &Node) -> bool {
        self.context_target(node).valid(Op::Boundcheck)
            && self
                .tree
                .context()
                .flags_at(node.span.start)
                .has(FteFlag::Boundchecks)
    }

    /// `OP_ADD_I` of `at` and `addend` at `node`; FTEF-27.24: when `at` is the temporary the
    /// statement before made by `OP_MUL_I` of a value and the word's size, 4, and the word's
    /// size is defined, that statement is dropped and the sum is `OP_ADD_PIW` of the addend and
    /// the value.
    pub(super) fn add_integer(&mut self, node: &Node, at: Name, addend: Name) -> Name {
        let flags = self.tree.context().flags_at(node.span.start);
        let scaled = match self.body.statements.last() {
            Some(&BodyStatement {
                op: Op::MulI,
                a: Some(index @ (Name::Made(_) | Name::Def(..))),
                b,
                c: Some(c),
            }) if b == int_immediate(WORD_BYTES)
                && c == at
                && !flags.has(FteFlag::Undefwordsize) =>
            {
                Some(index)
            }
            _ => None,
        };
        let Some(index) = scaled else {
            return self.made(Op::AddI, at, addend);
        };
        self.body.statements.pop();
        self.made(Op::AddPiw, addend, index)
    }

    /// The index `at`, a float or an integer as `word` says, made an integer by
    /// `OP_CONV_FTOI` when it is a float (FTEF-31.19).
    pub(super) fn integer(&mut self, at: Name, word: &mut IndexWord) -> Name {
        if *word == IndexWord::Integer {
            return at;
        }
        *word = IndexWord::Integer;
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(at),
            c: Some(made),
            ..BodyStatement::bare(Op::ConvFtoi)
        });
        made
    }

    /// FTEF-31.19: `a[i]` or `a[i].m` at an index that is no constant, on a target with
    /// `OP_LOADA_*`: [`Self::indexed`], the index made an integer, then the `OP_LOADA_*` of the
    /// element's type of the array at it into a temporary.
    pub(super) fn loaded(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        if let Some(entity) = self.member_element(node)? {
            let (entity, field) = self.element_field(node, entity, gap)?;
            let load = field_load_op(node.typed.etype).ok_or(gap)?;
            let load = match emulation(load) {
                Emulation::Replaced(other) if !self.context_target(node).valid(load) => other,
                _ => load,
            };
            return Ok(self.made(load, entity, field));
        }
        let load = match node.typed.etype.ok_or(gap)? {
            Etype::Struct | Etype::Union => return self.loaded_block(node, gap),
            etype => array_load_op(etype).ok_or(gap)?,
        };
        let (def, at, mut word) = match self.path(node, gap)? {
            (def, Some((at, word)), _) => (def, at, word),
            // FTEF-31.32: a chain of constant elements and members is the definition's words.
            (def, None, word) => return Ok(Name::Def(def, word)),
        };
        let at = self.integer(at, &mut word);
        Ok(self.made(load, Name::Def(def, 0), at))
    }

    /// FTEF-31.19: a struct or a union at an index that is no constant read word by word into
    /// a block, `OP_LOADA_V` for each three words, `OP_LOADA_I64` for each two where the target
    /// has it and `OP_LOADA_I` for each word left, each of the array's word at the index.
    fn loaded_block(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let words = self
            .stored_words(node, node.typed.etype.ok_or(gap)?)?
            .ok_or(gap)?;
        let (def, Some((at, mut word)), _) = self.path(node, gap)? else {
            return Err(gap.into());
        };
        let at = self.integer(at, &mut word);
        let pairs = self.context_target(node).valid(Op::LoadaI64);
        // FTEF-31.43: a value one load reads is read into a block by that load, which an
        // assignment then makes in its target ([`Self::made_last`]).
        let one = match words {
            VECTOR_WORDS => Some(Op::LoadaV),
            2 if pairs => Some(Op::LoadaI64),
            1 => Some(Op::LoadaI),
            _ => None,
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        if let Some(op) = one {
            self.push(BodyStatement {
                op,
                a: Some(Name::Def(def, 0)),
                b: Some(at),
                c: Some(Name::MadeWord(block, 0)),
            });
            return Ok(Name::Made(block));
        }
        let mut piece: u32 = 0;
        while piece < words {
            let left = words.saturating_sub(piece);
            let (op, size) = if left >= VECTOR_WORDS {
                (Op::LoadaV, VECTOR_WORDS)
            } else if left >= 2 && pairs {
                (Op::LoadaI64, 2)
            } else {
                (Op::LoadaI, 1)
            };
            self.push(BodyStatement {
                op,
                a: Some(Name::Def(def, piece)),
                b: Some(at),
                c: Some(Name::MadeWord(block, piece)),
            });
            piece = piece.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// FTEF-31.46: `a[i]` at an index that is no constant on DarkPlaces' target, with
    /// `OP_GLOAD_*` and no `OP_LOADA_*`: the index made an integer, added by `OP_ADD_I` to the
    /// number of the array's first global, then the `OP_GLOAD_*` of the element's type of
    /// that global. A value of more words than a vector's, or a member of an element, is not
    /// covered yet.
    fn global_loaded(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let etype = node.typed.etype.ok_or(gap)?;
        let load = match etype {
            Etype::Variant
            | Etype::Struct
            | Etype::Union
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double => None,
            etype => Some(global_load_op(etype).ok_or(gap)?),
        };
        if node.kind != Kind::Expr(Expr::Index) {
            return Err(gap.into());
        }
        let (def, at, mut word) = self.indexed(node, gap)?;
        let at = self.integer(at, &mut word);
        let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
        if let Some(load) = load {
            return Ok(self.made_from(load, number));
        }
        // FTEF-31.46: a value of other words is read into a block, `OP_GLOAD_V` for each three
        // and `OP_GLOAD_I` for each word left, the number moved on after each, the last
        // included.
        let words = match etype {
            Etype::Struct | Etype::Union => {
                let ty = self.element_type(node).ok_or(gap)?;
                self.shape_of(ty).ok_or(gap)?.words
            }
            other => other.words(),
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut global = number;
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                (Op::GloadV, VECTOR_WORDS)
            } else {
                (Op::GloadI, 1)
            };
            self.push(BodyStatement {
                a: Some(global),
                c: Some(Name::MadeWord(block, at)),
                ..BodyStatement::bare(op)
            });
            global = self.made(Op::AddI, global, int_immediate(size).ok_or(gap)?);
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// FTEF-31.44, FTEF-31.45: `a[i] = v` on DarkPlaces' target (`QCC_StoreToArray`'s
    /// `OP_GSTOREP_F` branch): [`Self::indexed`], the value, converted `to` the element's type
    /// first, then the number of the array's first global with the index added by `OP_ADD_I`,
    /// then `QCC_StoreToGPointer`: a word type by its `OP_GSTOREP_*` through that global, a
    /// struct, a union or a 64-bit value by `OP_GSTOREP_V` for each three words and
    /// `OP_GSTOREP_F` for each word left, each piece's global the number plus its word by
    /// `OP_ADD_I`.
    pub(super) fn global_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let etype = target.typed.etype.ok_or(gap)?;
        let narrow = matches!(
            target.typed.ty.as_ref().and_then(Type::fteqcc_scalar),
            Some(CScalar::Int8 | CScalar::Uint8 | CScalar::Int16 | CScalar::Uint16)
        );
        let op = match etype {
            _ if narrow => return Err(gap.into()),
            Etype::Struct | Etype::Union | Etype::Double | Etype::Int64 | Etype::Uint64 => None,
            etype => Some(global_store_op(etype).ok_or(gap)?),
        };
        let (def, at, mut word) = self.indexed(target, gap)?;
        let mark = self.copies.len();
        let read = self.value(value)?;
        let stored = match to {
            Some(to) => self.converted(node, value, read, to, gap)?.0,
            None => read,
        };
        let at = self.renamed(at, mark);
        let at = self.integer(at, &mut word);
        let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
        if let Some(op) = op {
            self.push(BodyStatement {
                a: Some(stored),
                b: Some(number),
                ..BodyStatement::bare(op)
            });
            return Ok(stored);
        }
        let words = match etype {
            Etype::Struct | Etype::Union => {
                let ty = self.element_type(target).ok_or(gap)?;
                self.shape_of(ty).ok_or(gap)?.words
            }
            other => other.words(),
        };
        let mut piece: u32 = 0;
        while piece < words {
            let (op, size) = if words.saturating_sub(piece) >= VECTOR_WORDS {
                (Op::GstorepV, VECTOR_WORDS)
            } else {
                (Op::GstorepF, 1)
            };
            let at = if piece == 0 {
                number
            } else {
                self.made(Op::AddI, number, int_immediate(piece).ok_or(gap)?)
            };
            self.push(BodyStatement {
                a: stored.word(piece),
                b: Some(at),
                ..BodyStatement::bare(op)
            });
            piece = piece.saturating_add(size);
        }
        Ok(stored)
    }

    /// FTEF-31.15: whether the array `def` has the length prefix `OP_FETCH_GBL_*` reads, as
    /// the semantic model decided where it is declared.
    pub(super) fn prefixed(&self, def: DefId) -> bool {
        self.function.index.has_length_prefix(def)
    }

    /// FTEF-31.20: `a[i] = v` or `a[i].m = v` at an index that is no constant, on a target
    /// with `OP_GLOBALADDRESS`: [`Self::indexed`], the value, then
    /// `OP_GLOBALADDRESS` of the array, the index made an integer, and the value stored through
    /// the address at the index as [`Self::store_through`] does, a struct word by word; on one
    /// whose stores take none, `OP_GLOBALADDRESS` of the array at the index, stored through at
    /// no index. An index that is a call's value is copied before a call the value makes
    /// (FTE-18.13). A value of another basic type is converted to `to` as soon as it is read.
    pub(super) fn indexed_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        if !opcodes.valid(Op::Globaladdress) {
            return Err(gap.into());
        }
        let etype = target.typed.etype.ok_or(gap)?;
        // FTEF-6.54: a struct of 8- and 16-bit members, a word to each element, through the
        // array's address moved to the element's bytes.
        if let Some(shape) = self.narrow_shape(target.typed.ty.as_ref()) {
            let shape = (shape.words, shape.bits, shape.align);
            let (def, at, mut word) = self.indexed(target, gap)?;
            let mark = self.copies.len();
            let value = self.stored_value(node, value, to, gap)?;
            let at = self.renamed(at, mark);
            // On a target whose stores take no offset, the array's address at the index.
            let at = if self.context_target(target).stores_at_offset() {
                let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
                let at = self.integer(at, &mut word);
                (address, Some((at, None)), IndexUnits::Words)
            } else {
                let at = self.integer(at, &mut word);
                let address = self.made(Op::Globaladdress, Name::Def(def, 0), at);
                (address, None, IndexUnits::Words)
            };
            self.narrow_struct_store(target, at, value, shape)?;
            return Ok(value);
        }
        let words = self.stored_words(target, etype)?;
        let (def, at, word) = self.indexed(target, gap)?;
        let mark = self.copies.len();
        let value = self.stored_value(node, value, to, gap)?;
        let at = self.renamed(at, mark);
        self.address_store(target, (def, at, word), value, (etype, words))?;
        Ok(value)
    }

    /// The value `value` an assignment `node` stores, read, and converted to `to` when it is of
    /// another basic type.
    fn stored_value(
        &mut self,
        node: &Node,
        value: &Node,
        to: Option<Etype>,
        gap: Gap,
    ) -> Lowered<Name> {
        let read = self.value(value)?;
        match to {
            Some(to) => Ok(self.converted(node, value, read, to, gap)?.0),
            None => Ok(read),
        }
    }

    /// FTEF-31.20: `value` stored to the element of the array `def` at the index `at`, held
    /// as `word` says: `OP_GLOBALADDRESS` of the array, then the index made an integer, stored
    /// through the address at it as [`Self::store_through`] stores; on a target whose stores
    /// take no offset, the index made an integer, then `OP_GLOBALADDRESS` of the array at it,
    /// stored through at no index.
    pub(super) fn address_store(
        &mut self,
        target: &Node,
        (def, at, mut word): (DefId, Name, IndexWord),
        value: Name,
        (etype, words): (Etype, Option<u32>),
    ) -> Lowered<()> {
        if !self.context_target(target).stores_at_offset() {
            let at = self.integer(at, &mut word);
            let address = self.made(Op::Globaladdress, Name::Def(def, 0), at);
            return self.store_through(target, (address, None), value, (etype, words));
        }
        let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
        let at = self.integer(at, &mut word);
        self.store_through(target, (address, Some(at)), value, (etype, words))
    }

    /// The definition a chain of elements and members `node` starts from, a name's.
    pub(super) fn root_def(&self, node: &Node) -> Option<DefId> {
        let mut at = node;
        loop {
            match at.kind {
                Kind::Expr(Expr::Name) => return at.typed.def,
                Kind::Expr(Expr::Index | Expr::Member | Expr::Paren) => {
                    at = self.node(*at.children.first()?).ok()?;
                }
                _ => return None,
            }
        }
    }
}
