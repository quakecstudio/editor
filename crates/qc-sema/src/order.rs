// SPDX-License-Identifier: GPL-3.0-or-later

//! A file's declarations in compilation order, with what the code generator reads of each
//! (ADR-0032, L-111).
//!
//! `qcc`'s `PR_CompileFile` and FTEQCC's `QCC_PR_ParseDefs` make each file-level definition as
//! they meet it (QC-11, QC-24.2): its name, its initialiser's value, a function's body or
//! builtin number, an `enum`'s items (FTE-15.5) and reacc's definitions (FTEF-35). This module
//! reads them from the file's syntax once, in the order the file writes them, so the code
//! generator reads the semantic model and no syntax: every name is the span the model resolved
//! it at, every literal the value the lexer reads, with the flags it was lexed with
//! (FTEF-12.12).

use std::collections::HashMap;

use qc_diag::{Diagnostic, Span};
use qc_lexer::{LexFlag, LexFlags, Token, TokenKind};
use qc_preproc::CompilerFlags;
use qc_syntax::ast::{self, AstNode as _, ReaccLine as _, ReaccNumber};
use qc_syntax::{Dialect, Parse, SyntaxKind, SyntaxNode, SyntaxToken};

use crate::check::{NO_FUNCTION, is_function_name};
use crate::lower::Qualifier;
use crate::lower::qualifiers_of;

/// The declarations of one file in the order it writes them, and the compiler flags each part
/// of it was read with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileOrder {
    /// Each file-level item, in source order.
    pub items: Vec<Item>,
    /// The compiler flags, each from the byte it holds from (FTEF-21.1).
    pub flags: Vec<(usize, CompilerFlags)>,
    /// The parser's diagnostics of the file, at its spans, those the module's analysis leaves
    /// out included (FTEF-12.19).
    pub diagnostics: Vec<Diagnostic>,
}

/// One file-level item.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its span; a class's members are fields from its end (FTEF-9.29).
    pub span: Span,
    /// What it makes.
    pub kind: ItemKind,
}

/// What a file-level item makes.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// A declaration: the enums its type writes, then each declarator (QC-11, FTEF-8.9).
    Declaration(Declaration),
    /// An `enum`, or the enums a `typedef` writes (FTE-15.5).
    Enumerations(Vec<Enumeration>),
    /// reacc's `TYPE function NAME(...)` (FTEF-35.7).
    ReaccFunction(ReaccFunction),
    /// Another of reacc's definitions (FTEF-35.4, FTEF-35.5).
    ReaccDef(ReaccDef),
    /// An item that makes no definition.
    Other,
}

/// A name as written, at the span the semantic model resolved it at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The span of its token.
    pub span: Span,
    /// Its text, each byte one `char`.
    pub text: String,
}

impl Name {
    fn of(token: &SyntaxToken) -> Self {
        Self {
            span: token.span(),
            text: token.text_lossless(),
        }
    }
}

/// A file-level declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Its span.
    pub span: Span,
    /// The enums written inside it, a parameter's `enumflags:float{A, B}` among them, in
    /// order (FTEF-8.9).
    pub enumerations: Vec<Enumeration>,
    /// The span of its type, where the model expands a struct's fields (FTEF-9.29).
    pub ty: Option<Span>,
    /// The qualifiers written before its type (FTEF-15.1).
    pub qualifiers: Vec<Qualifier>,
    /// Its declarators, in order.
    pub declarators: Vec<Declarator>,
}

/// A parameter of a declarator's list, as a body of it declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param {
    /// One with a name.
    Named(Name),
    /// One the list leaves unnamed, at the span of its type: outside the vanilla profile the
    /// model declares it there (FTEF-19.93, GMQ-23.3); a lone `void` is no parameter
    /// (FTEF-15.3), so the model declares nothing for it.
    Unnamed(Span),
}

