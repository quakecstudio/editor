// SPDX-License-Identifier: GPL-3.0-or-later

//! Type definitions, `typedef`.

use qc_diag::{Code, Diagnostic};
use qc_preproc::{FteFlag, PragmaDefault};
use qc_syntax::ast::AstNode as _;
use qc_syntax::c_scalar::CScalar;
use qc_syntax::{SyntaxKind, ast};

use super::enums::lower_enum;
use super::{Cx, FileDecls, TypeKind};
use crate::lower::body::RawParam;
use crate::lower::decl::qualifier::{Qualifier, qualifiers_of};
use crate::lower::decl::{RawDecl, no_function};
use crate::ty::Type;

/// Where a `typedef` is: `QCC_PR_ParseDefs` drops `extern` from a definition whose type is no
/// function's only `if (externfnc && !pr_scope ...)`, at file level (FTEF-21.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lower) enum TypedefScope {
    /// Outside every function.
    File,
    /// In a function's body, where the `extern` stays.
    Body,
}

/// FTEF-19.9: what is wrong with a `typedef` alone: `typedef;` and `typedef float;` define no
/// type, a warning; a qualifier is "bad combination of modifiers with typedef", but `auto`,
/// `register` and `nonstatic`, and `static`, `noref` and `nosave` when a `#pragma` makes them the
/// default (FTEF-21.14). Before it, as for any declaration at file level, `extern` on a type that
/// is no function's is dropped, with its warning when `qcfuncs` is on (FTEF-21.10), and more than
/// one storage class, `typedef` among them and `static` by its default, is "Conflicting storage
/// classes." (FTEF-19.16).
pub(in crate::lower) fn typedef_diagnostics(
    td: &ast::TypedefDecl,
    cx: Cx<'_>,
    scope: TypedefScope,
) -> Vec<Diagnostic> {
    let Some(token) = td.declarators().find_map(|d| d.name()) else {
        // A declarator with no name is the parser's fatal "not a name" (FTEF-19.73).
        if td.declarators().next().is_some() {
            return Vec::new();
        }
        return vec![Diagnostic {
            code: Code::W0215,
            message: "typedef defines no types".to_owned(),
            span: td.syntax().span(),
        }];
    };
    let mut qualifiers = qualifiers_of(td.syntax());
    let flags = cx.flags_at(td.syntax().span().start);
    let mut out = Vec::new();
    let warn = |message: &str| Diagnostic {
        code: Code::W0214,
        message: message.to_owned(),
        span: token.span(),
    };
    let ty_node = td.syntax().children().find_map(ast::Type::cast);
    if scope == TypedefScope::File
        && qualifiers.contains(&Qualifier::Extern)
        && ty_node.as_ref().is_some_and(|t| no_function(t, &cx.ty(t)))
    {
        qualifiers.retain(|q| *q != Qualifier::Extern);
        let after = ty_node.as_ref().map_or(0, |t| t.syntax().span().end);
        if cx.next_flags(after).has(FteFlag::Qcfuncs) {
            out.push(warn("extern keyword may only apply to qc functions."));
        }
    }
    let has = |q: &Qualifier| qualifiers.contains(q);
    let statics = has(&Qualifier::Static)
        || (flags.default_on(PragmaDefault::Static) && !has(&Qualifier::Nonstatic));
    let storage = 1_usize
        .saturating_add(usize::from(has(&Qualifier::Extern)))
        .saturating_add(usize::from(has(&Qualifier::Auto)))
        .saturating_add(usize::from(statics))
        .saturating_add(usize::from(has(&Qualifier::Shared)))
        .saturating_add(usize::from(
            qualifiers.iter().any(|q| matches!(q, Qualifier::Alias(_))),
        ));
    if storage > 1 {
        out.push(warn("Conflicting storage classes."));
    }
    if has(&Qualifier::Const) && has(&Qualifier::Var) {
        out.push(warn("Conflicting constness."));
    }
    let bad = qualifiers.iter().any(|q| match q {
        Qualifier::Static => !flags.default_on(PragmaDefault::Static),
        Qualifier::Noref => !flags.default_on(PragmaDefault::Noref),
        Qualifier::Nosave => !flags.default_on(PragmaDefault::Nosave),
        Qualifier::Auto | Qualifier::Nonstatic => false,
        Qualifier::Extern
        | Qualifier::Shared
        | Qualifier::Const
        | Qualifier::Var
        | Qualifier::Used
        | Qualifier::Strip
        | Qualifier::Inline
        | Qualifier::Wrap
        | Qualifier::Weak
        | Qualifier::Accumulate
        | Qualifier::Deprecated(_)
        | Qualifier::Alias(_) => true,
    });
    if bad {
        out.push(Diagnostic {
            code: Code::E0224,
            message: format!(
                "bad combination of modifiers with typedef (defining {})",
                token.text_lossless()
            ),
            span: token.span(),
        });
    }
    out
}

