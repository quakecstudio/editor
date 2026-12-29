// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateInitializerType, QCC_PR_ParseInitializerType

//! Local declarations and their initialisers, braces included.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Init, Kind, Node, NodeId, Stmt};
use qc_sema::{CScalar, DefId, Etype, MemberShape, SimpleType, Type};

use super::Fteqcc;
use super::constants::null_zero;
use super::gap::{Gap, Lowered};
use super::opcodes::definition_store;
use super::sizes::{PAIR_WORDS, VECTOR_COMPONENTS};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};
use crate::lower::zeroes::Zeroes;

/// Whether a value an initialiser stores is a constant 0, stored from zeroes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Zero {
    /// The value itself.
    Value,
    /// A zero of each store's size.
    Zero,
}

impl Fteqcc<'_, '_> {
    /// FTEF-32.4: a local's declarator: the local made where the next statement goes, then
    /// its value stored to it, or made in it by the statement that made the value
    /// (`opt_assignments`). FTEF-18.2: a nested function's body, its number stored to the local
    /// each time the function runs; a `static` local's is its value, stored by no statement. A
    /// constant's or a `static` one's initial value and a boolean local are not covered yet.
    pub(super) fn local(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let Kind::Local(init) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        // A declarator the check made no definition of, such as `thinktime e : t;` read as
        // one where the keyword is not, makes nothing.
        let Some(def) = node.typed.def else {
            return match (init, node.children.is_empty()) {
                (Init::Absent, true) => Ok(()),
                // FTEF-6.40: a `.union { ... };`, the check's node of no definition, whose
                // fields are the function's locals, made here.
                (Init::Other, true) => {
                    let at = self.next();
                    self.body.effects.push((at, Effect::Fields(node.span)));
                    Ok(())
                }
                _ => Err(gap.into()),
            };
        };
        let index = self.function.index;
        if init == Init::Copied {
            return self.copied_local(node, def);
        }
        // FTE-14.9: the store of a word by the local's type, `OP_STORE_I` on any target.
        let etype = node.typed.etype.ok_or(gap)?;
        let store = definition_store(etype);
        let array = index.array_len(def).is_some();
        if array && !matches!(init, Init::Absent | Init::Other) {
            return Err(gap.into());
        }
        let at = self.next();
        self.body
            .effects
            .push((at, Effect::Make(Name::Def(def, 0))));
        match init {
            Init::Absent => Ok(()),
            Init::Stored => {
                let value_node = self.only_child(node)?;
                let null = value_node.typed.constant.is_some_and(Constant::null);
                let value = self.value(value_node)?;
                // FTEF-32.4: a value of another type is cast to the local's first; a boolean's
                // is compared with zero first (FTEF-23.8).
                let boolean = index
                    .def(def)
                    .and_then(|local| local.ty.fteqcc_scalar())
                    .is_some_and(CScalar::is_boolean);
                let mut value = if boolean {
                    let from = value_node.typed.etype.ok_or(gap)?;
                    let read = (value, value_node.typed.constant);
                    let (compared, read) = self.truth(node, read, from, gap)?;
                    self.convert(node, compared, read, etype, gap)?.0
                } else {
                    self.converted(node, value_node, value, etype, gap)?.0
                };
                // FTE-14.9: `QCC_PR_GenerateInitializerType`'s stores, one for a word or a vector.
                let pieces = self
                    .context_target(node)
                    .initialiser_pieces(etype.words(), etype.initialiser_store());
                let local = Name::Def(def, 0);
                let &[(store, 0, None)] = pieces.as_slice() else {
                    if null {
                        return Err(gap.into());
                    }
                    for (op, word, _) in pieces {
                        self.push(BodyStatement {
                            a: value.word(word),
                            b: local.word(word),
                            ..BodyStatement::bare(op)
                        });
                    }
                    return Ok(());
                };
                // FTEF-27.21: a null is stored from a zero of the store's size, a word's the
                // integer 0.
                if null {
                    value = null_zero(store);
                }
                let local = Some(Name::Def(def, 0));
                // `QCC_PR_StatementFlags`'s own fold, which has no width test (DIFF-14.11).
                if let Some(made) = self.made_last(value) {
                    made.c = local;
                    return Ok(());
                }
                self.push(BodyStatement {
                    a: Some(value),
                    b: local,
                    ..BodyStatement::bare(store)
                });
                Ok(())
            }
            Init::Body => {
                self.push(BodyStatement {
                    a: Some(Name::Nested(def)),
                    b: Some(Name::Def(def, 0)),
                    ..BodyStatement::bare(Op::StoreFnc)
                });
                Ok(())
            }
            Init::StaticBody => {
                let at = self.next();
                self.body
                    .effects
                    .push((at, Effect::Nested(Name::Def(def, 0))));
                Ok(())
            }
            Init::Other => self.aggregate(node, def, store),
            // FTEF-34.20, FTEF-19.91: a constant or `static` local's constant value is its initial
            // value, converted to its type and stored by no statement: a number's the words it
            // folded to, a string's its literal's text.
            Init::Value => {
                let value_node = self.only_child(node)?;
                let value = self.value(value_node)?;
                let constant = self
                    .converted(node, value_node, value, etype, gap)?
                    .1
                    .ok_or(gap)?;
                let local = Name::Def(def, 0);
                let effect = match constant.immediate() {
                    Some(words) => Effect::Value(local, words),
                    None if value_node.kind == Kind::Expr(Expr::Literal) => Effect::Constant(local),
                    None => return Err(gap.into()),
                };
                let at = self.next();
                self.body.effects.push((at, effect));
                Ok(())
            }
            Init::Copied => Err(gap.into()),
        }
    }

