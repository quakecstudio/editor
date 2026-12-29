// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef, PR_ParseImmediate, PR_Statement
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/qcc.c, InitData, PR_BeginCompilation, CopyString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ParseEntClass
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_Make32bitConst, QCC_Make64bitConst
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_WriteData

//! The program being built: `qcc`'s definition list, global area, string table, statements
//! and functions, as an explicit value rather than id's globals.
//!
//! The semantic model decides which definition a name is (QC-12); this module gives each
//! definition its place the first time the compiler meets it, as the allocating half of
//! `PR_GetDef` does (QC-21), shares literals as `PR_ParseImmediate` does (QC-20), and emits
//! statements as `PR_Statement` does, a new temporary for every result (QC-21.5).

mod class_fields;
mod define;
mod literal;
mod locals;
mod merge;
mod reloc;
mod store;
mod value_type;

use std::collections::HashMap;

use qc_progs::opcode::Opcode;
use qc_progs::{Function, Statement};
use qc_sema::{DefId, FileId, ModuleIndex};
use qc_types::Etype;

use crate::Internal;

use class_fields::ClassFields;
use literal::Translations;
pub(crate) use literal::{Literal, LiteralSharing};
use locals::{BLOCK_BASE, LOCKED_BASE, LocalsLayout, SHARED_BASE};
pub(crate) use locals::{LaidLocals, Locals};
use merge::Merged;
pub(crate) use reloc::Reloc;
use reloc::Relocs;
pub(crate) use store::Store;
pub(crate) use value_type::ValueType;

/// The first global offset a definition may take: 0 is null, 1 to 3 the return value and 4 to
/// 27 the eight parameter slots (QC-21.1, `RESERVED_OFS` in `qcc/qcc.h`).
pub(crate) const RESERVED_OFS: usize = 28;

/// The return value's global offset, `OFS_RETURN` (QC-18.4).
pub(crate) const OFS_RETURN: u32 = 1;

/// The first parameter slot's global offset, `OFS_PARM0`; slot `i` is at `OFS_PARM0 + 3 * i`
/// (QC-18.3).
pub(crate) const OFS_PARM0: u32 = 4;

/// One entry of `qcc`'s definition list, `def_t` (QC-12.2, QC-25.3).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Def {
    /// The name the progs records.
    pub(crate) name: String,
    /// Its type.
    pub(crate) ty: ValueType,
    /// Its global offset (QC-21.2).
    pub(crate) ofs: u32,
    /// The function it belongs to, for a parameter or local (`def->scope`); `None` for a global
    /// and a literal (QC-20.4: "always share immediates").
    pub(crate) scope: Option<DefId>,
    /// Whether it has been initialised so far (QC-11.5): set where the initialiser is met, so a
    /// literal only reuses a constant initialised before it (QC-20.2).
    pub(crate) initialized: bool,
    /// Whether the semantic model makes it a constant (`def->constant`): under FTEQCC only a
    /// constant's word may hold a literal (FTE-20.5).
    pub(crate) constant: bool,
    /// An array's elements, `arraysize`; `None` for no array (FTE-13.10).
    pub(crate) count: Option<u32>,
    /// The semantic model's definition it is; `None` for a literal and one the compiler makes.
    pub(crate) id: Option<DefId>,
}

impl Def {
    /// The words of one element of the array it is: a field array's are what its fields
    /// hold, a global for each (FTEF-31.33), any other's its type's.
    pub(crate) fn element_words(&self, index: &ModuleIndex) -> u32 {
        self.ty
            .field_inner()
            .map_or_else(|| self.ty.type_words(index), |held| held.type_words(index))
    }
}

/// The program as compiled so far.
#[derive(Debug)]
pub(crate) struct Program {
    /// The definitions, the global area and the string table, with what each definition
    /// holds for a literal's search.
    store: Store,
    /// Where in [`Program::defs`] each definition of the semantic model is, once made.
    places: HashMap<DefId, usize>,
    /// The statements; statement 0 is the placeholder (QC-25.1).
    pub(crate) statements: Vec<Statement>,
    /// Where in the compiled text each statement was emitted from, for the `.lno`'s lines
    /// (QC-27.19): the file and the start of the source statement, `None` for the placeholder.
    pub(crate) origins: Vec<Option<(FileId, usize)>>,
    /// The place [`Program::emit`] and [`Program::emit_result`] record, which the compiler sets
    /// as it reads each statement.
    pub(crate) origin: Option<(FileId, usize)>,
    /// The functions; function 0 is the placeholder (QC-25.1).
    pub(crate) functions: Vec<Function>,
    /// The entity fields allocated so far, `pr.size_fields` (QC-21.3).
    pub(crate) size_fields: u32,
    /// Which definitions a literal may share a word with.
    pub(crate) literal_sharing: LiteralSharing,
    /// Where the locals and temporaries of the functions are (FTE-21.8, FTE-21.9).
    pub(crate) locals: LocalsLayout,
    /// The globals that wait for a function's number or a definition's address.
    pub(crate) relocs: Relocs,
    /// The entity fields of the classes' members (FTEF-9.29).
    pub(crate) class_fields: ClassFields,
    /// The progs a `#merge` started the program from (FTEF-14.93).
    pub(crate) merged: Merged,
    /// The strings marked for translation (FTEF-32.22).
    pub(crate) translations: Translations,
}

