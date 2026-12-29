// SPDX-License-Identifier: GPL-3.0-or-later

//! Classes and their members.

use std::rc::Rc;

use qc_diag::{Code, Diagnostic, Span};
use qc_syntax::ast::AstNode as _;
use qc_syntax::{CompilerFlags, SyntaxKind, ast};

use super::accessors::{lower_accessor_body, raw_accessor};
use super::enums::IntConst;
use super::structs::KindLabel;
use super::{Cx, FileDecls, Qualification, TypeKind, first_word, token_text};
use crate::check::SizeReader;
use crate::lower::body::{RawBody, next_think_of, written_types};
use crate::lower::decl::array::{lower_array_sizes, size_expr};
use crate::lower::decl::{RawDecl, decl_base, declarator_type};
use crate::lower::expr::{RawUse, lower_expr};
use crate::ty::{FunctionType, SimpleType, Type};

/// Where a class member is kept (FTEF-9.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberStorage {
    /// In each instance: a field, or a function.
    Instance,
    /// `static`: the global `CLASS::NAME`.
    Static,
    /// `const`: the constant `CLASS::NAME`, static too.
    Const,
}

impl MemberStorage {
    /// Whether `static` or `const` makes it a global of the class's (`isstatic`).
    #[must_use]
    pub(crate) fn is_static(self) -> bool {
        self != Self::Instance
    }
}

/// An FTEQCC class's parent and members (FTEF-9).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct RawClass {
    /// The parent class's name, if any.
    pub parent: Option<String>,
    /// Whether a body was given, `{ ... }`, which may hold no member (FTEF-9.12).
    pub body: bool,
    /// The members, in declaration order.
    pub members: Vec<RawMember>,
    /// The types of members that declare no name, `T;`, whose type names are checked as a
    /// member's are (FTEF-19.20).
    pub type_only: Vec<(Type, Span)>,
}

/// The size of a member array that is no number literal: its expression, the names it uses and
/// the compiler flags where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberSize {
    /// The expression.
    pub expr: ast::Expr,
    /// The names it uses, in source order.
    pub uses: Vec<RawUse>,
    /// The flags in force at it.
    pub flags: CompilerFlags,
    /// The types its casts and `sizeof`s write, by where each starts.
    pub written: Vec<(usize, Type)>,
    /// Which of FTEQCC's readers takes it.
    pub reader: SizeReader,
}

impl MemberSize {
    /// The size of `declarator`'s first array suffix, when it is an expression to fold.
    pub(in crate::lower) fn of(declarator: &ast::Declarator, cx: Cx<'_>) -> Option<Self> {
        let expr = size_expr(declarator)?;
        let mut uses = Vec::new();
        lower_array_sizes(declarator, cx, &mut uses);
        let flags = cx.flags_at(expr.syntax().span().start);
        let written = written_types(expr.syntax(), cx);
        Some(Self {
            expr,
            uses,
            flags,
            written,
            reader: SizeReader::IntConstExpr,
        })
    }

    /// The size `expr` of one array suffix, read by `reader`, to fold when it is no number
    /// literal.
    pub(super) fn of_expr(expr: ast::Expr, reader: SizeReader, cx: Cx<'_>) -> Self {
        let mut uses = Vec::new();
        lower_expr(&expr, cx, &mut uses);
        let flags = cx.flags_at(expr.syntax().span().start);
        let written = written_types(expr.syntax(), cx);
        Self {
            expr,
            uses,
            flags,
            written,
            reader,
        }
    }
}

