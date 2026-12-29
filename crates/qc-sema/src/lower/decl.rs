// SPDX-License-Identifier: GPL-3.0-or-later

//! Declarations: declarators, qualifiers, attributes, array sizes, parameters and the
//! values of initialisers, as `QCC_PR_ParseDefs` and `PR_ParseDefs` read them (QC-11, FTEF-15,
//! FTEF-19).

pub(super) mod array;
pub(super) mod initialiser;
pub(super) mod literal;
pub(super) mod qualifier;

use std::collections::HashSet;

use initialiser::made_at;
use qc_diag::Span;
use qc_preproc::{FteFlag, PragmaDefault};
use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::c_scalar::CScalar;
use qc_syntax::{CompilerFlags, SyntaxKind, SyntaxNode};
use qualifier::deprecated_of;

use super::body::{RawBody, RawParam, next_think_of, omitted_type};
use super::expr::{RawUse, lower_expr};
use super::types::{EnumItem, InnerDim, RawClass, TypeKind};
use super::{Cx, first_word, token_text};
use crate::check::is_function_name;
use crate::lower::types::enums::lower_enum;
use crate::ty::{Passing, SimpleType, Type};

pub(crate) use array::ArrayDim;
pub(super) use array::{array_dim, inner_dims, lower_array_sizes, size_expr};
pub use initialiser::ValueKind;
pub(crate) use initialiser::{RawAggregate, RawBraces, RawElement, RawInit, RawValue};
pub(super) use initialiser::{lower_initializer_uses, raw_aggregate, raw_value};
pub use literal::{Binum, BuiltinFunction, LiteralValue};
pub use qualifier::Qualifier;
pub(crate) use qualifier::qualifiers_of;