impl FileDecls {
    /// A `typedef` declares the type name (FTE-14.1, FTEF-7.1), recorded as a global so a use of
    /// it resolves. A struct's fields are member names, not globals, and an enum's names are
    /// constants.
    pub(in crate::lower) fn lower_typedef(&mut self, td: &ast::TypedefDecl, cx: Cx<'_>) {
        let enum_ty = td
            .syntax()
            .children()
            .find_map(ast::EnumDecl::cast)
            .map(|en| lower_enum(&en, cx, &mut self.decls));
        // FTEF-7.1: `typedef struct S { ... } T;` names the struct by its keyword and tag.
        let struct_ty = td
            .syntax()
            .children()
            .find(|n| n.kind() == SyntaxKind::StructType)
            .map(|st| {
                let keyword = if st.child_tokens().any(|t| t.kind() == SyntaxKind::UnionKw) {
                    "union"
                } else {
                    "struct"
                };
                let tag = st
                    .child_tokens()
                    .find(|t| t.kind() == SyntaxKind::Name)
                    .map_or_else(|| cx.anonymous_tag(&st), |t| t.text_lossless());
                Type::Named(std::rc::Rc::from(format!("{keyword} {tag}").as_str()))
            });
        let enum_ty = enum_ty.or(struct_ty);
        self.diagnostics
            .extend(typedef_diagnostics(td, cx, TypedefScope::File));
        let node = td.syntax().children().find_map(ast::Type::cast);
        // FTEF-19.77: with its type left out, a typedef names an `int`.
        let omitted = node.is_none()
            && td
                .syntax()
                .children()
                .all(|n| !matches!(n.kind(), SyntaxKind::StructType | SyntaxKind::EnumDecl));
        // FTEF-19.35: `typedef float (t);` is `float(t)`, whose parameter `t` names no type.
        if td.declarators().next().is_none()
            && let Some(t) = &node
        {
            let mut raw = RawDecl::new(String::new(), t.syntax().span(), cx.ty(t));
            raw.type_only = true;
            self.decls.push(raw);
        }
        for declarator in td.declarators() {
            let Some(token) = declarator.name() else {
                continue;
            };
            let mut decl = RawDecl::type_name(&token, TypeKind::Typedef);
            decl.returns_function =
                matches!(node, Some(ast::Type::Function(_))) && declarator.params().is_some();
            // FTEF-7.5: the parameters of a function type, from the type's list or the
            // declarator's, for the bodies of the type's definitions.
            let list = match &node {
                Some(ast::Type::Function(func)) => func.params(),
                _ => None,
            }
            .or_else(|| declarator.params())
            .or_else(|| declarator.prefix_params().into_iter().next());
            if let Some(list) = list {
                for param in list.params() {
                    if let Some(name_token) = param.name() {
                        decl.typedef_params.push(RawParam {
                            name: name_token.text_lossless(),
                            span: name_token.span(),
                            ty: param.ty().map_or(Type::Unknown, |t| cx.ty(&t)),
                        });
                    }
                }
            }
            // FTEF-19.9: the type it names, which a typedef of the same name must name again. An
            // array typedef names a type the model does not follow.
            let array = declarator.array_suffixes().next().is_some();
            // FTEF-21.7: the name is a declarator's, so its parameter lists and C's
            // `(*name)(params)`
            // make the function type it names.
            let pointer = declarator.pointer_depth() > 0
                || declarator.pointer_form().is_some_and(|stars| stars > 1);
            decl.typedef = Some(if omitted {
                Type::Named(std::rc::Rc::from(CScalar::Integer.name()))
            } else if let (Some(en), false, false) = (&enum_ty, array, pointer) {
                // FTEF-8.5: `typedef enum E { A } T;` names the enum's type, an anonymous enum's
                // base.
                en.clone()
            } else if pointer && !array && declarator.pointer_form().is_none() {
                // `typedef float *u;` names a pointer to the type, which a struct's, class's or
                // accessor's name refuses as any typedef does (FTEF-19.9).
                node.clone().map_or(Type::Unknown, |t| {
                    (0..declarator.pointer_depth())
                        .fold(cx.ty(&t), |inner, _| Type::Pointer(std::rc::Rc::new(inner)))
                })
            } else {
                node.clone()
                    .filter(|_| !array && !pointer)
                    .map_or(Type::Unknown, |t| {
                        let mut ty = cx.ty(&t);
                        for list in declarator.prefix_params() {
                            ty = cx.function(ty, &list);
                        }
                        if let Some(list) = declarator.params() {
                            ty = cx.function(ty, &list);
                        }
                        ty
                    })
            });
            self.decls.push(decl);
        }
    }
}
