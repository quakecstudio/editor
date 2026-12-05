// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_model.c, Mod_FindVisibilityExternal, Mod_LoadVisibilityExternal, Mod_LoadLeafsExternal

//! External `.vis` files: a map's visibility and leaves kept apart from its BSP, as
//! QuakeSpasm's `Mod_LoadBrushModel` reads them while `external_vis` is set (BSP-26).

use qs_bytes::read_array;

/// `VISPATCH_HEADER_LEN`: an entry's header, the map's name and the entry's length (BSP-26.2).
pub const VISPATCH_HEADER_LEN: usize = 36;

/// The bytes of `vispatch_t`'s `mapname` (BSP-26.2).
const VISPATCH_NAME_LEN: usize = 32;

/// The bytes of a length before the entry's visibility and its leaves (BSP-26.4).
const LENGTH_SIZE: usize = 4;

/// An external `.vis` file's extension (BSP-26.1).
pub const VIS_EXTENSION: &str = ".vis";

/// `sizeof(loadname)`, `COM_FileBase`'s buffer for the map's base name, its NUL included.
const LOADNAME_SIZE: usize = 32;

/// `MAX_QPATH`, the size of `Mod_FindVisibilityExternal`'s `visfilename`, its NUL included.
const MAX_QPATH: usize = 64;

/// The base name `COM_FileBase` gives a name whose base is shorter than 2 bytes.
const NO_BASE: &[u8] = b"?model?";

/// The shortest base `COM_FileBase` keeps.
const MIN_BASE: usize = 2;

/// Why a `.vis` file gives a map no entry (BSP-26.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisMiss {
    /// An entry's length is 0 or less: `/* bad entry -- don't trust the rest. */`, said
    /// nothing of.
    BadEntry,
    /// No entry names the map: `%s not found in %s`.
    NotFound,
}

/// A `.vis` file with the entry of the map it was searched for (BSP-26.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisFile {
    /// The whole file.
    bytes: Vec<u8>,
    /// Where the entry's data starts, after its header.
    entry: usize,
}

/// A `.vis` entry's visibility and leaf lumps, which take the place of the BSP's (BSP-26.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalVis<'a> {
    /// The visibility lump.
    pub visibility: &'a [u8],
    /// The leaf lump, BSP29's leaves.
    pub leafs: &'a [u8],
}

/// What reading a `.vis` entry gives: its lumps when both read, and the lines
/// `Mod_LoadVisibilityExternal`, `Mod_LoadLeafsExternal` and `Mod_LoadBrushModel` print with
/// `Con_DPrintf` on the way (BSP-26.4, BSP-26.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisRead<'a> {
    /// The lumps, `None` when either did not read.
    pub vis: Option<ExternalVis<'a>>,
    /// Each line, in order.
    pub printed: Vec<String>,
}

impl VisFile {
    /// The first file `Mod_FindVisibilityExternal` tries for the map `bsp_name`:
    /// `maps/<loadname>.vis`, `loadname` the map's `COM_FileBase` in 32 bytes.
    ///
    /// Implements BSP-26.1.
    #[must_use]
    pub fn map_file_name(bsp_name: &str) -> String {
        let bytes = bsp_name.as_bytes();
        let slash = bytes
            .iter()
            .rposition(|&b| b == b'/' || b == b'\\')
            .map_or(0, |at| at.saturating_add(1));
        let dot = bytes
            .iter()
            .rposition(|&b| b == b'.')
            .unwrap_or(bytes.len());
        let base = match dot.checked_sub(slash).filter(|&len| len >= MIN_BASE) {
            Some(len) => bytes
                .get(slash..)
                .unwrap_or_default()
                .get(..len.min(LOADNAME_SIZE.saturating_sub(1)))
                .unwrap_or_default(),
            None => NO_BASE,
        };
        format!("maps/{}{VIS_EXTENSION}", String::from_utf8_lossy(base))
    }

