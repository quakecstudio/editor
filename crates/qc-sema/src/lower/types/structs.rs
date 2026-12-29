// SPDX-License-Identifier: GPL-3.0-or-later

//! Structs and unions: their members, and where a struct written in a body can be named.

use std::rc::Rc;

use qc_diag::Span;
use qc_syntax::ast::AstNode as _;
use qc_syntax::{Dialect, SyntaxKind, SyntaxNode, ast};

use super::classes::MemberSize;
use super::enums::{IntConst, integer_width};
use super::{Cx, token_text};
use crate::check::SizeReader;
use crate::lower::decl::literal::LiteralValue;
use crate::lower::expr::{RawUse, lower_expr};
use crate::ty::Type;

/// A `struct` or `union` as `QCC_PR_ParseStruct` reads it (FTEF-6, FTEF-6.7): its tag, its
/// parent and its members, wherever the type is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawStruct {
    /// Where the keyword stands, which orders the struct among the declarations.
    pub at: usize,
    /// The byte offset just after the `}` or the tag, where the type is made.
    pub end: usize,
    /// The tag's span, else the keyword's.
    pub span: Span,
    /// The tag; `None` for an anonymous struct or union.
    pub name: Option<String>,
    /// The tag the type table keys it by: the one written, else [`crate::FileId::anonymous_tag`]
    /// where its keyword stands, a type of its own (FTEF-6.12).
    pub tag: String,
    /// Whether it is a `union`.
    pub union: bool,
    /// The parent a struct names after `:`, with its span.
    pub parent: Option<(String, Span)>,
    /// Whether it has a body, so it defines the type; `struct Name` alone names one.
    pub body: bool,
    /// Where the type lasts: a file's to the module's end, a block's to its `}` (FTEF-6.37).
    pub scope: StructScope,
    /// The members, in order, of the body.
    pub members: Vec<StructMember>,
    /// Whether the file writes it or it is an array type (FTEF-5.2).
    pub origin: StructOrigin,
}

/// Where a struct or union comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StructOrigin {
    /// The file writes it.
    Written,
    /// `QCC_GenArrayType` makes it for a dimension after an array's first: a union of one
    /// unnamed member (FTEF-5.2).
    ArrayType,
}

/// One member of a [`RawStruct`] (FTEF-6.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StructMember {
    /// The name; empty for an anonymous member.
    pub name: String,
    /// The name's span, else the member's.
    pub span: Span,
    /// The member's type, with the `*`s and parameter list of its declarator.
    pub ty: Type,
    /// The text of its array suffixes, in order.
    pub array: Vec<String>,
    /// The width after `:`, when the member is a bitfield: the number when it is a literal,
    /// else `None` inside `Some`.
    pub bits: Option<Option<u32>>,
    /// Whether `static` qualifies it, so it is a global and no member.
    pub is_static: bool,
    /// Whether `virtual` qualifies it, so a function member is defined as `Struct::member`
    /// and needs a body (FTEF-19.41).
    pub is_virtual: bool,
    /// Whether the member has a body or value after `=`.
    pub initialized: bool,
    /// The names a bitfield's width uses, `QCC_PR_IntConstExpr()`'s (FTEF-6.9).
    pub width_uses: Vec<RawUse>,
    /// Whether the width is an integer constant: a literal with no fraction, or an
    /// expression; "Value is not an integer constant" otherwise (FTEF-6.9).
    pub width_integer: bool,
    /// The width's value as `QCC_PR_IntConstExpr` reads it, when it is a bitfield (FTEF-6.9).
    pub width_const: Option<IntConst>,
    /// Each array suffix's size as `QCC_PR_IntConstExpr` reads it (FTEF-6.36).
    pub sizes: Vec<IntConst>,
    /// Each array suffix's expression, which the check stage folds when it is a name or another
    /// expression (FTEF-6.36).
    pub size_sources: Vec<Option<MemberSize>>,
    /// An anonymous struct or union member's own members, which an access finds through it
    /// (FTEF-6.42).
    pub nested: Vec<StructMember>,
}