/// One member of an FTEQCC class (FTEF-9.2, FTEF-9.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawMember {
    /// The member's name.
    pub name: String,
    /// The byte span of its name.
    pub span: Span,
    /// Its type.
    pub ty: Type,
    /// What it is.
    pub kind: MemberKind,
    /// Whether it has a body or value.
    pub initialized: bool,
    /// A member function's body written in the class.
    pub body: Option<RawBody>,
    /// Whether it is given a value though it is no function, `static` or `const`, and the
    /// value is no 0: "Can only initialise member functions" (FTEF-9.10).
    pub bad_init: bool,
    /// Whether `var` qualifies it, so a function member of it needs no body (FTEF-19.41).
    pub is_var: bool,
    /// Whether `static` or `ignore` qualifies it: a global of the class's, or nothing, and in
    /// neither case a member compared on redeclaration (FTEF-9.13).
    pub is_global: bool,
    /// Whether it is virtual, by `virtual` or the class's default (FTEF-9.3), which makes a
    /// function member a field of the instance.
    pub is_virtual: bool,
    /// The text of its first array suffix, compared on redeclaration (FTEF-9.13).
    pub array: Option<String>,
    /// What that suffix's size is, as `QCC_PR_IntConstExpr` reads it.
    pub length: Option<IntConst>,
    /// That size when it is an expression the check stage folds (FTEF-19.62), a constant's
    /// name among them.
    pub size: Option<MemberSize>,
    /// Its `virtual`, `nonvirtual` and `static` words (FTEF-9.16).
    pub qualification: Qualification,
    /// Whether it belongs to each instance or is a global of the class's (FTEF-9.16, FTEF-9.18).
    pub storage: MemberStorage,
    /// The token after its name and array suffixes, which a constructor's warnings name as
    /// the member, `pr_token` (FTEF-9.16).
    pub follow: String,
    /// The words written on it that only a function takes (FTEF-9.20).
    pub function_words: FunctionWords,
}

/// The words of a class member that only a member function takes (FTEF-9.20): `virtual` or
/// `nonvirtual` as written, not by the class's default, and `inline`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FunctionWords {
    /// Whether `virtual` or `nonvirtual` is written.
    pub virtuality: bool,
    /// Whether `inline` is written.
    pub inline: bool,
}

/// What a class member is (FTEF-9.2, FTEF-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberKind {
    /// A data member: a field of the entity.
    Field,
    /// A `virtual` member function: a field of function type each instance may override.
    Virtual,
    /// A `nonvirtual` or `static` member function: a global named `Class::member`.
    Method,
}

/// A word of a class's access label or of a member's qualifiers that lowering reads (FTEF-9.2,
/// FTEF-9.9), as the parser took it: the word or `__` and the word, in any case (FTEF-20.11).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MemberWord {
    Virtual,
    Nonvirtual,
    Static,
    Const,
    Var,
    Ignore,
    Inline,
}

impl MemberWord {
    /// The word `word` is, or `None` for any other.
    pub(in crate::lower) fn of(word: &str) -> Option<Self> {
        let bare = word.strip_prefix("__").unwrap_or(word).to_ascii_lowercase();
        match bare.as_str() {
            "virtual" => Some(Self::Virtual),
            "nonvirtual" => Some(Self::Nonvirtual),
            "static" => Some(Self::Static),
            "const" => Some(Self::Const),
            "var" => Some(Self::Var),
            "ignore" => Some(Self::Ignore),
            "inline" => Some(Self::Inline),
            _ => None,
        }
    }
}

/// FTEF-9.10: whether a member's initialiser is the 0 a data member may be given:
/// `QCC_PR_CheckImmediate("0") || QCC_PR_CheckImmediate("0i")` reads the token's text, which a
/// vector immediate leaves as its last component's.
fn null_initialiser(init: Option<&ast::Initializer>) -> bool {
    let Some(ast::Initializer::Value(ast::Expr::Literal(literal))) = init else {
        return false;
    };
    let text = token_text(literal.syntax());
    let last = match text.strip_prefix('\'') {
        Some(inner) => inner
            .trim_end_matches('\'')
            .split_whitespace()
            .last()
            .unwrap_or_default()
            .to_owned(),
        None => text,
    };
    matches!(last.as_str(), "0" | "0i")
}

