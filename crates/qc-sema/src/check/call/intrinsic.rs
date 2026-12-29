// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall

//! The functions the compiler works out itself: a function with no parameters that stands for an
//! intrinsic, and `__builtin_debug_typestring`.

use qc_diag::{Code, Span};
use qc_syntax::ast;
use qc_syntax::ast::AstNode as _;

use crate::check::assign::text::{lexed_string, string_bytes};
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::reference::expected_after;
use crate::check::term::string_immediate;
use crate::check::{Constness, CvarValue, PathList, Sym, Value};
use crate::file_lists::Naming;
use crate::intrinsic::DEBUG_TYPESTRING;
use crate::ty::{SimpleType, Type};
use crate::{VECTOR_WORDS_FLOAT, VECTOR_WORDS_INT};

/// Whether `expr` is a string literal.
fn is_string_literal(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Literal(l) if l.kind() == Some(ast::LiteralKind::String))
}

impl Checker<'_> {
    /// The bytes of the string constant `value` is: a literal's, as it was read, or a constant
    /// definition's initial value, read as FTEQCC's lexer reads one string with the flags in
    /// force at `span`, where it is used (FTEF-12.12).
    pub(super) fn constant_string(&self, value: &Value, span: Span) -> Option<Vec<u8>> {
        if let Some(bytes) = &value.bytes {
            return Some(bytes.to_vec());
        }
        let text = value.text.as_deref()?;
        let flags = self.env.lex_flags_at(span.start);
        // QC-1.1: the lexer reads the string's Latin-1 bytes, not its text's UTF-8.
        lexed_string(
            &qs_bytes::latin1_encode(&format!("\"{text}\"")),
            (self.env.lex_dialect(), flags),
        )
    }

    /// FTEF-32.10: the intrinsics a call of a function with no parameters stands for, by the
    /// function's name: `_`, which takes only a string immediate; `random` and `randomv`, whose
    /// arguments are made floats; `alloca`, whose size is made an integer, rounded up to words and
    /// pushed by `OP_PUSH`, a plain statement; `va_arg`; and
    /// `used_sound`, `used_model`, which take a string immediate. `None` for any other name.
    pub(super) fn intrinsic(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        written: Option<Type>,
        call: &ast::CallExpr,
    ) -> Result<Option<Value>, Fatal> {
        let value = self.intrinsic_value(name, args, written, call)?;
        Ok(value)
    }

    /// GMQ-33.6: `__builtin_debug_typestring(x)`, the string constant `ast_type_to_string`
    /// writes of `x`'s type, of which no code is made; with any other number of arguments the
    /// error "intrinsic __builtin_debug_typestring requires exactly 1 parameter".
    fn debug_typestring(&mut self, args: &[ast::Expr], span: Span) -> Checked {
        let [arg] = args else {
            let message = format!("intrinsic {DEBUG_TYPESTRING} requires exactly 1 parameter");
            return self.fatal(Code::E0204, span, message);
        };
        let reference = self.expr(arg)?;
        let mut text = reference.ty.gmqcc_name();
        if let Some(count) = reference
            .sym
            .def()
            .and_then(|def| self.env.array_length(def))
        {
            text = format!("{text}[{count}]");
        }
        let bytes = text.clone().into_bytes();
        Ok(Self::string_constant(&text, Some(bytes)))
    }

    /// [`Checker::intrinsic`]'s value, before it is known whether the call was one.
    fn intrinsic_value(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        written: Option<Type>,
        call: &ast::CallExpr,
    ) -> Result<Option<Value>, Fatal> {
        let span = call.syntax().span();
        let string = || Value::of(Type::Simple(SimpleType::String));
        // `QCC_PR_Expression` reads their first argument whatever follows the `(`.
        if args.is_empty() && matches!(name, "alloca" | "used_sound" | "used_model") {
            let message = "\")\" - not a name".to_owned();
            return self.fatal(Code::E0201, span, message).map(Some);
        }
        // `!QCC_PR_CheckToken(")")` takes the `)` of `entnum()` and `autocvar()`, so the call's
        // argument is read from what follows it (FTEF-32.12).
        if args.is_empty() && matches!(name, "entnum" | "autocvar") {
            let message = format!("\"{}\" - not a name", expected_after(call.syntax()));
            return self.fatal(Code::E0201, span, message).map(Some);
        }
        match name {
            "_" => {
                let immediate = args.first().is_some_and(is_string_literal);
                if !immediate {
                    let message = "_() intrinsic accepts only a string immediate".to_owned();
                    return self.fatal(Code::E0340, span, message).map(Some);
                }
                // FTEF-32.22: the value is the `dotranslate_N` global of the literal, no
                // constant. The literal is read as a value, a node of the call.
                if let Some(arg) = args.first() {
                    self.value(Some(arg.clone()))?;
                }
                Ok(Some(string()))
            }
            "randomv" => self.randomv(args, call).map(Some),
            DEBUG_TYPESTRING if self.env.gmqcc() => self.debug_typestring(args, span).map(Some),
            "entnum" => {
                // `(e / 1i) / (nextent(world) / 1i)`, by the `nextent` builtin.
                let entity = self.value(args.first().cloned())?;
                let one = Value::constant(Constant::int(1));
                let index = self.emit(qc_progs::Op::DivI, &entity, &one, span)?;
                if !self.env.defines("nextent") {
                    let message = "the nextent builtin is not defined".to_owned();
                    return self.fatal(Code::E0347, span, message).map(Some);
                }
                self.generate_call(std::slice::from_ref(&entity), span);
                let first = Value::of(Type::Simple(SimpleType::Entity));
                let first = self.emit(qc_progs::Op::DivI, &first, &one, span)?;
                let number = self.emit(qc_progs::Op::DivI, &index, &first, span)?;
                Ok(Some(number))
            }
            "random" => self.random(args, call).map(Some),
            "alloca" => {
                if let Some(arg) = args.first() {
                    let size = self.value(Some(arg.clone()))?;
                    let size = self.supplied(&size, &Type::Named("__int32".into()), span)?;
                    let three = Value::constant(Constant::int(VECTOR_WORDS_INT));
                    let four = Value::constant(Constant::int(4));
                    let rounded = self.emit(qc_progs::Op::AddI, &size, &three, span)?;
                    self.emit(qc_progs::Op::DivI, &rounded, &four, span)?;
                }
                // `push_words((sz+3)/4)`, a plain statement.
                self.simple_statement(qc_progs::Op::Push, span)?;
                Ok(Some(Value::of(Type::Pointer(
                    Type::Simple(SimpleType::Void).into(),
                ))))
            }
            "va_arg" | "..." => {
                let index = self.value(args.first().cloned())?;
                let arg_span = args.first().map_or(span, |a| a.syntax().span());
                if index.ty != Type::Unknown {
                    if self.etype_of(&index.ty) == Some(Etype::Float) {
                        let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
                        self.emit(qc_progs::Op::MulF, &index, &three, arg_span)?;
                    } else {
                        let int = Type::Named("__int32".into());
                        let index = self.supplied(&index, &int, arg_span)?;
                        let three = Value::constant(Constant::int(VECTOR_WORDS_INT));
                        self.emit(qc_progs::Op::MulI, &index, &three, arg_span)?;
                    }
                }
                let ty = written.unwrap_or(Type::Unknown);
                if !self.function.variadic {
                    let message = "va_arg() intrinsic only works inside varadic functions";
                    return self.fatal(Code::E0346, span, message.to_owned()).map(Some);
                }
                self.record.va_args.insert((span.start, span.end));
                Ok(Some(Value::of(ty)))
            }
            // FTEF-17.17: `autocvar(name, default[, "description"])` is the global
            // `autocvar_name`, of the default's type and given its value.
            "autocvar" => {
                // FTEF-32.12: a name, a `,`, the default, and at most a description.
                if args.len() < 2 || args.len() > 3 {
                    let message = if args.len() < 2 {
                        "expected ,, found )"
                    } else {
                        "expected ), found ,"
                    };
                    return self.fatal(Code::E0204, span, message.to_owned()).map(Some);
                }
                let Some(ast::Expr::Name(name)) = args.first() else {
                    return Ok(None);
                };
                let Some(name) = name.name().map(|t| t.text_lossless()) else {
                    return Ok(None);
                };
                let default = args.get(1).cloned();
                let value = self.value(default.clone())?;
                let cvar = match (
                    value.known(),
                    default
                        .as_ref()
                        .and_then(|e| string_immediate(e, self.function_name())),
                ) {
                    (_, Some(text)) => CvarValue::Text(text),
                    (Some(constant), None) => CvarValue::Number(constant),
                    (None, None) => CvarValue::Unknown,
                };
                if value.constness == Constness::Variable {
                    let message = "autocvar default value is not constant".to_owned();
                    self.env.report(Code::E0367, span, message);
                }
                if self.env.autocvar(&name, &value.ty, cvar, span) {
                    return Err(Fatal);
                }
                // The value is the `autocvar_NAME` global, given the default if it has none.
                let def = self.env.helper(&format!("autocvar_{name}"));
                // FTEF-21.41: a description written as a string immediate is the global's
                // comment when it has none (`if (!d.sym->comment) d.sym->comment = desc;`).
                if let (Some(def), Some(desc @ ast::Expr::Literal(_))) = (def, args.get(2)) {
                    let flags = self.env.lex_flags_at(desc.syntax().span().start);
                    if let Some(text) =
                        string_bytes(desc, self.function_name(), (self.env.lex_dialect(), flags))
                    {
                        self.env.describe(def, text);
                    }
                }
                Ok(Some(Value {
                    sym: def.map_or(Sym::Temp, |def| Sym::Def(def, false, 0)),
                    ..Value::of(value.ty)
                }))
            }
            "used_sound" | "used_model" => {
                let list = if name == "used_sound" {
                    PathList::Sound
                } else {
                    PathList::Model
                };
                if let Some(bytes) = args.first().and_then(|arg| {
                    let flags = self.env.lex_flags_at(arg.syntax().span().start);
                    string_bytes(arg, self.function_name(), (self.env.lex_dialect(), flags))
                }) {
                    let path = String::from_utf8_lossy(&bytes);
                    self.env.record_path(list, &path, Naming::Used, span);
                }
                if !args.first().is_some_and(is_string_literal) {
                    let message =
                        format!("Argument to {name} intrinsic was not a string immediate.");
                    self.env.report(Code::E0340, span, message);
                }
                Ok(Some(string()))
            }
            _ => Ok(None),
        }
    }
}
