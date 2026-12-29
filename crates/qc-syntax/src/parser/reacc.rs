// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_ParseStatement, QCC_PR_RefTerm
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ParseType, QCC_PR_ParseFunctionTypeReacc

//! FTEQCC's reacc syntax (FTEF-35), read where the token was lexed with `acc` on: `CodeSys`,
//! the `var`, `function` and `objdata` blocks, the reacc type words, and `function NAME(...)`
//! after a definition's type, which FTEQCC also reads as `__function` with `acc` off.

use qc_lexer::{Code, LexFlag};
use qc_preproc::{Enabled, Keyword};

use super::Parser;
use super::recover::Scope;
use crate::ast::ReaccNumber;
use crate::kind::SyntaxKind as K;

/// `accglobalsblock`, the reacc block definitions are read in (FTEF-35.4): `0 = error, 1 =
/// var, 2 = function, 3 = objdata`. It holds across declarations and files, from the start of
/// the module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReaccBlock {
    /// No block: definitions are read as any others.
    #[default]
    None,
    /// `var`: `name : type;` is a global.
    Var,
    /// `function`: `name;` is a `void()`.
    Function,
    /// `objdata`: `name : type;` is a field.
    Objdata,
}

/// Where `function NAME(...)` is read (FTEF-35.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReaccSite {
    /// After a definition's type: the function and its number.
    Definition,
    /// After `typedef` and a type: the function's header only.
    Typedef,
}

/// `QCC_PR_ParseType`'s reacc type names, `stricmp`ed when no type is found by the name.
const TYPE_WORDS: [&str; 6] = ["Void", "Real", "Vector", "Object", "String", "PFunc"];