impl RawClass {
    /// One member declaration of a class (FTEF-9.2 to FTEF-9.4), after the kind label `label`.
    fn lower_member(
        &mut self,
        decl: &ast::Declaration,
        class: &str,
        label: Option<KindLabel>,
        cx: Cx<'_>,
    ) {
        let out = &mut self.members;
        let words: Vec<MemberWord> = decl
            .syntax()
            .children()
            .filter(|n| n.kind() == SyntaxKind::Qualifier)
            .filter_map(|n| MemberWord::of(&first_word(&n)))
            .collect();
        let has = |word: MemberWord| words.contains(&word);
        let virtual_ = has(MemberWord::Virtual)
            || (label == Some(KindLabel::Virtual)
                && !has(MemberWord::Nonvirtual)
                && !has(MemberWord::Static));
        let words_given = [
            has(MemberWord::Virtual),
            has(MemberWord::Nonvirtual),
            has(MemberWord::Static) || has(MemberWord::Const),
        ];
        let qualification = match words_given.iter().filter(|&&given| given).count() {
            0 if label.is_none() => Qualification::Unqualified,
            0 | 1 => Qualification::Qualified,
            _ => Qualification::Conflicting,
        };
        let base = decl.ty().map_or(Type::Unknown, |t| cx.ty(&t));
        let mut declared = false;
        for declarator in decl.declarators() {
            let Some(name_token) = declarator.name() else {
                continue;
            };
            declared = true;
            let ty = declarator_type(&base, &declarator, cx);
            let kind = if !ty.is_function() {
                MemberKind::Field
            } else if virtual_ {
                MemberKind::Virtual
            } else {
                MemberKind::Method
            };
            let name_end = declarator
                .array_suffixes()
                .last()
                .map_or_else(|| name_token.span().end, |n| n.span().end);
            let scope = decl
                .syntax()
                .parent()
                .unwrap_or_else(|| decl.syntax().clone());
            let follow = scope
                .tokens()
                .find(|t| !t.kind().is_trivia() && t.span().start >= name_end)
                .map_or_default(|t| t.text_lossless());
            let init = declarator.initializer();
            let body = match &init {
                Some(ast::Initializer::Body(fn_body)) => {
                    let mut body = ty.lower_body(fn_body, cx);
                    // FTEF-19.42: a member's state header names its next function in the class.
                    if let Some(next) = next_think_of(fn_body) {
                        body.next_thinks.insert(0, next);
                    }
                    Some(body)
                }
                _ => None,
            };
            let null = null_initialiser(init.as_ref());
            let bad_init = init.is_some()
                && kind == MemberKind::Field
                && !null
                && !has(MemberWord::Static)
                && !has(MemberWord::Const);
            let (array, length) = IntConst::of_suffix(&declarator, cx);
            let size = MemberSize::of(&declarator, cx);
            out.push(RawMember {
                name: name_token.text_lossless(),
                span: name_token.span(),
                ty,
                kind,
                initialized: init.is_some(),
                body,
                bad_init,
                is_var: has(MemberWord::Var),
                is_global: has(MemberWord::Static) || has(MemberWord::Ignore),
                is_virtual: virtual_,
                qualification,
                storage: if has(MemberWord::Const) {
                    MemberStorage::Const
                } else if has(MemberWord::Static) {
                    MemberStorage::Static
                } else {
                    MemberStorage::Instance
                },
                follow,
                function_words: FunctionWords {
                    virtuality: has(MemberWord::Virtual) || has(MemberWord::Nonvirtual),
                    inline: has(MemberWord::Inline),
                },
                array,
                length,
                size,
            });
        }
        // FTEF-9.4: `Name(void);`, a constructor written without a return type.
        if !declared
            && let Some(ast::Type::Function(func)) = decl.ty()
            && let Some(ast::Type::Simple(ret)) = func.return_type()
            && ret.text() == class
            && let Some(token) = ret
                .syntax()
                .child_tokens()
                .find(|t| t.kind() == SyntaxKind::Name)
        {
            // `QCC_PR_GenFunctionType(type_void, ...)`: the constructor returns nothing.
            let ty = match cx.ty(&ast::Type::Function(func)) {
                Type::Function(f) => Type::Function(Rc::new(FunctionType {
                    ret: Type::Simple(SimpleType::Void),
                    ..(*f).clone()
                })),
                other => other,
            };
            out.push(RawMember {
                name: class.to_owned(),
                span: token.span(),
                ty,
                kind: MemberKind::Method,
                initialized: false,
                body: None,
                bad_init: false,
                is_var: false,
                is_global: false,
                is_virtual: false,
                array: None,
                length: None,
                size: None,
                qualification: Qualification::Qualified,
                storage: MemberStorage::Instance,
                follow: String::new(),
                function_words: FunctionWords::default(),
            });
            return;
        }
        // FTEF-19.20: `QCC_PR_ParseType` reads a member's type before its name, so `T;` is "not a
        // type" when `T` names none.
        if !declared && let Some(ty) = decl.ty() {
            self.type_only.push((base, ty.syntax().span()));
        }
    }
}

