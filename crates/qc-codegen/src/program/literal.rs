// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseImmediate
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_Make32bitConst, QCC_Make64bitConst, QCC_MakeTranslateStringConst

//! Literals, and the globals that hold them: one for each value, shared by every use.

use std::collections::HashMap;

use qc_sema::order::Literal as Lexed;
use qc_sema::{CScalar, FileId, SimpleType, Type};
use qc_types::Etype;

use super::store::Held;
use super::value_type::ValueType;
use super::{Def, Program};
use crate::Internal;

/// A literal's value as `qcc`'s lexer reads it (QC-4 to QC-6).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Literal {
    /// A float literal or a frame macro reference (QC-4, QC-8.5).
    Float(f32),
    /// A vector literal (QC-5).
    Vector([f32; 3]),
    /// A string literal's bytes, escapes replaced (QC-6).
    String(Vec<u8>),
    /// FTEF-21.29: an empty string under FTEQCC's `nullemptystr`, `QCC_CopyString`'s `return
    /// !flag_nullemptystr;`: string offset 0.
    NullString,
}

impl From<Lexed> for Literal {
    fn from(literal: Lexed) -> Self {
        match literal {
            Lexed::Float(value) => Self::Float(value),
            Lexed::Vector(value) => Self::Vector(value),
            Lexed::String(bytes) => Self::String(bytes),
        }
    }
}

impl Literal {
    /// `pr_immediate_type`: `type_float`, `type_vector` or `type_string`.
    pub(crate) fn ty(&self) -> ValueType {
        ValueType::simple(match self {
            Self::Float(_) => Etype::Float,
            Self::Vector(_) => Etype::Vector,
            Self::String(_) | Self::NullString => Etype::String,
        })
    }
}

/// Which definitions a literal may share a word with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiteralSharing {
    /// Any initialised definition, as id's `qcc`, whose initialised definitions are all
    /// constants (QC-20.2).
    Initialised,
    /// Only a constant: FTEQCC's immediates are shared among themselves (`floatconstdefstable`),
    /// and a constant takes an immediate's place when its value folds (FTE-20.5, FTEF-34.15).
    Constants,
}

/// The strings marked for translation, `_("...")`, made so far.
#[derive(Debug, Default)]
pub(crate) struct Translations {
    /// Where each `dotranslate_N` definition was made, by its place, as `QCC_PR_GetDef` gives
    /// it `s_filen` and `pr_source_line` (FTEF-21.41).
    pub(crate) places: HashMap<usize, (FileId, usize)>,
    /// The translated strings made so far, each with its definition's place
    /// (`stringconstdefstable_trans`, FTEF-32.22).
    pub(super) strings: Vec<(Vec<u8>, usize)>,
    /// How many `dotranslate_N` definitions there are (`dotranslate_count`).
    pub(super) count: u32,
}

impl Program {
    /// The words `literal` is stored as; a string's text is copied to the string table.
    pub(crate) fn literal_words(&mut self, literal: &Literal) -> Result<Vec<u32>, Internal> {
        Ok(match literal {
            Literal::Float(value) => vec![value.to_bits()],
            Literal::Vector(v) => v.iter().map(|c| c.to_bits()).collect(),
            Literal::String(text) => {
                let ofs = self.copy_string(text)?;
                vec![u32::from_ne_bytes(ofs.to_ne_bytes())]
            }
            Literal::NullString => vec![0],
        })
    }