impl StructMember {
    /// Its elements, `arraysize`, 1 for no array: the product of its sizes, each a number.
    pub(crate) fn elements(&self) -> Option<u32> {
        self.sizes
            .iter()
            .try_fold(1_u32, |count, size| count.checked_mul(size.size()?))
    }
}

/// The members of the anonymous struct or union the member `field` is (FTEF-6.42).
fn anonymous_members(field: &SyntaxNode, cx: Cx<'_>) -> Vec<StructMember> {
    field
        .descendants()
        .find(|n| n.kind() == SyntaxKind::StructType)
        .and_then(|n| lower_struct(&n, cx))
        .map_or_default(|st| st.members)
}

/// Each array suffix's size of the struct member `field` (FTEF-6.36).
fn array_sizes(field: &SyntaxNode, cx: Cx<'_>) -> Vec<IntConst> {
    field
        .children()
        .filter(|n| n.kind() == SyntaxKind::ArraySuffix)
        .map(|n| {
            n.children()
                .find_map(ast::Expr::cast)
                .map_or(IntConst::Unfolded, |e| IntConst::of(&e, cx))
        })
        .collect()
}

/// One size of an array after its first, which makes its type an array type (FTEF-5.2): the
/// size as `QCC_PR_IntConstExpr` reads it, the expression the check stage folds when it is a
/// name or another expression, and the suffix as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InnerDim {
    /// The size as read.
    pub size: IntConst,
    /// The expression to fold.
    pub source: Option<MemberSize>,
    /// The suffix as written, `[N]`.
    pub written: String,
}

impl InnerDim {
    /// The size of the suffix `suffix`, read by `reader`.
    pub(in crate::lower) fn of(suffix: &SyntaxNode, reader: SizeReader, cx: Cx<'_>) -> Self {
        let expr = suffix.children().find_map(ast::Expr::cast);
        Self {
            size: expr
                .as_ref()
                .map_or(IntConst::Unfolded, |e| IntConst::of(e, cx)),
            source: expr.map(|e| MemberSize::of_expr(e, reader, cx)),
            written: token_text(suffix),
        }
    }

    /// The suffix as the array type's name writes it: `[N]` of the number, else as written.
    pub(in crate::lower) fn label(&self) -> String {
        match &self.size {
            IntConst::Integer(n) => format!("[{n}]"),
            IntConst::NotInteger | IntConst::Name(_) | IntConst::Unfolded => self.written.clone(),
        }
    }
}

/// Each array suffix's expression of the struct member `field`, to fold (FTEF-6.36).
fn size_sources(field: &SyntaxNode, cx: Cx<'_>) -> Vec<Option<MemberSize>> {
    field
        .children()
        .filter(|n| n.kind() == SyntaxKind::ArraySuffix)
        .map(|n| {
            n.children()
                .find_map(ast::Expr::cast)
                .map(|e| MemberSize::of_expr(e, SizeReader::IntConstExpr, cx))
        })
        .collect()
}

/// Where a struct or union's type lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StructScope {
    /// Written outside any function: to the module's end.
    File,
    /// Written in a function's body: to the `}` of its block, at `end`, where
    /// `QCC_PR_ParseStatement` takes the types made since the `{` out of `typedeftable`
    /// (FTEF-6.37).
    Block {
        /// The byte offset just after the block's `}`.
        end: usize,
    },
}

impl StructScope {
    /// The end of the block a body's struct lasts to; `None` for a file's.
    pub(crate) fn block_end(self) -> Option<usize> {
        match self {
            Self::File => None,
            Self::Block { end } => Some(end),
        }
    }
}

/// A struct or union with a tag and a body that a function's body writes: from its keyword to
/// its block's `}` the tag names it, a type of its own that `QCC_PR_ParseStruct` made, apart
/// from any other struct of the tag (FTEF-6.37).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::lower) struct BlockStruct {
    /// The tag as written.
    tag: String,
    /// Where its keyword stands.
    from: usize,
    /// The byte offset just after its block's `}`.
    to: usize,
}

