// SPDX-License-Identifier: GPL-3.0-or-later

//! Enumerations: their items and the constants that number them.

use qc_diag::Span;
use qc_preproc::FteFlag;
use qc_syntax::ast::AstNode as _;
use qc_syntax::c_scalar::{CScalar, CWords};
use qc_syntax::{Dialect, Keyword, SyntaxKind, ast};

use super::{Cx, TypeKind};
use crate::lower::decl::RawDecl;
use crate::lower::decl::initialiser::{RawValue, raw_value};
use crate::lower::decl::literal::LiteralValue;
use crate::lower::expr::lower_expr;
use crate::ty::{SimpleType, Type};

/// How an enum's name gets its value (FTEF-19.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EnumItem {
    /// Whether the enum is `enumflags`, whose values double.
    pub flags: bool,
    /// The enum's base type: `float` unless `: type` gives another (FTEF-8).
    pub base: Type,
    /// The value given after `=`, if any.
    pub value: Option<RawValue>,
    /// That value's number, as the bits of a `float`, when it is a number literal.
    pub number: Option<u32>,
    /// Whether this is the first name of an enum whose base type is written in FTEQCC's
    /// legacy form, before the `{` with no `:` (FTEF-19.10).
    pub legacy: bool,
    /// Whether this is the enum's first name, where its count starts (FTEF-19.10).
    pub first: bool,
    /// The enum's own type name, which `QCC_PR_ParseEnum` keeps its names under; `None` for an
    /// enum with no name or a legacy base type (FTEF-19.36).
    pub enum_name: Option<String>,
    /// Where the `:` before its base is written, when it is (FTEF-19.85).
    pub colon: Option<Span>,
    /// Under GMQCC, how `parse_enum` counts the enum's values (GMQ-31); `None` under FTEQCC.
    pub gmqcc: Option<GmqccEnum>,
}

/// The attribute after a GMQCC enum's `:`, which `parse_enum` reads in place of a base type
/// (GMQ-31.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GmqccAttribute {
    /// No `:`: the values count up from 0.
    Counted,
    /// `: flag`: each value is the one before it doubled, from 2.
    Flag,
    /// `: reverse`: the values count down to 0.
    Reverse,
    /// Any other word, "invalid attribute `%s` for enumeration".
    Invalid(String),
}

impl GmqccAttribute {
    /// The attribute the word `word` after the `:` names.
    fn named(word: &str) -> Self {
        match word {
            "flag" => Self::Flag,
            "reverse" => Self::Reverse,
            word => Self::Invalid(word.to_owned()),
        }
    }
}

/// A name of a GMQCC enum: the enum's attribute, the name's place in it and how many names it
/// has, which `: reverse` counts from (GMQ-31).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GmqccEnum {
    /// The enum's attribute.
    pub attribute: GmqccAttribute,
    /// The name's place, from 0.
    pub position: usize,
    /// The number of names.
    pub count: usize,
}

/// What `QCC_PR_IntConstExpr` reads of an expression, as far as the model follows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IntConst {
    /// A literal number with no fraction.
    Integer(i64),
    /// A literal that is no integer: a fraction, a vector or a string.
    NotInteger,
    /// A name, a constant if the module defines it.
    Name(String),
    /// Another expression, which the model does not fold.
    Unfolded,
}

impl IntConst {
    /// The size it gives an array: an integer that fits, else none the model reads.
    pub(crate) fn size(&self) -> Option<u32> {
        match self {
            Self::Integer(n) => u32::try_from(*n).ok(),
            Self::NotInteger | Self::Name(_) | Self::Unfolded => None,
        }
    }

    /// The first array suffix of `declarator`, `[N]`, as it is written, and the size it
    /// gives, unfolded for one with none; neither for a declarator with no suffix.
    pub(super) fn of_suffix(
        declarator: &ast::Declarator,
        cx: Cx<'_>,
    ) -> (Option<String>, Option<Self>) {
        let Some(suffix) = declarator.array_suffixes().next() else {
            return (None, None);
        };
        let size = suffix
            .children()
            .find_map(ast::Expr::cast)
            .map_or(Self::Unfolded, |size| Self::of(&size, cx));
        let text = String::from_utf8_lossy(&suffix.text()).into_owned();
        (Some(text), Some(size))
    }

