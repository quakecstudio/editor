// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_RefToDef, QCC_PR_DiscardRef, QCC_PR_GenerateVector

//! What an expression's value is, and what is done with one nobody reads.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{BinaryOp, ConstType, Constant, Expr, Kind, Node, UnaryOp};
use qc_sema::{Emulation, Etype, SimpleType, Type, emulation};

use super::constants::float_immediate;
use super::field::vector_component;
use super::gap::{Gap, Lowered};
use super::opcodes::field_load_op;
use super::sizes::{VECTOR_COMPONENTS, VECTOR_WORDS};
use super::{Fteqcc, ValueUse};
use crate::Internal;
use crate::ir::{
    BodyStatement, Effect, Immediate, ImmediateKind, Name, StatementIndex, StringIndex,
};

impl Fteqcc<'_, '_> {
    /// What a value names once the statements that make it are emitted: an operand, a binary
    /// operator's temporary or a field's load.
    pub(super) fn value(&mut self, node: &Node) -> Lowered<Name> {
        match node.kind {
            // FTEF-5.2: an array's `.length` is the constant its first dimension is.
            Kind::Expr(Expr::Member)
                if node.typed.member.as_deref() == Some("length")
                    && let Some(length) = node.typed.constant =>
            {
                Ok(Name::Immediate(
                    length.immediate().ok_or(Gap::Expr(Expr::Member))?,
                ))
            }
            // FTEF-2.12: an 8- or 16-bit definition is read by its bits at bit 0 of its word.
            Kind::Expr(Expr::Name)
                if node.typed.constant.is_none()
                    && let Some(bitfield) = self.narrow(node) =>
            {
                let word = self.place(node)?;
                self.extend(node, word, bitfield, Gap::Expr(Expr::Name))
            }
            // `a, b`: `a` discarded, then `b`'s value.
            Kind::Expr(Expr::Binary(Some(BinaryOp::Comma))) => {
                let [first, second] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                self.discarded(self.node(*first)?)?;
                // FTEF-18.5, FTE-18.13: the value discarded is freed, which no call copies.
                self.live = None;
                self.value(self.node(*second)?)
            }
            Kind::Expr(Expr::Binary(Some(_))) => self.binary(node),
            Kind::Expr(Expr::Member | Expr::Index) if let Some(accessor) = &node.typed.accessor => {
                self.accessor_get(node, accessor)
            }
            Kind::Expr(Expr::Member | Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                if self.through_pointer(node)? =>
            {
                self.pointer_load(node)
            }
            Kind::Expr(Expr::Member) if Self::selected(node) => {
                self.field_load(node, Gap::Expr(Expr::Member))
            }
            Kind::Expr(Expr::Member) => {
                let base = self.only_child(node)?;
                let word = node.typed.member.as_deref().and_then(vector_component);
                match (
                    base.typed
                        .constant
                        .filter(|c| c.const_type() == ConstType::Vector),
                    word,
                ) {
                    // FTEF-26.13: a constant vector's component is a constant word of it, once
                    // the vector's own statements are emitted.
                    (Some(vector), Some(at)) => {
                        self.value(base)?;
                        self.constant_word(vector, at, Gap::Expr(Expr::Member))
                    }
                    _ => self.member(node),
                }
            }
            Kind::Expr(Expr::Name) if self.member_field(node).is_some() => {
                self.field_load(node, Gap::Expr(Expr::Name))
            }
            Kind::Expr(Expr::Index) if self.qccx_field(node) => {
                let gap = Gap::Expr(Expr::Index);
                let (entity, field) = self.qccx_operands(node, gap)?;
                let load = field_load_op(node.typed.etype).ok_or(gap)?;
                let load = match emulation(load) {
                    Emulation::Replaced(other) if !self.context_target(node).valid(load) => other,
                    _ => load,
                };
                Ok(self.made(load, entity, field))
            }
            Kind::Expr(Expr::Index) if self.character(node)?.is_some() => self.character_load(node),
            Kind::Expr(Expr::Index) => self.element(node),
            Kind::Expr(Expr::Call) => self.call(node, Gap::Expr(Expr::Call)),
            Kind::Expr(Expr::Not) => self.not(node),
            Kind::Expr(Expr::Vector) => self.vector(node),
            Kind::Expr(Expr::Autocvar) => self.autocvar(node),
            Kind::Expr(Expr::Spawn) => self.spawn(node),
            Kind::Expr(Expr::VaArg) => self.va_arg(node),
            Kind::Expr(Expr::Cast) => self.cast(node),
            Kind::Expr(Expr::Ternary) => self.ternary(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::Neg))) => self.negate(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::BitNot))) => self.bit_not(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::AddressOf))) => self.address_of(node),
            Kind::Expr(
                expr @ (Expr::Postfix(_)
                | Expr::Unary(Some(UnaryOp::PreIncrement | UnaryOp::PreDecrement))),
            ) => {
                let target = self.unparenthesised(self.only_child(node)?)?;
                self.update(node, target, None, ValueUse::Read, Gap::Expr(expr))
            }
            Kind::Expr(expr @ Expr::Assign(compound)) if compound != BinaryOp::Assign => {
                let [target, value] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                let value = self.node(*value)?;
                let target = self.unparenthesised(self.node(*target)?)?;
                self.update(node, target, Some(value), ValueUse::Read, Gap::Expr(expr))
            }
            // FTEF-16.7: `+e` is the operand unchanged.
            Kind::Expr(Expr::Unary(Some(UnaryOp::Plus))) => self.value(self.only_child(node)?),
            // FTEF-30.11, GMQ-28.1: `_length(e)` and GMQCC's `_length e` are the constant the
            // check made of them.
            Kind::Expr(Expr::Length) if let Some(length) = node.typed.constant => {
                Ok(self.make(length, Gap::Expr(Expr::Length))?.0)
            }
            // FTEF-30.11: `sizeof(TYPE)` is an unsigned constant, its immediate.
            Kind::Expr(Expr::Sizeof) if node.typed.constant.is_some() && self.of_type(node)? => {
                self.literal(node)
            }
            Kind::Expr(Expr::Sizeof) if node.typed.constant.is_some() => self.sizeof_value(node),
            Kind::Expr(Expr::Assign(BinaryOp::Assign)) => self.assign(node, ValueUse::Read),
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.value(inner)
            }
            _ => self.operand(node),
        }
    }

    /// An expression whose value is discarded: an assignment's store.
    pub(super) fn discarded(&mut self, node: &Node) -> Lowered<()> {
        match node.kind {
            Kind::Expr(Expr::Assign(BinaryOp::Assign)) => {
                self.assign(node, ValueUse::Discarded).map(drop)
            }
            Kind::Expr(expr @ Expr::Assign(_)) => {
                let [target, value] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                let value = self.node(*value)?;
                let target = self.unparenthesised(self.node(*target)?)?;
                self.update(
                    node,
                    target,
                    Some(value),
                    ValueUse::Discarded,
                    Gap::Discarded(expr),
                )
                .map(drop)
            }
            Kind::Expr(
                expr @ (Expr::Postfix(_)
                | Expr::Unary(Some(UnaryOp::PreIncrement | UnaryOp::PreDecrement))),
            ) => {
                let target = self.unparenthesised(self.only_child(node)?)?;
                self.update(
                    node,
                    target,
                    None,
                    ValueUse::Discarded,
                    Gap::Discarded(expr),
                )
                .map(drop)
            }
            Kind::Expr(Expr::Paren) => self.discarded(self.only_child(node)?),
            Kind::Expr(Expr::Unary(Some(UnaryOp::Plus)) | Expr::Autocvar) => {
                self.value(node).map(drop)
            }
            Kind::Expr(Expr::Call) => self.call(node, Gap::Discarded(Expr::Call)).map(drop),
            Kind::Expr(Expr::Spawn) => self.spawn(node).map(drop),
            Kind::Expr(Expr::VaArg) => self.va_arg(node).map(drop),
            Kind::Expr(Expr::Ternary) if node.typed.etype == Some(Etype::Void) => {
                self.void_ternary(node)
            }
            Kind::Expr(expr @ (Expr::Member | Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))) => {
                self.discarded_reference(node, Gap::Discarded(expr))
            }
            // Any other expression whose value is unused is still read: an operator into a
            // temporary, a name to nothing.
            Kind::Expr(_) => self.value(node).map(drop),
            Kind::Stmt(_) | Kind::Local(_) | Kind::Clause(_) | Kind::Cycle(_) => {
                Err(Internal::Unlowered.into())
            }
        }
    }

    /// FTE-13.17, FTE-13.18: a reference whose value is discarded is not read
    /// (`QCC_PR_DiscardRef`), only what names it: an entity's field its entity, an array's
    /// element read by an accessor its index, scaled to the element's words; a component of a
    /// value the value; any other element its base and then its index, and a struct's member
    /// its base, each a reference not read in turn and a definition nothing.
    fn discarded_reference(&mut self, node: &Node, gap: Gap) -> Lowered<()> {
        if self.is_field(node)? {
            self.field_place(node, gap)?;
            return Ok(());
        }
        if let Some((_, index, of)) = self.accessed_element(node)? {
            self.accessor_index(node, index, of, gap)?;
            return Ok(());
        }
        let vector = Some(Type::Simple(SimpleType::Vector));
        match node.kind {
            Kind::Expr(Expr::Member) if self.only_child(node)?.typed.ty == vector => {
                self.value(self.only_child(node)?).map(drop)
            }
            Kind::Expr(Expr::Member) if !Self::selected(node) && !self.constant_chain(node)? => {
                self.path(node, gap).map(drop)
            }
            Kind::Expr(Expr::Index | Expr::Member) if self.constant_chain(node)? => {
                match node.kind {
                    Kind::Expr(Expr::Member) => self.struct_member(node, gap).map(drop),
                    _ => self.element(node).map(drop),
                }
            }
            Kind::Expr(Expr::Index) => self.path(node, gap).map(drop),
            _ => Err(gap.into()),
        }
    }

    /// What an operand that needs no statement names: a definition, or a literal's immediate
    /// or string.
    fn operand(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        match expr {
            // FTEF-14.81: `__FUNC__` names no definition but the function's name, a string.
            Expr::Name if node.typed.string.is_some() => self.literal(node),
            // FTEF-19.80: `nil` names no definition but the constant 0.
            Expr::Name if node.typed.def.is_none() && node.typed.constant.is_some() => {
                self.literal(node)
            }
            // FTEF-31.4: an array named alone is its address, `OP_GLOBALADDRESS` of it.
            Expr::Name if let Some(def) = self.array_head(node) => {
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(Name::Def(def, 0)),
                    c: Some(made),
                    ..BodyStatement::bare(Op::Globaladdress)
                });
                Ok(made)
            }
            Expr::Name => self
                .place(node)
                .map_err(|stop| stop.within(Gap::Expr(expr))),
            Expr::Literal => self.literal(node),
            Expr::Paren => {
                let inner = self.only_child(node)?;
                self.operand(inner)
            }
            _ => Err(Gap::Expr(expr).into()),
        }
    }

    /// A definition a store names: a name of a definition that is no array.
    pub(super) fn place(&self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Name) => {
                let def = node.typed.def.ok_or(Gap::Store)?;
                let index = self.function.index;
                // FTEF-19.69: an unknown name's stand-in, an error, names nothing to read.
                // FTEF-21.30: under `brokenarray` an array named alone is its first element.
                let head = index.array_len(def).is_some() && !self.broken_array(node);
                if head || index.stands_in_for_unknown(def) {
                    return Err(Gap::Store.into());
                }
                Ok(Name::Def(def, 0))
            }
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.place(inner)
            }
            _ => Err(Gap::Store.into()),
        }
    }

    /// A literal's immediate, or its string's bytes, which the writer places.
    pub(super) fn literal(&mut self, node: &Node) -> Lowered<Name> {
        if let Some(bytes) = &node.typed.string {
            let index = u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
            self.body.strings.push(bytes.clone());
            return Ok(Name::String(StringIndex::new(index)));
        }
        let immediate = node.typed.constant.and_then(Constant::immediate);
        Ok(Name::Immediate(immediate.ok_or(Gap::Expr(Expr::Literal))?))
    }

    /// FTEF-26.13: word `at` of the constant vector `vector`, its immediate's, the vector made
    /// where it is read.
    pub(super) fn constant_word(&mut self, vector: Constant, at: u32, gap: Gap) -> Lowered<Name> {
        let vector = vector.immediate().ok_or(gap)?;
        let made = self.next();
        self.body
            .effects
            .push((made, Effect::Make(Name::Immediate(vector))));
        Ok(Name::ImmediateWord(vector, at))
    }

    /// FTEF-30.11: `sizeof e`, an unsigned constant, its immediate: the operand is read and its
    /// statements dropped (`numstatements = oldstcount;`), what each made still made at the
    /// statement that follows, and a call's value it read or copied as it was before. An
    /// operand that branches is not covered.
    fn sizeof_value(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Sizeof);
        let before = self.body.statements.len();
        let (returned, live, unfreed) = (self.returned, self.live, self.unfreed);
        let copies = self.copies.len();
        for &child in &node.children {
            let child = self.node(child)?;
            if matches!(child.kind, Kind::Expr(_)) {
                self.value(child)?;
            }
        }
        if self.body.statements.len() > before {
            let statements = self.body.statements.split_off(before);
            let jumps = |name: Option<Name>| matches!(name, Some(Name::Jump(_)));
            if statements
                .iter()
                .any(|statement| jumps(statement.a) || jumps(statement.b) || jumps(statement.c))
            {
                return Err(gap.into());
            }
            let first = u32::try_from(before).map_err(|_| Internal::TooLarge)?;
            let at = self.next();
            let made = (first..)
                .zip(&statements)
                .flat_map(|(index, statement)| statement.effects(StatementIndex::new(index)))
                .map(|effect| (at, effect));
            self.body.effects.extend(made);
            (self.returned, self.live, self.unfreed) = (returned, live, unfreed);
            self.copies.truncate(copies);
        }
        self.literal(node)
    }

    /// FTEF-30.7: `[x, y, z]`, `QCC_PR_GenerateVector`: each component read in order, a
    /// float 0 made for each left out; three constants a vector constant, made; two null
    /// components the third times its axis, `OP_MUL_VF`; else each component stored to its word
    /// of a vector temporary taken before the first store, which folds into the statement that
    /// made its value when that is the last one (FTE-18.12); FTEF-27.25: an integer component
    /// by `OP_STORE_IF`, which folds into nothing, and made a float before `OP_MUL_VF`. A
    /// component of another type, which is cast first, and an integer's store on a target that
    /// emulates `OP_STORE_IF`, are not covered yet.
    pub(super) fn vector(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Vector);
        let float = Type::Simple(SimpleType::Float);
        let elements = node
            .children
            .iter()
            .map(|&id| self.node(id))
            .collect::<Result<Vec<_>, _>>()?;
        let integer = |element: &&Node| element.typed.etype == Some(Etype::Integer);
        if node.typed.constant.is_none()
            && elements
                .iter()
                .any(|element| element.typed.ty.as_ref() != Some(&float) && !integer(element))
        {
            return Err(gap.into());
        }
        // FTE-18.13: a call's value a component read is copied out of `RETURN` by a later call.
        let mut read = Vec::with_capacity(elements.len());
        for element in &elements {
            let name = self.value(element)?;
            read.push((name, self.copies.len()));
        }
        let mut names: Vec<Name> = read
            .into_iter()
            .map(|(name, mark)| self.renamed(name, mark))
            .collect();
        let zero = float_immediate(0.0);
        for _ in names.len()..VECTOR_COMPONENTS {
            let at = self.next();
            self.body.effects.push((at, Effect::Make(zero)));
            names.push(zero);
        }
        if let Some(constant) = node.typed.constant {
            let immediate = Name::Immediate(constant.immediate().ok_or(gap)?);
            let at = self.next();
            self.body.effects.push((at, Effect::Make(immediate)));
            return Ok(immediate);
        }
        let null = |at: usize| {
            elements
                .get(at)
                .is_none_or(|element| element.typed.constant.is_some_and(Constant::null))
        };
        for at in 0..VECTOR_COMPONENTS {
            let others = (0..VECTOR_COMPONENTS)
                .filter(|&other| other != at)
                .all(null);
            if let (Some(&value), true) = (names.get(at), others) {
                let value = match elements.get(at) {
                    Some(element) if integer(element) => {
                        let value = (value, element.typed.constant);
                        self.convert(node, value, Etype::Integer, Etype::Float, gap)?
                            .0
                    }
                    _ => value,
                };
                let mut axis = [0; VECTOR_COMPONENTS];
                if let Some(word) = axis.get_mut(at) {
                    *word = 1.0_f32.to_bits();
                }
                let axis = Name::Immediate(Immediate {
                    kind: ImmediateKind::Vector,
                    words: axis,
                });
                let made = self.next();
                self.body.effects.push((made, Effect::Make(axis)));
                return Ok(self.made(Op::MulVf, axis, value));
            }
        }
        // The vector's temporary is the statement that made its first component, when that is
        // the last one; else the next.
        let [first_name, rest @ ..] = names.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let folds = !elements.first().is_some_and(integer) && self.made_last(*first_name).is_some();
        let first = if folds {
            self.next().saturating_sub(1)
        } else {
            self.next()
        };
        let at = self.body.effects.partition_point(|&(at, _)| at <= first);
        self.body
            .effects
            .insert(at, (first, Effect::Block(VECTOR_WORDS)));
        if let Some(statement) = self.made_last(*first_name).filter(|_| folds) {
            statement.c = Some(Name::MadeWord(first, 0));
        }
        let stores = if folds { rest } else { names.as_slice() };
        let skipped = names.len().saturating_sub(stores.len());
        for (at, &value) in names.iter().enumerate().skip(skipped) {
            let word = u32::try_from(at).map_err(|_| gap)?;
            let store = match elements.get(at) {
                Some(element) if integer(element) => {
                    if !self.context_target(node).valid(Op::StoreIf) {
                        return Err(gap.into());
                    }
                    Op::StoreIf
                }
                _ => Op::StoreF,
            };
            self.push(BodyStatement {
                a: Some(value),
                b: Some(Name::MadeWord(first, word)),
                ..BodyStatement::bare(store)
            });
        }
        Ok(Name::Made(first))
    }

    /// FTEF-32.12: `autocvar(NAME, default)`: the function named, then its default read; the
    /// value is the `autocvar_NAME` global, given the default when nothing initialised it.
    fn autocvar(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Autocvar);
        let [callee, default] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (callee, default) = (self.node(*callee)?, self.node(*default)?);
        let Some(global) = node.typed.def else {
            return Err(gap.into());
        };
        self.intrinsic(callee);
        self.value(default)?;
        let global = Name::Def(global, 0);
        let at = self.next();
        self.body.effects.push((at, Effect::Autocvar(global)));
        Ok(global)
    }

    /// FTEF-21.30: whether `brokenarray` is on at `node`, which makes an array named alone its
    /// first element.
    pub(super) fn broken_array(&self, node: &Node) -> bool {
        self.tree
            .context()
            .flags_at(node.span.start)
            .has(FteFlag::Brokenarrays)
    }
}
