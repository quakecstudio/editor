// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef, QCC_PR_DummyDef

//! Making a definition: its place in the list, its globals and, for a field, its entity fields.

use qc_sema::{AliasKind, AliasOf, DefId, DefKind, FieldExpansion, ModuleIndex};
use qc_types::Etype;

use super::value_type::ValueType;
use super::{Def, Program};
use crate::Internal;

/// The `_x`, `_y` and `_z` suffixes of a vector's components (QC-11.7).
pub(super) const COMPONENTS: [&str; 3] = ["_x", "_y", "_z"];

impl Program {
    /// FTEF-15.5, GMQ-16.2: the definition `id` held where `of` is, and a vector's components
    /// where its components are: a later body of a function `accumulate` marks names the first
    /// body's parameters by its own names (`QCC_PR_DummyDef(type->params[u].type,
    /// pr_parm_names[u], pr_scope, 0, arg, 0, true, GDF_PARAMETER)`).
    pub(crate) fn alias_parameter(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        of: DefId,
    ) -> Result<(), Internal> {
        let place = self.place(of).ok_or(Internal::Unallocated)?;
        self.alias_def(index, id, place)?;
        if self
            .def(place)
            .is_some_and(|def| def.ty.etype() == Etype::Vector)
        {
            for suffix in COMPONENTS {
                let (Some(own), Some(first)) =
                    (component(index, id, suffix), component(index, of, suffix))
                else {
                    return Err(Internal::NoDefinition);
                };
                let place = self.place(first).ok_or(Internal::Unallocated)?;
                self.alias_def(index, own, place)?;
            }
        }
        Ok(())
    }

    /// The allocating half of `PR_GetDef` (QC-21.2, QC-21.3, QC-11.7): makes definition `id` of
    /// `index` at the next free global offset if the compiler has not made it yet, and returns
    /// its place in the list.
    ///
    /// A vector takes the words of the `_x`, `_y` and `_z` definitions made after it, each the
    /// definition the semantic model resolved the component's name to, which may be an earlier
    /// one (QC-11.7). A field's global holds the entity field offset it takes; a vector field's
    /// components are fields of `type_floatfield` taking an offset each (QC-11.12, QC-21.3).
    pub(crate) fn get_def(&mut self, index: &ModuleIndex, id: DefId) -> Result<usize, Internal> {
        self.get_def_typed(index, id, None)
    }

    fn get_def_typed(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        ty: Option<ValueType>,
    ) -> Result<usize, Internal> {
        if let Some(place) = self.place(id) {
            return Ok(place);
        }
        if let Some(alias) = index.alias_of(id) {
            return self.attribute_alias(index, id, alias);
        }
        // FTEF-14.95: a declaration of a merged definition's name is that definition.
        if let Some(at) = index.merge_claim(id)
            && let Some(place) = self.claim(index, id, at)?
        {
            return Ok(place);
        }
        self.make_def(index, id, ty)
    }

