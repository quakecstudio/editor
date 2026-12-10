// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef, PR_ParseDefs, PR_ParseImmediateStatements, PR_ParseState, PR_ParseValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef, QCC_PR_ParseDefs, QCC_PR_GenerateInitializerType, QCC_PR_ParseInitializerType_Internal, QCC_PR_ParseDefaultInitialiser, QCC_PR_ParseEnum, QCC_PR_ParseImmediateStatements, QCC_PR_ParseState, QCC_PR_ParseRefValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, typecmp, typecmp_lax, QCC_TypeForName
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_FinishCompilation

//! Module resolution: one symbol table per module (QC-12).
//!
//! `qcc` compiles a module's files in the order of its `progs.src` as one program, each file
//! seeing every definition of the files before it (QC-23.3). This module joins the per-file
//! [`crate::lower::FileDecls`] in that order into one definition list (QC-12.2), resolves
//! every name use against it (QC-12.5), and records the diagnostics the semantic model owns.
//!
//! Implements QC-11 (declarations and redeclaration, the vector components of QC-11.7), QC-12
//! (scopes and lookup) and the state-header name rule of QC-13.6; reports QCD-3.5, QCD-3.6,
//! QCD-3.7, QCD-3.11, QCD-5.4 and QCD-7.3. Under an FTEQCC profile it follows FTE-22 instead
//! where FTEQCC differs: locals shadow globals (FTE-22.1), a constant may be initialised twice
//! with the same literal (FTE-22.6), and with autoprototyping every top-level name is visible
//! to every function body (FTE-22.3). The full dialect's classes resolve by FTEF-17: a class's
//! members are found through the class and its parents, inside a member function's body before
//! the globals, and after a `.` through the type of what the access is made on. FTEQCC's
//! definitions follow FTEF-19, ported from `QCC_PR_ParseDefs` and `QCC_PR_GetDef`: casts and
//! constness of initialisers, parameters, array sizes, typedefs, enum values and the
//! redeclaration rules.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qc_diag::{Code, Diagnostic, Span};
use qc_preproc::{ForcedCrc, FrameRate, WarningSettings};
use qc_progs::{OpcodeTarget, TargetFormat};
use qc_syntax::ast::AstNode as _;
use qc_syntax::c_scalar::CScalar;
use qc_syntax::{Dialect, Keywords};

use crate::check::Temps;
use crate::check::TypedBody;
use crate::check::constant::Constant;
use crate::expand::{MergeMark, OriginMap, ProtoPlan};
use crate::file_lists::FileLists;
use crate::intrinsic::{Intrinsic, IntrinsicFiles, Intrinsics};
use crate::lower::{
    ArrayDim, BuiltinFunction, FileDecls, LiteralValue, RawBody, RawDecl, RawParam, RawParamInfo,
    RawUse, RawValue, StructMember, StructOrigin,
};
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{FunctionType, Type};

use profile::Profile;

mod aggregate;
mod body;
mod check_env;
mod crc;
mod generation;
mod global;
mod init;
mod intrinsics;
mod merge;

pub use merge::{MergedDef, MergedPart, MergedPlace, MergedProgs, MergedType};
mod profile;
mod report;
mod scope;
mod types;

pub(crate) use types::Layout;

/// A diagnostic and the file it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiagnostic {
    /// The file the diagnostic's span is in.
    pub file: FileId,
    /// The diagnostic.
    pub diagnostic: Diagnostic,
}

impl FileDiagnostic {
    /// The diagnostic `code` with `message` at `location`.
    #[must_use]
    pub const fn new(code: Code, location: Location, message: String) -> Self {
        Self {
            file: location.file,
            diagnostic: Diagnostic {
                code,
                message,
                span: location.span,
            },
        }
    }
}

/// A module's resolved semantic index: its definitions, references and diagnostics.
///
/// Built by [`resolve_module`] from the module's files in compilation order. Go-to-definition
/// and find-references read it (`crate::nav`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ModuleIndex {
    /// Every definition, in declaration order (QC-12.2). A [`DefId`] indexes this.
    pub(crate) defs: Vec<Definition>,
    /// Every resolved name use, in source order (QC-12.5).
    pub(crate) refs: Vec<Reference>,
    /// Every global declaration after the first of a name, each naming the definition it
    /// declares again (QC-11.5): a function's body after its prototype, or a second
    /// `float x;`. In declaration order. Find-references lists them with the declaration.
    pub(crate) redeclarations: Vec<Reference>,
    /// The semantic diagnostics, in the order found, each with its file.
    pub(crate) diagnostics: Vec<FileDiagnostic>,
    /// Each function body's types, by the function's definition (`crate::check`): its last
    /// body.
    pub(crate) bodies: HashMap<DefId, TypedBody>,
    /// The bodies a later body of the same definition replaced in `bodies`, a function that
    /// `__wrap` wraps among them, in the order read.
    pub(crate) earlier_bodies: Vec<(DefId, TypedBody)>,
    /// What each global whose initialiser is an expression, not a literal, folds to under an
    /// FTEQCC profile (FTEF-34.9), and each enum's item whose value the model computes
    /// (FTEF-19.10), which a compiler writes to the global's words.
    pub(crate) initial_values: HashMap<DefId, InitialValue>,
    /// What each item of a global's aggregate initialiser that is an expression folds to under
    /// an FTEQCC profile (FTEF-34.9), by its file and where it starts.
    pub(crate) item_values: HashMap<(FileId, usize), InitialValue>,
    /// The elements of each array definition whose size the model knows, `arraysize`
    /// (FTEF-19.8): a written number, or the count of an unsized array's initialiser.
    pub(crate) arrays: HashMap<DefId, u32>,
    /// The layout of each struct or union type a definition, a pointer a definition is written
    /// with, or a member of another, is written with, by the type as written (FTEF-6.13), when
    /// the model lays it out.
    pub(crate) structs: HashMap<Type, StructShape>,
    /// Each C scalar type a definition is written with, with its words and record number
    /// (FTEF-19.81).
    pub(crate) scalars: HashMap<Type, Scalar>,
    /// Each named type a definition is written with whose record is not its basic type's
    /// alone, with its words and record number: a C scalar (FTEF-19.81), an accessor
    /// (FTEF-10.15), a `__variant`, a truth value, a narrow integer (FTEF-19.84) and a class
    /// (FTEF-9.25).
    pub(crate) records: HashMap<Type, RecordShape>,
    /// The type each named type a definition is written with stands for, when it is another:
    /// a typedef's, or an enum's base type (FTEF-7.2, FTEF-19.10).
    pub(crate) aliases: HashMap<Type, Type>,
    /// The basic type of each named type a definition, a function's return or parameter, a
    /// pointer's target or a struct's member is written with (FTEF-23.3).
    pub(crate) etypes: HashMap<Type, crate::Etype>,
    /// The definitions FTEQCC holds constant, `def->constant` (FTEF-19.3): an initialised
    /// global that is no `var`, an enum's item, a function.
    pub(crate) constants: HashSet<DefId>,
    /// The definitions FTEQCC is asked to save, `def->saved` (FTEF-19.82): each the program
    /// declares with no `nosave`.
    pub(crate) saved: HashSet<DefId>,
    /// The definitions FTEQCC never strips, `def->nostrip` (FTEF-21.39): each the program
    /// declares `__used`.
    pub(crate) kept: HashSet<DefId>,
    /// Each FTEQCC class's type-name definition by its name (FTEF-17.1).
    pub(crate) class_names: HashMap<String, DefId>,
    /// Each FTEQCC class's parent, by the classes' type-name definitions.
    pub(crate) class_parents: HashMap<DefId, DefId>,
    /// The files that make the GMQCC intrinsics the module names and no file declares
    /// (GMQ-33.1), which a module is analysed again with.
    pub(crate) intrinsic_files: Option<IntrinsicFiles>,
    /// FTEF-9.29: the function `CLASS::NAME` a body of each virtual member defines, by the
    /// member.
    pub(crate) virtual_functions: HashMap<DefId, DefId>,
    /// FTEF-9.27: each class's spawn function the program gives no body, with what the code
    /// generator writes for it, in declaration order.
    pub(crate) spawn_functions: Vec<(DefId, SpawnFunction)>,
    /// The arrays whose size the model does not know.
    pub(crate) unsized_arrays: HashSet<DefId>,
    /// FTEF-31.15: the arrays FTEQCC lays out after a word holding their last word's index,
    /// `def->arraylengthprefix`, which `OP_FETCH_GBL_*` reads.
    pub(crate) length_prefixed: HashSet<DefId>,
    /// FTEF-9.27: each class's fields as its first body declares them, FTEQCC's `params` of
    /// the class: a member declared twice is there twice, a static or nonvirtual one not at
    /// all (`if (isnonvirt || isstatic) continue;`).
    pub(crate) class_params: HashMap<DefId, Vec<DefId>>,
    /// The progs a `#merge` brought in, which the code generator starts from (FTEF-14.93).
    pub(crate) merged: Option<Rc<MergedProgs>>,
    /// Each definition a declaration made of a merged one, and that one's place in
    /// [`Self::merged_rc`]'s definitions (FTEF-14.95).
    pub(crate) merge_claims: HashMap<DefId, usize>,
    /// The fields FTEQCC makes of each `.union { ... };` or `.struct { ... };` with no name, by
    /// the file and span of its type (FTEF-6.40).
    pub(crate) field_expansions: HashMap<(FileId, Span), FieldExpansion>,
    /// `ForcedCRC` once every file is read: the progs definitions CRC the header holds in place
    /// of the definitions' (FTEF-12.5, FTEF-35.3).
    pub(crate) forced_crc: ForcedCrc,
    /// Each global declaration's `;` after which FTEQCC reads the comment of the last
    /// definition it makes (FTEF-21.41), in the order read.
    pub(crate) comment_marks: Vec<(DefId, Location)>,
    /// Each `autocvar(NAME, DEFAULT, "DESCRIPTION")`'s description, by the global it makes,
    /// the first given (FTEF-21.41).
    pub(crate) descriptions: HashMap<DefId, Vec<u8>>,
    /// The lists of sounds, models, textures and files the program names, each path with its
    /// block, in the order first named (FTEF-17.19, FTEF-21.41).
    pub(crate) file_lists: FileLists,
    /// The types the program names, in the order made (FTEF-21.41): each a type name's
    /// definition.
    pub(crate) type_names: Vec<DefId>,
    /// Where the last body of each function starts (FTEF-21.41).
    pub(crate) body_starts: HashMap<DefId, Location>,
    /// The local each function with `...NAME` holds its variadic arguments' count in, by the
    /// function (FTEF-15.3).
    pub(crate) arg_counts: HashMap<DefId, DefId>,
    /// The definitions declared `static`, `def->isstatic` (FTEF-21.41).
    pub(crate) statics: HashSet<DefId>,
    /// The functions `accumulate` marks, whose bodies are one function (FTEF-15.5, GMQ-16.2).
    pub(crate) accumulated: HashSet<DefId>,
    /// Each body's own parameters in order, by its function and where it starts in its file
    /// (FTEF-32.38): a vector's components are not among them.
    pub(crate) body_params: HashMap<(DefId, usize), Vec<DefId>>,
    /// Where each global declared at file level was first made, `def->s_line` (FTEF-21.41).
    pub(crate) made_places: HashMap<DefId, Location>,
    /// The definitions the attribute `alias` gives, each with what it names (FTEF-21.9,
    /// GMQ-16.3).
    pub(crate) def_aliases: HashMap<DefId, AliasOf>,
    /// GMQCC's builtin numbers written as expressions, folded, by the file and the start of
    /// the builtin initialiser (GMQ-15.2).
    pub(crate) builtin_numbers: HashMap<(FileId, usize), u32>,
}

