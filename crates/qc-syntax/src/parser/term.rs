// SPDX-License-Identifier: GPL-3.0-or-later

//! The operands of an expression: literals, names, calls, fields and prefix operators.

use qc_lexer::{Dialect, LexFlag, Span};
use qc_preproc::Enabled;

use super::Parser;
use super::expression::{Expr, Tail};
use super::precedence::UNARY_PRIORITY;
use crate::ast::LENGTH_OPERATOR;
use crate::input::Tok;
use crate::kind::SyntaxKind as K;
use crate::tree::Checkpoint;

/// What follows a term and takes it as its operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suffix {
    /// `e(...)`.
    Call,
    /// `e.f` or `e->f`.
    Field,
    /// `e[i]` (FTE-13).
    Index,
    /// `e++` or `e--` (FTE-5): the lvalue is read, then stored back.
    Increment,
    /// `e^[f]` under `qccx` (FTEF-24.18): `QCC_PR_ParseField`, `else if (flag_qccx && t->type ==
    /// ev_entity && QCC_PR_CheckToken("^"))`. The semantic model reads the type, so the `[...]`
    /// is read as a vector's, which it is when `e` is no entity.
    CaretIndex,
}

impl Suffix {
    /// The node it makes.
    const fn node(self) -> K {
        match self {
            Self::Call => K::CallExpr,
            Self::Field => K::FieldExpr,
            Self::Index | Self::CaretIndex => K::IndexExpr,
            Self::Increment => K::PostfixExpr,
        }
    }

    /// Whether its result may be assigned to.
    const fn assignable(self) -> bool {
        match self {
            Self::Field | Self::Index | Self::CaretIndex => true,
            Self::Call | Self::Increment => false,
        }
    }
}

/// An operator that stands before its operand.
struct PrefixOperator {
    /// The node it makes.
    node: K,
    /// How tightly it binds: the operand is read to this priority.
    priority: u8,
    /// Whether FTEQCC warns about an operand of several terms (FTEF-21.6).
    unary_not: bool,
    /// Whether its result may be assigned to.
    assignable: bool,
}

