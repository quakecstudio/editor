// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_PR_ParseStatement_For, QCC_PR_FinaliseFunction

//! Statements as FTEQCC checks them (FTEF-34): what each returns, the test of each condition,
//! the cases of a `switch`, `thinktime`, and the layout of the jumps they generate, from which the
//! finished function is checked for a missing return and for code no path reaches.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::{Op, TargetFormat};
use qc_syntax::ast::{self, AstNode as _, Negation};

use crate::VECTOR_WORDS;
use crate::check::Sym;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::flow::{Finding, Mark, PendingReturn, Returns, Step};
use crate::check::truth::{Jump, Test, is_truth};
use crate::check::{Constness, Reference, SizeReader, Value};
use crate::tree;
use crate::ty::{SimpleType, Type};

/// A `case` of a `switch`: its value, the end of its range, where it is and the statement it
/// jumps to (`pr_casesref`, `pr_casesref2`, `pr_cases`).
pub(super) struct Case {
    value: Option<Value>,
    range_end: Option<Value>,
    span: Span,
    at: Mark,
}

impl Checker<'_> {
    /// Checks `stmt`; a fatal error in one of its expressions ends its checks (FTEF-23.6).
    /// A jump of `step` to `target` at `line` in the layout; its index there.
    pub(super) fn jump(&mut self, step: Step, target: Option<Mark>, line: u32) -> usize {
        self.wrote();
        self.emission.layout.push(step, target, line)
    }

    /// The point of the next statement in the layout.
    pub(super) fn here(&self) -> Mark {
        self.emission.layout.mark()
    }

    /// `QCC_UngenerateStatements` back to `mark`: drops what the layout holds after it, and
    /// each `case` label the dropped statements recorded. A label at the statement rewound to
    /// is the label of the `case` whose first statement is the dropped `if`, and is kept:
    /// FTEQCC's `if (pr_cases[i] >= newstatementcount)` forgets it too, a defect (FTE-3.6,
    /// DIFF-14.10).
    pub(super) fn truncate(&mut self, mark: Mark) {
        self.emission.layout.truncate(mark.at());
        for cases in &mut self.switches {
            cases.retain(|case| case.at.at() <= mark.at());
        }
    }

    pub(super) fn statement(&mut self, stmt: &ast::Stmt) {
        // A value the statement before left is discarded with it (FTE-18.13), and no store
        // folds into a statement of another (FTEF-30.3).
        self.emission.live_return = false;
        self.emission.last_temp = None;
        self.wrote();
        let open = self.record.tree.open();
        let ended = self.statement_parts(stmt);
        let span = stmt.syntax().span();
        // The opcode the statement was emitted as, where its node records one.
        let typed = tree::Typed {
            opcode: self.record.opcodes.get(&(span.start, span.end)).copied(),
            ..tree::Typed::default()
        };
        self.record
            .tree
            .close(open, tree::Kind::Stmt(tree::Stmt::of(stmt)), span, typed);
        let label = match stmt {
            ast::Stmt::Label(s) => s.name(),
            ast::Stmt::Goto(s) => s.label(),
            _ => None,
        };
        if let Some(name) = label {
            self.record.tree.name_label(name.text_lossless());
        }
        self.emission.live_return = false;
        self.env.temps().release_all();
        // FTEF-24.10: a fatal error before the token ends the statement first.
        if let Some((message, span)) = self.held.pending.take()
            && ended.is_ok()
        {
            self.env.report(Code::E0204, span, message);
        }
    }

    fn statement_of(&mut self, stmt: Option<ast::Stmt>) {
        if let Some(stmt) = stmt {
            self.statement(&stmt);
        }
    }

    fn statement_parts(&mut self, stmt: &ast::Stmt) -> Result<(), Fatal> {
        let line = self.env.line(stmt.syntax().span());
        self.held
            .line_starts
            .entry(line)
            .or_insert_with(|| stmt.syntax().span());
        match stmt {
            ast::Stmt::Block(block) => self.block(block),
            ast::Stmt::Case(label) => {
                // A `case` no switch holds is "illegal cases", the lowering's (FTEF-21.19).
                if let Some(mut cases) = self.switches.pop() {
                    let ended = self.case(label, &mut cases);
                    self.switches.push(cases);
                    ended?;
                }
            }
            ast::Stmt::Expr(s) => {
                let expr = s.expr();
                if expr.as_ref().is_some_and(generates) {
                    self.emission.layout.push(Step::Other, None, line);
                }
                // `QCC_PR_DiscardExpression`: the value is discarded, never read.
                self.expr_of(expr)?;
            }
            ast::Stmt::Return(s) => self.return_stmt(s, line)?,
            ast::Stmt::If(s) => self.if_stmt(s, line)?,
            ast::Stmt::While(s) => self.while_stmt(s, line)?,
            ast::Stmt::Do(s) => self.do_stmt(s, line)?,
            ast::Stmt::Loop(s) => {
                let (breaks, continues) = self.emission.layout.marks();
                let top = self.here();
                self.statement_of(s.body());
                self.jump(Step::Goto, Some(top), line);
                let end = self.here();
                self.emission.layout.patch_breaks(breaks, end);
                self.emission.layout.patch_continues(continues, top);
            }
            ast::Stmt::For(s) => self.for_stmt(s, line)?,
            ast::Stmt::Switch(s) => self.switch(s, line)?,
            ast::Stmt::Local(local) => {
                let initialised = local.declarators().any(|d| d.initializer().is_some());
                if initialised {
                    self.emission.layout.push(Step::Other, None, line);
                }
                self.local(local)?;
                for inner in inner_functions(local.syntax()) {
                    self.inner_function(&inner)?;
                }
            }
            ast::Stmt::Break(_) => self.emission.layout.break_(line),
            ast::Stmt::Continue(_) => self.emission.layout.continue_(line),
            ast::Stmt::Label(s) => {
                if let Some(name) = s.name() {
                    self.emission.layout.label(name.text_lossless());
                }
            }
            ast::Stmt::Goto(s) => match s.target() {
                Some(target) => self.computed_goto(&target, line)?,
                None => {
                    let name = s.label().map_or_default(|t| t.text_lossless());
                    self.emission.layout.goto(name, line);
                }
            },
            ast::Stmt::Thinktime(s) => self.thinktime(s, line)?,
            ast::Stmt::Exit(_) => {
                self.jump(Step::Done, None, line);
            }
            // FTEF-20.5: `state [frame, next];` generates what a body's state header does.
            ast::Stmt::State(s) => {
                self.emission.layout.push(Step::Other, None, line);
                if let Some(state) = s.state() {
                    self.state_header(&state)?;
                }
            }
            ast::Stmt::Asm(_) => {
                self.emission.layout.push(Step::Other, None, line);
            }
            ast::Stmt::Empty(_) | ast::Stmt::Using(_) | ast::Stmt::Extern(_) => {}
        }
        Ok(())
    }

    fn return_stmt(&mut self, s: &ast::ReturnStmt, line: u32) -> Result<(), Fatal> {
        let span = s.syntax().span();
        let ret = self.function.ret.clone();
        let void = self.etype_of(&ret) == Some(Etype::Void);
        let name = self.function.name.clone();
        let ret_name = self.own_name(&ret);
        // A type larger than a vector is returned through a pointer, which `return;` and
        // `return =` do not handle.
        let large = self.returns_large();
        if s.sets() {
            if large {
                let message = format!("'{name}' not supported when returning {ret_name}");
                return self.fatal(Code::E0341, span, message).map(drop);
            }
            self.returned = true;
            self.emission.layout.push(Step::Other, None, line);
            let value = self.value(s.value())?;
            // FTEF-18.7: the value is stored to the `ret*` local, made here when no `return`
            // before made it, as an assignment stores to a definition of the return type
            // (`QCC_StoreSRefToRef (QCC_PR_BuildRef (&r, REF_GLOBAL, pr_scope->returndef,
            // nullsref, pr_scope->type->aux_type, ...), e, false, false)`), with no cast: a
            // value of another type warns as a store does and is stored as it is (FTEF-34.1);
            // the body's end then returns the local (FTE-18.10).
            if value.ty == Type::Unknown || ret == Type::Unknown {
                return Ok(());
            }
            self.store_mismatch(&value, crate::RET_LOCAL, &ret, span)?;
            self.store_converted(value, &ret, span)?;
            return Ok(());
        }
        let Some(expr) = s.value() else {
            // GMQ-34.6: GMQCC's `parse_return`, "return without value" before any `return =`.
            if self.env.gmqcc() {
                if !void
                    && ret != Type::Unknown
                    && !self.returned
                    && !self.env.return_assigned_before()
                {
                    let message = "return without value".to_owned();
                    match self.env.missing_return_values() {
                        qc_preproc::GmqccReport::Off => {}
                        qc_preproc::GmqccReport::Warning => {
                            self.env.report(Code::W0325, span, message);
                        }
                        qc_preproc::GmqccReport::Werror | qc_preproc::GmqccReport::Error => {
                            self.env.report(Code::E0386, span, message);
                        }
                    }
                }
                self.jump(Step::Return, None, line);
                return Ok(());
            }
            if !void && ret != Type::Unknown {
                let message = format!("'{name}' returned nothing, expected {ret_name}");
                if large {
                    return self.fatal(Code::E0341, span, message).map(drop);
                }
                if !self.function.accumulate && !self.returned {
                    self.env.report(Code::W0256, span, message);
                }
                self.returned = true;
            }
            self.jump(Step::Return, None, line);
            return Ok(());
        };
        let before = self.emission.emitted;
        let value = self.value(Some(expr.clone()))?;
        self.generated(&expr, &value, line, before);
        // The value is made the return type first (`QCC_EvaluateCast`), then returned.
        self.returned_as(value, &ret, (void, &name, &ret_name), &expr)?;
        // The statement's node records that it returns its value.
        self.record
            .opcodes
            .insert((span.start, span.end), Op::Return);
        self.jump(Step::Return, None, line);
        Ok(())
    }

    /// FTEF-34.1: `value` returned from a function returning `ret`: as it is when the types
    /// agree, it is a null or either is unknown; from a `void` function with the warning that it
    /// returned a value; else cast to `ret`.
    fn returned_as(
        &mut self,
        value: Value,
        ret: &Type,
        (void, name, ret_name): (bool, &str, &str),
        expr: &ast::Expr,
    ) -> Checked {
        if value.ty == Type::Unknown || *ret == Type::Unknown || value.null() {
            return Ok(value);
        }
        if self.etype_of(&value.ty) == self.etype_of(ret) {
            return Ok(value);
        }
        let value_span = expr.syntax().span();
        if void {
            let message = format!(
                "'{name}' returned {}, expected {ret_name}",
                self.own_name(&value.ty)
            );
            self.env.report(Code::W0257, value_span, message);
            return Ok(value);
        }
        self.cast_to(&value, ret, value_span)
    }

    /// A condition of `if`, `while`, `do` or `switch`: an assignment at its top, outside
    /// parentheses, is "suggest parenthesis" (FTEF-29.6).
    fn condition(&mut self, expr: Option<&ast::Expr>) -> Result<Value, Fatal> {
        self.in_condition = true;
        let before = self.emission.emitted;
        let checked = self.value(expr.cloned());
        self.in_condition = false;
        let value = checked?;
        if let Some(expr) = &expr {
            let line = self.env.line(expr.syntax().span());
            self.generated(expr, &value, line, before);
        }
        Ok(value)
    }

    /// The statements an expression generates, if it generates any: one stands for them all. A
    /// cast of a name or a literal generates only the conversions it emitted since `before`, none
    /// for a cast to the type it has.
    fn generated(&mut self, expr: &ast::Expr, value: &Value, line: u32, before: usize) {
        let mut plain = expr.clone();
        while let ast::Expr::Paren(paren) = &plain {
            let Some(inner) = paren.expr() else {
                break;
            };
            plain = inner;
        }
        let converts_only = matches!(
            &plain,
            ast::Expr::Cast(cast) if cast.operand().is_some_and(|operand| !generates(&operand))
        );
        if converts_only && self.emission.emitted == before {
            return;
        }
        if generates(expr) && value.known().is_none() {
            self.emission.layout.push(Step::Other, None, line);
        }
    }

    /// The constant value of a condition, `QCC_SRef_EvalConst`, read as zero or not: a float as
    /// `_float`, anything else as `_int`.
    fn constant_zero(&mut self, value: &Value) -> Option<bool> {
        let constant = value.known()?;
        // FTE-3.6: a string constant's word is its offset in the string table, which no string,
        // the empty one included, has at 0.
        if self.etype_of(&value.ty) == Some(Etype::String) {
            return Some(false);
        }
        Some(if self.etype_of(&value.ty) == Some(Etype::Float) {
            constant.f() == 0.0
        } else {
            constant.i() == 0
        })
    }

    /// Records on the statement at `span` the jump [`Checker::branch`] chose by the condition's
    /// type, for the lowering.
    fn record_jump(&mut self, span: Span) {
        if let Some(op) = self.record.branch_chosen.take() {
            self.record.opcodes.insert((span.start, span.end), op);
        }
    }

    /// GMQ-19.3: GMQCC's computed `goto`, `parse_goto_computed`: a ternary is an `if` of its
    /// condition whose arms are each a computed `goto` (`new ast_ifthen(parser_ctx(parser),
    /// cond, on_true, on_false)`), a constant condition taking the one arm; a name is a `goto`
    /// to the label, which must be read already (`parser_find_label`), else "unexpected
    /// identifier: NAME"; anything else is "invalid goto expression".
    fn computed_goto(&mut self, target: &ast::Expr, line: u32) -> Result<(), Fatal> {
        let span = target.syntax().span();
        match target {
            ast::Expr::Paren(paren) => match paren.expr() {
                Some(inner) => self.computed_goto(&inner, line),
                None => self.invalid_goto(span),
            },
            ast::Expr::Ternary(ternary) => {
                let (Some(a), Some(b)) = ternary.arms() else {
                    return self.invalid_goto(span);
                };
                let open = self.record.tree.open();
                let condition = ternary.condition();
                let condition_span = condition.as_ref().map_or(span, |c| c.syntax().span());
                let value = self.condition(condition.as_ref())?;
                match self.constant_zero(&value) {
                    Some(zero) => self.computed_goto(if zero { &b } else { &a }, line)?,
                    None => {
                        self.branch(&value, Jump::IfNot, condition_span)?;
                        self.record_jump(span);
                        let otherwise = self.jump(Step::Branch, None, line);
                        self.computed_goto(&a, line)?;
                        let here = self.here();
                        self.emission.layout.patch(otherwise, here);
                        self.computed_goto(&b, line)?;
                    }
                }
                let typed = tree::Typed {
                    opcode: self.record.opcodes.get(&(span.start, span.end)).copied(),
                    ..tree::Typed::default()
                };
                let kind = tree::Kind::Expr(tree::Expr::Ternary);
                self.record.tree.close(open, kind, span, typed);
                Ok(())
            }
            ast::Expr::Name(name) => {
                let Some(label) = name.name().map(|token| token.text_lossless()) else {
                    return self.invalid_goto(span);
                };
                if !self.emission.layout.has_label(&label) {
                    let message = format!("unexpected identifier: {label}");
                    self.env.report(Code::E0301, span, message);
                    return self.invalid_goto(span);
                }
                let open = self.record.tree.open();
                self.emission.layout.goto(label.clone(), line);
                let kind = tree::Kind::Expr(tree::Expr::Name);
                self.record
                    .tree
                    .close(open, kind, span, tree::Typed::default());
                self.record.tree.name_label(label);
                Ok(())
            }
            _ => self.invalid_goto(span),
        }
    }

    /// GMQ-19.3: "invalid goto expression", which ends the statement.
    fn invalid_goto(&mut self, span: Span) -> Result<(), Fatal> {
        let message = "invalid goto expression".to_owned();
        self.fatal(Code::E0308, span, message).map(drop)
    }

    /// FTEF-34.2: `if (e)`, `if not (e)` and `if !(e)`, whose constant condition generates no
    /// test and drops the branch never taken.
    fn if_stmt(&mut self, s: &ast::IfStmt, line: u32) -> Result<(), Fatal> {
        let span = s.syntax().span();
        let negation = s.negation();
        let hexen2 = matches!(
            self.env.target_at(span.start).format(),
            TargetFormat::Hexen2 | TargetFormat::Uhexen2 | TargetFormat::Fteh2
        );
        match negation {
            Some(Negation::Bang) => {
                let message = "if !() is specific to fteqcc".to_owned();
                self.env.report(Code::W0261, span, message);
            }
            Some(Negation::Not) if !hexen2 => {
                let message = "if not() is specific to fteqcc or hexen2".to_owned();
                self.env.report(Code::W0261, span, message);
            }
            Some(Negation::Not) | None => {}
        }
        let mut negate = negation.is_some();
        let condition_span = s.condition().map_or(span, |c| c.syntax().span());
        let mut value = self.condition(s.condition().as_ref())?;
        // What the condition is read as, and where its statements end.
        if negation == Some(Negation::Bang)
            && matches!(self.etype_of(&value.ty), Some(Etype::String | Etype::Float))
        {
            value = self.test(Test::Not, &value, condition_span, "Type mismatch: !%s")?;
            negate = false;
        }
        let start = self.here();
        let (patch1, strip_truth, strip_false) = match self.constant_zero(&value) {
            Some(zero) => {
                let strip_truth = zero != negate;
                let patch = strip_truth.then(|| self.jump(Step::Goto, None, line));
                (patch, strip_truth, !strip_truth)
            }
            None => {
                let jump = if negate { Jump::If } else { Jump::IfNot };
                self.branch(&value, jump, condition_span)?;
                self.record_jump(span);
                (Some(self.jump(Step::Branch, None, line)), false, false)
            }
        };
        let labels = self.emission.layout.labels();
        self.statement_of(s.then_branch());
        let (patch1, strip_truth) = if strip_truth && labels == self.emission.layout.labels() {
            self.truncate(start);
            (None, true)
        } else {
            (patch1, false)
        };
        let Some(else_branch) = s.else_branch() else {
            if let Some(patch1) = patch1 {
                let end = self.here();
                self.emission.layout.patch(patch1, end);
            }
            return Ok(());
        };
        let here = self.here();
        let patch2 = (!strip_truth).then(|| self.jump(Step::Goto, None, line));
        let after_goto = self.here();
        if let Some(patch1) = patch1 {
            self.emission.layout.patch(patch1, after_goto);
        }
        let labels = self.emission.layout.labels();
        self.statement(&else_branch);
        let patch2 = if strip_false && labels == self.emission.layout.labels() {
            self.truncate(here);
            if let Some(patch1) = patch1 {
                self.emission.layout.patch(patch1, here);
            }
            None
        } else {
            patch2
        };
        if let Some(patch2) = patch2 {
            let end = self.here();
            self.emission.layout.patch(patch2, end);
        }
        Ok(())
    }

    /// FTEF-34.3: `while (e)` and `until (e)`: a constant float condition generates no test, or a
    /// `goto` past the loop when it never holds.
    fn while_stmt(&mut self, s: &ast::WhileStmt, line: u32) -> Result<(), Fatal> {
        let (breaks, continues) = self.emission.layout.marks();
        let top = self.here();
        let until = s.until();
        let condition_span = s
            .condition()
            .map_or_else(|| s.syntax().span(), |c| c.syntax().span());
        let value = self.condition(s.condition().as_ref())?;
        let constant = match self.etype_of(&value.ty) {
            Some(Etype::Float) => self.constant_zero(&value),
            _ => None,
        };
        let patch1 = match constant {
            Some(zero) => (zero != until).then(|| self.jump(Step::Goto, None, line)),
            None => {
                let jump = if until { Jump::If } else { Jump::IfNot };
                self.branch(&value, jump, condition_span)?;
                self.record_jump(s.syntax().span());
                Some(self.jump(Step::Branch, None, line))
            }
        };
        self.statement_of(s.body());
        self.jump(Step::Goto, Some(top), line);
        let end = self.here();
        if let Some(patch1) = patch1 {
            self.emission.layout.patch(patch1, end);
        }
        self.emission.layout.patch_breaks(breaks, end);
        self.emission.layout.patch_continues(continues, top);
        Ok(())
    }

    /// FTEF-34.3: `do s while (e);` and `do s until (e);`: a constant condition generates no test,
    /// or a `goto` back when it holds.
    fn do_stmt(&mut self, s: &ast::DoStmt, line: u32) -> Result<(), Fatal> {
        let (breaks, continues) = self.emission.layout.marks();
        let top = self.here();
        self.statement_of(s.body());
        let until = s.until();
        let test = self.here();
        let condition_span = s
            .condition()
            .map_or_else(|| s.syntax().span(), |c| c.syntax().span());
        let value = self.condition(s.condition().as_ref())?;
        match value.known() {
            Some(constant) => {
                if (constant.i() == 0) == until {
                    self.jump(Step::Goto, Some(top), line);
                }
            }
            None => {
                let jump = if until { Jump::IfNot } else { Jump::If };
                self.branch(&value, jump, condition_span)?;
                self.record_jump(s.syntax().span());
                self.jump(Step::Branch, Some(top), line);
            }
        }
        let end = self.here();
        self.emission.layout.patch_breaks(breaks, end);
        self.emission.layout.patch_continues(continues, test);
        Ok(())
    }

    /// FTEF-34.4: `for (init; e; step)`: the condition is tested by `OP_IFNOT_I`, with no test of
    /// its type, and the step follows the body.
    fn for_stmt(&mut self, s: &ast::ForStmt, line: u32) -> Result<(), Fatal> {
        let (breaks, continues) = self.emission.layout.marks();
        let span = s.syntax().span();
        let clause = self.record.tree.open();
        if let Some(init) = s.init() {
            self.emission.layout.push(Step::Other, None, line);
            // The clause's expressions and the locals it declares, in order.
            for child in init.children() {
                if let Some(local) = ast::LocalDecl::cast(child.clone()) {
                    self.local(&local)?;
                } else if let Some(expr) = ast::Expr::cast(child) {
                    self.value(Some(expr))?;
                }
            }
        }
        let init_span = s.init().map_or(span, |init| init.span());
        self.close_clause(clause, tree::Clause::Init, init_span);
        let top = self.here();
        let clause = self.record.tree.open();
        let patch1 = match s.condition() {
            Some(condition) => {
                for expr in condition.children().filter_map(ast::Expr::cast) {
                    self.condition(Some(&expr))?;
                }
                // The node records the `IFNOT` itself, which the lowering shortens.
                self.record
                    .opcodes
                    .insert((span.start, span.end), Op::IfnotI);
                Some(self.jump(Step::Branch, None, line))
            }
            None => None,
        };
        let condition_span = s.condition().map_or(span, |c| c.span());
        self.close_clause(clause, tree::Clause::Condition, condition_span);
        let step = s.step();
        let clause = self.record.tree.open();
        // The step is read before the body; the lowering emits it after.
        if let Some(step) = &step {
            for expr in step.children().filter_map(ast::Expr::cast) {
                self.value(Some(expr))?;
            }
        }
        let step_span = step.as_ref().map_or(span, |step| step.span());
        self.close_clause(clause, tree::Clause::Step, step_span);
        self.statement_of(s.body());
        let next = self.here();
        if step.is_some() {
            self.emission.layout.push(Step::Other, None, line);
        }
        self.jump(Step::Goto, Some(top), line);
        let end = self.here();
        if let Some(patch1) = patch1 {
            self.emission.layout.patch(patch1, end);
        }
        self.emission.layout.patch_breaks(breaks, end);
        self.emission.layout.patch_continues(continues, next);
        Ok(())
    }

    /// Closes the node `open` started as the `for` clause `clause` at `span`.
    fn close_clause(&mut self, open: tree::Open, clause: tree::Clause, span: Span) {
        let kind = tree::Kind::Clause(clause);
        self.record
            .tree
            .close(open, kind, span, tree::Typed::default());
    }

    /// FTEF-34.5: `switch (e)`: the opcode `OP_SWITCH_*` for its type when the target has it,
    /// else a comparison of each `case` with the value after the body; each case value is made
    /// the switch's type, and a type no comparison takes is "Bad switch type".
    fn switch(&mut self, s: &ast::SwitchStmt, line: u32) -> Result<(), Fatal> {
        let span = s.syntax().span();
        let breaks = self.emission.layout.marks().0;
        let value = self.condition(s.scrutinee().as_ref())?;
        let etype = self.etype_of(&value.ty);
        // The opcode and the comparisons read an enum as its base type, a range does not.
        let compared = match self.env.shape(&value.ty) {
            Some(shape) if shape.etype == Etype::Enum => shape.holds,
            Some(shape) => Some(shape.etype),
            None => None,
        };
        let op = match compared {
            Some(Etype::Float) => Some(Op::SwitchF),
            Some(Etype::Entity) => Some(Op::SwitchE),
            Some(Etype::Vector) => Some(Op::SwitchV),
            Some(Etype::String) => Some(Op::SwitchS),
            Some(Etype::Function) => Some(Op::SwitchFnc),
            _ => None,
        };
        let target = self.env.target_at(span.start);
        let hcstyle = op.is_some_and(|op| target.valid(op));
        let step = if hcstyle { Step::Branch } else { Step::Goto };
        let switch_op = op.filter(|_| hcstyle).unwrap_or(Op::Goto);
        // The switch's node records its jump: `OP_SWITCH_*`, or the `GOTO` to the comparisons.
        if etype.is_some() {
            self.record
                .opcodes
                .insert((span.start, span.end), switch_op);
        }
        // FTE-18.13: the jump copies a call's value the cases still read.
        self.clobber_return();
        let patch1 = self.jump(step, None, line);
        let body = self.here();
        // FTEF-16.16: each `case` read while the body is, at any depth, is this switch's.
        self.switches.push(Vec::new());
        if let Some(block) = s.block() {
            for stmt in block.statements() {
                self.statement(&stmt);
            }
        } else {
            self.statement_of(s.statement());
        }
        let cases = self.switches.pop().unwrap_or_default();
        let here = self.here();
        let jumps_out = match self.emission.layout.last() {
            Some(Step::Return | Step::Done | Step::Goto) => here.at() != body.at(),
            Some(Step::Branch | Step::Other) | None => false,
        };
        // FTE-3.7: a `case` or `default` label at the statement after the body is a jump to it
        // (`QCC_AStatementJumpsTo` reads `pr_cases`).
        let labelled = cases.iter().any(|case| case.at == here);
        let patch2 = (!jumps_out || labelled || self.emission.layout.jumps_to(0, here))
            .then(|| self.jump(Step::Goto, None, line));
        let table = self.here();
        self.emission.layout.patch(patch1, table);
        self.uncovered_items(&value, &cases, span);
        // FTEF-22.9: the cases are converted once the body is read, where FTEQCC's lexer is at
        // the token after it.
        let after = s.syntax().next_token().map_or(span, |token| token.span());
        let mut default = None;
        for case in cases {
            let Some(min) = case.value else {
                // FTEF-34.10: `if (defaultcase >= 0) QCC_PR_ParseError(ERR_MULTIPLEDEFAULTS, ...)`.
                if default.is_some() {
                    let message = "Duplicated default case".to_owned();
                    return self.fatal(Code::E0352, case.span, message).map(drop);
                }
                default = Some(case.at);
                continue;
            };
            let Some(etype) = etype else {
                // A switch of a type the model does not follow: its cases still jump.
                self.jump(Step::Branch, Some(case.at), line);
                continue;
            };
            let min = self.read(min, case.span)?;
            let min = self.case_value(min, &value, after)?;
            let max = match case.range_end {
                Some(max) => {
                    let max = self.read(max, case.span)?;
                    Some(self.case_value(max, &value, after)?)
                }
                None => None,
            };
            if hcstyle {
                // FTEF-34.18: `OP_CASE` of the value, or `OP_CASERANGE` of its bounds.
                self.jump(Step::Branch, Some(case.at), line);
                continue;
            }
            match max {
                Some(max) => self.case_range(&value, etype, (&min, &max), case.span, case.at)?,
                None => {
                    let compared = compared.unwrap_or(etype);
                    self.case_match(&value, compared, &min, case.span, case.at)?;
                }
            }
        }
        if let Some(at) = default {
            self.jump(Step::Goto, Some(at), line);
        }
        let end = self.here();
        if let Some(patch2) = patch2 {
            self.emission.layout.patch(patch2, end);
        }
        self.emission.layout.patch_breaks(breaks, end);
        Ok(())
    }

    /// FTEF-34.5: each item of a strict enum switched on that no case covers warns "ENUM::ITEM
    /// not part of switch", the items in the reverse of their order (FTEQCC prepends each to
    /// `accessors`). A `default`, a range, a value of another type or one that is no constant
    /// covers every item, as FTEQCC cannot verify past it.
    fn uncovered_items(&mut self, value: &Value, cases: &[Case], span: Span) {
        let items = self.env.enum_items(&value.ty);
        for (item, constant) in items.into_iter().rev() {
            let Some(constant) = constant else {
                continue;
            };
            let uncovered = cases
                .iter()
                .all(|case| match (&case.value, &case.range_end) {
                    (Some(min), None) => {
                        min.reference == Reference::Global
                            && min.ty == value.ty
                            && min.known().is_some_and(|known| known != constant)
                    }
                    (Some(_), Some(_)) | (None, _) => false,
                });
            if uncovered {
                let message = format!("{}::{item} not part of switch", self.own_name(&value.ty));
                self.env.report(Code::W0263, span, message);
            }
        }
    }

    /// A `case` label where it stands: its value, which may generate no code, "Case statements may
    /// not use formulas".
    fn case(&mut self, label: &ast::CaseLabel, cases: &mut Vec<Case>) -> Result<(), Fatal> {
        let span = label.syntax().span();
        let at = self.here();
        if label.is_default() {
            cases.push(Case {
                value: None,
                range_end: None,
                span,
                at,
            });
            return Ok(());
        }
        let emitted = self.emission.emitted;
        let value = self.expr_of(label.value())?;
        let range_end = match label.range_end() {
            Some(end) => Some(self.expr(&end)?),
            None => None,
        };
        if self.emission.emitted != emitted {
            let message = "Case statements may not use formulas".to_owned();
            return self.fatal(Code::E0342, span, message).map(drop);
        }
        cases.push(Case {
            value: Some(value),
            range_end,
            span,
            at,
        });
        Ok(())
    }

    /// A case value made the switch's type, `QCC_SupplyConversion(dmin, e.cast->type, true)`.
    fn case_value(&mut self, case: Value, switch: &Value, span: Span) -> Result<Value, Fatal> {
        // FTEF-22.9: `dmin.cast->type != e.cast->type` tells a truth value, `ev_boolean`, from
        // its parent type.
        let same = self.etype_of(&case.ty) == self.etype_of(&switch.ty)
            && is_truth(&case.ty) == is_truth(&switch.ty);
        if case.ty == Type::Unknown || same {
            return Ok(case);
        }
        self.supplied(&case, &switch.ty, span)
    }

    /// A `case` of one value with no `OP_SWITCH_*`: the equality of the switch's type, or for a
    /// constant 0 the test of the value itself; any other type is "Bad switch type".
    fn case_match(
        &mut self,
        value: &Value,
        etype: Etype,
        case: &Value,
        span: Span,
        at: Mark,
    ) -> Result<(), Fatal> {
        let line = self.env.line(span);
        if case.known().is_some_and(|c| c.i() == 0) {
            self.branch(value, Jump::IfNot, span)?;
            self.record_case_jump(span);
            self.jump(Step::Branch, Some(at), line);
            return Ok(());
        }
        let Some(op) = etype.switch_eq() else {
            return self
                .fatal(Code::E0343, span, "Bad switch type".to_owned())
                .map(drop);
        };
        self.emit(op, value, case, span)?;
        self.jump(Step::Branch, Some(at), line);
        Ok(())
    }

    /// A `case min .. max` with no `OP_CASERANGE`: `value >= min && value <= max` of a number;
    /// any other type warns "switch caserange MUST be a float or integer".
    fn case_range(
        &mut self,
        value: &Value,
        etype: Etype,
        (min, max): (&Value, &Value),
        span: Span,
        at: Mark,
    ) -> Result<(), Fatal> {
        let line = self.env.line(span);
        let Some((ge, le, and)) = etype.case_range() else {
            let message = "switch caserange MUST be a float or integer".to_owned();
            self.env.report(Code::W0260, span, message);
            return Ok(());
        };
        let above = self.emit(ge, value, min, span)?;
        let below = self.emit(le, value, max, span)?;
        let within = self.emit(and, &above, &below, span)?;
        self.branch(&within, Jump::If, span)?;
        self.record_case_jump(span);
        self.jump(Step::Branch, Some(at), line);
        Ok(())
    }

    /// Records on the `case` at `span` the jump [`Checker::branch`] chose for it by the
    /// condition's type, for the lowering.
    fn record_case_jump(&mut self, span: Span) {
        if let Some(op) = self.record.branch_chosen.take() {
            self.record.tree.set_case_opcode(span, op);
        }
    }

    /// FTEF-34.7: `thinktime e : t;`: the time made a float, then an entity and a float or the
    /// fatal error "thinktime type mismatch"; then its statements (FTEF-34.21).
    fn thinktime(&mut self, s: &ast::ThinktimeStmt, line: u32) -> Result<(), Fatal> {
        self.emission.layout.push(Step::Other, None, line);
        let mut operands = s.operands();
        let entity = self.value(operands.next())?;
        let time_expr = operands.next();
        let time_span = time_expr
            .as_ref()
            .map_or_else(|| s.syntax().span(), |e| e.syntax().span());
        let time = self.value(time_expr)?;
        if entity.ty == Type::Unknown || time.ty == Type::Unknown {
            return Ok(());
        }
        let time = self.supplied(&time, &Type::Simple(SimpleType::Float), time_span)?;
        if self.etype_of(&entity.ty) != Some(Etype::Entity)
            || self.etype_of(&time.ty) != Some(Etype::Float)
        {
            let message = "thinktime type mismatch".to_owned();
            return self
                .fatal(Code::E0344, s.syntax().span(), message)
                .map(drop);
        }
        // FTEF-34.21: `OP_THINKTIME` where the target has it, else the address of
        // `e.nextthink`, `time + t` and the store through the address.
        let span = s.syntax().span();
        if self.env.target_at(span.start).valid(Op::Thinktime) {
            self.emit(Op::Thinktime, &entity, &time, span)?;
            return Ok(());
        }
        self.generate(Op::Address, span);
        if let Some(now) = self.env.helper("time") {
            let now = self.global(now);
            self.emit(Op::AddF, &now, &time, span)?;
        }
        self.generate(Op::StorepF, span);
        Ok(())
    }

    /// FTEF-34.9: the initialiser `expr` of the global `name` of type `ty`, read at global scope.
    pub(super) fn initialiser(
        &mut self,
        expr: &ast::Expr,
        ty: &Type,
        name: &str,
    ) -> Option<crate::InitialValue> {
        let checked = self.initialiser_value(expr, ty, name);
        if let Some((message, span)) = self.held.pending.take()
            && checked.is_ok()
        {
            self.env.report(Code::E0204, span, message);
        }
        // FTEF-18.38: the definition ends at the token, where the next one's type is read.
        if let Some((span, token)) = self.held.stray.take()
            && checked.is_ok()
        {
            let message = "Missing semicolon at end of definition".to_owned();
            self.env.report(Code::W0203, span, message);
            self.env
                .report(Code::E0203, span, format!("\"{token}\" is not a type"));
        }
        checked.ok().flatten()
    }

    /// FTEF-19.62, FTEF-6.36: an array's size as `reader` reads it, `QCC_SRef_EvalConst` of
    /// the expression made an integer, else the reader's error.
    pub(super) fn array_length(
        &mut self,
        expr: &ast::Expr,
        reader: SizeReader,
    ) -> Result<Option<u32>, Fatal> {
        let value = self.value(Some(expr.clone()))?;
        let size = value
            .known()
            .map_or_else(|| Err(reader.refusal()), |c| reader.size(c));
        match size {
            Ok(n) => Ok(u32::try_from(n).ok()),
            Err((code, message)) => {
                self.env
                    .report(code, expr.syntax().span(), message.to_owned());
                Ok(None)
            }
        }
    }

    /// FTEF-19.62: a local array's size that is an expression, folded where the local is
    /// declared; a first dimension a target with `OP_PUSH` allocates as the function runs
    /// (`dynlength`, under `qcfuncs` off, not `static` and with no initialiser) is not.
    pub(super) fn local_size(&mut self, declarator: &ast::Declarator) -> Result<(), Fatal> {
        let Some(name) = declarator.name() else {
            return Ok(());
        };
        let Some(suffix) = declarator.array_suffixes().next() else {
            return Ok(());
        };
        let Some(expr) = suffix.children().find_map(ast::Expr::cast) else {
            return Ok(());
        };
        if matches!(expr, ast::Expr::Literal(_)) {
            return Ok(());
        }
        let at = name.span().start;
        let dynamic = self.env.target_at(at).valid(Op::Push)
            && !self.env.flags_at(at).has(FteFlag::Qcfuncs)
            && !self.env.local_static(at)
            && declarator.initializer().is_none();
        if dynamic {
            return Ok(());
        }
        if let Some(size) = self.array_length(&expr, SizeReader::DefArray)? {
            self.env.size_local(at, size);
        }
        Ok(())
    }

    /// The initialiser read and cast to the global's type, and what it folds to.
    fn initialiser_value(
        &mut self,
        expr: &ast::Expr,
        ty: &Type,
        name: &str,
    ) -> Result<Option<crate::InitialValue>, Fatal> {
        let value = self.value(Some(expr.clone()))?;
        if value.ty == Type::Unknown {
            return Ok(None);
        }
        let span = expr.syntax().span();
        let value = self.cast_to(&value, ty, span)?;
        self.constant_initialiser(&value, name, span);
        // FTEF-21.36: an address under `pointerrelocs` is the global's, relocated once every
        // definition has its offset.
        if let Sym::Address(def, bytes) = value.sym {
            return Ok(Some(crate::InitialValue::address(def, bytes)));
        }
        Ok(value.known().and_then(Constant::initial_value))
    }

    /// "initializer for 'NAME' is not constant" when `value` is no constant: neither one the
    /// model folds nor a constant definition (`tmp.sym->constant`, which a field's offset is,
    /// FTEF-18.38).
    pub(super) fn constant_initialiser(&mut self, value: &Value, name: &str, span: Span) {
        let constant_def = value.sym.def().is_some_and(|def| self.env.constant(def));
        if value.constness == Constness::Variable && !constant_def {
            let message = format!("initializer for '{name}' is not constant");
            self.env.report(Code::E0214, span, message);
        }
    }

    /// FTEF-34.12: the end of a function defined inside this one checks every `goto` read since
    /// the last function's end, this one's included, against the labels read since then, its
    /// own included, then forgets both; a `goto` with none is fatal there.
    fn inner_function(&mut self, inner: &ast::FunctionBody) -> Result<(), Fatal> {
        let (labels, gotos) = own_jumps(inner);
        if let Some(name) = self.emission.layout.unlabelled(&labels, &gotos) {
            let message = format!("Goto statement with no matching label \"{name}\"");
            let end = inner
                .block()
                .and_then(|b| b.syntax().token_of(qc_syntax::SyntaxKind::RBrace))
                .map_or_else(|| inner.syntax().span(), |brace| brace.span());
            return self.fatal(Code::E0308, end, message).map(drop);
        }
        self.emission.layout.forget_jumps();
        Ok(())
    }

    /// Whether the function returns a type larger than a vector, through a pointer its caller
    /// passes.
    fn returns_large(&self) -> bool {
        self.is_large(&self.function.ret)
    }

    /// Whether `ty` is larger than a vector, `ty->size > type_vector->size`, so a function
    /// returns it through a pointer its caller passes.
    pub(super) fn is_large(&self, ty: &Type) -> bool {
        self.env.layout(ty).is_some_and(|l| l.words > VECTOR_WORDS)
    }

    /// FTEF-34.8: the start of a function returning a type larger than a vector stores the
    /// pointer its caller passed with `OP_STORE_P`, which a target without it refuses, a fatal
    /// error that ends the function's checks; whether they go on.
    pub(super) fn start_function(&mut self, span: Span) -> bool {
        if !self.returns_large() {
            return true;
        }
        if self.env.target_at(span.start).valid(Op::StoreP) {
            return true;
        }
        self.refuse(Op::StoreP, span);
        false
    }

    /// FTEF-34.6: the checks of the finished function, at the end of its body `span`: "not all
    /// control paths return a value", and "contains unreachable code".
    pub(super) fn finish_function(&mut self, span: Span) {
        if self.env.failed() {
            return;
        }
        // FTEF-34.12: "Goto statement with no matching label", a fatal error at the function's
        // end that ends its checks, before the illegal jumps.
        if let Some(name) = self
            .emission
            .layout
            .unlabelled(&[], &[])
            .filter(|_| !self.nested)
        {
            let message = format!("Goto statement with no matching label \"{name}\"");
            self.env.report(Code::E0308, span, message);
            return;
        }
        // FTEF-21.19: a `continue` or `break` no loop took, which a stripped `if` arm does not
        // leave (`QCC_UngenerateStatements`), is "%s: function contains illegal ...".
        let (continues, breaks) = self.emission.layout.left_over();
        for (left, code, what) in [
            (continues, Code::E0245, "continues"),
            (breaks, Code::E0244, "breaks"),
        ] {
            if left {
                let message = format!("{}: function contains illegal {what}", self.function.name);
                self.env.report(code, span, message);
                return;
            }
        }
        if self.function.accumulate || self.function.ret == Type::Unknown {
            return;
        }
        if self.returns_large() {
            // FTEF-34.8: `QCC_PR_ParseInitializerType` once the body is read.
            let message = format!(
                "Function {} returns (large) {}. This is inefficient.",
                self.function.name,
                self.env.type_name(&self.function.ret)
            );
            self.env.report(Code::W0262, span, message);
        }
        let returns = if self.etype_of(&self.function.ret) == Some(Etype::Void) {
            Returns::Void
        } else {
            Returns::Value
        };
        let pending = if self.returned {
            PendingReturn::Set
        } else {
            PendingReturn::Unset
        };
        // GMQ-34.1: GMQCC's code generation reports a function's end, and its statements no
        // block reaches, in place of FTEQCC's.
        if self.env.gmqcc() {
            return;
        }
        let line = self.env.line(span);
        let layout = std::mem::take(&mut self.emission.layout);
        let name = self.function.name.clone();
        for finding in layout.finish(pending, returns, line) {
            match finding {
                Finding::MissingReturn => {
                    let message = format!("{name}: not all control paths return a value");
                    self.env.report(Code::W0258, span, message);
                }
                Finding::Unreachable(at) => {
                    let message = format!("{name}: contains unreachable code (line {at})");
                    let at = self.held.line_starts.get(&at).copied().unwrap_or(span);
                    self.env.report(Code::W0259, at, message);
                }
            }
        }
    }

    /// FTEF-24.11: a type's own name, `type->name`: a pointer's `ptr` (`QCC_PointerTypeTo`), a
    /// function's `__function` (`type_function->name`), a field's its type's after a `.`
    /// (`QCC_PR_FieldType`), and a struct's, union's, class's or enum's its name without its
    /// keyword or base.
    pub(super) fn own_name(&self, ty: &Type) -> String {
        match ty {
            Type::Pointer(_) => return "ptr".to_owned(),
            Type::Function(_) => return "__function".to_owned(),
            Type::Field(inner) => return format!(".{}", self.own_name(inner)),
            Type::Unknown | Type::Simple(_) | Type::Named(_) => {}
        }
        let type_name = self.env.type_name(ty);
        for keyword in ["struct ", "union ", "class "] {
            if let Some(name) = type_name.strip_prefix(keyword) {
                return name.to_owned();
            }
        }
        match type_name.strip_prefix("enum ") {
            Some(name) => name.split(':').next().unwrap_or(name).to_owned(),
            None => type_name,
        }
    }
}

