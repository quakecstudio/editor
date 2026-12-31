// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_RefToDef, QCC_StoreSRefToRef

//! Members and an entity's fields: reading them and storing to them.

use qc_preproc::FteFlag;
use qc_progs::{Op, OpcodeTarget};
use qc_sema::tree::{Constant, Expr, Kind, Node};
use qc_sema::{DefId, DefKind, Emulation, Etype, SimpleType, Type, emulation};

use super::Fteqcc;
use super::array_functions::{ArrayOf, IndexRead};
use super::constants::element_index;
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::opcodes::{field_load_op, field_storef};
use super::sizes::{PAIR_WORDS, VECTOR_COMPONENTS, VECTOR_WORDS};
use crate::ir::{BodyStatement, Effect, Name};

/// The entity a field is read from or stored to: what a node names, or, in a class's member
/// function, `this`, the global `self` (FTEF-17.14).
#[derive(Clone, Copy, Debug)]
pub(super) enum Entity<'t> {
    /// The value of the node.
    Node(&'t Node),
    /// The global `self`.
    This(DefId),
}

/// FTEF-24.2: the word of a vector's component by its name, `x`, `y` and `z` or `r`, `g` and `b`.
pub(super) fn vector_component(name: &str) -> Option<u32> {
    match name {
        "x" | "r" => Some(0),
        "y" | "g" => Some(1),
        "z" | "b" => Some(2),
        _ => None,
    }
}