    /// `PR_ParseImmediate` (QC-20): the global of `literal`. The first initialised definition
    /// of the literal's type whose words hold an equal value is reused (QC-20.2, QC-20.3);
    /// otherwise a new `IMMEDIATE` definition is made, a string's text copied into the string
    /// table (QC-20.4, QC-20.5).
    pub(crate) fn immediate(&mut self, literal: &Literal) -> Result<usize, Internal> {
        let ty = literal.ty();
        // The value is compared before the type: it rules out nearly every definition with a
        // word or two, where comparing types walks them (#966). Both are pure, and a
        // definition that holds the literal holds one of `self.held(literal)`, so the first
        // match is the one id's scan of every definition finds.
        let found = self.store.first_holding(&self.held(literal), |d| {
            d.initialized
                && (d.constant || self.literal_sharing == LiteralSharing::Initialised)
                && d.count.is_none()
                && self.holds(d.ofs, literal)
                && d.ty == ty
        });
        if let Some(place) = found {
            return Ok(place);
        }
        // FTEF-3.6: FTEQCC's float constants are made by `QCC_Make32bitConst` too, so one
        // shares an integer's immediate of its bits.
        if let (Literal::Float(value), LiteralSharing::Constants) = (literal, self.literal_sharing)
            && let Some(place) = self.shared_immediate(&[value.to_bits()])
        {
            return Ok(place);
        }
        let ofs = self.allocate_global(ty.words())?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: "IMMEDIATE".to_owned(),
            ty,
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        });
        let words = self.literal_words(literal)?;
        self.set_words(ofs, &words)?;
        Ok(place)
    }

    /// FTE-15.9: the `IMMEDIATE` definition FTEQCC's `QCC_PR_ParseImmediate` makes for a
    /// literal that an initialised constant at `place` holds, a second record at its offset.
    pub(crate) fn alias_immediate(&mut self, place: usize) -> Result<(), Internal> {
        let def = self.store.def(place).ok_or(Internal::NoDefinition)?;
        let (ty, ofs) = (def.ty.clone(), def.ofs);
        self.store.push(Def {
            name: "IMMEDIATE".to_owned(),
            ty,
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        });
        Ok(())
    }

    /// `QCC_Make32bitConst` and `QCC_Make64bitConst`'s search of the constants they made
    /// (FTEF-3.6): the `IMMEDIATE` of a float, an integer of either sign, or of 64 bits, or a
    /// double, that has as many words as `words` and holds them, whatever its type (`if
    /// (cn->type->size == type->size) if (((QCC_eval_t*)cn->symboldata)->_uint == value)`).
    fn shared_immediate(&self, words: &[u32]) -> Option<usize> {
        let one_word = [CScalar::Integer, CScalar::Uint];
        let two_words = [CScalar::Int64, CScalar::Uint64, CScalar::Double];
        let first = Held::Word(*words.first()?);
        self.store.first_holding(&[first], |d| {
            // The cheap tests first: most definitions are no constant, and of those that are
            // few hold the words.
            if !(d.initialized && d.constant && d.count.is_none()) {
                return false;
            }
            let holds = (0_u32..)
                .zip(words)
                .all(|(at, word)| self.word(d.ofs.saturating_add(at)) == *word);
            if !holds {
                return false;
            }
            let sized = match &d.ty {
                ValueType::Of(Type::Simple(SimpleType::Float)) => words.len() == 1,
                ValueType::Of(Type::Named(name)) => {
                    let named = |scalars: &[CScalar]| {
                        scalars.iter().any(|scalar| scalar.name() == name.as_ref())
                    };
                    (words.len() == 1 && named(&one_word))
                        || (words.len() == 2 && named(&two_words))
                }
                ValueType::Of(_) | ValueType::FloatField => false,
            };
            sized && d.name == "IMMEDIATE"
        })
    }

    /// `QCC_MakeIntConst`: the global of an integer constant of type `ty`, whose one word is
    /// `bits`; an `IMMEDIATE` of that type holding the word is reused.
    pub(crate) fn int_immediate(&mut self, bits: u32, ty: ValueType) -> Result<usize, Internal> {
        if let Some(place) = self.shared_immediate(&[bits]) {
            return Ok(place);
        }
        let ofs = self.allocate_global(1)?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: "IMMEDIATE".to_owned(),
            ty,
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        });
        self.set_words(ofs, &[bits])?;
        Ok(place)
    }

    /// `QCC_MakeInt64Const` and `QCC_MakeDoubleConst`: the global of a constant of two words of
    /// type `ty`, the low word first; an `IMMEDIATE` of that type holding them is reused.
    pub(crate) fn wide_immediate(
        &mut self,
        words: [u32; 2],
        ty: ValueType,
    ) -> Result<usize, Internal> {
        if let Some(place) = self.shared_immediate(&words) {
            return Ok(place);
        }
        let ofs = self.allocate_global(2)?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: "IMMEDIATE".to_owned(),
            ty,
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        });
        self.set_words(ofs, &words)?;
        Ok(place)
    }

    /// What a definition that holds `literal` holds as [`Store`](super::store::Store) indexes it: the text of a
    /// string; else its first word, or under [`LiteralSharing::Initialised`], which compares
    /// floats, for a zero either zero's word, as `0 == -0`.
    pub(super) fn held(&self, literal: &Literal) -> Vec<Held> {
        let first = match literal {
            Literal::String(text) => return vec![Held::Text(text.clone())],
            Literal::NullString => return vec![Held::Text(Vec::new())],
            Literal::Float(value) => *value,
            Literal::Vector([x, _, _]) => *x,
        };
        if self.literal_sharing == LiteralSharing::Initialised
            && first.classify() == std::num::FpCategory::Zero
        {
            vec![
                Held::Word(0.0_f32.to_bits()),
                Held::Word((-0.0_f32).to_bits()),
            ]
        } else {
            vec![Held::Word(first.to_bits())]
        }
    }

    /// Whether the words from `ofs` hold `literal`'s value, compared as `PR_ParseImmediate`
    /// compares: floats and each vector component with `==`, strings by their text at the
    /// stored offset (QC-20.2). FTEQCC shares a number's immediate by its bits
    /// (`QCC_Make32bitConst`, `QCC_Make96bitConst`, FTE-20.5), so `-0` and `0` are two.
    #[expect(
        clippy::float_cmp,
        reason = "spec QC-20.2: qcc compares the floats with =="
    )]
    fn holds(&self, ofs: u32, literal: &Literal) -> bool {
        let word = |i: u32| self.word(ofs.saturating_add(i));
        let same = |i: u32, value: f32| match self.literal_sharing {
            LiteralSharing::Initialised => f32::from_bits(word(i)) == value,
            LiteralSharing::Constants => word(i) == value.to_bits(),
        };
        match literal {
            Literal::Float(value) => same(0, *value),
            Literal::Vector(v) => same(0, v[0]) && same(1, v[1]) && same(2, v[2]),
            // FTEQCC finds a string's immediate by its text, whichever offset it was given.
            Literal::String(text) => self.string_at(self.word(ofs)) == Some(text.as_slice()),
            Literal::NullString => self.string_at(self.word(ofs)) == Some(&[][..]),
        }
    }

    /// The name of the next translated string's definition, `dotranslate_N`, the N counting
    /// from 1 (`++dotranslate_count`).
    fn next_translation(&mut self) -> Result<String, Internal> {
        self.translations.count = self
            .translations
            .count
            .checked_add(1)
            .ok_or(Internal::TooLarge)?;
        Ok(format!("dotranslate_{}", self.translations.count))
    }

    /// FTEF-32.22: the `dotranslate_N` definition FTEQCC makes for a global at `place` that
    /// `_("...")` initialises, a second record at its offset, a constant string.
    pub(crate) fn alias_translation(
        &mut self,
        place: usize,
        at: (FileId, usize),
    ) -> Result<(), Internal> {
        let def = self.store.def(place).ok_or(Internal::NoDefinition)?;
        let (ty, ofs) = (def.ty.clone(), def.ofs);
        let name = self.next_translation()?;
        self.translations.places.insert(self.store.defs().len(), at);
        self.store.push(Def {
            name,
            ty,
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        });
        Ok(())
    }

    /// `QCC_MakeTranslateStringConst`: the global of the translated string `text`, a string
    /// named `dotranslate_N` that is no constant, the N counting from 1; a string translated
    /// before names the global it made then (FTEF-32.22).
    pub(crate) fn translated(
        &mut self,
        text: &[u8],
        at: (FileId, usize),
    ) -> Result<usize, Internal> {
        if let Some(&(_, place)) = self
            .translations
            .strings
            .iter()
            .find(|(made, _)| made == text)
        {
            return Ok(place);
        }
        let literal = Literal::String(text.to_vec());
        let ofs = self.allocate_global(literal.ty().words())?;
        let place = self.store.defs().len();
        let name = self.next_translation()?;
        self.translations.places.insert(place, at);
        self.store.push(Def {
            name,
            ty: literal.ty(),
            ofs,
            scope: None,
            initialized: true,
            constant: false,
            count: None,
            id: None,
        });
        let words = self.literal_words(&literal)?;
        self.set_words(ofs, &words)?;
        self.translations.strings.push((text.to_vec(), place));
        Ok(place)
    }
}
