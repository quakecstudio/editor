// SPDX-License-Identifier: GPL-3.0-or-later

//! Telling a declaration, a type or a cast from an expression by the tokens ahead.

use qc_lexer::LexFlag;
use qc_preproc::{Enabled, FteFlag, Keyword};

use crate::c_scalar::{CContext, CScalar, CWord, REGISTERED_TYPES};
use crate::kind::SyntaxKind as K;
use crate::parser::Parser;

/// The words that, under an FTEQCC dialect, never name a type the program defines at the token
/// they are, each with its keyword (FTE-14.2): statement and construct keywords.
const RESERVED: [(&str, Enabled); 28] = [
    ("return", Enabled::Always),
    ("while", Enabled::Always),
    ("do", Enabled::Always),
    ("if", Enabled::Always),
    ("else", Enabled::Always),
    ("not", Enabled::Always),
    ("local", Enabled::By(Keyword::Local)),
    ("for", Enabled::By(Keyword::For)),
    ("switch", Enabled::By(Keyword::Switch)),
    ("case", Enabled::By(Keyword::Case)),
    ("default", Enabled::By(Keyword::Default)),
    ("break", Enabled::By(Keyword::Break)),
    ("continue", Enabled::By(Keyword::Continue)),
    ("typedef", Enabled::By(Keyword::Typedef)),
    ("struct", Enabled::By(Keyword::Struct)),
    ("union", Enabled::By(Keyword::Union)),
    ("enum", Enabled::By(Keyword::Enum)),
    ("enumflags", Enabled::By(Keyword::Enumflags)),
    ("class", Enabled::By(Keyword::Class)),
    ("accessor", Enabled::By(Keyword::Accessor)),
    ("goto", Enabled::By(Keyword::Goto)),
    ("loop", Enabled::By(Keyword::Loop)),
    ("until", Enabled::By(Keyword::Until)),
    ("state", Enabled::By(Keyword::State)),
    ("thinktime", Enabled::By(Keyword::Thinktime)),
    ("using", Enabled::By(Keyword::Using)),
    ("asm", Enabled::By(Keyword::Asm)),
    ("exit", Enabled::Never),
];