    /// The constant `expr` is.
    pub(in crate::lower) fn of(expr: &ast::Expr, cx: Cx<'_>) -> Self {
        match expr {
            ast::Expr::Literal(_) => {
                let flags = cx.lex_flags_at(expr.syntax().span().start);
                match LiteralValue::of_literal(expr, Dialect::Fteqcc, flags) {
                    Some(LiteralValue::Float(bits)) => {
                        let number = f64::from(f32::from_bits(bits));
                        if number.fract() == 0.0 && number.abs() < 9.0e15 {
                            #[expect(
                                clippy::cast_possible_truncation,
                                reason = "spec FTEF-6.36: an integral float below 2^53 is exact"
                            )]
                            let integer = number as i64;
                            Self::Integer(integer)
                        } else {
                            Self::NotInteger
                        }
                    }
                    Some(
                        LiteralValue::Vector(_)
                        | LiteralValue::String(_)
                        | LiteralValue::Builtin { .. }
                        | LiteralValue::Text(_),
                    ) => Self::NotInteger,
                    None => Self::Unfolded,
                }
            }
            ast::Expr::Name(name) if name.scope().is_none() => name
                .name()
                .map_or(Self::Unfolded, |t| Self::Name(t.text_lossless())),
            _ => Self::Unfolded,
        }
    }
}

/// Whether the bitfield width `e` is an integer constant: a literal with no fraction, or an
/// expression (FTEF-6.9).
pub(super) fn integer_width(e: &ast::Expr, cx: Cx<'_>) -> bool {
    match e {
        ast::Expr::Literal(literal) => match literal.kind() {
            Some(ast::LiteralKind::Float) => LiteralValue::of_literal(
                e,
                Dialect::Fteqcc,
                cx.lex_flags_at(e.syntax().span().start),
            )
            .is_some_and(
                |v| matches!(v, LiteralValue::Float(bits) if f32::from_bits(bits).fract() == 0.0),
            ),
            Some(ast::LiteralKind::FrameRef) | None => true,
            Some(ast::LiteralKind::Vector | ast::LiteralKind::String) => false,
        },
        _ => true,
    }
}

/// An `enum`'s names become global float constants (FTE-15.1, FTE-15.3), and a named enum's
/// type name is recorded as a typedef's is (FTE-15.4).
/// Returns the type of a declarator after the body (FTEF-8.5).
pub(in crate::lower) fn lower_enum(en: &ast::EnumDecl, cx: Cx<'_>, out: &mut Vec<RawDecl>) -> Type {
    // FTEF-19.10: in the legacy form `enum float { ... }` the word before the `{` is the base
    // type, which `QCC_PR_ParseEnum` tries first (`QCC_PR_ParseType(false, true, false)`).
    let legacy_word = en.name().filter(|t| legacy_base(t, cx).is_some());
    // FTEF-19.10: `enumflags` doubles its values, and a base type given after `:`, or before
    // the `{` in the legacy form, types them.
    let flags = en
        .syntax()
        .child_tokens()
        .any(|t| t.kind() == SyntaxKind::EnumKw && cx.spells(&t, Keyword::Enumflags));
    // The base is the type after `:`, or a keyword type before the `{` with no `:`, the legacy
    // form (FTEF-8.7); a parameter list after the body is the declaration's.
    let colon_at = en
        .syntax()
        .child_tokens()
        .find(|t| t.kind() == SyntaxKind::Colon)
        .map(|t| t.span());
    let colon = colon_at.is_some();
    let brace = en
        .syntax()
        .child_tokens()
        .find(|t| t.kind() == SyntaxKind::LBrace)
        .map_or(usize::MAX, |t| t.span().start);
    let base_node = en
        .syntax()
        .children()
        .find_map(ast::Type::cast)
        .filter(|ty| ty.syntax().span().start < brace);
    let legacy_node = !colon && base_node.is_some();
    let base = match (&base_node, &legacy_word) {
        (Some(node), _) => cx.ty(node),
        (None, Some(word)) => legacy_base(word, cx).unwrap_or(Type::Unknown),
        // FTEF-21.13: `basetype = (flag_assume_integer?type_integer:type_float);`, as
        // `QCC_PR_ParseEnum` starts.
        (None, None)
            if cx
                .flags_at(en.syntax().span().start)
                .has(FteFlag::AssumeInteger) =>
        {
            Type::Named(std::rc::Rc::from(CScalar::Integer.name()))
        }
        (None, None) => Type::Simple(SimpleType::Float),
    };
    // FTEF-8.6: `enumtype = QCC_PR_NewType(name, basetype->type, true);`, of the base's kind.
    if legacy_word.is_none()
        && let Some(token) = en.name()
    {
        let mut decl = RawDecl::type_name(&token, TypeKind::Enum);
        decl.ty = base.clone();
        out.push(decl);
    }
    // FTEF-19.10: a base type with no `:` before it is FTEQCC's legacy form, and `enum class`
    // names its values only as `Name::value`.
    let legacy = legacy_word.is_some() || legacy_node;
    // `strictenum = QCC_PR_CheckName("class");`
    let strict = en
        .syntax()
        .child_tokens()
        .any(|t| {
            t.kind() == SyntaxKind::Name
                && cx
                    .keywords_at(t.span().start)
                    .names("class", &t.text_lossless())
        })
        .then(|| en.name().map(|t| t.text_lossless()))
        .flatten();
    let enum_name = en
        .name()
        .map(|t| t.text_lossless())
        .filter(|_| legacy_word.is_none());
    // GMQ-31.2: under GMQCC the word after `:` is the enum's attribute, and its values are
    // floats.
    let gmqcc = (cx.dialect == Dialect::Gmqcc).then(|| match &base_node {
        Some(node) if colon => {
            GmqccAttribute::named(String::from_utf8_lossy(&node.syntax().text()).trim())
        }
        _ => GmqccAttribute::Counted,
    });
    let base = if gmqcc.is_some() {
        Type::Simple(SimpleType::Float)
    } else {
        base
    };
    let count = en.enumerators().count();
    for (index, node) in en.enumerators().enumerate() {
        let Some(token) = node.child_tokens().find(|t| t.kind() == SyntaxKind::Name) else {
            continue;
        };
        // FTEF-17.10: FTEQCC makes each enum name a new constant with `QCC_PR_DummyDef`, which
        // looks for no earlier definition, so an enum declared again is no redeclaration.
        let name = match &strict {
            Some(scope) => format!("{scope}::{}", token.text_lossless()),
            None => token.text_lossless(),
        };
        // FTEF-19.10: a strict enum's values are of the enum's own type.
        let ty = strict.as_ref().map_or_else(
            || base.clone(),
            |scope| Type::Named(std::rc::Rc::from(scope.as_str())),
        );
        let mut decl = RawDecl::new(name, token.span(), ty);
        let value = node.children().find_map(ast::Expr::cast);
        if let Some(expr) = &value {
            lower_expr(expr, cx, &mut decl.uses);
        }
        let number = match value.as_ref().and_then(|e| {
            LiteralValue::of_literal(e, Dialect::Fteqcc, cx.lex_flags_at(e.syntax().span().start))
        }) {
            Some(LiteralValue::Float(bits)) => Some(bits),
            _ => None,
        };
        decl.enum_item = Some(EnumItem {
            flags,
            base: base.clone(),
            value: value.as_ref().map(|e| raw_value(e, cx)),
            number,
            legacy: legacy && index == 0,
            first: index == 0,
            enum_name: enum_name.clone(),
            colon: colon_at,
            gmqcc: gmqcc.clone().map(|attribute| GmqccEnum {
                attribute,
                position: index,
                count,
            }),
        });
        out.push(decl);
    }
    // The type a declarator after the body is of (FTEF-8.5): the enum's own when it has a name,
    // else its base.
    enum_name.map_or(base, |name| Type::Named(std::rc::Rc::from(name.as_str())))
}

