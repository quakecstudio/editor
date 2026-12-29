// SPDX-License-Identifier: GPL-3.0-or-later

//! Files and their declarations.
//!
//! The FTEQCC limits quoted here, such as the length of a builtin's engine name (FTE-23.6), are
//! read from fte-team/fteqw for facts only: no function of it is ported into this file, so it
//! carries no `Ported from` header (ADR-0017).

use super::{
    AstNode, Block, Expr, Literal, ParamList, Type, child, children, scope_of, scoped_name,
};
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxNode, SyntaxToken};

/// The bytes of an engine name FTEQCC keeps: `QC_strlcpy` into `char fname[256]` in
/// `QCC_PR_ParseInitializerType_Internal` (`qcc_pr_comp.c`,
/// fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e) copies at most 255 (FTE-23.6).
const FTEQCC_MAX_ENGINE_NAME: usize = 255;

ast_node!(
    /// A whole file.
    SourceFile
);

impl SourceFile {
    /// The file-level declarations, in order, those of an `extern` block among them in its
    /// place (FTEF-21.17).
    pub fn declarations(&self) -> impl Iterator<Item = Declaration> {
        self.items().into_iter().filter_map(Declaration::cast)
    }

    /// The file-level items, in order: each node a definition is, the items of an `extern`
    /// block in its place rather than the block (FTEF-21.17).
    #[must_use]
    pub fn items(&self) -> Vec<SyntaxNode> {
        let mut items = Vec::new();
        flatten_externs(&self.0, &mut items);
        items
    }

    /// The directive lines between declarations.
    #[cfg(test)]
    pub(crate) fn directives(&self) -> impl Iterator<Item = Directive> {
        children(&self.0)
    }
}

ast_node!(
    /// A preprocessor directive line (QC-9.1).
    Directive
);

ast_node!(
    /// A file-level declaration (QC-11.1).
    Declaration
);

impl Declaration {
    /// The declared type.
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        decl_type(&self.0)
    }

    /// The declared names, in order.
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// `local` and a declaration (QC-11.10).
    LocalDecl
);

impl LocalDecl {
    /// The `local` keyword; `None` when it is missing (an error).
    #[must_use]
    pub fn local_token(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::LocalKw)
    }

    /// The declared type.
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        decl_type(&self.0)
    }

    /// The declared names, in order.
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// One name of a declaration and its initialiser.
    Declarator
);

impl Declarator {
    /// The declared name: for `Class::member` (FTEF-9.4), the member's.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        scoped_name(&self.0)
    }

    /// The class of a `Class::member` declarator (FTEF-9.4); `None` for a plain name.
    #[must_use]
    pub fn scope(&self) -> Option<SyntaxToken> {
        scope_of(&self.0)
    }

    /// How many `*` come before the name and any `(`: `T *p` declares a pointer (FTEF-4.1).
    #[must_use]
    pub fn pointer_depth(&self) -> usize {
        head_stars(&self.0)
    }

    /// The parameter lists before the name, each a function returning the type so far
    /// (FTEF-21.7).
    #[must_use]
    pub fn prefix_params(&self) -> Vec<ParamList> {
        prefix_lists(&self.0, self.name().as_ref())
    }

    /// For C's function pointer `(*name)(params)`, how many `*` the parentheses hold before the
    /// name (FTEF-21.7); `None` for any other declarator.
    #[must_use]
    pub fn pointer_form(&self) -> Option<usize> {
        pointer_form(&self.0)
    }

    /// The array suffixes after the name (FTE-13.1, FTEF-5).
    pub fn array_suffixes(&self) -> impl Iterator<Item = SyntaxNode> {
        self.0.children().filter(|n| n.kind() == K::ArraySuffix)
    }

    /// What follows `=`, or the body of a function declarator written without `=`
    /// (FTE-17.2).
    #[must_use]
    pub fn initializer(&self) -> Option<Initializer> {
        child(&self.0)
    }

    /// The parameters of an FTEQCC C-style function declarator `rettype name(params)`
    /// (FTE-17.1), or of C's function pointer `(*name)(params)` (FTEF-21.7): the list after the
    /// name; `None` for every other declarator.
    #[must_use]
    pub fn params(&self) -> Option<ParamList> {
        suffix_list(&self.0, self.name().as_ref())
    }
}

ast_node!(
    /// `typedef struct { ... } Name;` (FTE-14).
    TypedefDecl
);

impl TypedefDecl {
    /// The declarators, in order: each defines a type (FTEF-7.3).
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// `extern` and a string, and a `{ }` block of definitions or one definition (FTEF-21.17).
    ExternBlock
);

impl ExternBlock {
    /// What the block holds, in order: each node a definition is, a nested block's in its place
    /// (FTEF-21.17).
    #[must_use]
    pub fn items(&self) -> Vec<SyntaxNode> {
        let mut items = Vec::new();
        flatten_externs(&self.0, &mut items);
        items
    }
}