/// What a definition the attribute `alias` gives names (FTEF-21.9, GMQ-16.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AliasOf {
    /// The definition whose storage it names.
    pub target: DefId,
    /// The word of the target's storage it starts at: a vector alias's component's, where the
    /// target has no component of the name.
    pub word: u32,
    /// Whether it is a definition of its own or the target's name.
    pub kind: AliasKind,
}

/// How a compiler makes a definition the attribute `alias` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasKind {
    /// FTEQCC: a definition of its own name and type at the target's offset
    /// (`QCC_PR_DummyDef(type, name, ..., def, 0, true, gd_flags)`, FTEF-21.48).
    Record,
    /// GMQCC: another name of the target, with no definition of its own
    /// (`util_htset(parser->aliases, var->m_name.c_str(), find)`, GMQ-16.6).
    Name,
}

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

/// FTEF-9.27: what `QCC_PR_EmitClassFromFunction` writes for a class's spawn function: the
/// class's name stored to `classname`, each virtual member's function stored to its field,
/// then each constructor called, all on `self`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnFunction {
    /// The entity the stores are made through, `self`, one the model declared when the program
    /// has none.
    pub this: DefId,
    /// The `classname` field, when the program has one, with the class's name in Latin-1.
    pub classname: Option<(DefId, Vec<u8>)>,
    /// Each virtual member's field and the function stored to it, from the root class down.
    pub table: Vec<(DefId, DefId)>,
    /// Each constructor called, in order.
    pub constructors: Vec<DefId>,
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

/// The value a global's initialiser folds to (FTEF-34.9, FTEF-26): the words it holds in the
/// progs' global area, one for a float or an integer and three for a vector; for an address
/// under `pointerrelocs`, the byte offset into the definition it is relocated by (FTEF-21.36).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitialValue {
    words: Vec<u32>,
    address: Option<DefId>,
}

impl InitialValue {
    pub(crate) const fn new(words: Vec<u32>) -> Self {
        Self {
            words,
            address: None,
        }
    }

    /// FTEF-21.36: the address `bytes` into `def`, which a compiler relocates by `def`'s offset.
    pub(crate) fn address(def: DefId, bytes: u32) -> Self {
        Self {
            words: vec![bytes],
            address: Some(def),
        }
    }

    /// The definition the words are an address into, relocated by its offset (FTEF-21.36).
    #[must_use]
    pub const fn relocated_by(&self) -> Option<DefId> {
        self.address
    }

    /// The words, in order.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }
}

impl ModuleIndex {
    /// Each global declaration's `;`, after which FTEQCC reads the comment of the last
    /// definition it makes, in the order read (FTEF-21.41).
    #[must_use]
    pub fn comment_marks(&self) -> &[(DefId, Location)] {
        &self.comment_marks
    }

    /// The description an `autocvar` call gave the global `def` (FTEF-21.41).
    #[must_use]
    pub fn description(&self, def: DefId) -> Option<&[u8]> {
        self.descriptions.get(&def).map(Vec::as_slice)
    }

    /// The types the program names, each a type name's definition, in the order made
    /// (FTEF-21.41).
    #[must_use]
    pub fn type_names(&self) -> &[DefId] {
        &self.type_names
    }

    /// Where the global `def` was first made, the token `QCC_PR_GetDef` was called at
    /// (FTEF-21.41); `None` for a definition no declaration at file level made.
    #[must_use]
    pub fn made_place(&self, def: DefId) -> Option<Location> {
        self.made_places.get(&def).copied()
    }

    /// Whether `def` was declared `static`, `def->isstatic` (FTEF-21.41).
    #[must_use]
    pub fn is_static(&self, def: DefId) -> bool {
        self.statics.contains(&def)
    }

    /// Whether `accumulate` marks the function `def`, so that its bodies, in the order they
    /// are compiled, are one function (FTEF-15.5, GMQ-16.2).
    #[must_use]
    pub fn accumulates(&self, def: DefId) -> bool {
        self.accumulated.contains(&def)
    }

    /// The builtin number GMQCC's builtin initialiser at `at` of `file` folds to, when it is
    /// written as an expression (GMQ-15.2).
    #[must_use]
    pub fn builtin_number(&self, file: FileId, at: usize) -> Option<u32> {
        self.builtin_numbers.get(&(file, at)).copied()
    }

    /// What the definition `def` names, when the attribute `alias` gives it (FTEF-21.9,
    /// GMQ-16.3).
    #[must_use]
    pub fn alias_of(&self, def: DefId) -> Option<AliasOf> {
        self.def_aliases.get(&def).copied()
    }

    /// The parameters the body of the function `def` that starts at byte `start` of its file
    /// declares, in order, each its local (FTEF-32.38, FTEF-19.93); a vector's components,
    /// which follow it (QC-11.7), are not among them.
    #[must_use]
    pub fn body_params(&self, def: DefId, start: usize) -> &[DefId] {
        self.body_params
            .get(&(def, start))
            .map_or(&[], Vec::as_slice)
    }

    /// Where the last body of the function `def` starts (FTEF-21.41).
    #[must_use]
    pub fn body_start(&self, def: DefId) -> Option<Location> {
        self.body_starts.get(&def).copied()
    }

    /// The local the function `def` holds its variadic arguments' count in, `...NAME`
    /// (FTEF-15.3, FTEF-32.35).
    #[must_use]
    pub fn arg_count(&self, def: DefId) -> Option<DefId> {
        self.arg_counts.get(&def).copied()
    }