impl FileDecls {
    /// An FTEQCC class: its name as a type, and its parent and members (FTEF-9). A member
    /// function's body written in the class is lowered with the class as its scope.
    pub(in crate::lower) fn lower_class(&mut self, class: &ast::ClassDecl, cx: Cx<'_>) {
        let Some(name) = class.name() else {
            return;
        };
        let class_name = name.text_lossless();
        let mut raw = RawClass {
            parent: class.parent().map(|t| t.text_lossless()),
            body: class
                .syntax()
                .child_tokens()
                .any(|t| t.kind() == SyntaxKind::LBrace),
            members: Vec::new(),
            type_only: Vec::new(),
        };
        // FTEF-9.2: `virtual:` and `nonvirtual:` set the kind of the member functions after them.
        let mut label = None;
        // FTEF-10.11: the functions accessor members name, declared once the class is a type.
        let mut functions = Vec::new();
        for node in class.syntax().children() {
            match node.kind() {
                SyntaxKind::AccessLabel => match MemberWord::of(&first_word(&node)) {
                    Some(MemberWord::Virtual) => label = Some(KindLabel::Virtual),
                    Some(MemberWord::Nonvirtual) => label = Some(KindLabel::Nonvirtual),
                    Some(
                        MemberWord::Static
                        | MemberWord::Const
                        | MemberWord::Var
                        | MemberWord::Ignore
                        | MemberWord::Inline,
                    )
                    | None => {}
                },
                SyntaxKind::Declaration => {
                    if let Some(decl) = ast::Declaration::cast(node) {
                        raw.lower_member(&decl, &class_name, label, cx);
                    }
                }
                SyntaxKind::AccessorMember => {
                    if let Some(member) = ast::AccessorMember::cast(node) {
                        // FTEF-10.10: `if (wasvirt) QCC_PR_ParseWarning(ERR_INTERNAL, ...)`, an
                        // error that reads on, then `if (wasstatic) QCC_PR_ParseError(...)`.
                        if let Some(word) = member.word("virtual") {
                            self.diagnostics.push(Diagnostic {
                                code: Code::E0377,
                                message: "virtual accessors are not supported at this time"
                                    .to_owned(),
                                span: word.span(),
                            });
                        }
                        if let Some(word) = member.word("static").or_else(|| member.word("const")) {
                            self.diagnostics.push(Diagnostic {
                                code: Code::E0378,
                                message: "static accessors are not supported".to_owned(),
                                span: word.span(),
                            });
                        }
                        self.members
                            .extend(member.name().map(|t| t.text_lossless()));
                        self.accessors.push(raw_accessor(&member, &class_name, cx));
                        functions.extend(lower_accessor_body(
                            &member,
                            &class_name,
                            cx,
                            &mut self.decls,
                        ));
                    }
                }
                _ => {}
            }
        }
        let mut decl = RawDecl::type_name(&name, TypeKind::Class);
        decl.class = Some(raw);
        self.decls.push(decl);
        self.decls.extend(functions);
        // FTEF-9.8: the variables declared with the class as their type.
        let base = decl_base(
            class.syntax(),
            Type::Named(std::rc::Rc::from(class_name.as_str())),
            cx,
            &mut self.decls,
        );
        let first = self.decls.len();
        base.lower_declarators(class.declarators(), None, cx, &mut self.decls);
        let flags = cx.flags_at(class.syntax().span().start);
        for raw in self.decls.iter_mut().skip(first) {
            raw.flags = flags;
        }
    }
}
