// SPDX-License-Identifier: GPL-3.0-or-later

//! Operands: casts, vectors, `sizeof` and names with a scope.

use qc_lexer::Code;

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;
use crate::parser::precedence::UNARY_PRIORITY;

impl Parser<'_> {
    /// `(type) e`, its operand at `UNARY_PRIORITY`, or `(type){ ... }` (FTEF-16.2).
    pub(in crate::parser) fn fte_cast(&mut self) {
        self.start_node(K::CastExpr);
        self.bump();
        self.fte_type();
        self.expect(K::RParen, ")");
        if self.at(K::LBrace) {
            self.aggregate_init();
        } else {
            self.operand(UNARY_PRIORITY, false);
        }
    }

    /// `[x, y, z]`: a vector of one to three expressions, the rest 0 (FTEF-16.3); under `acc`
    /// three terms, each `,` after the first two optional, `[1 2 3]` (FTEF-35.9).
    pub(in crate::parser) fn vector_expr(&mut self) {
        self.start_node(K::VectorExpr);
        let acc = self.acc_at(0);
        self.bump();
        if acc {
            for component in 0..3 {
                self.term();
                if component < 2 && self.at(K::Comma) {
                    self.bump();
                }
            }
            self.expect(K::RBracket, "]");
            return;
        }
        for component in 0..3 {
            if component > 0 {
                if !self.at(K::Comma) {
                    break;
                }
                self.bump();
            }
            self.expression();
        }
        self.expect(K::RBracket, "]");
    }

    /// `sizeof` and a type or an expression, with or without parentheses (FTEF-18.12):
    /// `QCC_PR_RefTerm` reads `pbool bracket = QCC_PR_CheckToken("(");`, then a type when one
    /// follows, else `QCC_PR_RefExpression(&refbuf, TOP_PRIORITY, 0)`, then the `)`.
    pub(in crate::parser) fn sizeof_expr(&mut self) {
        self.start_node(K::SizeofExpr);
        self.bump_as(K::SizeofKw);
        let bracket = self.at(K::LParen);
        if bracket {
            self.bump();
        }
        if self.sizeof_type_follows(bracket) {
            self.fte_type();
        } else {
            self.sequence();
        }
        if bracket {
            self.expect(K::RParen, ")");
        }
    }

    /// Whether a type follows `sizeof` (FTEF-18.12): a type word, a C type word, a field
    /// type, a tagged type, or, inside parentheses, a name and `*`s before the `)`. FTEQCC
    /// knows its type names; a lone name here is read as a value, which a type's name also is
    /// (FTEF-17.1).
    fn sizeof_type_follows(&self, bracket: bool) -> bool {
        let Some(tok) = self.current() else {
            return false;
        };
        match tok.kind {
            K::Dot | K::DotDot => true,
            K::Name => {
                if self.registered_type(0) || self.c_type_word(0) || self.type_form(0) {
                    return true;
                }
                if !bracket || !self.fte_type_name(0) {
                    return false;
                }
                let n = self.skip_stars(1);
                n > 1 && self.nth(n).is_some_and(|t| t.kind == K::RParen)
            }
            _ => false,
        }
    }

    /// A name, and `::` and a member name after it (FTEF-16.4).
    pub(in crate::parser) fn scoped_name(&mut self, long: bool) {
        self.start_node(K::NameRef);
        if long {
            self.error(Code::E0202, "name too long");
        }
        self.bump();
        while self.at(K::ColonColon) && self.nth(1).is_some_and(|t| t.kind == K::Name) {
            self.bump();
            if self.current().is_some_and(|t| self.too_long(&t.text)) {
                self.error(Code::E0202, "name too long");
            }
            self.bump();
        }
    }
}
