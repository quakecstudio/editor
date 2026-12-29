// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseInitializerType_Internal

//! A braced initialiser read against its type, as `QCC_PR_ParseInitializerType_Internal`
//! reads it element by element (FTEF-19.47): an array's elements up to its size, a struct's up
//! to its members, a union's one, each member's in turn, and each value as a definition's value
//! is; what is left over is the reader's caller's to read.

use crate::resolve::resolver::Resolver;
use qc_diag::Code;
use qc_preproc::{CompilerFlags, FrameRate};
use qc_progs::{Op, OpcodeTarget};

use crate::lower::{
    IntConst, RawAggregate, RawBraces, RawElement, RawValue, StructOrigin, ValueKind,
};
use crate::resolve::init::{Fatal, Holder};
use crate::symbol::FileId;
use crate::tree::Context;
use crate::ty::{SimpleType, Type};

/// Where an aggregate stands, which decides what reads what it leaves over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum AggregateSite {
    /// A global's initialiser: `QCC_PR_ParseDefs` reads on.
    Global,
    /// A local's initialiser: the body's statements read on.
    Local,
    /// Inside another aggregate, whose loop expects `,` or `}`.
    Nested,
}

/// The definition an aggregate initialises, which its values are read for.
#[derive(Clone, Copy)]
pub(in crate::resolve) struct Initialised<'d> {
    /// Its name.
    pub(in crate::resolve) name: &'d str,
    /// Where it is defined.
    pub(in crate::resolve) holder: Holder,
}

/// A struct member as the reader takes it: its name, type and array sizes.
struct Part {
    name: String,
    ty: Type,
    sizes: Vec<Option<u32>>,
}

