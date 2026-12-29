// SPDX-License-Identifier: GPL-3.0-or-later

//! Accessors: a type with its own functions to read and store its members.

use std::rc::Rc;

use qc_diag::Span;
use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxKind, ast};

use super::{Cx, FileDecls, RawAccessor, TypeKind};
use crate::lower::body::RawParam;
use crate::lower::decl::initialiser::RawInit;
use crate::lower::decl::{RawDecl, decl_base};
use crate::lower::expr::{RawUse, UseKind, lower_expr};
use crate::ty::{
    FunctionType, ParamLabel, ParamLabels, SimpleType, Type, VarargCount, VarargFloats,
};

/// An accessor member of `owner`, as a read or a store through it sees it (FTEF-10.3).
pub(super) fn raw_accessor(member: &ast::AccessorMember, owner: &str, cx: Cx<'_>) -> RawAccessor {
    let name = member
        .name()
        .map_or_else(String::new, |t| t.text_lossless());
    // `get &T` passes the accessor back as an out argument and `get *T` its address
    // (`isref`), which the model does not follow.
    let by_reference = member
        .syntax()
        .child_tokens()
        .any(|t| matches!(t.kind(), SyntaxKind::Amp | SyntaxKind::Star));
    // A member with a body is its own function, called or, when `inline`, written in place;
    // the model follows neither yet.
    let function = match (member.body(), member.value()) {
        (None, Some(ast::Expr::Name(function))) if !by_reference => {
            function.name().map(|t| t.text_lossless())
        }
        (Some(_) | None, _) => None,
    };
    RawAccessor {
        owner: owner.to_owned(),
        name,
        ty: member.ty().map_or(Type::Unknown, |t| cx.ty(&t)),
        set: member.is_set(),
        indexer: member.index_ty().map(|t| cx.ty(&t)),
        function,
    }
}