impl BlockStruct {
    /// The structs with a tag and a body the blocks under `root` write, in order.
    pub(in crate::lower) fn under(root: &SyntaxNode) -> Vec<Self> {
        let mut found = Vec::new();
        for node in root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::StructType)
        {
            let Some(raw) = node
                .child_tokens()
                .find(|t| t.kind() == SyntaxKind::Name)
                .filter(|_| node.child_tokens().any(|t| t.kind() == SyntaxKind::LBrace))
            else {
                continue;
            };
            let Some(block) = node
                .ancestors()
                .find(|n| matches!(n.kind(), SyntaxKind::Block | SyntaxKind::FunctionBody))
            else {
                continue;
            };
            let from = node
                .child_tokens()
                .next()
                .map_or_else(|| node.span().start, |t| t.span().start);
            found.push(Self {
                tag: raw.text_lossless(),
                from,
                to: block.span().end,
            });
        }
        found
    }

    /// The name the type table knows the struct written at `at` with the tag `tag` by, which
    /// no program can write.
    pub(super) fn type_name(tag: &str, at: usize) -> String {
        format!("{tag}@{at}")
    }

    /// `ty` as it is written at offset `at`, each tag of a struct of `structs` that is visible
    /// there, the innermost, naming that struct.
    pub(in crate::lower) fn in_scope(structs: &[Self], ty: Type, at: usize) -> Type {
        if structs.is_empty() {
            return ty;
        }
        match ty {
            Type::Named(name) => {
                let (keyword, bare) = name
                    .strip_prefix("struct ")
                    .map(|bare| ("struct ", bare))
                    .or_else(|| name.strip_prefix("union ").map(|bare| ("union ", bare)))
                    .unwrap_or(("", &name));
                let visible = structs
                    .iter()
                    .filter(|st| st.tag == bare && st.from <= at && at < st.to)
                    .max_by_key(|st| st.from);
                match visible {
                    Some(st) => Type::Named(
                        format!("{keyword}{}", Self::type_name(&st.tag, st.from)).into(),
                    ),
                    None => Type::Named(name),
                }
            }
            Type::Field(inner) => {
                Type::Field(Rc::new(Self::in_scope(structs, inner.as_ref().clone(), at)))
            }
            Type::Pointer(inner) => {
                Type::Pointer(Rc::new(Self::in_scope(structs, inner.as_ref().clone(), at)))
            }
            Type::Function(function) => {
                let mut function = function.as_ref().clone();
                function.ret = Self::in_scope(structs, function.ret, at);
                function.params = function
                    .params
                    .into_iter()
                    .map(|param| Self::in_scope(structs, param, at))
                    .collect();
                Type::Function(Rc::new(function))
            }
            Type::Unknown | Type::Simple(_) => ty,
        }
    }
}

impl RawStruct {
    /// The name the type table knows a struct a body writes by, with its tag and its body
    /// (FTEF-6.37); `None` for any other.
    pub(crate) fn block_type_name(&self) -> Option<String> {
        self.scope.block_end()?;
        self.body
            .then_some(self.name.as_deref())
            .flatten()
            .map(|tag| BlockStruct::type_name(tag, self.at))
    }
}

