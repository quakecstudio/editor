// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadFont, Font_GetChar, Font_TryLoadGlyphRaster

//! Which character of a sheet is which of Unicode's, and which stands for one that a font does not
//! have (FTEMAT-8).

use super::{PICTURES, QUAKES, SHEET};

/// `fontfmt_e`: the order of the characters of a sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Format {
    /// Quake's: its own characters, with the printable ones of ASCII among them.
    #[default]
    Quake,
    Latin1,
    Windows1252,
    Koi8u,
    /// All of them side by side in one row, in the order of Latin-1.
    Strip,
}

/// How many characters the two tables start at.
const HIGH: u32 = 128;
/// How many characters a sheet has.
const ALL: u32 = 256;

#[rustfmt::skip]
const WINDOWS_1252: [u16; 32] = [
    0x20ac,   0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021,
    0x02c6, 0x2030, 0x0160, 0x2039, 0x0152,   0x8d, 0x017d,   0x8f,
      0x90, 0x2018, 0x2019, 0x101c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153,   0x9d, 0x017e, 0x0178,
];

#[rustfmt::skip]
const KOI8_U: [u16; 128] = [
    0x2500, 0x2502, 0x250C, 0x2510, 0x2514, 0x2518, 0x251C, 0x2524,
    0x252C, 0x2534, 0x253C, 0x2580, 0x2584, 0x2588, 0x258C, 0x2590,
    0x2591, 0x2592, 0x2593, 0x2320, 0x25A0, 0x2219, 0x221A, 0x2248,
    0x2264, 0x2265, 0x00A0, 0x2321, 0x00B0, 0x00B2, 0x00B7, 0x00F7,
    0x2550, 0x2551, 0x2552, 0x0451, 0x0454, 0x2554, 0x0456, 0x0457,
    0x2557, 0x2558, 0x2559, 0x255A, 0x255B, 0x0491, 0x255D, 0x255E,
    0x255F, 0x2560, 0x2561, 0x0401, 0x0404, 0x2563, 0x0406, 0x0407,
    0x2566, 0x2567, 0x2568, 0x2569, 0x256A, 0x0490, 0x256C, 0x00A9,
    0x044E, 0x0430, 0x0431, 0x0446, 0x0434, 0x0435, 0x0444, 0x0433,
    0x0445, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E,
    0x043F, 0x044F, 0x0440, 0x0441, 0x0442, 0x0443, 0x0436, 0x0432,
    0x044C, 0x044B, 0x0437, 0x0448, 0x044D, 0x0449, 0x0447, 0x044A,
    0x042E, 0x0410, 0x0411, 0x0426, 0x0414, 0x0415, 0x0424, 0x0413,
    0x0425, 0x0418, 0x0419, 0x041A, 0x041B, 0x041C, 0x041D, 0x041E,
    0x041F, 0x042F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0416, 0x0412,
    0x042C, 0x042B, 0x0417, 0x0428, 0x042D, 0x0429, 0x0427, 0x042A,
];

impl Format {
    /// The format that `fmt=` and `letter` ask for.
    pub(super) fn of_letter(letter: &str) -> Option<Self> {
        match letter.chars().next()? {
            'q' => Some(Self::Quake),
            'l' => Some(Self::Latin1),
            'w' => Some(Self::Windows1252),
            'k' => Some(Self::Koi8u),
            'h' => Some(Self::Strip),
            _ => None,
        }
    }

    /// Which character of a sheet `code` is.
    pub(super) fn cell(self, code: u32) -> Option<u8> {
        let table: &[u16] = match self {
            Self::Quake => {
                let is_plain = (super::SPACE..HIGH).contains(&code);
                let is_own = QUAKES.contains(&code);
                let [low, ..] = code.to_le_bytes();
                return (is_plain || is_own).then_some(low);
            }
            Self::Latin1 | Self::Strip => &[],
            Self::Windows1252 => &WINDOWS_1252,
            Self::Koi8u => &KOI8_U,
        };
        let cell = match table.iter().position(|of| u32::from(*of) == code) {
            Some(place) => u32::try_from(place).ok()?.checked_add(HIGH)?,
            None => {
                let after = u32::try_from(table.len()).ok()?.checked_add(HIGH)?;
                let is_same = code < HIGH || (after..ALL).contains(&code);
                is_same.then_some(code)?
            }
        };
        u8::try_from(cell).ok()
    }
}