/// The body of an accessor member, as a function whose parameters are `this`, `value` and the
/// index name (FTEF-10.2). A member whose value names a function declares it, a declaration
/// returned to be read once the owner is a type (FTEF-10.11).
pub(super) fn lower_accessor_body(
    member: &ast::AccessorMember,
    owner: &str,
    cx: Cx<'_>,
    out: &mut Vec<RawDecl>,
) -> Option<RawDecl> {
    let set = member.is_set();
    let field = member
        .name()
        .map_or_else(String::new, |t| t.text_lossless());
    let span = member
        .name()
        .map_or_else(|| member.syntax().span(), |t| t.span());
    let name = format!("{owner}::{}_{field}", if set { "set" } else { "get" });
    let mut decl = RawDecl::new(name, span, Type::Unknown);
    decl.accessor_body = true;
    if let Some(fn_body) = member.body() {
        // FTEF-10.8: the function `QCC_PR_GenFunctionType` makes: `this` of the accessor's
        // type, the index of its indexer's, and for `set` the value of the member's; `get`
        // returns the member's type.
        let member_ty = member.ty().map_or(Type::Unknown, |t| cx.ty(&t));
        let index_ty = member.index_ty().map(|t| cx.ty(&t));
        let this = Type::Named(owner.into());
        // The accessor's own type is no type name yet where its members are declared.
        let mut params = vec![Type::Unknown];
        params.extend(index_ty.clone());
        if set {
            params.push(member_ty.clone());
        }
        let ret = if set {
            Type::Simple(SimpleType::Void)
        } else {
            member_ty.clone()
        };
        let fn_ty = Type::Function(Rc::new(FunctionType {
            ret,
            params,
            variadic: false,
            labels: ParamLabels::default(),
            varargs: VarargFloats::Floats,
            count: VarargCount::Uncounted,
        }));
        let mut body = fn_ty.lower_body(&fn_body, cx);
        body.params.clear();
        for (param, ty) in [("this", this), ("value", member_ty)] {
            body.params.push(RawParam {
                name: param.to_owned(),
                span: Span::new(span.start, span.start),
                ty,
            });
        }
        if let Some(index) = member.index_name() {
            body.params.push(RawParam {
                name: index.text_lossless(),
                span: index.span(),
                ty: index_ty.unwrap_or(Type::Unknown),
            });
        }
        decl.ty = fn_ty;
        decl.init = Some(RawInit::Body(Box::new(body)));
    } else if let Some(ast::Expr::Name(function)) = member.value()
        && let Some(token) = function.name()
    {
        // FTEF-10.11: `QCC_PR_GetSRef(functype, funcname, NULL, true, ...)` declares the named
        // function with the member's function type, `this` of the accessor's.
        let member_ty = member.ty().map_or(Type::Unknown, |t| cx.ty(&t));
        let index_ty = member.index_ty().map(|t| cx.ty(&t));
        let mut params = vec![Type::Named(owner.into())];
        let mut labels = vec![ParamLabel {
            name: Some("this".to_owned()),
            ..ParamLabel::default()
        }];
        if let Some(index) = index_ty {
            params.push(index);
            labels.push(ParamLabel {
                name: member.index_name().map(|t| t.text_lossless()),
                ..ParamLabel::default()
            });
        }
        let ret = if set {
            params.push(member_ty);
            labels.push(ParamLabel {
                name: Some("value".to_owned()),
                ..ParamLabel::default()
            });
            Type::Simple(SimpleType::Void)
        } else {
            member_ty
        };
        let fn_ty = Type::Function(Rc::new(FunctionType {
            ret,
            params,
            variadic: false,
            labels: ParamLabels(labels.into()),
            varargs: VarargFloats::Floats,
            count: VarargCount::Uncounted,
        }));
        // The name stays a reference to the function it declares.
        let mut function_decl = RawDecl::new(token.text_lossless(), token.span(), fn_ty);
        function_decl.uses.push(RawUse::new(
            token.text_lossless(),
            token.span(),
            UseKind::Value,
        ));
        return Some(function_decl);
    } else if let Some(value) = member.value() {
        lower_expr(&value, cx, &mut decl.uses);
        decl.init = Some(RawInit::Value(None));
    }
    out.push(decl);
    None
}

impl FileDecls {
    /// An accessor: its name as a type, its members' names, and its member bodies as functions
    /// named `Name::get_member` and `Name::set_member` (FTEF-10.1, FTEF-10.2).
    pub(in crate::lower) fn lower_accessor(&mut self, acc: &ast::AccessorDecl, cx: Cx<'_>) {
        let Some(name) = acc.name() else {
            return;
        };
        let accessor = name.text_lossless();
        let mut type_decl = RawDecl::type_name(&name, TypeKind::Accessor);
        // The base is the type after `:`; a parameter list after the name is the declaration's.
        type_decl.accessor = Some(
            acc.syntax()
                .child_tokens()
                .any(|t| t.kind() == SyntaxKind::Colon)
                .then(|| acc.syntax().children().find_map(ast::Type::cast))
                .flatten()
                .map(|t| cx.ty(&t)),
        );
        self.decls.push(type_decl);
        for member in acc.members() {
            self.members
                .extend(member.name().map(|t| t.text_lossless()));
            self.accessors.push(raw_accessor(&member, &accessor, cx));
            let named = lower_accessor_body(&member, &accessor, cx, &mut self.decls);
            self.decls.extend(named);
        }
        let base = decl_base(
            acc.syntax(),
            Type::Named(std::rc::Rc::from(accessor.as_str())),
            cx,
            &mut self.decls,
        );
        let first = self.decls.len();
        base.lower_declarators(acc.declarators(), None, cx, &mut self.decls);
        let flags = cx.flags_at(acc.syntax().span().start);
        for raw in self.decls.iter_mut().skip(first) {
            raw.flags = flags;
        }
    }
}
