// SPDX-License-Identifier: GPL-3.0-or-later

//! What follows a declaration's `=`: a value, an aggregate or a body, as it is written.

use qc_diag::Span;
use qc_syntax::ast::AstNode as _;
use qc_syntax::{CompilerFlags, SyntaxKind, ast};

use super::Cx;
use super::literal::LiteralValue;
use crate::cast::{ConstType, Literal};
use crate::check::{NO_FUNCTION, is_function_name, joined_string};
use crate::lower::body::{RawBody, written_types};
use crate::lower::expr::{RawUse, lower_expr};
use crate::ty::Type;

/// A value initialiser, as the semantic model reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawValue {
    /// The initialiser's span.
    pub span: Span,
    /// What it is.
    pub kind: ValueKind,
    /// The text of its first token, which FTEQCC's "expected {, found X" names (FTEF-19.8).
    pub first: String,
    /// For a string literal, its bytes as FTEQCC reads them, `pr_immediate_strlen`
    /// (FTEF-19.8); `None` for any other value.
    pub string_len: Option<u32>,
    /// The compiler flags at the token after it, where FTEQCC casts or converts it once it has
    /// read it (FTEF-22.1).
    pub cast_flags: CompilerFlags,
    /// The expression as written, when it is [`ValueKind::Other`], which the check stage reads
    /// at global scope (FTEF-34.9).
    pub syntax: Option<ast::Expr>,
    /// The types written in its casts and `sizeof`, by where each starts (FTEF-34.9).
    pub written_types: Vec<(usize, Type)>,
}

/// The shape of a value initialiser (QC-11.3, FTEF-19.31).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// A literal, with the type the dialect gives it.
    Literal(Literal),
    /// A name by itself.
    Name(String),
    /// FTEQCC's `_(...)` translation intrinsic, and whether its argument is one string
    /// literal (FTEF-19.31).
    Translate(bool),
    /// An element of a named array, `name[index]` (FTEF-19.39).
    Indexed(String),
    /// A literal cast to a type, `(T)0`, a value of that type (FTEF-19.43).
    Cast(Type),
    /// Any other expression, whose type the model does not compute (FTEF-19.63).
    Other,
}

/// A declaration's initialiser, as resolution reads it (QC-11.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RawInit {
    /// A value or an aggregate; under FTEQCC its value when it is a literal, which FTEQCC
    /// compares when a name is initialised twice (FTE-22.6, FTEF-17.10), and `None` under the
    /// vanilla profile, which compares no two values (QCD-3.6).
    Value(Option<LiteralValue>),
    /// A builtin number, `= #n` (QC-13.3), which FTEQCC does not let replace a function with a
    /// body (FTEF-17.9); under FTEQCC its binding as a value (FTE-23.17).
    Builtin(Option<LiteralValue>),
    /// A function's lowered body.
    Body(Box<RawBody>),
}

