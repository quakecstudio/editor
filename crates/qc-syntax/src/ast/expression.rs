// SPDX-License-Identifier: GPL-3.0-or-later

//! Expressions.

use super::{AstNode, LENGTH_OPERATOR, Type, around, child, children, scope_of, scoped_name};
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxElement, SyntaxNode, SyntaxToken};

ast_enum!(
    /// An expression (QC-15).
    Expr {
        /// A literal.
        Literal(Literal),
        /// A name.
        Name(NameRef),
        /// `(e)`.
        Paren(ParenExpr),
        /// `!e`.
        Not(NotExpr),
        /// `a OP b`.
        Binary(BinaryExpr),
        /// `e.f`.
        Field(FieldExpr),
        /// `f(args)`.
        Call(CallExpr),
        /// `e++` or `e--` (FTE-5).
        Postfix(PostfixExpr),
        /// `cond ? a : b` (FTE-8).
        Ternary(TernaryExpr),
        /// `e[i]` (FTE-13).
        Index(IndexExpr),
        /// `-e`, `+e` or `~e` (FTE-19.4).
        Unary(UnaryExpr),
        /// `(type) e` (FTE-19.6).
        Cast(CastExpr),
        /// `[x, y, z]` (FTEF-16.3).
        Vector(VectorExpr),
        /// `sizeof` and a type or an expression (FTEF-18.12).
        Sizeof(SizeofExpr),
    }
);

ast_node!(
    /// A literal or frame macro reference.
    Literal
);

impl Literal {
    /// The literal's token.
    #[must_use]
    pub fn token(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().find(|t| !t.kind().is_trivia())
    }

    /// What it is.
    #[must_use]
    pub fn kind(&self) -> Option<LiteralKind> {
        match self.token()?.kind() {
            K::FloatLit => Some(LiteralKind::Float),
            K::VectorLit => Some(LiteralKind::Vector),
            // FTEF-14.81: one that starts with `__FUNC__` is the string its parts make.
            K::StringLit | K::Name => Some(LiteralKind::String),
            K::FrameRef => Some(LiteralKind::FrameRef),
            _ => None,
        }
    }
}

/// What a literal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiteralKind {
    /// A float (QC-4).
    Float,
    /// A vector (QC-5).
    Vector,
    /// A string (QC-6).
    String,
    /// A frame macro reference, a float once resolved (QC-8.5).
    FrameRef,
}

ast_node!(
    /// A name used as a value.
    NameRef
);

impl NameRef {
    /// The name: for `Scope::member` (FTEF-16.4), the member's.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        scoped_name(&self.0)
    }

    /// The scope of `Scope::member` (FTEF-16.4); `None` for a plain name.
    #[must_use]
    pub fn scope(&self) -> Option<SyntaxToken> {
        scope_of(&self.0)
    }
}

ast_node!(
    /// `(e)`.
    ParenExpr
);

impl ParenExpr {
    /// The expression inside.
    #[must_use]
    pub fn expr(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `!e`.
    NotExpr
);

impl NotExpr {
    /// The operand.
    #[must_use]
    pub fn operand(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `a OP b`.
    BinaryExpr
);

impl BinaryExpr {
    /// The operator's token; `None` for FTEQCC's `a -1`, whose operator is in the negative
    /// number (FTE-19.5).
    #[must_use]
    pub fn op_token(&self) -> Option<SyntaxToken> {
        self.0
            .child_tokens()
            .find(|t| BinaryOp::from_kind(t.kind()).is_some())
    }

    /// The operator. FTEQCC reads `a -1` as `a + -1` (FTE-19.5), so a binary expression with
    /// no operator token is [`BinaryOp::Add`].
    #[must_use]
    pub fn op(&self) -> Option<BinaryOp> {
        match self.op_token() {
            Some(token) => BinaryOp::from_kind(token.kind()),
            None => self.rhs().map(|_| BinaryOp::Add),
        }
    }

