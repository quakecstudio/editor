// SPDX-License-Identifier: GPL-3.0-or-later

//! The resolver as the check stage reads it ([`Env`]): one body's references, the module's
//! definitions and types, the flags in force and the reporting under the warning settings.

use std::collections::HashMap;

use qc_diag::{Code, Span};
use qc_lexer::LexFlags;
use qc_preproc::FrameRate;
use qc_progs::OpcodeTarget;
use qc_syntax::CompilerFlags;
use qc_syntax::c_scalar::CScalar;

use crate::cast::{Cast, Kind, Source, Supply};
use crate::check::constant::{Constant, unquoted};
use crate::check::etype::Etype;
use crate::check::{
    Constness, CvarValue, Env, FunctionFacts, ParamFacts, PathList, Shape, StructMemberFacts, Temps,
};
use crate::file_lists::Naming;
use crate::intrinsic::Intrinsic;
use crate::lower::{ArrayDim, LiteralValue, RawLocal, ValueKind};
use crate::resolve::global::initialiser::Init;
use crate::resolve::resolver::Resolver;
use crate::resolve::types::{AccessorFacts, MAX_TYPEDEF_DEPTH};
use crate::resolve::{FieldExpansion, InitialValue, Layout};
use crate::symbol::{DefId, DefKind, Definition, FileId, Reference};
use crate::tree::Context;
use crate::ty::Type;

/// Whether a function's name is its own or empty (FTEF-18.39).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum FunctionName {
    /// Its own name.
    Named,
    /// Empty: a nested function's that is not static.
    Nameless,
}

/// One body being checked.
pub(in crate::resolve) struct BodyEnv<'r, 'a> {
    pub(in crate::resolve) resolver: &'r mut Resolver<'a>,
    /// The file the body is in.
    pub(in crate::resolve) file: FileId,
    /// The function whose body it is, or the definition whose initialiser or size it is; none
    /// for a size read before its definition is made (FTEF-19.62).
    pub(in crate::resolve) owner: Option<DefId>,
    /// The diagnostics reported before the body's own.
    pub(in crate::resolve) reported: usize,
    /// Whether it is a member function's.
    pub(in crate::resolve) in_class: bool,
    /// Whether the body is a member function's written in its class (FTEF-17.16).
    pub(in crate::resolve) inline_member: bool,
    /// The definition each name of the body resolved to, by where the name starts.
    pub(in crate::resolve) uses: &'r mut HashMap<usize, DefId>,
    /// The compiler flags in force in the body, from each offset on.
    pub(in crate::resolve) flags: &'r [(usize, CompilerFlags)],
    /// The lexer's flags in force in the body, from each offset on.
    pub(in crate::resolve) lex: &'r [(usize, LexFlags)],
    /// The types the body's casts and `sizeof`s write, by where each starts.
    pub(in crate::resolve) written: &'r [(usize, Type)],
    /// The body's locals.
    pub(in crate::resolve) locals: &'r [RawLocal],
    /// Whether its function's name is its own, or empty as a nested function's that is not
    /// static (FTEF-18.39).
    pub(in crate::resolve) naming: FunctionName,
}

impl BodyEnv<'_, '_> {
    /// The file name and line FTEQCC's messages give for offset `span.start` of the body
    /// (`s_filen`, `pr_source_line`): the source file's, as `#pragma file` and `#pragma line`
    /// change them (FTEF-14.43).
    fn message_place(&self, span: Span) -> Option<(String, u32)> {
        let location = self.resolver.at(self.file, span);
        let place = self.resolver.inputs.places.get(&location.file)?;
        let line = i64::try_from(place.line(location.span.start)).ok()?;
        let marks = self
            .resolver
            .source(self.resolver.reading.unit)
            .map_or(&[][..], |source| source.message_places);
        let index = marks.partition_point(|(from, _, _)| *from <= span.start);
        let mark = index.checked_sub(1).and_then(|i| marks.get(i));
        let name = mark.map_or_else(|| place.name.clone(), |(_, name, _)| name.clone());
        let line = line.saturating_add(mark.map_or(0, |(_, _, delta)| *delta));
        Some((name, u32::try_from(line).unwrap_or(0)))
    }

