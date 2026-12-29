// SPDX-License-Identifier: GPL-3.0-or-later

//! The parameters of a function type.

use qc_lexer::{Code, Span};
use qc_preproc::{Enabled, FteFlag, Keyword};

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;

/// Most parameters an FTEQCC function type may have: `MAX_PARMS+MAX_EXTRA_PARMS` in
/// `QCC_PR_ParseFunctionType` ("Too many parameters. Sorry. (limit is %i)"), 8 and 128
/// (FTEF-15.4).
pub(super) const FTE_MAX_PARMS: usize = 136;

impl Parser<'_> {
    /// Whether the token `n` ahead is a parameter qualifier of `QCC_PR_ParseFunctionType`
    /// (FTEF-15.3, FTEF-20.10): `optional` with its keyword, and `inout`, `out` and `in` with
    /// `keyword_inout`.
    fn param_qualifier(&self, n: usize) -> bool {
        self.kw(n, Keyword::Optional)
            || ["inout", "out", "in"]
                .iter()
                .any(|word| self.checks(n, Enabled::By(Keyword::Inout), word))
    }

    /// `QCC_PR_ParseFunctionType` (FTEF-15.3, FTEF-15.4): `( )`, or parameters separated by
    /// `,`, each with its qualifiers, a type, an optional name or `(*name)(params)`, array
    /// suffixes and a default value, and a `...` that ends the list, optionally with a count
    /// name.
    /// The names it gives its parameters are the ones a body after it defines (FTEF-20.4).
    pub(in crate::parser) fn fte_param_list(&mut self) {
        self.start_node(K::ParamList);
        let start = self.current_span().start;
        self.bump();
        let mut names = Vec::new();
        if self.at(K::RParen) {
            self.bump();
            self.finish_node();
            self.params = names;
            return;
        }
        let mut count = 0_usize;
        loop {
            // FTEF-18.44: `...T name`, a parameter of a field of a field of a field type, where
            // `QCC_PR_ParseType` reads a type after the `...`.
            if self.at(K::Ellipsis) && !self.at_field_ellipsis(0) {
                self.bump();
                if self.at(K::Name) {
                    // `...count`: the name of the argument count (FTEF-15.3).
                    self.bump();
                }
                break;
            }
            let before = self.pos;
            names.extend(self.fte_param(count == 0));
            count = count.saturating_add(1);
            if self.pos == before {
                self.bump_error();
            }
            if !self.at(K::Comma) {
                break;
            }
            self.bump();
        }
        let closed = self.expect(K::RParen, ")");
        if closed && count > FTE_MAX_PARMS {
            let span = Span::new(start, self.last_end);
            self.error_at(Code::E0505, "too many parameters", span);
        }
        self.finish_node();
        self.params = names;
    }

    /// One parameter of [`Parser::fte_param_list`], the list's first when `first` says: its
    /// name, if it has one, and whether its type is a function's.
    fn fte_param(&mut self, first: bool) -> Option<(String, bool)> {
        self.start_node(K::Param);
        let mut qualified = false;
        while self.param_qualifier(0) {
            qualified = true;
            self.start_node(K::Qualifier);
            self.bump();
            self.finish_node();
        }
        // FTEF-21.8: with `qcfuncs` off a first parameter that is no type is an `int` named by
        // its word (`maybename`, `if (!flag_qcfuncs) t = type_integer;`). A lone name is read
        // so; one a typedef names is not told apart.
        let lone_name = first
            && !qualified
            && !self.flag_ahead(0, FteFlag::Qcfuncs)
            && self
                .current()
                .is_some_and(|t| t.kind == K::Name && self.type_word(0).is_none())
            && !self.c_type_word(0)
            && !self.at_tagged_type(0)
            && self
                .nth(1)
                .is_some_and(|t| matches!(t.kind, K::RParen | K::Comma));
        if lone_name {
            let name = self.found();
            self.name();
            self.finish_node();
            return Some((name, false));
        }
        let Some(ty) = self.fte_type() else {
            self.skip_param();
            self.finish_node();
            return None;
        };
        // `void() *a`: `QCC_PR_ParseFunctionType` reads `*`s after a parameter's type, a
        // function type's included (FTEF-15.3).
        while ty.function && self.at(K::Star) {
            self.bump();
        }
        let mut named = None;
        if self.at(K::Amp) {
            // `type &name`: an out parameter, C++'s spelling (FTEF-15.3).
            self.bump();
        }
        if self.at(K::Ellipsis) {
            // `type ...`: the variadic arguments are of this type, and the name after them, if
            // any, is the argument count's (FTEF-15.3), `string...count`.
            self.bump();
            self.finish_node();
            if self.at(K::Name) {
                self.bump();
            }
            return None;
        }
        if self.at(K::LParen) && self.nth(1).is_some_and(|t| t.kind == K::Star) {
            // `(*name)(params)`: a function-pointer parameter.
            self.bump();
            self.bump();
            let name = self.found();
            if self.name() {
                named = Some((name, true));
            }
            if self.at(K::LBracket) {
                self.array_suffix();
            }
            self.expect(K::RParen, ")");
            if self.at(K::LParen) {
                self.fte_param_list();
            }
        } else if self.at(K::Name) {
            let name = self.found();
            if self.name() {
                named = Some((name, ty.function));
            }
        }
        while self.at(K::LBracket) {
            self.array_suffix();
        }
        if self.at(K::Eq) {
            self.start_node(K::DefaultValue);
            self.bump();
            self.expression();
            self.finish_node();
        }
        self.finish_node();
        named
    }

    /// Whether the token `n` ahead can start a parameter list's contents.
    pub(super) fn starts_param(&self, n: usize) -> bool {
        let Some(t) = self.nth(n) else {
            return false;
        };
        match t.kind {
            K::RParen | K::Ellipsis | K::Dot | K::DotDot => true,
            K::Name => {
                self.type_word(n).is_some()
                    || self.c_type_word(n)
                    || self.param_qualifier(n)
                    || self
                        .nth(n.saturating_add(1))
                        .is_some_and(|t| matches!(t.kind, K::Name | K::Star))
            }
            _ => false,
        }
    }
}