ast_node!(
    /// `[[ ... ]]` among a declaration's qualifiers (FTEF-21.9).
    AttributeList
);

impl AttributeList {
    /// The attributes, in order.
    pub fn attributes(&self) -> impl Iterator<Item = Attribute> {
        children(&self.0)
    }
}

ast_node!(
    /// One attribute of an [`AttributeList`] (FTEF-21.9).
    Attribute
);

impl Attribute {
    /// The attribute's name: its first token.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().find(|t| !t.kind().is_trivia())
    }

    /// The tokens after the name, up to the attribute's end, trivia aside: an argument list
    /// `( ... )` for `alias` and `__deprecated`.
    pub fn arguments(&self) -> impl Iterator<Item = SyntaxToken> {
        self.0
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .skip(1)
    }
}

ast_node!(
    /// `[N]` or `[]` after a declared name or a parameter's (FTE-13.1, FTEF-15.3).
    ArraySuffix
);

impl ArraySuffix {
    /// Whether it is `[]`, with no size.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.children().next().is_none()
    }
}

ast_enum!(
    /// What follows `=` in a declarator.
    Initializer {
        /// A function body (QC-13.1).
        Body(FunctionBody),
        /// A builtin number (QC-13.3).
        Builtin(Builtin),
        /// An array or struct initialiser `{ ... }` (FTE-13, FTE-14).
        Aggregate(AggregateInit),
        /// A constant (QC-11.3).
        Value(Expr),
    }
);

ast_node!(
    /// `{ a, b, ... }` (FTE-13, FTE-14).
    AggregateInit
);

impl AggregateInit {
    /// The elements of the initialiser, in order (FTE-13.1, FTE-14.3). A nested aggregate is
    /// not an [`Expr`], so only the expression elements are returned here.
    pub fn elements(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }

    /// The member each element of designated braces names, `{ .a = 1, .b = 2 }`, in the
    /// elements' order (FTEF-19.64): the name after each `.` that is the braces' own token.
    /// Empty for braces that name none.
    #[must_use]
    pub fn designated_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut after_dot = false;
        for token in self.0.child_tokens() {
            match token.kind() {
                kind if kind.is_trivia() => {}
                crate::SyntaxKind::Dot => after_dot = true,
                crate::SyntaxKind::Name if after_dot => {
                    names.push(token.text_lossless());
                    after_dot = false;
                }
                _ => after_dot = false,
            }
        }
        names
    }
}

ast_node!(
    /// A function's state header and block (QC-13.1).
    FunctionBody
);

impl FunctionBody {
    /// The `[frame, next]` header, if any.
    #[must_use]
    pub fn state(&self) -> Option<State> {
        child(&self.0)
    }

    /// The block.
    #[must_use]
    pub fn block(&self) -> Option<Block> {
        child(&self.0)
    }
}

ast_node!(
    /// `[frame, next]` (QC-13.6).
    State
);

impl State {
    /// The frame: a float literal or frame macro reference.
    #[must_use]
    pub fn frame(&self) -> Option<Literal> {
        child(&self.0)
    }

    /// The next think function's name, when it is written as a name (QC-13.6). An FTEQCC
    /// frame cycle (FTEF-18.43) has none, and a next function written as another expression
    /// (FTEF-18.3) is among [`State::exprs`].
    #[must_use]
    pub fn next(&self) -> Option<SyntaxToken> {
        if self.is_cycle() {
            return None;
        }
        self.0.token_of(K::Name)
    }

    /// Whether this is an FTEQCC frame cycle, `[++ first .. last]` or `[-- first .. last]`
    /// (FTEF-18.43).
    #[must_use]
    pub fn is_cycle(&self) -> bool {
        self.0.token_of(K::DotDot).is_some()
    }

    /// The expressions of the header: the frame and, unless it is a name, the next function
    /// (FTEF-18.3); or a cycle's first and last frames (FTEF-18.43).
    pub fn exprs(&self) -> impl Iterator<Item = Expr> {
        children(&self.0)
    }
}

ast_node!(
    /// `#number` (QC-13.3).
    Builtin
);

impl Builtin {
    /// What the initialiser binds in `dialect` (FTE-17.5, FTE-17.6, ENGT-4.14): its number
    /// literal's `binum` ([`crate::builtin_binum`]), [`Binding::Name`] when that is 0 or a
    /// string or name stands in place of the number; `None` when it binds nothing.
    #[must_use]
    pub fn binding(&self, dialect: crate::Dialect) -> Option<Binding> {
        let binum = match self.number() {
            Some(token) => crate::builtin_binum(&token.text_lossless(), dialect)?,
            None => {
                let named = self
                    .0
                    .child_tokens()
                    .any(|t| matches!(t.kind(), K::StringLit | K::Name));
                return named.then_some(Binding::Name);
            }
        };
        Some(if binum == 0 {
            Binding::Name
        } else {
            Binding::Number(binum)
        })
    }