    /// FTEF-6.12: a struct or union is cast to and from nothing but its own type, "Cannot cast
    /// from X to Y" reported at `span`, and a `variant` either way, which
    /// `QCC_SupplyConversionForAssignment` never refuses (FTEF-19.69); whether the cast is so
    /// refused.
    fn struct_cast_refused(&mut self, source: Source<'_>, to: &Type, span: Span) -> bool {
        if !self.resolver.profile.type_declarations() {
            return false;
        }
        let to = self.resolver.resolved_deep(to, MAX_TYPEDEF_DEPTH);
        let from = match source {
            Source::Typed(ty) => {
                let ty = self.resolver.resolved_deep(ty, MAX_TYPEDEF_DEPTH);
                let structs =
                    self.resolver.is_struct_type(&ty) || self.resolver.is_struct_type(&to);
                let variant = |t: &Type| {
                    self.resolver
                        .shape(t)
                        .is_some_and(|s| s.etype == Etype::Variant)
                };
                if !structs || self.resolver.typecmp(&ty, &to) || variant(&ty) || variant(&to) {
                    return false;
                }
                self.resolver.type_name(&ty)
            }
            Source::Literal(_) if self.resolver.is_struct_type(&to) => source.name(),
            Source::Literal(_) => return false,
        };
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        let message = format!(
            "Cannot cast from {from} to {}",
            self.resolver.type_name(&to)
        );
        self.resolver.report(Code::E0213, location, message);
        true
    }

    /// FTE-15.8: the constant a number literal initialising `def` is: for an `int` or an
    /// `unsigned`, the integer it converts to, C's conversion of the float, not its bits.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "spec FTE-15.8: the conversion is C's (int) or (unsigned) of the float"
    )]
    fn number_constant(&self, def: DefId, value: f32) -> Constant {
        let ty = self.resolver.index.def(def).map(|d| &d.ty);
        let scalar = ty.and_then(|ty| self.resolver.resolved(ty).fteqcc_scalar());
        match scalar {
            Some(CScalar::Integer) => Constant::int(value as i32),
            Some(CScalar::Uint) => Constant::uint(value as u32),
            // FTEF-19.81: a double's, or a 64-bit integer's, is its two words.
            _ => match ty.and_then(|ty| self.shape(ty)).map(|shape| shape.etype) {
                Some(Etype::Double) => Constant::double(f64::from(value)),
                Some(Etype::Int64) => Constant::int64(value as i64),
                Some(Etype::Uint64) => Constant::uint64(value as u64),
                _ => Constant::float(value),
            },
        }
    }

    /// FTEF-34.15: the value the initialiser of the constant `def` folded to, by its basic type,
    /// when it did (FTEF-34.9).
    fn folded_value(&self, def: DefId) -> Option<Constant> {
        let value = self.resolver.index.initial_values.get(&def)?;
        // FTEF-21.36: an address is not known until the definition it names has its offset.
        if value.relocated_by().is_some() {
            return None;
        }
        let words = value.words();
        let ty = &self.resolver.index.def(def)?.ty;
        let wide = |low: u32, high: u32| u64::from(low) | (u64::from(high) << u32::BITS);
        // The value by the definition's basic type, an integer's as a float's.
        match (self.shape(ty)?.etype, words) {
            (Etype::Float, &[bits]) => Some(Constant::float(f32::from_bits(bits))),
            (Etype::Vector, &[x, y, z]) => Some(Constant::vector([x, y, z].map(f32::from_bits))),
            (Etype::Integer, &[bits]) => {
                Some(Constant::int(i32::from_ne_bytes(bits.to_ne_bytes())))
            }
            (Etype::Uint, &[bits]) => Some(Constant::uint(bits)),
            (Etype::Int64, &[low, high]) => Some(Constant::int64(i64::from_ne_bytes(
                wide(low, high).to_ne_bytes(),
            ))),
            (Etype::Uint64, &[low, high]) => Some(Constant::uint64(wide(low, high))),
            (Etype::Double, &[low, high]) => {
                Some(Constant::double(f64::from_bits(wide(low, high))))
            }
            _ => None,
        }
    }
}

