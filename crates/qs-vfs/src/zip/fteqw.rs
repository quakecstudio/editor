// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs_zip.c, FSZIP_ReadCentralEntry, FSZIP_EnumerateCentralDirectory

//! What FTE reads of a zip's member that miniz does not: its name in the archive's own
//! characters, when it was written, and whether it is a link (FS-8).

use qs_bytes::read_array;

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

/// The tags of an extra field's parts: the times NTFS keeps, the times Unix keeps, and the name in
/// UTF-8.
const NTFS_TIMES: u16 = 0x000a;
const UNIX_TIMES: u16 = 0x5455;
const UNICODE_NAME: u16 = 0x7075;
/// The bytes of a part's tag and length.
const PART_HEADER: usize = 4;
/// Where NTFS's part has the number of its first piece, that piece's length, and the time.
const NTFS_PIECE: usize = 4;
const NTFS_PIECE_LEN: usize = 6;
const NTFS_TIME: usize = 8;
/// The length of the piece with the three times.
const NTFS_THREE_TIMES: u16 = 24;
/// NTFS counts tenths of a microsecond from 1601.
const NTFS_SECOND: u64 = 10_000_000;
const NTFS_TO_1970: i64 = 11_644_473_600;
/// Where the unicode name begins in its part, after a version and a checksum.
const UNICODE_NAME_AT: usize = 5;

/// The fields of MS-DOS's date and time.
const DAY: u16 = 0x1f;
const MONTH: u16 = 0x0f;
const MONTH_SHIFT: u16 = 5;
const YEAR_SHIFT: u16 = 9;
const FIRST_YEAR: u16 = 1980;
const HALF_SECOND: u16 = 0x1f;
const MINUTE: u16 = 0x3f;
const MINUTE_SHIFT: u16 = 5;
const HOUR_SHIFT: u16 = 11;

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

/// When a member of a zip was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// In seconds since 1970.
    At(i64),
    /// By a clock on a wall, in a time zone that the archive does not say.
    OnTheWall {
        year: u16,
        /// From 1 to 12.
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    },
}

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

    /// When it was written.
    pub(crate) fn written(&self) -> Written {
        let unix = self
            .part(UNIX_TIMES)
            .filter(|part| part.first().is_some_and(|flags| flags & 1 != 0));
        let unix = unix.and_then(|part| read_array(part, 1));
        if let Some(seconds) = unix {
            return Written::At(i64::from(u32::from_le_bytes(seconds)));
        }
        if let Some(seconds) = self.part(NTFS_TIMES).and_then(ntfs_time) {
            return Written::At(seconds);
        }
        let (date, time) = (self.dos_date, self.dos_time);
        let small = |value: u16| u8::try_from(value).unwrap_or_default();
        Written::OnTheWall {
            year: (date >> YEAR_SHIFT).saturating_add(FIRST_YEAR),
            month: small((date >> MONTH_SHIFT) & MONTH),
            day: small(date & DAY),
            hour: small(time >> HOUR_SHIFT),
            minute: small((time >> MINUTE_SHIFT) & MINUTE),
            second: small((time & HALF_SECOND).saturating_mul(2)),
        }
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

/// The time a file was changed that NTFS's part has, in seconds since 1970.
fn ntfs_time(part: &[u8]) -> Option<i64> {
    let has_times = u16_at(part, NTFS_PIECE) == Some(1)
        && u16_at(part, NTFS_PIECE_LEN) == Some(NTFS_THREE_TIMES);
    let ticks = u64::from_le_bytes(read_array(part, NTFS_TIME)?);
    let seconds = i64::try_from(ticks.div_euclid(NTFS_SECOND)).ok()?;
    has_times.then(|| seconds.saturating_sub(NTFS_TO_1970))
}

/// The character that `byte` is in IBM's code page 437.
fn from_ibm_437(byte: u8) -> char {
    let above = usize::from(byte).checked_sub(IBM_437.len());
    let above = above.and_then(|at| IBM_437.get(at));
    above.copied().unwrap_or_else(|| char::from(byte))
}

#[cfg(test)]
mod tests;
