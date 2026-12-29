// SPDX-License-Identifier: GPL-3.0-or-later

//! Structs, classes, enums and accessors.

use super::{AstNode, Declaration, Declarator, Expr, FunctionBody, Type, child, children};
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxNode, SyntaxToken};

ast_node!(
    /// `struct Name { fields };` or `union Name { ... };` (FTEF-6).
    StructDecl
);

impl StructDecl {
    /// The variables `struct { ... } a, *b;` declares (FTEF-6.1).
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }

    /// The struct's tag.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0
            .children()
            .find(|n| n.kind() == K::StructType)
            .and_then(|n| n.token_of(K::Name))
    }

    /// The field nodes, in order.
    pub fn fields(&self) -> impl Iterator<Item = SyntaxNode> {
        self.0.descendants().filter(|n| n.kind() == K::StructField)
    }
}

ast_node!(
    /// `class Name [: Parent] { members };` (FTEF-9).
    ClassDecl
);

impl ClassDecl {
    /// The class's name.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// The parent class's name, after `:` (FTEF-9.1).
    #[must_use]
    pub fn parent(&self) -> Option<SyntaxToken> {
        self.0
            .child_tokens()
            .skip_while(|t| t.kind() != K::Colon)
            .find(|t| t.kind() == K::Name)
    }

    /// Whether the class has a body, so it is no forward declaration.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn has_body(&self) -> bool {
        self.0.token_of(K::LBrace).is_some()
    }

    /// The member declarations, in order (FTEF-9.2, FTEF-9.3).
    pub fn members(&self) -> impl Iterator<Item = Declaration> {
        children(&self.0)
    }

    /// The `get` and `set` members (FTEF-10.3).
    #[cfg(test)]
    pub(crate) fn accessor_members(&self) -> impl Iterator<Item = AccessorMember> {
        children(&self.0)
    }

    /// The variables declared with the class as their type, `class C { ... } a, *b;`
    /// (FTEF-9.8).
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// `enum ... { ... };` (FTE-15).
    EnumDecl
);

impl EnumDecl {
    /// The enum's type name, `enum Name { ... }` or `enum class Name ...` (FTE-15.4); `None`
    /// for an anonymous enum.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        // The base type after `:` and the enumerators after `{` are nodes of their own, so
        // the enum's own tokens hold no other name.
        self.0
            .child_tokens()
            .filter(|t| t.kind() == K::Name)
            .find(|t| t.text_lossless() != "class")
    }

    /// The enumerators, in order (FTE-15.1).
    pub fn enumerators(&self) -> impl Iterator<Item = SyntaxNode> {
        self.0.children().filter(|n| n.kind() == K::Enumerator)
    }

    /// The variables `enum E { ... } a, *b;` declares at file level (FTEF-8.5).
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// `accessor Name : Base { members };` (FTEF-10).
    AccessorDecl
);

impl AccessorDecl {
    /// The accessor type's name.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// The members, in order.
    pub fn members(&self) -> impl Iterator<Item = AccessorMember> {
        children(&self.0)
    }

    /// The variables declared with the accessor as their type (FTEF-10.1).
    pub fn declarators(&self) -> impl Iterator<Item = Declarator> {
        children(&self.0)
    }
}

ast_node!(
    /// A `get` or `set` member of an accessor (FTEF-10.2).
    AccessorMember
);

impl AccessorMember {
    /// The words before the type, the qualifiers and `get` or `set`, as the parser took them, in
    /// any case and in a class with a `__` (FTEF-20.11, FTEF-10.10), and the names after them.
    fn words(&self) -> (Vec<SyntaxToken>, Vec<SyntaxToken>) {
        const WORDS: [&str; 10] = [
            "nonvirtual",
            "virtual",
            "static",
            "const",
            "var",
            "ignore",
            "strip",
            "inline",
            "get",
            "set",
        ];
        let names: Vec<SyntaxToken> = self
            .0
            .child_tokens()
            .filter(|t| t.kind() == K::Name)
            .collect();
        let before_type = self.ty().map_or(usize::MAX, |t| t.syntax().span().start);
        let lead = names
            .iter()
            .take_while(|t| {
                t.span().start < before_type && WORDS.iter().any(|word| is_word(t, word))
            })
            .count();
        let (words, rest) = names.split_at(lead);
        (words.to_vec(), rest.to_vec())
    }

    /// The word `word` among those before the type, such as `virtual` or `static` (FTEF-10.10).
    #[must_use]
    pub fn word(&self, word: &str) -> Option<SyntaxToken> {
        self.words().0.into_iter().find(|t| is_word(t, word))
    }

    /// The member's name, if it has one: the name after `inline`, `get` or `set` and the
    /// type.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.words().1.into_iter().next()
    }

    /// The member's type, before its name (FTEF-10.3).
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        child(&self.0)
    }

    /// Whether it is a `set` member: `set` is among its words (`isset`).
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.word("set").is_some()
    }

    /// The index parameter's type in `[Type name]`, if any.
    #[must_use]
    pub fn index_ty(&self) -> Option<Type> {
        self.0
            .children()
            .find(|n| n.kind() == K::ArraySuffix)
            .and_then(|n| n.children().find_map(Type::cast))
    }

    /// The index parameter's name in `[Type name]`, if any.
    #[must_use]
    pub fn index_name(&self) -> Option<SyntaxToken> {
        self.0
            .children()
            .find(|n| n.kind() == K::ArraySuffix)
            .and_then(|n| n.token_of(K::Name))
    }

    /// The body of `= { ... }`.
    #[must_use]
    pub fn body(&self) -> Option<FunctionBody> {
        child(&self.0)
    }

    /// The value of `= function`.
    #[must_use]
    pub fn value(&self) -> Option<Expr> {
        child(&self.0)
    }
}

/// Whether `token` is the accessor word `word`, in any case and with a `__` (FTEF-20.11).
fn is_word(token: &SyntaxToken, word: &str) -> bool {
    let text = token.text_lossless();
    text.strip_prefix("__")
        .unwrap_or(&text)
        .eq_ignore_ascii_case(word)
}