/// A declarator, file-level or local.
#[derive(Clone, Debug, PartialEq)]
pub struct Declarator {
    /// Its name; `None` where the parser left it out.
    pub name: Option<Name>,
    /// The default value of each parameter of its function type, from its own list or its
    /// type's (FTE-18.7); `None` when there is no list.
    pub defaults: Option<Vec<Option<Value>>>,
    /// The names of the parameters a body of it declares (QC-13.11, FTE-17.1): `qcc`'s
    /// `pr_parm_names` under the vanilla profile, each parameter's own name otherwise, from the
    /// list after its name, the last list before it (FTEF-21.7) or its type's; `None` when it
    /// has none, a typedef'd function type's (FTEF-7.5).
    pub params: Option<Vec<Param>>,
    /// The literals its array sizes write, in order (FTE-13.16).
    pub size_literals: Vec<Value>,
    /// Its initialiser.
    pub init: Option<Init>,
}

/// What initialises a declarator (QC-11.5).
#[derive(Clone, Debug, PartialEq)]
pub enum Init {
    /// A value.
    Value(Value),
    /// A function's body.
    Body(Body),
    /// A builtin number, `= #n` (QC-13.3).
    Builtin(Builtin),
    /// A braced initialiser (FTE-13.10, FTE-14.7).
    Aggregate(Aggregate),
}

/// A function's body, with what the code generator looks up in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Its span.
    pub span: Span,
    /// The declarators of its own local declarations, by where each name starts; a nested
    /// function's are in its own body.
    pub declarators: HashMap<usize, Declarator>,
    /// Where the names of its own locals' declarators start, in order, nested functions' left
    /// out (FTEF-32.16).
    pub locals: Vec<usize>,
    /// The default of the first `autocvar(NAME, default)` call of each `NAME` (FTEF-32.12).
    pub autocvars: HashMap<String, Value>,
    /// The function records it and the functions nested in it take (FTEF-18.2).
    pub records: usize,
}

/// A builtin initialiser, `= #n` (QC-13.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Builtin {
    /// Its span.
    pub span: Span,
    /// Its number, `None` when it has none (FTE-17.5).
    pub number: Option<Number>,
    /// FTEQCC's engine name for it, read with the flags it was lexed with (FTE-23.17,
    /// FTEF-12.12).
    pub engine_name: Option<String>,
}

/// A number a builtin or a reacc function's record is given, as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    /// The span of its token.
    pub span: Span,
    /// The number it reads as; `None` for one it does not read.
    pub value: Option<i32>,
}

/// A braced initialiser (FTE-13.10, FTE-14.7).
#[derive(Clone, Debug, PartialEq)]
pub struct Aggregate {
    /// Its span.
    pub span: Span,
    /// Its elements, in order.
    pub elements: Vec<Element>,
    /// The member each element names, when the braces are designated (FTEF-19.64).
    pub designated: Vec<String>,
}

/// An element of a braced initialiser.
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    /// Inner braces.
    Braces(Aggregate),
    /// A value.
    Value(Value),
    /// Anything else, at its span.
    Other(Span),
}

/// A value an initialiser, a default or an array size writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    /// Its span.
    pub span: Span,
    /// What it is.
    pub form: ValueForm,
}

/// What a value is, as the code generator reads it without statements.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueForm {
    /// A literal.
    Literal(LiteralText),
    /// A name; `literal` is FTEQCC's `__FUNC__` outside a function, the string
    /// `"<NO FUNCTION>"` (FTEF-14.82).
    Name {
        /// The name; `None` where the parser left it out.
        name: Option<Name>,
        /// The literal it is, when it is one.
        literal: Option<Literal>,
    },
    /// A cast of a value.
    Cast(Option<Box<Value>>),
    /// FTEQCC's `_(...)` of one value (FTEF-32.22).
    Translate(Box<Value>),
    /// Any other expression.
    Other,
}

/// A literal as written and as the lexer reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct LiteralText {
    /// Its value outside a function (QC-4 to QC-6, FTEF-16.8); `None` for one the lexer reads
    /// as no single literal.
    pub value: Option<Literal>,
    /// Its text, trimmed, which a C scalar's conversion reads (FTE-15.8, FTEF-19.81).
    pub text: String,
    /// Whether a part of the string is `__FUNC__`, which inside a function the semantic model
    /// reads (FTEF-14.81).
    pub function_part: FunctionPart,
}

