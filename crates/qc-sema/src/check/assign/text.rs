// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_LexString

//! The bytes of the string literals an expression writes.

use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxKind, SyntaxNode, ast};

/// The bytes of the string literal `expr` as FTEQCC's lexer reads them with the flags `flags`
/// it was lexed with (FTEF-12.12), `pr_immediate_string`.
pub(in crate::check) fn string_bytes(
    expr: &ast::Expr,
    function: &str,
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let ast::Expr::Literal(literal) = expr else {
        return None;
    };
    if literal.kind() != Some(ast::LiteralKind::String) {
        return None;
    }
    joined_string(literal.syntax(), function, (dialect, flags))
}

/// FTEF-16.8: the bytes of the string literal whose node is `literal`, its adjacent parts
/// joined into the one string `QCC_PR_LexString` reads them as; `None` when a part is no string.
///
/// FTEF-14.81: a part that is `__FUNC__` is `function`, the name of the function it is written
/// in. Each part is read with `flags`, the flags it was lexed with (FTEF-12.12).
pub(crate) fn joined_string(
    literal: &SyntaxNode,
    function: &str,
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for part in literal.child_tokens() {
        if part.kind() == SyntaxKind::Name {
            bytes.extend_from_slice(function.as_bytes());
        } else if !part.kind().is_trivia() {
            bytes.extend(lexed_string(part.text(), (dialect, flags))?);
        }
    }
    Some(bytes)
}

/// The bytes of the one quoted string `text`, with its escapes read as FTEQCC's lexer reads them
/// with the flags `flags` (FTEF-12.12), whose `macroinstrings` the preprocessor has applied, in
/// `dialect`'s extended lexing ([`qc_lexer::Dialect::extended_lexing`]).
pub(in crate::check) fn lexed_string(
    text: &[u8],
    (dialect, flags): (qc_lexer::Dialect, qc_lexer::LexFlags),
) -> Option<Vec<u8>> {
    let flags = flags.with(qc_lexer::LexFlag::MacroInStrings, false);
    let lexed = qc_lexer::lex_flagged(text, dialect.extended_lexing(), flags, &|_| None);
    match lexed.tokens.as_slice() {
        [token] => match &token.kind {
            qc_lexer::TokenKind::String(bytes) => Some(bytes.clone()),
            _ => None,
        },
        _ => None,
    }
}
