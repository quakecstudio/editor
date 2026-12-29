// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_EmitClassFromFunction, QCC_PR_EmitClassFunctionTable

//! Classes and accessors: their members, parents, member functions and the
//! member lookup of an access (FTEF-9, FTEF-10, FTEF-17.1 to FTEF-17.3).

use crate::resolve::resolver::Resolver;
use std::collections::{HashMap, HashSet};

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;

use crate::cast::Kind;
use crate::lower::{
    ArrayDim, IntConst, MemberBase, MemberKind, MemberStorage, Qualification, RawClass, RawDecl,
    RawMember, RawUse,
};
use crate::resolve::COMPONENTS;
use crate::resolve::MAX_CLASS_DEPTH;
use crate::resolve::SpawnFunction;
use crate::resolve::body::{Pending, SizeRead};
use crate::resolve::global::Init;
use crate::resolve::scope::{Found, Scope};
use crate::resolve::types::structs::StructMatch;
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{SimpleType, Type};

/// The classes defined so far.
#[derive(Debug, Default)]
pub(in crate::resolve) struct Classes {
    /// Every class the module defines, by its type-name definition (FTEF-9).
    pub(in crate::resolve) infos: HashMap<DefId, ClassInfo>,
    /// Each class's type-name definition, by its name.
    pub(in crate::resolve) names: HashMap<String, DefId>,
    /// The first member of any class with each name, for an access whose base's class is not
    /// known (FTEF-17.3).
    pub(in crate::resolve) any_member: HashMap<String, DefId>,
    /// The `var` members of each class, by the class and the member's name (FTEF-19.41).
    pub(in crate::resolve) var_members: HashSet<(DefId, String)>,
    /// Each class's spawn function the model declared, with the class (FTEF-9.5).
    pub(in crate::resolve) spawn_functions: Vec<(DefId, DefId)>,
}

/// What the resolver knows of an FTEQCC class (FTEF-9).
#[derive(Debug)]
pub(in crate::resolve) struct ClassInfo {
    /// The parent class's name, if any.
    pub(in crate::resolve) parent: Option<String>,
    /// The class's own members by name.
    pub(in crate::resolve) members: HashMap<String, DefId>,
    /// The members of the body given, in order, each with its type and array suffix, once a
    /// body was (FTEF-9.13).
    pub(in crate::resolve) shape: Option<Vec<(String, Type, Option<String>)>>,
}

impl<'a> Resolver<'a> {
    /// `accessor Name : Base` (FTEF-10.6): the base is a type and no struct or union, and the
    /// same one each time; a first declaration has one.
    pub(in crate::resolve) fn declare_accessor(&mut self, decl: &RawDecl, location: Location) {
        let Some(base) = &decl.accessor else {
            return;
        };
        let key = self.type_key(&decl.name);
        let known = self.types.accessor_bases.get(&key).cloned();
        // `if (newt && newt->type != ev_accessor) ... "Type %s cannot be redefined as an
        // accessor"`: the name of a typedef, class, enum, struct or registered type.
        if known.is_none()
            && (self.other_sized_type_named(&decl.name)
                || self.types.struct_defs.contains_key(&key))
        {
            let message = format!("Type {} cannot be redefined as an accessor", decl.name);
            self.report(Code::E0258, location, message);
            return;
        }
        if known.is_none()
            && let Some(Type::Named(n)) = base
            && self.type_key(n) == key
        {
            // `QCC_PR_ParseType` finds no type of the name yet: "\"A\" is not a type".
            self.report(Code::E0203, location, format!("\"{n}\" is not a type"));
            return;
        }
        let Some(base) = base else {
            let message = match &known {
                None => format!("Accessor {} cannot be based upon ??", decl.name),
                Some(old) => format!(
                    "Accessor {} basic type mismatch (??, expected {})",
                    decl.name,
                    old.fteqcc_name()
                ),
            };
            self.report(Code::E0258, location, message);
            return;
        };
        if self.check_type_names(base, &[], decl.span.start, location) {
            return;
        }
        let resolved = self.resolved(base);
        // A base written as `struct S` or `union U` is a struct's type whether or not it has
        // its body yet (`QCC_PR_ParseStruct` returns the type of a tag, FTEF-6.8).
        let struct_base = match &resolved {
            Type::Named(n) => {
                n.starts_with("struct ")
                    || n.starts_with("union ")
                    || self.struct_type_name(n).is_some()
            }
            Type::Unknown
            | Type::Simple(_)
            | Type::Field(_)
            | Type::Pointer(_)
            | Type::Function(_) => false,
        };
        match known {
            Some(old) if !old.fteqcc_same(&resolved) => {
                self.report(
                    Code::E0258,
                    location,
                    format!(
                        "Accessor {} basic type mismatch ({}, expected {})",
                        decl.name,
                        resolved.fteqcc_name(),
                        old.fteqcc_name()
                    ),
                );
            }
            Some(_) => {}
            None if struct_base => {
                self.report(
                    Code::E0258,
                    location,
                    format!(
                        "Accessor {} cannot be based upon {}",
                        decl.name,
                        resolved.fteqcc_name()
                    ),
                );
            }
            // FTEF-19.85: a base that leads back to the accessor makes no type of it; the
            // name in the chain that is no type yet was reported where it was written.
            None if self.base_reaches(&resolved, &decl.name) => {}
            None => {
                self.types.accessor_bases.insert(key, resolved);
            }
        }
    }

