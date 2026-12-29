// SPDX-License-Identifier: GPL-3.0-or-later

//! `struct`, `union` and `enum`.

use qc_lexer::{Code, Dialect};
use qc_preproc::{Enabled, Keyword};

use super::Parser;
use super::file::Site;
use super::recover::Scope;
use crate::kind::SyntaxKind as K;

impl Parser<'_> {
    /// `QCC_PR_ParseStruct` (FTE-14.1, FTEF-6): `struct` or `union`, then `{` for an anonymous
    /// one, or a tag, a parent after `:` for a struct (which needs the body), and the body, or
    /// nothing after a tag, which names the type (FTEF-6.1, FTEF-6.8). The members are read as
    /// `QCC_PR_ParseStruct`'s loop reads them (FTEF-6.7).
    pub(super) fn struct_type(&mut self) {
        self.start_node(K::StructType);
        let union = self.kw(0, Keyword::Union);
        self.bump_as(if union { K::UnionKw } else { K::StructKw });
        if self.at(K::LBrace) {
            self.bump();
            self.struct_members(if union { "union" } else { "struct" }, "");
            self.finish_node();
            return;
        }
        // `char *tname = QCC_PR_ParseName();`
        let tag = self.found();
        if !self.name() {
            self.finish_node();
            return;
        }
        self.declare_type(tag.clone());
        let mut parent = false;
        if !union && self.at(K::Colon) {
            // FTEF-6.3: `struct Child : Parent`; a union takes no parent.
            self.bump();
            parent = true;
            if !self.name() {
                self.finish_node();
                return;
            }
        }
        // `if (parenttype) QCC_PR_Expect("{"); else if (!QCC_PR_CheckToken("{")) return newt;`
        let opened = if parent {
            self.expect(K::LBrace, "{")
        } else if self.at(K::LBrace) {
            self.bump();
            true
        } else {
            false
        };
        if opened {
            self.struct_members(if union { "union" } else { "struct" }, &tag);
        }
        self.finish_node();
    }

    /// The members of a struct's body, up to and including its `}` (FTEF-6.7).
    fn struct_members(&mut self, kind: &str, tag: &str) {
        // `newparm`: whether a member's type is open for a `,`, until its `;`.
        let mut open = false;
        // `numparms`: the members counted, which a `static` one is not (FTEF-6.7).
        let mut members = 0_usize;
        let mut statics = false;
        loop {
            if self.current().is_none() {
                self.expected("}");
                return;
            }
            if self.at(K::RBrace) {
                if open {
                    // FTEF-6.7: `if (newparm) QCC_PR_ParseError(..., "missing semi-colon");`.
                    self.error(Code::E0204, "missing semi-colon");
                }
                if members == 0 {
                    let name = if tag.is_empty() {
                        format!("<{kind}>")
                    } else {
                        tag.to_owned()
                    };
                    self.error(Code::E0243, format!("{kind} {name} has no members"));
                }
                self.bump();
                return;
            }
            if self.lost_brace() {
                // FTEF-18.27: a struct that lost its `}` ends at the next declaration line.
                self.expect(K::RBrace, "}");
                return;
            }
            if self.at(K::Semicolon) {
                self.bump();
                open = false;
                continue;
            }
            let before = self.pos;
            if self.at(K::Comma) {
                if !open {
                    self.error(Code::E0201, "element missing type");
                    self.bump_error();
                    return;
                }
                if self.after_bitfield {
                    // A bitfield's type is `bitfld` and no `,` goes on with it (FTEF-6.9).
                    self.error(Code::E0204, "expected ;");
                }
                self.start_node(K::StructField);
                self.bump();
                self.struct_declarator();
                self.finish_node();
                members = members.saturating_add(usize::from(!statics));
            } else {
                if open {
                    // "missing semi-colon" (FTEF-6.7): the member is read on (QCD-1.4).
                    self.error(Code::E0204, "missing semi-colon");
                    open = false;
                }
                if self.member_label() {
                    continue;
                }
                self.after_bitfield = false;
                self.start_node(K::StructField);
                (open, statics) = self.struct_member();
                self.finish_node();
                members = members.saturating_add(usize::from(open && !statics));
            }
            if self.pos == before {
                self.bump_error();
                return;
            }
        }
    }

    /// `public:`, `private:` and `protected:` in a struct, `QCC_PR_CheckKeyword(1, ...)` and
    /// `QCC_PR_Expect(":")` (FTEF-6.7). Whether it read one.
    fn member_label(&mut self) -> bool {
        if !["public", "private", "protected"]
            .iter()
            .any(|word| self.checks(0, Enabled::Always, word))
        {
            return false;
        }
        self.start_node(K::AccessLabel);
        self.bump();
        self.expect(K::Colon, ":");
        self.finish_node();
        true
    }

    /// One new type of a struct's body and its first declarator: `static` or `virtual`, then
    /// `QCC_PR_ParseType(false, false, true)`, the `*`s, and a name, `(name)` or nothing before
    /// the `;` (FTEF-6.7). Whether a `,` may continue it.
    fn struct_member(&mut self) -> (bool, bool) {
        let mut statics = false;
        self.member_global = false;
        while ["static", "virtual"]
            .iter()
            .any(|word| self.checks(0, Enabled::Always, word))
        {
            statics |= self.checks(0, Enabled::Always, "static");
            self.member_global = true;
            self.start_node(K::Qualifier);
            self.bump();
            self.finish_node();
        }
        let Some(ty) = self.fte_member_type() else {
            self.recover(Scope::Block);
            return (false, statics);
        };
        self.member_function = ty.function;
        if ty.qcfuncs && self.at(K::LParen) && self.nth(1).is_some_and(|t| t.kind == K::Star) {
            // `ParseType` with `qcfuncs` took the `(`, and `ParseFunctionType` found a `*`.
            self.error(Code::E0204, "expected function arg list");
            self.recover(Scope::Block);
            return (false, statics);
        }
        self.struct_declarator();
        (true, statics)
    }

    /// What follows a struct member's type, or a `,`: `*`s, then a name, `(*name)` or nothing,
    /// array suffixes, a parameter list and a bitfield width (FTEF-6.4, FTEF-6.7).
    fn struct_declarator(&mut self) {
        while self.at(K::Star) {
            self.bump();
        }
        if self.at(K::Semicolon) {
            // An anonymous member: a struct or union, or a member with no name.
            return;
        }
        if self.at(K::LParen) {
            self.bump();
            if self.at(K::Star) {
                self.bump();
            }
            self.name();
            self.expect(K::RParen, ")");
        } else {
            self.name();
        }
        while self.at(K::LBracket) {
            if self.nth(1).is_some_and(|t| t.kind == K::RBracket) {
                // `QCC_PR_IntConstExpr()` reads the size, which `]` is none of.
                let message = self.not_a_name_message("]");
                self.error(Code::E0201, message);
            }
            self.array_suffix();
        }
        let mut function = self.member_function;
        if self.at(K::LParen) {
            // FTEF-6.4: a member of function type, `float Get(int);`.
            if self.at_function_list() {
                self.fte_param_list();
                function = true;
            } else {
                self.error(Code::E0204, "expected function arg list");
            }
        }
        if self.at(K::Colon) {
            // FTEF-6.4: a bitfield `int name : bits;`.
            self.bump();
            self.expression();
            self.after_bitfield = true;
        }
        if self.member_global {
            // A `static` or `virtual` member is a global of the struct's, `Struct::member`:
            // `if (QCC_PR_CheckToken("=") || (type->type == ev_function &&
            // QCC_PR_PeekToken("{"))) ... QCC_PR_ParseInitializerDef(d, 0);`, a body or a value.
            if self.at(K::Eq) {
                self.bump();
                if function && (self.at(K::LBrace) || self.at(K::LBracket)) {
                    self.function_body();
                } else {
                    self.expression();
                }
            } else if function && self.at(K::LBrace) {
                self.function_body();
            }
        } else if self.at(K::Eq) {
            // `defaultval = QCC_PR_ParseDefaultInitialiser (type); QCC_PR_ParseWarning
            // (ERR_INTERNAL, "TODO: pre-initialised struct members are not implemented yet");`,
            // an error.
            self.bump();
            self.expression();
            self.error(
                Code::E0204,
                "TODO: pre-initialised struct members are not implemented yet",
            );
        }
    }

    /// `enum [class] [Name] [: type] { A, B = n, ... };` (FTE-15.1, FTE-15.2, FTE-15.4). The
    /// `class` and the `: type` are accepted and otherwise ignored for a version 6 target;
    /// the name is a type name (FTE-15.4).
    pub(super) fn enum_decl(&mut self) {
        self.start_node(K::EnumDecl);
        self.enum_head_and_body();
        // FTEF-8.5: `enum E { A } x;` declares a variable of the enum, as any type is followed
        // by declarators (FTEF-15.6).
        let shape = self.type_decl_tail();
        self.declarators(shape, Site::File);
        self.finish_node();
    }

    /// `enum [class] [Name] [: type] { ... }` as the type of a `typedef` (FTEF-7.1), in an
    /// `EnumDecl` node.
    pub(super) fn enum_body(&mut self) {
        self.start_node(K::EnumDecl);
        self.enum_head_and_body();
        self.finish_node();
    }

    /// The keyword, name, base type and enumerators of an `enum` or `enumflags`.
    fn enum_head_and_body(&mut self) {
        self.bump_as(K::EnumKw);
        // `strictenum = QCC_PR_CheckName("class");`
        let strict = self.names(0, "class");
        if strict {
            self.bump();
        }
        // FTEF-8.7: `type = QCC_PR_ParseType(false, true, false); //legacy behaviour` reads a
        // keyword that starts a type, another enum, a struct, a union or an accessor, as the
        // enum's base type.
        let keyword_type =
            self.at_enum_keyword(0) || self.at_struct_keyword(0) || self.kw(0, Keyword::Accessor);
        if keyword_type {
            self.fte_type();
        } else if self.at(K::Name) {
            self.declare_type(self.found());
            self.bump();
        }
        if self.at(K::Colon) {
            // `: int` or another underlying type, accepted and ignored (FTE-15.2).
            self.bump();
            self.fte_type();
        } else if strict && !self.expect(K::Colon, ":") {
            // `else if (strictenum) QCC_PR_Expect(":");` (FTEF-8.5)
            return;
        }
        if self.expect(K::LBrace, "{") {
            // GMQ-31.1: GMQCC's `parse_enum` allows an empty enum.
            if self.dialect == Dialect::Gmqcc && self.at(K::RBrace) {
                self.bump();
                return;
            }
            // `while(1) { name = QCC_PR_ParseName(); ...; if (QCC_PR_CheckToken("}")) break;
            // QCC_PR_Expect(","); if (QCC_PR_CheckToken("}")) break; }`: at least one name, and
            // a `,` may end the list (FTEF-19.37).
            loop {
                self.start_node(K::Enumerator);
                // FTEF-20.4: `QCC_PR_ParseEnum` makes each name with `QCC_PR_DummyDef`.
                let name = self.found();
                let named = self.name();
                if named {
                    self.define(&name, false);
                }
                if named && self.at(K::Eq) {
                    self.bump();
                    self.expression();
                }
                self.finish_node();
                if !named {
                    return;
                }
                if self.at(K::RBrace) {
                    self.bump();
                    return;
                }
                if !self.expect(K::Comma, ",") {
                    return;
                }
                if self.at(K::RBrace) {
                    self.bump();
                    return;
                }
            }
        }
    }
}
