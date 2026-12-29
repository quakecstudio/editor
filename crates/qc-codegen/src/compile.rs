// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_CompileFile

//! Compiling a module's declarations, file by file, into the [`Program`] (QC-13 to QC-22).
//!
//! `qcc` emits code while it parses, so this module goes through each file's declarations in
//! the order `qcc`'s parser meets them, as the semantic model gives them (`qc_sema::order`). The
//! model also says which definition each name is. Each kind of declaration has its file:
//!
//! - `declaration.rs`: variables and their initial values, and enumerations.
//! - `function.rs`: functions, with `parameter.rs`, `body.rs` for the statements and
//!   `accumulate.rs` for a function of several bodies.
//! - `arrays.rs` and `classes.rs`: the functions the compiler writes itself.
//! - `reacc.rs`: reacc's block definitions.

mod abort;
mod accumulate;
mod allocate;
mod arrays;
mod body;
mod classes;
mod declaration;
mod function;
mod literal;
mod parameter;
mod reacc;
mod value;

use std::collections::HashMap;

use qc_diag::Span;
use qc_preproc::CompilerFlags;
use qc_sema::order::{self, Declaration, FileOrder, Item, ItemKind};
use qc_sema::{DefId, Dialect, FileId, ModuleIndex};

use crate::back_end::BackEnd;
use crate::names::Names;
use crate::precache::Precaches;
use crate::program::{Program, ValueType};
use crate::{CompileError, Internal};

use abort::{At, Lowered};
use function::Nested;

/// How a module is compiled, whatever its source.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompileOptions {
    /// The dialect the files are read in, whose lexer reads each literal and builtin number.
    pub(crate) dialect: Dialect,
    /// The back end's passes the dialect's profile chooses.
    pub(crate) back_end: BackEnd,
    /// Whether the module is compiled with FTEQCC's `-Fautoproto` (FTE-22.3, FTE-18.8).
    pub(crate) autoproto: bool,
    /// Where a call of the functions the compiler writes itself passes its arguments: as the
    /// call's own operands on a target with `OP_CALL1H` (FTEF-32.19).
    pub(crate) calls: qc_progs::CallPassing,
}

/// The compiler's state while it compiles a module.
pub(crate) struct Compiler<'a> {
    index: &'a ModuleIndex,
    names: &'a Names,
    options: CompileOptions,
    pub(crate) program: Program,
    pub(crate) precaches: Precaches,
    /// The file being compiled.
    file: FileId,
    /// The string table offset of its name, `s_file`.
    s_file: i32,
    /// The compiler flags of the file being compiled, each from the byte it holds from
    /// (FTEF-21.1).
    flags: &'a [(usize, CompilerFlags)],
    /// The function whose body is being compiled.
    body: CurrentBody<'a>,
    /// Each file's compiler flags, which a parameter default written in another file is read
    /// with (FTEF-21.1, FTE-18.7).
    file_flags: HashMap<FileId, &'a [(usize, CompilerFlags)]>,
    /// Each file's `s_file`, which a getter's function record takes from its array's file.
    s_files: HashMap<FileId, i32>,
    /// The default value of each parameter of each function declared so far, a value of the
    /// file it is written in (FTE-18.7).
    defaults: HashMap<DefId, Vec<Option<(FileId, &'a order::Value)>>>,
    /// The `$parmN` globals made for the parameter slots past the eighth (FTE-18.6).
    extra_parms: HashMap<usize, u32>,
    /// The global `__va_count`, made the first time a body names it (FTEF-32.35).
    va_count: Option<u32>,
    /// The array getters and setters made so far, emitted after every file (FTE-13.8,
    /// FTE-13.11).
    array_functions: Vec<arrays::ArrayFunction>,
    /// The functions `accumulate` marks, each with its record and its bodies so far, written
    /// once every file is compiled (FTEF-15.5, GMQ-16.2).
    accumulated: Vec<accumulate::Accumulated<'a>>,
}