    /// The lists of sounds, models, textures and files the program names (FTEF-17.19).
    #[must_use]
    pub const fn file_lists(&self) -> &FileLists {
        &self.file_lists
    }

    /// The definition a [`DefId`] names.
    #[must_use]
    pub fn def(&self, id: DefId) -> Option<&Definition> {
        self.defs.get(id.index())
    }

    /// Every definition, in declaration order (QC-12.2); a [`DefId`] is a position in it.
    #[must_use]
    pub fn defs(&self) -> &[Definition] {
        &self.defs
    }

    /// Every definition with its [`DefId`], in declaration order (QC-12.2).
    pub fn definitions(&self) -> impl Iterator<Item = (DefId, &Definition)> {
        self.defs
            .iter()
            .enumerate()
            .map(|(index, def)| (DefId::new(index), def))
    }

    /// Every resolved name use, in source order (QC-12.5).
    #[must_use]
    pub fn refs(&self) -> &[Reference] {
        &self.refs
    }

    /// Every global declaration after the first of a name, in declaration order (QC-11.5).
    #[must_use]
    pub fn redeclarations(&self) -> &[Reference] {
        &self.redeclarations
    }

    /// The semantic diagnostics, in the order found, each with its file.
    #[must_use]
    pub fn diagnostics(&self) -> &[FileDiagnostic] {
        &self.diagnostics
    }

    /// The members of the class the type `ty` names, its own first in declaration order and
    /// then each parent's (FTEF-17.3, FTEF-24.6); the components the compiler makes for a
    /// vector member are left out, as they are for a vector field. Empty when `ty` names no
    /// class.
    #[must_use]
    pub fn class_members(&self, ty: &Type) -> Vec<DefId> {
        let mut class = self.class_of(ty);
        let mut out = Vec::new();
        for _ in 0..MAX_CLASS_DEPTH {
            let Some(current) = class else {
                break;
            };
            out.extend(
                self.definitions()
                    .filter(|(_, def)| def.member_of == Some(current) && !def.generated)
                    .map(|(id, _)| id),
            );
            class = self.class_parents.get(&current).copied();
        }
        out
    }

    /// The class the type `ty` names, through a typedef.
    #[must_use]
    pub fn class_of(&self, ty: &Type) -> Option<DefId> {
        let resolved = self.aliases.get(ty).unwrap_or(ty);
        resolved
            .type_name()
            .and_then(|name| self.class_names.get(name))
            .copied()
    }

    /// The class the class `class` is declared under, `parentclass`.
    #[must_use]
    pub fn class_parent(&self, class: DefId) -> Option<DefId> {
        self.class_parents.get(&class).copied()
    }

    /// FTEF-9.29: the function `CLASS::NAME` a body of the virtual member `member` defines, when
    /// one does: the definition the body is written to, and a scoped call (`super::m()`,
    /// `CLASS::m()`) calls.
    #[must_use]
    pub fn virtual_function(&self, member: DefId) -> Option<DefId> {
        self.virtual_functions.get(&member).copied()
    }

    /// FTEF-9.27: each class's spawn function `spawnfunc_CLASS` the program gives no body, in
    /// declaration order, with what its body does, which the code generator writes after every
    /// file.
    #[must_use]
    pub fn spawn_functions(&self) -> &[(DefId, SpawnFunction)] {
        &self.spawn_functions
    }

    /// The types of the body of the function `def`, when it has one (`crate::check`).
    #[must_use]
    pub fn body(&self, def: DefId) -> Option<&TypedBody> {
        self.bodies.get(&def)
    }

    /// The types of the body of the function `def` that starts at byte `start` of its file:
    /// its last, or one a later body of `def` replaced.
    #[must_use]
    pub fn body_at(&self, def: DefId, start: usize) -> Option<&TypedBody> {
        self.bodies
            .get(&def)
            .filter(|body| body.start() == start)
            .or_else(|| {
                self.earlier_bodies
                    .iter()
                    .find(|(of, body)| *of == def && body.start() == start)
                    .map(|(_, body)| body)
            })
    }

    /// What the initialiser of `def` folds to, when it is an expression the model folds or an
    /// enum's item (FTEF-34.9, FTEF-19.10).
    #[must_use]
    pub fn initial_value(&self, def: DefId) -> Option<&InitialValue> {
        self.initial_values.get(&def)
    }

    /// What the item of a global's aggregate initialiser in `file` starting at `at` folds to,
    /// when it is an expression the model folds (FTEF-34.9).
    #[must_use]
    pub fn item_value(&self, file: FileId, at: usize) -> Option<&InitialValue> {
        self.item_values.get(&(file, at))
    }

    /// The elements of the array `def`, when the model knows its size (FTEF-19.8).
    #[must_use]
    pub fn array_len(&self, def: DefId) -> Option<u32> {
        self.arrays.get(&def).copied()
    }

    /// FTEF-19.69: whether `def` is the `variant` FTEQCC defines for an unknown name, after the
    /// error "Unknown value", so that it reads on; no program it is in is written.
    #[must_use]
    pub fn stands_in_for_unknown(&self, def: DefId) -> bool {
        self.def(def).is_some_and(|def| {
            def.generated && matches!(&def.ty, Type::Named(name) if &**name == "__variant")
        })
    }

    /// QC-11.7, FTEF-9.29: the component `word` of the vector or vector field `def`, the first
    /// definition named `name_x`, `name_y` or `name_z` in `def`'s class, or at file level for
    /// one in none, as the check reads it.
    #[must_use]
    pub fn component(&self, def: DefId, word: u32) -> Option<DefId> {
        let suffix = COMPONENTS.get(usize::try_from(word).ok()?)?;
        let vector = self.def(def)?;
        let name = format!("{}{suffix}", vector.name);
        self.definitions()
            .find(|(_, other)| {
                other.name == name
                    && other.member_of == vector.member_of
                    && matches!(
                        other.kind,
                        DefKind::Global | DefKind::Field | DefKind::Function
                    )
            })
            .map(|(id, _)| id)
    }

    /// The global, field or function named `name` at file level, the first so defined: a
    /// helper the program defines for an emulation (`QCC_PR_EmulationFunc`, FTEF-27.27), or a
    /// definition a written-out state names (`QCC_PR_GetSRef`, FTEF-14.88).
    #[must_use]
    pub fn global_named(&self, name: &str) -> Option<DefId> {
        self.definitions()
            .find(|(_, def)| {
                def.name == name
                    && def.member_of.is_none()
                    && matches!(
                        def.kind,
                        DefKind::Global | DefKind::Field | DefKind::Function
                    )
            })
            .map(|(id, _)| id)
    }

    /// Whether `def` is an array whose size the model does not know, which a compiler cannot
    /// lay out.
    #[must_use]
    pub fn is_unsized_array(&self, def: DefId) -> bool {
        self.unsized_arrays.contains(&def)
    }

    /// FTEF-31.15: whether the array `def` is laid out after a word holding its last word's
    /// index, which `OP_FETCH_GBL_*` bounds an index by.
    #[must_use]
    pub fn has_length_prefix(&self, def: DefId) -> bool {
        self.length_prefixed.contains(&def)
    }

    /// The layout of the struct or union type `ty` as written, when the model lays it out
    /// (FTEF-6.13).
    #[must_use]
    pub fn struct_shape(&self, ty: &Type) -> Option<&StructShape> {
        self.structs.get(ty)
    }

    /// The type the named type `ty` stands for, when it is another: a typedef's, or an enum's
    /// base type (FTEF-7.2, FTEF-19.10).
    #[must_use]
    pub fn alias(&self, ty: &Type) -> Option<&Type> {
        self.aliases.get(ty)
    }

