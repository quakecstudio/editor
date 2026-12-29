// SPDX-License-Identifier: GPL-3.0-or-later

//! An array's sizes.

use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxKind, ast};

use super::Cx;
use super::initialiser::string_len;
use crate::check::SizeReader;
use crate::lower::expr::{RawUse, lower_expr};
use crate::lower::types::structs::InnerDim;

/// The first dimension of an array declarator (FTEF-5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArrayDim {
    /// A size the model reads: a number literal, or the count of an unsized array's
    /// initialiser.
    Sized(u32),
    /// `[]` with nothing to size it, which FTEQCC's `QCC_PR_GetDef` compares with no other
    /// size.
    Unsized,
    /// A size given by an expression, which the check stage folds (FTEF-19.62).
    Unknown,
}

/// FTEF-19.62: the first dimension's size, when it is an expression other than a number
/// literal.
pub(in crate::lower) fn size_expr(declarator: &ast::Declarator) -> Option<ast::Expr> {
    let suffix = declarator.array_suffixes().next()?;
    match suffix.children().find_map(ast::Expr::cast)? {
        // FTEF-19.62: a number the lowering reads is the size; any other, such as `3i` or
        // `0x10`, `QCC_PR_IntConstExpr` folds as an expression.
        ast::Expr::Literal(literal)
            if literal
                .token()
                .is_some_and(|t| t.text_lossless().parse::<u32>().is_ok()) =>
        {
            None
        }
        expr => Some(expr),
    }
}

pub(in crate::lower) fn array_dim(
    declarator: &ast::Declarator,
    init: Option<&ast::Initializer>,
    cx: Cx<'_>,
) -> Option<ArrayDim> {
    let suffix = declarator.array_suffixes().next()?;
    let mut exprs = suffix.children().filter_map(ast::Expr::cast);
    let Some(size) = exprs.next() else {
        return Some(match init {
            Some(ast::Initializer::Aggregate(agg)) => {
                let count = agg
                    .syntax()
                    .children()
                    .filter(|n| {
                        ast::Expr::can_cast(n.kind()) || n.kind() == SyntaxKind::AggregateInit
                    })
                    .count();
                u32::try_from(count).map_or(ArrayDim::Unknown, ArrayDim::Sized)
            }
            // `dim[0] = pr_immediate_strlen+1;`: the string's bytes and its terminator.
            Some(ast::Initializer::Value(ast::Expr::Literal(literal)))
                if literal.kind() == Some(ast::LiteralKind::String) =>
            {
                string_len(literal, cx)
                    .and_then(|n| n.checked_add(1))
                    .map_or(ArrayDim::Unknown, ArrayDim::Sized)
            }
            Some(_) => ArrayDim::Unknown,
            None => ArrayDim::Unsized,
        });
    };
    let ast::Expr::Literal(literal) = size else {
        return Some(ArrayDim::Unknown);
    };
    let text = literal.token().map_or_default(|t| t.text_lossless());
    Some(
        text.parse::<u32>()
            .map_or(ArrayDim::Unknown, ArrayDim::Sized),
    )
}

/// The sizes of a declarator's array dimensions after its first, when it has two or more and
/// each is an integer `QCC_PR_IntConstExpr` reads, as a struct member's are (FTEF-6.36):
/// `QCC_PR_ParseArrayType` makes the element type an array type of each, the last innermost
/// (`QCC_GenArrayType`, FTEF-5.2). Empty otherwise.
pub(in crate::lower) fn inner_dims(declarator: &ast::Declarator, cx: Cx<'_>) -> Vec<InnerDim> {
    declarator
        .array_suffixes()
        .skip(1)
        .map(|suffix| InnerDim::of(&suffix, SizeReader::DefArray, cx))
        .collect()
}

/// The names an array declarator's size expressions use (FTEF-5.1).
pub(in crate::lower) fn lower_array_sizes(
    declarator: &ast::Declarator,
    cx: Cx<'_>,
    uses: &mut Vec<RawUse>,
) {
    for suffix in declarator.array_suffixes() {
        for expr in suffix.children().filter_map(ast::Expr::cast) {
            lower_expr(&expr, cx, uses);
        }
    }
}
