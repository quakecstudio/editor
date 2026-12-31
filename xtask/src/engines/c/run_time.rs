// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEQW's builtin tables as its engine reads them when it runs a program: each row's name, the C
//! function that answers it and the numbers it may have (FTEBI-1). The compiler's tables
//! ([`super::extract`]) say what a program may call; these say what the engine then does.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::super::eval;
use super::{Tok, ident, integer, lex, row, show, split_commas, string};

/// The array each of FTE's three programs has its builtins in.
const ARRAY: &str = "BuiltinList";
/// The function of a row the program does not have.
const ABSENT: &str = "PF_Fixme";
/// The macros after a row that mark it obsolete: `STUB` is `,NULL,true`, and `NYI` is `,true` in a
/// build that is not for debugging.
const OBSOLETE: [&str; 3] = ["true", "STUB", "NYI"];
/// The columns before the numbers: the name and the function.
const NUMBERS_FROM: usize = 2;

/// One row of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) name: String,
    /// `None` for `PF_Fixme`.
    pub(crate) function: Option<String>,
    /// The number columns, in the source's order.
    pub(crate) numbers: Vec<u32>,
    pub(crate) obsolete: bool,
}

/// The tokens of the initialiser of the array `name` that a build with the macros `defined`
/// compiles.
fn array(tokens: &[Tok], name: &str, defined: &BTreeSet<String>) -> Result<Vec<Tok>, String> {
    let start = tokens
        .windows(5)
        .position(|w| {
            matches!(w, [Tok::Ident(found), Tok::Punct('['), Tok::Punct(']'), Tok::Punct('='), Tok::Punct('{')] if found == name)
        })
        .ok_or_else(|| format!("no {name}[] = {{"))?;
    let after = tokens.get(start.saturating_add(5)..).unwrap_or_default();
    compiled(after, defined, name)
}

/// The rows of the `BuiltinList` of `text` that a build with the macros `defined` compiles, each
/// with `columns` numbers.
pub(crate) fn rows(
    text: &str,
    defined: &BTreeSet<String>,
    columns: usize,
) -> Result<Vec<Row>, String> {
    let body = array(&lex(text)?, ARRAY, defined)?;
    let mut rows = Vec::new();
    for element in split_commas(&body) {
        let fields = row(&element)?;
        let name = fields.first().map_or_default(Vec::as_slice);
        if ident(name) == Some("NULL") {
            break;
        }
        let unread = || format!("cannot read the row {}", show(&element));
        let function = fields.get(1).and_then(|f| ident(f)).ok_or_else(unread)?;
        // C fills a column the row leaves out with 0.
        let numbers: Vec<u32> = (0..columns)
            .map(|column| {
                fields
                    .get(column.saturating_add(NUMBERS_FROM))
                    .map_or(Some(0), |f| integer(f).and_then(|n| u32::try_from(n).ok()))
            })
            .collect::<Option<_>>()
            .ok_or_else(unread)?;
        let obsolete = fields
            .iter()
            .skip(NUMBERS_FROM.saturating_add(columns))
            .filter_map(|f| f.last())
            .any(|t| matches!(t, Tok::Ident(word) if OBSOLETE.contains(&word.as_str())));
        rows.push(Row {
            name: string(name).ok_or_else(unread)?,
            function: (function != ABSENT).then(|| function.to_owned()),
            numbers,
            obsolete,
        });
    }
    Ok(rows)
}

/// The tokens up to the `}` of the initialiser of `array` that a build with the macros `defined`
/// compiles.
fn compiled(tokens: &[Tok], defined: &BTreeSet<String>, array: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    // Whether each open `#if` is taken.
    let mut taken: Vec<bool> = Vec::new();
    let mut depth = 0_usize;
    for token in tokens {
        if let Tok::Directive(word, rest) = token {
            let name = rest.split_whitespace().next().unwrap_or_default();
            match word.as_str() {
                "ifdef" => taken.push(defined.contains(name)),
                "ifndef" => taken.push(!defined.contains(name)),
                "if" => taken.push(eval(rest, defined)?),
                "else" => {
                    let open = taken.last_mut().ok_or("an #else with no #if")?;
                    *open = !*open;
                }
                "endif" => {
                    taken.pop().ok_or("an #endif with no #if")?;
                }
                "define" | "undef" => {}
                other => return Err(format!("#{other} in {array}")),
            }
            continue;
        }
        if taken.contains(&false) {
            continue;
        }
        match token {
            Tok::Punct('{' | '(' | '[') => depth = depth.saturating_add(1),
            Tok::Punct('}') if depth == 0 => return Ok(out),
            Tok::Punct('}' | ')' | ']') => depth = depth.saturating_sub(1),
            _ => {}
        }
        out.push(token.clone());
    }
    Err(format!("{array} has no end"))
}

/// The Rust name of the C function `function`: `PF_cs_SetOrigin` is `CsSetOrigin`. FTE has a
/// `PF_Remove` and a `PF_Remove_`, so an underscore at the end is written out.
fn variant(function: &str) -> String {
    let mut out = String::new();
    for word in function.trim_start_matches("PF_").split('_') {
        let mut chars = word.chars();
        out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        out.push_str(chars.as_str());
    }
    if function.ends_with('_') {
        out.push_str("Underscore");
    }
    out
}

/// The generated module for the tables `tables`, each with its constant's name, the file it is from
/// and its rows.
pub(crate) fn render(tables: &[(&str, &str, Vec<Row>)], commit: &str) -> Result<String, String> {
    let mut functions: BTreeMap<String, String> = BTreeMap::new();
    for function in tables
        .iter()
        .flat_map(|t| &t.2)
        .filter_map(|r| r.function.as_ref())
    {
        let name = variant(function);
        if let Some(other) = functions.insert(name.clone(), function.clone())
            && other != *function
        {
            return Err(format!("{function} and {other} are both {name}"));
        }
    }
    let mut out = format!(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\n\
         //! FTEQW's builtins, by name, function and number (FTEBI-1). Generated by\n\
         //! `cargo xtask engines` from `BuiltinList` of `fte-team/fteqw` at\n\
         //! {commit}. Do not edit.\n\n\
         use super::Row;\n\n"
    );
    for (name, path, rows) in tables {
        _ = writeln!(
            out,
            "/// The rows of `{path}`.\npub(super) const {name}: &[Row] = &["
        );
        for row in rows {
            let function = row.function.as_ref().map_or_else(
                || "None".to_owned(),
                |f| format!("Some(Function::{})", variant(f)),
            );
            let numbers: Vec<String> = row.numbers.iter().map(ToString::to_string).collect();
            let maker = if row.numbers.len() == 1 {
                "extension"
            } else {
                "server"
            };
            let obsolete = if row.obsolete { ".obsolete()" } else { "" };
            _ = writeln!(
                out,
                "Row::{maker}({:?}, {function}, {}){obsolete},",
                row.name,
                if row.numbers.len() == 1 {
                    numbers.join(", ")
                } else {
                    format!("[{}]", numbers.join(", "))
                }
            );
        }
        out.push_str("];\n\n");
    }
    out.push_str("/// The functions, each named after FTE's.\n#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum Function {\n");
    for (name, function) in &functions {
        _ = writeln!(out, "/// `{function}`.\n{name},");
    }
    out.push_str("}\n");
    Ok(out)
}