impl Env for BodyEnv<'_, '_> {
    fn temps(&mut self) -> &mut Temps {
        &mut self.resolver.temps
    }

    fn reference(&self, at: usize) -> Option<DefId> {
        self.uses.get(&at).copied()
    }

    fn refer_to_member(&mut self, span: Span, member: DefId) {
        if self.uses.insert(span.start, member) == Some(member) {
            return;
        }
        if let Some(facts) = self.resolver.fact_mut(member) {
            facts.referenced = true;
        }
        let location = self.resolver.at(self.file, span);
        let refs = &mut self.resolver.index.refs;
        match refs.iter_mut().rev().find(|r| r.location == location) {
            Some(guessed) => guessed.def = member,
            None => refs.push(Reference {
                location,
                def: member,
            }),
        }
    }

    fn field_expansion(&self, span: Span) -> Option<&FieldExpansion> {
        self.resolver.index.field_expansion(self.file, span)
    }

    fn local_type(&self, at: usize) -> Option<Type> {
        self.locals
            .iter()
            .find(|local| local.span.start == at)
            .map(|local| self.resolver.resolved_deep(&local.ty, MAX_TYPEDEF_DEPTH))
    }

    fn autocvar(&mut self, name: &str, ty: &Type, value: CvarValue, span: Span) -> bool {
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        // `QCC_PR_GetSRef(e.cast, autocvarname, NULL, true, 0, GDF_USED)`.
        let global = format!("autocvar_{name}");
        let def = self.resolver.declare_global(
            &global,
            ty,
            ty.top_level_kind(),
            location,
            Init::Uninitialized,
        );
        let Some(facts) = self.resolver.index.defs.get_mut(def.index()) else {
            return false;
        };
        if !facts.initialized {
            facts.initialized = true;
            if let Some(literal) = value.literal() {
                // FTEF-32.12: a vector the default folds to, `[0, 0, 0]`, is the global's value.
                if let LiteralValue::Vector(words) = &literal {
                    let folded = InitialValue::new(words.to_vec());
                    self.resolver.index.initial_values.insert(def, folded);
                }
                self.resolver.defs.literals.insert(def, literal);
            }
            return false;
        }
        let before = self
            .resolver
            .defs
            .literals
            .get(&def)
            .map_or(CvarValue::Unknown, CvarValue::of_literal);
        if before == CvarValue::Unknown || value == CvarValue::Unknown || before == value {
            return false;
        }
        let message = format!("autocvar {name} was already initialised with another value");
        self.resolver.report(Code::E0368, location, message);
        true
    }

    fn describe(&mut self, def: DefId, desc: Vec<u8>) {
        self.resolver.index.descriptions.entry(def).or_insert(desc);
    }

    fn record_path(&mut self, list: PathList, path: &str, naming: Naming, span: Span) {
        if !self.resolver.index.file_lists.record(list, path, naming) {
            return;
        }
        if path.contains('\\') {
            self.resolver.settle(span.start);
            let location = self.resolver.at(self.file, span);
            let message = format!("backslashes in path names are non-portable - {path}");
            self.resolver.report(Code::W0317, location, message);
        }
    }

    fn local_static(&self, at: usize) -> bool {
        self.locals
            .iter()
            .any(|local| local.span.start == at && local.is_static())
    }

