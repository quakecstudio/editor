// SPDX-License-Identifier: GPL-3.0-or-later

//! Classes and structs, and their members.

use super::accessor::Member;
use qc_lexer::Code;
use qc_preproc::{Enabled, Keyword};

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;
use crate::parser::file::Site;
use crate::parser::recover::Scope;

/// The class member qualifiers of `QCC_PR_ParseEntClass` (FTEF-9.2, FTEF-9.3), each read with
/// `QCC_PR_CheckKeyword(1, ...)` (FTEF-20.11).
const MEMBER_QUALIFIERS: [&str; 8] = [
    "nonvirtual",
    "virtual",
    "static",
    "const",
    "var",
    "ignore",
    "strip",
    "inline",
];

impl Parser<'_> {
    /// Whether the token `n` ahead is a class member qualifier (FTEF-20.11).
    pub(super) fn member_qualifier(&self, n: usize) -> bool {
        MEMBER_QUALIFIERS
            .iter()
            .any(|word| self.checks(n, Enabled::Always, word))
    }

    /// `class Name [: Parent] { members }` or `class Name` as a definition's type: the qualifiers,
    /// `QCC_PR_ParseEntClass`'s type, and the declarators that follow it as they follow any type
    /// (FTEF-9.1, FTEF-9.8).
    pub(in crate::parser) fn class_decl(&mut self) {
        self.start_node(K::ClassDecl);
        // `static class ...`: `QCC_PR_ParseDefs` reads the qualifiers, then the class as the
        // declaration's type.
        self.fte_qualifiers();
        self.class_type();
        let shape = self.type_decl_tail();
        self.declarators(shape, Site::File);
        self.finish_node();
    }

    /// `QCC_PR_ParseEntClass` (FTEF-9.1): `class`, a name, a parent after `:`, which needs the
    /// body, and the body, or nothing after a name, which names the class (FTEF-9.8).
    pub(super) fn class_type(&mut self) {
        self.bump_as(K::ClassKw);
        let declared = self.found();
        if !self.name() {
            return;
        }
        self.declare_type(declared.clone());
        // The class being read around this one comes back once its body is read.
        let outer = self.class_name.replace(declared);
        self.class_body();
        self.class_name = outer;
    }

    /// The rest of a class after its name: a parent, which needs the body, and the body.
    fn class_body(&mut self) {
        let mut parent = false;
        if self.at(K::Colon) {
            self.bump();
            parent = true;
            if !self.name() {
                return;
            }
        }
        let opened = if parent {
            self.expect(K::LBrace, "{")
        } else if self.at(K::LBrace) {
            self.bump();
            true
        } else {
            false
        };
        if !opened {
            return;
        }
        if self.bodies > 0 {
            // `if (pr_scope) QCC_PR_ParseError(ERR_REDECLARATION, "Declaration of class %s%s%s
            // within function", ...)`
            self.error(Code::E0253, "Declaration of class within function");
        }
        if self.at(K::Comma) {
            // `if (QCC_PR_CheckToken(",")) QCC_PR_ParseError(ERR_NOTANAME, "member missing name");`
            self.error(Code::E0201, "member missing name");
        }
        while !self.at(K::RBrace) && self.current().is_some() {
            if self.lost_brace() {
                // FTEF-18.27: a class that lost its `}` ends at the next declaration line.
                break;
            }
            let before = self.pos;
            self.outermost_item(Self::class_member);
            if self.pos == before {
                self.bump_error();
            }
        }
        self.expect(K::RBrace, "}");
    }

    /// One member of a class body (FTEF-9.2 to FTEF-9.4, FTEF-10.3): an access or default
    /// label, a `get`/`set` accessor member, or qualifiers and a declaration of fields or
    /// member functions, which may have bodies.
    fn class_member(&mut self) {
        // FTEF-9.9: `public` and `private` take a `:` (`QCC_PR_Expect(":")`), `protected` two;
        // `virtual` and `nonvirtual` are a label only when a `:` follows. The member follows its
        // labels, which `QCC_PR_ParseEntClass`'s loop of keywords keeps reading.
        let mut labels = 0_usize;
        loop {
            let labelled = |parser: &Self, word: &str| parser.checks(0, Enabled::Always, word);
            let colons = if labelled(self, "public") || labelled(self, "private") {
                1_usize
            } else if labelled(self, "protected") {
                2
            } else if (labelled(self, "virtual") || labelled(self, "nonvirtual"))
                && self.nth(1).is_some_and(|t| t.kind == K::Colon)
            {
                1
            } else {
                break;
            };
            self.start_node(K::AccessLabel);
            self.bump();
            for _ in 0..colons {
                self.expect(K::Colon, ":");
            }
            self.finish_node();
            labels = labels.saturating_add(1);
        }
        if labels > 0 && self.at(K::RBrace) {
            let message = format!("\"{}\" is not a type", self.found());
            self.error(Code::E0203, message);
            return;
        }
        // FTEF-10.10: `get` and `set` are among the qualifiers `QCC_PR_ParseEntClass` reads in any
        // order, and either makes the member an accessor's.
        let get_set =
            |n| self.checks(n, Enabled::Always, "get") || self.checks(n, Enabled::Always, "set");
        let mut ahead = 0_usize;
        let mut accessor = false;
        while self.member_qualifier(ahead) || get_set(ahead) {
            accessor |= get_set(ahead);
            ahead = ahead.saturating_add(1);
        }
        if accessor {
            self.accessor_member(Member::Class);
            return;
        }
        self.start_node(K::Declaration);
        while self.member_qualifier(0) {
            self.start_node(K::Qualifier);
            match self.current().map(|t| t.text.clone()).as_deref() {
                Some("const") => self.bump_as(K::ConstKw),
                Some("var") => self.bump_as(K::VarKw),
                _ => self.bump(),
            }
            self.finish_node();
        }
        // `struct float` is `float`, the type the name finds (FTEF-6.8), no struct.
        let struct_keyword =
            self.at_struct_keyword(0) && !(self.type_word(1).is_some() || self.c_type_word(1));
        // FTEF-10.6: an accessor declared with its base where a member's type stands ends
        // FTEQCC; the member is refused here.
        let accessor_based =
            self.kw(0, Keyword::Accessor) && self.nth(2).is_some_and(|t| t.kind == K::Colon);
        let head = self.found();
        let accessor = self.nth(1).map_or_default(|t| t.text.clone());
        let ty = self.fte_type();
        if accessor_based {
            let class = self.class_name.clone().unwrap_or_default();
            let message = format!("Accessor {accessor} declared with its base in class {class}");
            self.error(Code::E0258, message);
        }
        if struct_keyword && !self.type_derived {
            // `if (basetype->type == ev_struct || basetype->type == ev_union)
            // QCC_PR_ParseError(ERR_INTERNAL, "Struct or union in class %s", classname);`; a
            // pointer to one is a pointer.
            self.error(Code::E0254, "Struct or union in class");
        }
        match ty {
            // `Name(void);`: a constructor with no return type (FTEF-9.4).
            Some(ty) if ty.function && self.at(K::Semicolon) => {
                // `!strcmp(parmname, classname)`: the constructor's name is the class's, exactly,
                // under `-Fcaseinsens` too.
                if self.class_name.as_deref() != Some(head.as_str()) {
                    let message = format!("\"{head}\" is not a type");
                    self.error(Code::E0203, message);
                }
                self.bump();
            }
            // A member's recovery stops at the `}` that closes the class.
            Some(ty) => self.declarators(ty, Site::Member),
            None => self.recover(Scope::Block),
        }
        self.finish_node();
    }

    /// `struct Name { fields };`, `union Name { ... };` or the forward `struct Name;` at file
    /// level (FTEF-6.1, FTEF-6.2).
    pub(in crate::parser) fn struct_decl(&mut self) {
        self.start_node(K::StructDecl);
        self.struct_type();
        // FTEF-6.1: `struct { ... } a[4], *p;` declares variables of the struct too, as any type
        // is followed by declarators.
        let shape = self.type_decl_tail();
        self.declarators(shape, Site::File);
        self.finish_node();
    }
}