/// The value initialiser `expr` is, in `cx`'s dialect (QC-11.3, FTEF-19.31): a literal
/// with its type, which FTEQCC gives a number by its digits and suffix (FTEF-3.1) and vanilla
/// always `float` (QC-4); a plain name; or another expression.
pub(in crate::lower) fn raw_value(expr: &ast::Expr, cx: Cx<'_>) -> RawValue {
    let fte = cx.dialect.has_fteqcc_extensions();
    let span = expr.syntax().span();
    let flags = cx.lex_flags_at(span.start);
    let kind = match expr {
        ast::Expr::Literal(literal) => match (literal.kind(), literal.token()) {
            (Some(ast::LiteralKind::Float), Some(token)) => {
                let text = token.text_lossless();
                // FTEF-13.3: a character constant is a float, its code, and FTEF-19.24: an
                // `__int32` under `assumeint`.
                if fte && !text.starts_with('\'') {
                    ValueKind::Literal(Literal::of_fteqcc_number(&text, flags))
                } else if fte && flags.has(qc_lexer::LexFlag::AssumeInt) {
                    ValueKind::Literal(Literal::of(ConstType::Integer))
                } else {
                    ValueKind::Literal(Literal::of(ConstType::Float))
                }
            }
            (Some(ast::LiteralKind::FrameRef), _) => {
                ValueKind::Literal(Literal::of(ConstType::Float))
            }
            (Some(ast::LiteralKind::Vector), _) => {
                ValueKind::Literal(Literal::of(ConstType::Vector))
            }
            (Some(ast::LiteralKind::String), _) => {
                ValueKind::Literal(Literal::of(ConstType::String))
            }
            (None, _) | (Some(ast::LiteralKind::Float), None) => ValueKind::Other,
        },
        ast::Expr::Name(name) => match (name.scope(), name.name()) {
            // FTEF-14.82: outside every function `__FUNC__` is the string "<NO FUNCTION>".
            (None, Some(t)) if fte && is_function_name(&t.text_lossless()) => {
                ValueKind::Literal(Literal::of(ConstType::String))
            }
            (None, Some(t)) => ValueKind::Name(t.text_lossless()),
            // FTEF-19.10: `Enum::value` names the enum's value.
            (Some(scope), Some(t)) => {
                ValueKind::Name(format!("{}::{}", scope.text_lossless(), t.text_lossless()))
            }
            (_, None) => ValueKind::Other,
        },
        ast::Expr::Call(call) if fte && is_translate(call) => {
            let args: Vec<ast::Expr> = call.args().map_or_default(|a| a.args().collect());
            let string = matches!(
                args.as_slice(),
                [ast::Expr::Literal(l)] if l.kind() == Some(ast::LiteralKind::String)
            );
            ValueKind::Translate(string)
        }
        ast::Expr::Index(index) if fte => match index.base() {
            Some(ast::Expr::Name(base)) if base.scope().is_none() => base
                .name()
                .map_or(ValueKind::Other, |t| ValueKind::Indexed(t.text_lossless())),
            _ => ValueKind::Other,
        },
        // FTEF-19.43: `(T)0` is a value of `T`, which the definition's type must take.
        ast::Expr::Cast(cast) if fte && matches!(cast.operand(), Some(ast::Expr::Literal(_))) => {
            cast.ty()
                .map_or(ValueKind::Other, |t| ValueKind::Cast(cx.ty(&t)))
        }
        _ => ValueKind::Other,
    };
    let first = expr
        .syntax()
        .descendants_with_tokens()
        .find_map(|e| match e {
            qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t.text_lossless()),
            qc_syntax::SyntaxElement::Token(_) | qc_syntax::SyntaxElement::Node(_) => None,
        })
        .unwrap_or_default();
    let string_len = match expr {
        ast::Expr::Literal(literal) => string_len(literal, cx),
        _ => None,
    };
    let syntax = matches!(
        kind,
        ValueKind::Other | ValueKind::Indexed(_) | ValueKind::Name(_) | ValueKind::Cast(_)
    )
    .then(|| expr.clone());
    let written_types = match &syntax {
        Some(expr) => written_types(expr.syntax(), cx),
        None => Vec::new(),
    };
    RawValue {
        span,
        kind,
        first,
        string_len,
        cast_flags: cx.next_flags(span.end),
        syntax,
        written_types,
    }
}

