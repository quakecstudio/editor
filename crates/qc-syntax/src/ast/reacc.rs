// SPDX-License-Identifier: GPL-3.0-or-later

//! What reacc adds: `CodeSys`, and its `var`, `objdata` and `function` blocks.

use super::AstNode;
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxNode, SyntaxToken};

ast_node!(
    /// Reacc's `CodeSys N;` (FTEF-35.3).
    ReaccCodeSys
);

impl ReaccCodeSys {
    /// The token after `CodeSys`, the CRC it gives.
    #[must_use]
    pub fn value(&self) -> Option<SyntaxToken> {
        self.0
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .nth(1)
    }
}

ast_node!(
    /// `name : type [= value];` in reacc's `var` block (FTEF-35.4).
    ReaccVar
);

impl ReaccLine for ReaccVar {}

ast_node!(
    /// `name : type;` in reacc's `objdata` block (FTEF-35.5).
    ReaccField
);

impl ReaccLine for ReaccField {}

ast_node!(
    /// `name;` in reacc's `function` block (FTEF-35.4).
    ReaccFunctionName
);

impl ReaccFunctionName {
    /// The function's name.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }
}

ast_node!(
    /// Reacc's `function NAME(params);` and its builtin number (FTEF-35.7).
    ReaccFunction
);

impl ReaccFunction {
    /// The function's name, the word after `function`.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().filter(|t| t.kind() == K::Name).nth(1)
    }

    /// The number after the `;` that ends the parameters, and how it is written; `None` when
    /// it has none.
    #[must_use]
    pub fn number(&self) -> Option<(SyntaxToken, ReaccNumber)> {
        let mut after = self
            .0
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .skip_while(|t| t.kind() != K::RParen)
            .skip_while(|t| t.kind() != K::Semicolon)
            .skip(1);
        let how = match after.next()?.kind() {
            K::Hash | K::Colon => ReaccNumber::Builtin,
            _ => ReaccNumber::External,
        };
        let number = after.next().filter(|t| t.kind() == K::FloatLit)?;
        Some((number, how))
    }
}

/// A line of a reacc `var` or `objdata` block: its name, its type word and its values.
pub trait ReaccLine: AstNode {
    /// The name defined.
    fn name(&self) -> Option<SyntaxToken> {
        self.syntax().token_of(K::Name)
    }

    /// The type word after the `:`: `object`, `string`, `real`, `vector` or `pfunc`.
    fn type_word(&self) -> Option<SyntaxToken> {
        self.syntax()
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .skip_while(|t| t.kind() != K::Colon)
            .nth(1)
    }

    /// The numbers after its `=`, in order.
    fn values(&self) -> Vec<SyntaxToken> {
        self.syntax()
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .skip_while(|t| t.kind() != K::Eq)
            .filter(|t| t.kind() == K::FloatLit)
            .collect()
    }
}

/// How a reacc function gives its builtin number (FTEF-35.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaccNumber {
    /// `#N` or `:N`: builtin `N`.
    Builtin,
    /// `external N;`: builtin `-N`, a record whose first statement is `N`.
    External,
}

impl ReaccNumber {
    /// The number the immediate `text` gives, `None` when it is "Bad builtin immediate": after
    /// `#` or `:` a whole float or an `i` integer, as any builtin's (FTE-17.6, `binum =
    /// pr_immediate._int` of a `type_integer`); after `external` only a whole float (`if
    /// (pr_token_type != tt_immediate || pr_immediate_type != type_float || ...)`).
    #[must_use]
    pub fn of(self, text: &str) -> Option<i32> {
        let integer = text.ends_with(['i', 'I']);
        match self {
            Self::External if integer => None,
            Self::Builtin | Self::External => crate::builtin_binum(text, crate::Dialect::Fteqcc),
        }
    }
}
