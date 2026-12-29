// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ExpandUnionToFields

//! The shapes of a module's types as the code generator reads them: a value's basic type and size,
//! and the members of a struct.

use qc_syntax::c_scalar::CScalar;

use crate::symbol::DefId;
use crate::ty::Type;

/// A C scalar as a progs holds it (FTEF-19.81).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scalar {
    /// The words a value takes, `type->size`.
    pub words: u32,
    /// Which scalar it is: an integer of 32 or 64 bits, signed or not, or a double.
    pub kind: CScalar,
}

/// What a definition of a named type is in a progs: its words and its record's type number
/// (FTEF-19.81, FTEF-10.15, FTEF-19.84, FTEF-9.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordShape {
    /// The words a value takes, `type->size`.
    pub words: u32,
    /// Its number in a definition's record, FTEQCC's `etype_t`.
    pub number: u16,
}

/// A struct's or union's layout as FTEQCC places it (FTEF-6.13): the words it takes and where
/// each member is, its parent's first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructShape {
    /// The words a value takes, `type->size`.
    pub words: u32,
    /// Its bits, `type->bits`, when it is narrower than its words or not word-aligned, as a
    /// struct of 8- and 16-bit integers is (FTEF-6.53); 0 for one of whole words.
    pub bits: u32,
    /// Its alignment in bits, `type->align`: 8 or 16 for a struct of 8- and 16-bit integers,
    /// which counts an index through a pointer in its units (FTEF-6.53), else a word's 32.
    pub align: u32,
    /// What it is.
    pub kind: ShapeKind,
    /// The members that start at a word, in order; a bitfield or a narrow integer is left out.
    pub members: Vec<MemberShape>,
    /// The members of a struct with bits of its own, of 8- and 16-bit integers, that start at a
    /// word, in order: reached as a member is, but not copied as words are (FTEF-6.54).
    pub packed: Vec<MemberShape>,
    /// The members of its anonymous struct and union members, at their words from its start:
    /// reached as its own are (FTEF-6.38), copied as the anonymous member's words.
    pub reached: Vec<MemberShape>,
    /// How many members it declares, its parent's with them, a `static` one left out; `None`
    /// when a parent is not known.
    pub declared: Option<usize>,
}

/// What a [`StructShape`] lays out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    /// A struct, its members one after another.
    Struct,
    /// A union with no tag, its members all at its start; one with a tag is made `ev_struct`
    /// and is a struct here (FTEF-24.7).
    Union,
    /// The array type `QCC_GenArrayType` makes, a union of one unnamed member (FTEF-5.2).
    ArrayType,
}

impl StructShape {
    /// Whether each member it declares starts at a word, so that its braces walk
    /// [`Self::members`] (`type->params`, FTE-14.10): not when it has a bitfield, an 8- or
    /// 16-bit integer or an unnamed member, which no word places.
    #[must_use]
    pub fn placed(&self) -> bool {
        Some(self.members.len()) == self.declared
    }

    /// The member named `name` that starts at a word, of whole words, [`Self::packed`] or
    /// [`Self::reached`].
    #[must_use]
    pub fn member(&self, name: &str) -> Option<&MemberShape> {
        self.members
            .iter()
            .chain(&self.packed)
            .chain(&self.reached)
            .find(|member| member.name == name)
    }

    /// The one member of an array type `QCC_GenArrayType` made, which has no name (FTEF-5.2);
    /// `None` for any other struct or union.
    #[must_use]
    pub fn array_member(&self) -> Option<&MemberShape> {
        match (self.kind, self.members.as_slice()) {
            (ShapeKind::ArrayType, [member]) => Some(member),
            _ => None,
        }
    }

    /// The members `QCC_GenerateFieldDefs` writes a field of: an `ev_union`'s first alone (`if
    /// (type->type == ev_union) parms = 1;`), an `ev_struct`'s every one (FTEF-6.39).
    #[must_use]
    pub fn field_members(&self) -> &[MemberShape] {
        match self.kind {
            ShapeKind::Struct => &self.members,
            ShapeKind::Union | ShapeKind::ArrayType => self.members.get(..1).unwrap_or_default(),
        }
    }
}

/// The fields `QCC_PR_ExpandUnionToFields` makes of a `.union { ... };` or `.struct { ... };`
/// with no name (FTEF-6.40).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldExpansion {
    /// Each field made, in order.
    pub fields: Vec<ExpandedField>,
    /// The entity words it takes, its members' furthest extent.
    pub words: u32,
}

/// One field of a [`FieldExpansion`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpandedField {
    /// The field's definition.
    pub def: DefId,
    /// Its first entity word, counted from the expansion's first.
    pub word: u32,
}

/// One member of a [`StructShape`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberShape {
    /// Its name.
    pub name: String,
    /// Its type as written.
    pub ty: Type,
    /// The word of the struct it starts at.
    pub word: u32,
    /// Its elements, when it is an array (`arraysize`); `None` for no array, which an array of
    /// one element is not.
    pub elements: Option<u32>,
}

impl MemberShape {
    /// The values of its type it holds: its elements, or one.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.elements.unwrap_or(1)
    }
}
