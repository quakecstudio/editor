// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef

//! What resolution makes: the definitions of a module, what each name refers to, the checked
//! bodies and the diagnostics.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qc_diag::Span;
use qc_preproc::ForcedCrc;

use super::shape::{FieldExpansion, RecordShape, Scalar, StructShape};
use super::{COMPONENTS, FileDiagnostic};
use crate::check::TypedBody;
use crate::file_lists::FileLists;
use crate::intrinsic::IntrinsicFiles;
use crate::resolve::MAX_CLASS_DEPTH;
use crate::resolve::merge::MergedProgs;
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{FunctionType, Type};

/// A module's resolved semantic index: its definitions, references and diagnostics.
///
/// Built by [`resolve_module`](crate::resolve_module) from the module's files in compilation order. Go-to-definition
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
    /// The globals declared `shared`, `def->shared`, which the programs of one machine have in
    /// common (FTEF-19.95).
    pub(crate) shared: HashSet<DefId>,
    /// The functions an `extern` at file level made, `def->isextern` (FTEF-22.5).
    pub(crate) externs: HashSet<DefId>,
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

    /// Whether `def` is declared `shared`, `def->shared` (FTEF-19.95).
    #[must_use]
    pub fn is_shared(&self, def: DefId) -> bool {
        self.shared.contains(&def)
    }

    /// Whether an `extern` at file level made the function `def`, whose body is another
    /// program's, `def->isextern` (FTEF-22.5).
    #[must_use]
    pub fn is_extern(&self, def: DefId) -> bool {
        self.externs.contains(&def)
    }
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
