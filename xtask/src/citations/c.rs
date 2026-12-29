// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading C well enough to find a name or a quotation in it.

/// The endings of the source files read.
const ENDINGS: [&str; 18] = [
    ".c", ".h", ".C", ".H", ".cc", ".hh", ".cpp", ".hpp", ".m", ".S", ".s", ".inc", ".qc", ".q1",
    ".q2", ".glsl", ".vert", ".frag",
];

/// Whether `path` is a source file's.
pub(super) fn is_source(path: &str) -> bool {
    ENDINGS.iter().any(|ending| path.ends_with(ending))
}

pub(super) const fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The names and numbers of `text`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| !is_word(c)).filter(|word| !word.is_empty())
}

/// `text` with no white space, no braces, which a quotation of one statement leaves out, and no
/// `\`, which continues a macro on the next line.
pub(super) fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '\\'))
        .collect()
}

/// `text` with its comments taken out.
pub(super) fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('/') {
        out.push_str(before);
        rest = if let Some(line) = after.strip_prefix('/') {
            line.find('\n').and_then(|at| line.get(at..)).unwrap_or("")
        } else if let Some(block) = after.strip_prefix('*') {
            block.split_once("*/").map_or("", |(_, after)| after)
        } else {
            out.push('/');
            after
        };
    }
    out.push_str(rest);
    out
}

/// Whether the file `path`, whose text is `text`, defines `name`: it has the name other than to
/// call it. A function's definition is told from a call by the `{` after its parameters, and a
/// header declares every name it has.
pub(super) fn defines(path: &str, text: &str, name: &str) -> bool {
    let header = [".h", ".H", ".hh", ".hpp"]
        .iter()
        .any(|ending| path.ends_with(ending));
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(name)) {
        let start = from.saturating_add(at);
        let end = start.saturating_add(name.len());
        from = end;
        let (Some(before), Some(after)) = (text.get(..start), text.get(end..)) else {
            continue;
        };
        if before.ends_with(is_word) || after.starts_with(is_word) {
            continue;
        }
        let after = skip_blank(after);
        if header || !after.starts_with('(') || before.trim_end().ends_with("define") {
            return true;
        }
        let body = skip_blank(skip_parameters(after));
        if body.starts_with('{') || body.starts_with(':') {
            return true;
        }
    }
    false
}

/// `text` from after the `)` that closes the `(` it starts with.
fn skip_parameters(text: &str) -> &str {
    let mut open = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '(' => open = open.saturating_add(1),
            ')' => {
                open = open.saturating_sub(1);
                if open == 0 {
                    return text.get(at.saturating_add(1)..).unwrap_or("");
                }
            }
            _ => {}
        }
    }
    ""
}

/// `text` from its first character that is no white space, comment, preprocessor line or
/// `const` or `override`.
fn skip_blank(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        let next = if rest.starts_with("//") || rest.starts_with('#') {
            rest.split_once('\n').map_or("", |(_, after)| after)
        } else if let Some(block) = rest.strip_prefix("/*") {
            block.split_once("*/").map_or("", |(_, after)| after)
        } else if let Some(after) = rest
            .strip_prefix("const")
            .or_else(|| rest.strip_prefix("override"))
        {
            after
        } else {
            return rest;
        };
        rest = next.trim_start();
    }
}