    /// The definition `id`, made now at the next offsets: the allocating `PR_GetDef`.
    pub(super) fn make_def(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        ty: Option<ValueType>,
    ) -> Result<usize, Internal> {
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        // FTE-15.6: a typedef's or an enum's name stands for its type; a struct keeps its name,
        // by which its layout is found.
        let written = &definition.ty;
        let ty = ty.unwrap_or_else(|| {
            ValueType::Of(match index.alias(written) {
                Some(alias) if !index.struct_shape(written).is_some() => alias.clone(),
                _ => written.clone(),
            })
        });
        // FTEF-9.29: a class's data or virtual member is the entity field `CLASS::__mNAME`
        // (`QCC_PR_ParseEntClass`, `MEMBERFIELDNAME`), which names the entity field `NAME` when
        // one is defined (`d = QCC_PR_GetDef(NULL, parmname, ...); if (d) basicindex = 0;`).
        let class = definition
            .member_of
            .filter(|_| definition.kind == DefKind::Field)
            .and_then(|class| index.def(class));
        if let (Some(class), ValueType::Of(held)) = (class, &ty) {
            return self.member_field(index, id, &class.name, held.clone());
        }
        // FTE-21.9: a function's own definition takes the open block's offsets, a global the
        // globals' whatever block is open.
        let in_block = definition.owner.is_some() && self.locals.open.is_some();
        let count = index.array_len(id);
        // FTEF-31.15: a length prefix before the array's words, the index of its last word, or
        // of its last element for a vector array (`QCC_FinaliseDef`).
        if let Some(count) = count.filter(|_| index.has_length_prefix(id)) {
            let element = match ty.field_inner() {
                Some(inner) => inner.type_words(index),
                None => ty.type_words(index),
            };
            let last = if ty.etype() == Etype::Vector {
                count
            } else {
                element.checked_mul(count).ok_or(Internal::TooLarge)?
            };
            let last = last.checked_sub(1).ok_or(Internal::TooLarge)?;
            let at = if in_block {
                self.allocate(1)?
            } else {
                self.allocate_global(1)?
            };
            self.set_words(at, &[last])?;
        }
        let ofs = if in_block {
            self.next_offset()?
        } else {
            self.next_global()?
        };
        let place = self.store.defs().len();
        // FTEF-9.29: a nonvirtual or static member is the global `CLASS::NAME`.
        let name = match definition.member_of.and_then(|class| index.def(class)) {
            Some(class) => format!("{}::{}", class.name, definition.name),
            None => definition.name.clone(),
        };
        self.store.push(Def {
            name,
            ty: ty.clone(),
            ofs,
            scope: definition.owner,
            initialized: false,
            constant: index.is_constant(id),
            count,
            id: Some(id),
        });
        self.places.insert(id, place);
        // FTE-13.10: an array takes its elements' words in turn, a vector array's with no
        // component definitions; FTE-14.5: a struct takes its layout's words.
        if let Some(count) = count {
            // FTEF-31.33: an array of fields has a global for each word of each element, each
            // the offset of that word's field, the fields taken in turn.
            if let Some(inner) = ty.field_inner() {
                let words = inner
                    .type_words(index)
                    .checked_mul(count)
                    .ok_or(Internal::TooLarge)?;
                let ofs = self.allocate_global(words)?;
                let offsets: Vec<u32> = (0..words)
                    .map(|word| self.size_fields.saturating_add(word))
                    .collect();
                self.set_words(ofs, &offsets)?;
                self.size_fields = self
                    .size_fields
                    .checked_add(words)
                    .ok_or(Internal::TooLarge)?;
                return Ok(place);
            }
            let words = ty
                .type_words(index)
                .checked_mul(count)
                .ok_or(Internal::TooLarge)?;
            if in_block {
                self.allocate(words)?;
            } else {
                self.allocate_global(words)?;
            }
            return Ok(place);
        }
        if ty.etype() == Etype::Vector {
            for suffix in COMPONENTS {
                let component = component(index, id, suffix).ok_or(Internal::NoDefinition)?;
                self.get_def_typed(index, component, None)?;
            }
        } else {
            // FTEF-19.81: a field of a C scalar of two words has a word for each, as FTEQCC
            // sizes a field's global by what it holds.
            let held = ty
                .field_inner()
                .filter(|inner| inner.etype() != Etype::Vector)
                .map(|inner| inner.type_words(index));
            let words = held.unwrap_or_else(|| ty.type_words(index));
            if in_block {
                self.allocate(words)?;
            } else {
                self.allocate_global(words)?;
            }
        }
        if let Some(inner) = ty.field_inner() {
            // Each word of the global is the offset of the field's word.
            let held = if inner.etype() == Etype::Vector {
                1
            } else {
                inner.type_words(index)
            };
            let offsets: Vec<u32> = (0..held)
                .map(|word| self.size_fields.saturating_add(word))
                .collect();
            self.set_words(ofs, &offsets)?;
            if inner.etype() == Etype::Vector {
                for suffix in COMPONENTS {
                    let component = component(index, id, suffix).ok_or(Internal::NoDefinition)?;
                    self.get_def_typed(index, component, Some(ValueType::FloatField))?;
                }
            } else {
                self.size_fields = self
                    .size_fields
                    .checked_add(inner.type_words(index))
                    .ok_or(Internal::TooLarge)?;
            }
        }
        Ok(place)
    }

    /// FTEF-6.40: the fields of a `.union { ... };` or `.struct { ... };` with no name, each
    /// made at its word counted from the entity fields so far, and the entity fields after them
    /// past the furthest any reached (`*fieldofs = maxfield;`).
    pub(crate) fn expand_fields(
        &mut self,
        index: &ModuleIndex,
        expansion: &FieldExpansion,
    ) -> Result<(), Internal> {
        let start = self.size_fields;
        let mut end = start
            .checked_add(expansion.words)
            .ok_or(Internal::TooLarge)?;
        for field in &expansion.fields {
            self.size_fields = start.checked_add(field.word).ok_or(Internal::TooLarge)?;
            self.get_def(index, field.def)?;
            end = end.max(self.size_fields);
        }
        self.size_fields = end;
        Ok(())
    }

