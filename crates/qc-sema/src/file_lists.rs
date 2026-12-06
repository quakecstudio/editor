// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PrecacheSound, QCC_PrecacheModel, QCC_SetModel, QCC_SoundUsed, QCC_PrecacheTexture, QCC_PrecacheFile
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_DumpFiles

//! The lists of sounds, models, textures and files FTEQCC keeps as it reads the program's calls
//! (FTEF-17.19), each path with the block a `precache_` function's name gives it, which
//! `dumpfilenames` prints (FTEF-21.41).

use std::fmt::Write as _;

use crate::check::PathList;

/// `QCC_MAX_SOUNDS`, `QCC_MAX_MODELS`, `QCC_MAX_TEXTURES` and `QCC_MAX_FILES`: the paths a
/// list holds, past which a new one is dropped.
const MAX_PATHS: usize = 1024;

/// The blocks `QCC_DumpFiles` prints, from 0.
const BLOCKS: u8 = 64;

/// The block a `precache_` function names with no digit after its kind.
const DEFAULT_BLOCK: u8 = 1;

/// How a call names a path (FTEF-17.19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Naming {
    /// A `precache_` function's first argument, the byte after the function's kind in its name
    /// (`funcname[14]` of `precache_sound2`), `None` past the name's end.
    Precache(Option<u8>),
    /// `setmodel`, `sound`, `localsound`, `used_sound` and `used_model`: `QCC_SetModel` and
    /// `QCC_SoundUsed`, which give a new path block 0.
    Used,
}

/// A path of a list and its block, `precache_t`'s `name` and `block`; block 0 is a path only
/// used.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    name: String,
    block: u8,
}

/// The lists, as `QCC_DumpFiles` walks them: sounds, textures, models, files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileLists {
    sounds: Vec<Listed>,
    textures: Vec<Listed>,
    models: Vec<Listed>,
    files: Vec<Listed>,
}

impl Naming {
    /// `if (ch >= '1' && ch <= '9') block = ch - '0'; else block = 1;`, for a `precache_` call.
    fn block(self) -> u8 {
        match self {
            Self::Precache(Some(ch @ b'1'..=b'9')) => ch.wrapping_sub(b'0'),
            Self::Precache(_) => DEFAULT_BLOCK,
            Self::Used => 0,
        }
    }
}

impl FileLists {
    /// Records `path`, named by `naming` for `list`, as FTEQCC's function for the call does.
    /// Returns whether it is new to its list, which FTEQCC warns of a backslash in: an empty
    /// path is never recorded, and one met in a full list is new and dropped.
    pub(crate) fn record(&mut self, list: PathList, path: &str, naming: Naming) -> bool {
        if path.is_empty() {
            return false;
        }
        let block = naming.block();
        // `if (nummodels == QCC_MAX_MODELS) return;` in `QCC_PrecacheTexture` too.
        let full = match list {
            PathList::Sound => self.sounds.len(),
            PathList::Texture | PathList::Model => self.models.len(),
            PathList::File => self.files.len(),
        };
        let paths = match list {
            PathList::Sound => &mut self.sounds,
            PathList::Texture => &mut self.textures,
            PathList::Model => &mut self.models,
            PathList::File => &mut self.files,
        };
        if let Some(listed) = paths.iter_mut().find(|listed| listed.name == path) {
            match (list, naming) {
                // `if (!precache_sound[i].block || precache_sound[i].block > ch)`.
                (PathList::Sound, Naming::Precache(_))
                    if listed.block == 0 || listed.block > block =>
                {
                    listed.block = block;
                }
                // `if (!precache_model[i].block)`.
                (PathList::Model, Naming::Precache(_)) if listed.block == 0 => {
                    listed.block = block;
                }
                (PathList::Sound | PathList::Model | PathList::Texture | PathList::File, _) => {}
            }
            return false;
        }
        if full < MAX_PATHS {
            paths.push(Listed {
                name: path.to_owned(),
                block,
            });
        }
        true
    }

    /// `nummodels`: the models listed, `*` ones included (FTEF-21.46).
    #[must_use]
    pub fn models(&self) -> usize {
        self.models.len()
    }

    /// `numsounds`: the sounds listed (FTEF-21.46).
    #[must_use]
    pub fn sounds(&self) -> usize {
        self.sounds.len()
    }

