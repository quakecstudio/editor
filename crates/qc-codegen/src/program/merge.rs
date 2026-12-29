// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_ImportProgs, QCC_MergeStrings, QCC_MergeFunctions, QCC_MergeStatements16, QCC_MergeGlobalDefs16, QCC_MergeUnstrip

//! The program a `#merge` starts from (FTEF-14.93): the merged progs's strings, functions,
//! statements, globals and fields, with its definitions, which a declaration claims
//! (FTEF-14.95).

use std::collections::HashMap;
use std::rc::Rc;

use qc_progs::Statement;
use qc_sema::{
    DefId, MergedPart, MergedPlace, MergedProgs, MergedType, ModuleIndex, SimpleType, Type,
};
use qc_types::{DefType, Etype};

use super::{Def, Program, ValueType};
use crate::Internal;

/// The name FTEQCC registers `ev_integer` with.
pub(super) const INTEGER: &str = "__int32";
/// The name FTEQCC registers `ev_variant` with.
const VARIANT: &str = "__variant";

/// A merged definition no declaration has claimed: the type and the saving its record keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Assumed {
    /// The type FTEQCC assumes for it.
    pub(crate) ty: MergedType,
    /// Whether the progs saves it.
    pub(crate) saved: bool,
    /// Whether it is a definition of the progs or a merged vector's component.
    pub(crate) part: MergedPart,
}

/// What a `#merge` started the program from, and what the declarations have claimed of it.
#[derive(Debug, Default)]
pub(crate) struct Merged {
    /// The progs a `#merge` started the program from (FTEF-14.93).
    pub(super) progs: Option<Rc<MergedProgs>>,
    /// Where in [`Program::defs`] each merged definition at an offset is, by its place in the
    /// merged progs's definitions (FTEF-14.95).
    pub(super) places: HashMap<usize, usize>,
    /// The merged definitions no declaration has claimed, by their place in [`Program::defs`],
    /// whose records keep the merged type (FTEF-14.95).
    pub(crate) assumed: HashMap<usize, Assumed>,
}

impl Program {
    /// `QCC_ImportProgs`'s tables (FTEF-14.93): the strings (`QCC_MergeStrings`), the functions
    /// (`QCC_MergeFunctions`), the fields' count, the statements with a `DONE` after them
    /// (`QCC_MergeStatements16`) and the globals, each merged definition at its offset
    /// (`QCC_MergeGlobalDefs16`); a function `QCC_MergeUnstrip` names takes a global only when a
    /// declaration claims it.
    ///
    /// # Errors
    ///
    /// [`Internal::TooLarge`] when the fields' count is negative.
    pub(crate) fn merge(&mut self, merged: &Rc<MergedProgs>) -> Result<(), Internal> {
        let progs = &merged.progs;
        self.functions.clone_from(&progs.functions);
        self.size_fields = u32::try_from(progs.entityfields).map_err(|_| Internal::TooLarge)?;
        self.statements.clone_from(&progs.statements);
        self.statements.push(Statement::default());
        self.origins = vec![None; self.statements.len()];
        self.store.replace(
            progs.globals.iter().map(|slot| slot.bits()).collect(),
            progs.strings.clone(),
        );
        for (at, def) in merged.defs.iter().enumerate() {
            let MergedPlace::At(ofs) = def.place else {
                continue;
            };
            let place = self.store.push(Def {
                name: def.name.clone(),
                ty: ValueType::Of(def.ty.assumed_type()),
                ofs,
                scope: None,
                initialized: true,
                constant: matches!(def.ty, MergedType::FieldOf(_)),
                count: None,
                id: None,
            });
            self.merged.places.insert(at, place);
            self.merged.assumed.insert(
                place,
                Assumed {
                    ty: def.ty,
                    saved: def.saved,
                    part: def.part,
                },
            );
        }
        self.merged.progs = Some(Rc::clone(merged));
        Ok(())
    }

