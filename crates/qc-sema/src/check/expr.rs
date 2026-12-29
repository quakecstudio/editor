// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_RefExpression, QCC_PR_ChooseOpcode

//! The type of each expression of a body: terms and operators (FTEF-23).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, BinaryOp};

use crate::cast::Source;
use crate::check::assign::{assign_spelling, joined_string};
use crate::check::constant::{Constant, unquoted};
use crate::check::convert::{Choice, Operand, choose_opcode};
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::opcodes::{OpType, candidates, row};
use crate::check::statement::Case;
use crate::intrinsic::Intrinsic;
use crate::tree;

use crate::check::flow::Layout;
use crate::check::{Constness, Env, FunctionFacts, Reference, Sym, TypedBody, Value};
use crate::symbol::{DefId, DefKind};
use crate::ty::{FunctionType, ParamLabels, SimpleType, Type};
use crate::ty::{VarargCount, VarargFloats};

/// The checker of one body.
pub(super) struct Checker<'e> {
    pub(super) env: &'e mut dyn Env,
    /// Whether the checker is in a condition of `if`, `while` or `do`, outside parentheses
    /// (FTEQCC's `conditional`).
    pub(super) in_condition: bool,
    /// The function whose body it is.
    pub(super) function: FunctionFacts,
    /// Whether `return =` or a bare `return;` made the function its return value
    /// (`pr_scope->returndef`).
    pub(super) returned: bool,
    /// Whether the checker reads an initialiser at global scope, where no statement may be
    /// generated (`!pr_scope`, FTEF-34.9).
    pub(super) global: bool,
    /// Whether the body is a function defined inside another, whose `goto`s the enclosing
    /// function's check looks for labels (FTEF-34.12).
    pub(super) nested: bool,
    /// The cases of each `switch` being read, the innermost last, which a `case` statement
    /// anywhere in its body joins (FTEF-16.16).
    pub(super) switches: Vec<Vec<Case>>,
    /// Whether the function has made its `this` alias ([`super::Object::ThisAlias`]).
    pub(super) this_aliased: bool,
    /// What the typed tree records of the body.
    pub(super) record: Record,
    /// The model of the code FTEQCC emits for the body, which decides the emission diagnostics.
    pub(super) emission: Emission,
    /// The reports the checker holds until it has read further.
    pub(super) held: Held,
}

/// What the typed tree records of a body as the checker reads it (ADR-0032).
#[derive(Default)]
pub(super) struct Record {
    /// The typed tree of the body, built as each statement and expression is read (ADR-0032).
    pub(super) tree: tree::Builder,
    /// The opcode `QCC_PR_ChooseOpcode` picks for each operator, by its span, which the tree
    /// records on that span's node.
    pub(super) opcodes: HashMap<(usize, usize), Op>,
    /// The helper function called, by the span of the operator or the conversion the target
    /// lacks it was called for (FTE-19.11), which the tree records on that span's node.
    pub(super) helpers: HashMap<(usize, usize), DefId>,
    /// The bitfield an 8- or 16-bit member is whose reference keeps none, by its span: one of
    /// an element at an index that is no constant (FTEF-6.46), which the tree records on that
    /// span's node.
    pub(super) bitfields: HashMap<(usize, usize), crate::Bitfield>,
    /// Each `spawn(Class)` written as its statements, by its span: `spawnfunc_Class`
    /// (FTEF-9.23), which the tree records as the call's definition.
    pub(super) spawns: HashMap<(usize, usize), DefId>,
    /// Each call of the intrinsic `va_arg(index, TYPE)` or `...(index, TYPE)`, by its span
    /// (FTEF-32.36), which the tree records as its kind.
    pub(super) va_args: HashSet<(usize, usize)>,
    /// The jump the last [`Checker::branch`] chose by the condition's type, before a `NOT` it
    /// drops (FTEF-34.16) or a comparison with 0 it makes (FTEF-30.19): the jump the
    /// statement's node records, which the lowering shortens or compares as FTEQCC does.
    pub(super) branch_chosen: Option<Op>,
    /// The first part of the body the tree leaves out, which the checker cannot lay out.
    pub(super) omitted: Option<super::Omission>,
}

impl Record {
    /// Records that the tree leaves out `omission`, the first such part kept.
    pub(super) fn omit(&mut self, omission: super::Omission) {
        self.omitted.get_or_insert(omission);
    }
}