/// The function whose body is being compiled.
#[derive(Default)]
struct CurrentBody<'a> {
    /// The function, `pr_scope`; `None` outside one.
    scope: Option<DefId>,
    /// Where the body starts, which of its function's bodies it is.
    start: Option<usize>,
    /// The body as the semantic model reads its declarations, which a name or an effect of the
    /// model refers the writer to, while its statements are written.
    source: Option<&'a order::Body>,
    /// The function's return type.
    returns: Option<ValueType>,
    /// The function's `ret*` local, once a bare `return` made it (FTE-18.10).
    ret_local: Option<usize>,
    /// The end of the last `local` declaration's globals, `locals_end` (QC-21.4).
    locals_end: u32,
    /// The `__va_list` of a variadic function, made before its parameters as FTEQCC's static
    /// is (FTE-18.6).
    va_list: Option<usize>,
    /// In a `wrap` function's body, the definition `prior` names (FTEF-15.11).
    prior: Option<usize>,
    /// The functions defined in the body, compiled after it (FTEF-18.2).
    nested: Vec<Nested<'a>>,
    /// The record number the next of them takes (FTEF-18.2).
    next_nested: usize,
}

impl<'a> Compiler<'a> {
    /// The compiler of the module `index`, before its first file, with `program` as it is so far.
    pub(crate) fn new(
        index: &'a ModuleIndex,
        names: &'a Names,
        options: CompileOptions,
        program: Program,
    ) -> Self {
        Self {
            index,
            names,
            options,
            program,
            precaches: Precaches::default(),
            file: FileId::new(0),
            s_file: 0,
            flags: &[],
            body: CurrentBody::default(),
            file_flags: HashMap::new(),
            s_files: HashMap::new(),
            defaults: HashMap::new(),
            extra_parms: HashMap::new(),
            va_count: None,
            array_functions: Vec::new(),
            accumulated: Vec::new(),
        }
    }

    /// `PR_CompileFile`: the file's name is copied into the string table, then each of its
    /// declarations is compiled; an error abandons the declaration it is in (QC-24.2,
    /// QC-25.4).
    pub(crate) fn compile_file(
        &mut self,
        file: FileId,
        name: &str,
        order: &'a FileOrder,
    ) -> Result<(), CompileError> {
        self.file = file;
        self.flags = &order.flags;
        self.file_flags.insert(file, &order.flags);
        self.s_file = self
            .program
            .copy_string(name.as_bytes())
            .at(Span::new(0, 0))
            .map_err(|abort| abort.in_file(file))?;
        self.s_files.insert(file, self.s_file);
        for item in &order.items {
            self.item(item).map_err(|abort| abort.in_file(file))?;
        }
        Ok(())
    }

    /// What follows the last file, in order: the functions kept until now and those the compiler
    /// writes itself, and each offset and number that was not known before.
    pub(crate) fn finish(&mut self) -> Result<(), CompileError> {
        // FTEF-15.5, GMQ-16.2: each function `accumulate` marks, its bodies one after another.
        self.accumulated_functions()?;
        let program = &mut self.program;
        // FTEF-32.23: every function has its number now.
        program
            .resolve_function_relocs()
            .map_err(CompileError::unlocated)?;
        // FTE-21.9: every function's block of private locals is laid out after the globals,
        // statics and immediates of the module, before the array functions' own; under id's layout
        // there is none.
        program.resolve_blocks().map_err(CompileError::unlocated)?;
        // FTEF-21.36: every address a global holds, now that every definition has its offset.
        program.resolve_relocs().map_err(CompileError::unlocated)?;
        // FTE-21.8: then the module's shared temporaries, as `QCC_FinaliseTemps` follows
        // `QCC_UnmarshalLocals`.
        program
            .resolve_shared_temps()
            .map_err(CompileError::unlocated)?;
        self.emit_array_functions()?;
        self.emit_class_functions()?;
        // FTEF-9.29: the pools' fields follow every other field.
        self.program
            .number_class_fields()
            .map_err(CompileError::unlocated)?;
        // FTE-21.8: the shared temporaries the spawn functions took, laid out after them.
        self.program
            .resolve_shared_temps()
            .map_err(CompileError::unlocated)
    }

    /// Compiles one declaration of the file.
    fn item(&mut self, item: &'a Item) -> Lowered<()> {
        self.enter_item(item)?;
        match &item.kind {
            // FTEF-35.7: a declaration's `function NAME(...)`, not a typedef's.
            ItemKind::ReaccFunction(function) => self.reacc_function(function),
            ItemKind::Declaration(declaration) => {
                self.nested_enumerations(declaration)?;
                self.declaration(declaration)
            }
            ItemKind::Enumerations(enumerations) => enumerations
                .iter()
                .try_for_each(|enumeration| self.enumeration(enumeration)),
            // FTEF-35.4, FTEF-35.5: reacc's block definitions.
            ItemKind::ReaccDef(def) => self.reacc_item(def, item.span),
            ItemKind::Other => Ok(()),
        }
    }

