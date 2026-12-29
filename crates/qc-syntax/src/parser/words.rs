// SPDX-License-Identifier: GPL-3.0-or-later

//! What a word means where it stands: a keyword in force, a type's name, or a name.

use qc_lexer::LexFlag;
use qc_preproc::{CompilerFlags, Enabled, FteFlag, Keyword, Keywords};

use super::{DeclaredType, Parser};
use crate::kind::SyntaxKind as K;

/// The type words, `PR_ParseType`'s comparisons (QC-10.1).
fn type_keyword(word: &str) -> Option<K> {
    match word {
        "void" => Some(K::VoidKw),
        "float" => Some(K::FloatKw),
        "vector" => Some(K::VectorKw),
        "string" => Some(K::StringKw),
        "entity" => Some(K::EntityKw),
        _ => None,
    }
}

/// The words that start a statement (QC-14.1).
pub(super) const STATEMENT_WORDS: [&str; 5] = ["return", "while", "do", "local", "if"];

impl Parser<'_> {
    /// Takes in the preprocessor's keyword changes up to the current token (FTEF-20.17): FTEQCC
    /// reads a `#pragma keyword` as it lexes the token after it, which is the token the parser
    /// looks at next.
    pub(super) fn sync_keywords(&mut self) {
        let at = self.current_span().start;
        while let Some(&(from, edit)) = self.edits.get(self.applied).filter(|(from, _)| *from <= at)
        {
            self.keywords = edit.apply(self.keywords);
            self.keyword_marks.push((from, self.keywords));
            self.applied = self.applied.saturating_add(1);
        }
    }

    /// The keywords in force at the token `n` ahead: the current ones and the preprocessor's
    /// changes up to it.
    pub(super) fn keywords_ahead(&self, n: usize) -> Keywords {
        let at = self
            .nth(n)
            .map_or(self.input.source.len(), |t| t.span.start);
        self.edits
            .iter()
            .skip(self.applied)
            .take_while(|(from, _)| *from <= at)
            .fold(self.keywords, |keywords, (_, edit)| edit.apply(keywords))
    }

    /// Whether the token `n` ahead is read with `caseinsens` on, under which FTEQCC searches its
    /// name tables in any case (`Hash_GetInsensitive`, FTEF-19.33). Only a full dialect has it.
    pub(super) fn any_case(&self, n: usize) -> bool {
        self.fteqcc() && self.keywords_ahead(n).case_insensitive()
    }

    /// The vanilla type word the token `n` ahead names, as `QCC_TypeForName` finds it (QC-10.1,
    /// FTEF-19.33): `void`, `float`, `vector`, `string` or `entity`, in any case under
    /// `caseinsens`.
    pub(super) fn type_word(&self, n: usize) -> Option<K> {
        let tok = self.nth(n).filter(|t| t.kind == K::Name)?;
        type_keyword(&tok.text).or_else(|| {
            if self.any_case(n) {
                type_keyword(&tok.text.to_ascii_lowercase())
            } else {
                None
            }
        })
    }

    /// `QCC_PR_CheckKeyword(enabled, word)` of the token `n` ahead (FTEF-20.2): a name that is
    /// the keyword with the keywords in force at it. Under the vanilla dialect, which has no
    /// keyword flags, a name that is `word` exactly.
    pub(super) fn checks(&self, n: usize, enabled: Enabled, word: &str) -> bool {
        self.nth(n).is_some_and(|t| {
            t.kind == K::Name
                && if self.fteqcc() {
                    self.keywords_ahead(n).checks(enabled, word, &t.text)
                } else {
                    t.text == word
                }
        })
    }

    /// FTEF-14.81: whether the token `n` ahead is `__FUNC__` or `__func__`, which FTEQCC's
    /// lexer reads as a string.
    pub(super) fn function_name_at(&self, n: usize) -> bool {
        self.fteqcc()
            && self
                .nth(n)
                .is_some_and(|t| t.kind == K::Name && matches!(&*t.text, "__FUNC__" | "__func__"))
    }

    /// [`Self::checks`] of a keyword's own flag.
    pub(super) fn kw(&self, n: usize, keyword: Keyword) -> bool {
        self.checks(n, Enabled::By(keyword), keyword.word())
    }

    /// `QCC_PR_CheckName(word)` of the token `n` ahead (FTEF-20.2): `word`, in any case under
    /// `caseinsens`. Only the FTEQCC family's constructs read it (enums, attributes,
    /// accessors), so the keywords are always FTEQCC's.
    pub(super) fn names(&self, n: usize, word: &str) -> bool {
        self.nth(n)
            .is_some_and(|t| t.kind == K::Name && self.keywords_ahead(n).names(word, &t.text))
    }

    /// `keyword_X && !STRCMP(word, pr_token)` of the token `n` ahead (FTEF-20.14): `word` exactly,
    /// with its keyword on; no `__` spelling and no other case.
    pub(super) fn strcmp_kw(&self, n: usize, keyword: Keyword) -> bool {
        self.strcmp_word(n, keyword, keyword.word())
    }

    /// [`Self::strcmp_kw`] of `word`, which `keyword` enables though it is not the keyword's
    /// own word.
    pub(super) fn strcmp_word(&self, n: usize, keyword: Keyword, word: &str) -> bool {
        self.nth(n).is_some_and(|t| {
            t.kind == K::Name && t.text == word && self.keywords_ahead(n).has(keyword)
        })
    }

    /// `QCC_PR_DummyDef` of a definition named `name` (FTEF-20.4): a name of its `KEYWORD` list
    /// turns that keyword off from the next token when `kce` is off. The definition's warning
    /// is the semantic model's, which knows whether it is a new definition.
    pub(super) fn define(&mut self, name: &str, function: bool) {
        if !self.fteqcc() {
            return;
        }
        if let Some(keyword) = self.keywords.named_definition(name, function) {
            let after = self.keywords.after_definition(keyword);
            if after != self.keywords {
                self.keywords = after;
                // At the current token, after any pragma's mark there, so the marks stay in
                // order.
                let at = self.current_span().start;
                self.keyword_marks.push((at, after));
            }
        }
    }

    /// The compiler flags in force at the token `n` ahead (FTEF-21.1), as FTEQCC reads a flag
    /// while that token is the one it looks at.
    pub(super) fn flags_ahead(&self, n: usize) -> CompilerFlags {
        let at = self
            .nth(n)
            .map_or(self.input.source.len(), |t| t.span.start);
        CompilerFlags::at(&self.flags, at)
    }

    /// Whether `flag` is on at the token `n` ahead (FTEF-21.1).
    pub(super) fn flag_ahead(&self, n: usize, flag: FteFlag) -> bool {
        self.flags_ahead(n).has(flag)
    }

    /// Whether the token at byte `at` was lexed with `flag` on (FTEF-12.12).
    pub(super) fn lexed_with(&self, at: usize, flag: LexFlag) -> bool {
        qc_lexer::LexFlags::at(&self.input.flags, at).has(flag)
    }

    /// Records that the program defined the type `name` here (FTEF-20.14).
    pub(super) fn declare_type(&mut self, name: String) {
        self.declare_type_shaped(name, false);
    }

    /// Records that the program defined the type `name` here, a function type when `function`
    /// (FTEF-7.5).
    pub(super) fn declare_type_shaped(&mut self, name: String, function: bool) {
        self.types.push(DeclaredType {
            name,
            depth: self.block_depth,
            function,
        });
    }

    /// Whether the token `n` ahead names a type the program declared, in any case under
    /// `caseinsens` (FTEF-19.33).
    pub(super) fn declared_type(&self, n: usize) -> bool {
        let any_case = self.any_case(n);
        self.nth(n).is_some_and(|tok| {
            self.types.iter().any(|t| {
                if any_case {
                    t.name.eq_ignore_ascii_case(&tok.text)
                } else {
                    t.name == tok.text
                }
            })
        })
    }

    /// Whether the token `n` ahead names a declared type of function type, in any case under
    /// `caseinsens` (FTEF-7.5, FTEF-19.33): the last declaration of the name counts.
    pub(super) fn declared_function(&self, n: usize) -> bool {
        let any_case = self.any_case(n);
        self.nth(n).is_some_and(|tok| {
            self.types
                .iter()
                .rev()
                .find(|t| {
                    if any_case {
                        t.name.eq_ignore_ascii_case(&tok.text)
                    } else {
                        t.name == tok.text
                    }
                })
                .is_some_and(|t| t.function)
        })
    }
}