impl Parser<'_> {
    /// Whether a declaration whose qualifiers were read leaves its type out (FTEF-19.77): a
    /// name that is no type, followed by what ends a declarator, `;`, `,`, `=` or `[`, where
    /// `QCC_PR_ParseType` with `silentfail` finds no type and `QCC_PR_ParseDefs` assumes
    /// `int`. A type `QCC_TypeForName` finds, or a C type word, is the declaration's type.
    pub(in crate::parser) fn fte_type_omitted(&self) -> bool {
        match self.current().map(|t| t.kind) {
            Some(K::Name) if self.registered_type(0) || self.c_type_word(0) => false,
            Some(K::Name) => self
                .nth(1)
                .is_some_and(|t| matches!(t.kind, K::Semicolon | K::Comma | K::Eq | K::LBracket)),
            // `QCC_PR_ParseType` with `silentfail` returns no type for a token that is no name,
            // so `static;` and `const *x;` are an `int`'s definitions (FTEF-19.77), and `var =
            // 1;` one whose name `QCC_PR_ParseName` refuses, "\"=\" - not a name" (FTEF-19.73).
            Some(K::Dot | K::DotDot) | None => false,
            Some(_) => true,
        }
    }

    /// What the loop over C type words reads at the token `n` ahead besides the words: the
    /// keywords and `ILP32` in force there (FTEF-20.9).
    pub(super) fn c_context(&self, n: usize) -> CContext {
        let at = self
            .nth(n)
            .map_or(self.input.source.len(), |t| t.span.start);
        CContext {
            keywords: self.keywords_ahead(n),
            ilp32: self.lexed_with(at, LexFlag::Ilp32),
        }
    }

    /// Whether the token `n` ahead starts a C scalar type `QCC_PR_ParseType` reads with its loop
    /// of C type words (FTEF-2.7, FTEF-20.9): a word of [`CWord::of`] with the keywords in force,
    /// but a bare `float`, which `QCC_TypeForName` finds first.
    pub(in crate::parser) fn c_type_word(&self, n: usize) -> bool {
        self.nth(n).is_some_and(|t| {
            t.kind == K::Name
                && self.type_word(n) != Some(K::FloatKw)
                && CWord::of(&t.text, self.keywords_ahead(n)).is_some()
        })
    }

    /// Whether `::` is the token `n` ahead and touches the token before it, as `QCC_PR_ParseStatement`
    /// tests `strncmp(pr_file_p, "::", 2)` right after a name.
    fn at_scope_resolution(&self, n: usize) -> bool {
        let before = self.nth(n.saturating_sub(1)).map(|t| t.span.end);
        self.nth(n)
            .is_some_and(|t| t.kind == K::ColonColon && Some(t.span.start) == before)
    }

    /// Whether the token `n` ahead is a name FTEQCC registers as a type, which `QCC_TypeForName`
    /// finds (FTEF-19.20, FTEF-19.33): the vanilla type words, the scalars and the other names of
    /// [`REGISTERED_TYPES`], in any case under `caseinsens`.
    pub(super) fn registered_type(&self, n: usize) -> bool {
        let any_case = self.any_case(n);
        self.nth(n).is_some_and(|tok| {
            let named = |name: &str| {
                if any_case {
                    name.eq_ignore_ascii_case(&tok.text)
                } else {
                    name == tok.text
                }
            };
            tok.kind == K::Name
                && (self.type_word(n).is_some()
                    || self.scalar_name(n).is_some()
                    || REGISTERED_TYPES.iter().any(|name| named(name))
                    || self.types.iter().any(|t| named(&t.name)))
        })
    }

    /// The scalar type the token `n` ahead names, a name FTEQCC registers (`QCC_TypeForName`):
    /// in any case under `caseinsens` (FTEF-19.33).
    fn scalar_name(&self, n: usize) -> Option<CScalar> {
        let tok = self.nth(n).filter(|t| t.kind == K::Name)?;
        CScalar::named(&tok.text).or_else(|| {
            if self.any_case(n) {
                CScalar::named(&tok.text.to_ascii_lowercase())
            } else {
                None
            }
        })
    }

    /// Whether the token `n` ahead is a statement or construct keyword with the keywords in
    /// force, which no type the program defines is named by there (FTE-14.2).
    fn reserved(&self, n: usize) -> bool {
        RESERVED
            .iter()
            .any(|&(word, enabled)| self.checks(n, enabled, word))
    }

    /// Whether the token `n` ahead is a name that can start a type: a vanilla or C type word,
    /// or a name that is no keyword there (a type the program defines, FTEF-7.2).
    pub(super) fn fte_type_name(&self, n: usize) -> bool {
        self.nth(n).is_some_and(|t| t.kind == K::Name)
            && !self.reserved(n)
            && !self.decl_qualifier(n)
    }

    /// Whether the current name starts a file-level declaration (FTEF-15.1): a qualifier, a
    /// C type word, a tagged type, or a name that may be a type. `starts_declaration` has
    /// already taken a `.`, a `..` and a vanilla type word.
    pub(in crate::parser) fn fte_starts_declaration(&self) -> bool {
        let Some(tok) = self.current() else {
            return false;
        };
        match tok.kind {
            K::Name if self.decl_qualifier(0) || self.c_type_word(0) || self.at_volatile(0) => true,
            // FTEF-21.9: with `attributes` on, a file-level declaration may start with `[[`.
            K::LBracket => self.flag_ahead(0, FteFlag::Attributes),
            // `struct tag x;`, `enum name x;`: a tagged type names a declaration's type.
            K::Name if self.at_tagged_type(0) => true,
            // `QCC_PR_ParseDefs` reads every definition, so a registered type's name alone starts
            // one (FTEF-20.12).
            K::Name if self.registered_type(0) => true,
            // FTEF-35.6: under `acc` a reacc type word is a type, the word read again after it.
            K::Name if self.reacc_type_word(0) => true,
            // A type name is followed by the declarator's name, a `*` or a parameter list;
            // a name alone is "not a type" (FTE-21.1).
            K::Name => {
                self.fte_type_name(0)
                    && self
                        .nth(1)
                        .is_some_and(|t| matches!(t.kind, K::Name | K::Star | K::LParen))
            }
            _ => false,
        }
    }

    /// Whether the statement at the current token declares locals (FTEF-16.1): a qualifier,
    /// a C type word, or a name followed by a name, by `*`s and a name, or by a parameter list
    /// and a name. None of these is an expression statement.
    pub(in crate::parser) fn fte_looks_like_local(&self) -> bool {
        let Some(tok) = self.current() else {
            return false;
        };
        if matches!(tok.kind, K::Dot | K::DotDot) {
            return true;
        }
        if tok.kind != K::Name {
            return false;
        }
        // FTEF-20.14: `QCC_PR_ParseStatement` finds a type by its name with `QCC_TypeForName`,
        // then tests its words exactly, with their keywords on.
        if (self.registered_type(0) && !self.at_scope_resolution(1))
            || self.starts_local_statement(0)
        {
            return true;
        }
        if self.c_type_word(0) || self.at_volatile(0) || self.decl_qualifier(0) {
            // FTEF-2.10, FTEF-2.11, FTEF-19.1: a C type word, `volatile` or a qualifier the test
            // does not take, a `__` word among them, is a name there.
            return false;
        }
        if !self.fte_type_name(0) {
            return false;
        }
        let n = self.skip_stars(1);
        match self.nth(n).map(|t| t.kind) {
            // `Type name`, never an expression.
            Some(K::Name) if n == 1 => true,
            // `Type *name` only where a declarator ends, since `a * b` may be a product.
            Some(K::Name) => self
                .nth(n.saturating_add(1))
                .is_some_and(|t| matches!(t.kind, K::Semicolon | K::Eq | K::Comma | K::LBracket)),
            Some(K::LParen) if n == 1 => self.after_parens_is_name(n),
            _ => false,
        }
    }

    /// Whether the parenthesised list starting at token `n` is followed by a name.
    fn after_parens_is_name(&self, n: usize) -> bool {
        self.closing_paren(n, &[K::Semicolon, K::LBrace, K::RBrace], usize::MAX)
            .is_some_and(|close| {
                self.nth(close.saturating_add(1))
                    .is_some_and(|t| t.kind == K::Name)
            })
    }

    /// FTEF-15.9: whether `(name)` starts here with `qcfuncs` on, `name` no type, and what ends a
    /// declarator after it, `;`, `=`, `,` or `[`: after a function type no parameter list, which
    /// would leave the declarator no name, but C's parenthesised name
    /// (`QCC_PR_ParseFunctionType` finds no type, and the C-style branch reads the name with no
    /// `*`). With `qcfuncs` off the list is read as a QC one and the name is missing.
    pub(in crate::parser) fn at_parenthesised_name(&self) -> bool {
        self.at(K::LParen)
            && self.flag_ahead(0, FteFlag::Qcfuncs)
            && self.nth(1).is_some_and(|t| t.kind == K::Name)
            && self.type_word(1).is_none()
            && !self.c_type_word(1)
            && !self.declared_type(1)
            && self.nth(2).is_some_and(|t| t.kind == K::RParen)
            && self
                .nth(3)
                .is_some_and(|t| matches!(t.kind, K::Semicolon | K::Eq | K::Comma | K::LBracket))
    }

    /// Whether a type's parameter list starts here: a `(` that opens no `(*name)` (FTEF-15.3).
    pub(super) fn at_function_params(&self) -> bool {
        self.at(K::LParen) && !self.nth(1).is_some_and(|t| t.kind == K::Star)
    }

    /// Whether the token `n` ahead starts a type that `QCC_PR_ParseType` reads by its keyword
    /// alone (FTEF-9.8): `const`, `volatile`, `accessor`, `class` with `qcfuncs` on, `enum`,
    /// `enumflags`, `union` and `struct`.
    pub(in crate::parser) fn type_form(&self, n: usize) -> bool {
        self.kw(n, Keyword::Const)
            || self.at_volatile(n)
            || self.kw(n, Keyword::Accessor)
            || self.at_class_keyword(n)
            || self.at_tagged_type(n)
    }

    /// Whether a tagged type's keyword is the token `n` ahead, with the keywords in force
    /// (FTEF-20.8): `enum`, `enumflags`, `union` or `struct`.
    pub(super) fn at_tagged_type(&self, n: usize) -> bool {
        self.at_enum_keyword(n) || self.at_struct_keyword(n)
    }

    /// Whether `enum` or `enumflags` is the token `n` ahead, with its keyword (FTEF-20.8).
    pub(in crate::parser) fn at_enum_keyword(&self, n: usize) -> bool {
        self.kw(n, Keyword::Enum) || self.kw(n, Keyword::Enumflags)
    }

    /// Whether `struct` or `union` is the token `n` ahead, with its keyword (FTEF-20.8).
    pub(in crate::parser) fn at_struct_keyword(&self, n: usize) -> bool {
        self.kw(n, Keyword::Union) || self.kw(n, Keyword::Struct)
    }

    /// Whether a keyword that starts a file-level construct of the full dialect is here:
    /// `typedef`, `class`, `accessor`, `enum`, `enumflags`, `struct` or `union` (FTEF-18.27).
    pub(in crate::parser) fn at_fte_construct(&self) -> bool {
        const CONSTRUCTS: [Keyword; 7] = [
            Keyword::Typedef,
            Keyword::Class,
            Keyword::Accessor,
            Keyword::Enum,
            Keyword::Enumflags,
            Keyword::Struct,
            Keyword::Union,
        ];
        self.current().is_some_and(|t| {
            t.kind == K::Name && CONSTRUCTS.iter().any(|keyword| t.text == keyword.word())
        })
    }

    /// Whether an `enum` or `enumflags` with its body starts here (FTE-15, FTEF-8): the keyword
    /// and `{`, `:`, `class`, or a name and `{` or `:`. `enum Name x` names the enum as a type.
    pub(in crate::parser) fn at_enum_body(&self) -> bool {
        if !self.at_enum_keyword(0) {
            return false;
        }
        match self.nth(1).map(|t| t.kind) {
            Some(K::LBrace | K::Colon) => true,
            Some(K::Name) => {
                // `strictenum = QCC_PR_CheckName("class");`
                self.names(1, "class")
                    || self
                        .nth(2)
                        .is_some_and(|t| matches!(t.kind, K::LBrace | K::Colon))
            }
            _ => false,
        }
    }

    /// Whether `class` is the token `n` ahead, with its keyword, and `qcfuncs` on at it
    /// (`if (flag_qcfuncs && QCC_PR_CheckKeyword (keyword_class, "class"))`, FTEF-20.8).
    pub(super) fn at_class_keyword(&self, n: usize) -> bool {
        self.kw(n, Keyword::Class)
            && self
                .nth(n)
                .is_some_and(|t| self.lexed_with(t.span.start, LexFlag::QcFuncs))
    }

    /// Whether an accessor starts here, after any declaration qualifiers (FTEF-10.1).
    pub(in crate::parser) fn at_accessor(&self) -> bool {
        let mut n = 0_usize;
        while self.decl_qualifier(n) {
            n = n.saturating_add(1);
        }
        self.kw(n, Keyword::Accessor)
    }

    /// Whether a class starts here, after any declaration qualifiers (FTEF-9.1).
    pub(in crate::parser) fn at_class(&self) -> bool {
        let mut n = 0_usize;
        while self.decl_qualifier(n) {
            n = n.saturating_add(1);
        }
        self.at_class_keyword(n)
    }

    /// Whether the `(` here opens a cast (FTEF-16.2): a type word, a `.` or a C type word
    /// follows; or a name that is a type, registered or declared so far, with `*`s or a
    /// parameter list and then `)`, or alone in parentheses, followed by a token that starts a
    /// term. `QCC_PR_ParseType` takes only a type, so `(gf0) & 3` with a variable `gf0` is a
    /// parenthesised operand of `&`, not a cast of an address.
    pub(in crate::parser) fn fte_at_cast(&self) -> bool {
        let Some(first) = self.nth(1) else {
            return false;
        };
        if matches!(first.kind, K::Dot | K::DotDot) {
            return true;
        }
        if first.kind != K::Name {
            return false;
        }
        if self.type_word(1).is_some() || self.c_type_word(1) || self.type_form(1) {
            return true;
        }
        if !self.registered_type(1) {
            return false;
        }
        let n = self.skip_stars(2);
        if n > 2 {
            return self.nth(n).is_some_and(|t| t.kind == K::RParen)
                && self.starts_term(n.saturating_add(1));
        }
        match self.nth(2).map(|t| t.kind) {
            Some(K::RParen) => self.starts_term(3),
            // `(Type(params))`: a function type, whose list starts with a parameter (a type
            // word, `...`, `)` or a name followed by a name or `*`), closed after its list. A
            // call in parentheses, `(visible(head))`, has an expression there.
            Some(K::LParen) if self.starts_param(3) => self
                .closing_paren(2, &[K::Semicolon, K::LBrace], usize::MAX)
                .is_some_and(|list| {
                    let close = list.saturating_add(1);
                    self.nth(close).is_some_and(|t| t.kind == K::RParen)
                        && self.starts_term(close.saturating_add(1))
                }),
            _ => false,
        }
    }

    /// Whether the token `n` ahead can start a term, as the operand of a cast does.
    fn starts_term(&self, n: usize) -> bool {
        self.nth(n).is_some_and(|t| {
            matches!(
                t.kind,
                K::Name
                    | K::FloatLit
                    | K::VectorLit
                    | K::StringLit
                    | K::FrameRef
                    | K::LParen
                    | K::Not
                    | K::Tilde
                    | K::LBracket
                    | K::Amp
                    | K::ColonColon
            )
        })
    }

    /// FTEF-18.44: whether the token `n` ahead is a `...` that opens a field of a field of a
    /// field type, a type and no `(` after it: `QCC_PR_ParseType` reads `...float` so.
    pub(in crate::parser) fn at_field_ellipsis(&self, n: usize) -> bool {
        let next = n.saturating_add(1);
        self.fteqcc()
            && self.nth(n).is_some_and(|t| t.kind == K::Ellipsis)
            && self.nth(next).is_some_and(|t| match t.kind {
                K::Dot | K::DotDot | K::Ellipsis => true,
                K::Name => {
                    self.type_word(next).is_some()
                        || self.c_type_word(next)
                        || self.declared_type(next)
                }
                _ => false,
            })
    }

    /// Whether `until` starts here, with its keyword (FTEF-18.31, FTEF-20.5): by default only
    /// `__until`, the keyword being on only for the Hexen II targets, so `until (e)` is a call.
    pub(in crate::parser) fn at_until(&self) -> bool {
        self.kw(0, Keyword::Until)
    }

    /// Whether a C label starts here: a name with its `:` right after it (FTEF-18.23), as
    /// `if (pr_token_type == tt_name && pr_file_p[0] == ':' && pr_file_p[1] != ':')` reads.
    pub(in crate::parser) fn at_c_label(&self) -> bool {
        let (Some(name), Some(colon)) = (self.current(), self.nth(1)) else {
            return false;
        };
        name.kind == K::Name && colon.kind == K::Colon && colon.span.start == name.span.end
    }
}