/// The base type the word `token` before an enum's `{` names in FTEQCC's legacy form
/// (FTEF-19.10): a simple type, or a C type word or registered type name read with the keywords
/// in force (FTEF-2.8, FTEF-20.9); `None` for a name, the enum's own.
fn legacy_base(token: &qc_syntax::SyntaxToken, cx: Cx<'_>) -> Option<Type> {
    let word = token.text_lossless();
    let simple = match word.as_str() {
        "float" => SimpleType::Float,
        "vector" => SimpleType::Vector,
        "string" => SimpleType::String,
        "entity" => SimpleType::Entity,
        "void" => SimpleType::Void,
        word => {
            let context = cx.c_context(token.span().start);
            let (_, c_type) = CWords::read([word], context);
            return c_type.map(|_| Type::named(word, context));
        }
    };
    Some(Type::Simple(simple))
}

/// The type an enum names (FTEF-8.5, FTEF-19.10): its legacy base when the word before the `{`
/// is one, else its own name when it has one, else its base after `:`, else `float` (an `int`
/// under `assumeint`, FTEF-21.13).
pub(super) fn enum_type(en: &ast::EnumDecl, cx: Cx<'_>) -> Type {
    if let Some(base) = en.name().and_then(|t| legacy_base(&t, cx)) {
        return base;
    }
    if let Some(token) = en.name() {
        return Type::Named(std::rc::Rc::from(token.text_lossless().as_str()));
    }
    if en
        .syntax()
        .child_tokens()
        .any(|t| t.kind() == SyntaxKind::Colon)
        && let Some(node) = en.syntax().children().find_map(ast::Type::cast)
    {
        return cx.ty(&node);
    }
    if cx
        .flags_at(en.syntax().span().start)
        .has(FteFlag::AssumeInteger)
    {
        return Type::Named(std::rc::Rc::from(CScalar::Integer.name()));
    }
    Type::Simple(SimpleType::Float)
}