/// The checker's model of the code FTEQCC emits for a body: no statement, only what decides
/// which emission diagnostics appear and the `temp_N` they name (ADR-0032, "Amendment").
#[derive(Default)]
pub(super) struct Emission {
    /// The statements generated so far, as far as the checks of the finished function read them.
    pub(super) layout: Layout,
    /// The statements emitted so far, `numstatements`, which a `case` value may not change.
    pub(super) emitted: usize,
    /// The temporary the last statement FTEQCC writes makes, which a store of it folds into
    /// (`opt_assignments`, FTEF-30.3) and so does not take or free one (FTEF-27.16).
    pub(super) last_temp: Option<u32>,
    /// The opcode of the last statement FTEQCC writes, when it is one [`Checker::generate`]
    /// wrote, which an `OP_ADD_I` (FTEF-27.24) or a jump (FTEF-34.16) after it may rewrite.
    pub(super) last_op: Option<Op>,
    /// The value the last statement multiplied by a word's size, `OP_MUL_I`, which an
    /// `OP_ADD_I` of its temporary rewrites (FTEF-27.24).
    pub(super) scaled_index: Option<Value>,
    /// Whether a call's value is still to be read from the return global, which a call or a
    /// jump made before it is read copies out first by a statement of its own (FTE-18.13).
    pub(super) live_return: bool,
    /// Whether the last statement, a `NOT`, read a call's value still live, which is live
    /// again when a jump drops the `NOT` (FTEF-34.16).
    pub(super) not_of_return: bool,
    /// Whether the condition being tested is also the value read after, as `c ?: b`'s is, so
    /// that the `NOT` that made it is kept (FTEF-34.16).
    pub(super) keeps_condition: bool,
}

/// The reports a check holds until it has read further, and the warnings it gives once.
#[derive(Default)]
pub(super) struct Held {
    /// Where each line's first statement starts, for a warning FTEQCC gives at a statement's
    /// line (`statements[st].linenum`, FTEF-34.6).
    pub(super) line_starts: std::collections::BTreeMap<u32, qc_diag::Span>,
    /// A token the statement does not take, found where an expression ended early, reported
    /// once the statement has read the expression it has (FTEF-24.10).
    pub(super) pending: Option<(String, qc_diag::Span)>,
    /// The token a definition's value ended before, `[` or what follows a value in parentheses,
    /// reported once the definition has read the value it has (FTEF-18.38, FTEF-16.15).
    pub(super) stray: Option<(qc_diag::Span, String)>,
    /// The locals whose address was taken, each warned of once (`addressedwarned`).
    pub(super) addressed: HashSet<DefId>,
}

/// A fatal error reported: FTEQCC's `QCC_PR_ParseError`, after which nothing more of the
/// statement is checked (FTEF-23.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fatal;

/// The value of an expression, or the fatal error that ended its statement.
pub(super) type Checked = Result<Value, Fatal>;

impl<'e> Checker<'e> {
    pub(super) fn new(env: &'e mut dyn Env) -> Self {
        Self {
            function: env.function(),
            env,
            in_condition: false,
            returned: false,
            global: false,
            nested: false,
            switches: Vec::new(),
            this_aliased: false,
            record: Record::default(),
            emission: Emission::default(),
            held: Held::default(),
        }
    }