impl Program {
    /// An empty program, as `InitData` and `PR_BeginCompilation` leave `qcc`: one placeholder
    /// statement and function, the empty string at offset 0, and the reserved globals
    /// (QC-21.1, QC-25.1).
    pub(crate) fn new() -> Self {
        Self {
            store: Store::new(RESERVED_OFS),
            places: HashMap::new(),
            statements: vec![Statement::default()],
            origins: vec![None],
            origin: None,
            functions: vec![Function::default()],
            size_fields: 0,
            literal_sharing: LiteralSharing::Initialised,
            locals: LocalsLayout::default(),
            relocs: Relocs::default(),
            class_fields: ClassFields::default(),
            merged: Merged::default(),
            translations: Translations::default(),
        }
    }

    /// `numpr_globals`: the next free global offset.
    pub(crate) fn next_global(&self) -> Result<u32, Internal> {
        u32::try_from(self.store.globals().len()).map_err(|_| Internal::TooLarge)
    }

    /// Takes the next `words` offsets (QC-21.2), of the open block for a local, a parameter or
    /// a temporary (FTE-21.9), else of the globals; returns the first.
    pub(crate) fn allocate(&mut self, words: u32) -> Result<u32, Internal> {
        if let Some(block) = &mut self.locals.open {
            let ofs = block.next;
            block.next = ofs.checked_add(words).ok_or(Internal::TooLarge)?;
            // The locked temporaries' virtual offsets start above the block's own.
            if block.next > LOCKED_BASE {
                return Err(Internal::TooLarge);
            }
            return Ok(ofs);
        }
        self.allocate_global(words)
    }

    /// The offset the next [`Program::allocate`] gives.
    fn next_offset(&self) -> Result<u32, Internal> {
        match &self.locals.open {
            Some(block) => Ok(block.next),
            None => self.next_global(),
        }
    }

    /// Takes the next `words` global offsets (QC-21.2), whatever block is open: a global, a
    /// static, an immediate or a generated definition; returns the first.
    pub(crate) fn allocate_global(&mut self, words: u32) -> Result<u32, Internal> {
        let ofs = self.next_global()?;
        // FTE-21.8: the globals stay below the shared temporaries' virtual offsets while any
        // are waiting to be laid out.
        if !self.locals.shared.is_empty()
            && ofs.checked_add(words).is_none_or(|end| end > SHARED_BASE)
        {
            return Err(Internal::TooLarge);
        }
        let words = usize::try_from(words).map_err(|_| Internal::TooLarge)?;
        let len = self
            .store
            .globals()
            .len()
            .checked_add(words)
            .ok_or(Internal::TooLarge)?;
        self.store.grow_globals(len);
        Ok(ofs)
    }

    /// The word at global offset `ofs`, 0 past the end of the area.
    pub(crate) fn word(&self, ofs: u32) -> u32 {
        self.store.word(ofs)
    }

    /// Writes `words` from global offset `ofs`.
    pub(crate) fn set_words(&mut self, ofs: u32, words: &[u32]) -> Result<(), Internal> {
        // FTE-21.9: a word of the open block is written when the block is laid out.
        if ofs >= BLOCK_BASE {
            let block = self.locals.open.as_mut().ok_or(Internal::TooLarge)?;
            block.inits.push((ofs, words.to_vec()));
            return Ok(());
        }
        self.store.set_words(ofs, words)
    }

    /// `CopyString`: appends `text` and a NUL to the string table, never shared (QC-25.4), and
    /// returns its offset.
    pub(crate) fn copy_string(&mut self, text: &[u8]) -> Result<i32, Internal> {
        self.store.copy_string(text)
    }