    /// GMQCC's builtin number written as a constant expression (GMQ-15.2).
    #[must_use]
    pub fn expression(&self) -> Option<Expr> {
        child(&self.0)
    }

    /// The builtin number: a float literal or frame macro reference.
    #[must_use]
    pub fn number(&self) -> Option<SyntaxToken> {
        self.0
            .child_tokens()
            .find(|t| matches!(t.kind(), K::FloatLit | K::FrameRef))
    }

    /// The engine name an FTEQCC builtin initialiser binds: the name after `#number:` or `:`
    /// (FTE-17.4, FTE-17.5), or the value of the strings after `#` or `:` (FTE-17.5), joined
    /// as FTEQCC's lexer joins adjacent strings and their escapes read as it reads them
    /// (FTE-23.5), up to the first NUL byte; an empty string names nothing, so the name after it
    /// is the one. The name is kept to the 255 bytes of FTEQCC's `fname` (FTE-23.6), each byte
    /// one `char` (Latin-1), as FTEQCC compares names byte for byte. The strings are read with
    /// `flags`, the compiler flags they were lexed with (FTEF-12.12, FTEF-19.23).
    #[must_use]
    pub fn engine_name(&self, flags: qc_lexer::LexFlags) -> Option<String> {
        let mut joined = Vec::new();
        let mut name = None;
        for token in self.0.child_tokens() {
            match token.kind() {
                // FTEF-13.7: a part may have a prefix, an `L` among them after another part.
                K::StringLit => {
                    // FTEF-14.56: a NUL byte of the file is a space in the loader's text.
                    let text: Vec<u8> = token
                        .text()
                        .iter()
                        .map(|&byte| if byte == 0 { b' ' } else { byte })
                        .collect();
                    if let Some(bytes) = qc_lexer::fteqcc_string_bytes(&text, flags) {
                        joined.extend_from_slice(&bytes);
                    }
                }
                K::Name => name = Some(token),
                _ => {}
            }
        }
        // FTE-23.6: `QC_strlcpy` copies a C string, which ends at its first NUL.
        if let Some(end) = joined.iter().position(|&b| b == 0) {
            joined.truncate(end);
        }
        let bytes = if joined.is_empty() {
            name?.text().to_vec()
        } else {
            joined
        };
        let kept = bytes.get(..FTEQCC_MAX_ENGINE_NAME).unwrap_or(&bytes);
        Some(qs_bytes::latin1(kept))
    }
}

/// What a builtin initialiser binds its function to (FTE-17.5, FTE-17.6, ENGT-4.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// The builtin of this number, `binum`, which is not 0.
    Number(i32),
    /// The builtin of its engine name: `binum` 0, from a number that reads as 0 or from a
    /// string or name in place of the number.
    Name,
}

/// Pushes the children of `node` onto `out`, those of each `extern` block in its place.
fn flatten_externs(node: &SyntaxNode, out: &mut Vec<SyntaxNode>) {
    for child in node.children() {
        if child.kind() == K::ExternBlock {
            flatten_externs(&child, out);
        } else {
            out.push(child);
        }
    }
}

/// What a declaration's members are, shared by [`Declaration`] and [`LocalDecl`].
fn decl_type(node: &SyntaxNode) -> Option<Type> {
    child(node)
}

/// How many `*` tokens of `node` come before its first name and `(` (FTEF-4.1, FTEF-21.7).
fn head_stars(node: &SyntaxNode) -> usize {
    node.child_tokens()
        .take_while(|t| !matches!(t.kind(), K::Name | K::LParen))
        .filter(|t| t.kind() == K::Star)
        .count()
}

/// The `ParamList` children of `node` before the token `name` (FTEF-21.7).
fn prefix_lists(node: &SyntaxNode, name: Option<&SyntaxToken>) -> Vec<ParamList> {
    let end = name.map_or(0, |t| t.span().start);
    node.children()
        .filter(|n| n.span().end <= end)
        .filter_map(ParamList::cast)
        .collect()
}

/// The first `ParamList` child of `node` after the token `name`.
fn suffix_list(node: &SyntaxNode, name: Option<&SyntaxToken>) -> Option<ParamList> {
    let start = name?.span().end;
    node.children()
        .filter(|n| n.span().start >= start)
        .find_map(ParamList::cast)
}

/// For C's function pointer `(*name)`, the `*` tokens between the `(` and the name; `None` when
/// no `(` token of `node` comes before its first name (FTEF-21.7).
fn pointer_form(node: &SyntaxNode) -> Option<usize> {
    let mut tokens = node
        .child_tokens()
        .skip_while(|t| t.kind() != K::LParen && t.kind() != K::Name);
    if tokens.next()?.kind() != K::LParen {
        return None;
    }
    Some(
        tokens
            .take_while(|t| t.kind() != K::Name)
            .filter(|t| t.kind() == K::Star)
            .count(),
    )
}