    /// The definition `id` that claims the merged definition at `at` of its progs's
    /// (FTEF-14.95): the merged definition, given the declaration's type and constness; or, for
    /// a function `QCC_MergeUnstrip` names, a new global holding its number. `None` when the
    /// claim names no merged definition, which the caller makes as any other.
    pub(super) fn claim(
        &mut self,
        index: &ModuleIndex,
        id: DefId,
        at: usize,
    ) -> Result<Option<usize>, Internal> {
        let Some(merged) = self.merged.progs.clone() else {
            return Ok(None);
        };
        let Some(def) = merged.defs.get(at) else {
            return Ok(None);
        };
        let definition = index.def(id).ok_or(Internal::NoDefinition)?;
        match def.place {
            MergedPlace::At(_) => {
                let Some(&place) = self.merged.places.get(&at) else {
                    return Ok(None);
                };
                // A global vector's component keeps its `GDF_STRIP`: no record, claimed or not.
                if let Some(assumed) = self.merged.assumed.remove(&place)
                    && !assumed.recorded()
                {
                    self.locals.unrecorded.insert(place);
                }
                let constant = index.is_constant(id);
                self.store
                    .update(place, |claimed| {
                        claimed.ty = ValueType::Of(definition.ty.clone());
                        claimed.constant = constant;
                        claimed.id = Some(id);
                    })
                    .ok_or(Internal::NoDefinition)?;
                self.places.insert(id, place);
                Ok(Some(place))
            }
            MergedPlace::Function(number) => {
                let place = self.make_def(index, id, None)?;
                let ofs = self.store.def(place).ok_or(Internal::NoDefinition)?.ofs;
                self.set_words(ofs, &[number])?;
                self.store.update(place, |made| made.initialized = true);
                Ok(Some(place))
            }
        }
    }
}

impl Assumed {
    /// Whether it is written with a record: all but a global vector's components, which
    /// `QCC_PR_DummyDef` makes with `GDF_STRIP` (FTEF-14.95).
    pub(crate) fn recorded(self) -> bool {
        self.part == MergedPart::Whole || matches!(self.ty, MergedType::FieldOf(_))
    }

    /// The type number its record is written with: a field's holds the field's.
    pub(crate) fn record_type(self) -> u16 {
        match self.ty {
            MergedType::Of(ty) => ty.number(),
            MergedType::FieldOf(_) => Etype::Field.number(),
        }
    }

    /// The type number its field record is written with, the type the field holds; `None` for
    /// no field.
    pub(crate) fn field_type(self) -> Option<u16> {
        match self.ty {
            MergedType::FieldOf(held) => Some(held.number()),
            MergedType::Of(_) => None,
        }
    }
}

/// The type a merged definition's assumed type is held as.
trait AssumedType {
    /// The type.
    fn assumed_type(self) -> Type;
}

impl AssumedType for MergedType {
    fn assumed_type(self) -> Type {
        let of = |ty: DefType| match ty {
            DefType::Known(Etype::Float) => Type::Simple(SimpleType::Float),
            DefType::Known(Etype::Vector) => Type::Simple(SimpleType::Vector),
            DefType::Known(Etype::String) => Type::Simple(SimpleType::String),
            DefType::Known(Etype::Entity) => Type::Simple(SimpleType::Entity),
            DefType::Known(Etype::Function) => {
                Type::function(Type::Simple(SimpleType::Void), Vec::new())
            }
            DefType::Known(Etype::Void | Etype::Field | Etype::Pointer) => {
                Type::Simple(SimpleType::Void)
            }
            DefType::Unknown(number) if number == INTEGER_NUMBER => Type::Named(INTEGER.into()),
            DefType::Unknown(_) => Type::Named(VARIANT.into()),
        };
        match self {
            Self::Of(ty) => of(ty),
            Self::FieldOf(ty) => Type::Field(Rc::new(of(ty))),
        }
    }
}

/// FTEQCC's `ev_integer`.
const INTEGER_NUMBER: u16 = 8;
