// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_precache_model, PF_precache_sound

//! The sounds and models that a map names before it starts.

use super::EngineState;
use super::message::Overflow;

/// Hexen II's `MAX_MODELS`, its model precache list (H2-4.8).
pub const H2_MAX_MODELS: usize = 512;

/// Hexen II's `MAX_SOUNDS` under its default protocol, 19, `MAX_SOUNDS_H2MP` (H2-4.8).
pub const H2_MAX_SOUNDS: usize = 512;

/// The entries of each precache list when a caller gives more than the profile's (LIMIT-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrecacheRoom {
    /// The model list's entries, entry 0 among them.
    pub models: usize,
    /// The sound list's entries, entry 0 among them.
    pub sounds: usize,
}

impl PrecacheRoom {
    /// The entries of list `kind`.
    #[must_use]
    pub const fn entries(self, kind: Precache) -> usize {
        match kind {
            Precache::Model => self.models,
            Precache::Sound => self.sounds,
        }
    }
}

/// One of the two precache lists (BUILTIN-10, LIMIT-6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precache {
    /// The sound list, `precache_sound`.
    Sound,
    /// The model list, `precache_model`.
    Model,
}

/// The bounds of a model list entry, for `setmodel` (BUILTIN-9.4, DIFF-6.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelBounds {
    /// The model's mins.
    pub mins: [f32; 3],
    /// The model's maxs.
    pub maxs: [f32; 3],
}

impl EngineState {
    /// The names of precache list `kind`, entry 0 the empty string.
    #[must_use]
    pub fn precache_names(&self, kind: Precache) -> &[String] {
        self.precache_list(kind)
    }

    /// The list `kind` names.
    fn precache_list(&self, kind: Precache) -> &Vec<String> {
        match kind {
            Precache::Sound => &self.sound_precache,
            Precache::Model => &self.model_precache,
        }
    }

    /// The entry number of `name` in precache list `kind`, looked up from entry 0, or `None`
    /// (BUILTIN-9.3, BUILTIN-12.2). Entry 0 is the empty string.
    #[must_use]
    pub fn precache_index(&self, kind: Precache, name: &str) -> Option<usize> {
        self.precache_list(kind)
            .iter()
            .position(|entry| entry == name)
    }

    /// Appends `name` to precache list `kind` unless it is already there (BUILTIN-10.3).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the list already has [`EngineProfile::precache_limit`] entries
    /// (LIMIT-6.2, BUILTIN-18.3).
    pub fn precache(&mut self, kind: Precache, name: &str) -> Result<(), Overflow> {
        let limit = self.profile.precache_limit(kind);
        self.precache_up_to(kind, name, limit)
    }

    /// Appends `name` to precache list `kind` as [`Self::precache`] does, with Hexen II's
    /// lists, [`H2_MAX_SOUNDS`] and [`H2_MAX_MODELS`] entries (H2-4.8).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the list is full.
    pub fn precache_hexen2(&mut self, kind: Precache, name: &str) -> Result<(), Overflow> {
        let limit = match kind {
            Precache::Sound => H2_MAX_SOUNDS,
            Precache::Model => H2_MAX_MODELS,
        };
        self.precache_up_to(kind, name, limit)
    }

    /// Appends `name` to list `kind` unless it is there, refusing it when the list has `limit`
    /// entries, or the room [`Self::precache_room`] gives in place of `limit`.
    fn precache_up_to(&mut self, kind: Precache, name: &str, limit: usize) -> Result<(), Overflow> {
        if self.precache_index(kind, name).is_some() {
            return Ok(());
        }
        let limit = self.precache_room.map_or(limit, |room| room.entries(kind));
        let list = match kind {
            Precache::Sound => &mut self.sound_precache,
            Precache::Model => &mut self.model_precache,
        };
        if list.len() >= limit {
            return Err(Overflow);
        }
        list.push(name.to_owned());
        Ok(())
    }

    /// The bounds that something has given the model `name`.
    #[must_use]
    pub fn known_bounds(&self, name: &str) -> Option<ModelBounds> {
        let known = self.model_bounds.iter().find(|(key, _)| key == name);
        known.map(|(_, bounds)| *bounds)
    }

    /// The bounds for a model list entry's name, by the DIFF-6.3 rule.
    ///
    /// Entry 0 is `'0 0 0'`/`'0 0 0'`; a name a `model` directive gave uses those bounds; any
    /// other name ending in `.mdl` is `'-16 -16 -16'`/`'16 16 16'`; every other name (the
    /// world, submodels and sprites among them) is `'0 0 0'`/`'0 0 0'`.
    #[must_use]
    pub fn model_bounds_for(&self, name: &str) -> ModelBounds {
        if name.is_empty() {
            return ModelBounds {
                mins: [0.0; 3],
                maxs: [0.0; 3],
            };
        }
        if let Some(bounds) = self.known_bounds(name) {
            return bounds;
        }
        if name.as_bytes().ends_with(b".mdl") {
            return ModelBounds {
                mins: [-16.0; 3],
                maxs: [16.0; 3],
            };
        }
        ModelBounds {
            mins: [0.0; 3],
            maxs: [0.0; 3],
        }
    }
}
