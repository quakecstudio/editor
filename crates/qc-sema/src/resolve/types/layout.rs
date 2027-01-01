// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ParseStruct
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_NewType

//! The size of a type as FTEQCC lays it out (FTEF-6.13): a basic type's words from `type_size`,
//! the 8- and 16-bit integers' bits, and a struct's or union's members placed bit by bit with
//! their alignment, bitfields packed.

use crate::resolve::resolver::Resolver;
use qc_progs::Op;
use qc_syntax::c_scalar::CScalar;

use crate::check::etype::Etype;
use crate::lower::{ArrayDim, LiteralValue, StructMember, StructOrigin};
use crate::resolve::InitialValue;
use crate::resolve::MAX_CLASS_DEPTH;
use crate::resolve::MemberShape;
use crate::resolve::RecordShape;
use crate::resolve::Scalar;
use crate::resolve::ShapeKind;
use crate::resolve::StructShape;
use crate::symbol::DefId;
use crate::tree::Context;
use crate::ty::Type;

/// The bits of a word.
const WORD_BITS: u32 = 32;
/// The bits of a word's offset within it, `31`.
const WORD_MASK: u32 = 31;
/// The shift from bits to words, `>>5`.
const WORD_SHIFT: u32 = 5;

/// A type's size, `type->size`, `type->bits` and `type->align`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The words it takes, `size`.
    pub(crate) words: u32,
    /// Its bits when it is narrower than its words or not word-aligned, `bits`; 0 otherwise.
    pub(crate) bits: u32,
    /// Its alignment in bits, `align`.
    pub(crate) align: u32,
}

impl Layout {
    /// A type of `words` words, word-aligned (`QCC_PR_NewType`).
    const fn words(words: u32) -> Self {
        Self {
            words,
            bits: 0,
            align: WORD_BITS,
        }
    }

    /// An integer of `bits` bits in a word, aligned to its bits (`type_sint8` and the like).
    const fn narrow(bits: u32) -> Self {
        Self {
            words: 1,
            bits,
            align: bits,
        }
    }
}

/// `x` rounded up to a multiple of `to`, a power of two.
fn align_up(x: u32, to: u32) -> u32 {
    let mask = to.wrapping_sub(1);
    x.wrapping_add(mask) & !mask
}

