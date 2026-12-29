// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ParseEntClass
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_FinishFieldDef

//! The entity fields of a class's members, which are taken from pools the classes share.

use qc_sema::{DefId, FileId, ModuleIndex, Type};

use super::define::{COMPONENTS, component};
use super::value_type::ValueType;
use super::{Def, Program};
use crate::Internal;
use crate::pools::{Made, Pool, Pools, Slot};

/// FTEQCC's `MEMBERFIELDNAME`, `"__m%s"`: what a class member's entity field is named after its
/// class's `CLASS::`, `CLASS::__mNAME` (FTEF-9.29).
const MEMBER_FIELD_PREFIX: &str = "__m";

/// The entity fields the classes' members have taken so far.
#[derive(Debug, Default)]
pub(crate) struct ClassFields {
    /// Where each class's member is held (FTEF-9.29), once a member is asked for.
    pub(super) pools: Option<Pools>,
    /// The first global of each pool of [`ClassFields::pools`], once it is taken.
    pub(super) bases: Vec<Option<u32>>,
    /// How many of the members of [`ClassFields::pools`], in declaration order, have their fields.
    pub(super) made: usize,
}

impl Program {
    /// FTEF-9.29: the member `id` of the class `class`, holding `held`, as the entity
    /// field `CLASS::__mNAME`, held where [`Pools`] lays it: in the field of a member a class
    /// above has, in the entity field `NAME`, or in its basic type's pool.
    pub(super) fn member_field(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        class: &str,
        held: Type,
    ) -> Result<usize, Internal> {
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        let name = format!("{class}::{MEMBER_FIELD_PREFIX}{}", definition.name);
        if definition.generated {
            return self.member_component(index, id, name);
        }
        let slot = self.pools(index)?.slot(id).cloned();
        let ofs = match slot.ok_or(Internal::NoDefinition)? {
            // A member a class above has is that member's field (`basicindex = pp[i].ofs;
            // found = true;`), for which FTEQCC makes no definition.
            Slot::Member(member) => {
                let place = self.get_def(index, member)?;
                self.places.insert(id, place);
                return Ok(place);
            }
            // `QCC_PR_DummyDef(fieldtype, membername, pr_scope, arraysize, d, basicindex, ...)`
            // with the entity field as `d`: the member is the field's own global.
            Slot::EntityField(field) => {
                let place = self.get_def(index, field)?;
                self.store.def(place).ok_or(Internal::NoDefinition)?.ofs
            }
            Slot::Unsupported => return Err(Internal::Unsupported),
            Slot::Pooled { pool, word, grown } => {
                let base = self.pool_base(index, pool)?;
                let made = self.pools(index)?.pools.get(pool).cloned();
                let made = made.ok_or(Internal::NoDefinition)?;
                // `QCC_PR_DummyDef(d->type, membername, d->scope, 0, d, d->arraysize, true,
                // GDF_CONST)`: each element the pool grew by, `::TYPE[N]`.
                for element in grown {
                    let ofs = element
                        .checked_mul(made.element_words)
                        .and_then(|words| words.checked_add(base))
                        .ok_or(Internal::TooLarge)?;
                    self.store.push(Def {
                        name: format!("::{}[{element}]", made.name),
                        ty: ValueType::Of(Type::Field(made.element.clone().into())),
                        ofs,
                        scope: None,
                        initialized: false,
                        constant: true,
                        count: None,
                        id: None,
                    });
                }
                base.checked_add(word).ok_or(Internal::TooLarge)?
            }
        };
        // FTEF-9.25: the field is a constant, which the field table lists, unless the member
        // is given 0 (`(isnull?0:GDF_CONST)`): a member with a value that is no function's
        // body.
        let bodied = index
            .virtual_function(id)
            .and_then(|function| index.def(function))
            .is_some_and(|function| function.initialized);
        let null = definition.initialized && !bodied;
        let place = self.store.defs().len();
        self.store.push(Def {
            name,
            ty: ValueType::Of(Type::Field(held.into())),
            ofs,
            scope: None,
            initialized: false,
            constant: !null,
            // FTEF-31.33: an array of fields has a global for each word of each element, the
            // offset of that word's field.
            count: index.array_len(id),
            id: Some(id),
        });
        self.places.insert(id, place);
        Ok(place)
    }

