// SPDX-License-Identifier: GPL-3.0-or-later

//! Types, and the parameters of function types.

use qc_lexer::{Code, Span};

use super::recover::Skip;
use super::{LIMIT_MAX_PARMS, Parser};
use crate::kind::SyntaxKind as K;

/// What a parsed type is, for the checks on declarations.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TypeShape {
    pub(super) function: bool,
    pub(super) field: bool,
    /// Whether `QCC_PR_ParseType` read the type with `qcfuncs` on where a parameter list may
    /// follow it, so a `(` after it was the type's (FTEF-21.7).
    pub(super) qcfuncs: bool,
}

impl TypeShape {
    /// A field type, `.T`, read where a parameter list may follow.
    pub(super) const FIELD: Self = Self {
        function: false,
        field: true,
        qcfuncs: true,
    };
    /// A function type, `T(...)`.
    const FUNCTION: Self = Self {
        function: true,
        field: false,
        qcfuncs: true,
    };
    /// Any other type, read where a parameter list may follow.
    const PLAIN: Self = Self {
        function: false,
        field: false,
        qcfuncs: true,
    };

    /// The shape read where no parameter list may follow it (FTEF-21.7).
    pub(super) const fn without_qcfuncs(self) -> Self {
        Self {
            qcfuncs: false,
            ..self
        }
    }
}

impl Parser<'_> {
    /// `PR_ParseType`: `.T`, a simple type, or a simple type and a parameter list (QC-10).
    pub(super) fn type_(&mut self) -> Option<TypeShape> {
        self.nested(Self::type_inner)
    }

    fn type_inner(&mut self) -> Option<TypeShape> {
        if self.at(K::Dot) {
            return self.field_type(TypeShape::FIELD, Self::type_);
        }
        let Some(keyword) = self.type_word(0) else {
            let message = format!("\"{}\" is not a type", self.found());
            self.error(Code::E0203, message);
            return None;
        };
        let checkpoint = self.checkpoint();
        self.start_node(K::SimpleType);
        self.bump_as(keyword);
        self.finish_node();
        if !self.at(K::LParen) {
            return Some(TypeShape::PLAIN);
        }
        self.builder.start_node_at(checkpoint, K::FunctionType);
        self.param_list();
        self.finish_node();
        Some(TypeShape::FUNCTION)
    }

    /// A field type at its `.`, in a `FieldType` node: the type after it, which `inner` reads as
    /// the dialect reads a type (QC-10.2, FTEF-4.1), and `shape` when it is one.
    pub(super) fn field_type(
        &mut self,
        shape: TypeShape,
        inner: impl FnOnce(&mut Self) -> Option<TypeShape>,
    ) -> Option<TypeShape> {
        self.start_node(K::FieldType);
        self.bump();
        let inner = inner(self);
        self.finish_node();
        inner.map(|_| shape)
    }

    /// `( )`, `( ... )` or `( type name {, type name} )` (QC-10.3, QC-10.4, QC-27.7); the
    /// FTEQCC dialect's parameters are [`Parser::fte_param_list`]'s (FTE-18, FTEF-15.3).
    fn param_list(&mut self) {
        self.start_node(K::ParamList);
        let start = self.current_span().start;
        self.bump();
        if self.at(K::RParen) {
            self.bump();
            self.finish_node();
            return;
        }
        if self.at(K::Ellipsis) {
            self.bump();
        } else {
            let mut count = 0_usize;
            loop {
                self.start_node(K::Param);
                if self.type_().is_some() {
                    self.name();
                } else {
                    self.skip_param();
                }
                self.finish_node();
                count = count.saturating_add(1);
                if !self.at(K::Comma) {
                    break;
                }
                self.bump();
            }
            let closed = self.expect(K::RParen, ")");
            if closed && count > LIMIT_MAX_PARMS {
                let span = Span::new(start, self.last_end);
                self.error_at(
                    Code::E0505,
                    "more than eight parameters in a function type",
                    span,
                );
            }
            self.finish_node();
            return;
        }
        self.expect(K::RParen, ")");
        self.finish_node();
    }

    /// Skips a parameter that has no type, up to the next `,` or `)`.
    pub(super) fn skip_param(&mut self) {
        self.skip_into_error(|parser| {
            let stop = parser.current().is_none_or(|t| {
                matches!(
                    t.kind,
                    K::Comma | K::RParen | K::Semicolon | K::Eq | K::LBrace | K::RBrace
                )
            });
            if stop || parser.at_declaration_line() {
                Skip::Stop
            } else {
                Skip::Take
            }
        });
    }
}