    /// The second file it tries, in the game directory `game_dir` (`com_gamedir`):
    /// `<directory>.vis`, the directory's name after its last `/` and the whole in 64 bytes.
    ///
    /// Implements BSP-26.1.
    #[must_use]
    pub fn game_file_name(game_dir: &str) -> String {
        let mut name = Self::skip_path(game_dir).as_bytes().to_vec();
        name.extend_from_slice(VIS_EXTENSION.as_bytes());
        name.truncate(MAX_QPATH.saturating_sub(1));
        String::from_utf8_lossy(&name).into_owned()
    }

    /// `COM_SkipPath`: `path` after its last `/`, the name the entries are searched for by.
    #[must_use]
    pub fn skip_path(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or_default()
    }

    /// `Mod_FindVisibilityExternal`'s search of `bytes`, a `.vis` file, for the entry of the
    /// map `short_name`, the map's name after its last `/` (`COM_SkipPath`): each header's
    /// name is compared with `q_strcasecmp`, and the next header is the entry's length past
    /// this one's end.
    ///
    /// # Errors
    ///
    /// [`VisMiss`] for a file with no entry for the map.
    ///
    /// Implements BSP-26.2, BSP-26.3.
    pub fn find(bytes: Vec<u8>, short_name: &str) -> Result<Self, VisMiss> {
        let mut pos = 0_usize;
        loop {
            let header = pos
                .checked_add(VISPATCH_HEADER_LEN)
                .and_then(|end| bytes.get(pos..end))
                .ok_or(VisMiss::NotFound)?;
            let filelen =
                i32::from_le_bytes(read_array(header, VISPATCH_NAME_LEN).ok_or(VisMiss::NotFound)?);
            let Some(filelen) = usize::try_from(filelen).ok().filter(|&len| len > 0) else {
                return Err(VisMiss::BadEntry);
            };
            // BSP-26.2: `mapname` is a C string; one with no NUL runs on into the length, the
            // header's end.
            let name = header.split(|&b| b == 0).next().unwrap_or_default();
            if name.eq_ignore_ascii_case(short_name.as_bytes()) {
                let entry = pos.saturating_add(VISPATCH_HEADER_LEN);
                return Ok(Self { bytes, entry });
            }
            pos = pos
                .checked_add(filelen)
                .and_then(|pos| pos.checked_add(VISPATCH_HEADER_LEN))
                .ok_or(VisMiss::NotFound)?;
        }
    }

    /// The entry's visibility, then its leaves, as `Mod_LoadVisibilityExternal` and
    /// `Mod_LoadLeafsExternal` read them: each a length and that many bytes, a length of 0 or
    /// less or a short read giving none, and no leaves read after no visibility.
    ///
    /// Implements BSP-26.4, BSP-26.6.
    #[must_use]
    pub fn read(&self) -> VisRead<'_> {
        let mut printed = Vec::new();
        let rest = self.bytes.get(self.entry..).unwrap_or_default();
        let visibility = Self::lump(rest, "visibility", &mut printed);
        let leafs = visibility.and_then(|(visibility, after)| {
            Self::lump(after, "leaf", &mut printed).map(|(leafs, _)| (visibility, leafs))
        });
        let vis = leafs.map(|(visibility, leafs)| ExternalVis { visibility, leafs });
        if vis.is_none() {
            printed.push("External VIS data failed, using standard vis.".to_owned());
        }
        VisRead { vis, printed }
    }

    /// One lump of `rest`: `fread (&filelen, 4, 1, f)`, `if (filelen <= 0) return`, its line
    /// `...%d bytes <what> data`, then `fread (data, filelen, 1, f)`; the lump and what follows.
    fn lump<'a>(
        rest: &'a [u8],
        what: &str,
        printed: &mut Vec<String>,
    ) -> Option<(&'a [u8], &'a [u8])> {
        let filelen = i32::from_le_bytes(read_array(rest, 0)?);
        let len = usize::try_from(filelen).ok().filter(|&len| len > 0)?;
        printed.push(format!("...{filelen} bytes {what} data"));
        let end = LENGTH_SIZE.checked_add(len)?;
        Some((rest.get(LENGTH_SIZE..end)?, rest.get(end..)?))
    }
}

#[cfg(test)]
mod tests;
