// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateInitializerType, QCC_PR_ParseInitializerType_Internal

//! Values in braces: a vector's parts, an array's elements and a struct's members, each stored to
//! its place.

use qc_syntax::ast;
use qc_syntax::ast::AstNode as _;

use super::by_size::Part;
use super::conversion::resolver_casts;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::{Omission, Value, opcodes};
use crate::lower::Qualifier;
use crate::tree;
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// Whether `ty` is a struct or a union.
    fn aggregate_type(&self, ty: &Type) -> bool {
        matches!(self.etype(ty), Some(Etype::Struct | Etype::Union))
    }

    /// FTE-13.1: `vector v = {x, y, z};` of a local not `static`, each element read and
    /// stored to its component in turn by `STORE_F`, as `QCC_PR_ParseInitializerType` stores an
    /// aggregate's elements; the tree leaves any other aggregate out ([`Omission::Braces`]).
    pub(super) fn vector_aggregate(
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
    pub(super) fn wider_than(&self, target: &Type) -> bool {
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
    pub(super) fn initialiser_cast(
        &mut self,
        value: &Value,
        init: &ast::Expr,
        ty: &Type,
    ) -> Checked {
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
}
