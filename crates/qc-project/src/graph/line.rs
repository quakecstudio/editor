// SPDX-License-Identifier: GPL-3.0-or-later

//! The words of one line of a list, and what one line of vanilla QuakeC says: a directive, or code that
//! may open a comment.

use qc_lexer::{is_name_char, is_name_start, is_whitespace};

use super::lossy;

/// Whether `byte` is one of the bytes `COM_Parse` makes a token of its own, which ends a word
/// (QC-23.2).
pub(super) const fn single_token(byte: u8) -> bool {
    matches!(byte, b'{' | b'}' | b'(' | b')' | b'\'' | b':')
}

/// The name a quoted word of `quoted` bytes opens: its text up to a NUL in it, as the token is
/// a C string (QC-23.7).
fn quoted_name(quoted: &[u8]) -> String {
    lossy(quoted.split(|b| *b == 0).next())
}

/// What a line scan meets at a byte (PRJ-5.1): the end of a `/* */` comment it is inside, which
/// it goes on after; the line ending inside one; a `//` comment, which ends the line; a `/*`,
/// which it goes on after as inside one; the line's end; or a byte of code.
enum Step {
    At(usize),
    InComment,
    LineComment,
    End,
    Code(u8),
}

/// The step of a line scan at byte `i` of `line`, `in_comment` saying it is inside a `/* */`
/// comment, which the step updates.
fn comment_step(line: &[u8], i: usize, in_comment: &mut bool) -> Step {
    if *in_comment {
        return match find(line, i, b"*/") {
            Some(end) => {
                *in_comment = false;
                Step::At(end.saturating_add(2))
            }
            None => Step::InComment,
        };
    }
    match (line.get(i), line.get(i.saturating_add(1))) {
        (None, _) => Step::End,
        (Some(b'/'), Some(b'/')) => Step::LineComment,
        (Some(b'/'), Some(b'*')) => {
            *in_comment = true;
            Step::At(i.saturating_add(2))
        }
        (Some(&byte), _) => Step::Code(byte),
    }
}

/// Splits `line`, which ends with the bytes `ending`, into tokens as `COM_Parse` does (QC-23.2),
/// skipping `/* */` comments too (PRJ-4.2), `quote` the bytes of a quoted word the lines before
/// left open, which runs on to its closing quote whatever lines it takes (QC-23.9). Returns the
/// tokens, whether the line ends inside a `/* */` comment, and the bytes of a quoted word it
/// leaves open, its line's ending among them.
pub(super) fn com_parse_words(
    line: &[u8],
    ending: &[u8],
    mut in_comment: bool,
    quote: Option<Vec<u8>>,
) -> (Vec<String>, bool, Option<Vec<u8>>) {
    let mut words = Vec::new();
    let mut i = 0_usize;
    let open = |mut bytes: Vec<u8>, from: &[u8]| {
        bytes.extend_from_slice(from);
        bytes.extend_from_slice(ending);
        bytes
    };
    if let Some(mut bytes) = quote {
        let Some(close) = line.iter().position(|b| *b == b'"') else {
            return (words, in_comment, Some(open(bytes, line)));
        };
        bytes.extend_from_slice(line.get(..close).unwrap_or_default());
        words.push(quoted_name(&bytes));
        i = close.saturating_add(1);
    }
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return (words, true, None),
            Step::LineComment => break,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            // QC-23.8: `while ( (c = *data) <= ' ')` with a signed `char`.
            _ if is_whitespace(byte) => i = i.saturating_add(1),
            (b'"', _) => {
                let start = i.saturating_add(1);
                let rest = line.get(start..).unwrap_or_default();
                let Some(len) = rest.iter().position(|b| *b == b'"') else {
                    return (words, in_comment, Some(open(Vec::new(), rest)));
                };
                let end = start.saturating_add(len);
                words.push(quoted_name(line.get(start..end).unwrap_or_default()));
                i = end.saturating_add(1);
            }
            _ if single_token(byte) => {
                words.push(char::from(byte).to_string());
                i = i.saturating_add(1);
            }
            _ => {
                let start = i;
                while let Some(&b) = line.get(i) {
                    // QC-23.8: `} while (c>32);` ends the word at a byte of 0x80 or more too.
                    if is_whitespace(b) || single_token(b) {
                        break;
                    }
                    i = i.saturating_add(1);
                }
                words.push(lossy(line.get(start..i)));
            }
        }
    }
    (words, in_comment, None)
}

