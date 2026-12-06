// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ParseType

//! The definitions FTEQCC's reacc syntax makes (FTEF-35): a `var` block's globals, an
//! `objdata` block's fields, a `function` block's functions, `end_sys_globals` and
//! `end_sys_fields`, `CodeSys`'s forced CRC, and `function NAME(...)`'s definition. Ported from
//! FTEQCC's behaviour under ADR-0017's clean-port policy.

use qc_preproc::ForcedCrc;
use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

use std::rc::Rc;

use crate::ty::{SimpleType, Type};

use super::decl::{Qualifier, RawDecl, RawInit};
use super::{Cx, FileDecls};

/// The name `objdata` defines first, after the system globals (FTEF-35.5).
const END_SYS_GLOBALS: &str = "end_sys_globals";
/// The name `objdata` or `var` after an `objdata` block defines, after the system fields
/// (FTEF-35.5).
const END_SYS_FIELDS: &str = "end_sys_fields";

/// The type a reacc type word gives (FTEF-35.4, FTEF-35.6), the word in any case: `Real`,
/// `Vector`, `Object`, `String` and `PFunc`, the last a `void()`. `Void` in any case is the type
/// `void` names, found before any reacc word is tried.
fn reacc_type(word: &SyntaxToken) -> Option<Type> {
    let word = word.text_lossless().to_ascii_lowercase();
    let simple = match word.as_str() {
        "real" => SimpleType::Float,
        "vector" => SimpleType::Vector,
        "object" => SimpleType::Entity,
        "string" => SimpleType::String,
        "pfunc" => return Some(Type::function(Type::Simple(SimpleType::Void), Vec::new())),
        _ => return None,
    };
    Some(Type::Simple(simple))
}

/// FTEF-35.6: the type of a `SimpleType` that is a reacc type word, which the word after it
/// names.
pub(super) fn reacc_simple_type(simple: &ast::SimpleType) -> Option<Type> {
    reacc_type(&simple.reacc_word()?)
}

impl FileDecls {
    /// The definitions a reacc item `node` makes (FTEF-35.3 to FTEF-35.5), none when it is no
    /// reacc item.
    pub(super) fn lower_reacc(&mut self, node: &SyntaxNode, cx: Cx<'_>) {
        let decl = match node.kind() {
            SyntaxKind::ReaccCodeSys => {
                // `ForcedCRC = (int)pr_immediate._float;`
                if let Some(code_sys) = ast::ReaccCodeSys::cast(node.clone())
                    && let Some(value) = code_sys.value()
                    && let Some(number) = value.float_value(cx.lex)
                {
                    self.code_sys
                        .push((node.span(), ForcedCrc::new(c_int(number))));
                }
                return;
            }
            SyntaxKind::ReaccEndSysGlobals | SyntaxKind::ReaccEndSysFields => {
                let name = if node.kind() == SyntaxKind::ReaccEndSysGlobals {
                    END_SYS_GLOBALS
                } else {
                    END_SYS_FIELDS
                };
                // Defined at the keyword, `var` or `objdata`, which the code generator finds
                // it by.
                let Some(keyword) = node.child_tokens().find(|t| !t.kind().is_trivia()) else {
                    return;
                };
                let void = Type::Simple(SimpleType::Void);
                let mut decl = RawDecl::new(name.to_owned(), keyword.span(), void);
                // `QCC_PR_GetDef(type_void, name, NULL, true, 0, false)`: not saved.
                decl.qualifiers = vec![Qualifier::Nosave];
                decl
            }
            SyntaxKind::ReaccFunctionName => {
                let Some(name) = ast::ReaccFunctionName::cast(node.clone()).and_then(|f| f.name())
                else {
                    return;
                };
                let ty = Type::function(Type::Simple(SimpleType::Void), Vec::new());
                let mut decl = RawDecl::new(name.text_lossless(), name.span(), ty);
                // `QCC_PR_GetDef(type_function, name, NULL, true, 0, true)`: saved, not
                // `GDF_CONST`, a variable.
                decl.qualifiers = vec![Qualifier::Var];
                decl
            }
            SyntaxKind::ReaccVar => {
                let Some(line) = ast::ReaccVar::cast(node.clone()) else {
                    return;
                };
                let Some(mut decl) = line_decl(&line, |ty| ty) else {
                    return;
                };
                // `QCC_PR_GetDef(type, name, NULL, true, 0, true)`: saved, not `GDF_CONST`.
                decl.qualifiers = vec![Qualifier::Var];
                decl
            }
            SyntaxKind::ReaccField => {
                let Some(line) = ast::ReaccField::cast(node.clone()) else {
                    return;
                };
                let Some(decl) = line_decl(&line, |ty| Type::Field(Rc::new(ty))) else {
                    return;
                };
                decl
            }
            // `var`, `function` and `objdata` define nothing of their own.
            _ => return,
        };
        let mut decl = decl;
        decl.flags = cx.flags_at(node.span().start);
        self.decls.push(decl);
    }
}

/// The definition a `var` or `objdata` line makes: its name, of the type its word gives, as
/// `wrap` makes it the field's.
fn line_decl(line: &impl ast::ReaccLine, wrap: impl Fn(Type) -> Type) -> Option<RawDecl> {
    let name = line.name()?;
    let ty = reacc_type(&line.type_word()?)?;
    Some(RawDecl::new(name.text_lossless(), name.span(), wrap(ty)))
}

/// `(int)` of a C `float`: toward zero, saturated where C's conversion is undefined.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEF-35.3: `(int)pr_immediate._float`, toward zero"
)]
fn c_int(value: f32) -> i32 {
    value as i32
}

/// FTEF-35.7: the definition `TYPE function NAME(...)` makes, of the declaration's type, not
/// saved, and initialised with the function's number; `None` when `decl` has no reacc function.
pub(super) fn reacc_function_decl(decl: &ast::Declaration, cx: Cx<'_>) -> Option<RawDecl> {
    let function = decl
        .syntax()
        .children()
        .find_map(ast::ReaccFunction::cast)?;
    let name = function.name()?;
    let ty = decl.ty().map_or(Type::Unknown, |ty| cx.ty(&ty));
    let mut raw = RawDecl::new(name.text_lossless(), name.span(), ty);
    // `QCC_PR_GetDef (basetype, name, NULL, true, 0, false)`: not saved; `def->initialized = 1`
    // with no `GDF_CONST`.
    raw.init = Some(RawInit::Value(None));
    raw.qualifiers = vec![Qualifier::Var, Qualifier::Nosave];
    raw.reacc_function = true;
    raw.flags = cx.flags_at(decl.syntax().span().start);
    Some(raw)
}
