// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_string.c, CL_LoadPuzzleStrings, CL_FindPuzzleString

//! `puzzles.txt`, the puzzle pieces' full names by their short names (H2-23.7).

/// "`if (j > 256) j = 256;`": the most lines the count may say.
const MOST_LINES: i32 = 256;

/// `puzzle_strings`: each piece's short name and full name, as `CL_LoadPuzzleStrings` reads
/// them (H2-23.7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PuzzleNames(Vec<(Vec<u8>, Vec<u8>)>);

/// A byte `CL_LoadPuzzleStrings` skips between entries.
const fn blank(b: u8) -> bool {
    matches!(b, b'\n' | b'\r' | b' ' | b'\t')
}

/// A byte that ends a short name.
const fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

impl PuzzleNames {
    /// `CL_LoadPuzzleStrings` of the file's bytes: the first line's count, at most 256, then
    /// lines of a short name, spaces and a full name, its trailing spaces cut; a line of no
    /// full name skipped. It reads while it has read no more than the count, one past it,
    /// and stops at a NUL as C's string does.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let wanted = qs_sim::atoi(text).min(MOST_LINES);
        if wanted < 1 {
            return Self::default();
        }
        let Some(first) = text.iter().position(|&b| b == b'\r' || b == b'\n') else {
            return Self::default();
        };
        let mut rest = text.get(first..).unwrap_or_default();
        let mut names = Vec::new();
        loop {
            let lead = rest.iter().take_while(|&&b| blank(b)).count();
            rest = rest.get(lead..).unwrap_or_default();
            if rest.is_empty() || i32::try_from(names.len()).is_ok_and(|n| n > wanted) {
                break;
            }
            let end = rest.iter().position(|&b| b == b'\r' || b == b'\n');
            let line = end.map_or(rest, |end| rest.get(..end).unwrap_or_default());
            if let Some(gap) = line.iter().position(|&b| space(b)) {
                let short = line.get(..gap).unwrap_or_default();
                let full = line.get(gap..).unwrap_or_default();
                let lead = full.iter().take_while(|&&b| space(b)).count();
                let full = full.get(lead..).unwrap_or_default();
                let full = full
                    .iter()
                    .rposition(|&b| !space(b))
                    .and_then(|last| full.get(..=last))
                    .unwrap_or_default();
                if !full.is_empty() {
                    names.push((short.to_vec(), full.to_vec()));
                }
            }
            let Some(end) = end else {
                break;
            };
            rest = rest.get(end..).unwrap_or_default();
        }
        Self(names)
    }

    /// `CL_FindPuzzleString`: the full name of the piece whose short name is `short`, case
    /// aside.
    #[must_use]
    pub fn find(&self, short: &[u8]) -> Option<&[u8]> {
        self.0
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(short))
            .map(|(_, full)| full.as_slice())
    }

    /// Each piece's short name, whose `gfx/puzzle/<name>.lmp` the bar draws.
    pub fn short_names(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(|(short, _)| short.as_slice())
    }
}

#[cfg(test)]
mod tests;
