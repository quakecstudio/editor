// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs

//! Structs and unions: their definitions, redeclaration and members (FTEF-6).

use std::rc::Rc;

use qc_diag::{Code, Span};

use crate::check::{SizeReader, StructMemberFacts};
use crate::lower::{ArrayDim, IntConst, MemberBase, RawStruct, StructMember, StructOrigin};
use crate::resolve::body::{ScopedFacts, SizeRead};
use crate::resolve::global::DeclFacts;
use crate::resolve::global::initialiser::Init;
use crate::resolve::resolver::Resolver;
use crate::resolve::scope::Scope;
use crate::resolve::{ExpandedField, FieldExpansion, MAX_CLASS_DEPTH};
use crate::symbol::{DefKind, FileId, Location};
use crate::ty::{SimpleType, Type};

/// A struct member as `typecmp_strict` compares it on redeclaration (FTEF-6.37): its name,
/// type, array suffixes and bitfield width.
pub(in crate::resolve) type ComparedMember = (String, Type, Vec<String>, Option<Option<u32>>);

/// What `QCC_PR_FindStructMember` finds for a member access on a struct value (FTEF-6.42).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum StructMatch {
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
pub(in crate::resolve) struct StructDef {
    /// The tag as the body wrote it, which `typecmp_strict` compares with `STRCMP` (FTEF-6.37).
    pub(in crate::resolve) name: String,
    /// The own members of its body.
    pub(in crate::resolve) members: Vec<StructMember>,
    /// The parent's name, as the type table keys it.
    pub(in crate::resolve) parent: Option<String>,
    /// Whether a body defined it, else a tag named it.
    pub(in crate::resolve) defined: bool,
    /// Whether it is a union (FTEF-6.7).
    pub(in crate::resolve) union: bool,
    /// Whether a body wrote it or it is an array type, whose one member is unnamed (FTEF-5.2).
    pub(in crate::resolve) origin: StructOrigin,
}

/// Where `QCC_PR_ExpandUnionToFields` declares its fields: `pr_scope`, the function it is in,
/// if any (FTEF-6.40).
#[derive(Clone, Copy)]
pub(in crate::resolve) enum ExpansionScope {
    /// At file level: global fields.
    Global,
    /// In a function's body: its locals.
    Local(Scope),
}

/// The fields an expansion has made so far, and where and from what it makes them.
struct Expanding<'f> {
    /// The fields made, in order.
    fields: &'f mut Vec<ExpandedField>,
    /// Where it declares them.
    scope: ExpansionScope,
    /// The declaration's location.
    location: Location,
}

impl<'a> Resolver<'a> {
    /// Declares the structs of `structs` made before `end`, in order. The structs a function's
    /// body writes are its own: a run of them is declared together and checked, each taken out
    /// at its block's `}` as `QCC_PR_ParseStatement` takes the types made since the `{` out of
    /// `typedeftable` (FTEF-6.37), and the file's types are restored after the run. Each is
    /// kept under its own name ([`RawStruct::block_type_name`]), which the types its block
    /// writes name it by.
    pub(in crate::resolve) fn declare_structs_before(
        &mut self,
        file: FileId,
        structs: &mut std::iter::Peekable<std::slice::Iter<'a, RawStruct>>,
        end: usize,
    ) {
        while let Some(first) = structs.next_if(|st| st.end <= end) {
            let Some(block_end) = first.scope.block_end() else {
                self.declare_struct(file, first);
                continue;
            };
            let saved = self.types.struct_defs.clone();
            let mut open = vec![(block_end, saved.clone())];
            let mut kept = Vec::new();
            self.declare_struct(file, first);
            self.keep_block_struct(first, &mut kept);
            while let Some((st, block_end)) = structs
                .peek()
                .filter(|st| st.end <= end)
                .and_then(|st| Some((*st, st.scope.block_end()?)))
            {
                structs.next();
                while let Some((closed, _)) = open.last()
                    && *closed <= st.at
                {
                    if let Some((_, before)) = open.pop() {
                        self.types.struct_defs = before;
                        self.types.struct_defs.extend(kept.iter().cloned());
                    }
                }
                if open
                    .last()
                    .is_none_or(|(innermost, _)| *innermost != block_end)
                {
                    open.push((block_end, self.types.struct_defs.clone()));
                }
                self.declare_struct(file, st);
                self.keep_block_struct(st, &mut kept);
            }
            self.types.struct_defs = saved;
            self.types.struct_defs.extend(kept);
        }
    }