impl<'t> Fteqcc<'t, '_> {
    /// FTEF-24.18: whether `node` is an entity's `[f]` or `^[f]` under `qccx`, its field at
    /// the value `f`.
    pub(super) fn qccx_field(&self, node: &Node) -> bool {
        node.kind == Kind::Expr(Expr::Index)
            && self
                .tree
                .context()
                .flags_at(node.span.start)
                .has(FteFlag::Qccx)
            && node
                .children
                .first()
                .and_then(|&base| self.node(base).ok())
                .is_some_and(|base| {
                    base.typed.etype == Some(Etype::Entity) && self.array_head(base).is_none()
                })
    }

    /// FTEF-24.18: the entity and the field of a [`Self::qccx_field`] `node`: the field read
    /// first, its elements before the last discarded and each freed (FTE-18.13), then the
    /// entity.
    pub(super) fn qccx_operands(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        let [base, elements @ .., last] = node.children.as_slice() else {
            return Err(gap.into());
        };
        for &element in elements {
            self.discarded(self.node(element)?)?;
            self.live = None;
        }
        let field = self.value(self.node(*last)?)?;
        let entity = self.value(self.node(*base)?)?;
        Ok((entity, field))
    }

    /// FTEF-24.2: `e.f`, the field `f` of the entity `e` loaded by its type into a temporary,
    /// a class's member among them (FTEF-9.3); FTEF-24.8: an array definition's only member,
    /// `length`, its constant size, read from nothing.
    pub(super) fn member(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Member);
        let base = self.only_child(node)?;
        let array = base
            .typed
            .def
            .is_some_and(|def| self.function.index.array_len(def).is_some());
        if array {
            return self.literal(node);
        }
        // FTE-13.18: an entity's vector field's component is its own field, loaded.
        if self.component_field(node)?.is_some() {
            return self.field_load(node, gap);
        }
        if self.of_struct(node)? {
            return self.struct_member(node, gap);
        }
        // FTEF-9.2: a class's `nonvirtual` member function is the global `Class::member`,
        // the entity it is selected of not read.
        let method = self
            .nonvirtual_method(node)
            .filter(|_| base.kind == Kind::Expr(Expr::Name));
        if let Some(def) = method {
            return Ok(Name::Def(def, 0));
        }
        self.field_load(node, gap)
    }

    /// FTEF-9.2: the global `Class::name` a `nonvirtual` member function `node` names, which is
    /// no field; `None` for any other node.
    fn nonvirtual_method(&self, node: &Node) -> Option<DefId> {
        node.typed.def.filter(|&def| {
            self.function
                .index
                .def(def)
                .is_some_and(|def| def.kind == DefKind::Function && def.member_of.is_some())
        })
    }

    /// FTEF-9.2, FTEF-9.26: the function the method `node`, `object.name`, calls and its object,
    /// read once as any value is: a `nonvirtual` member function is the global `Class::name`,
    /// the object read on its own; a virtual one is loaded from the object's field.
    pub(super) fn method(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        if let Some(def) = self.nonvirtual_method(node) {
            let object = self.value(self.only_child(node)?)?;
            return Ok((Name::Def(def, 0), object));
        }
        let (object, field) = self.field_place(node, gap)?;
        let load = field_load_op(node.typed.etype).ok_or(gap)?;
        Ok((self.made(load, object, field), object))
    }

    /// FTEF-34.9: the field `node` reads loaded by `OP_LOAD_*` of its type, emitted or on a
    /// target without it as it is replaced (FTEF-27.9). FTEF-6.34: a struct or a union of one
    /// load's words is that load, `OP_LOAD_V` for three, `OP_LOAD_I64` for two where the target
    /// has it, `OP_LOAD_F` for one; any other is loaded in pieces into a block, three words at
    /// a time, then two where the target loads a pair, then one, each from the field at its
    /// word.
    pub(super) fn field_load(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let opcodes = self.context_target(node);
        let words = match node.typed.etype {
            Some(Etype::Struct | Etype::Union) => {
                let ty = node.typed.ty.as_ref().ok_or(gap)?;
                Some(self.shape_of(ty).ok_or(gap)?.words)
            }
            _ => None,
        };
        let one = match words {
            Some(VECTOR_WORDS) => Some(Op::LoadV),
            Some(2) if opcodes.valid(Op::LoadI64) => Some(Op::LoadI64),
            Some(1) => Some(Op::LoadF),
            Some(_) => None,
            None => Some(field_load_op(node.typed.etype).ok_or(gap)?),
        };
        let (entity, field) = self.field_place(node, gap)?;
        if let Some(load) = one {
            let load = match emulation(load) {
                Emulation::Replaced(other) if !opcodes.valid(load) => other,
                _ => load,
            };
            return Ok(self.made(load, entity, field));
        }
        let Name::Def(def, 0) = field else {
            return Err(gap.into());
        };
        let words = words.ok_or(gap)?;
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let pairs = opcodes.valid(Op::LoadI64);
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = match words.saturating_sub(at) {
                left if left >= VECTOR_WORDS => (Op::LoadV, VECTOR_WORDS),
                left if left >= 2 && pairs => (Op::LoadI64, 2),
                _ => (Op::LoadF, 1),
            };
            self.push(BodyStatement {
                a: Some(entity),
                b: Some(Name::Def(def, at)),
                c: Some(Name::MadeWord(block, at)),
                ..BodyStatement::bare(op)
            });
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// Whether `node` reads an entity's field: `e.f`, an entity's vector field's component, or
    /// in a class's member function a member named bare (FTEF-17.14); a `nonvirtual` member
    /// function is a global, no field (FTEF-9.2).
    pub(super) fn is_field(&self, node: &Node) -> Lowered<bool> {
        Ok(self.member_field(node).is_some()
            || self.component_field(node)?.is_some()
            || node.kind == Kind::Expr(Expr::Member)
                && !self.of_struct(node)?
                && self.nonvirtual_method(node).is_none())
    }

    /// Whether `node`, a member, selects a struct's or a union's member by its name rather than
    /// an entity's field.
    pub(super) fn of_struct(&self, node: &Node) -> Lowered<bool> {
        if node.typed.member.is_none() {
            return Ok(false);
        }
        let base = self.only_child(node)?;
        Ok(base.typed.etype != Some(Etype::Entity))
    }

    /// FTEF-31.32: whether `node` is a struct's member array named whole, which is read as its
    /// address, a pointer to its elements.
    pub(super) fn whole_member_array(&self, node: &Node) -> Lowered<bool> {
        if node.kind != Kind::Expr(Expr::Member) || !self.of_struct(node)? {
            return Ok(false);
        }
        let element = self.only_child(node)?;
        Ok(self
            .element_type(element)
            .map(|ty| match ty {
                Type::Pointer(pointee) => pointee.as_ref(),
                ty => ty,
            })
            .and_then(|ty| self.shape_of(ty))
            .and_then(|shape| shape.member(node.typed.member.as_deref()?))
            .is_some_and(|member| member.elements.is_some()))
    }

    /// FTEF-6.19: `s.m` or `a[i].m`, the member of a struct or union that is a definition or an
    /// array's element: the definition's word at the member's; at a constant index the array's word
    /// at the element's plus the member's; else loaded at the index plus the member's word
    /// (FTEF-31.19).
    pub(super) fn struct_member(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        if let Some(read) = self.narrow_element_member(node, gap)? {
            return Ok(read);
        }
        if let Some(read) = self.packed_read(node, gap)? {
            return Ok(read);
        }
        if let Some(entity) = self.field_rooted(node)? {
            return self.rooted_load(node, entity, gap);
        }
        let element = self.only_child(node)?;
        // FTEF-31.27: a component of a vector value, a call's or a statement's or one in
        // parentheses, is that word of the return global or of the temporary.
        if element.typed.etype == Some(Etype::Vector)
            && !matches!(element.kind, Kind::Expr(Expr::Name | Expr::Index))
        {
            let word = self.member_word(node, element).ok_or(gap)?;
            let value = self.value(element)?;
            // A temporary's first word is the temporary itself.
            return match (value, word) {
                (Name::Made(_), 0) => Ok(value),
                _ => value.word(word).ok_or_else(|| gap.into()),
            };
        }
        // FTEF-31.32: a struct's member array read whole is its address.
        if self.whole_member_array(node)? {
            let (def, None, words) = self.path(node, gap)? else {
                return Err(gap.into());
            };
            return self.global_address(def, words, gap);
        }
        if element.kind == Kind::Expr(Expr::Name) {
            let word = self.member_word(node, element).ok_or(gap)?;
            return match self.place(element)? {
                Name::Def(def, at) => Ok(Name::Def(def, at.saturating_add(word))),
                _ => Err(gap.into()),
            };
        }
        // FTEF-6.19: a member of a struct's member is the definition's word at the words of
        // both.
        if element.kind == Kind::Expr(Expr::Member) {
            let (def, None, word) = self.path(node, gap)? else {
                return Err(gap.into());
            };
            return Ok(Name::Def(def, word));
        }
        let [_, index] = element.children.as_slice() else {
            return Err(gap.into());
        };
        let index = self.node(*index)?;
        if index.typed.constant.is_none() {
            let base = element
                .children
                .first()
                .map(|&base| self.node(base))
                .transpose()?;
            let target = self.context_target(node);
            // FTEF-31.15: only a definition has the length prefix a fetch reads.
            let named = base.is_some_and(|base| base.kind == Kind::Expr(Expr::Name));
            return match base.and_then(|base| base.typed.def) {
                Some(_) if target.valid(Op::LoadaF) => self.loaded(node, gap),
                // FTEF-31.35: fetched at the index plus the member's word; FTEF-31.47: a vector
                // element's component from the vector fetched whole.
                Some(def) if named && target.valid(Op::FetchGblF) && self.prefixed(def) => {
                    if element.typed.etype == Some(Etype::Vector) && !target.indexes_words() {
                        let word = self.member_word(node, element).ok_or(gap)?;
                        let vector = self.fetched(element, gap)?;
                        return match word {
                            0 => Ok(vector),
                            word => vector.word(word).ok_or_else(|| gap.into()),
                        };
                    }
                    self.fetched(node, gap)
                }
                Some(def) => self.array_get(node, def, index),
                None => self.loaded(node, gap),
            };
        }
        // FTEF-31.32: a member of an element of a struct's member array.
        let [base, _] = element.children.as_slice() else {
            return Err(gap.into());
        };
        let base = self.node(*base)?;
        if base.kind == Kind::Expr(Expr::Member) {
            return match self.path(node, gap)? {
                (def, None, word) => Ok(Name::Def(def, word)),
                (_, Some(_), _) => Err(gap.into()),
            };
        }
        let word = self.member_word(node, element).ok_or(gap)?;
        match self.element(element)? {
            Name::Def(def, at) => Ok(Name::Def(def, at.saturating_add(word))),
            _ => Err(gap.into()),
        }
    }

    /// FTEF-31.33, FTEF-6.34: the entity whose field `node`, an element of an entity's array of
    /// fields or a member of a struct a field holds, or a chain of them, is in; `None` for any
    /// other node.
    pub(super) fn field_rooted(&self, node: &Node) -> Lowered<Option<Entity<'t>>> {
        // FTE-13.18: a vector field's component is a field of its own.
        if self.component_field(node)?.is_some() {
            return Ok(None);
        }
        let mut at = self.unparenthesised(node)?;
        let mut chained = false;
        loop {
            match at.kind {
                // FTE-9.3: a field in parentheses is loaded as a copy, which is no field.
                Kind::Expr(Expr::Member) if self.of_struct(at)? => at = self.only_child(at)?,
                Kind::Expr(Expr::Index) => {
                    let base = at.children.first().ok_or(Gap::Expr(Expr::Index))?;
                    at = self.node(*base)?;
                }
                Kind::Expr(Expr::Member) if chained && self.is_field(at)? => {
                    return Ok(Some(self.field_of(at, Gap::Expr(Expr::Member))?.0));
                }
                // FTEF-31.33: a class's member array named bare in its member function, `this`'s.
                Kind::Expr(Expr::Name) if chained => {
                    return Ok(self.member_field(at).map(|(entity, _)| entity));
                }
                _ => return Ok(None),
            }
            chained = true;
        }
    }

    /// FTEF-31.33, FTEF-6.34: `node`, a word of the field its chain starts at
    /// ([`Self::field_rooted`]), loaded from `entity` by its type: at a constant index the
    /// field's word; FTEF-31.34: at one that is no constant the element
    /// [`Self::element_field`] reads.
    pub(super) fn rooted_load(
        &mut self,
        node: &Node,
        entity: Entity<'_>,
        gap: Gap,
    ) -> Lowered<Name> {
        let load = field_load_op(node.typed.etype).ok_or(gap)?;
        if self.rooted_by_value(node, entity)? {
            if !self.context_target(node).valid(Op::LoadaFld) {
                return Err(gap.into());
            }
            let (entity, field) = self.element_field(node, entity, gap)?;
            return Ok(self.made(load, entity, field));
        }
        let (def, None, word) = self.field_path(node, gap)? else {
            return Err(gap.into());
        };
        let entity = self.entity(entity)?;
        Ok(self.made(load, entity, Name::Def(def, word)))
    }

    /// FTEF-24.1: whether `node` is `e.(f)`, a field an expression selects.
    pub(super) fn selected(node: &Node) -> bool {
        node.kind == Kind::Expr(Expr::Member) && node.children.len() == 2
    }

    /// FTEF-24.1: the entity and the field of `e.f` or `e.(f)`, read in that order: a field the
    /// member names, or the value of the expression that selects it.
    pub(super) fn field_place(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        if let ([base, selector], true) = (node.children.as_slice(), Self::selected(node)) {
            let (base, selector) = (self.node(*base)?, self.node(*selector)?);
            let entity = self.value(base)?;
            let mark = self.copies.len();
            let field = self.value(selector)?;
            return Ok((self.renamed(entity, mark), field));
        }
        let (base, def) = self.field_of(node, gap)?;
        Ok((self.entity(base)?, Name::Def(def, 0)))
    }

    /// The entity and the field of `e.f`, a field of the member's own type of an entity; `gap`
    /// for any other member, and for a field an expression selects, `e.(f)`.
    pub(super) fn field_of(&self, node: &Node, gap: Gap) -> Lowered<(Entity<'t>, DefId)> {
        if let Some(component) = self.component_field(node)? {
            return Ok(component);
        }
        if let Some(field) = self.member_field(node) {
            return Ok(field);
        }
        let [base] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let base = self.node(*base)?;
        let (Some(def), Some(ty)) = (node.typed.def, &node.typed.ty) else {
            return Err(gap.into());
        };
        let field = self.function.index.def(def).ok_or(gap)?;
        // FTEF-9.3: a class's member is a field typed by the value it holds, a field of a
        // field type among them; FTEF-19.92: a typedef stands for the type it names.
        let index = self.function.index;
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        let held = match &field.ty {
            Type::Field(held) if base_of(held) == base_of(ty) => true,
            own => field.kind == DefKind::Field && base_of(own) == base_of(ty),
        };
        if !held || base.typed.etype != Some(Etype::Entity) {
            return Err(gap.into());
        }
        Ok((Entity::Node(base), def))
    }

    /// FTEF-17.14: in a class's member function, a field named bare, read as `this.field`: one
    /// whose name the check read as the value the field holds, not the field itself (`::name`);
    /// `None` for any other node.
    pub(super) fn member_field(&self, node: &Node) -> Option<(Entity<'t>, DefId)> {
        let this = self.this?;
        if node.kind != Kind::Expr(Expr::Name) {
            return None;
        }
        let def = node.typed.def?;
        let field = self.function.index.def(def)?;
        // FTEF-9.3: a class's member is a field typed by the value it holds.
        let held = match &field.ty {
            Type::Field(held) => held.as_ref(),
            own if field.kind == DefKind::Field && field.member_of.is_some() => own,
            _ => return None,
        };
        let index = self.function.index;
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        (node.typed.ty.as_ref().map(base_of) == Some(base_of(held)))
            .then_some((Entity::This(this), def))
    }

    /// Whether the chain from `entity`'s field to `node` has an index that is no constant, so
    /// its field is an element [`Self::element_field`] reads; an index within the entity's own
    /// expression is not the field's.
    pub(super) fn rooted_by_value(&self, node: &Node, entity: Entity<'_>) -> Lowered<bool> {
        let mut at = node;
        loop {
            if let Entity::Node(entity) = entity
                && std::ptr::eq(entity, at)
            {
                return Ok(false);
            }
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

    /// The value of the entity `entity`.
    pub(super) fn entity(&mut self, entity: Entity<'_>) -> Lowered<Name> {
        match entity {
            Entity::Node(node) => self.value(node),
            Entity::This(this) => Ok(Name::Def(this, 0)),
        }
    }

    /// FTE-13.18: the entity and the field of `e.fv.y` or `e.fv[k]`, a component of a vector
    /// field named bare at a constant index: the component's own field, `fv_y`; FTEF-17.14: in
    /// a class's member function the field may be named bare, `this`'s. `None` for any other
    /// node.
    fn component_field(&self, node: &Node) -> Lowered<Option<(Entity<'t>, DefId)>> {
        let (base, word) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Member), &[base]) => {
                let Some(word) = node.typed.member.as_deref().and_then(vector_component) else {
                    return Ok(None);
                };
                (base, word)
            }
            (Kind::Expr(Expr::Index), &[base, index]) => {
                let word = self
                    .node(index)?
                    .typed
                    .constant
                    .and_then(|constant| element_index(constant, VECTOR_WORDS));
                let Some(word) = word else {
                    return Ok(None);
                };
                (base, word)
            }
            _ => return Ok(None),
        };
        let base = self.node(base)?;
        if base.typed.etype != Some(Etype::Vector) {
            return Ok(None);
        }
        let index = self.function.index;
        if let Some((this, field)) = self.member_field(base) {
            return Ok(index
                .component(field, word)
                .map(|component| (this, component)));
        }
        if base.kind != Kind::Expr(Expr::Member) {
            return Ok(None);
        }
        let [entity] = base.children.as_slice() else {
            return Ok(None);
        };
        let entity = self.node(*entity)?;
        if entity.typed.etype != Some(Etype::Entity) {
            return Ok(None);
        }
        let component = base
            .typed
            .def
            .filter(|&def| index.def(def).is_some_and(|def| def.kind == DefKind::Field))
            .and_then(|def| index.component(def, word));
        Ok(component.map(|component| (Entity::Node(entity), component)))
    }

    /// FTEF-29.13: `e.f = v`, the entity, then the value, then `ADDRESS` of the entity's field and
    /// the `OP_STOREP_*` through it by the field's basic type (FTEF-6.18); FTEF-29.20: on a target
    /// with the field's `OP_STOREF_*`, that one statement of the entity, the field and the value
    /// instead. A value of another type is converted `to` the field's first (FTEF-29.21). An entity
    /// that is a call's value is copied before a call the value makes (FTE-18.13).
    pub(super) fn field_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let rooted = self.field_rooted(target)?;
        let (entity, field) = match rooted {
            Some(entity) => match self.field_path(target, gap)? {
                (def, None, first) => (self.entity(entity)?, Name::Def(def, first)),
                (_, Some(_), _) => return Err(gap.into()),
            },
            None => self.field_place(target, gap)?,
        };
        let etype = target.typed.etype.ok_or(gap)?;
        let words = self.element_words(target.typed.ty.as_ref()).ok_or(gap)?;
        let opcodes = self.context_target(target);
        let index = self.function.index;
        // `storef_opcode`: by the type's own kind, so an accessor's is none; not for an array
        // of fields named whole.
        let accessor = target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| index.record(ty))
            .is_some_and(|record| record.number == Etype::ACCESSOR_NUMBER);
        let storef = field_storef(Some(etype)).filter(|&op| {
            let whole_array = rooted.is_none()
                && matches!(field, Name::Def(def, _) if index.array_len(def).is_some());
            !accessor && opcodes.valid(op) && !whole_array
        });
        let pairs = opcodes.valid(if storef.is_some() {
            Op::StorefI64
        } else {
            Op::StorepI64
        });
        let mark = self.copies.len();
        let read = self.value(value)?;
        let (value, stored) = match to {
            Some(to) => self.converted(node, value, read, to, gap)?,
            None => (read, value.typed.constant),
        };
        // FTEF-6.34: `QCC_SRef_IsNull` of the value stored, after its conversion: a 0 made a
        // 64-bit value is that value, stored as any.
        let null = stored.is_some_and(Constant::null) && words > 1;
        let entity = self.renamed(entity, mark);
        // FTEF-6.34: a value of more words than a vector's, or a pair the target stores no pair
        // of, in pieces, read from words the body names.
        let pieces = words > VECTOR_WORDS || (words == PAIR_WORDS && !pairs);
        let named = match value {
            Name::Def(..) | Name::Made(_) | Name::MadeWord(..) => true,
            Name::Return => words <= VECTOR_WORDS,
            _ => null,
        };
        if pieces && !named {
            return Err(gap.into());
        }
        // Three words at a time, then two where the target stores a pair, then one.
        let mut at: u32 = 0;
        while at < words {
            let left = words.saturating_sub(at);
            let size = if left >= VECTOR_WORDS {
                VECTOR_WORDS
            } else if left >= PAIR_WORDS && pairs {
                PAIR_WORDS
            } else {
                1
            };
            let field = match at {
                0 => field,
                at => field.word(at).ok_or(gap)?,
            };
            let piece = |zero: Option<Name>| match (null, at) {
                (true, _) => zero,
                (false, 0) => Some(value),
                (false, _) => value.word(at),
            };
            if let Some(single) = storef {
                let (op, zero) = match size {
                    VECTOR_WORDS => (
                        Op::StorefV,
                        Constant::vector([0.0; VECTOR_COMPONENTS]).immediate(),
                    ),
                    // A constant 0 to a pair is `OP_STOREF_V` of the zero vector in FTEQCC,
                    // three words to two, not covered.
                    PAIR_WORDS if null => return Err(gap.into()),
                    PAIR_WORDS => (Op::StorefI64, None),
                    _ => (single, Constant::int(0).immediate()),
                };
                self.push(BodyStatement {
                    op,
                    a: Some(entity),
                    b: Some(field),
                    c: piece(zero.map(Name::Immediate)),
                });
            } else {
                // FTEF-6.18: through the field's address, a float's store for a word of a
                // value of more than one.
                let (op, zero) = match size {
                    VECTOR_WORDS => (
                        Op::StorepV,
                        Constant::vector([0.0; VECTOR_COMPONENTS]).immediate(),
                    ),
                    PAIR_WORDS => (Op::StorepI64, Constant::int64(0).immediate()),
                    _ if words == 1 => (etype.storep(&opcodes), None),
                    _ => (Op::StorepF, Constant::float(0.0).immediate()),
                };
                let address = self.made(Op::Address, entity, field);
                self.push(BodyStatement {
                    a: piece(zero.map(Name::Immediate)),
                    b: Some(address),
                    ..BodyStatement::bare(op)
                });
            }
            at = at.saturating_add(size);
        }
        Ok(value)
    }

    /// FTEF-29.13: `value` written to the field `field` of `entity` that `target` names:
    /// `ADDRESS` of the field and `through` it; FTEF-29.20: on a target with the field's
    /// `OP_STOREF_*`, that one statement of the entity, the field and the value instead.
    pub(super) fn write_field(
        &mut self,
        target: &Node,
        (entity, field): (Name, Name),
        value: Name,
        through: Op,
    ) {
        let storef = (target.typed.etype, through);
        self.store_field(&self.context_target(target), storef, (entity, field), value);
    }

    /// `value` stored to the field `field` of `entity` on `target`: by the field's
    /// `OP_STOREF_*` of `etype` where it has one, else `ADDRESS` of the field and `through` it.
    pub(super) fn store_field(
        &mut self,
        target: &OpcodeTarget,
        (etype, through): (Option<Etype>, Op),
        (entity, field): (Name, Name),
        value: Name,
    ) {
        // FTEF-29.20: a value of 64 bits is one `OP_STOREF_I64`.
        let wide = matches!(etype, Some(Etype::Int64 | Etype::Uint64 | Etype::Double));
        let storef = if wide {
            Some(Op::StorefI64)
        } else {
            field_storef(etype)
        };
        if let Some(op) = storef.filter(|&op| target.valid(op)) {
            self.push(BodyStatement {
                op,
                a: Some(entity),
                b: Some(field),
                c: Some(value),
            });
            return;
        }
        let address = self.made(Op::Address, entity, field);
        self.push(BodyStatement {
            a: Some(value),
            b: Some(address),
            ..BodyStatement::bare(through)
        });
    }

    /// An element of an entity's vector field: its component's field (QC-11.7, FTEF-31.26), or
    /// `None` when the base is no vector field.
    pub(super) fn vector_field_element(
        &mut self,
        node: &Node,
        (base, index): (&Node, &Node),
        gap: Gap,
    ) -> Lowered<Option<Name>> {
        let vector = Some(Type::Simple(SimpleType::Vector));
        // QC-11.7: an entity's vector field at a constant index is its component's field, loaded;
        // FTEF-31.33: an array of vector fields is indexed by its elements.
        let array = base
            .typed
            .def
            .is_some_and(|def| self.function.index.array_len(def).is_some());
        let field = !array && self.is_field(base)?;
        if let (true, true, Some(constant)) = (field, base.typed.ty == vector, index.typed.constant)
        {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            let (entity, field) = self.field_of(base, gap)?;
            let component = self.function.index.component(field, at).ok_or(gap)?;
            let entity = self.entity(entity)?;
            return Ok(Some(self.made(Op::LoadF, entity, Name::Def(component, 0))));
        }
        // FTEF-31.26: at an index that is no constant the component's field is loaded from the
        // vector field's own, as an array of fields' is, and read through the entity.
        if field
            && base.typed.ty == vector
            && index.typed.constant.is_none()
            && self.context_target(node).valid(Op::LoadaFld)
            && self.member_element(node)?.is_none()
        {
            let (entity, field) = self.field_of(base, gap)?;
            let entity = self.entity(entity)?;
            let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
            let mut at = self.value(index)?;
            if self.checks_bounds(node) {
                at = self.integer(at, &mut word);
                self.push(BodyStatement {
                    a: Some(at),
                    b: Some(Name::Count(VECTOR_WORDS)),
                    ..BodyStatement::bare(Op::Boundcheck)
                });
            }
            let at = self.integer(at, &mut word);
            let component = self.made(Op::LoadaFld, Name::Def(field, 0), at);
            return Ok(Some(self.made(Op::LoadF, entity, component)));
        }
        // FTEF-31.26: on a target without `OP_LOADA_FLD`, the component's field from the vector
        // field's getter, `ArrayGet*NAME`, as an array of fields' is (FTEF-19.78).
        if field && base.typed.ty == vector && index.typed.constant.is_none() {
            let (entity, field) = self.field_of(base, gap)?;
            let entity = self.entity(entity)?;
            if entity == Name::Return || index.typed.ty != Some(Type::Simple(SimpleType::Float)) {
                return Err(gap.into());
            }
            let at = self.value(index)?;
            let component = self.getter_call(
                node,
                Name::ArrayGet(field),
                (at, ArrayOf::Words),
                IndexRead::Once,
            );
            return Ok(Some(self.made(Op::LoadF, entity, component)));
        }
        Ok(None)
    }

    /// FTEF-31.33: the entity `node`, `a[i]` or `a[i].m` at an index that is no constant, is
    /// read through when `a` is an array of fields: a class's member array named bare in one of
    /// its member functions, `this`'s, or `e.a`, the entity `e`'s.
    pub(super) fn member_element(&self, node: &Node) -> Lowered<Option<Entity<'t>>> {
        let element = match node.kind {
            Kind::Expr(Expr::Member) if Self::selected(node) => return Ok(None),
            // FTEF-24.1: a member of an element that is an entity is the element's field.
            Kind::Expr(Expr::Member) if !self.of_struct(node)? => return Ok(None),
            Kind::Expr(Expr::Member) => self.only_child(node)?,
            _ => node,
        };
        let (Kind::Expr(Expr::Index), [base, index]) = (element.kind, element.children.as_slice())
        else {
            return Ok(None);
        };
        if self.node(*index)?.typed.constant.is_some() {
            return Ok(None);
        }
        let base = self.node(*base)?;
        let (entity, field) = match self.member_field(base) {
            Some(bare @ (Entity::This(_), _)) => bare,
            _ => {
                if base.kind != Kind::Expr(Expr::Member) || self.of_struct(base)? {
                    return Ok(None);
                }
                let Ok(of) = self.field_of(base, Gap::Expr(Expr::Member)) else {
                    return Ok(None);
                };
                of
            }
        };
        Ok(self.function.index.array_len(field).map(|_| entity))
    }

    /// FTEF-31.33, FTEF-31.34: the entity and the field of a member array's element, or of its
    /// component, at an index that is no constant: the entity, its own load held past the
    /// field's index ([`Self::held_load`]), [`Self::indexed`], then `OP_LOADA_FLD` of the array
    /// at the index.
    pub(super) fn element_field(
        &mut self,
        node: &Node,
        entity: Entity<'_>,
        gap: Gap,
    ) -> Lowered<(Name, Name)> {
        let entity = self.entity(entity)?;
        // FTEF-31.49: on a target with no `OP_LOADA_FLD` the field is the value of the array's
        // `ArrayGet*` at the index.
        if !self.context_target(node).valid(Op::LoadaFld) {
            let element = match node.kind {
                Kind::Expr(Expr::Member) => self.only_child(node)?,
                _ => node,
            };
            let [base, index] = element.children.as_slice() else {
                return Err(gap.into());
            };
            let (base, index) = (self.index_base(*base)?, self.node(*index)?);
            let (_, array) = self.field_of(base, gap)?;
            let mark = self.copies.len();
            let field = self.array_get(element, array, index)?;
            return Ok((self.renamed(entity, mark), field));
        }
        let held = self.held_load(entity);
        let (def, Some((at, mut word)), _) = self.field_path(node, gap)? else {
            return Err(gap.into());
        };
        let at = self.integer(at, &mut word);
        let entity = self.push_held(held, entity);
        Ok((entity, self.made(Op::LoadaFld, Name::Def(def, 0), at)))
    }
}
