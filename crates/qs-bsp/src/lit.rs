// SPDX-License-Identifier: GPL-3.0-or-later

//! `.lit` files: coloured light for a BSP, beside it with the same name (BSP-18).
//!
//! id never defined the format; it is described from QuakeSpasm's `Mod_LoadLighting` and
//! ericw-tools' writer, cited in `docs/spec/bsp.md` for description only. Nothing is ported.

use core::fmt;

use qs_bytes::read_array;

use crate::BspLoader;

/// The four bytes a `.lit` file starts with (BSP-18.1).
pub const BSP_LIT_MAGIC: [u8; 4] = *b"QLIT";

/// The only version QuakeSpasm reads (BSP-18.1, BSP-18.3).
pub const BSP_LIT_VERSION: i32 = 1;

/// Bytes before the samples (BSP-18.1).
pub const BSP_LIT_HEADER_SIZE: usize = 8;

/// Why QuakeSpasm ignores a `.lit` file (BSP-18.2, BSP-18.3). The messages are its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitError {
    /// The file does not start with `QLIT`.
    Corrupt,
    /// The version is not 1.
    UnknownVersion {
        /// The stored version.
        version: i32,
    },
    /// The size is not `8 + 3 * filelen` of the lighting lump; a `QLIT` file too short to
    /// hold its version is reported this way.
    Outdated {
        /// The size the lighting lump calls for.
        expected: usize,
        /// The file's size.
        actual: usize,
    },
}

impl LitError {
    /// QuakeSpasm's message, with `name` where it names the file.
    #[must_use]
    pub fn message(&self, name: &str) -> String {
        match self {
            Self::Corrupt => "Corrupt .lit file (old version?), ignoring".to_owned(),
            Self::UnknownVersion { version } => format!("Unknown .lit file version ({version})"),
            Self::Outdated { expected, actual } => {
                format!("Outdated .lit file ({name} should be {expected} bytes, not {actual})")
            }
        }
    }
}

impl fmt::Display for LitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message("the .lit file"))
    }
}

impl core::error::Error for LitError {}

/// A `.lit` file's samples: red, green and blue for each byte of the lighting lump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lit<'a> {
    /// `3 * filelen` bytes.
    pub rgb: &'a [u8],
}

impl<'a> Lit<'a> {
    /// Reads a `.lit` file for a BSP whose lighting lump is `lighting_len` bytes, checking
    /// it as QuakeSpasm's `Mod_LoadLighting` does: magic, then version, then size
    /// (BSP-18.1 to BSP-18.3).
    ///
    /// # Errors
    ///
    /// The [`LitError`] for which QuakeSpasm ignores the file.
    pub fn read(bytes: &'a [u8], lighting_len: usize) -> Result<Self, LitError> {
        if bytes.get(..4) != Some(BSP_LIT_MAGIC.as_slice()) {
            return Err(LitError::Corrupt);
        }
        let expected = lighting_len
            .checked_mul(3)
            .and_then(|size| size.checked_add(BSP_LIT_HEADER_SIZE))
            .unwrap_or(usize::MAX);
        let outdated = LitError::Outdated {
            expected,
            actual: bytes.len(),
        };
        let version = read_array(bytes, 4)
            .map(i32::from_le_bytes)
            .ok_or(outdated)?;
        if version != BSP_LIT_VERSION {
            return Err(LitError::UnknownVersion { version });
        }
        if bytes.len() != expected {
            return Err(outdated);
        }
        Ok(Self {
            rgb: bytes.get(BSP_LIT_HEADER_SIZE..).unwrap_or_default(),
        })
    }

    /// The colour of lighting byte `index`, the `.lit` file's triple at `3 * index`
    /// (BSP-18.1).
    #[must_use]
    pub fn sample(&self, index: usize) -> Option<[u8; 3]> {
        let start = index.checked_mul(3)?;
        let triple = self.rgb.get(start..start.checked_add(3)?)?;
        <[u8; 3]>::try_from(triple).ok()
    }
}

/// The name of a file beside a BSP: its name without its extension, then `extension`, as
/// QuakeSpasm builds the `.lit` and `.ent` names with `COM_StripExtension`: the last `.`
/// after the last `/` or `\` and not at the start ends the stem (BSP-18, BSP-19.1).
#[must_use]
pub fn companion_name(bsp_name: &str, extension: &str) -> String {
    let bytes = bsp_name.as_bytes();
    let mut stem = bsp_name;
    let mut at = bytes.len().saturating_sub(1);
    while at > 0 && bytes.get(at) != Some(&b'.') {
        at = at.saturating_sub(1);
        if matches!(bytes.get(at), Some(b'/' | b'\\')) {
            return format!("{bsp_name}{extension}");
        }
    }
    if at > 0 {
        stem = bsp_name.get(..at).unwrap_or(bsp_name);
    }
    format!("{stem}{extension}")
}

/// The path id QuakeSpasm gives a game directory on the search path, as its
/// `COM_AddGameDirectory` does: 1 for the first one added, doubled for each one after, so a
/// later, higher-priority directory has a larger id; its archives share it (BSP-18.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathId(u32);

