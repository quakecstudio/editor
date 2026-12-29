// SPDX-License-Identifier: GPL-3.0-or-later

//! Type declarations: structs and unions, enums, typedefs, classes and their members, and
//! accessors (FTE-14, FTE-15, FTEF-6 to FTEF-10).

mod accessors;
mod classes;
pub(super) mod enums;
pub(super) mod structs;
pub(super) mod typedefs;

pub(crate) use classes::{MemberKind, MemberStorage, RawClass, RawMember};

use enums::enum_type;
use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::{SyntaxKind, SyntaxNode};

use super::{Cx, FileDecls, RawAccessor, first_word, token_text};
use crate::ty::Type;

pub(crate) use enums::{EnumItem, GmqccAttribute, GmqccEnum, IntConst};
pub(crate) use structs::{InnerDim, RawStruct, StructMember, StructOrigin, StructScope};

/// The kind of type a type's name names (FTEF-7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypeKind {
    /// A class (FTEF-9).
    Class,
    /// A struct or union (FTEF-6).
    Struct,
    /// A typedef (FTEF-7).
    Typedef,
    /// A named enum (FTE-15.4).
    Enum,
    /// An accessor (FTEF-10).
    Accessor,
}

/// How a class member is qualified by `virtual`, `nonvirtual` and `static` (or `const`), which
/// only a member function's checking reads (FTEF-9.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Qualification {
    /// None of the words, and no `virtual:` or `nonvirtual:` label before it.
    Unqualified,
    /// One of the words, or none under a label that set the default.
    Qualified,
    /// More than one of the words.
    Conflicting,
}

/// The names of the fields of a struct node, recorded as member names (FTE-14.1, FTEF-6).
pub(super) fn record_fields(field: &SyntaxNode, members: &mut Vec<String>) {
    members.extend(
        field
            .child_tokens()
            .filter(|t| t.kind() == SyntaxKind::Name)
            .map(|t| t.text_lossless()),
    );
}

/// The type a struct, union, class, enum or accessor written where a type stands names
/// (FTEF-6.8, FTEF-8.5, FTEF-9.8, FTEF-10.5), which [`Type::from_ast`] reads as no words: a
/// struct or union by its keyword and tag (`struct S`, `struct {}` for one with no tag), a class
/// or accessor by its name, and an enum as [`enum_type`] says.
pub(super) fn nested_type(simple: &ast::SimpleType, cx: Cx<'_>) -> Option<Type> {
    let child = simple.syntax().children().next()?;
    let name = |node: &SyntaxNode| {
        node.child_tokens()
            .find(|t| t.kind() == SyntaxKind::Name)
            .map(|t| t.text_lossless())
    };
    Some(match child.kind() {
        SyntaxKind::StructType => {
            let keyword = if child
                .child_tokens()
                .any(|t| t.kind() == SyntaxKind::UnionKw)
            {
                "union"
            } else {
                "struct"
            };
            let tag = name(&child).unwrap_or_else(|| cx.anonymous_tag(&child));
            Type::Named(std::rc::Rc::from(format!("{keyword} {tag}").as_str()))
        }
        SyntaxKind::ClassDecl | SyntaxKind::AccessorDecl => {
            Type::Named(std::rc::Rc::from(name(&child)?.as_str()))
        }
        SyntaxKind::EnumDecl => enum_type(&ast::EnumDecl::cast(child)?, cx),
        _ => return None,
    })
}
