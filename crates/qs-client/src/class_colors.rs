// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmisc.c, R_TranslatePlayerSkin
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sbar.c, FindColor

//! Hexen II's `playerTranslation`, `gfx/player.lmp`: the rows that say which indices of each
//! class's skin its shirt and trousers take, and the colours' rows (H2-22.9), which the
//! renderer translates a skin by and the deathmatch overlays colour each player by (H2-23.6).

/// The palette's size, a row of `gfx/player.lmp`.
const PALETTE_SIZE: usize = 256;
/// The colours byte: the shirt's colour in the high nibble, the trousers' in the low.
const TOP_COLOR_MASK: i32 = 0xf0;
const BOTTOM_COLOR_MASK: i32 = 0x0f;
const COLOR_ROW_SHIFT: i32 = 4;
/// `color_offsets`: each class's first row in `gfx/player.lmp` after the first, in bytes
/// (H2-22.9).
const CLASS_COLOR_OFFSETS: [usize; 5] = [2 * 14 * 256, 0, 14 * 256, 2 * 14 * 256, 2 * 14 * 256];
/// "`if (top > 10) top = 0;`": the colours a class's rows hold (H2-22.9).
const CLASS_COLORS: usize = 10;
/// The rows of a class in `gfx/player.lmp` before its colours' rows: "`colorA = playerTranslation
/// + 256 + ...`", "`colorB = colorA + 256`" and "`sourceA = colorB + 256 + ...`" (H2-22.9).
const SHIRT_ROW: usize = 1;
const TROUSERS_ROW: usize = 2;
const FIRST_COLOR_ROW: usize = 3;
/// "`*colorA != 255`": the index a class's row leaves untranslated (H2-22.9).
const UNTRANSLATED: u8 = 255;

/// Hexen II's `playerTranslation`, `gfx/player.lmp`: for each class, which of its skin's
/// indices the shirt and the trousers take and the colours they take (H2-22.9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassColors(Vec<u8>);

impl ClassColors {
    /// The table read from `gfx/player.lmp`'s bytes.
    #[must_use]
    pub const fn new(lmp: Vec<u8>) -> Self {
        Self(lmp)
    }

    /// Row `n` of `class`'s rows, `None` for a class outside `color_offsets` or a row past
    /// the file's end, which C reads past its array.
    fn row(&self, class: u8, n: usize) -> Option<&[u8]> {
        let offset = *CLASS_COLOR_OFFSETS.get(usize::from(class).checked_sub(1)?)?;
        let start = PALETTE_SIZE.checked_mul(n)?.checked_add(offset)?;
        self.0.get(start..start.checked_add(PALETTE_SIZE)?)
    }

    /// `R_TranslatePlayerSkin`'s `translate` for `class` in `colors` (H2-22.9): every index
    /// itself, but where the class's shirt row is not 255 its chosen colour's row, then where
    /// its trousers row is not 255 theirs, a colour over 10 or 0 none. `None` for a class
    /// outside `color_offsets` or a row past the file's end, which C reads past its array.
    #[must_use]
    pub fn table(&self, class: u8, colors: i32) -> Option<[u8; PALETTE_SIZE]> {
        CLASS_COLOR_OFFSETS.get(usize::from(class).checked_sub(1)?)?;
        // "`top -= 1`" after "`if (top > 10) top = 0;`": a colour from 1 to 10 names a row.
        let chosen = |color: i32| {
            let color = usize::try_from(color).ok()?;
            (1..=CLASS_COLORS)
                .contains(&color)
                .then_some(color)?
                .checked_sub(1)
        };
        let colored = |marks: usize, color: Option<usize>| match color {
            Some(color) => Some(Some((
                self.row(class, marks)?,
                self.row(class, FIRST_COLOR_ROW.checked_add(color)?)?,
            ))),
            None => Some(None),
        };
        let shirt = colored(
            SHIRT_ROW,
            chosen((colors & TOP_COLOR_MASK) >> COLOR_ROW_SHIFT),
        )?;
        let trousers = colored(TROUSERS_ROW, chosen(colors & BOTTOM_COLOR_MASK))?;
        let mut table = [0_u8; PALETTE_SIZE];
        for (i, entry) in (0..=u8::MAX).zip(table.iter_mut()) {
            *entry = i;
            for (marks, source) in shirt.iter().chain(&trousers) {
                let i = usize::from(i);
                if marks.get(i).is_some_and(|&m| m != UNTRANSLATED) {
                    *entry = source.get(i).copied().unwrap_or(*entry);
                }
            }
        }
        Some(table)
    }

    /// `FindColor`'s `color1` and `color2` for a player of `class` in `colors`, from `before`,
    /// what the caller held (H2-23.6): `[0, 0]` for class 0; else for each of the shirt and the
    /// trousers, at the last index its row marks (not 255), its chosen colour's entry there, or
    /// with colour 0 or one over 10 the mark itself; with no index marked, `before`'s. A class
    /// past `color_offsets` or a row past the file's end, which C reads past its arrays, keeps
    /// `before`.
    #[must_use]
    pub fn find_color(&self, class: u8, colors: i32, before: [i32; 2]) -> [i32; 2] {
        if class == 0 {
            return [0, 0];
        }
        // "`if (top > 10) top = 0;`", "`top -= 1;`": `None` for -1.
        let chosen = |color: i32| {
            usize::try_from(color)
                .ok()
                .filter(|c| (1..=CLASS_COLORS).contains(c))
                .and_then(|c| c.checked_sub(1))
        };
        let pick = |marks: usize, color: Option<usize>, held: i32| {
            let Some(marks) = self.row(class, marks) else {
                return held;
            };
            let source = color.and_then(|c| self.row(class, FIRST_COLOR_ROW.checked_add(c)?));
            if color.is_some() && source.is_none() {
                return held;
            }
            marks
                .iter()
                .enumerate()
                .rfind(|&(_, &m)| m != UNTRANSLATED)
                .map_or(held, |(j, &m)| {
                    i32::from(source.and_then(|s| s.get(j).copied()).unwrap_or(m))
                })
        };
        let [top, bottom] = before;
        [
            pick(
                SHIRT_ROW,
                chosen((colors & TOP_COLOR_MASK) >> COLOR_ROW_SHIFT),
                top,
            ),
            pick(TROUSERS_ROW, chosen(colors & BOTTOM_COLOR_MASK), bottom),
        ]
    }
}

#[cfg(test)]
mod tests;