    /// Keeps the struct `st` a body wrote, just declared under its tag, under its own name as
    /// well, in the type table and in `kept` (FTEF-6.37).
    /// An anonymous one is kept by the name it is declared with, which is its own.
    fn keep_block_struct(&mut self, st: &RawStruct, kept: &mut Vec<(String, StructDef)>) {
        let (own, declared) = match st.name.as_deref() {
            Some(tag) => {
                let Some(own) = st.block_type_name() else {
                    return;
                };
                (own, tag.to_owned())
            }
            None if st.body && st.scope.block_end().is_some() => (st.tag.clone(), st.tag.clone()),
            None => return,
        };
        let Some(def) = self
            .types
            .struct_defs
            .get(&self.type_key(&declared))
            .cloned()
        else {
            return;
        };
        let key = self.type_key(&own);
        self.types.struct_defs.insert(key.clone(), def.clone());
        self.types.names.insert(own);
        kept.push((key, def));
    }

    /// FTEF-5.2: the array type `QCC_GenArrayType` makes, a union of one unnamed member, made
    /// once, the first time a declaration needs it, its size folded (FTEF-6.36).
    fn declare_array_type(&mut self, file: FileId, st: &RawStruct) {
        if let Some(name) = &st.name {
            self.types.names.insert(name.clone());
            let key = self.type_key(name);
            if self.types.struct_defs.contains_key(&key) {
                return;
            }
            let members = self.fold_member_sizes(file, &st.members);
            self.types
                .struct_defs
                .entry(key)
                .or_insert_with(|| StructDef {
                    name: name.clone(),
                    members,
                    parent: None,
                    defined: true,
                    union: true,
                    origin: StructOrigin::ArrayType,
                });
        }
    }