/// A name a file declares, before cross-file resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawDecl {
    /// The declared name.
    pub name: String,
    /// The byte span of the name token.
    pub span: Span,
    /// Its declared type.
    pub ty: Type,
    /// Its initialiser, when it has one (QC-11.5).
    pub(crate) init: Option<RawInit>,
    /// For a function definition with a `[frame, next]` header, the next-think name and its
    /// span (QC-13.6): resolution declares it as a global `void()` if new.
    pub next_think: Option<(String, Span)>,
    /// The names its initialiser uses, when that is not a function body, and the names its
    /// parameters' default values use (FTE-10.2, FTE-18.2), in source order; resolved in the
    /// global scope after the declaration.
    pub(crate) uses: Vec<RawUse>,
    /// For an FTEQCC `Class::member` declarator, the class (FTEF-9.4).
    pub scope: Option<String>,
    /// For an FTEQCC `class`, its parent and members (FTEF-9.1).
    pub(crate) class: Option<RawClass>,
    /// For a type's name, the kind of type it names: a class, struct, union, typedef, enum or
    /// accessor, which may be declared more than once (FTEF-7.2).
    pub(crate) type_kind: Option<TypeKind>,
    /// Whether this stands for a type written with no declarator, `float (x);`, which only has
    /// its type names checked (FTEF-20.12).
    pub type_only: bool,
    /// Whether it is a `CLASS::NAME` definition written with no type, a `void` (FTEF-19.66).
    pub untyped: bool,
    /// Whether it is an accessor member's function, which another member of the name defines
    /// again with no check (FTEF-10.12).
    pub accessor_body: bool,
    /// Whether it is reacc's `function NAME(...)`, which makes a function of a definition of
    /// any type (FTEF-35.7).
    pub reacc_function: bool,
    /// Whether its function type was written inline and a parameter list follows its name, a
    /// function returning a function (FTEF-19.67).
    pub returns_function: bool,
    /// For an accessor, its base type after `:`, `None` inside `Some` when it has none
    /// (FTEF-10.6).
    pub(crate) accessor: Option<Option<Type>>,
    /// The qualifiers written before the type (FTEF-15.1), in order.
    pub qualifiers: Vec<Qualifier>,
    /// A value initialiser, as the checks of QC-11.3 and FTEF-19.31 read it.
    pub(crate) value: Option<RawValue>,
    /// The first array dimension, when the declarator has one (FTEF-5, FTEF-19.8).
    pub(crate) array: Option<ArrayDim>,
    /// How many array suffixes the declarator has (FTEF-19.8).
    pub array_dims: usize,
    /// The sizes of the dimensions after the first ([`inner_dims`]), which make its type an
    /// array type (FTEF-5.2).
    pub(crate) inner_dims: Vec<InnerDim>,
    /// The first dimension's size when it is an expression the lowering does not read, which
    /// the check stage folds (FTEF-19.62).
    pub size_expr: Option<ast::Expr>,
    /// The types the size expression's casts and `sizeof`s write, by where each starts.
    pub size_types: Vec<(usize, Type)>,
    /// GMQCC's builtin number written as an expression, which the check stage folds
    /// (GMQ-15.2).
    pub builtin_expr: Option<ast::Expr>,
    /// For an aggregate initialiser, the first token inside its braces and its span: a
    /// two-dimensional array needs a `{` there (FTEF-19.8).
    pub aggregate_first: Option<(String, Span)>,
    /// A braced initialiser, read against the type (FTEF-19.47).
    pub(crate) aggregate: Option<RawAggregate>,
    /// The parameters of the function type the declaration gives, as FTEQCC's redeclaration
    /// rules compare them (FTEF-19.6, FTEF-19.7); empty for any other type.
    pub(crate) params: Vec<RawParamInfo>,
    /// For an enum's name, how its value is found (FTEF-19.10).
    pub(crate) enum_item: Option<EnumItem>,
    /// For a `typedef`'s name, the type it names (FTEF-19.9).
    pub typedef: Option<Type>,
    /// For a `typedef` of a function type, its named parameters, which a definition of the
    /// type takes as its own (FTEF-7.5).
    pub(crate) typedef_params: Vec<RawParam>,
    /// The compiler flags and pragma defaults where the declaration starts, which
    /// `QCC_PR_ParseDefs` reads first (FTEF-21.1, FTEF-21.14).
    pub flags: CompilerFlags,
    /// Whether `assumevar` was on at its initialiser, which makes an initialised global no
    /// constant (FTEF-21.11).
    pub assumevar: bool,
    /// Whether FTEQCC's autoprototyping skipped the initialiser it wrote (FTEF-12.18): the
    /// definition is made constant by it, as one written with it (`isinitialised`), and is not
    /// initialised.
    pub skipped_init: bool,
    /// Whether it, or a declarator of its declaration before it, is C's function pointer
    /// `(*name)`, `isvar |= isptr>0`, a variable (FTEF-21.7).
    pub pointer_var: bool,
    /// For an `extern` declaration at file level, the base type `QCC_PR_ParseDefs` tests it
    /// against, which resolution reads with the typedefs it knows (FTEF-21.10).
    pub(crate) extern_base: Option<ExternBase>,
    /// For the last declarator of a declaration, the `;` that ends it, after which
    /// `QCC_PR_CheckTokenComment (";", def?&def->comment:NULL)` reads its comment (FTEF-21.41).
    pub(crate) semicolon: Option<Span>,
    /// The token `QCC_PR_GetDef` is called at, whose line is `def->s_line` (FTEF-21.41).
    pub(crate) made_at: Option<Span>,
}

/// The base type of an `extern` declaration and what `QCC_PR_ParseDefs` reads with it: `if
/// (externfnc && !pr_scope && basetype->type != ev_function) { if (flag_qcfuncs) ...warning...;
/// externfnc=false; }` (FTEF-21.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternBase {
    /// The declaration's type before its declarators, a left out one's `int`.
    pub ty: Type,
    /// Whether `qcfuncs` was on after the type, which the warning needs.
    pub qcfuncs: bool,
}

/// A parameter of a declaration's function type, as FTEQCC compares two redeclarations
/// (FTEF-19.6, FTEF-19.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawParamInfo {
    /// Its name, which a call with too few arguments names (FTEF-32.3).
    pub name: Option<String>,
    /// Its type.
    pub ty: Type,
    /// Whether `optional` marks it.
    pub optional: bool,
    /// Which way its value passes, by its `__out`, `__inout` or `&` mark.
    pub passing: Passing,
    /// Its default value (FTE-18.2), if it has one.
    pub default: Option<RawValue>,
    /// The default value when it is a literal, compared as the "dupe initialisation"
    /// comparison compares values (FTE-22.6).
    pub default_literal: Option<LiteralValue>,
}

impl RawDecl {
    /// Whether the declaration has an initialiser (QC-11.5).
    #[must_use]
    pub(crate) const fn initialized(&self) -> bool {
        self.init.is_some()
    }

