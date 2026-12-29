// SPDX-License-Identifier: GPL-3.0-or-later

//! A typed view of the tree.
//!
//! Each type wraps a [`SyntaxNode`] of one kind and names its parts. Every accessor returns
//! an `Option` or an iterator: the tree of a file with errors may lack any part.

use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxElement, SyntaxNode, SyntaxToken};

/// GMQCC's length operator, a name its lexer makes an operator (`else if (!strcmp(v,
/// "_length")) { lex->tok.ttype = TOKEN_OPERATOR; }`, GMQ-28.1).
pub const LENGTH_OPERATOR: &str = "_length";

/// A typed view of a node.
pub trait AstNode: Sized {
    /// Whether a node of `kind` can be viewed as `Self`.
    fn can_cast(kind: K) -> bool;
    /// The view of `node`, if its kind fits.
    fn cast(node: SyntaxNode) -> Option<Self>;
    /// The node.
    fn syntax(&self) -> &SyntaxNode;
}

macro_rules! ast_node {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(SyntaxNode);

        impl AstNode for $name {
            fn can_cast(kind: K) -> bool {
                kind == K::$name
            }

            fn cast(node: SyntaxNode) -> Option<Self> {
                Self::can_cast(node.kind()).then_some(Self(node))
            }

            fn syntax(&self) -> &SyntaxNode {
                &self.0
            }
        }
    };
}

macro_rules! ast_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident($node:ident)),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant($node),)*
        }

        impl AstNode for $name {
            fn can_cast(kind: K) -> bool {
                $($node::can_cast(kind))||*
            }

            fn cast(node: SyntaxNode) -> Option<Self> {
                $(if $node::can_cast(node.kind()) {
                    return $node::cast(node).map(Self::$variant);
                })*
                None
            }

            fn syntax(&self) -> &SyntaxNode {
                match self {
                    $(Self::$variant(node) => node.syntax(),)*
                }
            }
        }
    };
}

fn child<N: AstNode>(node: &SyntaxNode) -> Option<N> {
    node.children().find_map(N::cast)
}

fn children<N: AstNode>(node: &SyntaxNode) -> impl Iterator<Item = N> {
    node.children().filter_map(N::cast)
}

/// The `N` children before and after the first child token of kind `split`.
fn around<N: AstNode>(node: &SyntaxNode, split: K) -> (Option<N>, Option<N>) {
    let mut before = None;
    let mut after = None;
    let mut seen = false;
    for element in node.children_with_tokens() {
        match element {
            SyntaxElement::Token(token) if token.kind() == split => seen = true,
            SyntaxElement::Token(_) => {}
            SyntaxElement::Node(child) => {
                if let Some(n) = N::cast(child) {
                    if seen {
                        after = after.or(Some(n));
                    } else {
                        before = Some(n);
                    }
                }
            }
        }
    }
    (before, after)
}

/// The name of a possibly scoped name `Name` or `Scope::Name` among `node`'s tokens: the name
/// after the last `::` (FTEF-9.4, FTEF-16.4). A declarator or a name reference holds one name,
/// or names joined by `::`, so it is the last name.
fn scoped_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.child_tokens().filter(|t| t.kind() == K::Name).last()
}

/// The scope of a scoped name `Scope::Name`: the name before the first `::`.
fn scope_of(node: &SyntaxNode) -> Option<SyntaxToken> {
    let mut last_name = None;
    for token in node.child_tokens() {
        match token.kind() {
            K::ColonColon => return last_name,
            K::Name => last_name = Some(token),
            _ => {}
        }
    }
    None
}

// The macros above come first: the modules use them.
mod declaration;
mod expression;
mod reacc;
mod statement;
mod structure;
mod types;

pub use declaration::{
    AggregateInit, ArraySuffix, Attribute, AttributeList, Binding, Builtin, Declaration,
    Declarator, Directive, ExternBlock, FunctionBody, Initializer, LocalDecl, SourceFile, State,
    TypedefDecl,
};
pub use expression::{
    ArgList, BinaryExpr, BinaryOp, CallExpr, CastExpr, Expr, FieldExpr, IndexExpr, Literal,
    LiteralKind, NameRef, NamedArg, NotExpr, ParenExpr, PostfixExpr, SizeofExpr, TernaryExpr,
    UnaryExpr, UnaryOp, VectorExpr,
};
pub use reacc::{
    ReaccCodeSys, ReaccField, ReaccFunction, ReaccFunctionName, ReaccLine, ReaccNumber, ReaccVar,
};
pub use statement::{
    AsmStmt, Block, BreakStmt, CaseLabel, ContinueStmt, DoStmt, EmptyStmt, ExitStmt, ExprStmt,
    ForStmt, GotoStmt, IfStmt, LabelStmt, LoopStmt, Negation, ReturnStmt, StateStmt, Stmt,
    SwitchStmt, ThinktimeStmt, UsingAlias, UsingStmt, WhileStmt,
};
pub use structure::{AccessorDecl, AccessorMember, ClassDecl, EnumDecl, StructDecl};
pub use types::{
    DefaultValue, FieldType, FunctionType, Param, ParamList, PointerType, SimpleType,
    SimpleTypeKind, Type,
};