    /// The left operand.
    #[must_use]
    pub fn lhs(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The right operand.
    #[must_use]
    pub fn rhs(&self) -> Option<Expr> {
        children(&self.0).nth(1)
    }
}

/// A binary operator (QC-15.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<=`
    Le,
    /// `>=`
    Ge,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `=`
    Assign,
    /// `&&`
    And,
    /// `||`
    Or,
    /// `%` (FTEQCC, FTE-7).
    Rem,
    /// `^` (FTEQCC, FTE-19.1).
    BitXor,
    /// `<<` (FTEQCC, FTE-19.1).
    Shl,
    /// `>>` (FTEQCC, FTE-19.1).
    Shr,
    /// `+=` (FTEQCC, FTE-6).
    AddAssign,
    /// `-=` (FTEQCC, FTE-6).
    SubAssign,
    /// `*=` (FTEQCC, FTE-6).
    MulAssign,
    /// `/=` (FTEQCC, FTE-6).
    DivAssign,
    /// `&=` (FTEQCC, FTE-19.1).
    BitAndAssign,
    /// `|=` or `(+)` (FTEQCC, FTE-19.1, FTE-19.2).
    BitOrAssign,
    /// `&~=` or `(-)` (FTEQCC, FTE-19.1, FTE-19.2): clear the right side's bits.
    BitClearAssign,
    /// `^=` (FTEQCC, FTE-19.1).
    BitXorAssign,
    /// `<<=` (FTEQCC, FTE-19.1).
    ShlAssign,
    /// `>>=` (FTEQCC, FTE-19.1).
    ShrAssign,
    /// `,` (FTEQCC, FTEF-18.5): both sides evaluated, the right one kept.
    Comma,
    /// `*^`, or `**` under FTEQCC's `ssp` flag (FTEQCC, FTEF-13.24): a power.
    Pow,
    /// `><` (FTEQCC, FTEF-13.24): a vector cross product.
    Cross,
    /// `<=>` (FTEQCC, FTEF-13.24): a three-way comparison.
    Spaceship,
}

impl BinaryOp {
    const fn from_kind(kind: K) -> Option<Self> {
        Some(match kind {
            K::Star => Self::Mul,
            K::Slash => Self::Div,
            K::Amp => Self::BitAnd,
            K::Pipe => Self::BitOr,
            K::Plus => Self::Add,
            K::Minus => Self::Sub,
            K::EqEq => Self::Eq,
            K::NotEq => Self::Ne,
            K::LessEq => Self::Le,
            K::GreaterEq => Self::Ge,
            K::Less => Self::Lt,
            K::Greater => Self::Gt,
            K::Eq => Self::Assign,
            K::AndAnd => Self::And,
            K::OrOr => Self::Or,
            K::Percent => Self::Rem,
            K::Caret => Self::BitXor,
            K::Shl => Self::Shl,
            K::Shr => Self::Shr,
            K::PlusEq => Self::AddAssign,
            K::MinusEq => Self::SubAssign,
            K::StarEq => Self::MulAssign,
            K::SlashEq => Self::DivAssign,
            K::AndEq => Self::BitAndAssign,
            K::OrEq | K::SetBits => Self::BitOrAssign,
            K::AndNotEq | K::ClearBits => Self::BitClearAssign,
            K::CaretEq => Self::BitXorAssign,
            K::ShlEq => Self::ShlAssign,
            K::ShrEq => Self::ShrAssign,
            K::Comma => Self::Comma,
            K::StarCaret => Self::Pow,
            K::Cross => Self::Cross,
            K::Spaceship => Self::Spaceship,
            _ => return None,
        })
    }
}

ast_node!(
    /// `e.f`.
    FieldExpr
);

impl FieldExpr {
    /// The entity expression before `.` or the FTEQCC `->`.
    #[must_use]
    pub fn base(&self) -> Option<Expr> {
        around(&self.0, self.operator()).0
    }