/// The letter that stands for the Cyrillic one `code`, as KOI8 has them.
pub(super) fn cyrillic(code: u32) -> Option<u32> {
    const FIRST: u32 = 0x400;
    const LETTERS: &[u8] = b"?3??4?67??????>?\
abwgdevzijklmnop\
rstufhc~{}/yx|`q\
ABWGDEVZIJKLMNOP\
RSTUFHC^[]_YX\\@Q\
?#??$?&'??????.?";
    in_table(LETTERS, code.checked_sub(FIRST)?)
}

/// The letter that stands for the Latin one `code`.
pub(super) fn latin(code: u32) -> Option<u32> {
    const FIRST: u32 = 0xa0;
    const LETTERS: &[u8] = b" ?c###|S?c?<??R?\
????'u?.,??>????\
AAAAAAECEEEEIIII\
DNOOOOO*OUUUUYYs\
aaaaaaeceeeeiiii\
onooooo/ouuuuyyy\
AaAaAaCcCcCcCcDd\
DdEeEeEeEeEeGgGg\
GgGgHhHhIiIiIiIi\
IiIiJjKkkLlLlLlL\
lllNnNnNnnNnOoOo\
OoEeRrRrRrSsSsSs\
SsTtTtTtUuUuUuUu\
UuUuWwYyYZzZzZzf";
    in_table(LETTERS, code.checked_sub(FIRST)?)
}

fn in_table(letters: &[u8], at: u32) -> Option<u32> {
    let letter = letters.get(usize::try_from(at).ok()?)?;
    (*letter != b'?').then_some(u32::from(*letter))
}

/// The picture of `gfx.wad` that the character `code` is.
pub(super) fn picture_name(code: u32) -> Option<&'static str> {
    const WEAPONS: &[&str] = &[
        "",
        "",
        "inv_shotgun",
        "inv_sshotgun",
        "inv_nailgun",
        "inv_snailgun",
        "inv_rlaunch",
        "inv_srlaunch",
        "inv_lightng",
    ];
    const WEAPONS_IN_USE: &[&str] = &[
        "",
        "",
        "inv2_shotgun",
        "inv2_sshotgun",
        "inv2_nailgun",
        "inv2_snailgun",
        "inv2_rlaunch",
        "inv2_srlaunch",
        "inv2_lightng",
    ];
    const SUPPLIES: &[&str] = &[
        "sb_shells",
        "sb_nails",
        "sb_rocket",
        "sb_cells",
        "sb_armor1",
        "sb_armor2",
        "sb_armor3",
    ];
    const ITEMS: &[&str] = &[
        "sb_key1",
        "sb_key2",
        "sb_invis",
        "sb_invuln",
        "sb_suit",
        "sb_quad",
        "sb_sigil1",
        "sb_sigil2",
        "sb_sigil3",
        "sb_sigil4",
    ];
    const FACES: &[&str] = &[
        "face1",
        "face_p1",
        "face2",
        "face_p2",
        "face3",
        "face_p3",
        "face4",
        "face_p4",
        "face5",
        "face_p5",
        "face_invis",
        "face_invul2",
        "face_inv2",
        "face_quad",
    ];
    const ROWS: [&[&str]; 5] = [WEAPONS, WEAPONS_IN_USE, SUPPLIES, ITEMS, FACES];
    let at = code.checked_sub(*PICTURES.start())?;
    let across = u32::from(SHEET);
    let row = ROWS.get(usize::try_from(at.checked_div(across)?).ok()?)?;
    let name = row.get(usize::try_from(at.checked_rem(across)?).ok()?)?;
    (!name.is_empty()).then_some(*name)
}