/// Whether a string literal has a part that is `__FUNC__` (FTEF-14.81).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionPart {
    /// It has none.
    Absent,
    /// It has one.
    Present,
}

/// A literal's value (QC-4 to QC-6).
#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    /// A float, or a frame macro reference the preprocessor replaced (QC-8.5).
    Float(f32),
    /// A vector.
    Vector([f32; 3]),
    /// A string's bytes, escapes replaced.
    String(Vec<u8>),
}

/// An `enum` (FTE-15.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enumeration {
    /// Its items, in order.
    Items(Vec<Enumerator>),
    /// An `enum` with declarators of its own, at its span, which the code generator refuses.
    Declared(Span),
}

/// An item of an `enum`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enumerator {
    /// Its span.
    pub span: Span,
    /// Its name; `None` where the parser left it out.
    pub name: Option<Name>,
}

/// reacc's `TYPE function NAME(...)` (FTEF-35.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaccFunction {
    /// Its span.
    pub span: Span,
    /// Its name; `None` where the parser left it out.
    pub name: Option<Name>,
    /// Its record's `first_statement`, `-N` for `#N` and `N` for `external N`; `None` where
    /// the parser left the number out.
    pub first_statement: Option<Number>,
}

/// Another of reacc's definitions (FTEF-35.4, FTEF-35.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaccDef {
    /// The name it makes.
    pub name: Name,
    /// The words a `var` block's `real` or `vector` with `=` stores (FTEF-35.4).
    pub words: Vec<u32>,
}

impl FileOrder {
    /// The declarations of the file `parse` holds, read in `dialect`.
    #[must_use]
    pub fn of(parse: &Parse, dialect: Dialect) -> Self {
        let reader = Reader {
            dialect,
            lex: parse.lex_flags(),
        };
        let items = parse
            .tree()
            .map_or_default(|tree| tree.items().iter().map(|item| reader.item(item)).collect());
        Self {
            items,
            flags: parse.flags().to_vec(),
            diagnostics: parse.diagnostics().to_vec(),
        }
    }
}

/// What reads a file's items: its dialect and the lexer flags of each part of it.
#[derive(Clone, Copy)]
struct Reader<'p> {
    dialect: Dialect,
    lex: &'p [(usize, LexFlags)],
}