    /// The field expression after `.` or the FTEQCC `->`.
    #[must_use]
    pub fn field(&self) -> Option<Expr> {
        around(&self.0, self.operator()).1
    }

    /// The operator between the two: the FTEQCC `->` when there is one, else `.`.
    fn operator(&self) -> K {
        if self.0.token_of(K::Arrow).is_some() {
            K::Arrow
        } else {
            K::Dot
        }
    }
}

ast_node!(
    /// `f(args)`.
    CallExpr
);

impl CallExpr {
    /// The function called.
    #[must_use]
    pub fn callee(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The arguments.
    #[must_use]
    pub fn args(&self) -> Option<ArgList> {
        child(&self.0)
    }
}

ast_node!(
    /// The arguments of a call.
    ArgList
);

impl ArgList {
    /// The arguments, in order; a named field's are [`ArgList::named`].
    pub fn args(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }

    /// Each argument's place, in order, `None` for one left empty (FTEF-32.9) and for a named
    /// field of `spawn`, which [`ArgList::named`] reads.
    #[must_use]
    pub fn slots(&self) -> Vec<Option<Expr>> {
        let mut slots = Vec::new();
        // The place being read, once a `(` or `,` opens it.
        let mut open: Option<Option<Expr>> = None;
        for element in self.0.children_with_tokens() {
            match element {
                SyntaxElement::Node(node) => {
                    if let (Some(slot), Some(expr)) = (open.as_mut(), Expr::cast(node)) {
                        *slot = Some(expr);
                    }
                }
                SyntaxElement::Token(token) => match token.kind() {
                    K::LParen => open = Some(None),
                    K::Comma => {
                        slots.push(open.take().flatten());
                        open = Some(None);
                    }
                    // `()` has no argument.
                    K::RParen => {
                        if let Some(slot) = open.take()
                            && (slot.is_some() || !slots.is_empty())
                        {
                            slots.push(slot);
                        }
                    }
                    _ => {}
                },
            }
        }
        if let Some(Some(expr)) = open {
            slots.push(Some(expr));
        }
        slots
    }

    /// The named fields of a `spawn` call, in order (FTEF-17.20).
    pub fn named(&self) -> impl Iterator<Item = NamedArg> {
        children(&self.0)
    }
}

ast_node!(
    /// `field: value` or `field = value` among `spawn`'s arguments (FTEF-17.20).
    NamedArg
);

impl NamedArg {
    /// The field's name.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().find(|t| !t.kind().is_trivia())
    }

    /// Whether `=` separates the name and the value, where `:` is expected.
    #[must_use]
    pub fn equals(&self) -> bool {
        self.0.child_tokens().any(|t| t.kind() == K::Eq)
    }

    /// The value the field is given.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `e++` or `e--` (FTE-5).
    PostfixExpr
);

impl PostfixExpr {
    /// The operand (FTE-5.1).
    #[must_use]
    pub fn operand(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `cond ? a : b` (FTE-8).
    TernaryExpr
);

impl TernaryExpr {
    /// The condition (FTE-8.1).
    #[must_use]
    pub fn condition(&self) -> Option<Expr> {
        around(&self.0, K::Question).0
    }

    /// The arm chosen when the condition holds, and the arm chosen otherwise (FTE-8.1). FTEQCC's
    /// `a ?: b` has no middle arm: the condition's value is chosen (FTEF-18.11).
    #[must_use]
    pub fn arms(&self) -> (Option<Expr>, Option<Expr>) {
        let mut question = false;
        let mut colon = false;
        let mut middle = None;
        let mut otherwise = None;
        for element in self.0.children_with_tokens() {
            match element {
                SyntaxElement::Token(token) if token.kind() == K::Question => question = true,
                SyntaxElement::Token(token) if token.kind() == K::Colon => colon = question,
                SyntaxElement::Token(_) => {}
                SyntaxElement::Node(node) => {
                    if colon {
                        otherwise = otherwise.or_else(|| Expr::cast(node));
                    } else if question {
                        middle = middle.or_else(|| Expr::cast(node));
                    }
                }
            }
        }
        (middle, otherwise)
    }
}

ast_node!(
    /// `e[i]` (FTE-13).
    IndexExpr
);

impl IndexExpr {
    /// The base expression being subscripted (FTE-13.2).
    #[must_use]
    pub fn base(&self) -> Option<Expr> {
        around(&self.0, self.split()).0
    }