    /// `QCC_PR_ParseStruct` (FTEF-6.7 to FTEF-6.9, FTEF-6.37): a struct's parent, its redefinition and its
    /// members. A struct a function's body writes lasts to the block's end and is not followed
    /// here.
    #[expect(
        clippy::too_many_lines,
        reason = "QCC_PR_ParseStruct's checks in its order, read as one function"
    )]
    pub(in crate::resolve) fn declare_struct(&mut self, file: FileId, st: &RawStruct) {
        if !self.profile.type_declarations() {
            return;
        }
        if st.origin == StructOrigin::ArrayType {
            self.declare_array_type(file, st);
            return;
        }
        let location = self.at(file, st.span);
        let mut parent_key = None;
        if let Some((parent, _)) = &st.parent {
            // `QCC_TypeForName(parentname)` follows a typedef to the struct it names.
            let parent = match self.resolved(&Type::Named(parent.as_str().into())) {
                Type::Named(n) => n
                    .strip_prefix("struct ")
                    .or_else(|| n.strip_prefix("union "))
                    .unwrap_or(&n)
                    .to_owned(),
                _ => parent.clone(),
            };
            let parent = &parent;
            let key = self.type_key(parent);
            // The struct's own name is no type yet (`newt = QCC_TypeForName(tname)` comes after
            // the parent): `struct S : S` is "not yet defined".
            let is_struct = self.types.struct_defs.contains_key(&key)
                || (st.scope.block_end().is_some()
                    && self.types.names.contains(parent.as_str())
                    && !self.other_sized_type_named(parent));
            let own = st.name.as_deref().is_some_and(|n| self.type_key(n) == key);
            let known = is_struct
                || matches!(
                    parent.as_str(),
                    "void" | "float" | "vector" | "string" | "entity"
                )
                || (!own && self.is_type_name(parent, &[], st.at));
            if !known {
                self.report(
                    Code::E0247,
                    location,
                    format!("Parent type {parent} was not yet defined"),
                );
                return;
            }
            if !is_struct {
                self.report(
                    Code::E0248,
                    location,
                    format!("Parent type {parent} is not a struct"),
                );
                return;
            }
            parent_key = Some(key);
        }
        let name = st.name.as_deref();
        // A struct with no tag is keyed by where its keyword stands (FTEF-6.12).
        let key = name
            .map(|n| self.type_key(n))
            .or_else(|| st.body.then(|| self.type_key(&st.tag)));
        let known = key
            .as_ref()
            .and_then(|k| self.types.struct_defs.get(k))
            .cloned();
        let sized = name.is_some_and(|n| self.sized_type_named(n));
        if let Some(def) = &known
            && (def.defined || def.parent.is_some())
            && let Some(parent_key) = &parent_key
            && def.parent.as_ref() != Some(parent_key)
        {
            self.report(
                Code::E0249,
                location,
                "Redeclaration of struct with different parent type".to_owned(),
            );
            return;
        }
        if !st.body {
            if let (Some(key), None) = (&key, &known) {
                self.types.struct_defs.insert(
                    key.clone(),
                    StructDef {
                        name: name.unwrap_or_default().to_owned(),
                        members: Vec::new(),
                        parent: parent_key,
                        defined: false,
                        union: st.union,
                        origin: StructOrigin::Written,
                    },
                );
            }
            return;
        }
        let members: Vec<&StructMember> = st.members.iter().collect();
        self.check_struct_members(file, location, st, &members);
        // FTEF-6.16: "static members are technically just funny-named globals", `S::NAME`.
        if let Some(owner) = name {
            for member in st.members.iter().filter(|m| m.is_static) {
                let global = format!("{owner}::{}", member.name);
                let at = self.at(file, member.span);
                let kind = member.ty.top_level_kind();
                let init = if member.initialized {
                    Init::Opaque
                } else {
                    Init::Uninitialized
                };
                self.declare_global(&global, &member.ty, kind, at, init);
            }
        }
        // `oldparm = QCC_PR_FindStructMember(newt, parmname, &ofs, &bitofs)`: a member the
        // parent has with the name and type is the parent's, not counted, so a body of such
        // members alone "has no members" (FTEF-6.7).
        if let Some(parent_key) = &parent_key
            && !st.members.is_empty()
            && st
                .members
                .iter()
                .all(|m| self.parent_has_member(parent_key, m))
        {
            let kind = if st.union { "union" } else { "struct" };
            let message = format!("{kind} {} has no members", name.unwrap_or_default());
            self.report(Code::E0243, location, message);
            return;
        }
        let owned = self.fold_member_sizes(file, &st.members);
        // `if (STRCMP(a->name, b->name)) return 1;`: the tags are compared exactly, so under
        // `-Fcaseinsens` a body given again under another spelling of the tag differs.
        // A `static` member is a global, among the members compared no more than counted.
        let compared = |members: &[StructMember]| -> Vec<ComparedMember> {
            members
                .iter()
                .filter(|m| !m.is_static)
                .map(|m| (m.name.clone(), m.ty.clone(), m.array.clone(), m.bits))
                .collect()
        };
        let same = |old: &StructDef| {
            old.name == name.unwrap_or_default() && compared(&old.members) == compared(&owned)
        };
        if sized
            && let Some(old) = known.as_ref()
            && !same(old)
        {
            let kind = if st.union { "union" } else { "struct" };
            self.report(
                Code::E0246,
                location,
                format!("{kind} {} redeclared differently", name.unwrap_or_default()),
            );
            return;
        }
        if sized && known.is_none() {
            // A type of another kind has the name, which no body of ours equals.
            let kind = if st.union { "union" } else { "struct" };
            self.report(
                Code::E0246,
                location,
                format!("{kind} {} redeclared differently", name.unwrap_or_default()),
            );
            return;
        }
        if let Some(key) = key {
            self.types.struct_defs.insert(
                key,
                StructDef {
                    name: name.unwrap_or_default().to_owned(),
                    members: owned,
                    parent: parent_key,
                    defined: true,
                    union: st.union,
                    origin: StructOrigin::Written,
                },
            );
        }
    }

    /// FTEF-6.36: `members` with each array size that is a name or another expression folded
    /// as `QCC_PR_IntConstExpr` folds it, at global scope (FTEF-19.62); one that folds to no
    /// constant is left as it is written.
    fn fold_member_sizes(&mut self, file: FileId, members: &[StructMember]) -> Vec<StructMember> {
        let mut folded = Vec::with_capacity(members.len());
        for member in members {
            let mut member = member.clone();
            for (size, source) in member.sizes.iter_mut().zip(&member.size_sources) {
                let Some(source) = source else {
                    continue;
                };
                // A member's name that is no constant, and its literal that is no integer, are
                // refused already (`check_member_sizes`); a definition's are read here.
                let definition = source.reader == SizeReader::DefArray;
                let folds = match &*size {
                    IntConst::Name(name) => definition || self.names_constant(name),
                    IntConst::NotInteger => definition,
                    IntConst::Unfolded => true,
                    IntConst::Integer(_) => false,
                };
                if !folds {
                    continue;
                }
                let read = SizeRead {
                    reader: source.reader,
                    flags: source.flags,
                    written: &source.written,
                };
                if let Some(n) = self.fold_size(file, &source.expr, &source.uses, &read) {
                    *size = IntConst::Integer(i64::from(n));
                }
            }
            member.nested = self.fold_member_sizes(file, &member.nested);
            folded.push(member);
        }
        folded
    }

    /// Whether the struct of `parent_key`, or one of its parents, has a member named and typed
    /// as `member` is (`QCC_PR_FindStructMember`, FTEF-6.42).
    pub(in crate::resolve) fn parent_has_member(
        &self,
        parent_key: &str,
        member: &StructMember,
    ) -> bool {
        let mut current = Some(parent_key.to_owned());
        for _ in 0..MAX_CLASS_DEPTH {
            let Some(key) = &current else {
                return false;
            };
            let Some(def) = self.types.struct_defs.get(key) else {
                return false;
            };
            if def.members.iter().any(|m| {
                let same_name = if self.profile.case_insensitive() {
                    m.name.eq_ignore_ascii_case(&member.name)
                } else {
                    m.name == member.name
                };
                same_name && m.ty == member.ty && m.array == member.array
            }) {
                return true;
            }
            current.clone_from(&def.parent);
        }
        false
    }

    /// The checks of a struct's members (FTEF-6.7): each member's type is one, and a bitfield's
    /// is an integer's.
    pub(in crate::resolve) fn check_struct_members(
        &mut self,
        file: FileId,
        location: Location,
        st: &RawStruct,
        members: &[&StructMember],
    ) {
        for member in members {
            if self.check_type_names(&member.ty, &[], st.at, location) {
                return;
            }
            // FTEF-6.29: a type with no name after it, but a struct's or union's, which nests
            // its members.
            if member.name.is_empty() && !self.is_struct_type(&member.ty) {
                let message = format!(
                    "declaration does not declare anything ({})",
                    self.type_name(&member.ty)
                );
                self.report(Code::W0204, location, message);
                continue;
            }
            // FTEF-6.9: the width is `QCC_PR_IntConstExpr()`'s, whose names are values and
            // whose literal is an integer ("Value is not an integer constant").
            self.resolve_uses(file, None, &member.width_uses);
            // A name is a constant only if it names one (FTEF-6.30).
            let variable_width = matches!(
                &member.width_const,
                Some(IntConst::Name(name)) if !self.names_constant(name)
            );
            if !member.width_integer || variable_width {
                self.report(
                    Code::E0262,
                    location,
                    "Value is not an integer constant".to_owned(),
                );
                return;
            }
            if self.check_member_sizes(location, &member.sizes) {
                return;
            }
            // FTEF-19.41: a `virtual` function member is `Struct::member`, a function with no
            // body unless one follows.
            // `type->type` is the type a typedef names.
            let function = self.resolved(&member.ty).is_function();
            if member.is_virtual && function && !member.initialized {
                let owner = st.name.as_deref().unwrap_or("<struct>");
                let message = format!("function {owner}::{} has no body", member.name);
                self.report(Code::E0211, location, message);
                return;
            }
            if member.bits.is_some_and(|width| {
                width.is_some_and(|w| i32::from_le_bytes(w.to_le_bytes()) > 64)
            }) {
                self.report(Code::E0250, location, "too many bits".to_owned());
                return;
            }
            if self.incomplete_struct(&member.ty, st.name.as_deref()) {
                let message = format!("type {} not fully defined yet", member.ty.fteqcc_name());
                self.report(Code::E0255, location, message);
                return;
            }
            // FTEF-6.29: `(isnonvirt || isvirt) && type->type != ev_function`, which goes on.
            if member.is_virtual && !function {
                let message = "[non]virtual members must be functions".to_owned();
                self.report(Code::E0369, location, message);
            }
            if member.bits.is_some() && !self.bitfield_type(&member.ty) {
                self.report(
                    Code::E0250,
                    location,
                    "bitfields must be integer types".to_owned(),
                );
                return;
            }
        }
    }

    /// Whether the global `name` is a constant (`QCC_PR_IntConstExpr` reads a constant's value).
    fn names_constant(&self, name: &str) -> bool {
        self.lookup_global(name)
            .is_some_and(|def| self.defs.facts.get(def.index()).is_some_and(|f| f.constant))
    }

    /// FTEF-6.36: each array size of a struct member, `QCC_PR_IntConstExpr()`, is an integer
    /// constant, a name the module defines among them, and no 0. Returns whether one was
    /// reported, a fatal error.
    fn check_member_sizes(&mut self, location: Location, sizes: &[IntConst]) -> bool {
        for size in sizes {
            match size {
                IntConst::Integer(0) => {
                    let message = "cannot cope with 0-sized arrays".to_owned();
                    self.report(Code::E0356, location, message);
                    return true;
                }
                IntConst::NotInteger => {
                    let message = "Value is not an integer constant".to_owned();
                    self.report(Code::E0262, location, message);
                    return true;
                }
                // FTEF-6.30: an unknown name is defined a global `variant` as it is read, a
                // variable no constant.
                IntConst::Name(name) if !self.names_constant(name) => {
                    if self.lookup_global(name).is_none() {
                        self.report(Code::E0301, location, format!("Unknown value \"{name}\"."));
                        self.define_variant(name, None, location);
                    }
                    let message = "Value is not an integer constant".to_owned();
                    self.report(Code::E0262, location, message);
                    return true;
                }
                IntConst::Integer(_) | IntConst::Name(_) | IntConst::Unfolded => {}
            }
        }
        false
    }

    /// Whether `ty` is a struct or union a member cannot hold yet, one with no body so far or
    /// the one being defined (`type == newt || ((type->type == ev_struct ||
    /// type->type == ev_union) &&
    /// !type->size)`, FTEF-6.7).
    pub(in crate::resolve) fn incomplete_struct(&self, ty: &Type, own: Option<&str>) -> bool {
        let Type::Named(name) = ty else {
            return false;
        };
        let tagged = name
            .strip_prefix("struct ")
            .or_else(|| name.strip_prefix("union "))
            .map(str::trim);
        let bare = tagged.unwrap_or(name);
        if bare.starts_with("{}") {
            // A body with no tag, `struct { ... }`, has its size.
            return false;
        }
        let key = self.type_key(bare);
        if own.is_some_and(|own| self.type_key(own) == key) {
            return true;
        }
        match self.types.struct_defs.get(&key) {
            Some(def) => !def.defined,
            None => tagged.is_some() && !self.other_sized_type_named(bare),
        }
    }

    /// The tag a struct the type table knows as `bare` was written with: a body's struct's,
    /// kept under a name of its own, prints as its tag (FTEF-6.37).
    pub(in crate::resolve) fn struct_tag<'n>(&'n self, bare: &'n str) -> &'n str {
        self.types
            .struct_defs
            .get(&self.type_key(bare))
            .map_or(bare, |def| def.name.as_str())
    }

    /// The struct or union a type name names, `struct S` or `S`, when it is one: written with
    /// its keyword, with or without a body (`QCC_PR_ParseStruct` returns the type of a tag,
    /// FTEF-6.8), or the name of one declared.
    pub(in crate::resolve) fn struct_type_name<'n>(&self, name: &'n str) -> Option<&'n str> {
        let tagged = name
            .strip_prefix("struct ")
            .or_else(|| name.strip_prefix("union "));
        let bare = tagged.unwrap_or(name);
        if tagged.is_some() {
            // `QCC_TypeForName(tname)`: a name that is another sized type is that type, so
            // `struct float` is `float`.
            return (bare.starts_with('{') || !self.other_sized_type_named(bare)).then_some(bare);
        }
        self.types
            .struct_defs
            .contains_key(&self.type_key(bare))
            .then_some(bare)
    }

    /// How many members of `members` are named `name`, in any case under `-Fcaseinsens`, those
    /// of an anonymous struct or union member among them, each one counted (FTEF-6.42).
    fn matching_members(&self, members: &[StructMember], name: &str, depth: usize) -> usize {
        let Some(depth) = depth.checked_sub(1) else {
            return 0;
        };
        let mut found: usize = 0;
        for m in members {
            let here = if m.name.is_empty() {
                self.matching_members(&m.nested, name, depth)
            } else {
                usize::from(self.same_member_name(&m.name, name))
            };
            found = found.saturating_add(here);
        }
        found
    }

    /// Whether `ty` is a struct or union (FTEF-9.11, FTEF-6.12).
    pub(in crate::resolve) fn is_struct_type(&self, ty: &Type) -> bool {
        matches!(ty, Type::Named(n) if self.struct_type_name(n).is_some())
    }

    /// The struct a member access is made on, when a name's type is one (FTEF-6.5), and whether
    /// more than one of its own members (the nearest struct with one) is named `name`, or by it
    /// in any case under `-Fcaseinsens`: `QCC_PR_FindStructMember`'s "multiple members found
    /// matching" (FTEF-6.42).
    pub(in crate::resolve) fn struct_matches(
        &self,
        scope: Option<Scope>,
        base: &MemberBase,
        name: &str,
    ) -> StructMatch {
        if !self.profile.type_declarations() {
            return StructMatch::NotStruct;
        }
        let MemberBase::Name(base) = base else {
            return StructMatch::NotStruct;
        };
        let Some(def) = self.lookup(scope, base) else {
            return StructMatch::NotStruct;
        };
        // FTE-13: an array's member is its `length`, no member of its elements' struct.
        if self
            .defs
            .facts
            .get(def.index())
            .is_some_and(|f| f.array.is_some())
        {
            return StructMatch::NotStruct;
        }
        let Some(Type::Named(type_name)) = self.index.def(def).map(|d| self.resolved(&d.ty)) else {
            return StructMatch::NotStruct;
        };
        let bare = type_name
            .strip_prefix("struct ")
            .or_else(|| type_name.strip_prefix("union "))
            .unwrap_or(&type_name);
        // A struct of size 0 is the check stage's "NAME was not defined yet" (FTEF-6.28).
        if self.struct_of_no_size(&Type::Named(type_name.clone())) {
            return StructMatch::NotStruct;
        }
        let mut current = Some(self.type_key(bare));
        for _ in 0..MAX_CLASS_DEPTH {
            let Some(key) = &current else {
                break;
            };
            let Some(def) = self.types.struct_defs.get(key) else {
                return StructMatch::NotStruct;
            };
            match self.matching_members(&def.members, name, MAX_CLASS_DEPTH) {
                0 => {}
                1 => return StructMatch::One,
                _ => return StructMatch::Several(self.struct_tag(bare).to_owned()),
            }
            current.clone_from(&def.parent);
        }
        if !self
            .types
            .struct_defs
            .get(&self.type_key(bare))
            .is_some_and(|d| d.defined)
        {
            // A struct with no body has no members to miss.
            return StructMatch::One;
        }
        // A struct or union with no tag prints as `<struct>` or `<union>` (FTEF-6.12).
        let owner = match (bare.starts_with("{}"), type_name.starts_with("union ")) {
            (true, true) => "<union>",
            (true, false) => "<struct>",
            (false, _) => self.struct_tag(bare),
        };
        StructMatch::None(owner.to_owned())
    }

    /// Whether `ty` is a struct or union of size 0 (`!t->size`, FTEF-6.28): one named with no
    /// body yet, or one whose body lays out to no word.
    pub(in crate::resolve) fn struct_of_no_size(&self, ty: &Type) -> bool {
        let Type::Named(name) = self.resolved(ty) else {
            return false;
        };
        let Some(bare) = self.struct_type_name(&name) else {
            return false;
        };
        match self.types.struct_defs.get(&self.type_key(bare)) {
            Some(def) if !def.defined => true,
            Some(_) => self
                .layout(&Type::Named(name))
                .is_some_and(|l| l.words == 0),
            None => false,
        }
    }

    /// The member `name` of the struct or union `ty` as `QCC_PR_FindStructMember` finds it
    /// (FTEF-6.42): among its own members, those of an anonymous struct or union member too,
    /// else in its parents; `None` for none, and for more than one, which
    /// [`Self::struct_matches`] reports.
    pub(in crate::resolve) fn struct_member(
        &self,
        ty: &Type,
        name: &str,
    ) -> Option<StructMemberFacts> {
        let (member, position) =
            self.find_struct_member(&self.resolved(ty), name, MAX_CLASS_DEPTH)?;
        Some(StructMemberFacts {
            ty: member.ty.clone(),
            array: !member.array.is_empty(),
            length: member.sizes.first().and_then(IntConst::size),
            bits: member.bits.flatten(),
            position,
        })
    }

    /// [`Self::struct_member`] in the struct `ty`, with where the member starts in bits from
    /// the struct's start, when the model lays it out: an anonymous member's member at the
    /// anonymous member's place and its own (`*out_ofs = t->params[i].ofs + nofs`).
    fn find_struct_member(
        &self,
        ty: &Type,
        name: &str,
        depth: usize,
    ) -> Option<(&StructMember, Option<u32>)> {
        let depth = depth.checked_sub(1)?;
        let Type::Named(type_name) = ty else {
            return None;
        };
        let def = self
            .types
            .struct_defs
            .get(&self.type_key(self.struct_type_name(type_name)?))?;
        let own = self.struct_placement(ty, depth).map(|(_, own)| own);
        let mut found: Option<(&StructMember, Option<u32>)> = None;
        for (i, member) in def.members.iter().enumerate() {
            let at = own.as_ref().and_then(|own| own.get(i).copied().flatten());
            // An array type's one unnamed member is its next dimension, found by its empty name
            // (FTEF-5.2); a struct a program writes nests an anonymous member's.
            let anonymous = member.name.is_empty() && def.origin == StructOrigin::Written;
            let hit = if anonymous && self.is_struct_type(&member.ty) {
                self.find_struct_member(&self.resolved(&member.ty), name, depth)
                    .map(|(inner, within)| (inner, at.zip(within).map(|(a, b)| a.wrapping_add(b))))
            } else if self.same_member_name(&member.name, name) {
                Some((member, at))
            } else {
                None
            };
            let Some(hit) = hit else {
                continue;
            };
            // Two members of the name, in the body or in its anonymous members, are "multiple
            // members found" (FTEF-6.42).
            if found.is_some() {
                return None;
            }
            found = Some(hit);
        }
        match (found, &def.parent) {
            (None, Some(parent)) => {
                self.find_struct_member(&Type::Named(parent.as_str().into()), name, depth)
            }
            (found, _) => found,
        }
    }

    /// The struct or union `ty` names, with a body.
    pub(in crate::resolve) fn struct_def_of(&self, ty: &Type) -> Option<StructDef> {
        let Type::Named(name) = self.resolved(ty) else {
            return None;
        };
        let key = self.type_key(self.struct_type_name(&name)?);
        self.types
            .struct_defs
            .get(&key)
            .filter(|def| def.defined)
            .cloned()
    }

    /// Whether a struct member named `member` is the one an access names `name`, in any case
    /// under `-Fcaseinsens` (FTEF-6.42).
    pub(in crate::resolve) fn same_member_name(&self, member: &str, name: &str) -> bool {
        if self.profile.case_insensitive() {
            member.eq_ignore_ascii_case(name)
        } else {
            member == name
        }
    }

    /// FTEF-6.40: `QCC_PR_ExpandUnionToFields`, for the `.union { ... };` or `.struct { ... };`
    /// with no name whose type `ty` is at `span` of `file`: each named member a constant field
    /// of its type at the next entity words, recorded for a compiler to place.
    pub(in crate::resolve) fn expand_union_to_fields(
        &mut self,
        (file, span): (FileId, Span),
        ty: &Type,
        (scope, location): (ExpansionScope, Location),
    ) {
        let mut expansion = FieldExpansion::default();
        let mut at = 0;
        let mut out = Expanding {
            fields: &mut expansion.fields,
            scope,
            location,
        };
        self.dummy_field_defs(ty, 1, &mut at, &mut out, MAX_CLASS_DEPTH);
        expansion.words = at;
        self.index.field_expansions.insert((file, span), expansion);
    }

    /// `QCC_PR_DummyFieldDef` of the struct or union `ty`, `count` times: each pass's names
    /// take `[N]` after the first; a member that is an anonymous struct or union is expanded in
    /// turn, a named one is a field at `at` unless a definition has its name already
    /// ("conflicting offsets ..."), which takes no words, a bitfield or `void` is skipped, and
    /// another without a name is "nameless field union/struct generating nameless def.". A
    /// union's members each start at its start; `at` ends at the furthest any reached.
    fn dummy_field_defs(
        &mut self,
        ty: &Type,
        count: u32,
        at: &mut u32,
        out: &mut Expanding<'_>,
        depth: usize,
    ) {
        let Some(depth) = depth.checked_sub(1) else {
            return;
        };
        let Type::Named(name) = self.resolved(ty) else {
            return;
        };
        let Some(def) = self
            .struct_type_name(&name)
            .and_then(|bare| self.types.struct_defs.get(&self.type_key(bare)))
            .cloned()
        else {
            return;
        };
        let union = def.union && def.name.is_empty();
        let start = *at;
        let mut end = start;
        for element in 0..count.max(1) {
            let suffix = if element == 0 {
                String::new()
            } else {
                format!("[{element}]")
            };
            for member in def.members.iter().filter(|m| !m.is_static) {
                let elements = if member.array.is_empty() {
                    0
                } else {
                    member.elements().unwrap_or(0)
                };
                let nested = matches!(self.resolved(&member.ty), Type::Named(nested)
                    if self.struct_type_name(&nested).is_some());
                if member.name.is_empty() && nested {
                    self.dummy_field_defs(&member.ty, elements, at, out, depth);
                } else if member.bits.is_some() || member.ty == Type::Simple(SimpleType::Void) {
                    // `case ev_void: case ev_bitfld: break;`: no field.
                } else if member.name.is_empty() {
                    self.report(
                        Code::W0117,
                        out.location,
                        "nameless field union/struct generating nameless def.".to_owned(),
                    );
                } else {
                    self.dummy_field_def(member, &suffix, (elements, at), out);
                }
                end = end.max(*at);
                if union {
                    *at = start;
                }
            }
        }
        *at = end;
    }

    /// The field `QCC_PR_DummyFieldDef` makes of the named member `member` with `suffix` on
    /// its name, of `elements` elements (0 for no array) at `at`, which it moves past its words.
    fn dummy_field_def(
        &mut self,
        member: &StructMember,
        suffix: &str,
        (elements, at): (u32, &mut u32),
        out: &mut Expanding<'_>,
    ) {
        let name = format!("{}{suffix}", member.name);
        // `QCC_PR_GetDef (NULL, newname, scope, ...)`: the function's locals, then the globals.
        let found = match out.scope {
            ExpansionScope::Global => None,
            ExpansionScope::Local(scope) => self.lookup_local(scope, &name),
        };
        if found.or_else(|| self.lookup_global(&name)).is_some() {
            // `QCC_PR_ParsePrintDef` prints the definition after it, which is no diagnostic.
            self.report(
                Code::W0117,
                out.location,
                format!(
                    "conflicting offsets for nameless union/struct expansion of {name}. Ignoring \
                     new def."
                ),
            );
            return;
        }
        // `if (parttype->type == ev_function) def->initialized = true;`
        let init = if matches!(member.ty, Type::Function(_)) {
            Init::Opaque
        } else {
            Init::Uninitialized
        };
        let array = (elements > 0).then_some(ArrayDim::Sized(elements));
        let field = Type::Field(Rc::new(member.ty.clone()));
        let location = out.location;
        let def = match out.scope {
            ExpansionScope::Global => {
                let facts = DeclFacts {
                    constant: true,
                    saved: true,
                    array,
                    ..DeclFacts::default()
                };
                self.declare_global_with(&name, &field, DefKind::Field, location, init, &facts)
            }
            ExpansionScope::Local(scope) => {
                let facts = ScopedFacts {
                    array,
                    ..ScopedFacts::default()
                };
                let Some(def) =
                    self.declare_scoped_with(scope, &name, &field, DefKind::Local, location, facts)
                else {
                    return;
                };
                if let Some(facts) = self.fact_mut(def) {
                    facts.constant = true;
                    facts.array = array;
                }
                def
            }
        };
        out.fields.push(ExpandedField { def, word: *at });
        let words = self.layout(&member.ty).map_or(0, |layout| layout.words);
        *at = at.saturating_add(words.saturating_mul(elements.max(1)));
    }
}