impl Parser<'_> {
    /// A term followed by field accesses, array subscripts (FTE-13) or postfix `++`/`--`
    /// (FTE-5), or by one call, which ends it (QC-15.8).
    pub(super) fn postfix(&mut self, checkpoint: Checkpoint) -> Option<Expr> {
        let mut expr = self.term()?;
        let mut levels = 0_usize;
        while let Some(suffix) = self.suffix() {
            levels = levels.saturating_add(1);
            if !self.enter() {
                self.bump_error();
                break;
            }
            let kind = suffix.node();
            self.builder.start_node_at(checkpoint, kind);
            let mut last = false;
            let mut tail = Tail::Plain;
            match suffix {
                Suffix::Increment => {
                    self.bump();
                    tail = Tail::PostInc;
                }
                Suffix::CaretIndex => {
                    self.bump();
                    // `vector_expr` leaves its node open, as a term's are.
                    self.vector_expr();
                    self.finish_node();
                }
                Suffix::Index => {
                    self.bump_as(K::LBracket);
                    self.sequence();
                    self.expect(K::RBracket, "]");
                }
                Suffix::Call => {
                    // FTEF-18.25: `if (priority == FUNC_PRIORITY && QCC_PR_CheckToken ("(") ) {
                    // qcc_usefulstatement=true;`
                    self.useful = true;
                    self.arg_list();
                    // FTEF-16.6: in FTEQCC a call's result may be indexed, called or have a
                    // member selected; in vanilla a call ends the term (QC-15.8).
                    last = !self.fteqcc();
                }
                Suffix::Field => {
                    self.bump();
                    last = self.term().is_none();
                }
            }
            self.finish_node();
            expr = Expr {
                kind,
                assignable: suffix.assignable(),
                span: Span::new(expr.span.start, self.last_end),
                tail,
            };
            if last {
                break;
            }
        }
        self.leave(levels);
        Some(expr)
    }

    /// What follows the term just read, if it takes the term as its operand. The FTEQCC forms
    /// are only reachable in an FTEQCC dialect: the `[` subscript, the `++`/`--` tokens, and the
    /// `->` member operator the vanilla lexer never produces.
    fn suffix(&self) -> Option<Suffix> {
        let tok = self.current()?;
        match tok.kind {
            K::LParen => Some(Suffix::Call),
            K::Dot | K::Arrow => Some(Suffix::Field),
            K::PlusPlus | K::MinusMinus => Some(Suffix::Increment),
            K::LBracket if self.fteqcc() => Some(Suffix::Index),
            K::Caret
                if self.fteqcc()
                    && self.nth(1).is_some_and(|t| t.kind == K::LBracket)
                    && self.lexed_with(tok.span.start, LexFlag::Qccx) =>
            {
                Some(Suffix::CaretIndex)
            }
            _ => None,
        }
    }

    /// `( args )` (QC-18.8). Under FTEQCC `va_arg(index, TYPE)` and `...(index, TYPE)` read an
    /// expression, a `,` and a type (`QCC_PR_ParseFunctionCall`, FTEF-32.7), an argument of
    /// `spawn` after its first that is a name and `:` or `=` names a field (FTEF-17.20), and an
    /// argument may be left empty, before a `,` or the `)` (FTEF-32.9).
    fn arg_list(&mut self) {
        let callee = self
            .pos
            .checked_sub(1)
            .and_then(|at| self.input.tokens.get(at))
            .map(|t| t.text.clone());
        let va_arg = self.fteqcc() && matches!(callee.as_deref(), Some("va_arg" | "..."));
        let spawn = self.fteqcc() && callee.as_deref() == Some("spawn");
        self.start_node(K::ArgList);
        self.bump();
        if va_arg {
            self.expression();
            if self.expect(K::Comma, ",") {
                self.fte_type();
                self.expect(K::RParen, ")");
            } else if self.at(K::RParen) {
                self.bump();
            }
        } else if self.at(K::RParen) {
            self.bump();
        } else {
            let mut first = true;
            loop {
                let named = spawn
                    && !first
                    && self.at(K::Name)
                    && self
                        .nth(1)
                        .is_some_and(|t| matches!(t.kind, K::Colon | K::Eq));
                let empty = self.fteqcc() && (self.at(K::Comma) || self.at(K::RParen));
                if named {
                    self.start_node(K::NamedArg);
                    self.bump();
                    self.bump();
                    self.expression();
                    self.finish_node();
                } else if !empty {
                    self.expression();
                }
                first = false;
                if !self.at(K::Comma) {
                    break;
                }
                self.bump();
            }
            self.expect(K::RParen, ")");
        }
        self.finish_node();
    }

    /// `PR_Term`: `!` expression, `( expression )`, a literal, a frame macro reference or a
    /// name (QC-15.7). Anything else is "not a name" (QC-4.5, QC-14.2).
    pub(super) fn term(&mut self) -> Option<Expr> {
        let Some(tok) = self.current() else {
            self.not_a_name();
            return None;
        };
        let (kind, start, long) = (tok.kind, tok.span.start, self.too_long(&tok.text));
        if let Some(operator) = self.prefix_operator(tok) {
            // FTEF-18.25: `if (preinc) { ... qcc_usefulstatement=true;`
            if matches!(kind, K::PlusPlus | K::MinusMinus) {
                self.useful = true;
            }
            self.start_node(operator.node);
            self.bump();
            self.operand(operator.priority, operator.unary_not);
            return Some(Expr {
                kind: operator.node,
                assignable: operator.assignable,
                span: self.finish_term(start),
                tail: Tail::Plain,
            });
        }
        let mut tail = Tail::Plain;
        // Each arm starts the node, reads the term into it, and gives the node's kind and whether the
        // term may be assigned to.
        let (node, assignable) = match kind {
            // FTEF-16.2: the full dialect's casts, to any type.
            K::LParen if self.fteqcc() && self.fte_at_cast() => {
                // FTEF-18.25: `(void)` makes the expression `void`.
                let void_cast = self.type_word(1) == Some(K::VoidKw)
                    && self.nth(2).is_some_and(|t| t.kind == K::RParen);
                self.fte_cast();
                if void_cast {
                    tail = Tail::Void;
                }
                (K::CastExpr, false)
            }
            // FTEF-16.3: `[x, y, z]`.
            K::LBracket if self.fteqcc() => {
                self.vector_expr();
                (K::VectorExpr, false)
            }
            K::LParen => {
                self.start_node(K::ParenExpr);
                self.bump();
                let inner = self.sequence();
                self.expect(K::RParen, ")");
                // A parenthesised expression is the reference inside it.
                tail = inner.as_ref().map_or(Tail::Plain, |e| e.tail);
                (K::ParenExpr, inner.is_some_and(|e| e.assignable))
            }
            K::FloatLit | K::VectorLit | K::StringLit | K::FrameRef => {
                self.start_node(K::Literal);
                self.bump();
                // FTEF-16.8: adjacent string literals are one string, `__FUNC__` among them
                // (FTEF-14.81).
                while self.fteqcc()
                    && kind == K::StringLit
                    && (self.at(K::StringLit) || self.function_name_at(0))
                {
                    self.bump();
                }
                (K::Literal, false)
            }
            // FTEF-14.81: `__FUNC__` beside a string, or another of itself, is a part of the
            // one string they make.
            K::Name
                if self.function_name_at(0)
                    && (self.nth(1).is_some_and(|t| t.kind == K::StringLit)
                        || self.function_name_at(1)) =>
            {
                self.start_node(K::Literal);
                self.bump();
                while self.at(K::StringLit) || self.function_name_at(0) {
                    self.bump();
                }
                (K::Literal, false)
            }
            // FTEF-16.4: `::name`, a name of the global scope.
            K::ColonColon if self.fteqcc() && self.nth(1).is_some_and(|t| t.kind == K::Name) => {
                self.start_node(K::NameRef);
                self.bump();
                self.bump();
                (K::NameRef, true)
            }
            // FTEF-32.7, GMQ-13.1: `...(index, TYPE)`, the variadic argument `index` read as
            // TYPE, a call of the name `...`.
            K::Ellipsis if self.fteqcc() && self.nth(1).is_some_and(|t| t.kind == K::LParen) => {
                self.start_node(K::NameRef);
                self.bump_as(K::Name);
                (K::NameRef, false)
            }
            // FTEF-18.12: `sizeof` and a type or an expression.
            K::Name if self.fteqcc() && self.checks(0, Enabled::Always, "sizeof") => {
                self.sizeof_expr();
                (K::SizeofExpr, false)
            }
            // FTEF-16.4: `Class::member` and `super::member`; a vanilla name has no `::`,
            // which only the FTEQCC lexer makes.
            K::Name => {
                self.scoped_name(long);
                (K::NameRef, true)
            }
            _ => {
                self.no_term(kind);
                return None;
            }
        };
        Some(Expr {
            kind: node,
            assignable,
            span: self.finish_term(start),
            tail,
        })
    }

    /// Ends the term that started at `start`, and gives what it covers.
    fn finish_term(&mut self, start: usize) -> Span {
        self.finish_node();
        Span::new(start, self.last_end)
    }

    /// Reports a token no term starts with, and takes it unless what is around the term may
    /// need it.
    fn no_term(&mut self, kind: K) {
        self.not_a_name();
        let stop = matches!(
            kind,
            K::Semicolon | K::RParen | K::RBracket | K::RBrace | K::Comma | K::LBrace
        );
        if !stop && !self.at_declaration_line() {
            self.bump_error();
        }
    }

    /// The prefix operator `tok` is, if it is one in this dialect.
    fn prefix_operator(&self, tok: &Tok) -> Option<PrefixOperator> {
        let unary = PrefixOperator {
            node: K::UnaryExpr,
            priority: UNARY_PRIORITY,
            unary_not: false,
            assignable: false,
        };
        match tok.kind {
            K::Not => Some(PrefixOperator {
                node: K::NotExpr,
                priority: self.precedence().not(),
                unary_not: true,
                ..unary
            }),
            // GMQ-28.1: GMQCC's `_length e`, a prefix operator above every other
            // (`{ "_length", 1, opid3('l','e','n'), ASSOC_RIGHT, 98, OP_PREFIX, true}`).
            K::Name if self.dialect == Dialect::Gmqcc && tok.text == LENGTH_OPERATOR => Some(unary),
            _ if !self.fteqcc() => None,
            // FTE-19.4: FTEQCC's `QCC_PR_RefTerm` reads `~` with an operand of `NOT_PRIORITY`,
            // as `!`, and `-` and `+` with one of `UNARY_PRIORITY`.
            K::Tilde => Some(PrefixOperator {
                priority: self.precedence().not(),
                unary_not: true,
                ..unary
            }),
            K::Minus | K::Plus => Some(unary),
            // FTEF-19.26: under `qccx`, `@e` is `e` read as a string (`QCC_PR_RefTerm`, `if
            // (flag_qccx && QCC_PR_CheckToken ("@"))`), its operand of `UNARY_PRIORITY`.
            K::At if self.lexed_with(tok.span.start, LexFlag::Qccx) => Some(PrefixOperator {
                assignable: true,
                ..unary
            }),
            // FTEF-16.7: `++e` and `--e`, `&e` and `*e`.
            K::PlusPlus | K::MinusMinus | K::Amp => Some(unary),
            K::Star => Some(PrefixOperator {
                assignable: true,
                ..unary
            }),
            _ => None,
        }
    }
}