    fn size_local(&mut self, at: usize, size: u32) {
        let place = self.resolver.at(self.file, Span::new(at, at));
        let found = self.resolver.index.defs.iter().position(|d| {
            d.kind == DefKind::Local
                && d.location.file == place.file
                && d.location.span.start == place.span.start
        });
        if let Some(facts) = found.and_then(|at| self.resolver.defs.facts.get_mut(at)) {
            facts.array = Some(ArrayDim::Sized(size));
        }
    }

    fn written_type(&self, at: usize) -> Option<Type> {
        self.written
            .iter()
            .find(|(start, _)| *start == at)
            .map(|(_, ty)| self.resolver.resolved_deep(ty, MAX_TYPEDEF_DEPTH))
    }

    fn definition(&self, def: DefId) -> Option<&Definition> {
        self.resolver.index.def(def)
    }

    fn virtual_function(&self, member: DefId) -> Option<DefId> {
        self.resolver.index.virtual_function(member)
    }

    fn unaliased(&self, ty: &Type) -> Type {
        self.resolver.resolved_deep(ty, MAX_TYPEDEF_DEPTH)
    }

    fn first_field(&self, def: DefId) -> bool {
        self.resolver
            .index
            .defs
            .iter()
            .position(|d| d.kind == DefKind::Field)
            .is_some_and(|first| first == def.index())
    }

    fn strict_enum(&self, ty: &Type) -> bool {
        matches!(ty, Type::Named(name) if self.resolver.named(&self.resolver.enums.strict, name).is_some())
    }

    fn is_array(&self, def: DefId) -> bool {
        self.resolver
            .defs
            .facts
            .get(def.index())
            .is_some_and(|f| f.array.is_some())
    }

    fn enum_items(&self, ty: &Type) -> Vec<(String, Option<Constant>)> {
        let Type::Named(name) = ty else {
            return Vec::new();
        };
        if self
            .resolver
            .named(&self.resolver.enums.strict, name)
            .is_none()
        {
            return Vec::new();
        }
        let mut items = Vec::new();
        for (at, def) in self.resolver.index.defs.iter().enumerate() {
            if def.ty != *ty || def.kind != DefKind::Global {
                continue;
            }
            let item = def.name.rsplit("::").next().unwrap_or(&def.name).to_owned();
            if items.iter().any(|(known, _): &(String, _)| *known == item) {
                continue;
            }
            let value = match self.constness(DefId::new(at)) {
                Constness::Known(constant) => Some(constant),
                Constness::Opaque | Constness::Variable => None,
            };
            items.push((item, value));
        }
        items
    }

    fn layout(&self, ty: &Type) -> Option<Layout> {
        self.resolver.layout(ty)
    }

    fn members(&self, ty: &Type) -> Option<Vec<crate::MemberShape>> {
        self.resolver.members(ty)
    }

    fn failed(&self) -> bool {
        self.resolver
            .index
            .diagnostics
            .get(self.reported..)
            .is_some_and(|reported| {
                reported
                    .iter()
                    .any(|d| d.diagnostic.is_error() && d.diagnostic.code != Code::E0125)
            })
    }

    fn line(&self, span: Span) -> u32 {
        self.message_place(span).map_or(0, |(_, line)| line)
    }

    fn function(&self) -> FunctionFacts {
        let def = self.owner.and_then(|owner| self.resolver.index.def(owner));
        let own = match def.map(|d| self.resolver.resolved(&d.ty)) {
            Some(Type::Function(function)) => Some(function.as_ref().clone()),
            Some(_) | None => None,
        };
        let (ret, variadic, params) = own.as_ref().map_or((Type::Unknown, false, 0), |f| {
            (f.ret.clone(), f.variadic, f.params.len())
        });
        FunctionFacts {
            // `pr_scope->name`, a member function's `CLASS::NAME` (FTEF-21.23), and a nested
            // function's `def?def->name:""` (FTEF-18.39).
            name: def
                .filter(|_| self.naming == FunctionName::Named)
                .map_or_else(String::new, |d| {
                    match d.member_of.and_then(|class| self.resolver.index.def(class)) {
                        Some(class) => format!("{}::{}", class.name, d.name),
                        None => d.name.clone(),
                    }
                }),
            ret,
            accumulate: self
                .owner
                .and_then(|owner| self.resolver.defs.facts.get(owner.index()))
                .is_some_and(|f| f.accumulate),
            variadic,
            params,
            own,
            def: self.owner,
        }
    }