    /// FTEF-31.2: the length of the member array `member` is, the integer its size is
    /// (`QCC_PR_IntConstExpr`): a number as written, any other expression folded as a
    /// definition's size is (FTEF-19.62), a constant's name among them. `None` for no array.
    fn member_dimension(&mut self, file: FileId, member: &RawMember) -> Option<ArrayDim> {
        let unfolded = match member.length.as_ref()? {
            IntConst::Integer(size) => {
                return Some(u32::try_from(*size).map_or(ArrayDim::Unknown, ArrayDim::Sized));
            }
            IntConst::NotInteger | IntConst::Name(_) | IntConst::Unfolded => member.size.as_ref(),
        };
        let folded = unfolded.and_then(|size| {
            let read = SizeRead {
                reader: size.reader,
                flags: size.flags,
                written: &size.written,
            };
            self.fold_size(file, &size.expr, &size.uses, &read)
        });
        Some(folded.map_or(ArrayDim::Unknown, ArrayDim::Sized))
    }

    /// Records an FTEQCC class and declares its members (FTEF-17.1, FTEF-17.2). A member is a
    /// definition of the class, not a global by its name.
    pub(in crate::resolve) fn declare_class(
        &mut self,
        file: FileId,
        def: DefId,
        class: &'a RawClass,
    ) -> Vec<Pending<'a>> {
        let name = self.index.def(def).map_or_default(|d| d.name.clone());
        // FTEF-9.12: a class given a body whose name is another kind of type with a size is
        // "Parent class changed on redeclaration".
        if self.named(&self.classes.names, &name).is_none() && self.sized_type_named(&name) {
            if class.body
                && let Some(location) = self.index.def(def).map(|d| d.location)
            {
                self.report(
                    Code::E0242,
                    location,
                    format!("Parent class changed on redeclaration of {name}"),
                );
            }
            // `class float x;` is a `float` named `x` (FTEF-9.8): the name stays that type.
            return Vec::new();
        }
        let reported = self.index.diagnostics.len();
        self.check_parent(def, &name, class);
        let parent_reported = self.index.diagnostics.len() != reported;
        // The class is the one its name finds, in any case under `-Fcaseinsens` (FTEF-19.33).
        let class_def = self
            .named(&self.classes.names, &name)
            .copied()
            .unwrap_or(def);
        self.classes.names.entry(name.clone()).or_insert(def);
        self.declare_spawnfunc(def, &name);
        let info = self.classes.infos.entry(def).or_insert_with(|| ClassInfo {
            parent: None,
            members: HashMap::new(),
            shape: None,
        });
        if class.parent.is_some() {
            info.parent.clone_from(&class.parent);
        }
        let mut pending = Vec::new();
        // FTEF-9.13: a class given its body again is compared with the first, member by
        // member (`typecmp(newt->params[i].type, parms[i].type) ||
        // strcmp(newt->params[i].paramname, parms[i].paramname)`), and in number.
        // A `nonvirtual` or `static` member is a global (`continue` before `parms[numparms]`),
        // not among the members compared.
        let shape: Vec<(String, Type, Option<String>)> = class
            .members
            .iter()
            .filter(|m| m.kind != MemberKind::Method && !m.is_global)
            .map(|m| (m.name.clone(), self.resolved(&m.ty), m.array.clone()))
            .collect();
        if class.body
            && !parent_reported
            && let Some(old) = self
                .classes
                .infos
                .get(&class_def)
                .and_then(|c| c.shape.clone())
            && let Some(location) = self.index.def(def).map(|d| d.location)
        {
            let differing = old
                .iter()
                .zip(&shape)
                .find(|(a, b)| a.0 != b.0 || !a.1.fteqcc_same(&b.1) || a.2 != b.2)
                .map(|(_, b)| b.0.clone());
            match differing {
                Some(member) => {
                    let message =
                        format!("Incompatible redeclaration of class {name}. {member} differs.");
                    self.report(Code::E0260, location, message);
                }
                None if old.len() != shape.len() => {
                    let message = format!("Incompatible redeclaration of class {name}.");
                    self.report(Code::E0260, location, message);
                }
                None => {}
            }
        }
        if class.body
            && let Some(info) = self.classes.infos.get_mut(&class_def)
        {
            info.shape.get_or_insert(shape);
        }
        for (ty, span) in &class.type_only {
            let location = self.at(file, *span);
            self.check_type_names(ty, &[], span.start, location);
        }
        let mut params = Vec::new();
        for member in &class.members {
            let location = self.at(file, member.span);
            // FTEF-9.9: `basetype = QCC_PR_ParseType(false, false, false)`: a member's type
            // names a type; FTEF-9.11: a struct or union named by its name is one too.
            if self.check_type_names(&member.ty, &[], member.span.start, location) {
                continue;
            }
            if self.is_struct_type(&self.resolved(&member.ty)) {
                let message = format!("Struct or union in class {name}");
                self.report(Code::E0254, location, message);
                continue;
            }
            if member.is_var {
                self.classes.var_members.insert((def, member.name.clone()));
            }
            let Some(member_kind) = self.member_kind(def, &name, member, location) else {
                continue;
            };
            let kind = match member_kind {
                // FTEF-9.18: a `static` or `const` data member is the global `CLASS::NAME`.
                MemberKind::Field if member.storage.is_static() => DefKind::Global,
                MemberKind::Field | MemberKind::Virtual => DefKind::Field,
                MemberKind::Method => DefKind::Function,
            };
            let existing = self
                .classes
                .infos
                .get(&def)
                .and_then(|c| c.members.get(&member.name))
                .copied();
            let id = if let Some(existing) = existing {
                if member.initialized {
                    self.mark_initialized(existing);
                }
                existing
            } else {
                let id = self.add_member(
                    def,
                    &member.name,
                    &member.ty,
                    kind,
                    location,
                    member.initialized,
                );
                // FTEF-9.18: a `const` data member and a nonvirtual function are constants
                // (`GDF_CONST`).
                let constant = match kind {
                    DefKind::Global => member.storage == MemberStorage::Const,
                    DefKind::Function => true,
                    DefKind::Field | DefKind::Param | DefKind::Local => false,
                };
                if constant && let Some(facts) = self.defs.facts.get_mut(id.index()) {
                    facts.constant = true;
                }
                if kind == DefKind::Field && member.array.is_none() {
                    self.declare_component_fields(def, member, location);
                }
                // FTEF-31.2: a member array is an array of fields, indexed by its length, the
                // integer its size is (`QCC_PR_IntConstExpr`), `16i` as `16`.
                if let Some(dimension) = self.member_dimension(file, member)
                    && let Some(facts) = self.defs.facts.get_mut(id.index())
                {
                    facts.array = Some(dimension);
                }
                id
            };
            if kind == DefKind::Field {
                params.push(id);
            }
            let function = self.declare_virtual_function(id);
            if let Some(body) = &member.body {
                if let Some(function) = function {
                    self.mark_initialized(function);
                }
                pending.push((file, id, Some(def), body, None));
            }
        }
        // A redeclaration keeps the class's first `params` (`if (redeclaration) ... else {
        // newt->num_parms = numparms; ... }`).
        if class.body {
            self.index.class_params.entry(def).or_insert(params);
        }
        pending
    }

    /// FTEF-9.7: the parent of a class is a type `QCC_TypeForName` finds, a class or an entity,
    /// and the same one each time the class is given its members.
    pub(in crate::resolve) fn check_parent(&mut self, def: DefId, name: &str, class: &RawClass) {
        let Some(parent) = &class.parent else {
            // A body with no parent is the entity's child (`fieldtype = type_entity;`), so a
            // class that had a parent class changes it.
            let class_def = self
                .named(&self.classes.names, name)
                .copied()
                .unwrap_or(def);
            let had_parent = self.classes.infos.get(&class_def).is_some_and(|info| {
                !info.members.is_empty()
                    && info
                        .parent
                        .as_ref()
                        .is_some_and(|p| self.named(&self.classes.names, p).is_some())
            });
            if class.body
                && had_parent
                && let Some(location) = self.index.def(def).map(|d| d.location)
            {
                self.report(
                    Code::E0242,
                    location,
                    format!("Parent class changed on redeclaration of {name}"),
                );
            }
            return;
        };
        let Some(location) = self.index.def(def).map(|d| d.location) else {
            return;
        };
        let found = self.named(&self.classes.names, parent).copied();
        let entity = parent == "__entity" || (parent == "entity" && !self.profile.qcfuncs_off());
        if found.is_none() && !entity {
            let parent_type = Type::Named(parent.as_str().into());
            // A basic type's word, in any case under `-Fcaseinsens` (FTEF-19.33), is a type.
            let basic_word = ["void", "float", "vector", "string"].iter().any(|word| {
                if self.profile.case_insensitive() {
                    parent.eq_ignore_ascii_case(word)
                } else {
                    parent == word
                }
            });
            if !basic_word && self.unknown_type_name(&parent_type, &[], 0).is_some()
                || (name == parent && !self.classes.names.contains_key(name))
            {
                self.report(
                    Code::E0240,
                    location,
                    format!("Parent class {parent} was not yet defined"),
                );
                return;
            }
            let kind = self.resolved(&parent_type).fteqcc_kind();
            if basic_word
                || !matches!(kind, Kind::Entity | Kind::Opaque)
                || self.has_name(&self.types.structs, parent)
                || self.named(&self.enums.types, parent).is_some()
            {
                self.report(
                    Code::E0241,
                    location,
                    format!("Parent type {parent} is not a class/entity"),
                );
                return;
            }
        }
        // The class is the one its name finds, in any case under `-Fcaseinsens`.
        let class_def = self
            .named(&self.classes.names, name)
            .copied()
            .unwrap_or(def);
        let redeclared = self
            .classes
            .infos
            .get(&class_def)
            .is_some_and(|info| !info.members.is_empty());
        let before = self
            .classes
            .infos
            .get(&class_def)
            .and_then(|info| info.parent.as_ref())
            .and_then(|p| self.named(&self.classes.names, p).copied());
        if redeclared && before != found {
            self.report(
                Code::E0242,
                location,
                format!("Parent class changed on redeclaration of {name}"),
            );
        }
    }

    /// FTEF-9.19: a vector data member is a `.vector` field, which has its components' fields
    /// too, `NAME_x`, `NAME_y` and `NAME_z`, members of the class `def`.
    fn declare_component_fields(&mut self, def: DefId, member: &RawMember, location: Location) {
        if self.resolved(&member.ty) != Type::Simple(SimpleType::Vector) {
            return;
        }
        for suffix in COMPONENTS {
            let component = format!("{}{suffix}", member.name);
            let id = self.push_def(Definition {
                name: component.clone(),
                ty: Type::Simple(SimpleType::Float),
                kind: DefKind::Field,
                location,
                owner: None,
                initialized: false,
                member_of: Some(def),
                generated: true,
            });
            if let Some(info) = self.classes.infos.get_mut(&def) {
                info.members.entry(component.clone()).or_insert(id);
            }
            self.classes.any_member.entry(component).or_insert(id);
        }
    }

    /// What the member `member` of the class `def`, named `class`, is, with its initialiser and
    /// qualifiers checked; `None` when it is not defined.
    fn member_kind(
        &mut self,
        def: DefId,
        class: &str,
        member: &RawMember,
        location: Location,
    ) -> Option<MemberKind> {
        // FTEF-7.5: a member of a typedef'd function type is a member function.
        let typedef_function =
            member.kind == MemberKind::Field && self.resolved(&member.ty).is_function();
        let member_kind = match (typedef_function, member.is_virtual) {
            (true, true) => MemberKind::Virtual,
            (true, false) => MemberKind::Method,
            (false, _) => member.kind,
        };
        // FTEF-9.20: the words only a function takes, each `QCC_Error`, which ends FTEQCC.
        let words = member.function_words;
        let misused = if member_kind == MemberKind::Field && words.virtuality {
            Some("virtual keyword on member that is not a function")
        } else if member_kind == MemberKind::Field && words.inline {
            Some("inline keyword on member that is not a function")
        } else if words.inline && (!member.initialized || member_kind == MemberKind::Virtual) {
            Some("inline keyword on function prototype or virtual function")
        } else {
            None
        };
        if let Some(message) = misused {
            self.report(Code::E0379, location, message.to_owned());
            return None;
        }
        if member.bad_init && !typedef_function {
            self.report(
                Code::E0257,
                location,
                "Can only initialise member functions".to_owned(),
            );
        }
        if member_kind != MemberKind::Field {
            self.check_member_qualifiers(class, member, location);
        }
        // FTEF-9.15: a virtual member a parent has as a nonvirtual one, `PARENT::NAME`.
        if member_kind == MemberKind::Virtual
            && let Some(parent) = self.nonvirtual_in_parents(def, &member.name)
        {
            let message = format!(
                "{} defined as virtual in {class}, but nonvirtual in {parent}",
                member.name
            );
            self.report(Code::E0350, location, message);
            return None;
        }
        Some(member_kind)
    }

    /// The qualifiers of the member function `member` of the class `class`
    /// (`QCC_PR_ParseType`, FTEF-9.16): a constructor is warned of being static, returning a
    /// value or taking arguments, any other function of having none of `virtual`,
    /// `nonvirtual` and `static`, and an error is more than one of them.
    fn check_member_qualifiers(&mut self, class: &str, member: &RawMember, location: Location) {
        let mut warnings = Vec::new();
        if member.name == class {
            let token = &member.follow;
            if member.storage.is_static() {
                warnings.push(format!(
                    "Constructor {class}::{token} should not be static."
                ));
            }
            if let Type::Function(f) = self.resolved(&member.ty) {
                if self.resolved(&f.ret) != Type::Simple(SimpleType::Void) {
                    warnings.push(format!(
                        "Constructor {class}::{token} does not return void."
                    ));
                }
                if !f.params.is_empty() || f.variadic {
                    warnings.push(format!(
                        "Constructor arguments are not supported at this time {class}::{token}. \
                         Use named fields instead."
                    ));
                }
            }
        } else {
            match member.qualification {
                Qualification::Qualified => {}
                Qualification::Unqualified => warnings.push(format!(
                    "{class}::{} was not qualified. Assuming non-virtual.",
                    member.name
                )),
                Qualification::Conflicting => {
                    let message = format!(
                        "Multiple conflicting qualifiers on {class}::{}.",
                        member.follow
                    );
                    self.report(Code::E0351, location, message);
                }
            }
        }
        for message in warnings {
            self.report(Code::W0265, location, message);
        }
    }

    /// The first parent of the class `def` that has a nonvirtual member function `name`.
    fn nonvirtual_in_parents(&self, def: DefId, name: &str) -> Option<String> {
        let mut parent = self.classes.infos.get(&def)?.parent.clone();
        for _ in 0..MAX_CLASS_DEPTH {
            let parent_name = parent.take()?;
            let parent_def = self.named(&self.classes.names, &parent_name).copied()?;
            let info = self.classes.infos.get(&parent_def)?;
            let nonvirtual = info.members.get(name).is_some_and(|member| {
                self.index
                    .def(*member)
                    .is_some_and(|d| d.kind == DefKind::Function)
            });
            if nonvirtual {
                return Some(parent_name);
            }
            parent.clone_from(&info.parent);
        }
        None
    }

    /// FTEF-9.5: every class defines `spawnfunc_Name`, so maps can spawn it; FTEQCC writes its
    /// body when the program writes none, so it is never undefined.
    pub(in crate::resolve) fn declare_spawnfunc(&mut self, class: DefId, name: &str) {
        let spawnfunc = format!("spawnfunc_{name}");
        if self.lookup_global(&spawnfunc).is_some() {
            return;
        }
        let Some(location) = self.index.def(class).map(|d| d.location) else {
            return;
        };
        let ty = Type::void_function();
        let id = self.push_def(Definition {
            name: spawnfunc,
            ty,
            kind: DefKind::Function,
            location,
            owner: None,
            initialized: false,
            member_of: None,
            generated: true,
        });
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = true;
        }
        self.classes.spawn_functions.push((id, class));
    }

    /// FTEF-9.27: the body of each class's spawn function the program gives none, as
    /// `QCC_PR_EmitClassFromFunction` writes it after every file.
    pub(in crate::resolve) fn write_spawn_functions(&mut self) {
        for (spawnfunc, class) in std::mem::take(&mut self.classes.spawn_functions) {
            let Some(location) = self
                .index
                .def(spawnfunc)
                .filter(|d| !d.initialized)
                .map(|d| d.location)
            else {
                continue;
            };
            let body = self.spawn_function(class, location);
            self.index.spawn_functions.push((spawnfunc, body));
        }
    }

    /// FTEF-9.27: `QCC_PR_EmitClassFromFunction`'s body for the class `class`:
    /// `self.classname = "CLASS"` when `classname` is a field; then for each class from the root
    /// down, each virtual member with a body stored its function, `self.__mNAME =
    /// CLASS::NAME`, one a class below declares again by each of them in turn
    /// (`QCC_PR_EmitClassFunctionTable`, FTEF-9.27); then each
    /// constructor `CLASS::CLASS` called, the class's own first and its parents' after; then
    /// `DONE`. A program with no `self` has one made, an entity declared at the class,
    /// `location` (`QCC_PR_GetSRef(type_entity, "self", NULL, true, 0, false)`).
    fn spawn_function(&mut self, class: DefId, location: Location) -> SpawnFunction {
        let this = match self.lookup_global("self") {
            Some(this) => this,
            None => {
                let entity = Type::Simple(SimpleType::Entity);
                let kind = entity.top_level_kind();
                self.declare_global("self", &entity, kind, location, Init::Uninitialized)
            }
        };
        let name = self.index.def(class).map_or_default(|d| d.name.clone());
        let members = self.index.class_members(&Type::Named(name.as_str().into()));
        // The class, then each parent.
        let mut chain = vec![class];
        while chain.len() < MAX_CLASS_DEPTH
            && let Some(parent) = chain.last().and_then(|&c| self.parent_of(c))
        {
            chain.push(parent);
        }
        let classname = self
            .lookup_global("classname")
            .filter(|&id| self.index.def(id).is_some_and(|d| d.kind == DefKind::Field))
            .map(|classname| (classname, qs_bytes::latin1_encode(&name)));
        let mut table = Vec::new();
        // `QCC_PR_EmitClassFunctionTable` recurses to the root before it reads a class.
        for owner in chain.iter().rev() {
            let params = self.index.class_params.get(owner).cloned();
            for member in params.unwrap_or_default() {
                // "Member function %s was not defined": a member with no body is left empty,
                // but one given 0, whose function `CLASS::NAME` is declared and holds none:
                // the table stores every member whose function is found (`if (!virt.cast)`).
                let given_null = self.index.def(member).is_some_and(|d| d.initialized);
                let Some(function) = self
                    .index
                    .virtual_function(member)
                    .filter(|&f| given_null || self.index.def(f).is_some_and(|d| d.initialized))
                else {
                    continue;
                };
                // A member a class below declares again is stored here too, and again by that
                // class with its own function: the skip of an overridden member looks for a
                // field of the lower class's own, `LOWER::__mNAME`, which a member found in
                // a parent is never given (`QCC_PR_ParseEntClass`: `if (found) continue;`).
                table.push((member, function));
            }
        }
        let mut constructors = Vec::new();
        for &owner in &chain {
            let Some(owner_name) = self.index.def(owner).map(|d| d.name.as_str()) else {
                continue;
            };
            // The definition named `CLASS::CLASS` (`QCC_PR_GetSRef(NULL, membername, NULL,
            // false, 0, false)`), a virtual constructor's function as a nonvirtual one's.
            let constructor = members.iter().copied().find_map(|member| {
                let def = self
                    .index
                    .def(member)
                    .filter(|d| d.member_of == Some(owner) && d.name == owner_name)?;
                match def.kind {
                    DefKind::Function => Some(member),
                    _ => self.index.virtual_function(member),
                }
            });
            constructors.extend(constructor);
        }
        // FTEF-21.31: under `rootconstructor`, at the end of the last file, the root's first
        // (`if (flag_rootconstructor)` swaps the calls' `a` end for end).
        if self.reading.end_flags.has(FteFlag::Rootconstructor) {
            constructors.reverse();
        }
        SpawnFunction {
            this,
            classname,
            table,
            constructors,
        }
    }

    /// FTEF-9.29: the function `CLASS::NAME` a body of the virtual member `member` defines,
    /// declared with the member (`QCC_PR_GetDef(newparm, membername, NULL, true, 0,
    /// gdf_flags)`): a constant of the member's type, initialised once a declaration of the
    /// member gives it a body. `None` for a member that is no virtual one, a field of function
    /// type.
    pub(in crate::resolve) fn declare_virtual_function(&mut self, member: DefId) -> Option<DefId> {
        if let Some(&function) = self.index.virtual_functions.get(&member) {
            return Some(function);
        }
        let def = self.index.def(member)?;
        let class = def
            .member_of
            .filter(|_| def.kind == DefKind::Field && self.resolved(&def.ty).is_function())?;
        let function = Definition {
            name: def.name.clone(),
            ty: def.ty.clone(),
            kind: DefKind::Function,
            location: def.location,
            owner: None,
            initialized: false,
            member_of: Some(class),
            generated: true,
        };
        let id = self.push_def(function);
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = true;
        }
        self.index.virtual_functions.insert(member, id);
        Some(id)
    }

    /// An FTEQCC `Class::member` definition (FTEF-17.2): it defines the member the class or
    /// a parent declares, or a new member of the class; its name is a reference to the
    /// member's declaration, and its body is resolved in the class. A scope that is no class
    /// or struct is "is not a class" (FTEF-19.15); a member a struct does not have is an
    /// error, and one a class does not have a warning.
    pub(in crate::resolve) fn define_member(
        &mut self,
        file: FileId,
        scope: &str,
        decl: &'a RawDecl,
        location: Location,
    ) -> Vec<Pending<'a>> {
        let Some(class) = self.named(&self.classes.names, scope).copied() else {
            let name = format!("{scope}::{}", decl.name);
            if self.has_name(&self.types.structs, scope) {
                if self.lookup_global(&name).is_none() {
                    self.report(
                        Code::E0226,
                        location,
                        format!("{name} is not part of class {scope}"),
                    );
                }
            } else {
                self.report(Code::E0225, location, format!("{scope} is not a class"));
            }
            // A global named `Scope::name`, as FTEQCC names it.
            let kind = decl.ty.top_level_kind();
            let init = if decl.initialized() {
                Init::given(decl.literal())
            } else {
                Init::Uninitialized
            };
            let def = self.declare_global(&name, &decl.ty, kind, location, init);
            return decl
                .body()
                .map_or_default(|body| vec![(file, def, None, body, Some(decl))]);
        };
        let member = match self.member_in(class, &decl.name) {
            Some(existing) => {
                // FTEF-17.15: `QCC_PR_GetDef` of `CLASS::NAME` with the definition's type finds
                // the member with another; the definition is not read on.
                let old = self.index.def(existing).map(|d| d.ty.clone());
                if self.profile.fteqcc_diagnostics()
                    && let Some(old) = old
                    && !self.typecmp(&old, &decl.ty)
                {
                    let name = format!("{scope}::{}", decl.name);
                    self.mismatch(&name, location, &old, &decl.ty);
                    return Vec::new();
                }
                // FTEF-19.57: a body for a member already initialised, as for any definition.
                if decl.body().is_some()
                    && !decl.redefinable()
                    && !self.defs.redefinable.contains(&existing)
                    && self.index.def(existing).is_some_and(|d| d.initialized)
                {
                    self.report(
                        Code::E0216,
                        location,
                        "redeclaration of function body".to_owned(),
                    );
                }
                if decl.initialized() {
                    self.mark_initialized(existing);
                }
                self.index.refs.push(Reference {
                    location,
                    def: existing,
                });
                existing
            }
            None => {
                self.report(
                    Code::W0216,
                    location,
                    format!("{scope}::{} is not part of class {scope}", decl.name),
                );
                let kind = if decl.ty.is_function() {
                    DefKind::Function
                } else {
                    DefKind::Field
                };
                self.add_member(
                    class,
                    &decl.name,
                    &decl.ty,
                    kind,
                    location,
                    decl.initialized(),
                )
            }
        };
        if let Some(function) = self.declare_virtual_function(member)
            && decl.body().is_some()
        {
            self.mark_initialized(function);
        }
        decl.body()
            .map_or_default(|body| vec![(file, member, Some(class), body, Some(decl))])
    }

    /// FTEF-17.16: [`Self::member_in`] as a body at `scope` sees it: a member function written
    /// in its class is compiled where it stands, so a member the class declares after it in the
    /// file is not there yet.
    pub(in crate::resolve) fn member_seen(
        &self,
        class: DefId,
        name: &str,
        scope: Scope,
    ) -> Option<DefId> {
        self.member_in(class, name)
            .filter(|id| !scope.inline_member || self.declared_by(*id, scope.file, scope.at))
    }

    /// Whether `def` is declared by offset `at` of the compiled file `file`'s text, or in
    /// another file: what an inline member function sees of its class (FTEF-17.16). The
    /// definition's location is in the source, so `at` is located there first.
    pub(in crate::resolve) fn declared_by(&self, def: DefId, file: FileId, at: usize) -> bool {
        let here = self.at(file, Span::new(at, at));
        self.index.def(def).is_some_and(|d| {
            d.location.file != here.file || d.location.span.start <= here.span.start
        })
    }

    /// The member `name` of class `class` or its parents (FTEF-17.2).
    pub(in crate::resolve) fn member_in(&self, class: DefId, name: &str) -> Option<DefId> {
        let mut current = class;
        for _ in 0..MAX_CLASS_DEPTH {
            let info = self.classes.infos.get(&current)?;
            if let Some(id) = self.named(&info.members, name) {
                return Some(*id);
            }
            current = self.parent_of(current)?;
        }
        None
    }

    /// Defines the member `name` of class `class`, of type `ty` and kind `kind`, declared at
    /// `location` (FTEF-9.2): one of the class's members, and the first member of the name for an
    /// access whose class is not known (FTEF-17.3).
    fn add_member(
        &mut self,
        class: DefId,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
        initialized: bool,
    ) -> DefId {
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: ty.clone(),
            kind,
            location,
            owner: None,
            initialized,
            member_of: Some(class),
            generated: false,
        });
        if let Some(info) = self.classes.infos.get_mut(&class) {
            info.members.insert(name.to_owned(), id);
        }
        self.classes.any_member.entry(name.to_owned()).or_insert(id);
        id
    }

    /// The parent of class `class`.
    pub(in crate::resolve) fn parent_of(&self, class: DefId) -> Option<DefId> {
        self.classes
            .infos
            .get(&class)?
            .parent
            .as_ref()
            .and_then(|p| self.named(&self.classes.names, p).copied())
    }

    /// Whether `from`, an entity or a class, or a class it derives from, is `to` to
    /// `typecmp_lax` (`QCC_TryEvaluateCast`, `t = t->parentclass`, FTEF-9.14): a class with no
    /// parent class derives from the entity.
    pub(in crate::resolve) fn derives_lax(&self, from: &Type, to: &Type) -> bool {
        let entity = Type::Simple(SimpleType::Entity);
        let mut current = from.clone();
        for _ in 0..=MAX_CLASS_DEPTH {
            if self.typecmp_lax(&current, to) {
                return true;
            }
            if self.class_of(&current).is_none() {
                return false;
            }
            current = self
                .class_parent_type(&current)
                .unwrap_or_else(|| entity.clone());
        }
        false
    }

    /// The parent of the class `ty` names, as a type, if it has one.
    pub(in crate::resolve) fn class_parent_type(&self, ty: &Type) -> Option<Type> {
        let parent = self.parent_of(self.class_of(ty)?)?;
        let name = self.index.def(parent)?.name.clone();
        Some(Type::Named(name.as_str().into()))
    }

    /// The class a type names, if it names one (FTEF-17.3).
    pub(in crate::resolve) fn class_of(&self, ty: &Type) -> Option<DefId> {
        let ty = self.resolved(ty);
        self.named(&self.classes.names, ty.type_name()?).copied()
    }

    /// The selector of a member access (FTE-9, FTE-13, FTE-14, FTEF-17.3).
    ///
    /// A member of the class of what the access is made on, when that is known; else an
    /// entity field the name defines; else a member of any class with the name. A vector
    /// member, `.length`, a struct or accessor field, or a name that is a value but no field
    /// names no definition; a name that is none of these is unknown.
    pub(in crate::resolve) fn resolve_member(&self, scope: Option<Scope>, use_: &RawUse) -> Found {
        let name = use_.name.as_str();
        // FTE-13: an array takes `.length` and no other member (`QCC_PR_Expect("length")`
        // after an array's `.`: "expected length, found NAME").
        if self.profile.name_use_checks()
            && name != "length"
            && let MemberBase::Name(base) = &use_.base
            && let Some(def) = self.lookup(scope, base)
            && self
                .defs
                .facts
                .get(def.index())
                .is_some_and(|f| f.array.is_some())
        {
            return Found::Error(Code::E0204, format!("expected length, found {name}"));
        }
        match self.struct_matches(scope, &use_.base, name) {
            StructMatch::Several(owner) => {
                return Found::Error(
                    Code::E0252,
                    format!("multiple members found matching {owner}.{name}"),
                );
            }
            // FTEF-6.42: a member no struct of the chain has, and no anonymous member may
            // hold, is "NAME is not a member of STRUCT".
            StructMatch::None(owner) => {
                return Found::Error(Code::E0261, format!("{name} is not a member of {owner}"));
            }
            StructMatch::One | StructMatch::NotStruct => {}
        }
        if let Some(class) = self.base_class(scope, &use_.base)
            && self.member_in(class, name).is_some()
        {
            // FTEF-17.16: a member not declared yet is no other class's either.
            return match scope {
                Some(scope) => self
                    .member_seen(class, name, scope)
                    .map_or(Found::Nothing, Found::Def),
                None => self
                    .member_in(class, name)
                    .map_or(Found::Nothing, Found::Def),
            };
        }
        let def = self.lookup(scope, name);
        let field = def.filter(|d| self.index.def(*d).is_some_and(|d| d.ty.is_field()));
        if let Some(field) = field {
            return Found::Def(field);
        }
        if let Some(member) = self.named(&self.classes.any_member, name) {
            return Found::Def(*member);
        }
        if def.is_some() || self.is_member_name(name) {
            return Found::Nothing;
        }
        Found::Unknown
    }

    /// The class of what a member access is made on (FTEF-17.3): `this`, a name's type, a
    /// cast's type or a call's return type, when it names a class.
    pub(in crate::resolve) fn base_class(
        &self,
        scope: Option<Scope>,
        base: &MemberBase,
    ) -> Option<DefId> {
        if !self.profile.type_declarations() {
            return None;
        }
        match base {
            // FTEF-17.18: `self` in a member function is `this`.
            MemberBase::Name(name)
                if name == "this" || name == "self" && scope.is_some_and(|s| s.class.is_some()) =>
            {
                scope.and_then(|s| s.class)
            }
            MemberBase::Name(name) => {
                let def = self.lookup(scope, name)?;
                self.class_of(&self.index.def(def)?.ty)
            }
            MemberBase::Type(ty) => self.class_of(ty),
            MemberBase::Call(name) => {
                let def = self.lookup(scope, name)?;
                match &self.index.def(def)?.ty {
                    Type::Function(func) => self.class_of(&func.ret),
                    _ => None,
                }
            }
            MemberBase::Unknown => None,
        }
    }

    /// The member `name` of the class `ty` names, in it or its parents (FTEF-24.6).
    pub(in crate::resolve) fn class_member(&self, ty: &Type, name: &str) -> Option<DefId> {
        let mut class = self.class_of(ty);
        for _ in 0..MAX_CLASS_DEPTH {
            let current = class?;
            if let Some(member) = self.member_in(current, name) {
                return Some(member);
            }
            class = self.parent_of(current);
        }
        None
    }
}
