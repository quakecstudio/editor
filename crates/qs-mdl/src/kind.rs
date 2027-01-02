// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadModelWorker

//! Which reader a model's file is for (FTEMDL-4.1).

use qc_progs::ModelFormats;

use crate::mdl::{MDL_H2_MAGIC, MDL_MAGIC, MdlRules};
use crate::spr::SPR_MAGIC;

/// Which reader a model that is no map is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// [`Mdl`](crate::Mdl).
    Mdl,
    /// [`SpriteFile`](crate::SpriteFile).
    Sprite,
    /// [`AnimatedModel`](crate::animated::AnimatedModel).
    Animated,
}

impl FileKind {
    /// The reader for the file `name`. An engine that reads only its game's own formats goes by
    /// the name, and FTE by what the file starts with.
    #[must_use]
    pub fn of(name: &str, bytes: &[u8], formats: ModelFormats, rules: MdlRules) -> Self {
        match (formats, bytes.first_chunk(), rules) {
            (ModelFormats::Id, _, _) if name.ends_with(".spr") => Self::Sprite,
            (ModelFormats::Id, _, _)
            | (ModelFormats::Fte, Some(&MDL_MAGIC), _)
            | (ModelFormats::Fte, Some(&MDL_H2_MAGIC), MdlRules::Hexen2) => Self::Mdl,
            (ModelFormats::Fte, Some(&SPR_MAGIC), _) => Self::Sprite,
            (ModelFormats::Fte, _, _) => Self::Animated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FileKind, MdlRules, ModelFormats};

    // spec FTEMDL-4.1: FTE goes by the first bytes, and id's engine by the name
    #[test]
    fn a_file_has_its_reader() {
        let fte = |bytes: &[u8]| {
            let formats = ModelFormats::Fte;
            [MdlRules::Quake, MdlRules::Hexen2]
                .map(|rules| FileKind::of("a.mdl", bytes, formats, rules))
        };
        assert_eq!(fte(b"IDPO\x06"), [FileKind::Mdl; 2]);
        assert_eq!(fte(b"IDSP"), [FileKind::Sprite; 2]);
        assert_eq!(fte(b"RAPO"), [FileKind::Animated, FileKind::Mdl]);
        assert_eq!(fte(b"IDST"), [FileKind::Animated; 2]);
        assert_eq!(fte(b""), [FileKind::Animated; 2]);
        let id = |name| FileKind::of(name, b"IDST", ModelFormats::Id, MdlRules::Quake);
        assert_eq!(id("a.spr"), FileKind::Sprite);
        assert_eq!(id("a.mdl"), FileKind::Mdl);
    }
}