    /// Under FTEQCC, the value of its initialiser when it has one (FTE-22.6, FTEF-17.10).
    #[must_use]
    pub fn literal(&self) -> Option<&LiteralValue> {
        match &self.init {
            Some(RawInit::Value(literal) | RawInit::Builtin(literal)) => literal.as_ref(),
            Some(RawInit::Body(_)) | None => None,
        }
    }

    /// Whether the initialiser is a builtin number (QC-13.3, FTEF-17.9).
    #[must_use]
    pub(crate) const fn is_builtin(&self) -> bool {
        matches!(self.init, Some(RawInit::Builtin(_)))
    }

    /// For a function definition, the lowered body.
    #[must_use]
    pub(crate) const fn body(&self) -> Option<&RawBody> {
        match &self.init {
            Some(RawInit::Body(body)) => Some(body),
            Some(RawInit::Value(_) | RawInit::Builtin(_)) | None => None,
        }
    }

    /// A declaration of `name` at `span` of type `ty`, with no initialiser.
    pub(super) fn new(name: String, span: Span, ty: Type) -> Self {
        Self {
            name,
            span,
            ty,
            init: None,
            next_think: None,
            uses: Vec::new(),
            scope: None,
            class: None,
            type_kind: None,
            type_only: false,
            untyped: false,
            accessor_body: false,
            reacc_function: false,
            returns_function: false,
            accessor: None,
            qualifiers: Vec::new(),
            value: None,
            array: None,
            array_dims: 0,
            inner_dims: Vec::new(),
            size_expr: None,
            size_types: Vec::new(),
            builtin_expr: None,
            aggregate_first: None,
            aggregate: None,
            params: Vec::new(),
            enum_item: None,
            typedef: None,
            typedef_params: Vec::new(),
            flags: CompilerFlags::default(),
            assumevar: false,
            skipped_init: false,
            pointer_var: false,
            extern_base: None,
            semicolon: None,
            made_at: None,
        }
    }

    /// The declaration as FTEQCC reads it while `autoprototype` is on (FTEF-12.18): the name and
    /// its type are made, and the initialiser is skipped over, a function's body or a value, a
    /// builtin number or a `_(\"...\")`, as `QCC_PR_ParseDefs` does with `if (autoprototype ||
    /// ...) { /* ignore the code and stuff */ }`.
    ///
    /// A parameter's default that names a definition is dropped (FTEF-12.22): what it names is
    /// not initialised in this pass, and `QCC_PR_ParseDefaultInitialiser` returns no default for
    /// it `if (autoprototype)`; one naming a field of `fields`, declared before and so given its
    /// offset, stays.
    #[must_use]
    pub(crate) fn prototyped(&self, fields: &HashSet<String>) -> Self {
        let params = self
            .params
            .iter()
            .map(|param| match param.default.as_ref().map(|d| &d.kind) {
                Some(ValueKind::Name(name)) if fields.contains(name) => param.clone(),
                Some(ValueKind::Name(_) | ValueKind::Indexed(_) | ValueKind::Translate(_)) => {
                    RawParamInfo {
                        default: None,
                        default_literal: None,
                        ..param.clone()
                    }
                }
                Some(ValueKind::Literal(_) | ValueKind::Cast(_) | ValueKind::Other) | None => {
                    param.clone()
                }
            })
            .collect();
        Self {
            params,
            skipped_init: self.initialized(),
            init: None,
            next_think: None,
            uses: Vec::new(),
            value: None,
            ..self.clone()
        }
    }

    /// Whether it is `static`: written so, or under `#pragma defaultstatic 1` and not
    /// `nonstatic` (FTEF-21.14).
    #[must_use]
    pub(crate) fn is_static(&self) -> bool {
        self.has(&Qualifier::Static)
            || (self.flags.default_on(PragmaDefault::Static) && !self.has(&Qualifier::Nonstatic))
    }

    /// Whether it is `noref`: written so, or under `#pragma noref 1` (FTEF-12.6).
    #[must_use]
    pub(crate) fn is_noref(&self) -> bool {
        self.has(&Qualifier::Noref) || self.flags.default_on(PragmaDefault::Noref)
    }