    /// The NUL-terminated string at string table offset `ofs`, `G_STRING`; `None` when `ofs` is
    /// outside the table.
    pub(crate) fn string_at(&self, ofs: u32) -> Option<&[u8]> {
        self.store.string_at(ofs)
    }

    /// Every definition, in the order the compiler made them (QC-12.2, QC-25.3).
    pub(crate) fn defs(&self) -> &[Def] {
        self.store.defs()
    }

    /// The definitions, taken for the writer.
    pub(crate) fn take_defs(&mut self) -> Vec<Def> {
        self.store.take_defs()
    }

    /// The global area and the string table, taken for the writer once it has written every
    /// record's name.
    pub(crate) fn take_words_and_strings(&mut self) -> (Vec<u32>, Vec<u8>) {
        std::mem::take(&mut self.store).into_words_and_strings()
    }

    /// The global area, a word per global offset: its length is `numpr_globals`.
    pub(crate) fn globals(&self) -> &[u32] {
        self.store.globals()
    }

    /// Where definition `id` is in the list, once the compiler has made it.
    pub(crate) fn place(&self, id: DefId) -> Option<usize> {
        self.places.get(&id).copied()
    }

    /// The definition at `place` in the list.
    pub(crate) fn def(&self, place: usize) -> Option<&Def> {
        self.store.def(place)
    }

    /// Marks the definition at `place` initialised and stores `literal` in its words, as
    /// `PR_ParseDefs` copies `pr_immediate` (QC-11.6, QC-11.10). A string's text is copied to
    /// the string table first and the definition holds its offset, where id's `qcc` stores a
    /// stale word (QC-27.12).
    pub(crate) fn initialise(&mut self, place: usize, literal: &Literal) -> Result<(), Internal> {
        let words = self.literal_words(literal)?;
        self.initialise_words(place, &words)
    }

    /// Initialises definition `place` with `words`, the value its initialiser folded to.
    pub(crate) fn initialise_words(&mut self, place: usize, words: &[u32]) -> Result<(), Internal> {
        let ofs = self
            .store
            .update(place, |def| {
                def.initialized = true;
                def.ofs
            })
            .ok_or(Internal::NoDefinition)?;
        // FTEF-32.23: a word that names a function not yet defined is filled in at the end.
        for (word, function) in std::mem::take(&mut self.relocs.named_functions) {
            let at = ofs.checked_add(word).ok_or(Internal::TooLarge)?;
            self.relocs.functions.push((at, function));
        }
        self.set_words(ofs, words)
    }

    /// `PR_Statement` for an opcode with no result: an assignment, `IF`, `IFNOT`, `GOTO`,
    /// `RETURN`, `STATE`, a call or `DONE` (QC-21.5); returns its index.
    pub(crate) fn emit(&mut self, op: Opcode, a: i32, b: i32) -> usize {
        self.origins.push(self.origin);
        self.statements.push(Statement {
            op: u32::from(op.number()),
            a,
            b,
            c: 0,
        });
        self.statements.len().saturating_sub(1)
    }

    /// `PR_Statement` for an opcode with a result: its operand c is a new temporary of the
    /// result type's size, never reused (QC-21.5). Returns the temporary's offset.
    pub(crate) fn emit_result(
        &mut self,
        op: Opcode,
        a: u32,
        b: u32,
        result: Etype,
    ) -> Result<u32, Internal> {
        let words = if result == Etype::Vector { 3 } else { 1 };
        let c = self.allocate(words)?;
        self.emit_into(op, a, b, c)?;
        Ok(c)
    }

    /// `PR_Statement` of the opcode numbered `op`, one of FTE's beyond id's among them
    /// (FTEF-25), with operands already given.
    pub(crate) fn emit_number(&mut self, op: u32, [a, b, c]: [i32; 3]) {
        self.origins.push(self.origin);
        self.statements.push(Statement { op, a, b, c });
    }

    /// `QCC_PR_SimpleStatement`: `op` of `a` and `b` into the global `c` the caller chose.
    pub(crate) fn emit_into(&mut self, op: Opcode, a: u32, b: u32, c: u32) -> Result<(), Internal> {
        self.origins.push(self.origin);
        self.statements.push(Statement {
            op: u32::from(op.number()),
            a: operand(a)?,
            b: operand(b)?,
            c: operand(c)?,
        });
        Ok(())
    }
}

/// A global offset as a statement operand.
pub(crate) fn operand(ofs: u32) -> Result<i32, Internal> {
    i32::try_from(ofs).map_err(|_| Internal::TooLarge)
}