    /// What `QCC_DumpFiles` prints: "File lists:", then for each block from 0 that holds a path
    /// not starting with `*`, `pakN:` with N one less than the block, and the block's paths, the
    /// sounds, textures, models and files in turn, each on its line, and an empty line.
    #[must_use]
    pub fn printed(&self) -> String {
        let mut text = String::from("\nFile lists:\n");
        for block in 0..BLOCKS {
            let mut header = false;
            let lists = [&self.sounds, &self.textures, &self.models, &self.files];
            for listed in lists.into_iter().flatten() {
                // "*-prefixed models are not real, and shouldn't be included in file lists."
                if listed.block != block || listed.name.starts_with('*') {
                    continue;
                }
                if !header {
                    let _infallible = writeln!(text, "pak{}:", i32::from(block).wrapping_sub(1));
                    header = true;
                }
                text.push_str(&listed.name);
                text.push('\n');
            }
            if header {
                text.push('\n');
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::{FileLists, MAX_PATHS, Naming};
    use crate::check::PathList;

    const FIRST: Naming = Naming::Precache(None);
    const SECOND: Naming = Naming::Precache(Some(b'2'));
    const THIRD: Naming = Naming::Precache(Some(b'3'));

    // spec FTEF-21.41: a sound precached again keeps its lowest block, a used sound takes the
    // block of its first precache, and a later higher block changes nothing
    #[test]
    fn a_sound_keeps_its_lowest_block() {
        let mut lists = FileLists::default();
        assert!(lists.record(PathList::Sound, "a.wav", SECOND));
        assert!(!lists.record(PathList::Sound, "a.wav", THIRD));
        assert!(lists.record(PathList::Sound, "b.wav", THIRD));
        assert!(!lists.record(PathList::Sound, "b.wav", SECOND));
        assert!(lists.record(PathList::Sound, "c.wav", Naming::Used));
        assert!(!lists.record(PathList::Sound, "c.wav", THIRD));
        assert!(!lists.record(PathList::Sound, "c.wav", SECOND));
        assert!(!lists.record(PathList::Sound, "c.wav", Naming::Used));
        assert_eq!(
            lists.printed(),
            "\nFile lists:\npak1:\na.wav\nb.wav\nc.wav\n\n"
        );
        assert_eq!((lists.sounds(), lists.models()), (3, 0));
    }

    // spec FTEF-21.41: a model keeps the block of its first precache, and a used model takes the
    // block of the first precache after it
    #[test]
    fn a_model_keeps_its_first_block() {
        let mut lists = FileLists::default();
        assert!(lists.record(PathList::Model, "a.mdl", THIRD));
        assert!(!lists.record(PathList::Model, "a.mdl", FIRST));
        assert!(lists.record(PathList::Model, "b.mdl", Naming::Used));
        assert!(!lists.record(PathList::Model, "b.mdl", SECOND));
        assert!(!lists.record(PathList::Model, "b.mdl", FIRST));
        assert!(lists.record(PathList::Model, "c.mdl", Naming::Used));
        assert!(lists.record(PathList::Texture, "t", FIRST));
        assert!(!lists.record(PathList::Texture, "t", SECOND));
        assert_eq!(
            lists.printed(),
            "\nFile lists:\npak-1:\nc.mdl\n\npak0:\nt\n\npak1:\nb.mdl\n\npak2:\na.mdl\n\n"
        );
        assert_eq!((lists.sounds(), lists.models()), (0, 3));
    }

    // spec FTEF-17.19: an empty path is never recorded, and a list holds `QCC_MAX_SOUNDS` paths,
    // a path past them new and dropped
    #[test]
    fn a_full_list_drops_a_new_path() {
        let mut lists = FileLists::default();
        assert!(!lists.record(PathList::Sound, "", FIRST));
        for at in 0..MAX_PATHS {
            assert!(lists.record(PathList::Sound, &format!("{at}.wav"), FIRST));
        }
        assert_eq!(lists.sounds(), MAX_PATHS);
        assert!(lists.record(PathList::Sound, "last.wav", FIRST));
        assert_eq!(lists.sounds(), MAX_PATHS);
        assert!(!lists.record(PathList::Sound, "0.wav", FIRST));
    }
}
