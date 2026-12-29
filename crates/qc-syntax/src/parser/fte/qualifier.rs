// SPDX-License-Identifier: GPL-3.0-or-later

//! The words before a type: qualifiers such as `static`, and `[[attributes]]`.

use qc_lexer::Code;
use qc_preproc::{Enabled, FteFlag, Keyword};

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;

/// The qualifiers `QCC_PR_ParseDefs` reads before a type, each with the keyword
/// `QCC_PR_CheckKeyword` is given for it (FTEF-15.1, FTEF-20.7); `typedef`, which the loop reads
/// too, starts a typedef of its own. `deprecated` is given `false`, so only `__deprecated` is one.
const QUALIFIERS: [(&str, Enabled); 20] = [
    ("typedef", Enabled::By(Keyword::Typedef)),
    ("extern", Enabled::By(Keyword::Extern)),
    ("auto", Enabled::By(Keyword::Auto)),
    ("register", Enabled::By(Keyword::Register)),
    ("static", Enabled::By(Keyword::Static)),
    ("shared", Enabled::By(Keyword::Shared)),
    ("const", Enabled::By(Keyword::Const)),
    ("var", Enabled::By(Keyword::Var)),
    ("nonstatic", Enabled::By(Keyword::Nonstatic)),
    ("unused", Enabled::By(Keyword::Unused)),
    ("noref", Enabled::By(Keyword::Noref)),
    ("used", Enabled::By(Keyword::Used)),
    ("nosave", Enabled::By(Keyword::Nosave)),
    ("strip", Enabled::By(Keyword::Strip)),
    ("ignore", Enabled::By(Keyword::Ignore)),
    ("inline", Enabled::By(Keyword::Inline)),
    ("wrap", Enabled::By(Keyword::Wrap)),
    ("weak", Enabled::By(Keyword::Weak)),
    ("accumulate", Enabled::By(Keyword::Accumulate)),
    ("deprecated", Enabled::Never),
];

/// The words a statement of `QCC_PR_ParseStatement` that starts with one defines locals at,
/// each tested with `STRCMP`, exactly, with its keyword on (FTEF-20.14): `_Bool` always.
const LOCAL_WORDS: [(&str, Enabled); 26] = [
    ("var", Enabled::By(Keyword::Var)),
    ("noref", Enabled::By(Keyword::Noref)),
    ("string", Enabled::By(Keyword::String)),
    ("float", Enabled::By(Keyword::Float)),
    ("double", Enabled::By(Keyword::Double)),
    ("entity", Enabled::By(Keyword::Entity)),
    ("vector", Enabled::By(Keyword::Vector)),
    ("integer", Enabled::By(Keyword::Integer)),
    ("unsigned", Enabled::By(Keyword::Unsigned)),
    ("signed", Enabled::By(Keyword::Signed)),
    ("long", Enabled::By(Keyword::Long)),
    ("int", Enabled::By(Keyword::Int)),
    ("short", Enabled::By(Keyword::Short)),
    ("char", Enabled::By(Keyword::Char)),
    ("_Bool", Enabled::Always),
    ("register", Enabled::By(Keyword::Register)),
    ("volatile", Enabled::By(Keyword::Volatile)),
    ("static", Enabled::By(Keyword::Static)),
    ("class", Enabled::By(Keyword::Class)),
    ("struct", Enabled::By(Keyword::Struct)),
    ("union", Enabled::By(Keyword::Union)),
    ("enum", Enabled::By(Keyword::Enum)),
    ("extern", Enabled::By(Keyword::Extern)),
    ("auto", Enabled::By(Keyword::Auto)),
    ("typedef", Enabled::By(Keyword::Typedef)),
    ("const", Enabled::By(Keyword::Const)),
];