/// FTEF-21.41: the token `QCC_PR_ParseDefs` has read when it calls `QCC_PR_GetDef` for the
/// name `declarator` declares, whose line `def->s_line` takes: the token after the name and the
/// brackets and parameters read with it, or after the `=` `QCC_PR_CheckToken ("=")` takes.
/// `None` when the declaration ends first.
pub(super) fn made_at(decl: &ast::Declaration, declarator: &ast::Declarator) -> Option<Span> {
    let name = declarator.name()?.span();
    let mut tokens = decl
        .syntax()
        .tokens()
        .filter(|t| !t.kind().is_trivia())
        .skip_while(|t| t.span().start < name.end);
    let mut depth: u32 = 0;
    loop {
        let token = tokens.next()?;
        match token.kind() {
            SyntaxKind::LBracket | SyntaxKind::LParen => depth = depth.saturating_add(1),
            SyntaxKind::RBracket | SyntaxKind::RParen if depth > 0 => {
                depth = depth.saturating_sub(1);
            }
            SyntaxKind::Eq if depth == 0 => return tokens.next().map(|t| t.span()),
            _ if depth == 0 => return Some(token.span()),
            _ => {}
        }
    }
}

/// Whether `call` calls FTEQCC's `_` translation intrinsic (FTEF-19.31).
fn is_translate(call: &ast::CallExpr) -> bool {
    matches!(
        call.callee(),
        Some(ast::Expr::Name(name)) if name.scope().is_none()
            && name.name().is_some_and(|t| t.text_lossless() == "_")
    )
}

/// The first dimension of a declarator's array suffixes, sized by `init` when it is `[]`
/// (FTEF-5.1): `QCC_PR_ParseDefArray` counts an aggregate's elements, or a string's bytes and its
/// terminator.
/// The bytes of the string literal `literal` as FTEQCC's lexer reads them,
/// `pr_immediate_strlen` (FTEF-19.8); `None` when it is no string.
pub(super) fn string_len(literal: &ast::Literal, cx: Cx<'_>) -> Option<u32> {
    if literal.kind() != Some(ast::LiteralKind::String) {
        return None;
    }
    // FTEF-16.8: adjacent parts are one string.
    let flags = cx.lex_flags_at(literal.syntax().span().start);
    let bytes = joined_string(literal.syntax(), NO_FUNCTION, (cx.dialect, flags))?;
    u32::try_from(bytes.len()).ok()
}

/// A braced initialiser and the sizes of its declarator's array dimensions, each a number or
/// `None`, which `QCC_PR_ParseInitializerType_Internal` reads against the type (FTEF-19.47).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawAggregate {
    /// The initialiser.
    pub init: RawBraces,
    /// Each dimension's size when it is a number; `None` for `[]` or another expression.
    pub sizes: Vec<Option<u32>>,
}

/// `{ ... }` in an initialiser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawBraces {
    /// Whether it names its members, `{ .a = 1 }`.
    pub designated: bool,
    /// In designated braces, the first element that names no member, which FTEQCC refuses
    /// (FTEF-19.64).
    pub plain: Option<Span>,
    /// The span of its `{`, where an error about it as an element stands.
    pub open: Span,
    /// The span of its `}` when a `,` comes before it, which a struct whose members all have
    /// values leaves to what reads on (FTEF-19.65).
    pub trailing: Option<Span>,
    /// Its elements, in order.
    pub elements: Vec<RawElement>,
    /// In designated braces, the member each element names, in the elements' order.
    pub names: Vec<String>,
}

/// One element of a braced initialiser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RawElement {
    /// A braced one.
    Braces(RawBraces),
    /// A value, read as a definition's value is.
    Value(RawValue),
}

impl RawElement {
    /// The text and span of its first token.
    #[must_use]
    pub(crate) fn first(&self) -> (String, Span) {
        match self {
            Self::Braces(braces) => ("{".to_owned(), braces.open),
            Self::Value(value) => (value.first.clone(), value.span),
        }
    }
}