    /// The parameters of the function `function`, in order: those its definition names, or for
    /// a definition of a typedef'd function type the typedef's (FTEF-7.5).
    pub fn params(&self, function: DefId) -> impl Iterator<Item = DefId> + '_ {
        self.definitions()
            .filter(move |(_, def)| def.kind == DefKind::Param && def.owner == Some(function))
            .map(|(id, _)| id)
    }

    /// The function type `ty` is, written out or through a typedef (FTEF-7.2): what a call of
    /// a value of `ty`, or a body of a function of `ty`, reads.
    #[must_use]
    pub fn function_type<'t>(&'t self, ty: &'t Type) -> Option<&'t FunctionType> {
        match self.alias(ty).unwrap_or(ty) {
            Type::Function(function) => Some(function),
            _ => None,
        }
    }

    /// The basic type of `ty` as the checker reads it (FTEF-23.3): a named one's when a
    /// definition, a function's return or parameter, a pointer's target or a struct's member
    /// is written with it.
    #[must_use]
    pub fn etype(&self, ty: &Type) -> Option<crate::Etype> {
        use crate::{Etype, SimpleType};
        Some(match ty {
            Type::Simple(SimpleType::Void) => Etype::Void,
            Type::Simple(SimpleType::Float) => Etype::Float,
            Type::Simple(SimpleType::Vector) => Etype::Vector,
            Type::Simple(SimpleType::String) => Etype::String,
            Type::Simple(SimpleType::Entity) => Etype::Entity,
            Type::Function(_) => Etype::Function,
            Type::Field(_) => Etype::Field,
            Type::Pointer(_) => Etype::Pointer,
            Type::Named(_) => return self.etypes.get(ty).copied(),
            Type::Unknown => return None,
        })
    }

    /// What a definition of the C scalar type `ty` is in a progs, through a typedef and an
    /// enum's base: its words and its record's type number (FTEF-19.81). None for any other
    /// type, and for an integer narrower than a word.
    #[must_use]
    pub fn scalar(&self, ty: &Type) -> Option<Scalar> {
        // Only a named type can be one, which spares hashing a function's whole type.
        matches!(ty, Type::Named(_))
            .then(|| self.scalars.get(ty).copied())
            .flatten()
    }

    /// What a definition of the named type `ty` is in a progs, through a typedef: its words
    /// and its record's type number, when they are not its basic type's alone. None for any
    /// other type.
    #[must_use]
    pub fn record(&self, ty: &Type) -> Option<RecordShape> {
        // Only a named type has one, which spares hashing a function's whole type.
        matches!(ty, Type::Named(_))
            .then(|| self.records.get(ty).copied())
            .flatten()
    }

    /// The progs a `#merge` brought in, which the code generator starts from (FTEF-14.93).
    #[must_use]
    pub fn merged_rc(&self) -> Option<Rc<MergedProgs>> {
        self.merged.clone()
    }

    /// The CRC `#forcecrc`, `#pragma forcecrc` or reacc's `CodeSys` forced (FTEF-12.5,
    /// FTEF-35.3).
    #[must_use]
    pub const fn forced_crc(&self) -> ForcedCrc {
        self.forced_crc
    }

    /// The merged definition `def` claims, by its place in [`Self::merged_rc`]'s definitions
    /// (FTEF-14.95); `None` for a definition the program made.
    #[must_use]
    pub fn merge_claim(&self, def: DefId) -> Option<usize> {
        self.merge_claims.get(&def).copied()
    }

    /// The fields FTEQCC makes of the `.union { ... };` or `.struct { ... };` whose type is at
    /// `span` of `file` (FTEF-6.40).
    #[must_use]
    pub fn field_expansion(&self, file: FileId, span: Span) -> Option<&FieldExpansion> {
        self.field_expansions.get(&(file, span))
    }

    /// Whether FTEQCC holds `def` constant, `def->constant` (FTEF-19.3).
    #[must_use]
    pub fn is_constant(&self, def: DefId) -> bool {
        self.constants.contains(&def)
    }

    /// Whether FTEQCC is asked to save `def`, `def->saved` (FTEF-19.82): the program declares
    /// it with no `nosave`.
    #[must_use]
    pub fn is_saved(&self, def: DefId) -> bool {
        self.saved.contains(&def)
    }

    /// Whether FTEQCC never strips `def`'s record, `def->nostrip`: it is declared `__used`
    /// (`else if (forceused) gd_flags |= GDF_USED;`, FTEF-21.39).
    #[must_use]
    pub fn is_kept(&self, def: DefId) -> bool {
        self.kept.contains(&def)
    }
}

/// How a module is resolved: the dialect profile and FTEQCC's autoprototyping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolveOptions {
    /// The dialect profile (PRJ-2.17). An FTEQCC dialect resolves by FTE-22.
    pub dialect: Dialect,
    /// FTEQCC's `-Fautoproto` (FTE-22.3): every top-level declaration of the module is
    /// visible to every function body. Only meaningful with an FTEQCC dialect.
    pub autoproto: bool,
    /// FTEQCC's `-Fcaseinsens` (FTEF-19.33): a name no definition has is looked up again in
    /// any case. Only meaningful with an FTEQCC dialect.
    pub case_insensitive: bool,
    /// Whether `qcfuncs` was off when FTEQCC named its core types, by the command line's
    /// `-Fno-qcfuncs` (FTEF-19.28): then `string`, `vector` and `entity` are no type names.
    pub qcfuncs_off: bool,
    /// FTEQCC's output format once every file is read, which `QCC_PR_FinishCompilation` reads
    /// for `extern` functions (FTEF-22.5); `None` when the module was not preprocessed, which
    /// checks none.
    pub target: Option<TargetFormat>,
    /// Whether the module's first file declares the GMQCC intrinsics it names (GMQ-33.1),
    /// whose definitions are intrinsics, folded as GMQCC folds them.
    pub intrinsics: Intrinsics,
    /// Under GMQCC, what the command line sets for the checks its code generation makes
    /// (GMQ-34).
    pub gmqcc: qc_preproc::GmqccCodegen,
}

/// Resolves a module from its files' lowered declarations, in compilation order (QC-23.3).
///
/// `files` is the module's file graph order; each entry is that file's [`FileDecls`]. The
/// returned [`ModuleIndex`] holds the definition list, the resolved references and the
/// diagnostics.
#[must_use]
pub fn resolve_module(files: &[FileDecls], options: ResolveOptions) -> ModuleIndex {
    Sources::default().resolve_mapped(files, options)
}

/// [`resolve_module`] of files each read at the output targets and frame rates `builds` gives
/// it, by its place in `files`, and the offsets they hold from (FTEF-25, FTEF-14.88), as
/// [`crate::Db::expanded_targets`] and [`crate::Db::expanded_frame_rates`] give them: a build
/// checks each file at the target its analysis read it at.
#[must_use]
pub fn resolve_module_at_targets(
    files: &[FileDecls],
    builds: &[FileBuild<'_>],
    options: ResolveOptions,
) -> ModuleIndex {
    let sources: Vec<FileSource<'_>> = (0..files.len())
        .map(|index| {
            let build = builds.get(index).copied().unwrap_or_default();
            FileSource {
                targets: build.targets,
                frame_rates: build.frame_rates,
                merges: build.merges,
                forced_crcs: build.forced_crcs,
                ..FileSource::default()
            }
        })
        .collect();
    let sources = Sources {
        files: &sources,
        ..Sources::default()
    };
    sources.resolve_mapped(files, options)
}

/// What one compiled file's analysis read it at, for [`resolve_module_at_targets`]: its output
/// targets (FTEF-25) and frame rates (FTEF-14.88), each with the offset it holds from.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileBuild<'a> {
    /// The output targets, as [`crate::Db::expanded_targets`] gives them.
    pub targets: &'a [(usize, OpcodeTarget)],
    /// The frame rates, as [`crate::Db::expanded_frame_rates`] gives them.
    pub frame_rates: &'a [(usize, FrameRate)],
    /// The `#merge`s, as [`crate::Db::expanded_merges`] gives them (FTEF-14.93).
    pub merges: &'a [(usize, MergeMark)],
    /// The `#forcecrc`s, as [`crate::Db::expanded_forced_crcs`] gives them (FTEF-12.5).
    pub forced_crcs: &'a [(usize, ForcedCrc)],
}

/// What [`resolve_mapped`] knows of where the files' declarations came from.
#[derive(Default)]
pub(crate) struct Sources<'a> {
    /// For each entry of the files, what was read with it. With none a span is in the file of
    /// its entry.
    pub(crate) files: &'a [FileSource<'a>],
    /// The source files whose name ends in `extensions.qc`, where FTEQCC keeps a function's
    /// first declaration (FTEF-19.7).
    pub(crate) extensions: HashSet<FileId>,
    /// Each source file's name as a message prints it, and where its lines start (FTEF-31.4).
    pub(crate) places: HashMap<FileId, FilePlace>,
    /// What the first pass prototypes (FTEF-12.18): with a second pass the first pass's
    /// [`Self::first`], else the only pass. `None` when it prototypes nothing.
    pub(crate) plan: Option<&'a ProtoPlan>,
    /// With a second pass, the first pass's files, as it read them. Without it the first pass
    /// is the files themselves, all prototyped.
    pub(crate) first: Option<FirstPass<'a>>,
}