    /// FTEF-19.76: makes the field at `place` name the entity field the field at `other`
    /// names: its word becomes `other`'s, a vector field's components each their
    /// counterpart's, and the field space `get_def` allocated for it, when it was the last
    /// allocated, is given back, since FTEQCC allocates none for a field defined with a value.
    pub(crate) fn alias_field(
        &mut self,
        index: &ModuleIndex,
        place: usize,
        other: usize,
    ) -> Result<(), Internal> {
        let def = self.store.def(place).ok_or(Internal::NoDefinition)?;
        let inner = def.ty.field_inner().ok_or(Internal::Unsupported)?;
        let (own, id) = (self.word(def.ofs), def.id);
        let source = self.store.def(other).ok_or(Internal::NoDefinition)?;
        if source.ty != def.ty {
            return Err(Internal::Unsupported);
        }
        let (target, source_id) = (self.word(source.ofs), source.id);
        if inner.etype() == Etype::Vector {
            let (id, source_id) = id.zip(source_id).ok_or(Internal::NoDefinition)?;
            for suffix in COMPONENTS {
                let mine = component(index, id, suffix).ok_or(Internal::NoDefinition)?;
                let theirs = component(index, source_id, suffix).ok_or(Internal::NoDefinition)?;
                let (mine, theirs) = (self.get_def(index, mine)?, self.get_def(index, theirs)?);
                let word = self.word(self.def(theirs).ok_or(Internal::NoDefinition)?.ofs);
                self.initialise_words(mine, &[word])?;
            }
        }
        if own.checked_add(inner.type_words(index)) == Some(self.size_fields) {
            self.size_fields = own;
        }
        self.initialise_words(place, &[target])
    }

    /// FTE-15.9: the definition `id` as a name for the global of the definition at `at`, an
    /// enum item for the `IMMEDIATE` of its value: a record at that offset, allocating nothing,
    /// initialised and constant. Returns its place.
    pub(crate) fn alias_def(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        at: usize,
    ) -> Result<usize, Internal> {
        if let Some(place) = self.place(id) {
            return Ok(place);
        }
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        let shared = self.store.def(at).ok_or(Internal::NoDefinition)?;
        let (ty, ofs) = (shared.ty.clone(), shared.ofs);
        let place = self.store.defs().len();
        self.store.push(Def {
            name: definition.name.clone(),
            ty,
            ofs,
            scope: definition.owner,
            initialized: true,
            constant: true,
            count: None,
            id: Some(id),
        });
        self.places.insert(id, place);
        Ok(place)
    }

    /// The definition `id` that the attribute `alias` gives (FTEF-21.48, GMQ-16.6): under
    /// FTEQCC a definition of its own name and type at the words of what it names
    /// (`QCC_PR_DummyDef(type, name, ..., def, 0, true, gd_flags)`), under GMQCC what it names
    /// itself, which has no other definition (GMQ-16.6).
    fn attribute_alias(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        alias: AliasOf,
    ) -> Result<usize, Internal> {
        let target = self.get_def_typed(index, alias.target, None)?;
        if alias.kind == AliasKind::Name {
            self.places.insert(id, target);
            return Ok(target);
        }
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        let ofs = self
            .store
            .def(target)
            .ok_or(Internal::NoDefinition)?
            .ofs
            .checked_add(alias.word)
            .ok_or(Internal::TooLarge)?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: definition.name.clone(),
            ty: ValueType::Of(definition.ty.clone()),
            ofs,
            scope: definition.owner,
            initialized: true,
            constant: index.is_constant(id),
            count: None,
            id: Some(id),
        });
        self.places.insert(id, place);
        Ok(place)
    }

    /// Makes a definition the compiler generates, `name` of type `ty` in the next `words`
    /// globals, that the program names nowhere: an array's getter (FTE-13.8) or its index
    /// parameter.
    pub(crate) fn generated(
        &mut self,
        name: &str,
        ty: ValueType,
        words: u32,
    ) -> Result<usize, Internal> {
        let ofs = self.allocate_global(words)?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: name.to_owned(),
            ty,
            ofs,
            scope: None,
            initialized: false,
            constant: false,
            count: None,
            id: None,
        });
        Ok(place)
    }

    /// [`Program::generated`] of an array of `count` elements of `ty`, FTEQCC's `__va_list`
    /// (FTE-18.6).
    pub(crate) fn generated_array(
        &mut self,
        name: &str,
        ty: ValueType,
        count: u32,
    ) -> Result<usize, Internal> {
        let words = ty.words().checked_mul(count).ok_or(Internal::TooLarge)?;
        let place = self.generated(name, ty, words)?;
        self.store
            .update(place, |def| def.count = Some(count))
            .ok_or(Internal::NoDefinition)?;
        Ok(place)
    }
}

/// The component `suffix` of vector definition `vector`: the one the semantic model made with
/// the vector, at its name and in its function (QC-11.7); else the first with that name that
/// is a global or belongs to the same function (QC-12.2).
pub(crate) fn component(index: &ModuleIndex, vector: DefId, suffix: &str) -> Option<DefId> {
    let base = index.def(vector)?;
    let name = format!("{}{suffix}", base.name);
    let named = |d: &&qc_sema::Definition| d.name == name && d.member_of.is_none();
    // QC-11.7: the components are made at the vector's name, so a local vector's are its own,
    // not a global's of the same names, such as a field `velocity`'s `velocity_z`.
    let made_with = index
        .definitions()
        .find(|(_, d)| named(d) && d.location == base.location && d.owner == base.owner);
    made_with
        .or_else(|| {
            index
                .definitions()
                .find(|(_, d)| named(d) && (d.owner.is_none() || d.owner == base.owner))
        })
        .map(|(id, _)| id)
}