/// Splits an `#includelist` line into words (PRJ-5.3). Returns the words and whether the line
/// ends inside a `/* */` comment.
pub(super) fn list_words(line: &[u8], mut in_comment: bool) -> (Vec<String>, bool) {
    let mut words = Vec::new();
    let mut i = 0_usize;
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return (words, true),
            Step::LineComment => break,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            _ if byte <= b' ' || matches!(byte, b',' | b';' | b'(' | b')' | b']') => {
                i = i.saturating_add(1);
            }
            _ => {
                let start = i;
                while let Some(&b) = line.get(i) {
                    let comment = b == b'/' && line.get(i.saturating_add(1)) == Some(&b'/');
                    if b <= b' ' || matches!(b, b',' | b';' | b'(' | b')' | b']') || comment {
                        break;
                    }
                    i = i.saturating_add(1);
                }
                let word = lossy(line.get(start..i));
                let word = word
                    .strip_prefix('"')
                    .and_then(|w| w.strip_suffix('"'))
                    .map_or_else(|| word.clone(), str::to_owned);
                if !word.is_empty() {
                    words.push(word);
                }
            }
        }
    }
    (words, in_comment)
}

/// Scans a line of QuakeC for comments, skipping string and character literals (PRJ-5.1).
/// Returns whether the line ends inside a `/* */` comment.
pub(super) fn code_line(line: &[u8], mut in_comment: bool) -> bool {
    let mut i = 0_usize;
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return true,
            Step::LineComment => return false,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            (b'"' | b'\'', _) => {
                i = i.saturating_add(1);
                while let Some(&b) = line.get(i) {
                    i = i.saturating_add(1);
                    if b == b'\\' {
                        i = i.saturating_add(1);
                    } else if b == byte {
                        break;
                    }
                }
            }
            _ => i = i.saturating_add(1),
        }
    }
    in_comment
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .and_then(|at| from.checked_add(at))
}

/// The directive on a line, if it is one (PRJ-5.1): its name and the text after the name.
pub(super) fn directive(line: &[u8]) -> Option<(String, &[u8])> {
    let blank = |b: &u8| *b == b' ' || *b == b'\t';
    let start = line.iter().position(|b| !blank(b))?;
    let rest = line.get(start..)?.strip_prefix(b"#")?;
    let skip = rest.iter().take_while(|b| blank(b)).count();
    let rest = rest.get(skip..)?;
    let first = rest.first()?;
    if !is_name_start(*first) {
        return None;
    }
    let len = rest.iter().take_while(|b| is_name_char(**b)).count();
    Some((lossy(rest.get(..len)), rest.get(len..).unwrap_or_default()))
}

/// The operand of `#include`, `#output` and similar: the text of a `"..."` or `<...>`.
pub(super) fn quoted(operand: &[u8]) -> Option<String> {
    let operand = operand.trim_ascii_start();
    let close = match operand.first()? {
        b'"' => b'"',
        b'<' => b'>',
        _ => return None,
    };
    let body = operand.get(1..)?;
    let len = body.iter().position(|b| *b == close)?;
    Some(lossy(body.get(..len)))
}

/// The first name in `text`, after blanks.
pub(super) fn first_name(text: &[u8]) -> Option<String> {
    let text = text.trim_ascii_start();
    let len = text.iter().take_while(|b| is_name_char(**b)).count();
    (len > 0).then(|| lossy(text.get(..len)))
}
