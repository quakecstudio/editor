// SPDX-License-Identifier: GPL-3.0-or-later

//! The words before a declaration's type, and its attributes.

use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxKind, SyntaxNode, ast};

use super::{first_word, token_text};

/// A declaration qualifier FTEQCC's `QCC_PR_ParseDefs` reads before a type (FTEF-15.1), written
/// as such or after `__`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Qualifier {
    /// `extern`: the body is elsewhere (FTEF-15.5).
    Extern,
    /// `static`: visible in its file, or a local kept between calls.
    Static,
    /// `shared`: kept when the progs change (FTEF-19.11).
    Shared,
    /// `const`.
    Const,
    /// `var`: a variable, even if initialised (FTE-11).
    Var,
    /// `nonstatic`.
    Nonstatic,
    /// `noref` or `unused` (FTEF-17.8).
    Noref,
    /// `used`.
    Used,
    /// `nosave`.
    Nosave,
    /// `strip` or `ignore`.
    Strip,
    /// `inline`.
    Inline,
    /// `wrap` (FTEF-15.5).
    Wrap,
    /// `weak` (FTEF-15.5).
    Weak,
    /// `accumulate` (FTEF-15.5).
    Accumulate,
    /// `deprecated`, with its reason if it gives one (FTEF-19.13).
    Deprecated(Option<String>),
    /// `auto`, which a later `register` undoes (FTEF-19.61).
    Auto,
    /// The attribute `alias(NAME)` or `alias("NAME")`: the definition names the one `NAME`
    /// names (FTEF-21.9).
    Alias(String),
}

impl Qualifier {
    /// The qualifier a qualifier node's word and text name; `None` for a word that is none. The
    /// parser made the node only of a qualifier with its keyword on, `__` and the word in any
    /// case, or the word in any case under `caseinsens` (FTEF-20.2, FTEF-20.7).
    pub(in crate::lower) fn of(word: &str, text: &str) -> Option<Self> {
        let bare = word.strip_prefix("__").unwrap_or(word).to_ascii_lowercase();
        Some(match bare.as_str() {
            "extern" => Self::Extern,
            "static" => Self::Static,
            "shared" => Self::Shared,
            "const" => Self::Const,
            "var" => Self::Var,
            "nonstatic" => Self::Nonstatic,
            "noref" | "unused" => Self::Noref,
            "used" => Self::Used,
            "nosave" => Self::Nosave,
            "strip" | "ignore" => Self::Strip,
            "inline" => Self::Inline,
            "wrap" => Self::Wrap,
            "weak" => Self::Weak,
            "accumulate" => Self::Accumulate,
            "auto" => Self::Auto,
            "deprecated" => Self::Deprecated(
                text.split_once('"')
                    .and_then(|(_, rest)| rest.rsplit_once('"'))
                    .map(|(reason, _)| reason.to_owned()),
            ),
            _ => return None,
        })
    }

    /// Whether the declaration or local declaration `node` is written with this qualifier
    /// (FTEF-15.1): `wrap` for a definition that replaces the one before it and may call it as
    /// `prior` (FTEF-15.5), `static` for a nested function that keeps its name (FTEF-18.2).
    #[must_use]
    pub fn declares(&self, node: &SyntaxNode) -> bool {
        qualifiers_of(node).contains(self)
    }
}

/// The qualifiers of the `Qualifier` children of `node` (FTEF-15.1), and of its attribute lists
/// (FTEF-21.9), in order.
pub(crate) fn qualifiers_of(node: &SyntaxNode) -> Vec<Qualifier> {
    let mut out = Vec::new();
    for child in node.children() {
        match child.kind() {
            SyntaxKind::Qualifier => {
                let word = first_word(&child);
                // FTEF-19.61: `register` sets `isauto=false`.
                if word
                    .strip_prefix("__")
                    .unwrap_or(&word)
                    .eq_ignore_ascii_case("register")
                {
                    out.retain(|q| *q != Qualifier::Auto);
                    continue;
                }
                out.extend(Qualifier::of(&word, &token_text(&child)));
            }
            SyntaxKind::AttributeList => {
                let Some(list) = ast::AttributeList::cast(child) else {
                    continue;
                };
                out.extend(list.attributes().filter_map(|a| attribute_qualifier(&a)));
            }
            _ => {}
        }
    }
    out
}

/// The qualifier an attribute is (FTEF-21.9): `alias` the name or string it gives, `accumulate`,
/// `eraseable` a `noref` and `__deprecated` its reason; `None` for an unknown one, which the
/// parser warned of.
fn attribute_qualifier(attribute: &ast::Attribute) -> Option<Qualifier> {
    let name = attribute.name()?;
    let word = name.text_lossless();
    let mut arguments = attribute.arguments();
    // `QCC_PR_CheckName` as the parser read the names, and `__deprecated` in any case after
    // its `__` (FTEF-20.2).
    let deprecated = word
        .strip_prefix("__")
        .is_some_and(|rest| rest.eq_ignore_ascii_case("deprecated"));
    match if deprecated {
        "__deprecated"
    } else {
        word.as_str()
    } {
        "alias" => {
            let target =
                arguments.find(|t| matches!(t.kind(), SyntaxKind::Name | SyntaxKind::StringLit))?;
            let text = target.text_lossless();
            Some(Qualifier::Alias(
                if target.kind() == SyntaxKind::StringLit {
                    text.trim_matches('"').to_owned()
                } else {
                    text
                },
            ))
        }
        "accumulate" => Some(Qualifier::Accumulate),
        "eraseable" => Some(Qualifier::Noref),
        "__deprecated" => {
            let reason: String = arguments
                .filter(|t| t.kind() == SyntaxKind::StringLit)
                .map(|t| t.text_lossless().trim_matches('"').to_owned())
                .collect();
            Some(Qualifier::Deprecated(
                attribute
                    .arguments()
                    .any(|t| t.kind() == SyntaxKind::StringLit)
                    .then_some(reason),
            ))
        }
        _ => None,
    }
}

/// The reason a `deprecated` qualifier among `qualifiers` gives, `Some("")` for none.
pub(super) fn deprecated_of(qualifiers: &[Qualifier]) -> Option<&str> {
    qualifiers.iter().find_map(|q| match q {
        Qualifier::Deprecated(reason) => Some(reason.as_deref().unwrap_or("")),
        Qualifier::Extern
        | Qualifier::Static
        | Qualifier::Shared
        | Qualifier::Const
        | Qualifier::Var
        | Qualifier::Nonstatic
        | Qualifier::Noref
        | Qualifier::Used
        | Qualifier::Nosave
        | Qualifier::Strip
        | Qualifier::Inline
        | Qualifier::Wrap
        | Qualifier::Weak
        | Qualifier::Accumulate
        | Qualifier::Auto
        | Qualifier::Alias(_) => None,
    })
}
