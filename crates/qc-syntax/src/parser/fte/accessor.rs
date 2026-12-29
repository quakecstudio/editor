// SPDX-License-Identifier: GPL-3.0-or-later

//! Accessors: types whose fields are read and written by functions.

use qc_lexer::Code;
use qc_preproc::Enabled;

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;
use crate::parser::file::Site;
use crate::parser::recover::Scope;
use crate::parser::statement::BlockKind;

/// What an accessor member is read in (FTEF-20.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Member {
    /// A class body, whose words `QCC_PR_CheckKeyword(1, ...)` reads.
    Class,
    /// An accessor's body, whose words `QCC_PR_CheckName` reads.
    Accessor,
}

impl Parser<'_> {
    /// `accessor Name [: Base] [{ members }]` and the declarators after it (FTEF-10.1): the
    /// qualifiers, `QCC_PR_ParseType`'s accessor, and the declarators that follow any type.
    pub(in crate::parser) fn accessor_decl(&mut self) {
        self.start_node(K::AccessorDecl);
        self.fte_qualifiers();
        self.accessor_type();
        let shape = self.type_decl_tail();
        self.declarators(shape, Site::File);
        self.finish_node();
    }

    /// `accessor Name [: Base] [{ members }]` (`QCC_PR_ParseType`, FTEF-10.1).
    pub(super) fn accessor_type(&mut self) {
        self.bump_as(K::AccessorKw);
        let declared = self.found();
        if self.name() {
            self.declare_type(declared);
        }
        if self.at(K::Colon) {
            self.bump();
            self.fte_type();
        }
        if self.at(K::LBrace) {
            self.bump();
            // FTEF-18.27: an accessor that lost its `}` ends at the next declaration line.
            while !self.at(K::RBrace) && self.current().is_some() && !self.lost_brace() {
                let before = self.pos;
                self.outermost_item(|parser| parser.accessor_member(Member::Accessor));
                if self.at(K::Comma) || self.at(K::Semicolon) {
                    self.bump();
                }
                if self.pos == before {
                    self.bump_error();
                }
            }
            self.expect(K::RBrace, "}");
        }
    }

    /// One accessor member (`QCC_PR_ParseAccessorMember`, FTEF-10.2): `[inline] get|set`, a
    /// type, an optional name, an optional `[IndexType [name]]`, and `= function` or
    /// `= { body }`. In a class its words are `QCC_PR_CheckKeyword(1, ...)`'s, in an accessor
    /// `QCC_PR_CheckName`'s (FTEF-20.11).
    pub(super) fn accessor_member(&mut self, member: Member) {
        self.start_node(K::AccessorMember);
        if !self.accessor_member_parts(member) {
            self.recover(Scope::Block);
            self.finish_node();
            return;
        }
        // QCD-1.6: a member its error stopped short is skipped to its end, so the accessor's
        // loop does not read what is left as another member and report it again.
        if self.muted && !self.at(K::RBrace) {
            self.recover(Scope::Block);
        }
        if self.at(K::Semicolon) {
            self.bump();
        }
        self.finish_node();
    }

    /// The words, type, name, index and value of a member. `false` when an error leaves the rest
    /// of the member to be skipped.
    fn accessor_member_parts(&mut self, member: Member) -> bool {
        if !self.get_or_set(member) {
            // FTEF-20.16: an accessor's loop stops at a word that is not `get` or `set`, and
            // `QCC_PR_Expect("}")` then refuses it; a class member's needs one of them.
            match member {
                Member::Accessor => self.expected("}"),
                Member::Class => self.expected("get or set"),
            }
            return false;
        }
        if member == Member::Accessor && !self.at_accessor_member_type() {
            return false;
        }
        // FTEF-10.9: `QCC_PR_ParseAccessorMember` reads a type's name and its `*`s, so a
        // parameter list after it is where the `=` should be.
        let paren = self.nth(1).filter(|t| t.kind == K::LParen).map(|t| t.span);
        let Some(shape) = self.fte_type() else {
            return true;
        };
        if shape.function
            && let Some(span) = paren
        {
            self.error_at(Code::E0204, "expected =, found (", span);
            return false;
        }
        if self.at(K::Name) {
            self.name();
        }
        if self.at(K::LBracket) {
            self.start_node(K::ArraySuffix);
            self.bump();
            if self.fte_type().is_some() && self.at(K::Name) {
                self.name();
            }
            self.expect(K::RBracket, "]");
            self.finish_node();
        }
        if self.expect(K::Eq, "=") {
            self.accessor_value(member);
        }
        true
    }

    /// The words before a member's type. Says whether `get` or `set` was one of them.
    fn get_or_set(&mut self, member: Member) -> bool {
        let word = |parser: &Self, word: &str| match member {
            Member::Class => parser.checks(0, Enabled::Always, word),
            Member::Accessor => parser.names(0, word),
        };
        let get_set = |parser: &Self| word(parser, "get") || word(parser, "set");
        let mut found = false;
        match member {
            Member::Class => {
                while self.member_qualifier(0) || get_set(self) {
                    found |= get_set(self);
                    self.bump();
                }
            }
            Member::Accessor => {
                if word(self, "inline") {
                    self.bump();
                }
                if get_set(self) {
                    found = true;
                    self.bump();
                }
            }
        }
        found
    }

    /// Whether an accessor's member goes on with its type, reporting it when not. FTEF-10.13:
    /// `QCC_PR_ParseAccessorMember` in the accessor's loop takes a `&` or a `*`, then one name
    /// `QCC_TypeForName` finds, "Invalid type: NAME" for any other.
    fn at_accessor_member_type(&mut self) -> bool {
        if self.at(K::Amp) || self.at(K::Star) {
            self.bump();
        }
        if !self.at(K::Name) {
            self.not_a_name();
            return false;
        }
        if !self.registered_type(0) {
            let message = format!("Invalid type: {}", self.found());
            self.error(Code::E0203, message);
            return false;
        }
        true
    }

    /// What a member is given after its `=`. FTEF-10.11: `QCC_PR_Expect("=")`, then a body or a
    /// function's name. FTEF-10.13: in an accessor the name is `QCC_PR_ParseName`'s alone, and any
    /// other token starts the body, `QCC_PR_ParseImmediateStatements`'s, which expects its `{`.
    fn accessor_value(&mut self, member: Member) {
        if self.at(K::LBrace) {
            self.start_node(K::FunctionBody);
            self.block(BlockKind::FunctionBody);
            self.finish_node();
        } else if member == Member::Class {
            self.expression();
        } else if self.at(K::Name) {
            self.expr(0);
        } else {
            self.expected("{");
        }
    }
}