/// An accessor member as the check stage reads it (FTEF-10.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AccessorFacts {
    /// The member's type, `acc->type`: the type of the member declared first.
    pub(crate) ty: Type,
    /// The type its setter stores, its `set` member's.
    pub(crate) set_ty: Type,
    /// Whether it has a `get` member.
    pub(crate) get: bool,
    /// Whether it has a `set` member.
    pub(crate) set: bool,
    /// The type of its index, `indexertype`, when it takes one.
    pub(crate) indexer: Option<Type>,
    /// The name of the function a read calls, `getset_func[0]`, when its `get` member gives
    /// one.
    pub(crate) getter: Option<String>,
    /// The name of the function a store calls, `getset_func[1]`.
    pub(crate) setter: Option<String>,
}

/// A source file's name as a message prints it, `s_filen`, and the offsets its lines start at.
#[derive(Clone, Debug, Default)]
pub(crate) struct FilePlace {
    /// The file's name.
    pub(crate) name: String,
    /// The offset each line starts at, the first 0.
    pub(crate) lines: Vec<usize>,
}

impl FilePlace {
    /// The line of offset `at`, counted from 1.
    pub(crate) fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|&start| start <= at)
    }
}

/// The first pass of a two-pass compile, read with the flags, warning settings and keywords
/// the first pass had (FTEF-12.11, FTEF-14.72).
pub(crate) struct FirstPass<'a> {
    /// The lowered declarations of each compiled file.
    pub(crate) files: &'a [FileDecls],
    /// What was read with each file, as the first pass read it.
    pub(crate) sources: &'a [FileSource<'a>],
}

/// What resolution reads of one compiled file besides its declarations.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FileSource<'a> {
    /// Where each span of its rendered text came from (QC-9.7).
    pub(crate) origins: Option<&'a OriginMap>,
    /// Under FTEQCC, the warning settings and the offsets they hold from (FTEF-19.22).
    pub(crate) warnings: &'a [(usize, WarningSettings)],
    /// The keywords its parser read each token with, from each offset (FTEF-20.17).
    pub(crate) keywords: &'a [(usize, Keywords)],
    /// Under FTEQCC, the output target and the opcodes it has, and the offsets they hold from
    /// (FTEF-25).
    pub(crate) targets: &'a [(usize, OpcodeTarget)],
    /// Under FTEQCC, `qcc_framerate` and the offsets it holds from (FTEF-14.88).
    pub(crate) frame_rates: &'a [(usize, FrameRate)],
    /// Under FTEQCC, the `#merge`s and the offsets they stand before (FTEF-14.93).
    pub(crate) merges: &'a [(usize, MergeMark)],
    /// Under FTEQCC, the `#forcecrc`s and `#pragma forcecrc`s and the offsets they stand before
    /// (FTEF-12.5).
    pub(crate) forced_crcs: &'a [(usize, ForcedCrc)],
    /// Under FTEQCC, the file name and line offset FTEQCC's messages give, from each offset
    /// (FTEF-14.43).
    pub(crate) message_places: &'a [(usize, String, i64)],
}

/// A function body waiting to be resolved: its file, its function, its class and the
/// declaration it is the body of.
type Pending<'a> = (
    FileId,
    DefId,
    Option<DefId>,
    &'a RawBody,
    Option<&'a RawDecl>,
);

/// Whether FTEQCC's `autoprototype` is on where a pass reads a declaration (FTEF-12.18).
#[derive(Clone, Copy)]
enum Prototyping<'a> {
    /// Never: the second pass, or a module without autoprototyping.
    Off,
    /// Always: the first pass of a module that autoprototypes from its first token.
    On,
    /// As the pragmas of the first pass set it.
    Plan(&'a ProtoPlan),
}

impl Prototyping<'_> {
    /// Whether it is on at the rendered offset `at` of compiled file `file`.
    fn at(self, file: usize, at: usize) -> bool {
        match self {
            Self::Off => false,
            Self::On => true,
            Self::Plan(plan) => plan.proto_at(file, at),
        }
    }
}

impl Sources<'_> {
    /// [`resolve_module`] for files the parser read after preprocessing, located through
    /// These sources, so every location in the index is a span of a source file.
    ///
    /// With autoprototyping FTEQCC reads the module twice (FTE-22.3, FTEF-12.18): the first pass,
    /// where `autoprototype` is on, only declares what it reads, and the second compiles it all
    /// with every name declared. A `#pragma autoproto` turns the flag on part way through the first
    /// pass, so what it reads before is compiled in full, and again in the second pass.
    pub(crate) fn resolve_mapped(
        &self,
        files: &[FileDecls],
        options: ResolveOptions,
    ) -> ModuleIndex {
        let profile = Profile::new(options);
        let two = profile.two_passes();
        let plan = match self.plan {
            Some(plan) if profile.reads_autoproto_pragmas() => Prototyping::Plan(plan),
            Some(_) | None => Prototyping::Off,
        };
        // The first pass of two is the files themselves, all prototyped, unless the preprocessor
        // kept it.
        let first_files = self.first.as_ref().map_or(files, |first| first.files);
        let first_plan = if two && self.first.is_none() {
            Prototyping::On
        } else {
            plan
        };
        let prototyped = if two || matches!(plan, Prototyping::Plan(_)) {
            prototyped(first_files, first_plan)
        } else {
            Vec::new()
        };
        let mut r = Resolver {
            index: ModuleIndex::default(),
            temps: Temps::default(),
            sources: self.files,
            places: &self.places,
            settings: None,
            keywords: Keywords::default(),
            extensions: &self.extensions,
            profile,
            use_defs: HashMap::new(),
            autoproto: false,
            externs: HashSet::new(),
            enclosing: HashMap::new(),
            unit: FileId::new(0),
            facts: Vec::new(),
            globals: HashMap::new(),
            literals: HashMap::new(),
            integer_items: HashMap::new(),
            builtin_functions: HashMap::new(),
            intrinsics: options.intrinsics,
            wanted_intrinsics: Vec::new(),
            gmqcc: options.gmqcc,
            generation: Vec::new(),
            members: files
                .iter()
                .flat_map(|f| f.members.iter().cloned())
                .collect(),
            classes: HashMap::new(),
            class_names: HashMap::new(),
            any_member: HashMap::new(),
            typedefs: HashMap::new(),
            structs: HashSet::new(),
            strict_enums: HashMap::new(),
            folded_sizes: HashMap::new(),
            aggregate_items: Vec::new(),
            enum_types: HashMap::new(),
            enum_values: HashMap::new(),
            enum_redeclared: false,
            struct_defs: HashMap::new(),
            type_defs: HashSet::new(),
            body_typedefs: Vec::new(),
            var_members: HashSet::new(),
            spawnfuncs: Vec::new(),
            accessor_bases: HashMap::new(),
            accessors: HashMap::new(),
            typedef_params: HashMap::new(),
            redefinable: HashSet::new(),
            unused: HashSet::new(),
            bodies: HashSet::new(),
            enum_next: EnumCursor::Start,
            type_names: HashSet::new(),
            functions_made: false,
            end_flags: qc_syntax::CompilerFlags::default(),
            merges_run: HashSet::new(),
            crcs_run: HashSet::new(),
            assumed: HashMap::new(),
            merge_location: None,
        };
        if two {
            // FTE-22.3: the first pass reads only the definitions, so the second, which compiles
            // the bodies, finds every top-level name already declared.
            match &self.first {
                Some(first) => {
                    r.sources = first.sources;
                    r.pass(first.files, &prototyped, false);
                    r.sources = self.files;
                }
                None => r.pass(files, &prototyped, false),
            }
            let first_pass = (r.index.diagnostics.len(), r.index.refs.len());
            r.pass(files, &[], true);
            r.drop_repeats(first_pass.0);
            r.drop_repeated_refs(first_pass.1);
        } else {
            r.pass(files, &prototyped, true);
        }
        r.finish()
    }
}

/// Each declaration of `files` as FTEQCC reads it with `autoprototype` as `proto` says: only the
/// ones it is on for, prototyped (FTEF-12.18), the others `None`.
fn prototyped(files: &[FileDecls], proto: Prototyping<'_>) -> Vec<Vec<Option<RawDecl>>> {
    // The fields declared so far, in compilation order, which a default may name (FTEF-12.22).
    let mut fields = HashSet::new();
    let mut prototyped = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let mut decls = Vec::with_capacity(file.decls.len());
        for decl in &file.decls {
            decls.push(
                proto
                    .at(index, decl.span.start)
                    .then(|| decl.prototyped(&fields)),
            );
            if matches!(decl.ty, Type::Field(_)) && !decl.type_only {
                fields.insert(decl.name.clone());
            }
        }
        prototyped.push(decls);
    }
    prototyped
}

