// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseEnum

//! Enums and their values (FTE-15, FTEF-8, FTEF-19.10, FTEF-19.36).

use crate::resolve::resolver::Resolver;
use std::collections::HashMap;

use qc_diag::Code;
use qc_progs::Op;

use crate::cast::{ConstType, Kind, Source, Supply};
use crate::check::constant::Constant;
use crate::check::fold::{Folded, fold};
use crate::lower::{
    EnumItem, GmqccAttribute, GmqccEnum, LiteralValue, RawDecl, RawValue, ValueKind,
};
use crate::symbol::{DefId, DefKind, Definition, FileId, Location};
use crate::ty::{SimpleType, Type};

/// The enums defined so far, and the one being read.
#[derive(Debug, Default)]
pub(in crate::resolve) struct Enums {
    /// The named enums' types by their names, each its base type (FTEF-19.10, FTEF-8.6).
    pub(in crate::resolve) types: HashMap<String, Type>,
    /// The base type of each `enum class`, whose values are of its own type (FTEF-19.10).
    pub(in crate::resolve) strict: HashMap<String, Type>,
    /// The value of each name of a named enum, by the enum's name and the name's (FTEF-19.36).
    pub(in crate::resolve) values: HashMap<(String, String), f64>,
    /// Whether the enum being declared names a type already, so `QCC_PR_ParseEnum` reads its
    /// name as the base type and keeps no names under it (FTEF-19.10).
    pub(in crate::resolve) redeclared: bool,
    /// The value the next name of the enum being read gets when it is given none
    /// (FTEF-19.10).
    pub(in crate::resolve) next: EnumCursor,
    /// The value of each item of an enum of an integer base, the constant `QCC_MakeIntConst`
    /// and its kin make of it (FTEF-19.52).
    pub(in crate::resolve) integer_items: HashMap<DefId, Constant>,
}

/// Where the count of the enum being read is (FTEF-19.10).
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::resolve) enum EnumCursor {
    /// At its first name: 0, or 1 for `enumflags`.
    #[default]
    Start,
    /// At this value.
    Known(f64),
    /// After a value the model does not compute.
    Unknown,
}

impl<'a> Resolver<'a> {
    /// Whether the base of the enum whose first name is `item` is refused, reported at its
    /// place: a `:` after a name already a type, a base naming the enum itself, or a name in
    /// it that is no type.
    fn enum_base_refused(&mut self, decl: &RawDecl, item: &EnumItem, location: Location) -> bool {
        // FTEF-19.85: a name already a type is read as the legacy base (`QCC_PR_ParseType(false,
        // true, false)`, FTEF-19.10), so a `:` after it is where `QCC_PR_Expect("{")` fails. An
        // enum with no name has no such word; the flag is the last named enum's.
        if self.enums.redeclared && item.enum_name.is_some() && item.colon.is_some() {
            self.report(Code::E0204, location, "expected {, found :".to_owned());
            return true;
        }
        // FTEF-19.85: `QCC_PR_ParseEnum` reads the base before it makes the enum's type, so a
        // base that names the enum is no type yet.
        if !self.enums.redeclared
            && let Some(name) = &item.enum_name
            && self.mentions(&item.base, name)
        {
            self.report(Code::E0203, location, format!("\"{name}\" is not a type"));
            return true;
        }
        // FTEF-19.37: the base type after `:` is a type.
        self.check_type_names(&item.base, &[], decl.span.start, location)
    }