impl Resolver<'_> {
    /// The layout of `ty`, `None` for a type whose size the model does not follow: one it does
    /// not know, a struct with no body, or one whose array sizes or bitfield widths are no
    /// literals.
    pub(in crate::resolve) fn layout(&self, ty: &Type) -> Option<Layout> {
        self.layout_at(ty, MAX_CLASS_DEPTH)
    }

    fn layout_at(&self, ty: &Type, depth: usize) -> Option<Layout> {
        let depth = depth.checked_sub(1)?;
        let ty = self.resolved(ty);
        match ty.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => return Some(Layout::narrow(8)),
            Some(CScalar::Int16 | CScalar::Uint16) => return Some(Layout::narrow(16)),
            _ => {}
        }
        let shape = self.shape(&ty)?;
        let words = match shape.etype {
            Etype::Vector | Etype::Variant => 3,
            Etype::Int64 | Etype::Uint64 | Etype::Double => 2,
            Etype::Struct | Etype::Union => return self.struct_layout(&ty, depth),
            Etype::Enum => {
                return match shape.holds? {
                    Etype::Vector | Etype::Variant => Some(Layout::words(3)),
                    Etype::Int64 | Etype::Uint64 | Etype::Double => Some(Layout::words(2)),
                    _ => Some(Layout::words(1)),
                };
            }
            Etype::Void
            | Etype::String
            | Etype::Float
            | Etype::Entity
            | Etype::Field
            | Etype::Function
            | Etype::Pointer
            | Etype::Integer
            | Etype::Uint
            | Etype::Boolean => 1,
        };
        Some(Layout::words(words))
    }

    /// `QCC_PR_ParseStruct`'s layout of the struct or union `ty`: the parent's words first;
    /// each member that is no `static` and no member of the parent again placed in turn, a
    /// struct's after the last, aligned to its type (a bitfield only where it would cross its
    /// alignment, any other to a word), a union's all at 0; then the tail padded to the largest
    /// alignment.
    fn struct_layout(&self, ty: &Type, depth: usize) -> Option<Layout> {
        self.struct_placement(ty, depth).map(|(layout, _)| layout)
    }

    /// [`Self::struct_layout`], and where each of the struct's own members starts, in bits
    /// from the struct's start, in the order of its members: `None` for one that is `static` or
    /// a member of the parent again, which takes no place.
    pub(in crate::resolve) fn struct_placement(
        &self,
        ty: &Type,
        depth: usize,
    ) -> Option<(Layout, Vec<Option<u32>>)> {
        let Type::Named(name) = ty else {
            return None;
        };
        let key = self.type_key(self.struct_type_name(name)?);
        let def = self.types.struct_defs.get(&key)?;
        if !def.defined {
            return None;
        }
        let parent = match &def.parent {
            Some(parent) => self.layout_at(&Type::Named(parent.as_str().into()), depth)?,
            None => Layout::words(0),
        };
        let mut own = Vec::with_capacity(def.members.len());
        // `unsigned int bitsize`, whose arithmetic wraps as C's does (FTEF-6.27).
        let mut bitsize = parent.words.wrapping_mul(WORD_BITS);
        let mut bitalign = 0;
        for member in &def.members {
            if member.is_static
                || def
                    .parent
                    .as_ref()
                    .is_some_and(|p| self.parent_has_member(p, member))
            {
                own.push(None);
                continue;
            }
            let layout = self.member_layout(member, depth)?;
            let count = member.elements()?;
            bitalign = if layout.align == 0 {
                WORD_BITS
            } else {
                bitalign.max(layout.align)
            };
            let span = if layout.bits == 0 {
                WORD_BITS.wrapping_mul(layout.words).wrapping_mul(count)
            } else {
                layout.bits.wrapping_mul(count)
            };
            if def.union {
                own.push(Some(parent.words.wrapping_mul(WORD_BITS)));
                bitsize = bitsize.max(span);
                continue;
            }
            if layout.bits == 0 {
                bitsize = align_up(bitsize, WORD_BITS);
            } else if member.bits.is_some() && layout.bits < layout.align {
                // A bitfield is realigned only where it would cross its parent's alignment.
                let within = bitsize & layout.align.checked_sub(1)?;
                if within.wrapping_add(layout.bits) > layout.align {
                    bitsize = align_up(bitsize, layout.align);
                }
            } else {
                bitsize = align_up(bitsize, layout.align);
            }
            own.push(Some(bitsize));
            bitsize = bitsize.wrapping_add(span);
        }
        if bitalign != 0 {
            bitsize = align_up(bitsize, bitalign);
        }
        let layout = Layout {
            words: bitsize.wrapping_add(WORD_MASK) >> WORD_SHIFT,
            bits: if bitalign & WORD_MASK == 0 {
                0
            } else {
                bitsize
            },
            align: bitalign,
        };
        Some((layout, own))
    }

    /// A member's type's layout, a bitfield's `ev_bitfld` of its width: the size and alignment
    /// of its integer, an `int` or `unsigned` wider than 32 bits made 64 bits.
    fn member_layout(&self, member: &StructMember, depth: usize) -> Option<Layout> {
        let layout = self.layout_at(&member.ty, depth)?;
        let Some(width) = member.bits else {
            return Some(layout);
        };
        let bits = width?;
        // `if (bits > 32 && ...)` of the signed `int bits`.
        let words = if i32::from_le_bytes(bits.to_le_bytes()) > 32 && layout.words == 1 {
            2
        } else {
            layout.words
        };
        Some(Layout {
            words,
            bits,
            align: layout.align,
        })
    }

    /// Records in the index each array definition's elements and the layout of each struct
    /// type a definition, a function's return or parameter, or a member is written with, for a
    /// compiler to allocate and address them (FTEF-19.8, FTEF-6.13).
    pub(in crate::resolve) fn record_shapes(&mut self) {
        let mut pending = Vec::new();
        for (i, def) in self.index.defs.iter().enumerate() {
            match self.defs.facts.get(i).and_then(|f| f.array) {
                Some(ArrayDim::Sized(count)) => {
                    self.index.arrays.insert(DefId::new(i), count);
                    // FTEF-31.15: `def->arraylengthprefix = !rootsymbol && !def->localscope &&
                    // QCC_OPCodeValid(&pr_opcodes[OP_FETCH_GBL_F])`, `localscope` read before it
                    // is set, so a local array has one too; a class's member field has a root
                    // symbol.
                    let marks = self
                        .source(def.location.file)
                        .map_or(&[][..], |source| source.targets);
                    if def.member_of.is_none()
                        && Context::mark_at(marks, def.location.span.start).valid(Op::FetchGblF)
                    {
                        self.index.length_prefixed.insert(DefId::new(i));
                    }
                }
                Some(ArrayDim::Unsized | ArrayDim::Unknown) => {
                    self.index.unsized_arrays.insert(DefId::new(i));
                }
                None => {}
            }
            if self.defs.facts.get(i).is_some_and(|f| f.constant) {
                self.index.constants.insert(DefId::new(i));
            }
            if self.defs.facts.get(i).is_some_and(|f| f.saved) {
                self.index.saved.insert(DefId::new(i));
            }
            pending.push(def.ty.clone());
            // A pointer's target, which `->` reads members of (FTEF-4.1), and a field's struct,
            // whose words the field takes (FTEF-6.39).
            if let Type::Pointer(target) | Type::Field(target) = &def.ty {
                pending.push(target.as_ref().clone());
            }
            // A function's return and parameters, which a call passes by their words, whether or
            // not any definition is of their type.
            if let Type::Function(function) = self.resolved(&def.ty) {
                pending.push(function.ret.clone());
                pending.extend(function.params.iter().cloned());
            }
        }
        for (id, constant) in &self.enums.integer_items {
            if let Some(value) = constant.initial_value() {
                self.index.initial_values.entry(*id).or_insert(value);
            }
        }
        for (id, literal) in &self.defs.literals {
            if let LiteralValue::Float(bits) = literal {
                self.index
                    .initial_values
                    .entry(*id)
                    .or_insert_with(|| InitialValue::new(vec![*bits]));
            }
        }
        let named: Vec<Type> = self.index.defs.iter().map(|d| d.ty.clone()).collect();
        let mut written = named.clone();
        // FTEF-10.7: an accessor member's type, the type its setter stores and its index's,
        // which a compiler makes a value of to call its functions.
        written.extend(self.types.accessors.values().flat_map(|facts| {
            [facts.ty.clone(), facts.set_ty.clone()]
                .into_iter()
                .chain(facts.indexer.clone())
        }));
        // The scalars an immediate a statement names may be of, whatever the program defines.
        written.extend(
            [
                CScalar::Integer,
                CScalar::Uint,
                CScalar::Int64,
                CScalar::Uint64,
                CScalar::Double,
            ]
            .map(|scalar| Type::Named(scalar.name().into())),
        );
        for ty in &named {
            self.record_alias(ty);
        }
        while let Some(ty) = pending.pop() {
            if self.index.structs.contains_key(&ty) {
                continue;
            }
            let Some(shape) = self.struct_shape(&ty, MAX_CLASS_DEPTH) else {
                continue;
            };
            // A member's typedef is read through as a definition's is (FTEF-6.33), and its
            // pointer's target and field's struct are laid out as a definition's are.
            for member in &shape.members {
                self.record_alias(&member.ty);
                if let Type::Pointer(target) | Type::Field(target) = &member.ty {
                    pending.push(target.as_ref().clone());
                }
            }
            pending.extend(shape.members.iter().map(|m| m.ty.clone()));
            written.extend(shape.members.iter().map(|m| m.ty.clone()));
            // A value is typed by the struct a typedef stands for, which has its layout.
            self.record_alias(&ty);
            if let Some(alias) = self.index.aliases.get(&ty).cloned() {
                self.index
                    .structs
                    .entry(alias)
                    .or_insert_with(|| shape.clone());
            }
            self.index.structs.insert(ty, shape);
        }
        // FTEF-19.81: each C scalar a definition, a field, a pointer's target, a function's
        // return and parameters or a struct's member is written with.
        while let Some(ty) = written.pop() {
            match &ty {
                Type::Field(inner) | Type::Pointer(inner) => written.push(inner.as_ref().clone()),
                Type::Function(function) => {
                    written.push(function.ret.clone());
                    written.extend(function.params.iter().cloned());
                }
                Type::Named(_) => {
                    if !self.index.etypes.contains_key(&ty)
                        && let Some(shape) = self.shape(&ty)
                    {
                        self.index.etypes.insert(ty.clone(), shape.etype);
                    }
                    if !self.index.scalars.contains_key(&ty)
                        && let Some(scalar) = self.scalar_of(&ty)
                    {
                        // Under the type it stands for too, which a typedef's or an enum's
                        // definitions may be asked by.
                        self.index.scalars.insert(self.resolved(&ty), scalar);
                        self.index.scalars.insert(ty.clone(), scalar);
                    }
                    if !self.index.records.contains_key(&ty)
                        && let Some(shape) = self.record_of(&ty)
                    {
                        self.index.records.insert(self.resolved(&ty), shape);
                        self.index.records.insert(ty, shape);
                    }
                }
                Type::Simple(_) | Type::Unknown => {}
            }
        }
    }

    /// Keeps the type the named type `ty` stands for, a typedef's or an enum's base, for
    /// [`ModuleIndex::alias`](crate::ModuleIndex::alias).
    fn record_alias(&mut self, ty: &Type) {
        // FTEF-19.92: a field of a typedef of a basic or a function type is a field of that
        // type, as FTEQCC's field type holds the type the typedef names; the typedef the field
        // holds stands for its type as a definition's does.
        if let Type::Field(inner) = ty {
            self.record_alias(inner);
            if let base @ (Type::Simple(_) | Type::Function(_)) = self.resolved(inner)
                && base != **inner
            {
                self.index
                    .aliases
                    .insert(ty.clone(), Type::Field(base.into()));
            }
            return;
        }
        let Type::Named(name) = ty else {
            return;
        };
        let base = match (
            self.named(&self.enums.strict, name),
            self.named(&self.enums.types, name),
        ) {
            (Some(base), _) | (None, Some(base)) => base.clone(),
            (None, None) => self.resolved(ty),
        };
        if base != *ty {
            self.index.aliases.insert(ty.clone(), base);
        }
    }

    /// The basic type of `ty` when it is one of C's scalars of a word or more, through a
    /// typedef and an enum's base.
    fn scalar_etype(&self, ty: &Type) -> Option<Etype> {
        let resolved = self.resolved(ty);
        // An integer narrower than a word is a bitfield's type, which no record numbers so.
        if resolved.is_narrow_integer() {
            return None;
        }
        let shape = self.shape(&resolved)?;
        let etype = match shape.etype {
            Etype::Enum => shape.holds?,
            other => other,
        };
        etype.scalar_number().map(|_| etype)
    }

    /// What a definition of `ty` is in a progs when `ty` is one of C's scalars of a word or
    /// more: its words and which scalar it is.
    fn scalar_of(&self, ty: &Type) -> Option<Scalar> {
        let kind = match self.scalar_etype(ty)? {
            Etype::Integer => CScalar::Integer,
            Etype::Uint => CScalar::Uint,
            Etype::Int64 => CScalar::Int64,
            Etype::Uint64 => CScalar::Uint64,
            Etype::Double => CScalar::Double,
            _ => return None,
        };
        Some(Scalar {
            words: self.layout(ty)?.words,
            kind,
        })
    }

    /// What a definition of the named type `ty` is in a progs when its record is not its
    /// basic type's alone: an accessor is `ev_accessor` of its base's words (FTEF-10.15); an
    /// integer narrower than a word `ev_bitfld`, a truth value `ev_boolean` and a `__variant`
    /// `ev_variant` (FTEF-19.84); a C scalar of a word or more its own number (FTEF-19.81); a
    /// class an entity (FTEF-9.25).
    pub(in crate::resolve) fn record_of(&self, ty: &Type) -> Option<RecordShape> {
        let resolved = self.resolved(ty);
        let scalar = resolved.fteqcc_scalar();
        let narrow = resolved.is_narrow_integer();
        // A class itself, not a pointer to one, which `type_name` would look through.
        let class = matches!(&resolved, Type::Named(name)
            if self.named(&self.classes.names, name).is_some());
        let number = if self.is_accessor_type(ty) {
            Etype::ACCESSOR_NUMBER
        } else if narrow {
            Etype::BITFLD_NUMBER
        } else if matches!(scalar, Some(CScalar::Bool | CScalar::BFloat)) {
            Etype::BOOLEAN_NUMBER
        } else if class {
            // A class is an entity type (FTEF-9.14).
            Etype::Entity.number()?
        } else if self.shape(&resolved)?.etype == Etype::Variant {
            Etype::VARIANT_NUMBER
        } else {
            self.scalar_etype(ty)?.scalar_number()?
        };
        Some(RecordShape {
            words: self.layout(ty)?.words,
            number,
        })
    }

    /// The members of the struct or union `ty` names, its parent's first, as its braces walk
    /// them (`type->params`, FTE-14.10), when each starts at a word and the model lays the type
    /// out: `None` for one with a bitfield, an 8- or 16-bit integer or an unnamed member, which
    /// no word places.
    pub(in crate::resolve) fn members(&self, ty: &Type) -> Option<Vec<MemberShape>> {
        let shape = self.struct_shape(ty, MAX_CLASS_DEPTH)?;
        shape.placed().then_some(shape.members)
    }

    /// How many members the struct or union `ty` names declares, its parent's with them, a
    /// `static` one, a global, left out.
    fn declared_members(&self, ty: &Type, depth: usize) -> Option<usize> {
        let depth = depth.checked_sub(1)?;
        let Type::Named(name) = self.resolved(ty) else {
            return None;
        };
        let def = self
            .types
            .struct_defs
            .get(&self.type_key(self.struct_type_name(&name)?))?;
        let parent = match &def.parent {
            Some(parent) => self.declared_members(&Type::Named(parent.as_str().into()), depth)?,
            None => 0,
        };
        let own = def
            .members
            .iter()
            .filter(|member| !member.is_static)
            .count();
        parent.checked_add(own)
    }

    /// The layout of the struct or union `ty` names, when the model lays it out.
    fn struct_shape(&self, ty: &Type, depth: usize) -> Option<StructShape> {
        let depth = depth.checked_sub(1)?;
        let resolved = self.resolved(ty);
        let Type::Named(name) = &resolved else {
            return None;
        };
        let def = self
            .types
            .struct_defs
            .get(&self.type_key(self.struct_type_name(name)?))?;
        let layout = self.layout(&resolved)?;
        let (mut members, mut packed, mut reached) = match &def.parent {
            Some(parent) => {
                let parent = self.struct_shape(&Type::Named(parent.as_str().into()), depth)?;
                (parent.members, parent.packed, parent.reached)
            }
            None => (Vec::new(), Vec::new(), Vec::new()),
        };
        let (_, own) = self.struct_placement(&resolved, depth)?;
        for (member, position) in def.members.iter().zip(own) {
            if member.is_static || member.bits.is_some() {
                continue;
            }
            // FTEF-6.42: an anonymous struct or union member is placed as any, its members
            // named after the struct's (`"%s.%s"` of an empty name).
            let Some(position) = position else {
                continue;
            };
            if position & WORD_MASK != 0 {
                continue;
            }
            let word = position >> WORD_SHIFT;
            // FTEF-6.38: an anonymous member's members are reached as the struct's own.
            if member.name.is_empty()
                && member.array.is_empty()
                && let Some(inner) = self.struct_shape(&member.ty, depth)
            {
                let at = |inner: MemberShape| MemberShape {
                    word: inner.word.saturating_add(word),
                    ..inner
                };
                reached.extend(
                    inner
                        .members
                        .into_iter()
                        .chain(inner.packed)
                        .chain(inner.reached)
                        .map(at),
                );
            }
            let shape = MemberShape {
                name: member.name.clone(),
                ty: member.ty.clone(),
                word,
                elements: if member.array.is_empty() {
                    None
                } else {
                    Some(member.elements()?)
                },
            };
            // FTEF-6.54: a struct of 8- and 16-bit integers is reached at its word, a narrow
            // integer by its bits.
            if self.layout(&member.ty)?.bits == 0 {
                members.push(shape);
            } else if self.struct_shape(&member.ty, depth).is_some() {
                packed.push(shape);
            }
        }
        // FTEF-24.7: a union with a tag is made `ev_struct`, so only one with none is a union.
        let kind = match (def.origin, def.union && def.name.is_empty()) {
            (StructOrigin::ArrayType, _) => ShapeKind::ArrayType,
            (StructOrigin::Written, true) => ShapeKind::Union,
            (StructOrigin::Written, false) => ShapeKind::Struct,
        };
        Some(StructShape {
            words: layout.words,
            bits: layout.bits,
            align: layout.align,
            kind,
            members,
            packed,
            reached,
            declared: self.declared_members(ty, depth.saturating_add(1)),
        })
    }
}