/// The names `QCC_main` registers with `QCC_PR_NewType` that are in the table `QCC_TypeForName`
/// searches and are no `QCC_PR_ParseType` C word (FTEF-19.20, FTEF-19.33): found in any case under
/// `-Fcaseinsens`, as `Hash_GetInsensitive` finds them. `string`, `vector` and `entity` are there
/// only while `qcfuncs` is on when they are named (FTEF-19.28).
const TABLE_TYPES: [&str; 17] = [
    "void",
    "float",
    "__double",
    "__int32",
    "__uint32",
    "__int64",
    "__uint64",
    "__variant",
    "__int8",
    "__uint8",
    "__int16",
    "__uint16",
    "__bfloat",
    "__bint",
    "variant",
    "__int",
    "__uint",
];

/// What the resolver knows of an FTEQCC class (FTEF-9).
#[derive(Debug)]
struct ClassInfo {
    /// The parent class's name, if any.
    parent: Option<String>,
    /// The class's own members by name.
    members: HashMap<String, DefId>,
    /// The members of the body given, in order, each with its type and array suffix, once a
    /// body was (FTEF-9.13).
    shape: Option<Vec<(String, Type, Option<String>)>>,
}

/// A struct member as `typecmp_strict` compares it on redeclaration (FTEF-6.37): its name,
/// type, array suffixes and bitfield width.
type ComparedMember = (String, Type, Vec<String>, Option<Option<u32>>);

/// What `QCC_PR_FindStructMember` finds for a member access on a struct value (FTEF-6.42).
#[derive(Clone, Debug, PartialEq, Eq)]
enum StructMatch {
    /// The access is made on no struct value the model knows.
    NotStruct,
    /// One member, in the struct or a parent.
    One,
    /// More than one member of the named struct matches.
    Several(String),
    /// No member of the named struct or its parents.
    None(String),
}

/// A struct or union `QCC_PR_ParseStruct` made (FTEF-6.37).
#[derive(Clone, Debug)]
struct StructDef {
    /// The tag as the body wrote it, which `typecmp_strict` compares with `STRCMP` (FTEF-6.37).
    name: String,
    /// The own members of its body.
    members: Vec<StructMember>,
    /// The parent's name, as the type table keys it.
    parent: Option<String>,
    /// Whether a body defined it, else a tag named it.
    defined: bool,
    /// Whether it is a union (FTEF-6.7).
    union: bool,
    /// Whether a body wrote it or it is an array type, whose one member is unnamed (FTEF-5.2).
    origin: StructOrigin,
}

/// What the resolver knows of a definition beyond its [`Definition`], as `qcc` and FTEQCC keep
/// it in their `def_t`.
#[derive(Clone, Debug, Default)]
struct Facts {
    /// FTEQCC's `def->constant`, which the first declaration fixes (FTEF-19.3).
    constant: bool,
    /// FTEQCC's `def->saved`, which the declaration that makes it fixes (FTEF-19.82).
    saved: bool,
    /// FTEQCC's `def->arraysize`: `None` for no array (FTEF-19.8).
    array: Option<ArrayDim>,
    /// The elements its braced initialiser gives, GMQCC's `m_initlist.size()` (GMQ-28.2).
    elements: Option<usize>,
    /// The parameters of its function type (FTEF-19.6).
    params: Vec<RawParamInfo>,
    /// Under the vanilla profile, a `.vector` field's component, of `qcc`'s `type_floatfield`
    /// (QC-11.12).
    field_component: bool,
    /// `shared` (FTEF-19.11).
    shared: bool,
    /// `static` (FTEF-19.12), and the unit it is static in.
    statics: Option<FileId>,
    /// A `static` local (FTEF-19.1).
    static_local: bool,
    /// The `deprecated` reason (FTEF-19.13).
    deprecated: Option<String>,
    /// FTEQCC's `def->referenced`: a use, or a `noref` mark (FTEF-19.7).
    referenced: bool,
    /// `accumulate` (FTEF-15.5).
    accumulate: bool,
    /// Initialised with a builtin (FTEF-17.9).
    builtin: bool,
    /// For a local a `for` statement defines, the byte offset where the statement ends and
    /// the local leaves `localstable` (FTEF-19.19).
    scope_end: Option<usize>,
    /// For a `using` alias, the byte offset of its name, before which it is not found
    /// (FTEF-20.5).
    scope_start: Option<usize>,
}

struct Resolver<'a> {
    index: ModuleIndex,
    /// FTEQCC's temporaries, across the module's functions (FTEF-27.16).
    temps: Temps,
    /// What was read with each compiled file; empty when the files were parsed as written.
    sources: &'a [FileSource<'a>],
    /// Each source file's name and lines.
    places: &'a HashMap<FileId, FilePlace>,
    /// Under FTEQCC, the warning settings in force where the resolver reads (FTEF-19.22).
    settings: Option<WarningSettings>,
    /// The keywords in force where the resolver reads (FTEF-20.17).
    keywords: Keywords,
    /// The source files named `*extensions.qc` (FTEF-19.7).
    extensions: &'a HashSet<FileId>,
    /// The dialect profile and its rules.
    profile: Profile,
    /// The definition each name of the body being resolved resolved to, by where the name
    /// starts in its file's text, for the check stage.
    use_defs: HashMap<usize, DefId>,
    /// Whether FTEQCC's `autoprototype` is on where the pass reads (FTE-22.3, FTEF-12.18).
    autoproto: bool,
    /// The functions an `extern` at file level made, `def->isextern` (FTEF-22.5).
    externs: HashSet<DefId>,
    /// Each nested function's enclosing scope, whose `static` locals it sees (FTEF-18.40).
    enclosing: HashMap<DefId, Enclosing>,
    /// The compiled file, the unit a `static` is visible in (FTEF-19.12).
    unit: FileId,
    /// For each definition, what [`Facts`] holds.
    facts: Vec<Facts>,
    /// The first global definition of each name (QC-12.2), so a global lookup is direct.
    globals: HashMap<String, Vec<DefId>>,
    /// The literal each initialised global was given, for FTE-22.6.
    literals: HashMap<DefId, LiteralValue>,
    /// The value of each item of an enum of an integer base, the constant `QCC_MakeIntConst`
    /// and its kin make of it (FTEF-19.52).
    integer_items: HashMap<DefId, Constant>,
    /// For each builtin number and engine name, the definition whose builtin function FTEQCC
    /// made first with them: the one a redeclaration with them reuses (FTE-23.17).
    builtin_functions: HashMap<BuiltinFunction, DefId>,
    /// Whether the first file declares the GMQCC intrinsics (GMQ-33.1).
    intrinsics: Intrinsics,
    /// Each GMQCC intrinsic the module names that no file declares, where it is first named
    /// (GMQ-33.1).
    wanted_intrinsics: Vec<(Intrinsic, Location)>,
    /// Under GMQCC, what the command line sets for its code generation's checks (GMQ-34).
    gmqcc: qc_preproc::GmqccCodegen,
    /// The functions GMQCC generates, in the order it made them (GMQ-34.1).
    generation: Vec<generation::Generated>,
    /// The field names of every struct and accessor the module defines (FTE-14.1, FTEF-6,
    /// FTEF-10).
    members: HashSet<String>,
    /// Every class the module defines, by its type-name definition (FTEF-9).
    classes: HashMap<DefId, ClassInfo>,
    /// Each class's type-name definition, by its name.
    class_names: HashMap<String, DefId>,
    /// The first member of any class with each name, for an access whose base's class is not
    /// known (FTEF-17.3).
    any_member: HashMap<String, DefId>,
    /// The type each `typedef` names (FTEF-19.9).
    typedefs: HashMap<String, Type>,
    /// The names of the structs and unions (FTEF-19.15).
    structs: HashSet<String>,
    /// The named enums' types by their names, each its base type (FTEF-19.10, FTEF-8.6).
    enum_types: HashMap<String, Type>,
    /// The value of each name of a named enum, by the enum's name and the name's (FTEF-19.36).
    enum_values: HashMap<(String, String), f64>,
    /// Whether the enum being declared names a type already, so `QCC_PR_ParseEnum` reads its
    /// name as the base type and keeps no names under it (FTEF-19.10).
    enum_redeclared: bool,
    /// The structs and unions defined so far, by name (FTEF-6.37).
    struct_defs: HashMap<String, StructDef>,
    /// The definitions that stand for a type's name, which are no values (FTEF-19.38).
    type_defs: HashSet<DefId>,
    /// The `typedef`s of the body being resolved, each with where it stands (FTEF-19.20).
    body_typedefs: Vec<(String, Span)>,
    /// The `var` members of each class, by the class and the member's name (FTEF-19.41).
    var_members: HashSet<(DefId, String)>,
    /// Each class's spawn function the model declared, with the class (FTEF-9.5).
    spawnfuncs: Vec<(DefId, DefId)>,
    /// The base type of each accessor (FTEF-10.6).
    accessor_bases: HashMap<String, Type>,
    /// Each accessor's and class's `get` and `set` members, by the owner and the member's name
    /// (FTEF-10.3): the member's type, and whether it has each.
    accessors: HashMap<(String, String), AccessorFacts>,
    /// The named parameters of each typedef of a function type, by the type's key, which a
    /// definition of the type takes as its body's (FTEF-7.5).
    typedef_params: HashMap<String, Vec<RawParam>>,
    /// The base type of each `enum class`, whose values are of its own type (FTEF-19.10).
    strict_enums: HashMap<String, Type>,
    /// The size each global array whose size is an expression folds to, by where its
    /// declaration's name starts (FTEF-19.62).
    folded_sizes: HashMap<usize, u32>,
    /// The items of the global being declared's aggregate initialiser that are expressions,
    /// each with its type, folded once the global's uses are resolved (FTEF-34.9).
    aggregate_items: Vec<(RawValue, Type)>,
    /// The definitions whose last initialiser was `weak` or that are `accumulate`, which the
    /// next may replace (FTEF-15.5): FTEQCC's `def->weak`, which gives the next initialiser
    /// `PIF_STRONGER`, and `def->accumulate`.
    redefinable: HashSet<DefId>,
    /// The definitions marked `noref`, by qualifier or `#pragma noref`, whose initialiser a
    /// later one may replace (FTEF-17.8).
    unused: HashSet<DefId>,
    /// The functions defined with a body, which a later builtin does not replace (FTEF-17.9).
    bodies: HashSet<DefId>,
    /// The value the next name of the enum being read gets when it is given none
    /// (FTEF-19.10).
    enum_next: EnumCursor,
    /// The names declared as types so far: classes, structs, unions, typedefs, enums and
    /// accessors (FTEF-19.20).
    type_names: HashSet<String>,
    /// Whether a function has been made, by a body or a builtin, which a `#merge` after it
    /// refuses (FTEF-14.93).
    functions_made: bool,
    /// The flags in force at the end of the last file read, what FTEQCC's work after every file
    /// reads (FTEF-21.31).
    end_flags: qc_syntax::CompilerFlags,
    /// The `#merge`s run, by their compiled file and their place among its `#merge`s, so a
    /// second pass runs none again.
    merges_run: HashSet<(FileId, usize)>,
    /// The `#forcecrc`s and `CodeSys`s set, by file and position among the file's.
    crcs_run: HashSet<(FileId, crc::CrcSource, usize)>,
    /// Each merged definition no declaration has claimed yet, by its name: its place in
    /// [`ModuleIndex::merged_rc`]'s definitions (FTEF-14.95).
    assumed: HashMap<String, usize>,
    /// Where the `#merge` the merged definitions came from stands.
    merge_location: Option<Location>,
}