    fn supply(&mut self, ty: &Type, wanted: &Type, span: Span) -> bool {
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        let flags = CompilerFlags::at(self.flags, span.start);
        let ty = self.resolver.resolved_deep(ty, MAX_TYPEDEF_DEPTH);
        let enum_shape = |t: &Type| {
            self.resolver
                .shape(t)
                .is_some_and(|s| s.etype == Etype::Enum)
        };
        // FTEF-22.9: a truth value is `ev_boolean`, which `QCC_ShouldConvert` reads as its
        // parent type when it is the source, and to which nothing else converts.
        let truth = |t: &Type| {
            let t = self.resolver.resolved_deep(t, MAX_TYPEDEF_DEPTH);
            matches!(t.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat))
        };
        // A strict enum is its own basic type, `ev_enum`, to which nothing else converts.
        let needed = if enum_shape(wanted) && !enum_shape(&ty) {
            Some("enum")
        } else if truth(wanted) && !truth(&ty) {
            Some("bool")
        } else {
            None
        };
        if let Some(needed) = needed {
            let flags_lax = flags.has(qc_preproc::FteFlag::Laxcasts);
            let (code, text) = if flags.has(qc_preproc::FteFlag::Typeexplicit) {
                (Code::E0236, "Automatic type conversions disabled.")
            } else if flags_lax {
                (Code::W0230, "Implicit type mismatch.")
            } else {
                (Code::E0227, "Implicit type mismatch.")
            };
            let from = self
                .resolver
                .shape(&ty)
                .map_or("variant", |s| s.etype.basic_name());
            let message = format!("{text} Needed {needed}, got {from}.");
            self.resolver.report(code, location, message);
            return code != Code::W0230;
        }
        let wanted = Kind::of(&self.resolver.resolved_deep(wanted, MAX_TYPEDEF_DEPTH));
        let source = Source::Typed(&ty);
        let (code, text) = match source.supply(wanted, flags) {
            Supply::Converted => return false,
            Supply::Explicit => (Code::E0236, "Automatic type conversions disabled."),
            Supply::Lax => (Code::W0230, "Implicit type mismatch."),
            Supply::Mismatch => (Code::E0227, "Implicit type mismatch."),
        };
        let message = format!(
            "{text} Needed {}, got {}.",
            wanted.basic_name(),
            source.kind().basic_name()
        );
        self.resolver.report(code, location, message);
        code != Code::W0230
    }

    fn file_line(&self, span: Span) -> String {
        self.message_place(span)
            .map_or_else(String::new, |(name, line)| format!("{name}:{line}"))
    }

    fn params(&self, def: DefId) -> Option<Vec<ParamFacts>> {
        let facts = self.resolver.defs.facts.get(def.index())?;
        if facts.params.is_empty() {
            return None;
        }
        Some(
            facts
                .params
                .iter()
                .map(|p| ParamFacts {
                    name: p.name.clone(),
                    has_default: p.default.is_some(),
                    default_value: None,
                    kept_default: p.default.as_ref().is_some_and(|default| {
                        !self.resolver.profile.two_passes()
                            || match &default.kind {
                                ValueKind::Literal(_) | ValueKind::Cast(_) => true,
                                ValueKind::Name(name) => self
                                    .resolver
                                    .lookup_global(name)
                                    .and_then(|id| self.resolver.index.def(id))
                                    .is_some_and(|def| def.kind == DefKind::Field),
                                ValueKind::Translate(_)
                                | ValueKind::Indexed(_)
                                | ValueKind::Other => false,
                            }
                    }),
                    optional: p.optional,
                    passing: p.passing,
                })
                .collect(),
        )
    }

    fn array_length(&self, def: DefId) -> Option<u32> {
        match self.resolver.defs.facts.get(def.index())?.array.as_ref()? {
            ArrayDim::Sized(length) => Some(*length),
            ArrayDim::Unsized | ArrayDim::Unknown => None,
        }
    }

    fn is_local(&self, def: DefId) -> bool {
        self.resolver
            .index
            .def(def)
            .is_some_and(|d| matches!(d.kind, DefKind::Local | DefKind::Param))
    }

    fn constant(&self, def: DefId) -> bool {
        self.resolver
            .defs
            .facts
            .get(def.index())
            .is_some_and(|f| f.constant)
    }

    fn constness(&self, def: DefId) -> Constness {
        if !self.constant(def) {
            return Constness::Variable;
        }

        if let Some(constant) = self.resolver.enums.integer_items.get(&def) {
            return Constness::Known(*constant);
        }
        // FTEF-34.15: a float or vector constant whose initialiser expression folded is that
        // value.
        if let Some(known) = self.folded_value(def) {
            return Constness::Known(known);
        }
        match self.resolver.defs.literals.get(&def) {
            Some(LiteralValue::Float(bits)) => {
                Constness::Known(self.number_constant(def, f32::from_bits(*bits)))
            }
            Some(LiteralValue::Vector(bits)) => {
                Constness::Known(Constant::vector(bits.map(f32::from_bits)))
            }
            Some(LiteralValue::String(text)) => Constness::Known(Constant::string(text == "\"\"")),
            Some(LiteralValue::Builtin { .. } | LiteralValue::Text(_)) => Constness::Opaque,
            // An enum's item and any other initialised constant whose value is not kept.
            None if self.resolver.index.def(def).is_some_and(|d| d.initialized) => {
                Constness::Opaque
            }
            None => Constness::Variable,
        }
    }

    fn shape(&self, ty: &Type) -> Option<Shape> {
        self.resolver.shape(ty)
    }

    fn flags_at(&self, at: usize) -> CompilerFlags {
        CompilerFlags::at(self.flags, at)
    }

    fn lex_flags_at(&self, at: usize) -> LexFlags {
        let index = self.lex.partition_point(|&(from, _)| from <= at);
        index
            .checked_sub(1)
            .and_then(|i| self.lex.get(i))
            .map_or_default(|&(_, flags)| flags)
    }

    fn target_at(&self, at: usize) -> OpcodeTarget {
        self.resolver.target_at(at)
    }

    fn context(&self) -> Context {
        self.resolver.context(self.flags)
    }

    fn frame_rate_at(&self, at: usize) -> FrameRate {
        self.resolver.frame_rate_at(at)
    }

    fn string_text(&self, def: DefId) -> Option<String> {
        if !self.constant(def) {
            return None;
        }
        match self.resolver.defs.literals.get(&def) {
            Some(LiteralValue::String(text)) => Some(unquoted(text)),
            _ => None,
        }
    }

    fn string_bytes(&self, def: DefId, flags: qc_lexer::LexFlags) -> Option<Vec<u8>> {
        if !self.constant(def) {
            return None;
        }
        let Some(LiteralValue::String(text)) = self.resolver.defs.literals.get(&def) else {
            return None;
        };
        let lexed = qc_lexer::lex_flagged(
            &qs_bytes::latin1_encode(text),
            self.lex_dialect(),
            flags,
            &|_| None,
        );
        let mut bytes = Vec::new();
        for token in &lexed.tokens {
            if let qc_lexer::TokenKind::String(part) = &token.kind {
                bytes.extend_from_slice(part);
            }
        }
        Some(bytes)
    }

    fn initialised_elements(&self, def: DefId) -> Option<usize> {
        self.resolver.defs.facts.get(def.index())?.elements
    }

    fn accessor(&self, ty: &Type, member: &str) -> Option<AccessorFacts> {
        let mut current = self.resolver.resolved(ty);
        for _ in 0..MAX_TYPEDEF_DEPTH {
            let Type::Named(name) = &current else {
                return None;
            };
            if let Some(facts) = self
                .resolver
                .types
                .accessors
                .get(&(name.to_string(), member.to_owned()))
            {
                return Some(facts.clone());
            }
            let parent = self.resolver.class_parent_type(&current)?;
            current = parent;
        }
        None
    }

    fn is_accessor(&self, ty: &Type) -> bool {
        self.resolver.is_accessor_type(ty)
    }

    fn typedef_free(&self, ty: &Type) -> Type {
        self.resolver.resolved(ty)
    }

    fn has_accessors(&self, ty: &Type) -> bool {
        let mut current = self.resolver.resolved(ty);
        for _ in 0..MAX_TYPEDEF_DEPTH {
            let Type::Named(name) = &current else {
                return false;
            };
            if self
                .resolver
                .types
                .accessors
                .keys()
                .any(|(owner, _)| owner == name.as_ref())
            {
                return true;
            }
            let Some(parent) = self.resolver.class_parent_type(&current) else {
                return false;
            };
            current = parent;
        }
        false
    }

    fn helper(&self, name: &str) -> Option<DefId> {
        self.resolver.lookup_global(name)
    }

    fn component(&self, def: DefId, word: u32) -> Option<DefId> {
        let suffix = ["_x", "_y", "_z"].get(usize::try_from(word).ok()?)?;
        let definition = self.resolver.index.def(def)?;
        let name = format!("{}{suffix}", definition.name);
        // FTEF-9.29: a vector member's component is its class's member.
        match definition.member_of {
            Some(class) => self.resolver.member_in(class, &name),
            None => self.resolver.lookup_global(&name),
        }
    }

    fn field_component(&self, def: DefId) -> bool {
        self.resolver
            .defs
            .facts
            .get(def.index())
            .is_some_and(|facts| facts.field_component)
    }

    fn in_class(&self) -> bool {
        self.in_class
    }

    fn this_type(&self) -> Option<Type> {
        // FTEF-18.40: a nested function's `this` is that of the member function around it.
        let mut owner = self.owner?;
        while let Some(around) = self.resolver.defs.enclosing.get(&owner) {
            owner = around.scope.owner;
        }
        let class = self.resolver.index.def(owner)?.member_of?;
        let name = &self.resolver.index.def(class)?.name;
        Some(Type::Named(name.as_str().into()))
    }

    fn fteqcc(&self) -> bool {
        self.resolver.profile.fteqcc_diagnostics()
    }

    fn gmqcc(&self) -> bool {
        self.resolver.profile.gmqcc()
    }

    fn missing_return_values(&self) -> qc_preproc::GmqccReport {
        self.resolver.gmqcc.codegen.missing_return_values
    }

    fn return_assigned_before(&self) -> bool {
        let Some(owner) = self.owner else {
            return false;
        };
        let index = &self.resolver.index;
        index
            .earlier_bodies
            .iter()
            .filter(|&&(def, _)| def == owner)
            .map(|(_, body)| body)
            .chain(index.bodies.get(&owner))
            .any(|body| body.tree().assigns_return())
    }

    fn builtin(&self, def: DefId) -> bool {
        self.resolver
            .defs
            .builtin_functions
            .values()
            .any(|&builtin| builtin == def)
    }

    fn intrinsic(&mut self, intrinsic: Intrinsic, span: Span) -> Option<DefId> {
        let def = self.resolver.intrinsic_def(intrinsic);
        if def.is_none() {
            let location = self.resolver.at(self.file, span);
            self.resolver.want_intrinsic(intrinsic, location);
        }
        def
    }

    fn intrinsic_of(&self, def: DefId) -> Option<Intrinsic> {
        self.resolver.intrinsic_of(def)
    }

    fn report(&mut self, code: Code, span: Span, message: String) {
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        self.resolver.report(code, location, message);
    }

    fn class_member(&self, ty: &Type, name: &str, at: usize) -> Option<DefId> {
        let member = self.resolver.class_member(ty, name)?;
        (!self.inline_member || self.resolver.declared_by(member, self.file, at)).then_some(member)
    }

    fn class_name(&self, ty: &Type) -> Option<String> {
        let class = self.resolver.class_of(ty)?;
        self.resolver.index.def(class).map(|def| def.name.clone())
    }

    fn class_undefined(&self, ty: &Type) -> bool {
        // `parentclass` is set where the class is defined, its parent the entity by default.
        self.resolver.class_of(ty).is_some_and(|class| {
            self.resolver
                .classes
                .infos
                .get(&class)
                .is_none_or(|c| c.shape.is_none() && c.parent.is_none())
        })
    }

    fn type_named(&self, def: DefId) -> Option<Type> {
        if !self.resolver.types.type_defs.contains(&def) {
            return None;
        }
        let def = self.resolver.index.def(def)?;
        Some(Type::Named(def.name.as_str().into()))
    }

    fn struct_of_no_size(&self, ty: &Type) -> bool {
        self.resolver.struct_of_no_size(ty)
    }

    fn typecmp_lax(&self, a: &Type, b: &Type) -> bool {
        self.resolver.typecmp_lax(a, b)
    }

    fn typecmp(&self, a: &Type, b: &Type) -> bool {
        self.resolver.typecmp(a, b)
    }

    fn type_name(&self, ty: &Type) -> String {
        self.resolver.type_name(ty)
    }

    fn struct_member(&self, ty: &Type, name: &str) -> Option<StructMemberFacts> {
        self.resolver.struct_member(ty, name)
    }

    fn explicit_cast(&mut self, source: Source<'_>, to: &Type, span: Span) -> bool {
        if self.struct_cast_refused(source, to, span) {
            return true;
        }
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        let flags = CompilerFlags::at(self.flags, span.start);
        let from = match source {
            Source::Typed(from) => from.clone(),
            Source::Literal(literal) => literal.ty.value_type(),
        };
        if let Some(refused) = self.resolver.strict_enum_cast(&from, to, location, flags) {
            return refused;
        }
        let to = self.resolver.resolved_deep(to, MAX_TYPEDEF_DEPTH);
        // FTEF-23.8: a cast to a boolean is its logical truth, with no message.
        if matches!(to.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat)) {
            return false;
        }
        let typed;
        let source = match source {
            Source::Typed(ty) => {
                typed = self.resolver.resolved_deep(ty, MAX_TYPEDEF_DEPTH);
                Source::Typed(&typed)
            }
            Source::Literal(_) => source,
        };
        match source.cast_explicit(&to, flags) {
            Cast::Refused => {
                let from = match source {
                    Source::Typed(ty) => self.resolver.type_name(ty),
                    Source::Literal(_) => source.name(),
                };
                let message = format!(
                    "Cannot cast from {from} to {}",
                    self.resolver.type_name(&to)
                );
                self.resolver.report(Code::E0213, location, message);
                true
            }
            Cast::StringPointerDisabled => {
                let message = "pointer<->string casts were disabled.".to_owned();
                self.resolver.report(Code::E0237, location, message);
                false
            }
            Cast::Silent | Cast::Implicit | Cast::Lax => false,
        }
    }

    fn cast(&mut self, source: Source<'_>, to: &Type, span: Span) -> bool {
        if self.struct_cast_refused(source, to, span) {
            return true;
        }
        self.resolver.settle(span.start);
        let location = self.resolver.at(self.file, span);
        let flags = CompilerFlags::at(self.flags, span.start);
        self.resolver.cast_value(source, to, location, flags)
    }
}
