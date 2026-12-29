// SPDX-License-Identifier: GPL-3.0-or-later

//! The models and sounds that the code names, and whether it loads each one first.

use std::collections::HashMap;

use qc_diag::Span;
use qc_sema::{DefId, DefKind, FileId, Location, ModuleIndex};
use qc_syntax::Parse;
use qc_syntax::ast::{self, AstNode as _};

/// The calls that precache a model, and those that precache a sound.
const PRECACHE_MODEL: [&str; 2] = ["precache_model", "precache_model2"];

/// As [`PRECACHE_MODEL`], for sounds.
const PRECACHE_SOUND: [&str; 2] = ["precache_sound", "precache_sound2"];

/// What a call uses a precached name for, and what a precache call names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Precached {
    /// A model, which `precache_model` names.
    Model,
    /// A sound, which `precache_sound` names.
    Sound,
}

impl Precached {
    /// The call that uses the name, and which argument, from 0, it is (QCD-7.125).
    pub(super) fn of_call(callee: &str) -> Option<(Self, usize)> {
        match callee {
            "setmodel" => Some((Self::Model, 1)),
            "sound" => Some((Self::Sound, 2)),
            "ambientsound" => Some((Self::Sound, 1)),
            _ => None,
        }
    }

    /// The call that precaches it.
    pub(super) const fn precache(self) -> &'static str {
        match self {
            Self::Model => "precache_model",
            Self::Sound => "precache_sound",
        }
    }

    /// The file the game reads for the precached `name` (QCD-7.124): a model's path as it is,
    /// a sound's under `sound/`, as `S_LoadSound` reads it.
    #[must_use]
    pub fn file(self, name: &str) -> String {
        match self {
            Self::Model => name.to_owned(),
            Self::Sound => format!("sound/{name}"),
        }
    }
}

/// Each call of `parse` whose callee is a plain name: the name and the arguments.
pub(super) fn calls(parse: &Parse) -> Vec<(String, Vec<ast::Expr>)> {
    parse
        .syntax()
        .descendants()
        .filter_map(|node| {
            let call = ast::CallExpr::cast(node)?;
            let Some(ast::Expr::Name(callee)) = call.callee() else {
                return None;
            };
            let name = String::from_utf8_lossy(callee.name()?.text()).into_owned();
            Some((name, call.args()?.args().collect()))
        })
        .collect()
}

/// The string literal `expr` is, as written with its quotes, and its span.
pub(super) fn string_literal(expr: &ast::Expr) -> Option<(String, Span)> {
    let ast::Expr::Literal(literal) = expr else {
        return None;
    };
    if literal.kind()? != ast::LiteralKind::String {
        return None;
    }
    let token = literal.token()?;
    Some((
        String::from_utf8_lossy(token.text()).into_owned(),
        token.span(),
    ))
}

/// A model or sound a precache call names with a string literal (QCD-7.124).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Precache {
    /// The file the call is in.
    pub path: std::path::PathBuf,
    /// Where its literal is.
    pub span: Span,
    /// A model or a sound.
    pub kind: Precached,
    /// The name the literal holds, without its quotes: a model's path, or a sound's path under
    /// `sound/`.
    pub name: String,
}

/// The constant string globals of a module whose value is a literal, as `string SEXP_SMALL =
/// "progs/s_exp_small.spr";` declares one, by where each name is used (QCD-7.124): the value as
/// written with its quotes. A global the index does not hold constant, FTEQCC's `var`, is left
/// out, since the program may change it.
pub(crate) struct ConstantStrings(HashMap<Location, String>);

impl ConstantStrings {
    /// The constant strings of the module `index` resolves from `parses`.
    pub(crate) fn of(index: &ModuleIndex, parses: &[Parse]) -> Self {
        let mut declared: HashMap<Location, DefId> = HashMap::new();
        for (id, def) in index.definitions() {
            if def.kind == DefKind::Global && index.is_constant(id) {
                declared.insert(def.location, id);
            }
        }
        let mut values: HashMap<DefId, String> = HashMap::new();
        for (file, parse) in parses.iter().enumerate() {
            let Some(tree) = parse.tree() else {
                continue;
            };
            for declaration in tree.declarations() {
                for declarator in declaration.declarators() {
                    let Some(ast::Initializer::Value(value)) = declarator.initializer() else {
                        continue;
                    };
                    let (Some(name), Some((text, _))) = (declarator.name(), string_literal(&value))
                    else {
                        continue;
                    };
                    let at = Location {
                        file: FileId::new(file),
                        span: name.span(),
                    };
                    if let Some(id) = declared.get(&at) {
                        values.insert(*id, text);
                    }
                }
            }
        }
        let mut uses = HashMap::new();
        for reference in index.refs() {
            if let Some(text) = values.get(&reference.def) {
                uses.insert(reference.location, text.clone());
            }
        }
        Self(uses)
    }

    /// The value, with its quotes, of the constant `expr` names in file `file`.
    fn named(&self, file: FileId, expr: &ast::Expr) -> Option<(String, Span)> {
        let ast::Expr::Name(name) = expr else {
            return None;
        };
        let span = name.name()?.span();
        let text = self.0.get(&Location { file, span })?;
        Some((text.clone(), span))
    }

    /// Each call of `parse`, file `file` of this module, that precaches a model or a sound
    /// named by a string literal or one of these constant strings: what it precaches, the name
    /// without its quotes and the span of the argument. The empty name and a brush model's
    /// `*N` are the engine's own, and are left out.
    pub(crate) fn precaches(&self, parse: &Parse, file: FileId) -> Vec<(Precached, String, Span)> {
        let mut out = Vec::new();
        for (callee, args) in calls(parse) {
            let kind = if PRECACHE_MODEL.contains(&callee.as_str()) {
                Precached::Model
            } else if PRECACHE_SOUND.contains(&callee.as_str()) {
                Precached::Sound
            } else {
                continue;
            };
            let Some((text, span)) = args
                .first()
                .and_then(|arg| string_literal(arg).or_else(|| self.named(file, arg)))
            else {
                continue;
            };
            let name = text.trim_matches('"');
            if !name.is_empty() && !name.starts_with('*') {
                out.push((kind, name.to_owned(), span));
            }
        }
        out
    }
}