/// The `_x`, `_y` and `_z` suffixes of a vector's component names (QC-11.7).
const COMPONENTS: [&str; 3] = ["_x", "_y", "_z"];

/// The deepest chain of parent classes followed; a deeper or circular one stops there.
const MAX_CLASS_DEPTH: usize = 64;

/// The deepest chain of typedefs followed (FTEF-19.9).
pub(in crate::resolve) const MAX_TYPEDEF_DEPTH: usize = 64;

/// The builtins FTEQCC keeps the first declaration of when a later one gives another type,
/// with a warning (FTEF-19.7): `QCC_PR_GetDef`'s "selfish lazy hack".
const MISDECLARED_BUILTINS: [&str; 3] = ["droptofloor", "callfunction", "trailparticles"];

/// The functions a body may replace a builtin of with a warning, not an error (FTEF-19.57).
const REPLACEABLE_BUILTINS: [&str; 2] = ["anglemod", "crossproduct"];

/// Words FTEQCC reads as part of an expression rather than as names a program defines, when
/// no definition has the name: `this` and `super` in a member function, `prior` in a `__wrap`
/// function, and the intrinsics `QCC_PR_ParseRefValue` declares on demand (FTEF-17.4,
/// FTEF-19.16). `sizeof` is parsed as a term of its own (FTEF-18.12), never a name.
fn is_intrinsic(name: &str) -> bool {
    matches!(
        name,
        "this"
            | "super"
            | "prior"
            | "_length"
            | "nil"
            | "randomv"
            | "random"
            | "alloca"
            | "entnum"
            | "autocvar"
            | "used_model"
            | "used_sound"
            | "va_arg"
            | "..."
            | "_"
    )
}

/// The initialiser of a declaration, as redeclaration sees it (QC-11.5, FTE-22.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum Init<'a> {
    /// It has none.
    Uninitialized,
    /// It has one whose value FTEQCC does not compare: an expression, an aggregate, a body,
    /// or any under the vanilla profile (QCD-3.6).
    Opaque,
    /// It has a single literal value.
    Literal(&'a LiteralValue),
}

impl<'a> Init<'a> {
    /// The initialiser of a declaration that is `initialized`, with `literal` its value when
    /// it is a literal.
    pub(in crate::resolve) const fn of(
        initialized: bool,
        literal: Option<&'a LiteralValue>,
    ) -> Self {
        match (initialized, literal) {
            (false, _) => Self::Uninitialized,
            (true, None) => Self::Opaque,
            (true, Some(literal)) => Self::Literal(literal),
        }
    }

    /// Whether the declaration has an initialiser.
    pub(in crate::resolve) const fn is_initialized(self) -> bool {
        !matches!(self, Self::Uninitialized)
    }

    /// The literal value, when it is one.
    pub(in crate::resolve) const fn literal(self) -> Option<&'a LiteralValue> {
        match self {
            Self::Literal(literal) => Some(literal),
            Self::Uninitialized | Self::Opaque => None,
        }
    }
}

/// Whether two function types' parameter lists are the same under FTEQCC's `typecmp`, beside
/// the types the model compares: two default values, where both have one, must be equal
/// (FTEF-19.6).
fn defaults_agree(a: &[RawParamInfo], b: &[RawParamInfo]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| match (&a.default_literal, &b.default_literal) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        })
}

/// A redeclaration of a name already defined: what the earlier definition is, and what the
/// new declaration says.
struct Redeclaration<'r> {
    existing: DefId,
    name: &'r str,
    ty: &'r Type,
    location: Location,
    init: Init<'r>,
    params: &'r [RawParamInfo],
    array: Option<ArrayDim>,
}

/// What a redeclaration's type check concluded (FTEF-19.7).
enum TypeCheck {
    /// The types agree, or FTEQCC accepts the difference.
    Same,
    /// FTEQCC keeps the first declaration and ignores this one.
    Ignored,
    /// The earlier definition is replaced by a new one (a `noref` variable).
    Replaced,
    /// A type mismatch, reported.
    Mismatch,
}