    /// The index expression inside `[ ]`; after `^`, the `[...]` as a vector (FTEF-24.18).
    #[must_use]
    pub fn index(&self) -> Option<Expr> {
        around(&self.0, self.split()).1
    }

    /// The `^` of `e^[f]` under `qccx` (FTEF-24.18).
    #[must_use]
    pub fn caret(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Caret)
    }

    /// The token between the base and the index.
    fn split(&self) -> K {
        if self.caret().is_some() {
            K::Caret
        } else {
            K::LBracket
        }
    }
}

ast_node!(
    /// `-e`, `+e` or `~e` (FTE-19.4).
    UnaryExpr
);

impl UnaryExpr {
    /// The operator.
    #[must_use]
    pub fn op(&self) -> Option<UnaryOp> {
        self.0.child_tokens().find_map(|t| match t.kind() {
            K::Minus => Some(UnaryOp::Neg),
            K::Plus => Some(UnaryOp::Plus),
            K::Tilde => Some(UnaryOp::BitNot),
            K::PlusPlus => Some(UnaryOp::PreIncrement),
            K::MinusMinus => Some(UnaryOp::PreDecrement),
            K::Amp => Some(UnaryOp::AddressOf),
            K::Star => Some(UnaryOp::Deref),
            K::At => Some(UnaryOp::AsString),
            K::Name if t.text() == LENGTH_OPERATOR.as_bytes() => Some(UnaryOp::Length),
            _ => None,
        })
    }

    /// The operand.
    #[must_use]
    pub fn operand(&self) -> Option<Expr> {
        child(&self.0)
    }
}

/// A prefix operator of FTEQCC (FTE-19.4, FTEF-16.7, FTEF-19.26).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// `-`: negation.
    Neg,
    /// `+`: the operand unchanged.
    Plus,
    /// `~`: bitwise not.
    BitNot,
    /// `++e`: the operand incremented and stored (FTEF-16.7).
    PreIncrement,
    /// `--e`: the operand decremented and stored (FTEF-16.7).
    PreDecrement,
    /// `&e`: the operand's address (FTEF-16.7).
    AddressOf,
    /// `*e`: what the operand points at (FTEF-16.7).
    Deref,
    /// `@e` under `qccx`: the operand read as a string (FTEF-19.26).
    AsString,
    /// GMQCC's `_length e`: a constant string's length or an initialised array's elements
    /// (GMQ-28.1).
    Length,
}

ast_node!(
    /// `(type) e` (FTE-19.6).
    CastExpr
);

impl CastExpr {
    /// The type cast to.
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        child(&self.0)
    }

    /// The value cast.
    #[must_use]
    pub fn operand(&self) -> Option<Expr> {
        child(&self.0)
    }
}

ast_node!(
    /// `[x, y, z]` (FTEF-16.3).
    VectorExpr
);

impl VectorExpr {
    /// The component expressions, in order.
    pub fn elements(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }
}

ast_node!(
    /// `sizeof` and a type or an expression (FTEF-18.12).
    SizeofExpr
);

impl SizeofExpr {
    /// The type it measures, when it is given a type (FTEF-18.12).
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        child(&self.0)
    }

    /// The expression it measures, when it is given one (FTEF-18.12).
    #[must_use]
    pub fn operand(&self) -> Option<Expr> {
        child(&self.0)
    }
}
