// SPDX-License-Identifier: GPL-3.0-or-later

//! Expressions: operators and their operands, and what a statement does with the value.

use qc_lexer::{Code, Span};

use super::Parser;
use super::precedence::is_assignment;
use crate::kind::SyntaxKind as K;
use crate::tree::Checkpoint;

/// What a parsed expression is, for the checks on assignments and initialisers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Expr {
    pub(super) kind: K,
    pub(super) assignable: bool,
    pub(super) span: Span,
    pub(super) tail: Tail,
}

/// What FTEQCC sees in an expression whose value is discarded, past its calls and assignments
/// (FTEF-18.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tail {
    /// Nothing more.
    Plain,
    /// A postfix `++` or `--` still to be stored, which `QCC_PR_DiscardRef` stores, setting
    /// `qcc_usefulstatement`; a parenthesised one or the last of a sequence is still pending.
    PostInc,
    /// A cast to `void`: the type the discarded expression check of `QCC_PR_DiscardExpression`
    /// lets through (`if (ref->cast->type != ev_void && !qcc_usefulstatement)`).
    Void,
}

impl Parser<'_> {
    /// `PR_Expression (TOP_PRIORITY)`. It is no operand of `!` or `~`, whatever it is in, so
    /// the operators it reads are not warned of (FTEF-21.6).
    pub(super) fn expression(&mut self) -> Option<Expr> {
        let top = self.precedence().top();
        let errors = self.errors.len();
        let expr = self.operand(top, false);
        // FTEF-16.15: under FTEQCC a name or a literal after the expression, where
        // `QCC_PR_RefExpression` at `TOP_PRIORITY` finds `pr_token_type != tt_punct`, is
        // "Expected punctuation" before whatever the expression's reader wants next; an
        // expression whose own error ended it (`QCC_PR_ParseError` leaves the statement) is
        // not warned of.
        if self.fteqcc()
            && self.errors.len() == errors
            && self.current().is_some_and(|token| {
                matches!(
                    token.kind,
                    K::Name | K::FloatLit | K::VectorLit | K::StringLit | K::FrameRef
                )
            })
        {
            // At the expression's end, as FTEQCC reports it before what the reader wants
            // next (a definition's "Missing semicolon" is reported there too).
            let span = Span::new(self.last_end, self.last_end);
            self.warning_at(Code::W0205, "Expected punctuation", span);
        }
        expr
    }

    /// An expression of priority `max` read as an operand of its own, `QCC_PR_Expression`'s
    /// with `EXPR_WARN_ABOVE_1` when `unary_not` (the operand of `!` or `~`, FTEF-21.6) and
    /// without it otherwise.
    pub(super) fn operand(&mut self, max: u8, unary_not: bool) -> Option<Expr> {
        let outer = std::mem::replace(&mut self.unary_not, unary_not);
        let expr = self.expr(max);
        self.unary_not = outer;
        expr
    }

    /// An expression where FTEQCC allows a sequence, `a, b, c`, each evaluated and the last
    /// kept (FTEF-18.5): `QCC_PR_RefExpression` without `EXPR_DISALLOW_COMMA`. Each `,` is a
    /// `BinaryExpr`, grouped to the right. Vanilla has no sequence: there it is
    /// [`Parser::expression`].
    pub(super) fn sequence(&mut self) -> Option<Expr> {
        let checkpoint = self.checkpoint();
        let first = self.expression()?;
        if !(self.fteqcc() && self.at(K::Comma)) {
            return Some(first);
        }
        self.discard_before_comma(&first);
        self.builder.start_node_at(checkpoint, K::BinaryExpr);
        self.bump();
        let rest = self.nested(Self::sequence);
        self.finish_node();
        Some(Expr {
            kind: K::BinaryExpr,
            assignable: false,
            span: Span::new(first.span.start, self.last_end),
            // The sequence is the reference of its last expression.
            tail: rest.map_or(Tail::Plain, |e| e.tail),
        })
    }

    /// The `,` of a sequence discards `expr` (FTEF-18.25): `QCC_PR_DiscardRef(lhsr); if
    /// (!qcc_usefulstatement) QCC_PR_ParseWarning(WARN_POINTLESSSTATEMENT, "Statement does
    /// not do anything"); qcc_usefulstatement = false;`.
    pub(super) fn discard_before_comma(&mut self, expr: &Expr) {
        if expr.tail == Tail::PostInc {
            self.useful = true;
        }
        if !self.useful {
            self.pointless(expr.span);
        }
        self.useful = false;
    }

    /// An expression whose value is discarded, read by `parse`, as FTEQCC's
    /// `QCC_PR_DiscardExpression` reads an expression statement and a `for` clause
    /// (FTEF-18.25): the flag is cleared before and restored after, and the expression is
    /// "Statement does not do anything" when nothing set the flag since and it is not `void`.
    pub(super) fn discarded(&mut self, parse: impl FnOnce(&mut Self) -> Option<Expr>) {
        let outer = std::mem::replace(&mut self.useful, false);
        if let Some(expr) = parse(self) {
            self.discard_at_end(&expr);
        }
        self.useful = outer;
    }

    /// The end of a discarded expression (FTEF-18.25): `QCC_PR_DiscardRef(ref); if
    /// (ref->cast->type != ev_void && !qcc_usefulstatement) QCC_PR_ParseWarning(...)`.
    pub(super) fn discard_at_end(&mut self, expr: &Expr) {
        if expr.tail == Tail::PostInc {
            self.useful = true;
        }
        if self.fteqcc() && !self.useful && expr.tail != Tail::Void {
            self.pointless(expr.span);
        }
    }

    /// "Statement does not do anything" (FTEF-18.25).
    fn pointless(&mut self, span: Span) {
        self.warning_at(Code::W0313, "Statement does not do anything", span);
    }

    /// An expression whose binary operators have priority `max` or tighter (QC-15.1).
    ///
    /// Precedence climbing, equivalent to `PR_Expression`'s recursion over priorities: a
    /// left-associative operator of priority `p` takes a right operand of priority `p - 1`,
    /// `=` one of its own priority.
    pub(super) fn expr(&mut self, max: u8) -> Option<Expr> {
        self.nested(|parser| parser.expr_inner(max))
    }

    fn expr_inner(&mut self, max: u8) -> Option<Expr> {
        let checkpoint = self.checkpoint();
        let mut lhs = self.postfix(checkpoint)?;
        let mut levels = 0_usize;
        while let Some(priority) = self.current().and_then(|t| self.operator_priority(t)) {
            if priority > max {
                break;
            }
            let precedence = self.precedence();
            let assign = self.current().map(|t| t.kind).is_some_and(is_assignment);
            let right = self
                .current()
                .is_some_and(|t| precedence.right_associative(t.kind));
            levels = levels.saturating_add(1);
            if !self.enter() {
                self.bump_error();
                break;
            }
            // FTEF-16.10: FTEQCC's parser takes any left side; its checker warns of a
            // read-only one (FTEF-29.1).
            if assign && !lhs.assignable && !self.fteqcc() {
                self.error_at(Code::E0508, "cannot assign to this expression", lhs.span);
            }
            self.builder.start_node_at(checkpoint, K::BinaryExpr);
            // FTE-19.5: a negative number where an operator belongs is the operator and the
            // right operand at once, so it stays for the right operand to read.
            if self
                .current()
                .is_some_and(|t| precedence.binary(t.kind).is_some())
            {
                self.bump();
            }
            let rhs_max = if right {
                priority
            } else {
                priority.saturating_sub(1)
            };
            let rhs = self.expr(rhs_max);
            // FTEF-21.6: `if (priority > 1 && exprflags & EXPR_WARN_ABOVE_1)
            // QCC_PR_ParseWarning(WARN_UNARYNOTSCOPE, ...)`, once the right operand is read.
            if self.unary_not && self.fteqcc() {
                let span = self.current_span();
                self.warning_at(
                    Code::W0227,
                    "suggest parenthesis for unary operator that applies to multiple terms",
                    span,
                );
            }
            if assign {
                // FTEF-18.25: an assignment sets `qcc_usefulstatement` once its right side is
                // read.
                self.useful = true;
            }
            self.finish_node();
            lhs = Expr {
                kind: K::BinaryExpr,
                assignable: false,
                span: Span::new(lhs.span.start, self.last_end),
                tail: Tail::Plain,
            };
            if rhs.is_none() {
                break;
            }
        }
        self.leave(levels);
        // FTE-8.4: the FTEQCC ternary `cond ? a : b` is read at `TERNARY_PRIORITY`, so its
        // condition is what was parsed so far at a tighter priority: `x = a ? b : c` assigns
        // the conditional, and `a && b ? c : d` is `a && (b ? c : d)`, since the right operand
        // of `=`, `&&` and `||` is read at this priority and reaches the `?` first. It is only
        // reachable in an FTEQCC dialect, since the vanilla lexer has no `?` token (it is
        // "Unknown punctuation").
        if max >= self.precedence().ternary() && self.at(K::Question) {
            lhs = self.ternary(checkpoint, lhs);
        }
        Some(lhs)
    }

    /// `cond ? a : b` (FTE-8): the already-parsed `cond` is `lhs`; parse the two arms.
    fn ternary(&mut self, checkpoint: Checkpoint, cond: Expr) -> Expr {
        self.builder.start_node_at(checkpoint, K::TernaryExpr);
        self.bump_as(K::Question);
        if self.at(K::Colon) {
            // FTEF-18.11: `a ?: b` has no middle operand.
            self.bump();
        } else {
            // FTEF-18.5: the middle operand may be a sequence.
            self.sequence();
            self.expect(K::Colon, ":");
        }
        self.expression();
        self.finish_node();
        Expr {
            kind: K::TernaryExpr,
            assignable: false,
            span: Span::new(cond.span.start, self.last_end),
            tail: Tail::Plain,
        }
    }
}
