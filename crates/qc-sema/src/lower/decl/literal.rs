// SPDX-License-Identifier: GPL-3.0-or-later

//! The value of a literal.

use qc_syntax::ast::AstNode as _;
use qc_syntax::{Dialect, ast};

use super::{Cx, function_name, token_text};
use crate::check::NO_FUNCTION;
use crate::check::constant::unquoted;

/// The value of a literal initialiser (FTE-22.6). A float is kept as its bits, so two
/// initialisers are the same value exactly when FTEQCC's word-by-word comparison finds them
/// equal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiteralValue {
    /// A float literal (QC-4).
    Float(u32),
    /// A vector literal (QC-5).
    Vector([u32; 3]),
    /// A string literal as written, quotes included (QC-6).
    String(String),
    /// Under FTEQCC, a builtin initialiser: the `binum` FTEQCC binds and the engine name it
    /// reads, `None` when it reads none and names the builtin after the definition (FTE-23.17).
    Builtin {
        /// The builtin number (FTE-17.6), 0 for a builtin bound by name alone (FTE-17.5).
        number: Binum,
        /// The engine name (`ast::Builtin::engine_name`).
        name: Option<String>,
    },
    /// Under FTEQCC, any other initialiser, as its tokens' text: two written the same way
    /// have the same value (FTEF-17.10).
    Text(String),
}

/// A builtin initialiser's number, FTEQCC's `binum` (FTE-17.6): from -2^31 to 2^31 - 1, so
/// unlike a progs.dat's builtin number it may be negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binum(i32);

impl Binum {
    /// A builtin bound by name alone, which FTEQCC numbers 0 (FTE-17.5).
    pub(crate) const BY_NAME: Self = Self(0);

    /// The binum `number`.
    #[must_use]
    pub const fn new(number: i32) -> Self {
        Self(number)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0
    }
}

/// The number and engine name of a builtin function FTEQCC makes (FTE-23.17): it reuses a
/// function only for a builtin with both the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BuiltinFunction {
    /// The `binum`.
    pub number: Binum,
    /// The engine name, or the definition's own name when the initialiser gives none.
    pub name: String,
}

impl LiteralValue {
    /// The builtin function FTEQCC makes for this value initialising a definition named
    /// `definition`, if it is a builtin: `QCC_PR_GenerateBuiltinFunction(def.sym, binum,
    /// *fname?fname:def.sym->name)` names it after the definition when it reads no engine name
    /// (FTE-23.17).
    #[must_use]
    pub fn builtin_function(&self, definition: &str) -> Option<BuiltinFunction> {
        let Self::Builtin { number, name } = self else {
            return None;
        };
        Some(BuiltinFunction {
            number: *number,
            name: name.clone().unwrap_or_else(|| definition.to_owned()),
        })
    }

    /// The value of an initialiser under FTEQCC: a literal's, or else its text (FTEF-17.10).
    pub(in crate::lower) fn of_fteqcc(init: Option<&ast::Initializer>, cx: Cx<'_>) -> Option<Self> {
        let init = init?;
        match init {
            // A body is a definition, never a value two may share.
            ast::Initializer::Body(_) => None,
            ast::Initializer::Builtin(builtin) => {
                // FTE-23.17: a builtin is the `binum` FTEQCC binds (FTE-17.6), 0 when it reads
                // a string or name in place of the number (FTE-17.5), and its engine name. One
                // FTEQCC binds no number for, or reads neither for, is an error, compared by
                // its text.
                let number =
                    builtin
                        .binding(qc_syntax::Dialect::Fteqcc)
                        .map(|binding| match binding {
                            ast::Binding::Number(number) => Binum::new(number),
                            ast::Binding::Name => Binum::BY_NAME,
                        });
                Some(number.map_or_else(
                    || Self::Text(token_text(init.syntax())),
                    |number| Self::Builtin {
                        number,
                        // FTEF-12.12: its strings are read with the flags they were lexed with.
                        name: builtin.engine_name(cx.lex_flags_at(builtin.syntax().span().start)),
                    },
                ))
            }
            ast::Initializer::Aggregate(_) | ast::Initializer::Value(_) => {
                let literal = match init {
                    ast::Initializer::Value(expr) => Self::of_literal(
                        expr,
                        Dialect::Fteqcc,
                        cx.lex_flags_at(expr.syntax().span().start),
                    ),
                    ast::Initializer::Aggregate(_)
                    | ast::Initializer::Body(_)
                    | ast::Initializer::Builtin(_) => None,
                };
                literal.or_else(|| Some(Self::Text(token_text(init.syntax()))))
            }
        }
    }

    /// The value of the expression `expr` under FTEQCC's comparison, or the vanilla one: a
    /// literal's, or under FTEQCC its text (FTEF-17.10).
    pub(super) fn of_expr(expr: &ast::Expr, cx: Cx<'_>) -> Option<Self> {
        let flags = cx.lex_flags_at(expr.syntax().span().start);
        if cx.dialect.has_fteqcc_extensions() {
            if function_name(expr) {
                return Some(Self::String(format!("\"{NO_FUNCTION}\"")));
            }
            Self::of_literal(expr, Dialect::Fteqcc, flags)
                .or_else(|| Some(Self::Text(token_text(expr.syntax()))))
        } else {
            Self::of_literal(expr, Dialect::Vanilla, flags)
        }
    }

    /// The value of `expr` when it is a literal, read as the dialect's lexer reads it: a
    /// number's or a vector's words (QC-4, QC-5; FTEF-3, FTEF-13.3), with the compiler flags
    /// `flags` it was lexed with (FTEF-12.12), a string as written.
    pub(in crate::lower) fn of_literal(
        expr: &ast::Expr,
        dialect: Dialect,
        flags: qc_lexer::LexFlags,
    ) -> Option<Self> {
        let ast::Expr::Literal(literal) = expr else {
            return None;
        };
        let token = literal.token()?;
        match literal.kind()? {
            ast::LiteralKind::Float | ast::LiteralKind::Vector => {
                // The lexer reads the token's bytes, not their Latin-1 text (QC-1.1).
                let lexed = qc_lexer::lex_flagged(token.text(), dialect, flags, &|_| None);
                match lexed.tokens.as_slice() {
                    [token] => match token.kind {
                        qc_lexer::TokenKind::Float(value) => Some(Self::Float(value.to_bits())),
                        qc_lexer::TokenKind::Vector(value) => {
                            Some(Self::Vector(value.map(f32::to_bits)))
                        }
                        _ => None,
                    },
                    _ => None,
                }
            }
            // Adjacent string literals are one string (QC-6), kept as one quoted text so that
            // two spellings of one value are the same constant.
            ast::LiteralKind::String => {
                let parts: String = literal
                    .syntax()
                    .child_tokens()
                    .filter(|t| !t.kind().is_trivia())
                    .map(|t| t.text_lossless())
                    .collect();
                Some(Self::String(format!("\"{}\"", unquoted(&parts))))
            }
            ast::LiteralKind::FrameRef => None,
        }
    }
}
