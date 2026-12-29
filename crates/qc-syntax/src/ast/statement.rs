// SPDX-License-Identifier: GPL-3.0-or-later

//! Blocks and statements.

use super::{AstNode, Expr, ExternBlock, LocalDecl, State, around, child, children};
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxElement, SyntaxNode, SyntaxToken};

ast_node!(
    /// `{ statements }`.
    Block
);

impl Block {
    /// The statements, in order.
    pub fn statements(&self) -> impl Iterator<Item = Stmt> {
        children(&self.0)
    }
}

ast_enum!(
    /// A statement (QC-14).
    Stmt {
        /// `{ ... }`.
        Block(Block),
        /// `local ...;`.
        Local(LocalDecl),
        /// `return ...;`.
        Return(ReturnStmt),
        /// `if ...`.
        If(IfStmt),
        /// `while ...`.
        While(WhileStmt),
        /// `do ... while (...);`.
        Do(DoStmt),
        /// `for (...) ...` (FTE-2).
        For(ForStmt),
        /// `switch (...) { ... }` (FTE-3).
        Switch(SwitchStmt),
        /// `break;` (FTE-4).
        Break(BreakStmt),
        /// `continue;` (FTE-4).
        Continue(ContinueStmt),
        /// `;` alone (FTE-21.5).
        Empty(EmptyStmt),
        /// `case e:` or `default:`, a label of the innermost `switch` (FTEF-16.16).
        Case(CaseLabel),
        /// `name:` or `:name` (FTEF-18.23).
        Label(LabelStmt),
        /// `goto name;` (FTEF-18.23).
        Goto(GotoStmt),
        /// `loop s` (FTEF-20.5).
        Loop(LoopStmt),
        /// `thinktime e : t;` (FTEF-20.5).
        Thinktime(ThinktimeStmt),
        /// `state [frame, next];` (FTEF-20.5).
        State(StateStmt),
        /// `using (names) s` or `using names;` (FTEF-20.5).
        Using(UsingStmt),
        /// `__exit;` (FTEF-20.5).
        Exit(ExitStmt),
        /// `asm` and its instructions (FTEF-20.5).
        Asm(AsmStmt),
        /// `extern "C" { ... }` and its local definitions (FTEF-21.17).
        Extern(ExternBlock),
        /// `e;`.
        Expr(ExprStmt),
    }
);

ast_node!(
    /// `return;` or `return e;`.
    ReturnStmt
);

impl ReturnStmt {
    /// The returned value, if any.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// Whether it is FTEQCC's `return = e;`, which sets the value without returning
    /// (FTEF-18.7).
    #[must_use]
    pub fn sets(&self) -> bool {
        self.0.token_of(K::Eq).is_some()
    }
}

/// How an `if` negates its condition (FTEF-16.5, FTEF-18.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Negation {
    /// `if not (e)`.
    Not,
    /// `if !(e)`.
    Bang,
}

ast_node!(
    /// `if (e) s [else s]`.
    IfStmt
);

impl IfStmt {
    /// How it negates its condition, if it does.
    #[must_use]
    pub fn negation(&self) -> Option<Negation> {
        if self.0.token_of(K::Not).is_some() {
            Some(Negation::Bang)
        } else {
            self.0.token_of(K::Name).map(|_| Negation::Not)
        }
    }

    /// The condition.
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The statement run when the condition holds.
    #[must_use]
    pub fn then_branch(&self) -> Option<Stmt> {
        around(&self.0, K::ElseKw).0
    }

    /// The statement after `else`, if any.
    #[must_use]
    pub fn else_branch(&self) -> Option<Stmt> {
        around(&self.0, K::ElseKw).1
    }
}

ast_node!(
    /// `while (e) s`.
    WhileStmt
);

impl WhileStmt {
    /// Whether it is `until`, which loops while the condition is false (FTEF-18.31).
    #[must_use]
    pub fn until(&self) -> bool {
        self.0.token_of(K::UntilKw).is_some()
    }

    /// The condition.
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The loop body.
    #[must_use]
    pub fn body(&self) -> Option<Stmt> {
        child(&self.0)
    }
}

ast_node!(
    /// `do s while (e);`.
    DoStmt
);

impl DoStmt {
    /// Whether it ends `until`, which loops while the condition is false (FTEF-18.31).
    #[must_use]
    pub fn until(&self) -> bool {
        self.0.token_of(K::UntilKw).is_some()
    }

    /// The loop body.
    #[must_use]
    pub fn body(&self) -> Option<Stmt> {
        child(&self.0)
    }

    /// The condition.
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `e;`.
    ExprStmt
);

impl ExprStmt {
    /// The expression.
    #[must_use]
    pub fn expr(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `for (init; cond; step) body` (FTE-2).
    ForStmt
);

impl ForStmt {
    /// The three header clauses in order: init, cond and step (FTE-2.1). A clause that was
    /// empty has no node, so fewer than three may be returned.
    pub fn clauses(&self) -> impl Iterator<Item = SyntaxNode> {
        self.0.children().filter(|n| n.kind() == K::ForClause)
    }

    /// The initialiser clause, before the header's first `;`; `None` when it is empty.
    #[must_use]
    pub fn init(&self) -> Option<SyntaxNode> {
        self.clause(0)
    }

    /// The condition clause, between the header's two `;`; `None` when it is empty.
    #[must_use]
    pub fn condition(&self) -> Option<SyntaxNode> {
        self.clause(1)
    }

    /// The step clause, after the header's second `;`; `None` when it is empty.
    #[must_use]
    pub fn step(&self) -> Option<SyntaxNode> {
        self.clause(2)
    }