impl Parser<'_> {
    /// Whether the token `n` ahead was lexed with `acc` on.
    pub(super) fn acc_at(&self, n: usize) -> bool {
        self.nth(n)
            .is_some_and(|t| self.lexed_with(t.span.start, LexFlag::Acc))
    }

    /// `QCC_PR_CheckKeyword(keyword_WORD, "WORD")` of a reacc keyword, `#define`d as
    /// `flag_acc`, at the token `n` ahead (FTEF-35.1): `__WORD` in any case whether or not
    /// `acc` is on, and with it on the word itself.
    pub(super) fn reacc_word(&self, n: usize, word: &str) -> bool {
        self.checks(n, Enabled::Never, word)
            || (self.acc_at(n)
                && self.nth(n).is_some_and(|t| {
                    t.kind == K::Name && self.keywords_ahead(n).names(word, &t.text)
                }))
    }

    /// Whether the token `n` ahead is a reacc type word `QCC_PR_ParseType` reads when no type
    /// has its name (FTEF-35.6).
    pub(super) fn reacc_type_word(&self, n: usize) -> bool {
        self.acc_at(n)
            && self.nth(n).is_some_and(|t| {
                t.kind == K::Name && TYPE_WORDS.iter().any(|w| w.eq_ignore_ascii_case(&t.text))
            })
    }

    /// A reacc type word as `QCC_PR_ParseType` reads it (FTEF-35.6): the type, with the word
    /// left to be read next. `PFunc` is a function type.
    pub(super) fn reacc_type(&mut self) {
        self.type_function = self
            .current()
            .is_some_and(|t| t.text.eq_ignore_ascii_case("PFunc"));
        self.start_node(K::SimpleType);
        self.start_node(K::ReaccType);
        self.finish_node();
        self.finish_node();
    }

    /// The start of `QCC_PR_ParseDefs` under `acc` at file level (FTEF-35.3 to FTEF-35.5):
    /// `CodeSys`, then `var`, `function` and `objdata`, each changing the block, then a line of
    /// the block. True when it read the whole definition; false when the definition is to be
    /// read as any other, from the current token.
    pub(super) fn reacc_defs(&mut self) -> bool {
        if !self.acc_at(0) {
            return false;
        }
        if self.reacc_word(0, "CodeSys") {
            self.code_sys();
            return true;
        }
        if self.kw(0, Keyword::Var) {
            // `if (accglobalsblock == 3) ... end_sys_fields`; `QCC_PR_ParseName(); if
            // (QCC_PR_CheckToken(":")) accglobalsblock = 1;`, the name then read again.
            let kind = if self.reacc == ReaccBlock::Objdata {
                K::ReaccEndSysFields
            } else {
                K::ReaccBlockKw
            };
            self.start_node(kind);
            self.bump_as(K::VarKw);
            self.finish_node();
            if !self.at(K::Name) {
                self.not_a_name();
                self.recover(Scope::File);
                return true;
            }
            if self.nth(1).is_some_and(|t| t.kind == K::Colon) {
                self.reacc = ReaccBlock::Var;
            }
        }
        if self.reacc_word(0, "function") {
            self.start_node(K::ReaccBlockKw);
            self.bump();
            self.finish_node();
            self.reacc = ReaccBlock::Function;
        }
        if self.reacc_word(0, "objdata") {
            let kind = if self.reacc == ReaccBlock::Objdata {
                K::ReaccEndSysFields
            } else {
                K::ReaccEndSysGlobals
            };
            self.start_node(kind);
            self.bump();
            self.finish_node();
            self.reacc = ReaccBlock::Objdata;
        }
        if self.bodies > 0 {
            return false;
        }
        match self.reacc {
            ReaccBlock::None => false,
            ReaccBlock::Function => {
                // `name = QCC_PR_ParseName(); QCC_PR_GetDef(type_function, ...);
                // QCC_PR_CheckToken(";");`
                self.start_node(K::ReaccFunctionName);
                if self.name() && self.at(K::Semicolon) {
                    self.bump();
                }
                self.finish_node();
                true
            }
            ReaccBlock::Var | ReaccBlock::Objdata => {
                if !self.at(K::Name) {
                    self.not_a_name();
                    self.recover_past(Scope::File);
                    return true;
                }
                // `if (!QCC_PR_CheckToken(":"))`: the name is read again as a definition's.
                if !self.nth(1).is_some_and(|t| t.kind == K::Colon) {
                    return false;
                }
                self.block_line();
                true
            }
        }
    }

    /// `CodeSys N;` (FTEF-35.3): `ForcedCRC = (int)pr_immediate._float; QCC_PR_Lex();
    /// QCC_PR_Expect(";");`.
    fn code_sys(&mut self) {
        self.start_node(K::ReaccCodeSys);
        self.bump();
        if self.current().is_some() {
            self.bump();
        }
        self.expect(K::Semicolon, ";");
        self.finish_node();
    }

    /// A line of a `var` or `objdata` block (FTEF-35.4, FTEF-35.5): `name : type`, a value
    /// after `=` for a `var` block's `real` or `vector`, `;`, and in a `var` block an optional
    /// `system;` after it.
    fn block_line(&mut self) {
        let var = self.reacc == ReaccBlock::Var;
        self.start_node(if var { K::ReaccVar } else { K::ReaccField });
        self.bump();
        self.bump();
        let word = if self.reacc_word(0, "object") {
            "object"
        } else if self.kw(0, Keyword::String) {
            "string"
        } else if self.reacc_word(0, "real") {
            "real"
        } else if self.kw(0, Keyword::Vector) {
            "vector"
        } else if self.reacc_word(0, "pfunc") {
            "pfunc"
        } else {
            // `QCC_PR_ParseError(ERR_BADNOTTYPE, "Bad type\n");`
            self.error(Code::E0513, "Bad type");
            self.recover(Scope::File);
            self.finish_node();
            return;
        };
        self.bump();
        if var && matches!(word, "real" | "vector") && self.at(K::Eq) {
            self.bump();
            let words = if word == "vector" {
                self.expect(K::LBracket, "[");
                COMPONENTS
            } else {
                1
            };
            for _ in 0..words {
                self.reacc_immediate();
            }
            if word == "vector" && !self.expect(K::RBracket, "]") {
                self.recover(Scope::File);
                self.finish_node();
                return;
            }
        }
        // `QCC_PR_Expect (";")`: after an error `QCC_PR_SkipToSemicolon ()` reads on to the `;`.
        if !self.expect(K::Semicolon, ";") {
            self.recover(Scope::File);
        } else if var && self.reacc_word(0, "system") {
            self.bump();
            if !self.expect(K::Semicolon, ";") {
                self.recover(Scope::File);
            }
        }
        self.finish_node();
    }

    /// One value of a `var` block's initialiser, `pr_immediate._float` then `QCC_PR_Lex()`: a
    /// number. Any other token leaves `pr_immediate` the last immediate FTEQCC lexed, which this
    /// profile refuses (FTEF-35.10).
    fn reacc_immediate(&mut self) {
        if self.at(K::FloatLit) {
            self.bump();
        } else {
            let message = format!(
                "\"{}\" is no number, which a reacc initialiser is read as here",
                self.found()
            );
            self.error(Code::E0513, message);
            if self.current().is_some() {
                self.bump();
            }
        }
    }

    /// `function NAME(params);` and what `QCC_PR_ParseImmediateStatements` reads after it, after
    /// a definition's type at file level (FTEF-35.7): `#N` or `:N`, or `external N;`. A body
    /// is refused (FTEF-35.10).
    pub(super) fn reacc_function(&mut self, site: ReaccSite) {
        self.start_node(K::ReaccFunction);
        self.bump();
        if !self.name() || !self.expect(K::LParen, "(") {
            self.recover(Scope::File);
            self.finish_node();
            return;
        }
        self.reacc_params();
        if !self.expect(K::Semicolon, ";") {
            self.recover(Scope::File);
            self.finish_node();
            return;
        }
        // `if (istypedef) return;`: what follows is the next definition.
        if site == ReaccSite::Typedef {
            self.finish_node();
            return;
        }
        if self.at(K::Hash) || self.at(K::Colon) {
            self.bump();
            self.builtin_immediate(ReaccNumber::Builtin);
        } else if self.reacc_word(0, "external") {
            self.bump();
            self.builtin_immediate(ReaccNumber::External);
            self.expect(K::Semicolon, ";");
        } else {
            self.error(
                Code::E0513,
                "a reacc function's body is not read: the pinned FTEQCC crashes on one",
            );
            self.recover(Scope::File);
        }
        self.finish_node();
    }

    /// The number of a builtin, as [`ReaccNumber::of`] reads it; any other token is `if
    /// (...) QCC_PR_ParseError (ERR_BADBUILTINIMMEDIATE, "Bad builtin immediate");`.
    fn builtin_immediate(&mut self, how: ReaccNumber) {
        let read = self
            .current()
            .filter(|t| t.kind == K::FloatLit)
            .and_then(|t| how.of(&t.text));
        if read.is_some() {
            self.bump();
        } else {
            self.error(Code::E0513, "Bad builtin immediate");
        }
    }

    /// `QCC_PR_ParseFunctionTypeReacc`'s parameters, after the `(`: `...`, `arg`, `vect` or
    /// `name : type`, separated by `;`, up to the `)`; a `void` type ends them.
    fn reacc_params(&mut self) {
        if self.at(K::RParen) {
            self.bump();
            return;
        }
        loop {
            if self.at(K::Ellipsis) {
                self.bump();
                break;
            }
            if self.names(0, "arg") || self.names(0, "vect") {
                self.bump();
            } else {
                if !self.name() || !self.expect(K::Colon, ":") {
                    return;
                }
                let void = self.type_word(0) == Some(K::VoidKw);
                if self.fte_type().is_none() {
                    return;
                }
                if void {
                    break;
                }
            }
            if !self.at(K::Semicolon) {
                break;
            }
            self.bump();
        }
        self.expect(K::RParen, ")");
    }
}

/// The words of a reacc vector's initialiser, `[x y z]`.
const COMPONENTS: usize = 3;