impl Resolver<'_> {
    /// The unit's output targets and frame rates, each with the offset it holds from, in a
    /// [`Context`] with the compiler flags `flags`.
    pub(in crate::resolve) fn context(&self, flags: &[(usize, CompilerFlags)]) -> Context {
        let source = self.source(self.reading.unit);
        Context::new(
            flags.to_vec(),
            source.map_or_else(Vec::new, |source| source.targets.to_vec()),
            source.map_or_else(Vec::new, |source| source.frame_rates.to_vec()),
        )
    }

    /// The opcode target at offset `at` of the unit (FTEF-27.1): the last `#pragma target`
    /// at or before it, else the first.
    pub(in crate::resolve) fn target_at(&self, at: usize) -> OpcodeTarget {
        let marks = self
            .source(self.reading.unit)
            .map_or(&[][..], |source| source.targets);
        Context::mark_at(marks, at)
    }

    /// `qcc_framerate` at offset `at` of the unit (FTEF-14.88): the last `#pragma framerate`'s
    /// at or before it, else the first, the command line's.
    pub(in crate::resolve) fn frame_rate_at(&self, at: usize) -> FrameRate {
        let marks = self
            .source(self.reading.unit)
            .map_or(&[][..], |source| source.frame_rates);
        Context::mark_at(marks, at)
    }

    /// FTEF-19.47: the aggregate `aggregate` initialising `def`, of type `ty`, at `site`.
    pub(in crate::resolve) fn check_aggregate(
        &mut self,
        file: FileId,
        aggregate: &RawAggregate,
        ty: &Type,
        def: Initialised<'_>,
        site: AggregateSite,
    ) -> Result<(), Fatal> {
        let element = RawElement::Braces(aggregate.init.clone());
        self.read_element(file, &aggregate.sizes, ty, &element, def, site)
    }

    /// One element against `sizes` (the array dimensions left) and `ty`.
    fn read_element(
        &mut self,
        file: FileId,
        sizes: &[Option<u32>],
        ty: &Type,
        element: &RawElement,
        def: Initialised<'_>,
        site: AggregateSite,
    ) -> Result<(), Fatal> {
        if let Some((size, inner)) = sizes.split_first() {
            // "arrays go recursive": `QCC_PR_Expect("{")`, a string standing for a `char` array.
            let braces = match element {
                RawElement::Braces(braces) => braces,
                RawElement::Value(value) => {
                    if site == AggregateSite::Nested {
                        let (text, span) = element.first();
                        let location = self.at(file, span);
                        self.report(Code::E0204, location, format!("expected {{, found {text}"));
                        return Err(Fatal);
                    }
                    return self.read_value(file, ty, value, def);
                }
            };
            if braces.designated {
                return Ok(());
            }
            let limit = size.and_then(|n| usize::try_from(n).ok());
            return self.read_parts(file, braces, limit, site, |r, _, e| {
                r.read_element(file, inner, ty, e, def, AggregateSite::Nested)
            });
        }
        let ty = self.resolved(ty);
        // FTEF-5.2: an array type's braces are its one member's elements,
        // `QCC_PR_ParseInitializerType`'s "weird typedefed array hack", which a value where they
        // belong is not.
        if let Some(array) = self
            .struct_def_of(&ty)
            .filter(|array| array.origin == StructOrigin::ArrayType)
            && let Some(member) = array.members.first()
        {
            let sizes: Vec<Option<u32>> = member.sizes.iter().map(IntConst::size).collect();
            return self.read_element(file, &sizes, &member.ty, element, def, site);
        }
        let braces = match element {
            RawElement::Value(value) => return self.read_value(file, &ty, value, def),
            RawElement::Braces(braces) => braces,
        };
        if let Type::Pointer(pointee) = &ty {
            return self.read_pointer_braces(file, pointee, braces, def, site);
        }
        if ty == Type::Simple(SimpleType::Vector) {
            // "vectors can be treated as an array of 3 floats".
            let float = Type::Simple(SimpleType::Float);
            return self.read_element(file, &[Some(3)], &float, element, def, site);
        }
        // FTEF-19.53: a scalar's value is an expression, which `{` cannot start.
        let scalar = matches!(
            ty,
            Type::Simple(SimpleType::Float | SimpleType::String | SimpleType::Entity)
                | Type::Field(_)
        ) || ty.fteqcc_scalar().is_some();
        if scalar {
            let location = self.at(file, braces.open);
            self.report(Code::E0201, location, "\"{\" - not a name".to_owned());
            return Err(Fatal);
        }
        let Some(struct_def) = self.struct_def_of(&ty) else {
            return Ok(());
        };
        if braces.designated {
            // FTEF-19.64: after a `.` first, every element names its member.
            if let Some(plain) = braces.plain {
                let location = self.at(file, plain);
                let message = "designated initialisers require all members to be initialised \
                               the same way"
                    .to_owned();
                self.report(Code::E0372, location, message);
                return Err(Fatal);
            }
            // Each element is read as the member it names is (`QCC_PR_FindStructMember`,
            // then `QCC_PR_ParseInitializerType` of the member's type).
            let named: Vec<(Type, Vec<Option<u32>>)> = braces
                .names
                .iter()
                .map(|name| {
                    struct_def.members.iter().find(|m| m.name == *name).map_or(
                        (Type::Unknown, Vec::new()),
                        |m| {
                            let sizes = m.array.iter().map(|s| s.trim().parse().ok()).collect();
                            (m.ty.clone(), sizes)
                        },
                    )
                })
                .collect();
            // `if (isinited[def.ofs] & (1u<<reloffset))`: a member named again, or a second
            // member of a union, whose members all start at 0, is already initialised.
            for (at, (element, name)) in braces.elements.iter().zip(&braces.names).enumerate() {
                let again = braces.names.iter().take(at).any(|before| before == name);
                if again || (struct_def.union && at > 0) {
                    let location = self.at(file, element.first().1);
                    let message = format!("{}.{name} was already ininitialised", struct_def.name);
                    self.report(Code::E0355, location, message);
                    return Err(Fatal);
                }
            }
            for (element, (member_ty, sizes)) in braces.elements.iter().zip(&named) {
                if *member_ty != Type::Unknown {
                    self.read_element(file, sizes, member_ty, element, def, AggregateSite::Nested)?;
                }
            }
            return Ok(());
        }
        if struct_def.parent.is_some() {
            if let Some(first) = braces.elements.first() {
                let location = self.at(file, first.first().1);
                let message = "inherited structs must use designated initialisers".to_owned();
                self.report(Code::E0354, location, message);
                return Err(Fatal);
            }
            return Ok(());
        }
        let members: Vec<Part> = struct_def
            .members
            .iter()
            .filter(|m| !m.is_static && !m.is_virtual)
            .map(|m| Part {
                name: m.name.clone(),
                ty: m.ty.clone(),
                sizes: m.array.iter().map(|s| s.trim().parse().ok()).collect(),
            })
            .collect();
        if struct_def.union
            && let (Some(element), Some(second)) = (braces.elements.get(1), members.get(1))
        {
            // Each member of a union starts at 0, so the second is already initialised.
            let location = self.at(file, element.first().1);
            let message = format!(
                "member {}.{} was already ininitialised",
                struct_def.name, second.name
            );
            self.report(Code::E0355, location, message);
            return Err(Fatal);
        }
        // FTEF-19.65: the loop ends at the last member, before the `}` after a trailing `,`.
        if let Some(close) = braces.trailing
            && braces.elements.len() == members.len()
            && site != AggregateSite::Nested
        {
            let location = self.at(file, close);
            let message = "Missing semicolon at end of definition".to_owned();
            self.report(Code::W0203, location, message);
            self.report(Code::E0203, location, "\"}\" is not a type".to_owned());
            return Err(Fatal);
        }
        self.read_parts(
            file,
            braces,
            Some(members.len()),
            site,
            |r, at, e| match members.get(at) {
                Some(member) => r.read_element(
                    file,
                    &member.sizes,
                    &member.ty,
                    e,
                    def,
                    AggregateSite::Nested,
                ),
                None => Ok(()),
            },
        )
    }

    /// A value element, cast to `ty` as a definition's value is (FTEF-19.31).
    fn read_value(
        &mut self,
        file: FileId,
        ty: &Type,
        value: &RawValue,
        def: Initialised<'_>,
    ) -> Result<(), Fatal> {
        self.check_value(file, def.name, ty, Some(value), def.holder)?;
        // FTEF-34.9: a global's item that is an expression is read at global scope, as the
        // global's own value would be, and folded once the global is declared.
        if matches!(def.holder, Holder::Global) && matches!(value.kind, ValueKind::Other) {
            self.aggregate_items.push((value.clone(), ty.clone()));
        }
        Ok(())
    }

    /// FTEF-19.56: a pointer's braces are a nameless array of what it points to, each element
    /// read as a `static`'s or a global's value, whose address the pointer takes by
    /// `OP_GLOBALADDRESS`: refused by a target without it, a statement global scope cannot
    /// generate, and no constant for a global or a `static` to hold.
    fn read_pointer_braces(
        &mut self,
        file: FileId,
        pointee: &Type,
        braces: &RawBraces,
        def: Initialised<'_>,
        site: AggregateSite,
    ) -> Result<(), Fatal> {
        let holder = match def.holder {
            Holder::Global => Holder::Global,
            Holder::Static(scope) | Holder::Const(scope) | Holder::Local(scope) => {
                Holder::Static(scope)
            }
        };
        let element_def = Initialised { name: "", holder };
        self.read_parts(file, braces, None, site, |r, _, e| {
            r.read_element(file, &[], pointee, e, element_def, AggregateSite::Nested)
        })?;
        let location = self.at(file, braces.open);
        if !self.target_at(braces.open.start).valid(Op::Globaladdress) {
            let message = "Address-of operator is not supported in this form without extensions. \
                           Consider the use of: #pragma target fte"
                .to_owned();
            self.report(Code::E0331, location, message);
            return Err(Fatal);
        }
        if matches!(def.holder, Holder::Global) {
            let message = "Unable to generate statements at global scope (GLOBALADDRESS).";
            self.report(Code::E0345, location, message.to_owned());
        }
        if matches!(def.holder, Holder::Global | Holder::Static(_)) {
            let message = format!("initializer for '{}' is not constant", def.name);
            self.report(Code::E0214, location, message);
        }
        Ok(())
    }

    /// The elements of `braces`, of which the reader takes `limit`, each read by `read`; the
    /// first one past the limit is left to what reads on at `site`.
    fn read_parts(
        &mut self,
        file: FileId,
        braces: &RawBraces,
        limit: Option<usize>,
        site: AggregateSite,
        mut read: impl FnMut(&mut Self, usize, &RawElement) -> Result<(), Fatal>,
    ) -> Result<(), Fatal> {
        for (at, part) in braces.elements.iter().enumerate() {
            if limit.is_some_and(|limit| at >= limit) {
                self.left_over(file, part, site);
                return Err(Fatal);
            }
            read(self, at, part)?;
        }
        Ok(())
    }

    /// The element `part` an aggregate did not take, read by what follows it at `site`.
    fn left_over(&mut self, file: FileId, part: &RawElement, site: AggregateSite) {
        let (text, span) = part.first();
        let location = self.at(file, span);
        match site {
            AggregateSite::Nested => {
                self.report(Code::E0204, location, format!("expected }}, found {text}"));
            }
            AggregateSite::Global | AggregateSite::Local => {
                let message = "Missing semicolon at end of definition".to_owned();
                self.report(Code::W0203, location, message);
                if site == AggregateSite::Global {
                    self.report(Code::E0203, location, format!("\"{text}\" is not a type"));
                } else {
                    let message = "Statement does not do anything".to_owned();
                    self.report(Code::W0204, location, message);
                    self.report(Code::E0204, location, "expected ;, found }".to_owned());
                }
            }
        }
    }
}