    /// The name its `alias` attribute gives (FTEF-21.9).
    #[must_use]
    pub(crate) fn alias(&self) -> Option<&str> {
        self.qualifiers.iter().find_map(|q| match q {
            Qualifier::Alias(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Whether the qualifier `q` marks it.
    #[must_use]
    pub(crate) fn has(&self, q: &Qualifier) -> bool {
        self.qualifiers.contains(q)
    }

    /// Whether an FTEQCC `wrap`, `weak` or `accumulate` qualifier lets the definition be given
    /// again (FTEF-15.5).
    #[must_use]
    pub(crate) fn redefinable(&self) -> bool {
        self.accessor_body
            || self.has(&Qualifier::Wrap)
            || self.has(&Qualifier::Weak)
            || self.has(&Qualifier::Accumulate)
    }

    /// The reason a `deprecated` qualifier gives, `Some("")` for none; `None` when the
    /// declaration is not deprecated (FTEF-19.13).
    #[must_use]
    pub(crate) fn deprecated(&self) -> Option<&str> {
        deprecated_of(&self.qualifiers)
    }

    /// The declaration of a type's name (FTEF-7.2).
    pub(super) fn type_name(token: &qc_syntax::SyntaxToken, kind: TypeKind) -> Self {
        let mut decl = Self::new(token.text_lossless(), token.span(), Type::Unknown);
        decl.type_kind = Some(kind);
        decl
    }
}

/// The parameters of a parameter list as FTEQCC's redeclaration rules compare them
/// (FTEF-19.6, FTEF-19.7): each one's type, its `optional` and out marks and its default
/// value.
fn param_infos(list: &ast::ParamList, cx: Cx<'_>) -> Vec<RawParamInfo> {
    let types = cx.params(list);
    let params: Vec<ast::Param> = list.params().collect();
    let mut out = Vec::new();
    for (param, ty) in params.iter().zip(types) {
        let words: Vec<String> = param
            .syntax()
            .children()
            .filter(|n| n.kind() == SyntaxKind::Qualifier)
            .map(|n| first_word(&n).trim_start_matches('_').to_ascii_lowercase())
            .collect();
        let default = param.default_value();
        let default_literal = default.as_ref().and_then(|e| LiteralValue::of_expr(e, cx));
        out.push(RawParamInfo {
            name: param.name().map(|t| t.text_lossless()),
            ty,
            optional: words.iter().any(|w| w == "optional"),
            passing: Passing::of(&words, param),
            default: default.as_ref().map(|e| raw_value(e, cx)),
            default_literal,
        });
    }
    out
}

/// `base` under the `*`s and parameter lists a struct, union, class, enum or accessor declaration
/// took as its type's with `qcfuncs` on (FTEF-6.8, FTEF-21.7): `struct S { float a; } *p, q;`
/// declares two pointers, `enum { A }(float) h` a function. A type with no declarator after it,
/// `struct S { float a; } (x);`, is recorded as one, whose names are checked (FTEF-19.35).
pub(in crate::lower) fn decl_base(
    decl: &SyntaxNode,
    base: Type,
    cx: Cx<'_>,
    out: &mut Vec<RawDecl>,
) -> Type {
    let mut base = decl
        .child_tokens()
        .filter(|t| t.kind() == SyntaxKind::Star)
        .fold(base, |inner, _| Type::Pointer(std::rc::Rc::new(inner)));
    let mut function = false;
    for list in decl
        .children()
        .filter(|n| n.kind() == SyntaxKind::FunctionType)
        .filter_map(|n| n.children().find_map(ast::ParamList::cast))
    {
        base = cx.function(base, &list);
        function = true;
    }
    if function && decl.children().all(|n| n.kind() != SyntaxKind::Declarator) {
        let mut raw = RawDecl::new(String::new(), decl.span(), base.clone());
        raw.type_only = true;
        out.push(raw);
    }
    base
}

pub(super) fn lower_declaration(decl: &ast::Declaration, cx: Cx<'_>, out: &mut Vec<RawDecl>) {
    let fte = cx.dialect.has_fteqcc_extensions();
    // FTEF-35.7: `TYPE function NAME(...)` defines the one name.
    if let Some(raw) = super::reacc::reacc_function_decl(decl, cx) {
        out.push(raw);
        return;
    }
    // FTEF-8.2: an enum written as a type declares its names first.
    for en in decl.syntax().descendants().filter_map(ast::EnumDecl::cast) {
        lower_enum(&en, cx, out);
    }
    // FTEF-19.66: `CLASS::NAME` with no type is a `void`.
    let untyped = fte
        && decl.ty().is_none()
        && decl
            .declarators()
            .next()
            .is_some_and(|d| d.scope().is_some());
    let base = match decl.ty() {
        Some(ty) => cx.ty(&ty),
        None if untyped => Type::Simple(SimpleType::Void),
        None => omitted_type(),
    };
    let first = out.len();
    base.lower_declarators(decl.declarators(), decl.ty().as_ref(), cx, out);
    let inline_function = matches!(decl.ty(), Some(ast::Type::Function(_)));
    let named = decl.declarators().filter(|d| d.name().is_some());
    for (raw, declarator) in out.iter_mut().skip(first).zip(named) {
        raw.untyped = untyped;
        raw.returns_function = inline_function && declarator.params().is_some();
        raw.made_at = made_at(decl, &declarator);
    }
    // FTEF-19.20: `QCC_PR_ParseType` reads the type before any name, so a declaration whose
    // declarator lost its name still has its type's names checked.
    if decl.declarators().all(|d| d.name().is_none())
        && fte
        && let Some(node) = decl.ty()
    {
        let span = node.syntax().span();
        let mut raw = RawDecl::new(String::new(), span, base.clone());
        raw.type_only = true;
        out.push(raw);
    }
    // FTEF-15.1: the qualifiers before the type hold for every declarator.
    let qualifiers = qualifiers_of(decl.syntax());
    // FTEF-21.10: `extern` is tested against the base type, read once the type is.
    let extern_base = (fte && qualifiers.contains(&Qualifier::Extern)).then(|| {
        let after = decl.ty().map_or(0, |t| t.syntax().span().end);
        ExternBase {
            ty: base.clone(),
            qcfuncs: cx.next_flags(after).has(FteFlag::Qcfuncs),
        }
    });
    let flags = cx.flags_at(decl.syntax().span().start);
    for raw in out.iter_mut().skip(first) {
        if raw.enum_item.is_none() {
            raw.qualifiers.clone_from(&qualifiers);
            raw.flags = flags;
            raw.extern_base.clone_from(&extern_base);
        }
    }
    // FTEF-21.41: `def` is the last name the declaration defines when its `;` is read.
    if fte
        && out.len() > first
        && let Some(last) = out.last_mut()
    {
        last.semicolon = decl
            .syntax()
            .child_tokens()
            .find(|t| t.kind() == SyntaxKind::Semicolon)
            .map(|t| t.span());
    }
}

/// Whether the declaration type `node`, lowered to `ty`, is surely no function's, which
/// `QCC_PR_ParseDefs` tests its `extern` against (FTEF-21.10): a vanilla or C type word, a
/// field or a pointer. A type a program names may be a function's typedef.
pub(in crate::lower) fn no_function(node: &ast::Type, ty: &Type) -> bool {
    match node {
        ast::Type::Field(_) | ast::Type::Pointer(_) => true,
        ast::Type::Function(_) => false,
        ast::Type::Simple(_) => match ty {
            Type::Simple(_) => true,
            Type::Named(name) => CScalar::named(name).is_some(),
            Type::Unknown | Type::Field(_) | Type::Function(_) | Type::Pointer(_) => false,
        },
    }
}

/// The type a declarator declares of a declaration whose type is `base` (FTEF-4.1, FTEF-21.7):
/// a pointer for each `*` before it, a function returning the type so far for each parameter
/// list before its name, and for C's function pointer `(*name)(params)` the function of those
/// parameters, a pointer to it for each `*` past the first; then a C-style declarator's own list
/// after the name (FTE-17.1).
pub(in crate::lower) fn declarator_type(
    base: &Type,
    declarator: &ast::Declarator,
    cx: Cx<'_>,
) -> Type {
    let mut ty = base.clone();
    for _ in 0..declarator.pointer_depth() {
        ty = Type::Pointer(std::rc::Rc::new(ty));
    }
    for list in declarator.prefix_params() {
        ty = cx.function(ty, &list);
    }
    if let Some(list) = declarator.params() {
        ty = cx.function(ty, &list);
    }
    if let Some(stars) = declarator.pointer_form() {
        for _ in 1..stars {
            ty = Type::Pointer(std::rc::Rc::new(ty));
        }
    }
    ty
}

impl Type {
    /// The names `declarators` declare with this type, whose syntax is `ty` when it has
    /// default values to read.
    pub(super) fn lower_declarators(
        &self,
        declarators: impl Iterator<Item = ast::Declarator>,
        ty_node: Option<&ast::Type>,
        cx: Cx<'_>,
        out: &mut Vec<RawDecl>,
    ) {
        let fte = cx.dialect.has_fteqcc_extensions();
        let mut pointer_var = false;
        for declarator in declarators {
            let Some(name_token) = declarator.name() else {
                continue;
            };
            let name = name_token.text_lossless();
            let span = name_token.span();
            // FTEF-4.1, FTE-17.1, FTEF-21.7: the declarator's `*`s and parameter lists.
            let ty = declarator_type(self, &declarator, cx);
            let init = declarator.initializer();
            // `isvar |= isptr>0`: a parenthesised name with no `*` is no pointer (FTEF-15.9).
            pointer_var |= declarator.pointer_form().is_some_and(|stars| stars > 0);
            let mut raw = RawDecl::new(name, span, ty.clone());
            raw.pointer_var = pointer_var;
            // FTEF-21.11: `flag_assumevar` as `QCC_PR_ParseDefs` reads it, after the `=`.
            let after_eq = init.as_ref().map_or_else(
                || declarator.syntax().span().end,
                |i| i.syntax().span().start,
            );
            raw.assumevar = cx.flags_at(after_eq).has(FteFlag::Assumevar);
            // QCD-3.6: the vanilla profile compares no two values, so it keeps none.
            let literal = if fte {
                LiteralValue::of_fteqcc(init.as_ref(), cx)
            } else {
                None
            };
            raw.init = init.as_ref().map(|init| match init {
                ast::Initializer::Builtin(_) => RawInit::Builtin(literal),
                ast::Initializer::Body(_)
                | ast::Initializer::Value(_)
                | ast::Initializer::Aggregate(_) => RawInit::Value(literal),
            });
            raw.scope = declarator.scope().map(|t| t.text_lossless());
            raw.array = array_dim(&declarator, init.as_ref(), cx);
            raw.array_dims = declarator.array_suffixes().count();
            raw.inner_dims = inner_dims(&declarator, cx);
            raw.size_expr = size_expr(&declarator);
            raw.size_types = raw.size_expr.as_ref().map_or_else(Vec::new, |expr| {
                super::body::written_types(expr.syntax(), cx)
            });
            raw.aggregate = raw_aggregate(&declarator, init.as_ref(), cx);
            raw.builtin_expr = match &init {
                Some(ast::Initializer::Builtin(builtin)) => builtin.expression(),
                _ => None,
            };
            if let Some(ast::Initializer::Aggregate(agg)) = &init {
                raw.aggregate_first =
                    agg.syntax()
                        .descendants_with_tokens()
                        .filter_map(|e| match e {
                            qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => Some(t),
                            qc_syntax::SyntaxElement::Token(_)
                            | qc_syntax::SyntaxElement::Node(_) => None,
                        })
                        .nth(1)
                        .map(|t| (t.text_lossless(), t.span()));
            }
            if let Some(ast::Initializer::Value(expr)) = &init {
                raw.value = Some(raw_value(expr, cx));
            }
            // FTEF-19.6, FTEF-19.7: the parameters of the function type, from the declarator's
            // own list or the type's.
            if let Some(list) = declarator
                .params()
                .or_else(|| ty_node.and_then(ast::Type::params))
            {
                raw.params = param_infos(&list, cx);
            }
            if let Some(ast::Initializer::Body(fn_body)) = &init {
                raw.next_think = next_think_of(fn_body);
                raw.init = Some(RawInit::Body(Box::new(ty.lower_body(fn_body, cx))));
            } else {
                // FTE-10.2: a value initialiser may name other definitions, `const float B = A;`.
                lower_initializer_uses(init.as_ref(), cx, &mut raw.uses);
            }
            // FTE-18.2: a parameter's default value may name definitions too.
            for list in ty_node
                .and_then(ast::Type::params)
                .into_iter()
                .chain(declarator.params())
            {
                for param in list.params() {
                    if let Some(value) = param.default_value() {
                        lower_expr(&value, cx, &mut raw.uses);
                    }
                }
            }
            lower_array_sizes(&declarator, cx, &mut raw.uses);
            out.push(raw);
        }
    }
}

/// Whether `expr` is `__FUNC__` or `__func__` written bare (FTEF-14.82).
fn function_name(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Name(name) if name.scope().is_none()
        && name.name().is_some_and(|t| is_function_name(&t.text_lossless())))
}
