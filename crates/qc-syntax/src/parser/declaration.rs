// SPDX-License-Identifier: GPL-3.0-or-later

//! One declaration: a type and the names it declares.

use qc_lexer::{Code, Span};
use qc_preproc::{FteFlag, Keyword};

use super::Parser;
use super::file::Site;
use super::reacc::ReaccSite;
use super::recover::Scope;
use super::types::TypeShape;
use crate::kind::SyntaxKind as K;

/// A declarator's place in its declaration's list: the first, whose head a `qcfuncs` type's
/// parameter list may belong to (FTEF-18.36), or a later one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeclaratorPlace {
    /// The first declarator.
    First,
    /// One after a `,`.
    Later,
}

impl Parser<'_> {
    /// Whether a typedef starts here: `typedef`, with its keyword, among the qualifiers
    /// (FTEF-21.14).
    pub(super) fn at_typedef(&self) -> bool {
        self.at_typedef_at(0)
    }

    /// [`Self::at_typedef`] at the token `n` ahead.
    pub(super) fn at_typedef_at(&self, n: usize) -> bool {
        let mut n = n;
        while self.decl_qualifier(n) {
            if self.kw(n, Keyword::Typedef) {
                return true;
            }
            n = n.saturating_add(1);
        }
        false
    }

    /// `[const|var|nosave] type name [array] [= init] {, ...} ;` (QC-11.1, QC-11.2; FTE-10 to
    /// FTE-13).
    pub(super) fn declaration(&mut self) {
        self.start_node(K::Declaration);
        // FTEF-19.77: after a qualifier the type may be left out, an `int`.
        if self.fteqcc() && self.fte_qualifiers() && self.fte_type_omitted() {
            self.declarators(TypeShape::default(), Site::File);
            self.finish_node();
            return;
        }
        // FTEF-19.66: `CLASS::NAME` writes no type, the class's name read as the type and
        // then taken as the definition's scope.
        if self.fteqcc()
            && self.at(K::Name)
            && self.nth(1).is_some_and(|t| t.kind == K::ColonColon)
            && self.nth(2).is_some_and(|t| t.kind == K::Name)
        {
            self.declarators(TypeShape::default(), Site::File);
            self.finish_node();
            return;
        }
        match self.type_or_user_type() {
            // FTEF-35.7: `function NAME(...)` after the type, reacc's function.
            Some(_) if self.fteqcc() && self.reacc_word(0, "function") => {
                self.reacc_function(ReaccSite::Definition);
            }
            Some(ty) => self.declarators(ty, Site::File),
            None => self.recover(Scope::File),
        }
        self.finish_node();
    }

    /// A vanilla type (QC-10) or, in an FTEQCC dialect, the full dialect's types, a
    /// user-defined type name among them (FTE-14.2; FTEF-2, FTEF-4, FTEF-7).
    pub(super) fn type_or_user_type(&mut self) -> Option<TypeShape> {
        // FTEF-20.4: a declaration's body defines only the parameters of its own type.
        self.params.clear();
        if self.fteqcc() {
            self.fte_decl_type()
        } else {
            self.type_()
        }
    }

    /// `typedef struct { T1 f1; ... } Name;` (FTE-14.1), and a `typedef` of an enum or of any
    /// type (FTEF-7.1), with the declarators of any definition (FTEF-7.3): `QCC_PR_ParseDefs`
    /// reads `typedef` among its qualifiers and loops over its declarators, each of which
    /// defines a type. Only the FTEQCC dialect reads it.
    pub(super) fn typedef_decl(&mut self, site: Site) {
        self.start_node(K::TypedefDecl);
        if self.kw(0, Keyword::Local) {
            // `local typedef ...`: `QCC_PR_ParseStatement` reads `local`, then `QCC_PR_ParseDefs`.
            self.bump_as(K::LocalKw);
        }
        // FTEF-21.14: `QCC_PR_ParseDefs` reads `typedef` in its loop of qualifiers, before or
        // after the others, and any number of times.
        self.fte_qualifiers();
        // FTEF-19.9: `typedef;` defines no type, which `QCC_PR_ParseDefs` warns of.
        if self.at(K::Semicolon) {
            self.bump();
            self.finish_node();
            return;
        }
        let tagged_body = self.nth(1).is_some_and(|t| t.kind == K::LBrace)
            || (self.nth(1).is_some_and(|t| t.kind == K::Name)
                && self.nth(2).is_some_and(|t| t.kind == K::LBrace));
        let mut shape = TypeShape::default();
        // FTEF-19.77: `typedef` is a modifier, so after it the type may be left out, an `int`.
        let omitted =
            self.fte_type_omitted() && self.type_word(0).is_none() && !self.c_type_word(0);
        match (omitted, self.at_struct_keyword(0) && tagged_body) {
            (true, _) => {}
            (false, true) => self.struct_type(),
            (false, false) if self.at_enum_keyword(0) => {
                // FTEF-7.1: `typedef enum { ... } Name;`.
                self.enum_body();
            }
            (false, false) => {
                // FTEF-7.1: `typedef <type> Name;`, any type.
                shape = self.type_or_user_type().unwrap_or_default();
            }
        }
        // FTEF-35.7: `typedef T function NAME(...)` reads the function and defines nothing.
        if site == Site::File && self.reacc_word(0, "function") {
            self.reacc_function(ReaccSite::Typedef);
            self.finish_node();
            return;
        }
        self.in_typedef = true;
        self.declarators(shape, site);
        self.in_typedef = false;
        self.finish_node();
    }

    pub(super) fn declarators(&mut self, ty: TypeShape, site: Site) {
        if self.recovering {
            return;
        }
        // FTEF-20.12: `QCC_PR_ParseDefs` takes a `;` right after the type and defines nothing,
        // so a type may stand alone, an enum's or a struct's in a body among them; a class's
        // member is `QCC_PR_ParseEntClass`'s, which needs a name (FTEF-9.4).
        if self.fteqcc() && site != Site::Member && self.at(K::Semicolon) {
            // FTEF-18.36: with `qcfuncs` on `QCC_PR_ParseType` takes one parameter list; a
            // further one is the declarator's, which then needs a name.
            if self.type_lists > 1 && self.flag_ahead(0, FteFlag::Qcfuncs) {
                self.error(Code::E0201, "\";\" - not a name");
            }
            self.bump();
            return;
        }
        let mut order = DeclaratorPlace::First;
        let function = loop {
            let function = self.declarator(ty, site, order);
            order = DeclaratorPlace::Later;
            if !self.at(K::Comma) {
                break function;
            }
            self.bump();
            // FTEF-15.8: FTEQCC's declarator loop starts with `if (QCC_PR_CheckToken (";"))`
            // and returns, so a `,` may end the list; `QCC_PR_ParseEntClass`'s loop reads a
            // name after the `,` instead (`parmname = QCC_PR_ParseName();`, FTEF-9.9).
            if self.fteqcc() && self.at(K::Semicolon) {
                if site == Site::Member {
                    self.error(Code::E0201, "\";\" - not a name");
                }
                self.bump();
                return;
            }
        };
        if self.at(K::Semicolon) {
            self.bump();
            return;
        }
        if self.fteqcc() && !self.muted && site != Site::Member {
            // FTE-17.3: after a function declaration `QCC_PR_ParseDefs` only checks for a
            // `;`. FTE-21.3: after any other definition a missing `;` is FTEQCC's warning
            // "Missing semicolon at end of definition", and the next statement or
            // definition follows.
            if !function {
                let span = Span::new(self.last_end, self.last_end);
                self.warning_at(Code::W0203, "Missing semicolon at end of definition", span);
            }
            return;
        }
        self.expected(";");
        self.recover(site.scope());
    }

    /// Parses one declarator; returns whether its type is a function type, whose `;` an
    /// FTEQCC declaration may leave out (FTE-17.3). A definition's name is
    /// `QCC_PR_DummyDef`'s, once its type is known (FTEF-20.4).
    pub(super) fn declarator(&mut self, ty: TypeShape, site: Site, order: DeclaratorPlace) -> bool {
        self.start_node(K::Declarator);
        let mut ty = ty;
        let pointer = self.declarator_head(&mut ty, order);
        let mut name = self.found();
        let named = self.name();
        if pointer {
            // `name = QCC_PR_ParseName (); if (QCC_PR_CheckToken ("[")) { ... } QCC_PR_Expect
            // (")"); ... if (QCC_PR_CheckToken ("(")) type = QCC_PR_ParseFunctionType(...)`
            if self.at(K::LBracket) {
                self.array_suffix();
            }
            self.expect(K::RParen, ")");
            // `while(QCC_PR_CheckToken ("("))` goes on after the C-style branch, each list a
            // function returning the type so far (FTEF-18.15).
            while self.at_function_list() {
                self.fte_param_list();
                ty.function = true;
            }
        }
        // FTEF-9.4: `Class::member` names a member a class declares, whose definition is named
        // `Class::member` (FTEF-20.4).
        while self.fteqcc() && !self.in_typedef && self.at(K::ColonColon) {
            self.bump();
            name = format!("{name}::{}", self.found());
            self.name();
        }
        // FTEQCC array suffix `[N]` or `[]` after the declared name (FTE-13.1), for every type:
        // `if (!arraysize && QCC_PR_CheckToken ("["))` comes before a function's `[` state
        // header is looked for (FTE-17.7). Vanilla uses `[` only in a state header
        // `=[frame, think]`, after `=`, so this does not change vanilla.
        let mut array = false;
        while self.fteqcc() && self.at(K::LBracket) {
            self.array_suffix();
            array = true;
        }
        // FTE-17.1: the C-style function declarator `rettype name(params)`, which the
        // rerelease uses beside the vanilla `rettype(params) name`, and FTEF-5.3: `T
        // name[N](params)`, an array of functions. A `(` after the name or its array
        // suffixes is the parameter list, and the declarator is then a function, one returning
        // a function on a function type (FTEF-19.67).
        if self.fteqcc() && self.at(K::LParen) {
            self.fte_param_list();
            ty.function = true;
        }
        if self.in_typedef {
            // FTEF-7.3: a `typedef`'s declarator defines the type `name`, a function type when
            // the type or the declarator's parameter lists make one (FTEF-7.5); an array of
            // functions is no function.
            if named {
                self.declare_type_shaped(name, ty.function && !array);
            }
            // `if (istypedef) { ...; def = NULL; continue; }`: no initialiser or body is read.
            self.finish_node();
            return ty.function;
        }
        // FTE-17.7: an array of functions is initialised as an array, by an aggregate, not by
        // a body.
        if array {
            ty.function = false;
        }
        if site != Site::Member {
            self.define(&name, ty.function);
        }
        if self.at(K::Eq) {
            self.bump();
            self.initializer(ty);
        } else if ty.function && (self.at(K::LBrace) || self.at(K::LBracket)) {
            // FTE-17.2: FTEQCC takes a `{` or `[` after a function declarator as its body,
            // with no `=`. Vanilla `PR_ParseDefs` finds no `=` or `,` and expects `;`; the
            // body is kept.
            if !self.fteqcc() {
                self.expected(";");
            }
            self.function_body();
        } else if ty.function && self.fteqcc() && self.at(K::Colon) {
            // FTE-17.2, FTE-17.5: a `:` after a function declarator is its builtin
            // initialiser, with no `=`.
            self.builtin();
        }
        self.finish_node();
        ty.function
    }

    /// What `QCC_PR_ParseDefs` reads of a declarator before its name (FTEF-4.1, FTEF-21.7):
    /// its `*`s, each a pointer (`T a, *b` declares `b` one, FTEF-18.32), then each parameter list
    /// of its `while(QCC_PR_CheckToken ("("))`, a function returning the type so far, which marks
    /// `ty` a function's, up to `(*`, C's function pointer, whose `(` and `*`s it takes. Returns
    /// whether it took them, so the name, a `)` and a parameter list follow. When the type is
    /// the first declarator's of a type `QCC_PR_ParseType` read with `qcfuncs` on, the type took
    /// any parameter list, and its `ParseFunctionType` finds no list at `(*`, which this leaves
    /// for the name to refuse.
    fn declarator_head(&mut self, ty: &mut TypeShape, order: DeclaratorPlace) -> bool {
        let mut levels = 0_usize;
        while self.fteqcc() && self.at(K::Star) {
            levels = levels.saturating_add(1);
            if !self.enter() {
                break;
            }
            self.bump();
        }
        let mut pointer = false;
        while self.fteqcc() && self.at(K::LParen) {
            levels = levels.saturating_add(1);
            if !self.enter() {
                break;
            }
            // FTEF-15.9: `(name)` after a function type.
            if ty.function && self.at_parenthesised_name() {
                self.bump();
                pointer = true;
                break;
            }
            if self.nth(1).is_some_and(|t| t.kind == K::Star) {
                if order == DeclaratorPlace::First && ty.qcfuncs && !ty.function {
                    break;
                }
                // `else { //c-style function pointer while (QCC_PR_CheckToken("*")) isptr++;`
                self.bump();
                while self.at(K::Star) {
                    self.bump();
                }
                pointer = true;
                break;
            }
            self.fte_param_list();
            ty.function = true;
        }
        self.leave(levels);
        pointer
    }

    /// Whether a parameter list starts here: a `(` that opens no `(*name)` (FTEF-15.3).
    pub(super) fn at_function_list(&self) -> bool {
        self.at(K::LParen) && !self.nth(1).is_some_and(|t| t.kind == K::Star)
    }

    /// `[N]` or `[]` after a declared name (FTE-13.1): a fixed size or a size inferred from
    /// the initialiser.
    pub(super) fn array_suffix(&mut self) {
        self.start_node(K::ArraySuffix);
        self.bump_as(K::LBracket);
        if !self.at(K::RBracket) {
            self.expression();
        }
        self.expect(K::RBracket, "]");
        self.finish_node();
    }

    /// `PR_ParseName`: a name, at most `LIMIT_QCC_MAX_NAME - 2` bytes (QC-3.3).
    pub(super) fn name(&mut self) -> bool {
        let Some(tok) = self.current() else {
            self.not_a_name();
            return false;
        };
        if tok.kind != K::Name {
            self.not_a_name();
            return false;
        }
        if self.too_long(&tok.text) {
            self.error(Code::E0202, "name too long");
        }
        self.bump();
        true
    }
}