/// The [`RawStruct`] of a `StructType` node.
pub(in crate::lower) fn lower_struct(node: &SyntaxNode, cx: Cx<'_>) -> Option<RawStruct> {
    let keyword = node.child_tokens().next()?;
    let union = keyword.kind() == SyntaxKind::UnionKw;
    let mut name = None;
    let mut parent = None;
    let mut after_colon = false;
    let mut body = false;
    for token in node.child_tokens() {
        match token.kind() {
            SyntaxKind::Name if after_colon && parent.is_none() => {
                parent = Some((token.text_lossless(), token.span()));
            }
            SyntaxKind::Name if name.is_none() && !body => {
                name = Some(token.text_lossless());
            }
            SyntaxKind::Colon if !body => after_colon = true,
            SyntaxKind::LBrace => body = true,
            _ => {}
        }
    }
    let scope = node
        .ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::Block | SyntaxKind::FunctionBody))
        .map_or(StructScope::File, |block| StructScope::Block {
            end: block.span().end,
        });
    let span = node
        .child_tokens()
        .find(|t| t.kind() == SyntaxKind::Name)
        .map_or_else(|| keyword.span(), |t| t.span());
    let mut members = Vec::new();
    let mut ty = Type::Unknown;
    let mut is_static = false;
    let mut is_virtual = false;
    for field in node
        .children()
        .filter(|n| n.kind() == SyntaxKind::StructField)
    {
        if let Some(node) = field.children().find_map(ast::Type::cast) {
            ty = cx.ty(&node);
            let qualified = |word: &str| {
                field
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::Qualifier)
                    .any(|q| q.child_tokens().any(|t| t.text_lossless() == word))
            };
            is_static = qualified("static");
            is_virtual = qualified("virtual");
        }
        let width = field
            .child_tokens()
            .any(|t| t.kind() == SyntaxKind::Colon)
            .then(|| field.children().filter_map(ast::Expr::cast).last())
            .flatten();
        let mut width_uses = Vec::new();
        if let Some(expr) = &width {
            lower_expr(expr, cx, &mut width_uses);
        }
        let width_integer = width.as_ref().is_none_or(|e| integer_width(e, cx));
        let initialized = field.child_tokens().any(|t| t.kind() == SyntaxKind::Eq);
        let mut member_ty = ty.clone();
        // The `*`s before the name, not those of C's `(*name)(params)` (FTEF-21.7).
        for _ in field
            .child_tokens()
            .take_while(|t| !matches!(t.kind(), SyntaxKind::Name | SyntaxKind::LParen))
            .filter(|t| t.kind() == SyntaxKind::Star)
        {
            member_ty = Type::Pointer(std::rc::Rc::new(member_ty));
        }
        if let Some(list) = field.children().find_map(ast::ParamList::cast) {
            member_ty = cx.function(member_ty, &list);
        }
        let member_name = field.child_tokens().find(|t| t.kind() == SyntaxKind::Name);
        let bits = field
            .child_tokens()
            .any(|t| t.kind() == SyntaxKind::Colon)
            .then(|| {
                width
                    .as_ref()
                    .and_then(|e| {
                        LiteralValue::of_literal(
                            e,
                            Dialect::Fteqcc,
                            cx.lex_flags_at(e.syntax().span().start),
                        )
                    })
                    .and_then(|value| match value {
                        LiteralValue::Float(bits) => {
                            let number = f32::from_bits(bits);
                            #[expect(
                                clippy::cast_possible_truncation,
                                reason = "spec FTEF-6.27: the width is an integer constant, \
                                          `int bits` stored in the unsigned `bitfld->bits`"
                            )]
                            let width = number as i32;
                            (number.fract() == 0.0)
                                .then_some(u32::from_le_bytes(width.to_le_bytes()))
                        }
                        LiteralValue::Vector(_)
                        | LiteralValue::String(_)
                        | LiteralValue::Builtin { .. }
                        | LiteralValue::Text(_) => None,
                    })
            });
        members.push(StructMember {
            is_virtual,
            initialized,
            width_uses: std::mem::take(&mut width_uses),
            width_integer,
            name: member_name.as_ref().map_or_default(|t| t.text_lossless()),
            span: member_name
                .as_ref()
                .map_or_else(|| field.span(), |t| t.span()),
            ty: member_ty,
            array: field
                .children()
                .filter(|n| n.kind() == SyntaxKind::ArraySuffix)
                .map(|n| token_text(&n))
                .collect(),
            sizes: array_sizes(&field, cx),
            size_sources: size_sources(&field, cx),
            nested: if member_name.is_none() {
                anonymous_members(&field, cx)
            } else {
                Vec::new()
            },
            width_const: width.as_ref().map(|e| IntConst::of(e, cx)),
            bits,
            is_static,
        });
    }
    Some(RawStruct {
        at: keyword.span().start,
        end: node.span().end,
        span,
        tag: name
            .clone()
            .unwrap_or_else(|| cx.file.anonymous_tag(keyword.span().start)),
        name,
        union,
        parent,
        body,
        scope,
        members,
        origin: StructOrigin::Written,
    })
}

/// The kind the last `virtual:` or `nonvirtual:` label gives the member functions after it
/// (FTEF-9.2).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KindLabel {
    Virtual,
    Nonvirtual,
}