/// The bodies of the functions a local declaration defines, not those defined inside them.
fn inner_functions(node: &qc_syntax::SyntaxNode) -> Vec<ast::FunctionBody> {
    node.descendants()
        .filter_map(ast::FunctionBody::cast)
        .filter(|body| {
            !body
                .syntax()
                .ancestors()
                .skip(1)
                .take_while(|n| n != node)
                .any(|n| n.kind() == qc_syntax::SyntaxKind::FunctionBody)
        })
        .collect()
}

/// The labels and the `goto`s' labels of `body`, not those of a function defined inside it.
fn own_jumps(body: &ast::FunctionBody) -> (Vec<String>, Vec<String>) {
    let mut labels = Vec::new();
    let mut gotos = Vec::new();
    let own = |node: &qc_syntax::SyntaxNode| {
        !node
            .ancestors()
            .take_while(|n| n != body.syntax())
            .any(|n| n.kind() == qc_syntax::SyntaxKind::FunctionBody)
    };
    for node in body.syntax().descendants().filter(own) {
        if let Some(label) = ast::LabelStmt::cast(node.clone()).and_then(|s| s.name()) {
            labels.push(label.text_lossless());
        } else if let Some(goto) = ast::GotoStmt::cast(node) {
            gotos.extend(goto.labels().iter().map(|label| label.text_lossless()));
        }
    }
    (labels, gotos)
}

/// Whether an expression statement generates code: any expression but a name or a literal,
/// which `QCC_PR_DiscardExpression` reads no statement for.
fn generates(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Name(_) | ast::Expr::Literal(_) => false,
        ast::Expr::Paren(paren) => paren.expr().as_ref().is_some_and(generates),
        _ => true,
    }
}