/// The braces `agg`, each element lowered.
fn raw_braces(agg: &ast::AggregateInit, cx: Cx<'_>) -> RawBraces {
    let mut tokens = agg
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| match e {
            qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t),
            qc_syntax::SyntaxElement::Token(_) | qc_syntax::SyntaxElement::Node(_) => None,
        });
    let open = tokens
        .next()
        .map_or_else(|| agg.syntax().span(), |t| t.span());
    let designated = tokens.next().is_some_and(|t| t.text_lossless() == ".");
    let elements = agg
        .syntax()
        .children()
        .filter_map(|node| match ast::AggregateInit::cast(node.clone()) {
            Some(inner) => Some(RawElement::Braces(raw_braces(&inner, cx))),
            None => ast::Expr::cast(node).map(|expr| RawElement::Value(raw_value(&expr, cx))),
        })
        .collect();
    // The first significant element after `{` and after each `,`, the braces' own children:
    // a designated one starts with its `.`.
    // `}` straight after `{` is empty braces; after a `,` it stands where a `.` is expected.
    let mut starts = Vec::new();
    let mut after = None;
    let mut trailing = None;
    for element in agg.syntax().children_with_tokens() {
        let (text, span) = match &element {
            qc_syntax::SyntaxElement::Token(t) if t.kind().is_trivia() => continue,
            qc_syntax::SyntaxElement::Token(t) => (t.text_lossless(), t.span()),
            qc_syntax::SyntaxElement::Node(n) => (String::new(), n.span()),
        };
        if matches!(text.as_str(), "{" | ",") {
            after = Some(text);
            continue;
        }
        if after.as_deref() == Some(",") && text == "}" {
            trailing = Some(span);
        }
        if after.as_deref() == Some(",") || (after.is_some() && text != "}") {
            starts.push((text, span));
        }
        after = None;
    }
    let plain = designated
        .then(|| {
            starts
                .iter()
                .find(|(text, _)| text != ".")
                .map(|(_, span)| *span)
        })
        .flatten();
    RawBraces {
        designated,
        plain,
        open,
        trailing,
        elements,
        names: agg.designated_names(),
    }
}

/// The braced initialiser of `declarator`, if it has one.
pub(in crate::lower) fn raw_aggregate(
    declarator: &ast::Declarator,
    init: Option<&ast::Initializer>,
    cx: Cx<'_>,
) -> Option<RawAggregate> {
    let Some(ast::Initializer::Aggregate(syntax)) = init else {
        return None;
    };
    let sizes = declarator
        .array_suffixes()
        .map(|suffix| match suffix.children().find_map(ast::Expr::cast) {
            Some(ast::Expr::Literal(literal)) => literal
                .token()
                .and_then(|t| t.text_lossless().parse::<u32>().ok()),
            _ => None,
        })
        .collect();
    Some(RawAggregate {
        init: raw_braces(syntax, cx),
        sizes,
    })
}

/// The names a value or aggregate initialiser uses, in source order (FTE-10.2, QC-12.5), and
/// those of GMQCC's builtin number written as an expression (GMQ-15.1); a body's are none.
pub(in crate::lower) fn lower_initializer_uses(
    init: Option<&ast::Initializer>,
    cx: Cx<'_>,
    uses: &mut Vec<RawUse>,
) {
    match init {
        Some(ast::Initializer::Value(expr)) => lower_expr(expr, cx, uses),
        Some(ast::Initializer::Aggregate(agg)) => lower_aggregate(agg, cx, uses),
        Some(ast::Initializer::Builtin(builtin)) => {
            if let Some(expr) = builtin.expression() {
                lower_expr(&expr, cx, uses);
            }
        }
        Some(ast::Initializer::Body(_)) | None => {}
    }
}

/// The names the items of an aggregate use, those of the aggregates inside it too: a
/// struct's members in an array's element, `{ { a, b }, { c, d } }`.
fn lower_aggregate(aggregate: &ast::AggregateInit, cx: Cx<'_>, uses: &mut Vec<RawUse>) {
    for item in aggregate.syntax().children() {
        if let Some(inner) = ast::AggregateInit::cast(item.clone()) {
            lower_aggregate(&inner, cx, uses);
        } else if let Some(element) = ast::Expr::cast(item) {
            lower_expr(&element, cx, uses);
        }
    }
}
