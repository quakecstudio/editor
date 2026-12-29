// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! How much a client keeps: id's limits and QuakeSpasm's (CLIENT-1, CLIENT-8).

use qs_sim::protocol::{QUAKESPASM_MAX_EDICTS, QUAKESPASM_MAX_MODELS, QUAKESPASM_MAX_SOUNDS};

/// `MAX_SCOREBOARD` (CLIENT-1.1).
pub const CLIENT_MAX_SCOREBOARD: usize = 16;
/// `MAX_MODELS` (CLIENT-1.1).
pub const CLIENT_MAX_MODELS: usize = 256;

/// `MAX_SOUNDS` (CLIENT-1.1).
pub const CLIENT_MAX_SOUNDS: usize = 256;
/// `MAX_STATIC_ENTITIES` (CLIENT-1.3).
pub const CLIENT_MAX_STATIC_ENTITIES: usize = 128;

/// `MAX_VISEDICTS` (CLIENT-5.6).
pub const CLIENT_MAX_VISEDICTS: usize = 256;
/// `MAX_LIGHTSTYLES` (CLIENT-1.4).
pub const CLIENT_MAX_LIGHTSTYLES: usize = 64;

/// `MAX_EDICTS` (CLIENT-1.2).
pub const CLIENT_MAX_EDICTS: usize = 600;
/// `MAX_DLIGHTS` (CLIENT-5.7).
pub const CLIENT_MAX_DLIGHTS: usize = 32;

/// `MAX_BEAMS` (CLIENT-6.2).
pub const CLIENT_MAX_BEAMS: usize = 24;
/// `MAX_TEMP_ENTITIES` (CLIENT-6.4).
pub const CLIENT_MAX_TEMP_ENTITIES: usize = 64;

/// How many entities, models, sounds, static entities, visible entities, dynamic lights, beams
/// and temporary entities a client keeps (CLIENT-8): QuakeSpasm's by default, id's in the
/// WinQuake mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientLimits {
    /// Entities a message names (CLIENT-1.2).
    pub edicts: usize,
    /// The model list's entries, entry 0 among them (CLIENT-1.1).
    pub models: usize,
    /// The sound list's entries, entry 0 among them (CLIENT-1.1).
    pub sounds: usize,
    /// Static entities (CLIENT-1.3).
    pub statics: usize,
    /// Entities drawn in a frame (CLIENT-5.6).
    pub visedicts: usize,
    /// Dynamic lights (CLIENT-5.7).
    pub dlights: usize,
    /// Beams (CLIENT-6.2).
    pub beams: usize,
    /// Temporary entities (CLIENT-6.4).
    pub temp_entities: usize,
}

impl ClientLimits {
    /// id's, `WinQuake/client.h` (CLIENT-8.2).
    pub const WINQUAKE: Self = Self {
        edicts: CLIENT_MAX_EDICTS,
        models: CLIENT_MAX_MODELS,
        sounds: CLIENT_MAX_SOUNDS,
        statics: CLIENT_MAX_STATIC_ENTITIES,
        visedicts: CLIENT_MAX_VISEDICTS,
        dlights: CLIENT_MAX_DLIGHTS,
        beams: CLIENT_MAX_BEAMS,
        temp_entities: CLIENT_MAX_TEMP_ENTITIES,
    };
    /// QuakeSpasm's, `Quake/client.h` at sezero/quakespasm@c9c8ee98 (CLIENT-8.1):
    /// `MAX_STATIC_ENTITIES 4096`, `MAX_VISEDICTS 4096`, `MAX_DLIGHTS 64`, `MAX_BEAMS 32`,
    /// `MAX_TEMP_ENTITIES 256`; and `Quake/quakedef.h`'s `MAX_EDICTS 32000`, `MAX_MODELS 4096`
    /// and `MAX_SOUNDS 2048`.
    pub const QUAKESPASM: Self = Self {
        edicts: QUAKESPASM_MAX_EDICTS,
        models: QUAKESPASM_MAX_MODELS,
        sounds: QUAKESPASM_MAX_SOUNDS,
        statics: 4096,
        visedicts: 4096,
        dlights: 64,
        beams: 32,
        temp_entities: 256,
    };
}

impl Default for ClientLimits {
    /// QuakeSpasm's (CLIENT-8.1).
    fn default() -> Self {
        Self::QUAKESPASM
    }
}
