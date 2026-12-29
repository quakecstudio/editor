// SPDX-License-Identifier: GPL-3.0-or-later

//! Types: a base type, and the `*`s and parameter lists after it.

use qc_lexer::Code;
use qc_preproc::{FteFlag, Keyword};

use crate::c_scalar::CWords;
use crate::kind::SyntaxKind as K;
use crate::parser::Parser;
use crate::parser::types::TypeShape;
use crate::tree::Checkpoint;

/// How many levels of field `...` is (FTEF-18.44).
const ELLIPSIS_FIELDS: usize = 3;

/// Where `QCC_PR_ParseType` reads a type, which decides its `ignoreptr` (FTEF-21.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A declaration's type, read by `QCC_PR_ParseDefs` with `ignoreptr` when `qcfuncs` is off.
    Declaration,
    /// A struct member's, read with `QCC_PR_ParseType(false, false, true)`: it takes no `*`
    /// whether or not `qcfuncs` is on (FTEF-6.7).
    Member,
    /// Any other: a parameter's, a cast's, a field's inner type of either.
    Nested,
}

impl Parser<'_> {
    /// `QCC_PR_ParseType` (FTEF-2, FTEF-4, FTEF-7): `.T` and `..T` field types, `struct` or
    /// `union` and a tag, the C type words, a vanilla type or a type name, then `*`s, then, with
    /// `qcfuncs` on, a parameter list (FTEF-21.7).
    pub(in crate::parser) fn fte_type(&mut self) -> Option<TypeShape> {
        self.fte_type_at(Place::Nested)
    }

    /// The type of a declaration, `QCC_PR_ParseDefs`'s `QCC_PR_ParseType (false, hadmodifier,
    /// !flag_qcfuncs)`: with `qcfuncs` off it takes no `*`, which each declarator takes instead
    /// (FTEF-21.7).
    pub(in crate::parser) fn fte_decl_type(&mut self) -> Option<TypeShape> {
        self.fte_type_at(Place::Declaration)
    }

    /// The type of a struct's member (FTEF-6.7), which takes no `*`.
    pub(in crate::parser) fn fte_member_type(&mut self) -> Option<TypeShape> {
        self.fte_type_at(Place::Member)
    }

    fn fte_type_at(&mut self, place: Place) -> Option<TypeShape> {
        self.nested(|parser| parser.fte_type_inner(place))
    }

    fn fte_type_inner(&mut self, place: Place) -> Option<TypeShape> {
        self.type_derived = false;
        // FTEF-21.7: `ignoreptr`, read once, as the declaration starts.
        let ignore_pointers = match place {
            Place::Declaration => !self.flag_ahead(0, FteFlag::Qcfuncs),
            Place::Member => true,
            Place::Nested => false,
        };
        self.ignored_qualifiers();
        if self.at_field_ellipsis(0) {
            // FTEF-18.44: `...T`, a field of a field of a field: `QCC_PR_ParseType` takes `...`
            // as three levels ("this is getting stupid"), unless a `(` follows it.
            return self.nested_field_type(ELLIPSIS_FIELDS, place);
        }
        if self.at(K::DotDot) {
            // `..T`, a field of a field: `QCC_PR_ParseType` takes `..` as two levels ("so we
            // don't end up with the user specifying '. .vector blah'"), as `.` and `.T`.
            return self.nested_field_type(2, place);
        }
        if self.at(K::Dot) {
            return self.field_type(TypeShape::FIELD.without_qcfuncs(), |parser| {
                if parser.at(K::Star) {
                    // `.*float`: a field of pointer to float (FTEF-4.1).
                    parser.bump();
                }
                parser.fte_type_at(place)
            });
        }
        let checkpoint = self.checkpoint();
        if !self.fte_base_type() {
            let message = format!("\"{}\" is not a type", self.found());
            self.error(Code::E0203, message);
            return None;
        }
        // FTEF-18.32: each `*` and each parameter list nests the type one level deeper.
        let mut levels = if ignore_pointers {
            0
        } else {
            self.pointers(checkpoint)
        };
        // FTEF-21.7: `if (flag_qcfuncs && QCC_PR_CheckToken ("("))`, at the token after the
        // type's words and `*`s.
        let qcfuncs = self.flag_ahead(0, FteFlag::Qcfuncs);
        let function = (qcfuncs && self.at_function_params()) || self.type_function;
        // FTEF-18.15: `QCC_PR_ParseDefs` loops `while(QCC_PR_CheckToken ("("))`, so each
        // further parameter list makes a function returning the type so far.
        // A first list of a name that is no type is "expected function arg list", which the
        // semantic model reports as the name's ("is not a type"); no list after it is counted.
        let named_first = self.at(K::LParen)
            && self.nth(1).is_some_and(|t| t.kind == K::Name)
            && self.nth(2).is_some_and(|t| t.kind == K::RParen)
            && self.type_word(1).is_none()
            && !self.c_type_word(1)
            && !self.declared_type(1);
        let mut lists = 0_usize;
        while function && self.at_function_params() && !(levels > 0 && self.at_parenthesised_name())
        {
            lists = lists.saturating_add(1);
            levels = levels.saturating_add(1);
            if !self.enter() {
                break;
            }
            self.builder.start_node_at(checkpoint, K::FunctionType);
            self.fte_param_list();
            self.finish_node();
        }
        self.leave(levels);
        self.type_derived = levels > 0;
        self.type_lists = if named_first { lists.min(1) } else { lists };
        Some(TypeShape {
            function,
            field: false,
            qcfuncs,
        })
    }

    /// A `const` and a `volatile` before a type, which `QCC_PR_ParseType` reads and ignores
    /// (FTEF-2.11): the first with a warning, the second's keyword disabled by default but after
    /// `__`.
    fn ignored_qualifiers(&mut self) {
        if self.kw(0, Keyword::Const) {
            self.warn_const();
            self.start_node(K::Qualifier);
            self.bump();
            self.finish_node();
        }
        if self.at_volatile(0) {
            self.start_node(K::Qualifier);
            self.bump();
            self.finish_node();
        }
    }

    /// The type of a field of a field, `levels` deep, whose dots are one token.
    fn nested_field_type(&mut self, levels: usize, place: Place) -> Option<TypeShape> {
        for _ in 0..levels {
            self.start_node(K::FieldType);
        }
        self.bump();
        let inner = self.fte_type_at(place);
        for _ in 0..levels {
            self.finish_node();
        }
        inner.map(|_| TypeShape::FIELD.without_qcfuncs())
    }

    /// The `*`s after a base type, each a pointer to the type so far. Gives how many levels of
    /// nesting they opened.
    fn pointers(&mut self, checkpoint: Checkpoint) -> usize {
        let mut levels = 0_usize;
        while self.at(K::Star) {
            levels = levels.saturating_add(1);
            if !self.enter() {
                break;
            }
            self.builder.start_node_at(checkpoint, K::PointerType);
            self.bump();
            if self.kw(0, Keyword::Const) {
                // FTEF-2.11: `T *const` is the pointer, with the warning.
                self.warn_const();
                self.bump();
            }
            self.finish_node();
        }
        levels
    }

    /// What `QCC_PR_ParseType` takes after a struct, union, class, enum or accessor written as a
    /// declaration's type, before `QCC_PR_ParseDefs`'s declarators (FTEF-6.8, FTEF-21.7): with
    /// `qcfuncs` on, the `*`s (`if (!ignoreptr) while (QCC_PR_CheckToken("*"))`), each as a
    /// token of the declaration, and the parameter lists (`if (flag_qcfuncs &&
    /// QCC_PR_CheckToken ("("))`), each a `FunctionType` node of its own; with it off, nothing.
    pub(in crate::parser) fn type_decl_tail(&mut self) -> TypeShape {
        let qcfuncs = self.flag_ahead(0, FteFlag::Qcfuncs);
        while qcfuncs && self.at(K::Star) {
            self.bump();
            if self.kw(0, Keyword::Const) {
                // FTEF-2.11: `T *const` is the pointer, with the warning.
                self.warn_const();
                self.bump();
            }
        }
        let function = qcfuncs && self.at_function_params();
        while function && self.at_function_params() {
            self.start_node(K::FunctionType);
            self.fte_param_list();
            self.finish_node();
        }
        TypeShape {
            function,
            field: false,
            qcfuncs,
        }
    }

    /// The base of a type: a `SimpleType` node holding a vanilla keyword, a run of C type
    /// words, `struct`/`union` and a tag, or a type name. False, consuming nothing, when the
    /// token starts none. Each keyword is read with the keywords in force (FTEF-20.8).
    fn fte_base_type(&mut self) -> bool {
        self.type_function = false;
        let Some(tok) = self.current() else {
            return false;
        };
        if tok.kind != K::Name {
            return false;
        }
        if self.at_enum_keyword(0) {
            // FTEF-8.2: an enum written as a type, `enumflags:float{A, B} flags`. FTEF-8.4: it
            // always has its body; an enum is named by its type name alone.
            self.start_node(K::SimpleType);
            self.enum_body();
            self.finish_node();
            return true;
        }
        if self.kw(0, Keyword::Accessor) {
            // FTEF-10.1: an accessor, defined or named, as a type anywhere a type stands.
            self.start_node(K::SimpleType);
            self.start_node(K::AccessorDecl);
            self.accessor_type();
            self.finish_node();
            self.finish_node();
            return true;
        }
        if self.at_class_keyword(0) {
            // FTEF-9.8: `class Name` names a class, and `class Name { ... }` defines one, as a
            // type anywhere a type stands.
            self.start_node(K::SimpleType);
            self.start_node(K::ClassDecl);
            self.class_type();
            self.finish_node();
            self.finish_node();
            return true;
        }
        if self.at_struct_keyword(0)
            && self.nth(1).is_some_and(|t| t.kind == K::Name)
            && !self
                .nth(2)
                .is_some_and(|t| matches!(t.kind, K::LBrace | K::Colon))
        {
            self.tagged_type();
            return true;
        }
        if self.at_struct_keyword(0) {
            // FTEF-6.4: a struct written as a type, `struct tag { ... } *field;`, or named by its
            // tag, `struct tag x;` (FTEF-6.1).
            self.start_node(K::SimpleType);
            self.struct_type();
            self.finish_node();
            return true;
        }
        if self.reacc_type_word(0) && !self.registered_type(0) {
            // FTEF-35.6: a reacc type word, when no type has the name, gives its type and leaves
            // the word.
            self.reacc_type();
            return true;
        }
        if self.c_type_word(0) {
            self.c_type();
            return true;
        }
        if let Some(keyword) = self.type_word(0) {
            self.start_node(K::SimpleType);
            // A vanilla type word is a type of its own name, which `QCC_PR_ParseType` finds
            // with `QCC_TypeForName` before its C type words, so no C word joins it (FTEF-2.4).
            self.bump_as(keyword);
            self.finish_node();
            return true;
        }
        if !self.fte_type_name(0) {
            return false;
        }
        // FTEF-7.5: a typedef of a function type is one (`type->type == ev_function` after
        // `QCC_TypeForName`), so a body, state or builtin may follow its declarator.
        self.type_function = self.declared_function(0);
        self.start_node(K::SimpleType);
        self.bump();
        self.finish_node();
        true
    }

    /// `struct tag`, which names a struct by its tag (FTEF-6.1). The tag becomes a type there if
    /// none is.
    fn tagged_type(&mut self) {
        self.start_node(K::SimpleType);
        let keyword = if self.kw(0, Keyword::Union) {
            K::UnionKw
        } else {
            K::StructKw
        };
        self.bump_as(keyword);
        let tag = self.found();
        if self.name() {
            self.declare_type(tag);
        }
        self.finish_node();
    }

    /// C's type words, such as `unsigned long`. FTEF-2.8: the type is the words the loop takes;
    /// the next word is the name.
    fn c_type(&mut self) {
        let mut words = Vec::new();
        while let Some(t) = self.nth(words.len()).filter(|t| t.kind == K::Name) {
            words.push(t.text.clone());
        }
        let context = self.c_context(0);
        let (taken, ty) = CWords::read(words.iter().map(String::as_str), context);
        let span = self.current().map(|t| t.span);
        self.start_node(K::SimpleType);
        for _ in 0..taken {
            self.bump();
        }
        self.finish_node();
        // FTEF-2.9: a narrowed type is warned about.
        if let (Some(ty), Some(span)) = (ty, span) {
            for warning in ty.warnings() {
                self.warning_at(Code::W0226, warning, span);
            }
        }
    }
}