    /// QC-11.12: the component `id` of a class's vector member, named `name`: the float field
    /// at the vector's field and its word, `_x`, `_y` or `_z`, in the vector's own globals; the
    /// component of the member a class above has where the vector is that member's.
    fn member_component(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        name: String,
    ) -> Result<usize, Internal> {
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        let pools = self.pools(index)?;
        let (vector, word, suffix) = COMPONENTS
            .iter()
            .zip(0_u32..)
            .find_map(|(suffix, word)| {
                let vector = definition.name.strip_suffix(suffix)?;
                let vector = pools.member(definition.member_of?, vector, Made::Declared)?;
                Some((vector, word, *suffix))
            })
            .ok_or(Internal::NoDefinition)?;
        let ofs = match pools.slot(vector).cloned() {
            Some(Slot::Member(above)) => {
                let above = index.def(above).ok_or(Internal::NoDefinition)?;
                let component = above.member_of.and_then(|class| {
                    pools.member(class, &format!("{}{suffix}", above.name), Made::Component)
                });
                let place = self.get_def(index, component.ok_or(Internal::NoDefinition)?)?;
                self.places.insert(id, place);
                return Ok(place);
            }
            // The entity field's own component's global.
            Some(Slot::EntityField(field)) => {
                let component = component(index, field, suffix).ok_or(Internal::NoDefinition)?;
                let place = self.get_def(index, component)?;
                self.store.def(place).ok_or(Internal::NoDefinition)?.ofs
            }
            Some(Slot::Unsupported) => return Err(Internal::Unsupported),
            Some(Slot::Pooled { .. }) | None => {
                let place = self.get_def(index, vector)?;
                self.store
                    .def(place)
                    .ok_or(Internal::NoDefinition)?
                    .ofs
                    .checked_add(word)
                    .ok_or(Internal::TooLarge)?
            }
        };
        let place = self.store.defs().len();
        self.store.push(Def {
            name,
            ty: ValueType::FloatField,
            ofs,
            scope: None,
            initialized: false,
            // FTEF-9.25: as its vector, which a member given 0 is no constant.
            constant: !index.def(vector).is_some_and(|d| d.initialized),
            count: None,
            id: Some(id),
        });
        self.places.insert(id, place);
        Ok(place)
    }

    /// The layout of the module's classes, made when it is first asked for.
    pub(super) fn pools(&mut self, index: &ModuleIndex) -> Result<&Pools, Internal> {
        if self.class_fields.pools.is_none() {
            let pools = Pools::of(index)?;
            self.class_fields.bases = vec![None; pools.pools.len()];
            self.class_fields.pools = Some(pools);
        }
        self.class_fields
            .pools
            .as_ref()
            .ok_or(Internal::NoDefinition)
    }

    /// The first global of the pool `pool`, whose globals are taken when it is first asked
    /// for: one for each of its fields, which hold no offset until
    /// [`Program::number_class_fields`].
    fn pool_base(&mut self, index: &ModuleIndex, pool: usize) -> Result<u32, Internal> {
        if let Some(base) = self.class_fields.bases.get(pool).copied().flatten() {
            return Ok(base);
        }
        let words = self.pools(index)?.pools.get(pool).and_then(Pool::words);
        let base = self.allocate_global(words.ok_or(Internal::TooLarge)?)?;
        *self
            .class_fields
            .bases
            .get_mut(pool)
            .ok_or(Internal::NoDefinition)? = Some(base);
        Ok(base)
    }

    /// FTEF-9.29: makes the field of each class member declared in `file` before `end`, and of
    /// a vector member's components, as FTEQCC makes them where the class is declared, named
    /// in a body or not.
    pub(crate) fn make_class_fields(
        &mut self,
        index: &ModuleIndex,
        file: FileId,
        end: usize,
    ) -> Result<(), Internal> {
        loop {
            let made = self.class_fields.made;
            let next = self.pools(index)?.members.get(made).copied();
            let Some(id) = next else {
                return Ok(());
            };
            let definition = index.def(id).ok_or(Internal::NoDefinition)?;
            let at = definition.location;
            if (at.file, at.span.start) >= (file, end) {
                return Ok(());
            }
            self.class_fields.made = self.class_fields.made.saturating_add(1);
            self.get_def(index, id)?;
            if index.array_len(id).is_some() {
                continue;
            }
            let Some(class) = definition.member_of else {
                continue;
            };
            for suffix in COMPONENTS {
                let name = format!("{}{suffix}", definition.name);
                if let Some(component) = self.pools(index)?.member(class, &name, Made::Component) {
                    self.get_def(index, component)?;
                }
            }
        }
    }

    /// FTEF-9.29: gives each pool's fields their offsets, after every other field's, pool by
    /// pool in the order FTEQCC makes them (`QCC_PR_FinishFieldDef`: `d->symboldata[i]._int =
    /// pr.size_fields++;`).
    pub(crate) fn number_class_fields(&mut self) -> Result<(), Internal> {
        let Some(pools) = &self.class_fields.pools else {
            return Ok(());
        };
        let sizes: Vec<Option<u32>> = pools.pools.iter().map(Pool::words).collect();
        for (words, base) in sizes.into_iter().zip(self.class_fields.bases.clone()) {
            let (words, base) = words.zip(base).ok_or(Internal::NoDefinition)?;
            for word in 0..words {
                let ofs = base.checked_add(word).ok_or(Internal::TooLarge)?;
                self.set_words(ofs, &[self.size_fields])?;
                self.size_fields = self.size_fields.checked_add(1).ok_or(Internal::TooLarge)?;
            }
        }
        Ok(())
    }
}
