// SPDX-License-Identifier: GPL-3.0-or-later

//! The `/*QUAKED*/` comment that describes a class, as id's code writes it.

use std::collections::BTreeMap;

use super::Choice;

/// A `/*QUAKED*/` comment.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Quaked {
    pub(super) color: Option<[f32; 3]>,
    pub(super) size: Option<[[f32; 3]; 2]>,
    pub(super) brush: bool,
    pub(super) flags: Vec<String>,
    pub(super) doc: Vec<String>,
}

impl Quaked {
    /// The flags the comment names, by their values: the first is 1, the next 2, and so on.
    pub(super) fn named_flags(&self) -> BTreeMap<u32, Option<String>> {
        (0_u32..)
            .zip(&self.flags)
            .filter(|(_, word)| is_flag_name(word))
            .filter_map(|(bit, word)| Some((1_u32.checked_shl(bit)?, Some(word.clone()))))
            .collect()
    }

    /// What the comment's text says of the key `name`, written as id's comments write it: the
    /// key quoted at the start of a line, then its meaning (`"wait" wait before returning`);
    /// when nothing follows the name, the lines under it, joined by `; `, up to the next line
    /// that starts with a quoted name or a blank line (`"sounds"`, then `1) stone`, ...).
    pub(super) fn key_comment(&self, name: &str) -> Option<String> {
        let quoted = format!("\"{name}\"");
        let mut lines = self.doc.iter();
        let first = lines.find_map(|line| line.strip_prefix(quoted.as_str()))?;
        let first = first.trim();
        if !first.is_empty() {
            return Some(first.to_owned());
        }
        let under: Vec<&str> = lines
            .map(String::as_str)
            .take_while(|line| !line.is_empty() && !line.starts_with('"'))
            .collect();
        (!under.is_empty()).then(|| under.join("; "))
    }

    /// The values the comment numbers for the key `name`: the lines `n) what` straight under
    /// the first line that quotes the name, as id's comments write them under `"sounds"` or
    /// `Set "sounds" to one of the following:`, up to the first line that is not one.
    pub(super) fn key_choices(&self, name: &str) -> Vec<Choice> {
        let quoted = format!("\"{name}\"");
        for (at, line) in self.doc.iter().enumerate() {
            if !line.contains(quoted.as_str()) {
                continue;
            }
            let choices: Vec<Choice> = self
                .doc
                .iter()
                .skip(at.saturating_add(1))
                .map_while(|line| Choice::of_line(line))
                .collect();
            if !choices.is_empty() {
                return choices;
            }
        }
        Vec::new()
    }
}

impl Choice {
    /// The choice a comment's line `n) what` gives: a whole number, `)`, and a name.
    fn of_line(line: &str) -> Option<Self> {
        let (value, name) = line.trim().split_once(')')?;
        let value = value.trim();
        let name = name.trim();
        (value.parse::<i32>().is_ok() && !name.is_empty()).then(|| Self {
            value: value.to_owned(),
            name: name.to_owned(),
        })
    }
}

/// Whether a comment's flag word names a flag rather than holding its place.
fn is_flag_name(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_alphabetic()) && !word.eq_ignore_ascii_case("x")
}

/// Every `/*QUAKED name (r g b) (min) (max) FLAG...` comment in `text`, by name; space may
/// come between `/*` and `QUAKED`, as the rerelease writes it.
pub(super) fn quaked_comments(text: &[u8]) -> Vec<(String, Quaked)> {
    let text = String::from_utf8_lossy(text);
    let mut found = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("/*") {
        let after = rest.get(start.saturating_add(2)..).unwrap_or("");
        let end = after.find("*/").unwrap_or(after.len());
        let comment = after.get(..end).unwrap_or("");
        if let Some(parsed) = comment
            .trim_start()
            .strip_prefix("QUAKED")
            .and_then(parse_quaked)
        {
            found.push(parsed);
        }
        rest = after.get(end..).unwrap_or("");
    }
    found
}

/// One comment's text after `/*QUAKED`.
pub(super) fn parse_quaked(comment: &str) -> Option<(String, Quaked)> {
    let mut lines = comment.lines();
    let first = lines.next()?;
    let mut words = Words(first);
    let name = words.word()?.to_owned();
    let mut quaked = Quaked {
        color: words.triple(),
        ..Quaked::default()
    };
    if words.peek_is('?') {
        words.word();
        quaked.brush = true;
    } else if let (Some(min), Some(max)) = (words.triple(), words.triple()) {
        quaked.size = Some([min, max]);
    }
    while let Some(word) = words.word() {
        quaked.flags.push(word.to_owned());
    }
    quaked.doc = lines
        .map(str::trim)
        .skip_while(|line| line.is_empty())
        .map(str::to_owned)
        .collect();
    while quaked.doc.last().is_some_and(String::is_empty) {
        quaked.doc.pop();
    }
    Some((name, quaked))
}

/// The words of a comment's first line.
struct Words<'a>(&'a str);

impl<'a> Words<'a> {
    /// The next word, a run of characters that are not space.
    fn word(&mut self) -> Option<&'a str> {
        let text = self.0.trim_start();
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        let (word, rest) = text.split_at_checked(end)?;
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    /// Whether the next word starts with `c`.
    fn peek_is(&self, c: char) -> bool {
        self.0.trim_start().starts_with(c)
    }

    /// The next `(a b c)`, when it is one.
    fn triple(&mut self) -> Option<[f32; 3]> {
        let text = self.0.trim_start();
        let inner = text.strip_prefix('(')?;
        let close = inner.find(')')?;
        let numbers: Vec<f32> = inner
            .get(..close)?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [a, b, c] = numbers.as_slice() else {
            return None;
        };
        self.0 = inner.get(close.saturating_add(1)..)?;
        Some([*a, *b, *c])
    }
}