    /// The clause after `semicolons` of the header's `;`.
    fn clause(&self, semicolons: u8) -> Option<SyntaxNode> {
        let mut seen = 0_u8;
        for element in self.0.children_with_tokens() {
            match element {
                SyntaxElement::Token(token) if token.kind() == K::Semicolon => {
                    seen = seen.saturating_add(1);
                }
                SyntaxElement::Token(_) => {}
                SyntaxElement::Node(node) if node.kind() == K::ForClause && seen == semicolons => {
                    return Some(node);
                }
                SyntaxElement::Node(_) => {}
            }
        }
        None
    }

    /// The loop body: the statement after the header's `)`.
    #[must_use]
    pub fn body(&self) -> Option<Stmt> {
        self.0.children().find_map(Stmt::cast)
    }
}

ast_node!(
    /// `switch (e) { ... }` (FTE-3).
    SwitchStmt
);

impl SwitchStmt {
    /// The switched expression (FTE-3.1).
    #[must_use]
    pub fn scrutinee(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The switch body block, holding the labels and statements.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }

    /// The body when it is no block, `switch (e) statement` (FTEF-18.33).
    #[must_use]
    pub fn statement(&self) -> Option<Stmt> {
        self.0.children().find_map(Stmt::cast)
    }
}

ast_node!(
    /// `case e:` or `default:` (FTE-3).
    CaseLabel
);

impl CaseLabel {
    /// The `case` value, or `None` for `default:` (FTE-3.1).
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The end of an FTEQCC case range, `case a .. b:` (FTEF-18.10).
    #[must_use]
    pub fn range_end(&self) -> Option<Expr> {
        around(&self.0, K::DotDot).1
    }

    /// Whether this is the `default:` label.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.0.token_of(K::DefaultKw).is_some()
    }
}

ast_node!(
    /// `break;` (FTE-4).
    BreakStmt
);

ast_node!(
    /// `continue;` (FTE-4).
    ContinueStmt
);

ast_node!(
    /// `;` alone (FTE-21.5).
    EmptyStmt
);

ast_node!(
    /// `name:` or `:name` (FTEF-18.23).
    LabelStmt
);

impl LabelStmt {
    /// The label's name (FTEF-18.23).
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }
}

ast_node!(
    /// `goto name;` (FTEF-18.23).
    GotoStmt
);

impl GotoStmt {
    /// The name of the label it jumps to (FTEF-18.23).
    #[must_use]
    pub fn label(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// GMQCC's computed `goto (c) ? a : b;`: the expression choosing the label (GMQ-19.3).
    #[must_use]
    pub fn target(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The labels it may jump to: its label, or each label its computed target names
    /// (GMQ-19.3).
    #[must_use]
    pub fn labels(&self) -> Vec<SyntaxToken> {
        fn arms(expr: &Expr, out: &mut Vec<SyntaxToken>) {
            match expr {
                Expr::Paren(paren) => {
                    if let Some(inner) = paren.expr() {
                        arms(&inner, out);
                    }
                }
                Expr::Ternary(ternary) => {
                    let (a, b) = ternary.arms();
                    for arm in [a, b].into_iter().flatten() {
                        arms(&arm, out);
                    }
                }
                Expr::Name(name) => out.extend(name.name()),
                _ => {}
            }
        }
        let mut out: Vec<SyntaxToken> = self.label().into_iter().collect();
        if let Some(target) = self.target() {
            arms(&target, &mut out);
        }
        out
    }
}

ast_node!(
    /// `loop s` (FTEF-20.5).
    LoopStmt
);

impl LoopStmt {
    /// The loop body (FTEF-20.5).
    #[must_use]
    pub fn body(&self) -> Option<Stmt> {
        child(&self.0)
    }
}

ast_node!(
    /// `thinktime e : t;` (FTEF-20.5).
    ThinktimeStmt
);

impl ThinktimeStmt {
    /// The entity, then the time, in order (FTEF-20.5).
    pub fn operands(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }
}

ast_node!(
    /// `state [frame, next];` (FTEF-20.5).
    StateStmt
);

impl StateStmt {
    /// The `[frame, next]` it runs (FTEF-20.5).
    #[must_use]
    pub fn state(&self) -> Option<State> {
        child(&self.0)
    }
}

ast_node!(
    /// `using (names) s` or `using names;` (FTEF-20.5).
    UsingStmt
);

impl UsingStmt {
    /// The names it aliases, in order (FTEF-20.5).
    pub fn aliases(&self) -> impl Iterator<Item = UsingAlias> {
        children(&self.0)
    }

    /// The statement the aliases are made for, when the names are in parentheses; without, they
    /// hold to the end of the scope.
    #[must_use]
    pub fn body(&self) -> Option<Stmt> {
        child(&self.0)
    }
}

ast_node!(
    /// One name of a `using` and its alias (FTEF-20.5).
    UsingAlias
);

impl UsingAlias {
    /// The name of the definition aliased (FTEF-20.5).
    #[must_use]
    pub fn target(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// The alias's name: the one after `=`, else the definition's own.
    #[must_use]
    pub fn alias(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().filter(|t| t.kind() == K::Name).last()
    }
}

ast_node!(
    /// `__exit;` (FTEF-20.5).
    ExitStmt
);

ast_node!(
    /// `asm` and an instruction or a block of them (FTEF-20.5).
    AsmStmt
);

impl AsmStmt {
    /// The `local` declarations among its instructions (FTEF-20.5).
    pub fn locals(&self) -> impl Iterator<Item = LocalDecl> {
        children(&self.0)
    }
}
