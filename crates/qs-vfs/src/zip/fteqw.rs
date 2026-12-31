// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs_zip.c, FSZIP_ReadCentralEntry, FSZIP_EnumerateCentralDirectory

//! What FTE reads of a zip's member that miniz does not: its name in the archive's own
//! characters, and whether it is a link (FS-8).

use super::{DEFLATED, ENCRYPTED, Member, PATCH, STORED, STRONG, u16_at};

/// The flag of a name in UTF-8.
const UTF8_NAME: u16 = 1 << 11;
/// The flag of a central directory that is encrypted.
const MASKED: u16 = 1 << 13;

/// The systems whose archives keep a file's Unix mode: VMS, Unix and BeOS.
const WITH_MODES: [u16; 3] = [2, 3, 16];
/// The bits of a Unix mode that a link has.
const LINK_MODE: u32 = 0xA000;
/// Where the Unix mode is in the attributes, and the system in `version made by`.
const MODE_SHIFT: u32 = 16;
const SYSTEM_SHIFT: u32 = 8;

/// The tag of the extra field's part with the name in UTF-8.
const UNICODE_NAME: u16 = 0x7075;
/// The bytes of a part's tag and length.
const PART_HEADER: usize = 4;
/// Where the unicode name begins in its part, after a version and a checksum.
const UNICODE_NAME_AT: usize = 5;

/// The characters of IBM's code page 437 from 0x80 on, which a name that is not UTF-8 is in.
const IBM_437: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', //
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', //
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', //
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', //
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', //
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', //
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', //
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}', //
];

impl Member {
    /// Whether FTE can read it. It leaves out one that is encrypted, that is a patch, or that is
    /// packed in a way it does not know.
    pub(crate) const fn is_known(&self) -> bool {
        self.flags & (ENCRYPTED | PATCH | STRONG | MASKED) == 0
            && matches!(self.method, STORED | DEFLATED)
    }

    /// Whether it is a link: its bytes are the name of another file.
    pub(crate) fn is_link(&self) -> bool {
        WITH_MODES.contains(&(self.made_by >> SYSTEM_SHIFT))
            && (self.attributes >> MODE_SHIFT) & LINK_MODE == LINK_MODE
    }

    /// How many bytes it has, unpacked.
    pub(crate) const fn size(&self) -> u64 {
        self.size
    }

    /// Its name on FTE's search path: in UTF-8, in small letters, with `/` between folders.
    pub(crate) fn fteqw_name(&self) -> Vec<u8> {
        let unicode = self
            .part(UNICODE_NAME)
            .filter(|part| part.first() == Some(&1));
        let unicode = unicode.and_then(|part| part.get(UNICODE_NAME_AT..));
        let utf8 = unicode.or_else(|| (self.flags & UTF8_NAME != 0).then_some(&self.stored_name));
        let mut name = utf8.map_or_else(
            || {
                let letters = self.stored_name.iter().map(|&byte| from_ibm_437(byte));
                letters.collect::<String>().into_bytes()
            },
            <[u8]>::to_vec,
        );
        for byte in &mut name {
            *byte = match *byte {
                b'\\' => b'/',
                other => other.to_ascii_lowercase(),
            };
        }
        name
    }

    /// The part of the extra field with the tag `wanted`, without its tag and length.
    fn part(&self, wanted: u16) -> Option<&[u8]> {
        let mut rest = self.extra.as_slice();
        loop {
            let tag = u16_at(rest, 0)?;
            let length = usize::from(u16_at(rest, 2)?);
            let end = PART_HEADER.saturating_add(length);
            let part = rest.get(PART_HEADER..end)?;
            if tag == wanted {
                return Some(part);
            }
            rest = rest.get(end..)?;
        }
    }
}

/// The character that `byte` is in IBM's code page 437.
fn from_ibm_437(byte: u8) -> char {
    let above = usize::from(byte).checked_sub(IBM_437.len());
    let above = above.and_then(|at| IBM_437.get(at));
    above.copied().unwrap_or_else(|| char::from(byte))
}

#[cfg(test)]
mod tests;