    /// What a cast reads `value` as: a constant as its literal, but a strict enum's value as
    /// of its enum, whose null constant casts to no other type (FTEF-19.10).
    pub(super) fn cast_source<'v>(&self, value: &'v Value) -> Source<'v> {
        if self.env.strict_enum(&value.ty) {
            Source::Typed(&value.ty)
        } else {
            value.source()
        }
    }

    pub(super) fn finish(self) -> TypedBody {
        TypedBody {
            start: 0,
            omitted: self.record.omitted,
            tree: self.record.tree.finish(self.env.context()),
        }
    }

    pub(super) fn block(&mut self, block: &ast::Block) {
        for stmt in block.statements() {
            self.statement(&stmt);
        }
    }

    /// The value of `expr`, if it is there.
    pub(super) fn expr_of(&mut self, expr: Option<ast::Expr>) -> Checked {
        expr.map_or_else(|| Ok(Value::unknown()), |e| self.expr(&e))
    }

    /// The value of `expr`, its type recorded.
    pub(super) fn expr(&mut self, expr: &ast::Expr) -> Checked {
        // `match` rather than `?`, which keeps the frame every nested expression adds small
        // (QC-27.15).
        let open = self.record.tree.open();
        let checked = self.term(expr);
        self.close_expr(open, expr, checked.as_ref().ok());
        checked
    }

    /// Ends the node of `expr` in the tree, with what the check made of it, `value` when no
    /// fatal error ended it (ADR-0032). Never inlined, so that the frame each nested expression
    /// adds to [`Self::expr`] stays small (QC-27.15).
    #[inline(never)]
    fn close_expr(&mut self, open: tree::Open, expr: &ast::Expr, value: Option<&Value>) {
        let span = expr.syntax().span();
        let assign = match expr {
            ast::Expr::Binary(binary) if binary.op().and_then(assign_spelling).is_some() => {
                tree::Assignment::Assigns
            }
            _ => tree::Assignment::Not,
        };
        // `autocvar`'s value is the global it names, which no other call's is.
        let autocvar = match (expr, value.map(|value| &value.sym)) {
            (ast::Expr::Call(_), Some(&Sym::Def(def, _, 0))) => Some(def),
            _ => None,
        };
        let spawnfunc = match expr {
            ast::Expr::Call(_) => self.record.spawns.get(&(span.start, span.end)).copied(),
            _ => None,
        };
        let length = match expr {
            ast::Expr::Call(call) if self.is_length(call) => tree::Intrinsic::Length,
            ast::Expr::Call(_) if autocvar.is_some() => tree::Intrinsic::Autocvar,
            ast::Expr::Call(_) if spawnfunc.is_some() => tree::Intrinsic::Spawn,
            ast::Expr::Call(_) if self.record.va_args.contains(&(span.start, span.end)) => {
                tree::Intrinsic::VaArg
            }
            _ => tree::Intrinsic::Not,
        };
        let def = match expr {
            // FTEF-17.14: the keyword `this` names `self`.
            ast::Expr::Name(name) => self.named_def(name).or_else(|| {
                value
                    .filter(|value| value.name.as_deref() == Some("this"))
                    .and_then(|value| value.sym.def())
            }),
            // A member named by a name: the definition the name resolves to, a field of an
            // entity's.
            ast::Expr::Field(field) => match field.field() {
                Some(ast::Expr::Name(name)) => name
                    .name()
                    .and_then(|token| self.env.reference(token.span().start)),
                _ => None,
            },
            ast::Expr::Call(_) => autocvar.or(spawnfunc),
            _ => None,
        };
        let typed = tree::Typed {
            ty: value.map(|value| value.ty.clone()),
            constant: value.and_then(Value::known),
            def,
            opcode: tree::recorded_at(expr, &self.record.opcodes),
            string: value.and_then(|value| value.bytes.as_deref().map(<[u8]>::to_vec)),
            member: match expr {
                ast::Expr::Field(field) => field
                    .field()
                    .as_ref()
                    .and_then(super::member::selector_name),
                _ => None,
            }
            .map(|(name, _)| name),
            etype: value.and_then(|value| self.etype_of(&value.ty)),
            helper: tree::recorded_at(expr, &self.record.helpers),
            bitfield: value
                .and_then(|value| value.bitfield)
                .or_else(|| tree::recorded_at(expr, &self.record.bitfields)),
            accessor: match value.map(|value| &value.reference) {
                Some(Reference::Accessor(accessor)) => {
                    let facts = &accessor.facts;
                    let def = |name: &Option<String>| {
                        name.as_deref().and_then(|name| self.env.helper(name))
                    };
                    Some(tree::Accessor {
                        getter: def(&facts.getter),
                        setter: def(&facts.setter),
                        indexer: facts.indexer.clone(),
                        set_ty: facts.set_ty.clone(),
                    })
                }
                _ => None,
            },
        };
        self.record.tree.close(
            open,
            tree::Kind::Expr(tree::Expr::of(expr, assign, length)),
            span,
            typed,
        );
    }

    /// The value of `expr` by its kind. Each kind is its own method, so that the frame a nested
    /// expression adds stays small (QC-27.16).
    fn term(&mut self, expr: &ast::Expr) -> Checked {
        match expr {
            ast::Expr::Literal(literal) => Ok(self.literal(literal)),
            ast::Expr::Name(name) => Ok(self.name(name)),
            ast::Expr::Paren(paren) => self.paren(paren),
            ast::Expr::Binary(binary) => match binary.op() {
                Some(op) if assign_spelling(op).is_some() => self.assign(binary, op),
                Some(_) | None => self.binary(binary),
            },
            ast::Expr::Postfix(postfix) => self.postfix(postfix),
            ast::Expr::Field(field) => self.member(field),
            ast::Expr::Not(not) => self.not(not),
            ast::Expr::Ternary(ternary) => self.ternary(ternary),
            ast::Expr::Unary(unary) => self.unary(unary),
            ast::Expr::Cast(cast) => self.cast(cast),
            ast::Expr::Vector(vector) => self.vector_expr(vector),
            ast::Expr::Sizeof(sizeof) => self.sizeof(sizeof),
            ast::Expr::Call(call) if self.is_length(call) => {
                let operand = call.args().and_then(|args| args.args().next());
                self.length(operand, call.syntax().span())
            }
            ast::Expr::Index(index) => self.index(index),
            ast::Expr::Call(call) => self.call(call),
        }
    }

    /// `(e)`: the value inside, which is no condition's whole.
    fn paren(&mut self, paren: &ast::ParenExpr) -> Checked {
        let in_condition = std::mem::replace(&mut self.in_condition, false);
        let value = self.expr_of(paren.expr());
        self.in_condition = in_condition;
        let value = value?;
        self.end_of_construct()?;
        Ok(value)
    }

    /// FTEF-24.10: the end of a construct that expects its own token, `)` or `]`: a token an
    /// expression in it ended before is the fatal error "expected TOKEN, found X".
    pub(super) fn end_of_construct(&mut self) -> Result<(), Fatal> {
        match self.held.pending.take() {
            Some((message, span)) => {
                self.env.report(Code::E0204, span, message);
                Err(Fatal)
            }
            None => Ok(()),
        }
    }

    /// Whether `call` is the intrinsic `_length(e)`: its callee the name `_length` with no
    /// definition (FTEF-30.11).
    fn is_length(&self, call: &ast::CallExpr) -> bool {
        let Some(ast::Expr::Name(name)) = call.callee() else {
            return false;
        };
        name.name().is_some_and(|token| {
            token.text_lossless() == "_length" && self.env.reference(token.span().start).is_none()
        })
    }

    /// A string constant whose text is `text` and whose bytes, if they were read, are `bytes`.
    pub(super) fn string_constant(text: &str, bytes: Option<Vec<u8>>) -> Value {
        Value {
            text: Some(text.into()),
            bytes: bytes.map(Rc::from),
            ..Value::constant(Constant::string(text.is_empty()))
        }
    }

    /// FTEF-14.82: what `__FUNC__` is here: the function's name, or `<NO FUNCTION>` outside
    /// every function.
    pub(super) fn function_name(&self) -> &str {
        if self.function.name.is_empty() {
            super::NO_FUNCTION
        } else {
            &self.function.name
        }
    }

    pub(super) fn literal(&mut self, literal: &ast::Literal) -> Value {
        let Some(token) = literal.token() else {
            return Value::unknown();
        };
        match literal.kind() {
            Some(ast::LiteralKind::String) => {
                // FTEF-14.81: a part that is `__FUNC__` is written as the string it is.
                let written: String = literal
                    .syntax()
                    .child_tokens()
                    .map(|part| match part.kind() {
                        qc_syntax::SyntaxKind::Name => format!("\"{}\"", self.function_name()),
                        _ => part.text_lossless(),
                    })
                    .collect();
                let flags = self.env.lex_flags_at(token.span().start);
                let joined = joined_string(
                    literal.syntax(),
                    self.function_name(),
                    (self.env.lex_dialect(), flags),
                );
                Self::string_constant(&unquoted(&written), joined)
            }
            Some(ast::LiteralKind::Vector) => {
                let flags = self.env.lex_flags_at(token.span().start);
                // The lexer reads the token's bytes, not their Latin-1 text (QC-1.1).
                let lexed =
                    qc_lexer::lex_flagged(token.text(), self.env.lex_dialect(), flags, &|_| None);
                match lexed.tokens.first().map(|t| &t.kind) {
                    Some(qc_lexer::TokenKind::Vector(v)) => Value::constant(Constant::vector(*v)),
                    Some(_) | None => Value::of(Type::Simple(SimpleType::Vector)),
                }
            }
            Some(ast::LiteralKind::FrameRef) => Value::of(Type::Simple(SimpleType::Float)),
            Some(ast::LiteralKind::Float) => {
                let flags = self.env.lex_flags_at(token.span().start);
                let text = token.text_lossless();
                // FTEF-13.3: a character constant, `'0'`, is its character's code, which the
                // lexer reads.
                if text.starts_with('\'') {
                    let lexed =
                        qc_lexer::lex_flagged(token.text(), self.env.lex_dialect(), flags, &|_| {
                            None
                        });
                    return match lexed.tokens.first().map(|t| &t.kind) {
                        Some(qc_lexer::TokenKind::Float(code)) => {
                            Value::constant(Constant::float(*code))
                        }
                        Some(_) | None => Value::of(Type::Simple(SimpleType::Float)),
                    };
                }
                Value::constant(Constant::of_number(&text, flags))
            }
            None => Value::unknown(),
        }
    }

    fn name(&mut self, name: &ast::NameRef) -> Value {
        // `::name` and `Scope::name` both hold a `::`.
        let scoped = name
            .syntax()
            .child_tokens()
            .any(|t| t.kind() == qc_syntax::SyntaxKind::ColonColon);
        let Some(token) = name.name() else {
            return Value::unknown();
        };
        // FTEF-17.18: in a member function `self` is `this` ("class code uses self as though
        // it was 'this'"), with the warning `WARN_SELFNOTTHIS`.
        if !scoped
            && token.text() == b"self"
            && let Some(class) = self.env.this_type()
        {
            let message = "'self' used inside OO function, use 'this'.".to_owned();
            self.env.report(Code::W0316, token.span(), message);
            return self.this(class, super::Object::ThisAlias);
        }
        let Some(def) = self.env.reference(token.span().start) else {
            // FTEF-17.14: `this` is the entity `self` as the function's class.
            if !scoped
                && token.text() == b"this"
                && let Some(class) = self.env.this_type()
            {
                return self.this(class, super::Object::Named);
            }
            // FTEF-14.82: `__FUNC__` is the string of the function's name.
            if !scoped && self.env.fteqcc() && super::is_function_name(&token.text_lossless()) {
                let name = self.function_name().to_owned();
                return Self::string_constant(&name, Some(name.clone().into_bytes()));
            }
            // FTEF-19.80: `nil` that names no definition is `QCC_MakeIntConst(0)`.
            if !scoped && token.text() == b"nil" && self.env.fteqcc() {
                return Value::constant(Constant::int(0));
            }
            return Value::unknown();
        };
        let def = self.named_def(name).unwrap_or(def);
        self.def_value(def, &token, scoped)
    }

    /// The definition `name` reads: the one it resolves to; FTEF-9.30: of `CLASS::NAME`,
    /// `this::NAME` and `super::NAME` of a virtual member its function, the definition of that
    /// name, tried before the member's field `CLASS::__mNAME`.
    fn named_def(&self, name: &ast::NameRef) -> Option<DefId> {
        let def = self.env.reference(name.name()?.span().start)?;
        Some(
            self.env
                .virtual_function(def)
                .filter(|_| name.scope().is_some())
                .unwrap_or(def),
        )
    }

    /// FTEF-17.14: `this` in a member function, of type `class`: the global `self` as the
    /// class, `d = QCC_PR_GetSRef(type_entity, "self", NULL, true, 0, false); d.cast =
    /// pr_classtype;`, which a statement names as `self`.
    ///
    /// FTEF-9.26: a member named bare, or `self`, makes the function's `this` alias, and the
    /// keyword `this` after it finds that definition by its name before the keyword is tried,
    /// so it is the alias from then on.
    fn this(&mut self, class: Type, object: super::Object) -> Value {
        self.this_aliased |= object == super::Object::ThisAlias;
        let object = if self.this_aliased {
            super::Object::ThisAlias
        } else {
            object
        };
        let sym = self
            .env
            .helper("self")
            .map_or(Sym::Temp, |def| Sym::Def(def, self.env.constant(def), 0));
        Value {
            name: Some("this".to_owned()),
            sym,
            object,
            ..Value::of(class)
        }
    }

    /// Whether the name `token` is the base of an index, `name[...]`, which
    /// `QCC_PR_ParseRefArrayPointer` reads before the name's reference is settled.
    fn indexed(token: &qc_syntax::SyntaxToken) -> bool {
        let name = token.parent();
        name.parent()
            .and_then(ast::IndexExpr::cast)
            .and_then(|index| index.base())
            .is_some_and(|base| *base.syntax() == name)
    }

    /// The value of the definition `def` named by `token`, `::`-scoped or not
    /// ([`Checker::name`]).
    pub(super) fn def_value(
        &mut self,
        def: DefId,
        token: &qc_syntax::SyntaxToken,
        scoped: bool,
    ) -> Value {
        let array = self.env.is_array(def);
        let constness = self.env.constness(def);
        // A definition written with a typedef's name is of the type the name stands for.
        let Some(ty) = self
            .env
            .definition(def)
            .map(|def| self.env.typedef_free(&def.ty))
        else {
            return Value::unknown();
        };
        let name = token.text_lossless();
        // FTEF-17.14: in a member function's body a field named bare is `this.field`, the
        // value it holds (`QCC_PR_ParseRefValue`, `pr_classtype && expandmemberfields`), and so
        // is a class's member field, which holds its own type.
        let member_field = self
            .env
            .definition(def)
            .is_some_and(|d| d.member_of.is_some() && d.kind == DefKind::Field);
        let held = match &ty {
            Type::Field(held) => Some(held.as_ref().clone()),
            _ if member_field => Some(ty.clone()),
            _ => None,
        };
        // `::name` and `this::name` keep the field itself, for the `find` builtin and the like
        // (`expandmemberfields = false;`).
        if let Some(held) = held
            && self.env.in_class()
            && !scoped
        {
            let this = self.this(Type::Unknown, super::Object::ThisAlias);
            return Value::field_of(&this, name, held, Some(def));
        }
        // FTEF-21.30: under `brokenarray` an array named with no index is its first element
        // (`if (r->type == REF_ARRAYHEAD && flag_brokenarrays) { r->type = REF_GLOBAL; ... }`).
        let broken = array
            && self.env.fteqcc()
            && self
                .env
                .flags_at(token.span().start)
                .has(FteFlag::Brokenarrays)
            && !Self::indexed(token);
        Value {
            reference: if array && !broken {
                Reference::ArrayHead(None)
            } else {
                Reference::Global
            },
            constness,
            name: Some(name),
            // `sym->constant`, which a function's and a field's definition are (FTEF-28.4).
            sym: Sym::Def(def, self.env.constant(def), 0),
            // `QCC_DefToRef`: `!!def.sym->constant || def.sym->temp`.
            readonly: self.env.constant(def),
            text: self.env.string_text(def).map(|t| t.as_str().into()),
            ..Value::of(ty)
        }
    }

    /// A binary operator: the opcode `QCC_PR_ChooseOpcode` picks for its operands gives its type
    /// (FTEF-23.4).
    fn binary(&mut self, binary: &ast::BinaryExpr) -> Checked {
        // FTEF-18.5: `a, b` reads `a`, discards it, and is `b`.
        if binary.op() == Some(BinaryOp::Comma) {
            let discarded = self.value(binary.lhs())?;
            // FTE-18.13: a call's value nothing reads is freed, so no clobber copies it.
            if discarded.returned {
                self.emission.live_return = false;
            }
            return self.value(binary.rhs());
        }
        let lhs = self.value(binary.lhs())?;
        let lhs = match binary.op() {
            Some(op @ (BinaryOp::And | BinaryOp::Or)) => self.logic_test(op, lhs, binary)?,
            _ => lhs,
        };
        let rhs = self.value(binary.rhs())?;
        if binary.op() == Some(BinaryOp::Pow) && self.env.gmqcc() {
            return Ok(self.power(binary, &lhs, &rhs));
        }
        let value = self.operator(binary, &lhs, &rhs);
        Ok(value?.unwrap_or_else(Value::unknown))
    }

    /// GMQCC's `a ** b` (GMQ-25): of two floats, or "invalid types used in exponentiation"
    /// (GMQ-25.1); of two constants, C's `powf` of them (GMQ-25.2); else a call of the program's
    /// builtin `pow` (GMQ-25.3). With no such builtin it is a call of GMQCC's own `pow`, the
    /// intrinsic (GMQ-33.1).
    fn power(&mut self, binary: &ast::BinaryExpr, lhs: &Value, rhs: &Value) -> Value {
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        let float = Type::Simple(SimpleType::Float);
        if lhs.ty != float || rhs.ty != float {
            let message = format!(
                "invalid types used in exponentiation: {} and {}",
                self.env.type_name(&lhs.ty),
                self.env.type_name(&rhs.ty)
            );
            self.env.report(Code::E0302, span, message);
            return Value::unknown();
        }
        if let (Some(a), Some(b)) = (lhs.known(), rhs.known()) {
            let [a, ..] = a.words();
            let [b, ..] = b.words();
            return Value::constant(Constant::float(f32::from_bits(a).powf(f32::from_bits(b))));
        }
        let pow = self
            .env
            .helper("pow")
            .filter(|&pow| self.env.builtin(pow))
            .or_else(|| self.env.intrinsic(Intrinsic::Pow, span));
        match pow {
            Some(pow) => self.helper_value(pow, &[lhs, rhs], &Value::of(float), span),
            None => Value::unknown(),
        }
    }

    /// The value of the binary operator `binary` of `lhs` and `rhs`; `None` when it is not
    /// followed: an assignment, an operand of a type the model does not follow, or an array.
    fn operator(
        &mut self,
        binary: &ast::BinaryExpr,
        lhs: &Value,
        rhs: &Value,
    ) -> Result<Option<Value>, Fatal> {
        let Some(op) = binary.op() else {
            return Ok(None);
        };
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        self.operator_at(op, span, lhs, rhs)
    }

    /// [`Checker::operator`] of the operator `op` at `span`, its statements lowered to a
    /// fragment of the intermediate layer kept by `span` when the layer holds every step.
    pub(super) fn operator_at(
        &mut self,
        op: BinaryOp,
        span: Span,
        lhs: &Value,
        rhs: &Value,
    ) -> Result<Option<Value>, Fatal> {
        self.operator_lowered(op, span, lhs, rhs)
    }

    /// [`Checker::operator_at`] once its inputs are tagged.
    fn operator_lowered(
        &mut self,
        op: BinaryOp,
        span: Span,
        lhs: &Value,
        rhs: &Value,
    ) -> Result<Option<Value>, Fatal> {
        let Some(spelling) = binary_spelling(op) else {
            return Ok(None);
        };
        // An array named bare is its head, a pointer (`REF_ARRAYHEAD`), which is not modelled.
        if lhs.ty == Type::Unknown
            || rhs.ty == Type::Unknown
            || lhs.is_array_head()
            || rhs.is_array_head()
        {
            return Ok(None);
        }
        let (Some(left), Some(right)) = (self.operand(lhs, rhs), self.operand(rhs, lhs)) else {
            return Ok(None);
        };
        let in_class = self.env.in_class();
        let Some(choice) = choose_opcode(&candidates(spelling), left, right, in_class) else {
            return Ok(None);
        };
        let Some(opcode) = row(choice.op()) else {
            return Ok(None);
        };
        if let Choice::Mismatch(_) = choice {
            self.mismatch(spelling, lhs, rhs, span);
        }
        let [a, b, _] = opcode.types;
        let mut folded = [None, None];
        for (slot, (value, operand, row)) in
            folded.iter_mut().zip([(lhs, left, a), (rhs, right, b)])
        {
            *slot = self.convert(value, operand, row, span)?;
        }
        // A constant converted to the row's type is folded by FTEQCC's conversion, which the
        // model does not follow: its value no longer decides anything (FTEF-26.13).
        // FTEF-23.9: a cast between a signed and an unsigned integer of one width keeps the
        // word (`src.cast = cast; //fine, just treat it as-is`).
        let free_cast = |operand: Operand, row: OpType| {
            matches!(
                (operand.etype, row.etype()),
                (Etype::Integer | Etype::Uint, Etype::Integer | Etype::Uint)
                    | (Etype::Int64 | Etype::Uint64, Etype::Int64 | Etype::Uint64)
            )
        };
        let constness = |value: &Value, operand: Operand, row: OpType| {
            if row.etype() == operand.etype
                || value.constness == Constness::Variable
                || conversion_opcodes(operand.etype, row.etype()).is_empty()
            {
                value.constness
            } else {
                Constness::Opaque
            }
        };
        // A converted operand is what `QCC_EvaluateCast(lhsd, (*op->type_a), true)` gives, of the
        // row's type, a temporary the conversion made (FTEF-23.9); a null constant is cast so
        // too, and the opcode's warnings then read the row's type.
        let converted = |value: &Value, operand: Operand, row: OpType| {
            let kept = row.etype() == operand.etype || row == OpType::Variant;
            Value {
                constness: constness(value, operand, row),
                // A null constant is cast with no statement, `QCC_MakeIntConst(0)` of the
                // row's type, still a constant (FTEF-28.4).
                sym: if kept || value.null() || free_cast(operand, row) {
                    value.sym
                } else {
                    Sym::Temp
                },
                ty: match row {
                    _ if kept => value.ty.clone(),
                    // `type_function`, a `void()`, and `type_field`, a `.void` (FTEF-28.4).
                    OpType::Function if value.null() => Type::Function(
                        FunctionType {
                            ret: Type::Simple(SimpleType::Void),
                            params: Vec::new(),
                            variadic: false,
                            labels: ParamLabels::default(),
                            varargs: VarargFloats::Floats,
                            count: VarargCount::Uncounted,
                        }
                        .into(),
                    ),
                    OpType::Field if value.null() => {
                        Type::Field(Type::Simple(SimpleType::Void).into())
                    }
                    _ => row.value_type(),
                },
                ..value.clone()
            }
        };
        // A constant whose conversion folded is the constant it folded to (FTEF-26.3).
        let [folded_lhs, folded_rhs] = folded;
        let lhs = folded_lhs.unwrap_or_else(|| converted(lhs, left, a));
        let rhs = folded_rhs.unwrap_or_else(|| converted(rhs, right, b));
        // The opcode chosen, which the operator's node records.
        self.record
            .opcodes
            .insert((span.start, span.end), choice.op());
        // The value is what the opcode, its folding or its emulation gives, of that one's type.
        let value = self.emit(choice.op(), &lhs, &rhs, span)?;
        Ok(Some(value))
    }

    /// Converts the operand `value` to the opcode's type `row` for it, if it is another, with
    /// the warning "Implicit conversion" when the conversion is costly (FTEF-23.5) and the
    /// implicit cast's own diagnostics; a refused cast is a fatal error. A constant whose
    /// conversion opcodes fold is returned as the constant they give.
    fn convert(
        &mut self,
        value: &Value,
        operand: Operand,
        row: OpType,
        span: Span,
    ) -> Result<Option<Value>, Fatal> {
        // `(*op->type_a)->type != lhsd.cast->type`: an accessor's type is never the row's, so
        // it is cast to it, with the warning of a cast from an accessor to its base (FTEF-10.8).
        if (row.etype() == operand.etype && !self.env.is_accessor(&value.ty))
            || row == OpType::Variant
        {
            return Ok(None);
        }
        let costly = operand
            .cost_to(row.etype(), self.env.in_class())
            .is_some_and(|cost| cost >= 100);
        if costly {
            let message = format!(
                "Implicit conversion from {} to {}",
                value.ty.fteqcc_name(),
                row.name()
            );
            self.env.report(Code::W0232, span, message);
        }
        if self
            .env
            .cast(self.cast_source(value), &row.value_type(), span)
        {
            return Err(Fatal);
        }
        // FTEF-19.55: a float or an integer cast to a vector is multiplied by `'1 1 1'`, a
        // constant folded to the vector of it in each component.
        let widen = match (operand.etype, row.etype()) {
            (Etype::Float, Etype::Vector) => Some(Op::MulFv),
            (Etype::Integer, Etype::Vector) => Some(Op::MulIv),
            _ => None,
        };
        if let Some(op) = widen {
            let ones = Value::constant(Constant::vector([1.0, 1.0, 1.0]));
            let converted = self.emit(op, value, &ones, span)?;
            return Ok(converted.known().is_some().then_some(converted));
        }
        // FTEF-27.8: the cast emits its conversion opcodes, which are folded, emitted or
        // emulated in turn.
        let opcodes = conversion_opcodes(operand.etype, row.etype());
        let mut converted = value.clone();
        for &conv in opcodes {
            converted = self.emit(conv, &converted, &Value::unknown(), span)?;
        }
        Ok((!opcodes.is_empty() && converted.known().is_some()).then_some(converted))
    }

    /// The operand `value` as `QCC_PR_ChooseOpcode` reads it beside `other`: a truth value as
    /// its underlying type, and an enum beside a value of the same enum type as the enum's
    /// base (FTEF-23.4).
    fn operand(&self, value: &Value, other: &Value) -> Option<Operand> {
        let shape = self.env.shape(&value.ty)?;
        let etype = if shape.etype == Etype::Enum && value.ty == other.ty {
            shape.holds.unwrap_or(Etype::Enum)
        } else {
            shape.etype
        };
        Some(Operand {
            etype,
            holds: shape.holds,
            null: value.null(),
        })
    }

    /// "type mismatch for OP (A and B)", a warning with `lax` on (FTEF-23.4).
    fn mismatch(&mut self, spelling: &str, lhs: &Value, rhs: &Value, span: Span) {
        let lax = self.env.flags_at(span.start).has(FteFlag::Laxcasts);
        let code = if lax { Code::W0231 } else { Code::E0302 };
        let message = format!(
            "type mismatch for {spelling} ({} and {})",
            self.env.type_name(&lhs.ty),
            self.env.type_name(&rhs.ty)
        );
        self.env.report(code, span, message);
    }
}

/// The spelling of a binary operator `QCC_PR_RefExpression` looks its opcodes up by; `None`
/// for those it reads otherwise: the assignments and `,`.
const fn binary_spelling(op: BinaryOp) -> Option<&'static str> {
    Some(match op {
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::Rem => "%",
        BinaryOp::BitXor => "^",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::Pow => "*^",
        BinaryOp::Cross => "><",
        BinaryOp::Spaceship => "<=>",
        BinaryOp::Assign
        | BinaryOp::AddAssign
        | BinaryOp::SubAssign
        | BinaryOp::MulAssign
        | BinaryOp::DivAssign
        | BinaryOp::BitAndAssign
        | BinaryOp::BitOrAssign
        | BinaryOp::BitClearAssign
        | BinaryOp::BitXorAssign
        | BinaryOp::ShlAssign
        | BinaryOp::ShrAssign
        | BinaryOp::Comma => return None,
    })
}
