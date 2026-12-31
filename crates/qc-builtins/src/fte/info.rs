// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, Info_ValueForKey, Info_RemoveKey, Info_SetValueForStarKey

//! A text of keys and values, `\key\value\key\value`, as FTE reads and changes it (FTEBI-3.9).

use core::fmt;

const SEPARATOR: u8 = b'\\';
/// `MAX_INFO_KEY`.
const LONGEST_KEY: usize = 256;
/// `char value[4][1024]`, less the two bytes FTE keeps free: a longer key or value reads as none.
const LONGEST_VALUE: usize = 1022;
/// Bytes up to this are left out of a value that is set.
const LAST_DROPPED: u8 = 13;

/// Why a value was not set, each with what FTE prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The key or the value has a backslash.
    Separator,
    /// The key or the value has a quote.
    Quote,
    /// The key is too long.
    LongKey,
    /// The text has no room for the value of this key.
    Full(Vec<u8>),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Separator => f.write_str("Can't use a key with a \\\n"),
            Self::Quote => f.write_str("Can't use a key with a \"\n"),
            Self::LongKey => writeln!(f, "Keys and values must be < {LONGEST_KEY} characters."),
            Self::Full(key) => writeln!(
                f,
                "Info string length exceeded on addition of {}",
                String::from_utf8_lossy(key)
            ),
        }
    }
}

/// Where a pair starts and ends in the text, and what it has.
struct Pair<'a> {
    start: usize,
    end: usize,
    key: &'a [u8],
    value: &'a [u8],
}

/// The pairs of `text`. A key with nothing after it is no pair.
fn pairs(text: &[u8]) -> impl Iterator<Item = Pair<'_>> {
    let mut at = 0_usize;
    core::iter::from_fn(move || {
        let start = at;
        let rest = text.get(at..)?;
        let skipped = usize::from(rest.first() == Some(&SEPARATOR));
        let rest = rest.get(skipped..)?;
        let key_length = rest.iter().position(|byte| *byte == SEPARATOR)?;
        let after = rest.get(key_length.checked_add(1)?..)?;
        let value_length = after
            .iter()
            .position(|byte| *byte == SEPARATOR)
            .unwrap_or(after.len());
        let end = start
            .checked_add(skipped)?
            .checked_add(key_length)?
            .checked_add(1)?
            .checked_add(value_length)?;
        at = end;
        // The text's end ends the search.
        if at >= text.len() {
            at = usize::MAX;
        }
        Some(Pair {
            start,
            end,
            key: rest.get(..key_length)?,
            value: after.get(..value_length)?,
        })
    })
}

/// `Info_ValueForKey`: the value of `key`, empty when the text has none.
#[must_use]
pub(crate) fn value_for_key(text: &[u8], key: &[u8]) -> Vec<u8> {
    for pair in pairs(text) {
        if pair.key.len() >= LONGEST_VALUE || pair.value.len() >= LONGEST_VALUE {
            break;
        }
        if pair.key == key {
            return pair.value.to_vec();
        }
    }
    Vec::new()
}

/// `Info_RemoveKey`: the text without the first pair that has `key`.
pub(crate) fn remove_key(text: &mut Vec<u8>, key: &[u8]) {
    let found = pairs(text)
        .find(|pair| pair.key == key)
        .map(|pair| pair.start..pair.end);
    if let Some(range) = found {
        text.drain(range);
    }
}

/// `Info_SetValueForStarKey`: gives `key` the value `value` in `text`, which has `size` bytes of
/// room, one of them for its end.
///
/// # Errors
///
/// [`Refused`] when the value is not set.
pub(crate) fn set_value_for_star_key(
    text: &mut Vec<u8>,
    key: &[u8],
    value: &[u8],
    size: usize,
) -> Result<(), Refused> {
    let either_has = |byte: u8| key.contains(&byte) || value.contains(&byte);
    if either_has(SEPARATOR) {
        return Err(Refused::Separator);
    }
    if either_has(b'"') {
        return Err(Refused::Quote);
    }
    if key.len() >= LONGEST_KEY {
        return Err(Refused::LongKey);
    }
    let old = value_for_key(text, key);
    let length = text
        .len()
        .saturating_sub(old.len())
        .saturating_add(value.len());
    if !old.is_empty() && length >= size {
        // The version goes first when there is no room.
        if value_for_key(text, b"*ver").is_empty() {
            return Err(Refused::Full(key.to_vec()));
        }
        remove_key(text, b"*ver");
        return set_value_for_star_key(text, key, value, size);
    }
    remove_key(text, key);
    if value.is_empty() {
        return Ok(());
    }
    let mut pair = [&[SEPARATOR], key, &[SEPARATOR], value].concat();
    pair.truncate(LONGEST_VALUE.saturating_add(1));
    if pair.len().saturating_add(text.len()) >= size {
        return Err(Refused::Full(key.to_vec()));
    }
    text.extend(pair.into_iter().filter(|byte| *byte > LAST_DROPPED));
    Ok(())
}