impl<'a> Resolver<'a> {
    /// One FTEQCC pass over `files`, whose declarations `prototyped` replaces where it holds
    /// one (FTEF-12.18). The last pass is the one the module is compiled by: its bodies stay in
    /// the index and its lowering diagnostics are reported. An earlier pass leaves in the index
    /// only the declarations (FTEF-12.19), and the diagnostics it found, which the last pass
    /// finds again and [`Self::drop_repeats`] removes.
    fn pass(&mut self, files: &'a [FileDecls], prototyped: &'a [Vec<Option<RawDecl>>], last: bool) {
        self.enum_next = EnumCursor::Start;
        for (index, file) in files.iter().enumerate() {
            let file_id = FileId::new(index);
            self.unit = file_id;
            if last {
                for d in &file.diagnostics {
                    self.settle(d.span.start);
                    let location = self.at(file_id, d.span);
                    self.report(d.code, location, d.message.clone());
                }
            }
            for accessor in &file.accessors {
                let facts = self
                    .accessors
                    .entry((accessor.owner.clone(), accessor.name.clone()))
                    .or_insert_with(|| AccessorFacts {
                        ty: accessor.ty.clone(),
                        set_ty: accessor.ty.clone(),
                        get: false,
                        set: false,
                        indexer: accessor.indexer.clone(),
                        getter: None,
                        setter: None,
                    });
                if facts.indexer.is_none() {
                    facts.indexer.clone_from(&accessor.indexer);
                }
                if accessor.set {
                    facts.set = true;
                    facts.set_ty = accessor.ty.clone();
                    facts.setter.clone_from(&accessor.function);
                } else {
                    facts.get = true;
                    facts.getter.clone_from(&accessor.function);
                }
            }
            let protos = prototyped.get(index);
            let mut tags = file.struct_tags.iter().peekable();
            let mut structs = file.structs.iter().peekable();
            for (at, written) in file.decls.iter().enumerate() {
                let proto = protos.and_then(|p| p.get(at)).and_then(Option::as_ref);
                let decl = proto.unwrap_or(written);
                self.autoproto = proto.is_some();
                // FTEF-19.20: a struct's tag is a type from where it is written.
                while let Some((tag, _)) = tags.next_if(|(_, from)| *from < decl.span.end) {
                    self.type_names.insert(tag.clone());
                }
                self.declare_structs_before(file_id, &mut structs, decl.span.end);
                self.run_merges(file_id, decl.span.start);
                self.force_crcs(file_id, file, decl.span.start);
                self.settle(decl.span.start);
                // FTEF-12.6: `noref` marks a definition found again unused before its
                // initialiser is read (`if (noref) def->unused = true;`), so no initialiser it had
                // is compared with the new one.
                if decl.is_noref()
                    && let Some(def) = self.lookup_global(&decl.name)
                {
                    self.unused.insert(def);
                }
                // FTEF-19.62: the size is read, and folded, before the definition is made.
                let (size, uses) = if last {
                    self.fold_array_length(file_id, decl)
                } else {
                    (None, decl.uses.iter().collect())
                };
                if let Some(size) = size {
                    self.folded_sizes.insert(decl.span.start, size);
                }
                // GMQ-15.2: a builtin number written as an expression is folded too.
                let uses = if last {
                    self.fold_builtin_number(file_id, decl, uses)
                } else {
                    uses
                };
                let pending = self.declare_top_level(file_id, decl);
                // FTEF-14.93: a body or a builtin makes a function.
                if proto.is_none()
                    && (decl.body().is_some()
                        || decl.reacc_function
                        || matches!(decl.literal(), Some(LiteralValue::Builtin { .. })))
                {
                    self.functions_made = true;
                }
                // FTEF-12.6: `#pragma noref` holds from where it stands to the next one,
                // across files, as the definition's flags hold it.
                if decl.is_noref()
                    && let Some(def) = self.lookup_global(&decl.name)
                {
                    self.unused.insert(def);
                }
                if decl.enum_item.is_none() {
                    let uses: Vec<RawUse> = uses.into_iter().cloned().collect();
                    self.resolve_uses(file_id, None, &uses);
                    let items = std::mem::take(&mut self.aggregate_items);
                    if last {
                        self.check_global_initialiser(file_id, decl);
                        self.fold_aggregate_items(file_id, decl, items);
                    }
                }
                // FTEF-6.37: the structs a body writes are made as it is read, before its
                // statements are checked.
                if let Some(body) = decl.body().and_then(|body| body.syntax.as_ref()) {
                    self.declare_structs_before(file_id, &mut structs, body.syntax().span().end);
                }
                for pending in pending {
                    if last {
                        self.resolve_pending(pending);
                    } else {
                        self.resolve_discarded(pending);
                    }
                }
            }
            // The structs a last body writes, and any after the last declaration.
            self.declare_structs_before(file_id, &mut structs, usize::MAX);
            // A `#merge` after the file's last declaration.
            self.run_merges(file_id, usize::MAX);
            self.end_flags = file.end_flags;
            self.force_crcs(file_id, file, usize::MAX);
        }
        self.autoproto = false;
    }

    /// Removes the references after the first `earlier` that are among them, which the last
    /// pass made again.
    fn drop_repeated_refs(&mut self, earlier: usize) {
        let later = self.index.refs.split_off(earlier);
        let found = self.index.refs.clone();
        self.index
            .refs
            .extend(later.into_iter().filter(|r| !found.contains(r)));
    }

    /// Removes the diagnostics after the first `earlier` that are among them, which the last
    /// pass found again.
    fn drop_repeats(&mut self, earlier: usize) {
        let later = self.index.diagnostics.split_off(earlier);
        let found = self.index.diagnostics.clone();
        self.index
            .diagnostics
            .extend(later.into_iter().filter(|d| !found.contains(d)));
    }

    fn finish(mut self) -> ModuleIndex {
        self.check_undefined_functions();
        self.make_intrinsics();
        self.generate_functions();
        self.record_shapes();
        let parents: HashMap<DefId, DefId> = self
            .class_names
            .values()
            .filter_map(|&class| Some((class, self.parent_of(class)?)))
            .collect();
        self.index.class_names = self.class_names.clone();
        self.index.class_parents = parents;
        self.write_spawn_functions();
        self.index
    }
}

/// Where a definition being declared comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::resolve) enum Origin {
    /// A declaration in the source.
    #[default]
    Source,
    /// A component `_x`, `_y` or `_z` of a vector being declared (QC-11.7).
    Component,
}

/// What FTEQCC's rules read of a declaration when they make or redeclare its definition.
#[derive(Default)]
struct DeclFacts<'d> {
    /// Where it comes from.
    origin: Origin,
    /// Whether the caller made the type and array checks of a redeclaration already.
    checked: bool,
    /// `GDF_CONST` (FTEF-19.3).
    constant: bool,
    /// `GDF_SAVED` (FTEF-19.82): a declaration of the program's with no `nosave`.
    saved: bool,
    /// The first array dimension (FTEF-19.8).
    array: Option<ArrayDim>,
    /// The function type's parameters (FTEF-19.6).
    params: &'d [RawParamInfo],
    /// The unit of a `static` (FTEF-19.12).
    statics: Option<FileId>,
    /// The `deprecated` reason (FTEF-19.13).
    deprecated: Option<&'d str>,
}

/// What FTEQCC's rules read of a parameter or local.
#[derive(Clone, Copy, Default)]
struct ScopedFacts {
    /// Where it comes from.
    origin: Origin,
    /// The first array dimension (FTEF-19.8).
    array: Option<ArrayDim>,
    /// `static` (FTEF-19.12).
    statics: bool,
    /// `extern`, a lookup of a definition made elsewhere rather than a new one (FTEF-19.59).
    external: bool,
    /// Whether `subscope` is on where it is declared, so a local of the name found again is
    /// a new one (FTEF-21.12).
    subscope: bool,
}

/// What [`Resolver::declare_special`] did with a top-level declaration.
enum Special<'a> {
    /// It declared it, with the function bodies it brings.
    Declared(Vec<Pending<'a>>),
    /// It is a plain definition, whose qualifiers' warnings ended it when `qualifier_fatal`.
    Plain { qualifier_fatal: bool },
}

/// Where the count of the enum being read is (FTEF-19.10).
#[derive(Clone, Copy, Debug)]
enum EnumCursor {
    /// At its first name: 0, or 1 for `enumflags`.
    Start,
    /// At this value.
    Known(f64),
    /// After a value the model does not compute.
    Unknown,
}

/// A fatal error reported: FTEQCC's `QCC_PR_ParseError`, after which it reads nothing more of
/// the declaration.
struct Fatal;

/// What holds a definition an initialiser initialises, which decides FTEF-19.3's constness
/// check.
#[derive(Clone, Copy)]
enum Holder {
    /// A global.
    Global,
    /// A `static` local.
    Static(Scope),
    /// A `const` local.
    Const(Scope),
    /// Any other local, whose initialiser is only cast (FTEF-19.3).
    Local(Scope),
}

/// What a name use resolves to.
enum Found {
    /// A definition: the use is a reference to it.
    Def(DefId),
    /// No definition, and no error: a member that is no definition, or an intrinsic.
    Nothing,
    /// Nothing, with an error of its own (FTEF-19.16).
    Error(Code, String),
    /// Nothing: "Unknown value" (QCD-4.1).
    Unknown,
    /// An intrinsic no definition names, which `QCC_PR_ParseRefValue` defines as a global
    /// function of its name (FTEF-17.22).
    Intrinsic,
}

/// Where a nested function is declared in the function around it (FTEF-18.40).
#[derive(Clone, Copy)]
struct Enclosing {
    /// The scope of the function around it, at the nested function's declaration.
    scope: Scope,
    /// The definitions made before it, beyond which the outer function's locals are not yet
    /// declared.
    end: usize,
}

/// The function whose body is being resolved, where its locals start in the definition
/// list, and the class it is a member function of.
#[derive(Clone, Copy)]
struct Scope {
    owner: DefId,
    /// The compiled file the body is in, whose text [`Self::at`] is an offset of.
    file: FileId,
    locals_start: usize,
    class: Option<DefId>,
    /// The byte offset the lookup is made at, which a `for` statement's locals are found
    /// before the end of (FTEF-19.19).
    at: usize,
    /// Whether the body is a member function's written in its class, compiled where it
    /// stands (FTEF-17.16).
    inline_member: bool,
}