    /// FTE-14.9: a struct's or a union's local given a value of its own type, a definition's or
    /// an element's, copied by `QCC_PR_GenerateInitializerType`'s stores, each a word of the
    /// two, the local made first.
    fn copied_local(&mut self, node: &Node, def: DefId) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let ty = &self.function.index.def(def).ok_or(gap)?.ty;
        let words = self.shape_of(ty).ok_or(gap)?.words;
        let at = self.next();
        self.body
            .effects
            .push((at, Effect::Make(Name::Def(def, 0))));
        let from = self
            .struct_place(self.only_child(node)?)
            .map_err(|stop| stop.within(gap))?;
        let to = Name::Def(def, 0);
        for (op, word, _) in self
            .context_target(node)
            .initialiser_pieces(words, Op::StoreF)
        {
            // The value's first word is the value itself, a block's start.
            self.push(BodyStatement {
                a: match word {
                    0 => Some(from),
                    word => from.word(word),
                },
                b: to.word(word),
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }

    /// FTE-13.1: a local's braces, `vector v = {x, y, z};` or an array's elements, each read
    /// and stored to its word in turn by `store`, a vector's components by `STORE_F`, or folded
    /// into the statement that made it; a null is stored from a zero. A `const` local's braces
    /// are its value at compile time (FTEF-32.13); a `static` one's are its initial value, no
    /// part of its node, and generate no statement (FTEF-32.21). Braces of a struct, an
    /// element's own braces, and a part of another type than its word's, are not covered.
    fn aggregate(&mut self, node: &Node, def: DefId, store: Option<Op>) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let index = self.function.index;
        if index.is_constant(def) {
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Constant(Name::Def(def, 0))));
            return Ok(());
        }
        let ty = index.def(def).map(|local| &local.ty).ok_or(gap)?;
        let vector = Type::Simple(SimpleType::Vector);
        let shaped = self.shape_of(ty).is_some();
        let array = index.array_len(def).is_some();
        // FTE-14.10: a struct's or a union's braces are its members', an array of them or of
        // vectors each element's, a value or braces of the element's type.
        if shaped && !array {
            return self.struct_braces(node, &node.children, (def, 0), ty);
        }
        if array && (shaped || *ty == vector) {
            let words = self.element_words(Some(ty)).ok_or(gap)?;
            for (at, &id) in (0_u32..).zip(&node.children) {
                let at = at.saturating_mul(words);
                let part = self.node(id)?;
                match part.kind {
                    Kind::Expr(Expr::Braces) if shaped => {
                        self.struct_braces(node, &part.children, (def, at), ty)?;
                    }
                    Kind::Expr(Expr::Braces) => {
                        self.vector_parts(node, &part.children, (def, at))?;
                    }
                    _ => self.store_part(node, part, Name::Def(def, at), ty)?,
                }
            }
            return Ok(());
        }
        let part = match index.array_len(def) {
            // A vector's braces are a float a word.
            None if *ty == vector => (Type::Simple(SimpleType::Float), Op::StoreF, 1),
            Some(_) if self.element_words(Some(ty)) == Some(1) => {
                (ty.clone(), store.ok_or(gap)?, 1)
            }
            // FTE-14.9: an element of two words, a double's or a 64-bit integer's, stored as a
            // local's initialiser is, by `QCC_PR_GenerateInitializerType`'s pieces.
            Some(_) if self.element_words(Some(ty)) == Some(PAIR_WORDS) => {
                (ty.clone(), Op::StoreI64, PAIR_WORDS)
            }
            Some(_) | None => return Err(gap.into()),
        };
        let (part, store, width) = part;
        let target = self.context_target(node);
        let mut word: u32 = 0;
        for &id in &node.children {
            let value = self.node(id)?;
            if value.typed.ty.as_ref() != Some(&part) {
                return Err(gap.into());
            }
            let null = value.typed.constant.is_some_and(Constant::null);
            let mut value = self.value(value)?;
            let at = word;
            let to = Some(Name::Def(def, word));
            word = word.saturating_add(width);
            if width == PAIR_WORDS {
                if null {
                    value = null_zero(store);
                }
                for (op, piece, _) in target.initialiser_pieces(width, store) {
                    self.push(BodyStatement {
                        a: value.word(piece),
                        b: Some(Name::Def(def, at.saturating_add(piece))),
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            // `QCC_PR_StatementFlags`'s own fold, which has no width test (DIFF-14.11).
            if let Some(made) = self.made_last(value) {
                made.c = to;
                continue;
            }
            // FTEF-27.21: a null is stored from a zero of the store's size.
            if null {
                value = null_zero(store);
            }
            self.push(BodyStatement {
                a: Some(value),
                b: to,
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTE-14.10: a local struct's or union's braces `parts`, stored from the word `base` of
    /// `def` as `QCC_PR_ParseInitializerType` reads them: each part is its member's, in the
    /// members' order or the one a `.name =` gives it, a value stored to the member's words
    /// ([`Self::store_part`]) and a member's own braces read as its type's
    /// ([`Self::member_braces`]); then each member at a word no part was stored at is stored a
    /// zero, one store of its type, of an array its first element's, so a union's other
    /// members are not. `at` is the local's node.
    fn struct_braces(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
        ty: &Type,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let shape = self.shape_of(ty).ok_or(gap)?;
        // FTE-14.10: braces walk the members a word places, which a bitfield, a narrow integer
        // or an unnamed member is not, and take every part designated or none ("designated
        // initialisers require all members to be initialised the same way"); any other braces
        // are not lowered.
        let mut designated = Vec::with_capacity(parts.len());
        for &id in parts {
            designated.push(self.node(id)?.kind == Kind::Expr(Expr::Designated));
        }
        let mixed = designated.contains(&true) && designated.contains(&false);
        if !shape.placed() || mixed {
            return Err(gap.into());
        }
        let members = shape.members.clone();
        // FTEF-5.2: an array type's braces are its one unnamed member's elements.
        if let [member] = members.as_slice()
            && member.name.is_empty()
        {
            return self.member_braces(at, parts, (def, base), member);
        }
        // `isinited`: the words a part has been stored at, a union's members sharing one.
        let mut set: Vec<u32> = Vec::new();
        for (place, &id) in parts.iter().enumerate() {
            let mut part = self.node(id)?;
            let member = if part.kind == Kind::Expr(Expr::Designated) {
                let name = part.typed.member.as_deref().ok_or(gap)?;
                part = self.only_child(part)?;
                members.iter().find(|member| member.name == name)
            } else {
                members.get(place)
            };
            let member = member.ok_or(gap)?;
            set.push(member.word);
            let word = base.saturating_add(member.word);
            if part.kind == Kind::Expr(Expr::Braces) {
                self.member_braces(at, &part.children, (def, word), member)?;
            } else if member.elements.is_none() {
                self.store_part(at, part, Name::Def(def, word), &member.ty)?;
            } else {
                return Err(gap.into());
            }
        }
        // "anything not already set needs to be filled with a default value."
        for member in &members {
            if !set.contains(&member.word) {
                set.push(member.word);
                let to = Name::Def(def, base.saturating_add(member.word));
                self.initialiser_store(at, (Zeroes::integer(), Zero::Zero), to, &member.ty)?;
            }
        }
        Ok(())
    }

    /// FTE-14.10: the braces `parts` of `member`, one member of a struct's braces, stored from
    /// the word `base` of `def`: a struct's or a union's are its own members'
    /// ([`Self::struct_braces`]), a vector's up to three floats ([`Self::vector_parts`]), and
    /// an array's its elements, each a value or braces of the element's type.
    fn member_braces(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
        member: &MemberShape,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        if let Some(count) = member.elements {
            let words = self.element_words(Some(&member.ty)).ok_or(gap)?;
            let element = MemberShape {
                elements: None,
                ..member.clone()
            };
            if parts.len() > usize::try_from(count).map_err(|_| gap)? {
                return Err(gap.into());
            }
            for (index, &id) in (0_u32..).zip(parts) {
                let word = base.saturating_add(index.saturating_mul(words));
                let part = self.node(id)?;
                if part.kind == Kind::Expr(Expr::Braces) {
                    self.member_braces(at, &part.children, (def, word), &element)?;
                } else {
                    self.store_part(at, part, Name::Def(def, word), &member.ty)?;
                }
            }
            return Ok(());
        }
        if self.shape_of(&member.ty).is_some() {
            return self.struct_braces(at, parts, (def, base), &member.ty);
        }
        if self.function.index.etype(&member.ty) != Some(Etype::Vector) {
            return Err(gap.into());
        }
        self.vector_parts(at, parts, (def, base))
    }

    /// FTE-14.10: a vector's braces, read as an array of up to three floats ("vectors can be
    /// treated as an array of 3 floats"): each value stored as a float to its word from `base`
    /// of `def`; a word none is given is not filled.
    fn vector_parts(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        if parts.len() > VECTOR_COMPONENTS {
            return Err(gap.into());
        }
        let float = Type::Simple(SimpleType::Float);
        for (word, &id) in (0_u32..).zip(parts) {
            let part = self.node(id)?;
            if part.kind == Kind::Expr(Expr::Braces) {
                return Err(gap.into());
            }
            self.store_part(at, part, Name::Def(def, base.saturating_add(word)), &float)?;
        }
        Ok(())
    }

    /// FTE-14.10, FTEF-32.4: one value of a local's braces, `part`, read, cast to `ty` when
    /// its type is another, and stored to `to` by [`Self::initialiser_store`], or made there by
    /// the statement that made it (FTEF-29.13), unless that statement's result is wider than
    /// `ty` (DIFF-14.11).
    fn store_part(&mut self, at: &Node, part: &Node, to: Name, ty: &Type) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let null = part.typed.constant.is_some_and(Constant::null);
        let read = self.value(part)?;
        let (Some(from), Some(etype)) = (part.typed.etype, self.function.index.etype(ty)) else {
            return Err(gap.into());
        };
        let value = if from == etype {
            read
        } else {
            self.converted(at, part, read, etype, gap)?.0
        };
        let words = self.element_words(Some(ty)).ok_or(gap)?;
        if let Some(made) = self.collapsed(value, words) {
            made.c = Some(to);
            return Ok(());
        }
        let zero = if null { Zero::Zero } else { Zero::Value };
        self.initialiser_store(at, (value, zero), to, ty)
    }

    /// FTE-14.9: `value` stored to `to`, of type `ty`, by `QCC_PR_GenerateInitializerType`'s
    /// stores ([`OpcodeTarget::initialiser_pieces`](qc_progs::OpcodeTarget::initialiser_pieces)), each a word of the two; a zero from
    /// zeroes of each store's size, a word stored alone from the integer 0.
    fn initialiser_store(
        &mut self,
        at: &Node,
        (value, zero): (Name, Zero),
        to: Name,
        ty: &Type,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let words = self.element_words(Some(ty)).ok_or(gap)?;
        let lone = self
            .function
            .index
            .etype(ty)
            .ok_or(gap)?
            .initialiser_store();
        let steps = self.context_target(at).initialiser_pieces(words, lone);
        if steps.len() > 1 && zero == Zero::Value && value.word(0).is_none() {
            return Err(gap.into());
        }
        for (op, word, half) in steps {
            let word_of = |name: Name| {
                if word == 0 {
                    Some(name)
                } else {
                    name.word(word)
                }
            };
            let a = match zero {
                Zero::Zero => match (op, half) {
                    (Op::StoreFld, None) => None,
                    _ => Zeroes::OfAnInitialiser.source(op, half.unwrap_or(0)),
                }
                .or(Some(Zeroes::integer())),
                Zero::Value => word_of(value),
            };
            self.push(BodyStatement {
                a,
                b: word_of(to),
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }
}