impl Reader<'_> {
    fn item(self, item: &SyntaxNode) -> Item {
        let span = item.span();
        let kind = if let Some(declaration) = ast::Declaration::cast(item.clone()) {
            // FTEF-35.7: a declaration's `function NAME(...)`, not a typedef's.
            match declaration
                .syntax()
                .children()
                .find_map(ast::ReaccFunction::cast)
            {
                Some(function) => ItemKind::ReaccFunction(Self::reacc_function(&function)),
                None => ItemKind::Declaration(self.declaration(&declaration)),
            }
        } else if let Some(enumeration) = ast::EnumDecl::cast(item.clone()) {
            ItemKind::Enumerations(vec![Self::enumeration(&enumeration)])
        } else if let Some(typedef) = ast::TypedefDecl::cast(item.clone()) {
            // FTE-15.5: `typedef enum { ... } NAME;` defines its items as an `enum` does.
            ItemKind::Enumerations(
                typedef
                    .syntax()
                    .children()
                    .filter_map(ast::EnumDecl::cast)
                    .map(|enumeration| Self::enumeration(&enumeration))
                    .collect(),
            )
        } else {
            self.reacc_def(item)
        };
        Item { span, kind }
    }

    fn declaration(self, declaration: &ast::Declaration) -> Declaration {
        let ty = declaration.ty();
        Declaration {
            span: declaration.syntax().span(),
            enumerations: declaration
                .syntax()
                .descendants()
                .filter_map(ast::EnumDecl::cast)
                .map(|enumeration| Self::enumeration(&enumeration))
                .collect(),
            ty: ty.as_ref().map(|ty| ty.syntax().span()),
            qualifiers: qualifiers_of(declaration.syntax()),
            declarators: declaration
                .declarators()
                .map(|declarator| self.declarator(&declarator, ty.as_ref()))
                .collect(),
        }
    }

    /// The declarator `declarator` of a declaration of type `ty`.
    fn declarator(self, declarator: &ast::Declarator, ty: Option<&ast::Type>) -> Declarator {
        let function_params = || match ty {
            Some(ast::Type::Function(function)) => function.params(),
            _ => None,
        };
        let defaults = declarator.params().or_else(function_params).map(|list| {
            list.params()
                .map(|param| param.default_value().map(|value| self.value(&value)))
                .collect()
        });
        // With `qcfuncs` off the type takes no list, and the last list before the declarator's
        // name is the function's (FTEF-21.7, FTEF-18.15).
        let names = |list: ast::ParamList| {
            let names = if self.dialect == Dialect::Vanilla {
                list.qcc_parm_names()
            } else {
                list.params().map(|param| param.name()).collect()
            };
            names
                .iter()
                .zip(list.params())
                .map(|(name, param)| match name {
                    Some(name) => Param::Named(Name::of(name)),
                    None => Param::Unnamed(param.syntax().span()),
                })
                .collect()
        };
        // A function type with no list of its own declares no parameter; only a type that is
        // no function type, a typedef's, leaves them to the model (FTEF-7.5).
        let params = match declarator
            .params()
            .or_else(|| declarator.prefix_params().pop())
        {
            Some(list) => Some(names(list)),
            None => match ty {
                Some(ast::Type::Function(function)) => {
                    Some(function.params().map_or_default(names))
                }
                _ => None,
            },
        };
        let mut size_literals = Vec::new();
        for suffix in declarator.array_suffixes() {
            size_literals.extend(
                suffix
                    .descendants()
                    .filter_map(ast::Expr::cast)
                    .filter(|expr| matches!(expr, ast::Expr::Literal(_)))
                    .map(|expr| self.value(&expr)),
            );
        }
        Declarator {
            name: declarator.name().as_ref().map(Name::of),
            defaults,
            params,
            size_literals,
            init: declarator.initializer().map(|init| self.init(&init)),
        }
    }

    fn init(self, init: &ast::Initializer) -> Init {
        match init {
            ast::Initializer::Value(expr) => Init::Value(self.value(expr)),
            ast::Initializer::Body(body) => Init::Body(self.body(body)),
            ast::Initializer::Builtin(builtin) => Init::Builtin(self.builtin(builtin)),
            ast::Initializer::Aggregate(aggregate) => Init::Aggregate(self.aggregate(aggregate)),
        }
    }

    fn builtin(self, builtin: &ast::Builtin) -> Builtin {
        let span = builtin.syntax().span();
        Builtin {
            span,
            number: builtin.number().map(|token| Number {
                span: token.span(),
                value: qc_syntax::builtin_binum(&token.text_lossless(), self.dialect),
            }),
            engine_name: builtin.engine_name(LexFlags::at(self.lex, span.start)),
        }
    }

    /// The body `body`: its own locals' declarators, its `autocvar` defaults and its records.
    /// A nested function's locals are its own body's, built once, where it is declared.
    fn body(self, body: &ast::FunctionBody) -> Body {
        let root = body.syntax();
        let mut autocvars = HashMap::new();
        let mut records: usize = 0;
        for node in root.descendants() {
            if node.kind() == SyntaxKind::FunctionBody {
                records = records.saturating_add(1);
                continue;
            }
            let Some(call) = ast::CallExpr::cast(node) else {
                continue;
            };
            let is_autocvar = matches!(call.callee(), Some(ast::Expr::Name(callee))
                if callee.name().is_some_and(|t| t.text_lossless() == "autocvar"));
            let args: Vec<ast::Expr> = call.args().map_or_default(|a| a.args().collect());
            if let (true, Some(ast::Expr::Name(first)), Some(default)) =
                (is_autocvar, args.first(), args.get(1))
                && let Some(token) = first.name()
            {
                autocvars
                    .entry(token.text_lossless())
                    .or_insert_with(|| self.value(default));
            }
        }
        // FTEF-32.16: the body's own locals, those of nested functions left to them.
        let mut declarators = HashMap::new();
        let mut locals = Vec::new();
        let own = root
            .descendants()
            .filter_map(ast::LocalDecl::cast)
            .filter(|local| {
                !local
                    .syntax()
                    .ancestors()
                    .skip(1)
                    .take_while(|node| node != root)
                    .any(|node| node.kind() == SyntaxKind::FunctionBody)
            });
        for local in own {
            let ty = local.ty();
            for declarator in local.declarators() {
                if let Some(name) = declarator.name() {
                    let at = name.span().start;
                    locals.push(at);
                    declarators
                        .entry(at)
                        .or_insert_with(|| self.declarator(&declarator, ty.as_ref()));
                }
            }
        }
        Body {
            span: root.span(),
            declarators,
            locals,
            autocvars,
            records,
        }
    }

    fn aggregate(self, aggregate: &ast::AggregateInit) -> Aggregate {
        Aggregate {
            span: aggregate.syntax().span(),
            elements: aggregate
                .syntax()
                .children()
                .map(|element| {
                    if let Some(inner) = ast::AggregateInit::cast(element.clone()) {
                        Element::Braces(self.aggregate(&inner))
                    } else if let Some(expr) = ast::Expr::cast(element.clone()) {
                        Element::Value(self.value(&expr))
                    } else {
                        Element::Other(element.span())
                    }
                })
                .collect(),
            designated: aggregate.designated_names(),
        }
    }

    /// The value `expr` is, as the code generator reads it without statements.
    fn value(self, expr: &ast::Expr) -> Value {
        let span = expr.syntax().span();
        let form = match expr {
            ast::Expr::Literal(literal) => ValueForm::Literal(self.literal(literal, span)),
            ast::Expr::Name(name) => {
                let token = name.name();
                // FTEF-14.82: outside every function `__FUNC__` is the string "<NO FUNCTION>".
                let literal = (self.dialect.has_fteqcc_extensions()
                    && name.scope().is_none()
                    && token
                        .as_ref()
                        .is_some_and(|t| is_function_name(&t.text_lossless())))
                .then(|| Literal::String(NO_FUNCTION.as_bytes().to_vec()));
                ValueForm::Name {
                    name: token.as_ref().map(Name::of),
                    literal,
                }
            }
            ast::Expr::Cast(cast) => {
                ValueForm::Cast(cast.operand().map(|operand| Box::new(self.value(&operand))))
            }
            ast::Expr::Call(call) => self.translated(call).unwrap_or(ValueForm::Other),
            ast::Expr::Paren(_)
            | ast::Expr::Not(_)
            | ast::Expr::Binary(_)
            | ast::Expr::Field(_)
            | ast::Expr::Postfix(_)
            | ast::Expr::Ternary(_)
            | ast::Expr::Index(_)
            | ast::Expr::Unary(_)
            | ast::Expr::Vector(_)
            | ast::Expr::Sizeof(_) => ValueForm::Other,
        };
        Value { span, form }
    }

    /// FTEF-32.22: `_(value)`, FTEQCC's translation of one value.
    fn translated(self, call: &ast::CallExpr) -> Option<ValueForm> {
        let ast::Expr::Name(name) = call.callee()? else {
            return None;
        };
        (name.name()?.text_lossless() == "_").then_some(())?;
        let list = call.args()?;
        let mut args = list.args();
        let (Some(only), None) = (args.next(), args.next()) else {
            return None;
        };
        Some(ValueForm::Translate(Box::new(self.value(&only))))
    }

    /// A literal's value as the lexer reads its text (QC-4 to QC-6) with the flags it was lexed
    /// with (FTEF-12.12), whose `macroinstrings` the preprocessor has applied; a frame macro
    /// reference is the number the preprocessor wrote in its place (QC-8.5).
    fn literal(self, literal: &ast::Literal, span: Span) -> LiteralText {
        let flags = LexFlags::at(self.lex, span.start).with(LexFlag::MacroInStrings, false);
        let lex = |text: &[u8]| qc_lexer::lex_flagged(text, self.dialect, flags, &|_| None);
        let text = literal.syntax().text();
        let text = String::from_utf8_lossy(&text).trim().to_owned();
        let function_part = if literal
            .syntax()
            .child_tokens()
            .any(|part| part.kind() == SyntaxKind::Name)
        {
            FunctionPart::Present
        } else {
            FunctionPart::Absent
        };
        let value = if literal.kind() == Some(ast::LiteralKind::String) {
            // FTEF-16.8: a string's adjacent parts are one string.
            let mut joined = Vec::new();
            let mut whole = true;
            for part in literal.syntax().child_tokens() {
                if part.kind().is_trivia() {
                    continue;
                }
                // FTEF-14.81: a part that is `__FUNC__`, outside every function.
                if part.kind() == SyntaxKind::Name {
                    joined.extend_from_slice(NO_FUNCTION.as_bytes());
                    continue;
                }
                let lexed = lex(part.text());
                let [
                    Token {
                        kind: TokenKind::String(bytes),
                        ..
                    },
                ] = lexed.tokens.as_slice()
                else {
                    whole = false;
                    break;
                };
                joined.extend_from_slice(bytes);
            }
            whole.then_some(Literal::String(joined))
        } else {
            literal.token().and_then(|token| {
                let lexed = lex(token.text());
                match lexed.tokens.as_slice() {
                    [token] => match &token.kind {
                        TokenKind::Float(value) => Some(Literal::Float(*value)),
                        TokenKind::Vector(value) => Some(Literal::Vector(*value)),
                        TokenKind::String(bytes) => Some(Literal::String(bytes.clone())),
                        TokenKind::Name(_)
                        | TokenKind::Punct(_)
                        | TokenKind::FrameRef(_)
                        | TokenKind::Frames(_)
                        | TokenKind::FrameCommand(_) => None,
                    },
                    _ => None,
                }
            })
        };
        LiteralText {
            value,
            text,
            function_part,
        }
    }

    fn enumeration(enumeration: &ast::EnumDecl) -> Enumeration {
        if enumeration.declarators().next().is_some() {
            return Enumeration::Declared(enumeration.syntax().span());
        }
        Enumeration::Items(
            enumeration
                .enumerators()
                .map(|item| Enumerator {
                    span: item.span(),
                    name: item
                        .child_tokens()
                        .find(|t| t.kind() == SyntaxKind::Name)
                        .as_ref()
                        .map(Name::of),
                })
                .collect(),
        )
    }

    fn reacc_function(function: &ast::ReaccFunction) -> ReaccFunction {
        ReaccFunction {
            span: function.syntax().span(),
            name: function.name().as_ref().map(Name::of),
            first_statement: function.number().map(|(token, how)| {
                let number = how.of(&token.text_lossless());
                let first = match how {
                    ReaccNumber::Builtin => number.and_then(i32::checked_neg),
                    ReaccNumber::External => number,
                };
                Number {
                    span: token.span(),
                    value: first,
                }
            }),
        }
    }

    /// The definition reacc item `node` makes, and a `var` block's words (FTEF-35.4).
    fn reacc_def(self, node: &SyntaxNode) -> ItemKind {
        let name = match node.kind() {
            SyntaxKind::ReaccEndSysGlobals | SyntaxKind::ReaccEndSysFields => {
                node.child_tokens().find(|t| !t.kind().is_trivia())
            }
            SyntaxKind::ReaccFunctionName => {
                ast::ReaccFunctionName::cast(node.clone()).and_then(|n| n.name())
            }
            SyntaxKind::ReaccVar => ast::ReaccVar::cast(node.clone()).and_then(|n| n.name()),
            SyntaxKind::ReaccField => ast::ReaccField::cast(node.clone()).and_then(|n| n.name()),
            _ => None,
        };
        let Some(name) = name else {
            return ItemKind::Other;
        };
        let words = ast::ReaccVar::cast(node.clone()).map_or_default(|line| {
            line.values()
                .iter()
                .filter_map(|token| token.float_value(self.lex))
                .map(f32::to_bits)
                .collect()
        });
        ItemKind::ReaccDef(ReaccDef {
            name: Name::of(&name),
            words,
        })
    }
}