impl Parser<'_> {
    /// FTEF-2.11: "ignoring unsupported const keyword" at the current token.
    pub(super) fn warn_const(&mut self) {
        if let Some(span) = self.current().map(|t| t.span) {
            self.warning_at(Code::W0226, "ignoring unsupported const keyword", span);
        }
    }

    /// Whether the token `n` ahead is a declaration qualifier `QCC_PR_ParseDefs` reads before a
    /// type with the keywords in force (FTEF-15.1, FTEF-20.7); `nonstatic` only outside a
    /// function (`!pr_scope && QCC_PR_CheckKeyword(keyword_nonstatic, "nonstatic")`).
    pub(in crate::parser) fn decl_qualifier(&self, n: usize) -> bool {
        QUALIFIERS.iter().any(|&(word, enabled)| {
            (word != "nonstatic" || self.bodies == 0) && self.checks(n, enabled, word)
        })
    }

    /// Whether a statement that starts with the token `n` ahead defines locals by one of the
    /// words `QCC_PR_ParseStatement` tests exactly with their keyword on (FTEF-20.14).
    pub(super) fn starts_local_statement(&self, n: usize) -> bool {
        LOCAL_WORDS.iter().any(|&(word, enabled)| match enabled {
            Enabled::By(keyword) => self.strcmp_word(n, keyword, word),
            Enabled::Always | Enabled::Never => self
                .nth(n)
                .is_some_and(|t| t.kind == K::Name && t.text == word),
        })
    }

    /// The qualifiers before a declaration's type (FTEF-15.1), each its own node; a
    /// `__deprecated` takes its optional `("reason")`; and the attribute lists among them
    /// (FTEF-21.9). `typedef` is one, any number of times and in any place among them
    /// (FTEF-21.14); it is a token of its own. Returns whether it read one, `QCC_PR_ParseDefs`'s
    /// `hadmodifier`.
    pub(in crate::parser) fn fte_qualifiers(&mut self) -> bool {
        let mut read = false;
        let mut accumulate = false;
        loop {
            if !self.decl_qualifier(0) {
                // FTEF-21.9: `else if ((hadmodifier||(flag_attributes && !pr_scope)) &&
                // QCC_PR_CheckToken("["))`.
                let attributes =
                    read || (self.bodies == 0 && self.flag_ahead(0, FteFlag::Attributes));
                if !(attributes && self.at(K::LBracket)) {
                    break;
                }
                self.attribute_list(&mut accumulate);
                read = true;
                continue;
            }
            read = true;
            if self.kw(0, Keyword::Typedef) {
                self.bump_as(K::TypedefKw);
                continue;
            }
            accumulate |= self.kw(0, Keyword::Accumulate);
            let text = self.found();
            let deprecated = self.checks(0, Enabled::Never, "deprecated");
            self.start_node(K::Qualifier);
            match text.as_str() {
                "const" => self.bump_as(K::ConstKw),
                "var" => self.bump_as(K::VarKw),
                "nosave" => self.bump_as(K::NosaveKw),
                _ => self.bump(),
            }
            if deprecated && self.at(K::LParen) {
                self.bump();
                while !self.at(K::RParen) && !self.at(K::Semicolon) && self.current().is_some() {
                    self.bump();
                }
                self.expect(K::RParen, ")");
            }
            self.finish_node();
        }
        read
    }

    /// `[[ ... ]]` (FTEF-21.9): `QCC_PR_CheckToken("[")`, then `QCC_PR_Expect("[")`, then
    /// attributes and `,`s up to a `]`, then `QCC_PR_Expect("]")`.
    fn attribute_list(&mut self, accumulate: &mut bool) {
        self.start_node(K::AttributeList);
        self.bump();
        self.expect(K::LBracket, "[");
        while self.current().is_some() {
            if self.at(K::Comma) {
                self.bump();
            } else if self.at(K::RBracket) {
                self.bump();
                break;
            } else {
                self.attribute(accumulate);
            }
        }
        self.expect(K::RBracket, "]");
        self.finish_node();
    }

    /// One attribute (FTEF-21.9): `alias(NAME)` or `alias("NAME")`, `accumulate`, `eraseable`,
    /// `__deprecated` with an optional `("reason")`, each name read with `QCC_PR_CheckName` but
    /// `__deprecated`'s with `QCC_PR_CheckKeyword(false, ...)`; any other token is "Unknown
    /// attribute", and the tokens up to the next `]` or `,` are passed over.
    fn attribute(&mut self, accumulate: &mut bool) {
        self.start_node(K::Attribute);
        if self.names(0, "alias") {
            self.bump();
            self.expect(K::LParen, "(");
            if self.at(K::Name) {
                self.name();
            } else if self
                .current()
                .is_some_and(|t| matches!(t.kind, K::StringLit | K::FloatLit | K::VectorLit))
            {
                self.bump();
            }
            self.expect(K::RParen, ")");
        } else if self.names(0, "accumulate") {
            if *accumulate {
                let span = self.current_span();
                self.warning_at(
                    Code::W0228,
                    "accumulating an accumulating accumulation",
                    span,
                );
            }
            *accumulate = true;
            self.bump();
        } else if self.names(0, "eraseable") {
            self.bump();
        } else if self.checks(0, Enabled::Never, "deprecated") {
            self.bump();
            if self.at(K::LParen) {
                self.bump();
                if self.at(K::StringLit) {
                    while self.at(K::StringLit) {
                        self.bump();
                    }
                } else {
                    // `QCC_PR_ParseError (ERR_EXPECTED, "expected string");`
                    self.error(Code::E0204, "expected string");
                }
                self.expect(K::RParen, ")");
            }
        } else {
            let message = format!("Unknown attribute \"{}\"", self.found());
            let span = self.current_span();
            self.warning_at(Code::W0228, message, span);
            while self.current().is_some() && !self.at(K::RBracket) && !self.at(K::Comma) {
                self.bump();
            }
        }
        self.finish_node();
    }

    /// Whether the token `n` ahead is `volatile` as `QCC_PR_ParseType` reads it, with its keyword,
    /// which by default only `__volatile` spells (FTEF-2.11, FTEF-20.8).
    pub(super) fn at_volatile(&self, n: usize) -> bool {
        self.kw(n, Keyword::Volatile)
    }
}