impl PathId {
    /// The first game directory's id.
    pub const FIRST: Self = Self(1);

    /// The id of the game directory added after this one's.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_mul(2))
    }

    /// Whether QuakeSpasm uses a `.lit` or `.ent` file found in a search path element of path
    /// id `found` for a BSP found in this one: not when the file's game directory has lower
    /// priority, a smaller path id, than the BSP's (BSP-18.4, BSP-19.2).
    #[must_use]
    pub const fn admits_companion_from(self, found: Self) -> bool {
        found.0 >= self.0
    }
}

/// A `.lit` file found on the search path for a map: its bytes and the path id of its game
/// directory, which is larger for a game directory of higher priority, as QuakeSpasm's
/// `path_id` is (BSP-18.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundLit<'a> {
    /// The file's bytes.
    pub bytes: &'a [u8],
    /// Its game directory's path id.
    pub path_id: PathId,
}

/// What a loader does with a map's `.lit` file (BSP-18.6 to BSP-18.8). None of these stops
/// the map loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitChoice<'a> {
    /// The loader reads no `.lit`: id's WinQuake and GLQuake (BSP-18.6).
    NotRead,
    /// No `.lit` was found.
    Missing,
    /// The `.lit` is from a game directory of lower priority than the map's (BSP-18.4).
    LowerPriority,
    /// The `.lit` is ignored for this reason (BSP-18.2, BSP-18.3).
    Ignored(LitError),
    /// The `.lit` gives the map's light.
    Used(Lit<'a>),
}

impl LitChoice<'_> {
    /// The `.lit` used, if one is (BSP-18.8).
    #[must_use]
    pub const fn lit(&self) -> Option<&Lit<'_>> {
        match self {
            Self::Used(lit) => Some(lit),
            Self::NotRead | Self::Missing | Self::LowerPriority | Self::Ignored(_) => None,
        }
    }

    /// The line QuakeSpasm's `Mod_LoadLighting` prints for the `.lit` named `name`, with the
    /// console print it goes through (BSP-18.7, BSP-18.9): `Con_Printf` for one ignored for
    /// what it holds, `Con_DPrintf` for one of lower priority and `Con_DPrintf2` for one used.
    #[must_use]
    pub fn printed(&self, name: &str) -> Option<(ConsolePrint, String)> {
        match self {
            Self::Ignored(error) => Some((ConsolePrint::Always, error.message(name))),
            Self::LowerPriority => Some((
                ConsolePrint::Developer,
                format!("ignored {name} from a gamedir with lower priority"),
            )),
            Self::Used(_) => Some((ConsolePrint::Verbose, format!("{name} loaded"))),
            Self::NotRead | Self::Missing => None,
        }
    }
}

/// The console print QuakeSpasm sends a line through, by the `developer` cvar it needs: the
/// `.lit` lines (BSP-18.9) and the `.ent` ones (BSP-19.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsolePrint {
    /// `Con_Printf`: always printed.
    Always,
    /// `Con_DPrintf`: printed when `developer` is not 0, `if (!developer.value) return;`.
    Developer,
    /// `Con_DPrintf2`: printed when `developer` is 2 or more, `if (developer.value >= 2)`.
    Verbose,
}

impl ConsolePrint {
    /// The `developer` value `Con_DPrintf2` needs.
    const VERBOSE_DEVELOPER: f32 = 2.0;

    /// Whether the line is printed with the `developer` cvar at `developer` (BSP-18.9).
    #[must_use]
    pub fn shown(self, developer: f32) -> bool {
        match self {
            Self::Always => true,
            Self::Developer => developer != 0.0,
            Self::Verbose => developer >= Self::VERBOSE_DEVELOPER,
        }
    }
}

/// The `.lit` choice QuakeSpasm's `Mod_LoadLighting` makes for a map loaded from the game
/// directory with path id `bsp_path_id`, whose lighting lump is `lighting_len` bytes, given
/// the `.lit` the search path found: the priority first, then the magic, the version and the
/// size, and the first check that fails ignores the file and leaves the map lit grey.
/// Loaders other than [`BspLoader::FitzQuake`] read no `.lit`.
///
/// Implements BSP-18.
#[must_use]
pub fn mod_load_lighting<'a>(
    loader: BspLoader,
    bsp_path_id: PathId,
    lighting_len: usize,
    found: Option<FoundLit<'a>>,
) -> LitChoice<'a> {
    match loader {
        BspLoader::WinQuake | BspLoader::GlQuake => return LitChoice::NotRead,
        BspLoader::FitzQuake => {}
    }
    let Some(found) = found else {
        return LitChoice::Missing;
    };
    if !bsp_path_id.admits_companion_from(found.path_id) {
        return LitChoice::LowerPriority;
    }
    match Lit::read(found.bytes, lighting_len) {
        Ok(lit) => LitChoice::Used(lit),
        Err(error) => LitChoice::Ignored(error),
    }
}
