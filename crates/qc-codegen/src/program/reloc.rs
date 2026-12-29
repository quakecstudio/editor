// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_MakeGAddress

//! The globals that hold a function's number, or a definition's address, which is known once the
//! whole module is read.

use std::collections::HashMap;
use std::rc::Rc;

use qc_sema::{SimpleType, Type};

use super::merge::INTEGER;
use super::value_type::ValueType;
use super::{Def, Program};
use crate::Internal;

/// The bytes of a global's word, what a pointer counts in.
const WORD_BYTES: u32 = 4;

/// The bit that marks a pointer a global's address, not an entity field's, `0x80000000`
/// (FTEF-21.36).
const GLOBAL_ADDRESS: u32 = 1 << 31;

/// What an immediate `QCC_MakeGAddress` makes holds of its definition, by the type it is made
/// of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reloc {
    /// `type_pointer`: the definition's address in bytes, marked a global's (FTEF-21.36).
    Address,
    /// `type_integer`: the number of the definition's first global, which DarkPlaces'
    /// `OP_GSTOREP_*` and `OP_GLOAD_*` take (FTEF-31.44).
    GlobalNumber,
}

/// The globals whose words are known only once the whole module is read.
#[derive(Debug, Default)]
pub(crate) struct Relocs {
    /// The functions an initialiser being gathered names before they are defined, each with
    /// the word of the initialiser that is to hold its number (FTEF-32.23).
    pub(super) named_functions: Vec<(u32, usize)>,
    /// The globals that are to hold a function's number once every function is defined, each
    /// with the function's definition (`$relocf`, FTEF-32.23).
    pub(super) functions: Vec<(u32, usize)>,
    /// The globals that hold the address or the global number of a definition, each with the
    /// definition and which it holds, once every definition has its offset
    /// (`QCC_MakeGAddress`'s `reloc`, FTEF-21.36, FTEF-31.44).
    pub(super) definitions: Vec<(u32, usize, Reloc)>,
    /// The immediate last made of each definition's first word and what it holds, by the
    /// definition's place (`gaddress`, FTEF-21.36).
    pub(super) addresses: HashMap<usize, (usize, Reloc)>,
}

impl Program {
    /// FTEF-32.23: the function defined at `function` is named by the initialiser being
    /// gathered, before its body; the word it is named at is given by
    /// [`Program::named_functions_at`].
    pub(crate) fn name_function(&mut self, function: usize) {
        self.relocs.named_functions.push((0, function));
    }

    /// How many functions the initialiser being gathered has named so far.
    pub(crate) const fn named_functions(&self) -> usize {
        self.relocs.named_functions.len()
    }

    /// Puts the functions named since there were `before` of them at word `word` of the
    /// initialiser.
    pub(crate) fn named_functions_at(&mut self, before: usize, word: u32) {
        for (at, _) in self.relocs.named_functions.iter_mut().skip(before) {
            *at = word;
        }
    }

    /// FTEF-32.23: every global an initialiser gave a function not yet defined takes the
    /// function's number, now that each has one.
    pub(crate) fn resolve_function_relocs(&mut self) -> Result<(), Internal> {
        for (at, function) in std::mem::take(&mut self.relocs.functions) {
            let ofs = self.store.def(function).ok_or(Internal::NoDefinition)?.ofs;
            let number = self.word(ofs);
            self.set_words(at, &[number])?;
        }
        Ok(())
    }

    /// `QCC_MakeGAddress` (FTEF-21.36, FTEF-31.44): the immediate that holds what `reloc` names
    /// of the definition at `target`, its address `bytes` into it or its global number, an
    /// `IMMEDIATE` no literal shares. One of a definition's first word is shared while it is
    /// the last made of it and holds the same (`if (relocof->gaddress && !idx &&
    /// relocof->gaddress->type->type == type->type)`). Its word is the offset into the
    /// definition until [`Program::resolve_relocs`].
    pub(crate) fn address_immediate(
        &mut self,
        target: usize,
        reloc: Reloc,
        bytes: u32,
    ) -> Result<usize, Internal> {
        if bytes == 0
            && let Some(&(place, made)) = self.relocs.addresses.get(&target)
            && made == reloc
        {
            return Ok(place);
        }
        let ty = match reloc {
            Reloc::Address => {
                let pointee = match &self.store.def(target).ok_or(Internal::NoDefinition)?.ty {
                    ValueType::Of(ty) => ty.clone(),
                    ValueType::FloatField => Type::Simple(SimpleType::Float),
                };
                Type::Pointer(Rc::new(pointee))
            }
            Reloc::GlobalNumber => Type::Named(INTEGER.into()),
        };
        let ofs = self.allocate_global(1)?;
        let place = self.store.defs().len();
        self.store.push(Def {
            name: "IMMEDIATE".to_owned(),
            ty: ValueType::Of(ty),
            ofs,
            scope: None,
            initialized: false,
            constant: true,
            count: None,
            id: None,
        });
        self.relocate(ofs, target, reloc, bytes)?;
        if bytes == 0 {
            self.relocs.addresses.insert(target, (place, reloc));
        }
        Ok(place)
    }

    /// FTEF-21.36, FTEF-31.44: the global at `at` is to hold what `reloc` names of the
    /// definition at `target`, `bytes` after its start.
    pub(crate) fn relocate(
        &mut self,
        at: u32,
        target: usize,
        reloc: Reloc,
        bytes: u32,
    ) -> Result<(), Internal> {
        self.set_words(at, &[bytes])?;
        self.relocs.definitions.push((at, target, reloc));
        Ok(())
    }

    /// Now that every definition has its offset, each global that holds an address adds its
    /// definition's offset in bytes and is marked a global's address, `0x80000000`
    /// (FTEF-21.36); each that holds a global number adds its definition's offset in words
    /// (FTEF-31.44).
    pub(crate) fn resolve_relocs(&mut self) -> Result<(), Internal> {
        for (at, target, reloc) in std::mem::take(&mut self.relocs.definitions) {
            let ofs = self.store.def(target).ok_or(Internal::NoDefinition)?.ofs;
            let word = match reloc {
                Reloc::Address => ofs
                    .checked_mul(WORD_BYTES)
                    .and_then(|bytes| bytes.checked_add(self.word(at)))
                    .map(|bytes| bytes | GLOBAL_ADDRESS),
                Reloc::GlobalNumber => ofs.checked_add(self.word(at)),
            }
            .ok_or(Internal::TooLarge)?;
            self.set_words(at, &[word])?;
        }
        Ok(())
    }
}