    /// FTE-22.3, FTE-22.7: FTEQCC's first pass with `-Fautoproto`, which reads only the
    /// definitions: each top-level declarator's definition, and each enum item's, made in the
    /// order of the files and of their text, before any body is compiled.
    pub(crate) fn prototype_file(
        &mut self,
        file: FileId,
        order: &'a FileOrder,
    ) -> Result<(), CompileError> {
        self.file = file;
        // FTEF-21.1, FTE-18.7: with autoprototyping a body may call a function declared in a
        // later file, whose defaults are made with that file's flags.
        self.file_flags.insert(file, &order.flags);
        for item in &order.items {
            self.item_definitions(item)
                .map_err(|abort| abort.in_file(file))?;
        }
        Ok(())
    }

    /// Makes the definitions of one declaration of the file, and compiles nothing.
    fn item_definitions(&mut self, item: &'a Item) -> Lowered<()> {
        self.enter_item(item)?;
        match &item.kind {
            // FTEF-35.7: a declaration's `function NAME(...)`, not a typedef's.
            ItemKind::ReaccFunction(function) => self.reacc_function_def(function),
            ItemKind::Declaration(declaration) => {
                self.nested_enumerations(declaration)?;
                self.declarators(declaration)
            }
            ItemKind::Enumerations(enumerations) => enumerations
                .iter()
                .try_for_each(|enumeration| self.enumeration(enumeration)),
            // FTEF-35.4, FTEF-35.5: reacc's block definitions.
            ItemKind::ReaccDef(def) => self.reacc_def(def).map(drop),
            ItemKind::Other => Ok(()),
        }
    }

    /// The definition of each declarator of `declaration`, without its initialiser.
    fn declarators(&mut self, declaration: &'a Declaration) -> Lowered<()> {
        for declarator in &declaration.declarators {
            let name = declarator.name.as_ref().at(declaration.span)?;
            let id = self.declared(name)?;
            self.record_defaults(id, declarator);
            self.array_size_immediates(declarator)?;
            self.program.get_def(self.index, id).at(name.span)?;
        }
        Ok(())
    }

    /// What comes before any declaration: no function is being compiled, and a class's members
    /// are fields where it is declared (FTEF-9.29).
    fn enter_item(&mut self, item: &Item) -> Lowered<()> {
        self.body.scope = None;
        self.program
            .make_class_fields(self.index, self.file, item.span.end)
            .at(item.span)
    }

    /// The definition the name `name` is (QC-12).
    fn def_of(&self, name: &order::Name) -> Lowered<DefId> {
        self.names
            .def(self.file, name.span, self.body.scope)
            .ok_or(Internal::Unresolved)
            .at(name.span)
    }

    /// The place in the list of the definition `name` names, made now if it is new: the
    /// allocating `PR_GetDef` a declaration calls (QC-11, QC-21.2).
    fn declare(&mut self, name: &order::Name) -> Lowered<usize> {
        let id = self.def_of(name)?;
        self.program.get_def(self.index, id).at(name.span)
    }

    /// Records `span`'s start as where the statements emitted from here come from (QC-27.19).
    fn set_line(&mut self, span: Span) {
        self.program.origin = Some((self.file, span.start));
    }

    /// Points the branch of statement `at`, an `IF` or `IFNOT`, at the next statement
    /// (QC-22.2).
    fn patch_b(&mut self, at: usize, span: Span) -> Lowered<()> {
        let to = branch(at, self.program.statements.len()).at(span)?;
        if let Some(s) = self.program.statements.get_mut(at) {
            s.b = to;
        }
        Ok(())
    }
}

/// A vector's words, `qc-types`' `PROGS_VECTOR_SLOTS`, as a definition's size.
const VECTOR_WORDS: u32 = 3;

/// The relative branch from statement `from` to statement `to` (QC-22.2).
fn branch(from: usize, to: usize) -> Result<i32, Internal> {
    let from = i64::try_from(from).map_err(|_| Internal::TooLarge)?;
    let to = i64::try_from(to).map_err(|_| Internal::TooLarge)?;
    i32::try_from(to.checked_sub(from).ok_or(Internal::TooLarge)?).map_err(|_| Internal::TooLarge)
}

/// A statement or function index as the `i32` a record stores.
fn operand_index(index: usize) -> Result<i32, Internal> {
    i32::try_from(index).map_err(|_| Internal::TooLarge)
}