    /// An enum's name (FTEF-19.10): a constant of the enum's base type whose value is the one
    /// after `=`, a literal or a constant, or else the one before it plus one, doubled for
    /// `enumflags`. `QCC_PR_ParseEnum` makes it with `QCC_PR_DummyDef`, which looks for no
    /// earlier definition (FTEF-17.10).
    pub(in crate::resolve) fn declare_enum_item(
        &mut self,
        file: FileId,
        decl: &'a RawDecl,
        item: &EnumItem,
        location: Location,
    ) {
        if let Some(gmqcc) = &item.gmqcc {
            self.declare_gmqcc_enum_item(file, decl, item, gmqcc, location);
            return;
        }
        self.resolve_uses(file, None, &decl.uses);
        if item.first && self.enum_base_refused(decl, item, location) {
            return;
        }
        if item.legacy {
            self.report(
                Code::W0224,
                location,
                "legacy enum base type. Use \"enum [class] [name_e]:type\" instead".to_owned(),
            );
        }
        let base = self.resolved(&item.base);
        // FTEF-19.44: a base that is a class, a struct or a union, as the legacy form reads a
        // class's name, is no number: "values for enums of this type must be initialised".
        let class_base = self.enums.redeclared
            && item.enum_name.as_ref().is_some_and(|n| {
                self.has_name_key(&self.classes.names, n)
                    || self.types.struct_defs.contains_key(&self.type_key(n))
            })
            || matches!(&base, Type::Named(n) if self.has_name_key(&self.classes.names, n))
            || self.is_struct_type(&base);
        if class_base {
            self.report(
                Code::E0229,
                location,
                "values for enums of this type must be initialised".to_owned(),
            );
            return;
        }
        let numeric = base.fteqcc_kind().is_numeric();
        if item.first {
            self.enums.next = EnumCursor::Start;
        }
        let next = match self.enums.next {
            EnumCursor::Start => Some(if item.flags { 1.0 } else { 0.0 }),
            EnumCursor::Known(next) => Some(next),
            EnumCursor::Unknown => None,
        };
        let value: Option<f64> = match item.value.as_ref() {
            None => {
                if !numeric && base.fteqcc_kind() != Kind::Opaque {
                    self.report(
                        Code::E0229,
                        location,
                        "values for enums of this type must be initialised".to_owned(),
                    );
                    None
                } else {
                    next
                }
            }
            Some(value) => self.enum_value(file, value, item.number, next, &base),
        };
        if item.flags
            && let Some(v) = value
        {
            self.warn_enumflag(v, &base, location);
        }
        // FTEF-19.36: a name an enum gave again with another value is "NAME::ITEM already
        // declared".
        if let (Some(enum_name), Some(v), false) = (&item.enum_name, value, self.enums.redeclared) {
            // FTEF-19.33: the enum is found in any case under `-Fcaseinsens`; the name is
            // compared exactly (`strcmp (acc->fieldname, name)`), so `A` and `a` are two.
            let key = (self.type_key(enum_name), decl.name.clone());
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEF-19.36: FTEQCC compares the constants' values exactly"
            )]
            let differs = self.enums.values.get(&key).is_some_and(|old| *old != v);
            if differs {
                let message = format!("{enum_name}::{} already declared", decl.name);
                self.report(Code::E0251, location, message);
            }
            self.enums.values.entry(key).or_insert(v);
        }
        // A value the model does not compute leaves every later implicit one unknown.
        self.enums.next = value.map_or(EnumCursor::Unknown, |v| {
            if item.flags {
                // FTEF-19.10: `next_i <<= 1;` then `if (!next_i) next_f = next_i = 1;`, where
                // `next_i` holds the value's integer part.
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "spec FTEF-19.10: `next_i = next_f` keeps the value's integer part"
                )]
                let whole = v as i64;
                EnumCursor::Known(if whole.wrapping_shl(1) == 0 {
                    1.0
                } else {
                    v * 2.0
                })
            } else {
                EnumCursor::Known(v + 1.0)
            }
        });
        let literal = value
            .filter(|_| base == Type::Simple(SimpleType::Float))
            .map(|v| {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "spec FTEF-19.10: `QCC_MakeFloatConst(next_f)` stores the value as a float"
                )]
                let single = v as f32;
                LiteralValue::Float(single.to_bits())
            });
        // The same declaration read by the other pass is one definition for navigation.
        if self
            .defs
            .globals
            .get(&decl.name)
            .into_iter()
            .flatten()
            .any(|id| {
                self.index
                    .def(*id)
                    .is_some_and(|d| d.location == location && d.ty == decl.ty)
            })
        {
            return;
        }
        // FTEF-17.10: a new definition each time, never a redeclaration, which the name's
        // lookups find before the older ones (`Hash_Add`, FTEF-19.33).
        if let Type::Named(strict) = &decl.ty
            && decl.ty != base
            // The same base for every name of the enum, so the chain is walked once.
            && self.enums.strict.get(strict.as_ref()) != Some(&base)
            && !self.base_reaches(&base, strict)
        {
            self.enums.strict.insert(strict.to_string(), base.clone());
        }
        let id = self.push_def(Definition {
            name: decl.name.clone(),
            ty: decl.ty.clone(),
            kind: DefKind::Global,
            location,
            owner: None,
            initialized: true,
            member_of: None,
            generated: false,
        });
        if let Some(newer) = self.defs.globals.get_mut(&decl.name)
            && let Some(last) = newer.pop()
        {
            newer.insert(0, last);
        }
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = true;
        }
        if let Some(literal) = literal {
            self.defs.literals.insert(id, literal);
        }
        if let Some(constant) = value.and_then(|v| integer_item(base.fteqcc_kind(), v)) {
            self.enums.integer_items.insert(id, constant);
        }
    }

    /// A name of a GMQCC enum, as `parse_enum` makes it (GMQ-31): a float constant declared
    /// before its value is read, so the value may name it; its value the one after `=`, else
    /// the count, which `: flag` doubles first and every other enum takes one past; `: reverse`
    /// numbers the names down to 0 whatever is written.
    fn declare_gmqcc_enum_item(
        &mut self,
        file: FileId,
        decl: &'a RawDecl,
        item: &EnumItem,
        gmqcc: &GmqccEnum,
        location: Location,
    ) {
        if gmqcc.position == 0 {
            // GMQ-31.1: `enum` is followed by `{` or `:`, so an enum has no name.
            if item.enum_name.is_some() {
                let message = "expected `{` or `:` after `enum` keyword".to_owned();
                self.report(Code::E0204, location, message);
            }
            if let GmqccAttribute::Invalid(word) = &gmqcc.attribute {
                let message = format!("invalid attribute `{word}` for enumeration");
                self.report(Code::E0204, location, message);
            }
            // `qcfloat_t num = 0;`, and `num = 1;` for `flag`.
            let start = if gmqcc.attribute == GmqccAttribute::Flag {
                1.0
            } else {
                0.0
            };
            self.enums.next = EnumCursor::Known(start);
        }
        // GMQ-31.3: `parser_find_field`, then `parser_find_global`, finds no earlier name.
        if let Some(old) = self.lookup_global(&decl.name) {
            let place = self.index.def(old).and_then(|d| {
                let place = self.inputs.places.get(&d.location.file)?;
                Some(format!(
                    "{}:{}",
                    place.name,
                    place.line(d.location.span.start)
                ))
            });
            let message = format!(
                "value `{}` has already been declared here: {}",
                decl.name,
                place.unwrap_or_default()
            );
            self.report(Code::E0251, location, message);
        }
        // GMQ-31.1: `var->m_constval.vfloat = (flag) ? (num *= 2) : (num ++);`.
        let count = match self.enums.next {
            EnumCursor::Known(count) => count,
            EnumCursor::Start | EnumCursor::Unknown => 0.0,
        };
        let implicit = if gmqcc.attribute == GmqccAttribute::Flag {
            count * 2.0
        } else {
            count
        };
        let next = if gmqcc.attribute == GmqccAttribute::Flag {
            implicit
        } else {
            implicit + 1.0
        };
        let id = self.push_def(Definition {
            name: decl.name.clone(),
            ty: decl.ty.clone(),
            kind: DefKind::Global,
            location,
            owner: None,
            initialized: true,
            member_of: None,
            generated: false,
        });
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = true;
        }
        self.defs.literals.insert(id, float_literal(implicit));
        // `parser_addglobal` before `parse_expression_leave`: the value may name the item.
        self.resolve_uses(file, None, &decl.uses);
        let written = item.value.as_ref().map(|value| {
            let folded = match (&value.kind, item.number) {
                (ValueKind::Literal(_), Some(bits)) => Some(f64::from(f32::from_bits(bits))),
                _ => self.folded_enum_value(file, value, Kind::Float),
            };
            // GMQ-31.1: "constant value or expression expected".
            if folded.is_none() {
                let at = self.at(file, value.span);
                let message = "constant value or expression expected".to_owned();
                self.report(Code::E0228, at, message);
            }
            folded
        });
        let value = written.flatten().unwrap_or(implicit);
        // `num = (var->m_constval.vfloat = asvalue->m_constval.vfloat) + 1;`
        self.enums.next = EnumCursor::Known(if written.is_some() { value + 1.0 } else { next });
        // GMQ-31.2: `values[i]->m_constval.vfloat = values.size() - i - 1;`.
        let value = if gmqcc.attribute == GmqccAttribute::Reverse {
            let after = gmqcc.count.saturating_sub(gmqcc.position).saturating_sub(1);
            u32::try_from(after).map_or(value, f64::from)
        } else {
            value
        };
        self.defs.literals.insert(id, float_literal(value));
    }

    /// FTEF-19.10: an `enumflags` value that is no whole number, or has more than one bit set,
    /// is FTEQCC's warning.
    pub(in crate::resolve) fn warn_enumflag(
        &mut self,
        value: f64,
        base: &Type,
        location: Location,
    ) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec FTEF-19.10: `i = (longlong)next_f;` truncates the value to an integer"
        )]
        let whole = value as i64;
        #[expect(
            clippy::cast_precision_loss,
            clippy::float_cmp,
            reason = "spec FTEF-19.10: `(double)i != next_f` compares the integer back exactly"
        )]
        let fraction = base.fteqcc_kind() != Kind::Integer && whole as f64 != value;
        let message = if fraction {
            format!("enumflags - {value:.6} not an integer value")
        } else if whole.count_ones() > 1 {
            let bits = u64::from_ne_bytes(whole.to_ne_bytes());
            format!("enumflags - {bits:#x}({whole}) has multiple bits set")
        } else {
            return;
        };
        self.report(Code::W0225, location, message);
    }

    /// The value after an enum name's `=` (FTEF-19.10): converted to the base type by
    /// `QCC_SupplyConversion` (FTEF-22.3), then a number literal's value or a numeric
    /// constant's, and a name that is no constant "is not a compile-time constant". A value
    /// `lax` let through unconverted leaves the name the value it would have had with none,
    /// `next`, as no branch of `QCC_PR_ParseEnum` reads its type.
    pub(in crate::resolve) fn enum_value(
        &mut self,
        file: FileId,
        value: &RawValue,
        number: Option<u32>,
        next: Option<f64>,
        base: &Type,
    ) -> Option<f64> {
        let location = self.at(file, value.span);
        let kind = base.fteqcc_kind();
        let wanted = if kind == Kind::Opaque {
            Kind::Float
        } else {
            kind
        };
        match &value.kind {
            ValueKind::Literal(literal) => {
                match self.supply_value(Source::Literal(*literal), wanted, value, location) {
                    Supply::Converted => number.map(|bits| {
                        let float = f32::from_bits(bits);
                        if literal.ty == ConstType::Float {
                            self.converted_enum_value(float, wanted, location)
                        } else {
                            f64::from(float)
                        }
                    }),
                    Supply::Lax => next,
                    Supply::Explicit | Supply::Mismatch => None,
                }
            }
            ValueKind::Name(name) => {
                let def = self.lookup_global(name)?;
                let ty = self.resolved(&self.index.def(def)?.ty);
                let supply = self.supply_value(Source::Typed(&ty), wanted, value, location);
                if matches!(supply, Supply::Explicit | Supply::Mismatch) {
                    return None;
                }
                let constant = self.defs.facts.get(def.index()).is_some_and(|f| f.constant)
                    && self.index.def(def).is_some_and(|d| d.initialized);
                if !constant {
                    self.report(
                        Code::E0228,
                        location,
                        format!("enum - {name} is not a compile-time constant"),
                    );
                    return None;
                }
                if supply == Supply::Lax {
                    return next;
                }
                match self.defs.literals.get(&def) {
                    Some(LiteralValue::Float(bits)) => Some(f64::from(f32::from_bits(*bits))),
                    Some(_) | None => None,
                }
            }
            // FTEF-19.10: an expression is folded as a global's initialiser is, `(1<<4)` 16.
            ValueKind::Other => self.folded_enum_value(file, value, wanted),
            ValueKind::Translate(_) | ValueKind::Indexed(_) | ValueKind::Cast(_) => None,
        }
    }

    /// FTEF-19.10: the value of an item's expression `value` of the kind `kind`, folded at
    /// global scope as FTEQCC's `QCC_PR_Expression` and `QCC_SRef_EvalConst` read it (FTEF-34.9);
    /// `None` when it does not fold. The fold's own diagnostics are a global's, not an item's,
    /// and are not kept.
    fn folded_enum_value(&mut self, file: FileId, value: &RawValue, kind: Kind) -> Option<f64> {
        let expr = value.syntax.clone()?;
        let ty = match kind {
            Kind::Float => Type::Simple(SimpleType::Float),
            Kind::Integer => Type::Named("__int32".into()),
            _ => return None,
        };
        let reported = self.index.diagnostics.len();
        let folded = self.fold_expression(file, (&expr, value), &ty);
        self.index.diagnostics.truncate(reported);
        let word = *folded?.words().first()?;
        match kind {
            Kind::Float => Some(f64::from(f32::from_bits(word))),
            _ => Some(f64::from(i32::from_le_bytes(word.to_le_bytes()))),
        }
    }

    /// FTEF-19.52: a float literal for an enum of an integer base, as `QCC_SupplyConversion`'s
    /// conversion folds it: its value as that integer, with the fold's warnings.
    fn converted_enum_value(&mut self, value: f32, base: Kind, location: Location) -> f64 {
        let op = match base {
            Kind::Integer => Op::ConvFtoi,
            Kind::Uint => Op::ConvFu,
            Kind::Int64 => Op::ConvFi64,
            Kind::Uint64 => Op::ConvFu64,
            _ => return f64::from(value),
        };
        let mut notices = Vec::new();
        let folded = fold(op, Some(Constant::float(value)), None, &mut notices);
        for notice in notices {
            self.report(notice.code, location, notice.message);
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec FTEF-19.52: `next_f = (longlong)(next_i = eval->i64)`, C's conversion"
        )]
        match folded {
            Some(Folded::Constant(c)) => match base {
                Kind::Integer => f64::from(c.i()),
                Kind::Uint => f64::from(c.u()),
                Kind::Int64 => c.i64() as f64,
                _ => c.u64() as f64,
            },
            Some(Folded::Left | Folded::Right) | None => f64::from(value),
        }
    }
}

/// GMQ-31.1: a GMQCC enum value, a `qcfloat_t`, as the float literal it is.
fn float_literal(value: f64) -> LiteralValue {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec GMQ-31.1: `qcfloat_t` is a float, which the value is stored as"
    )]
    let single = value as f32;
    LiteralValue::Float(single.to_bits())
}

/// FTEF-19.52: an item of an enum of an integer base as the constant it is, its value
/// `next_i` made the base's integer.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "spec FTEF-19.52: `QCC_MakeIntConst(next_i)` and its kin, C's conversions"
)]
fn integer_item(base: Kind, value: f64) -> Option<Constant> {
    Some(match base {
        Kind::Integer => Constant::int(value as i64 as i32),
        Kind::Uint => Constant::uint(value as i64 as u32),
        Kind::Int64 => Constant::int64(value as i64),
        Kind::Uint64 => Constant::uint64(value as u64),
        _ => return None,
    })
}
