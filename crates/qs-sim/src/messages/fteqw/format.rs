// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/translate.c, TL_Reformat, TL_Translate

//! The texts of the builtins that came with the rerelease, put together from a format and what
//! goes in it (FTEBI-25.8).

use qc_builtins::localization::Localization;

use crate::user_commands::atoi;

/// `sizeof(s)` where a text is made.
const TEXT: usize = 1024;

/// How a text of several goes together: `texts` in the places that the first of them has.
pub(super) fn reformat(localization: &Localization, texts: &[Vec<u8>]) -> Vec<u8> {
    let translated = |n: usize| {
        let text = texts.get(n).map_or_default(Vec::as_slice);
        localization.loc_get_string(text)
    };
    let mut rest = translated(0);
    let mut out = Vec::new();
    let mut last = 0_usize;
    while let Some((&byte, after)) = rest.split_first() {
        let doubled = matches!(byte, b'{' | b'}') && after.first() == Some(&byte);
        if doubled || byte != b'{' {
            out.push(byte);
            rest = after.get(usize::from(doubled)..).unwrap_or_default();
            continue;
        }
        let Some(place) = Place::read(after) else {
            break;
        };
        let number = place
            .number
            .map_or_else(|| last.saturating_add(1), |number| number.saturating_add(1));
        last = number;
        let text = translated(number);
        // FTE cuts a text to the width but does not pad it.
        let width = if place.width == 0 {
            text.len()
        } else {
            place.width
        };
        out.extend(text.iter().take(width));
        rest = place.rest;
    }
    out.truncate(TEXT.saturating_sub(1));
    out
}

/// What is between a `{` and its `}`.
struct Place<'t> {
    number: Option<usize>,
    /// The most bytes the text takes; 0 for all.
    width: usize,
    rest: &'t [u8],
}

impl<'t> Place<'t> {
    fn read(text: &'t [u8]) -> Option<Self> {
        let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let (number, mut rest) = text.split_at_checked(digits)?;
        let mut width = 0;
        if let Some(after) = rest.strip_prefix(b",") {
            let is_part = |(n, byte): &(usize, &u8)| {
                byte.is_ascii_digit() || *n == 0 && matches!(byte, b'-' | b'+')
            };
            let length = after.iter().enumerate().take_while(is_part).count();
            let (size, after) = after.split_at_checked(length)?;
            width = usize::try_from(atoi(size).unsigned_abs()).unwrap_or(usize::MAX);
            rest = after;
        }
        if rest.starts_with(b":") {
            let end = rest.iter().position(|byte| *byte == b'}')?;
            rest = rest.get(end..)?;
        }
        Some(Self {
            number: (digits > 0).then(|| usize::try_from(atoi(number)).unwrap_or(usize::MAX)),
            width,
            rest: rest.strip_prefix(b"}")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use qc_builtins::localization::Localization;

    use super::reformat;

    fn formatted(localization: &Localization, texts: &[&str]) -> String {
        let texts: Vec<Vec<u8>> = texts.iter().map(|text| text.as_bytes().to_vec()).collect();
        String::from_utf8_lossy(&reformat(localization, &texts)).into_owned()
    }

    // spec FTEBI-25.8: a place names the text after the format that goes in it, or the next one;
    // two braces are one; a width cuts a text and does not pad it; a place that does not end ends
    // the text
    #[test]
    fn a_format_has_places_for_the_texts() {
        let none = Localization::default();
        for (texts, is) in [
            (vec![], ""),
            (vec!["plain"], "plain"),
            (vec!["{1} and {0}", "a", "b"], "b and a"),
            (vec!["{} {} {0} {}", "a", "b"], "a b a b"),
            (vec!["{{{0}}}", "a"], "{a}"),
            (vec!["{0,2}{0,-3}{0,9}|", "abcd"], "ababcabcd|"),
            (vec!["{0:x}{4}.", "a"], "a."),
            (vec!["cut {0", "a"], "cut "),
            (vec!["cut {0:x", "a"], "cut "),
        ] {
            assert_eq!(formatted(&none, &texts), is, "{texts:?}");
        }
        assert_eq!(formatted(&none, &["{0}", &"x".repeat(2000)]).len(), 1023);
    }

    // spec FTEBI-25.8: the format and the texts are each looked up in the localization
    #[test]
    fn the_texts_are_translated() {
        let file = b"m_got = \"You got {0}\"\nm_nail = \"nails\"\n";
        let localization = Localization::loc_load_file(file);
        assert_eq!(
            formatted(&localization, &["$m_got", "$m_nail"]),
            "You got nails"
        );
    }
}
