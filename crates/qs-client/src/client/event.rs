// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What a message told the client that someone else acts on.

use qc_edict::SoundEntity;
use qs_sound::Playing;
use qs_units::Vec3;

/// A sound the client wants started, as `S_StartSound` is called (CLIENT-4.1, CLIENT-6.1).
#[derive(Clone, Debug, PartialEq)]
pub struct SoundStart {
    /// The entity, [`SoundEntity::TEMPORARY`] for a temporary entity's sound.
    pub entity: SoundEntity,
    /// The entity channel.
    pub channel: i32,
    /// The sound: a precache index, or a name the client precaches itself (CLIENT-6.1).
    pub sound: SoundRef,
    /// Where it is.
    pub origin: Vec3,
    /// Its volume, 0 to 1.
    pub volume: f32,
    /// Its attenuation.
    pub attenuation: f32,
    /// What only FTE's server says of it (FTEBI-26.4).
    pub playing: Playing,
}

/// Which sound a [`SoundStart`] names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundRef {
    /// An entry of the server's sound precache list.
    Index(usize),
    /// A name the client precaches itself, one of [`CLIENT_TENT_SOUNDS`].
    Name(&'static str),
}

/// What a message told the client that someone else acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `svc_print`: text for the console.
    Print(Vec<u8>),
    /// `svc_stufftext`: text for the command buffer.
    StuffText(Vec<u8>),
    /// `svc_centerprint`, and the finale's and cutscene's text (HUD-3).
    CenterPrint(Vec<u8>),
    /// A sound to start (CLIENT-4.1, CLIENT-6.1).
    Sound(SoundStart),
    /// `svc_stopsound`: the entity and channel (SND-2.6).
    StopSound {
        /// The entity.
        entity: SoundEntity,
        /// The channel.
        channel: i32,
    },
    /// `svc_localsound` (RRE-2.2): the sound precache index to play on the view entity at
    /// full volume, `S_LocalSound` (SND-2.7).
    LocalSound(usize),
    /// `svc_spawnstaticsound` (CLIENT-4.2): the origin, the sound index, the volume byte
    /// and the attenuation byte, for SND-4.1.
    StaticSound {
        /// Where it is.
        origin: Vec3,
        /// The sound precache index.
        sound: usize,
        /// The volume byte.
        volume: i32,
        /// The attenuation byte.
        attenuation: i32,
    },
    /// `svc_serverinfo` read: a new map, with the model and sound names in precache order
    /// from index 1 (CLIENT-1.1).
    NewMap {
        /// The level name the server printed.
        level: Vec<u8>,
        /// The model names.
        models: Vec<String>,
        /// The sound names.
        sounds: Vec<String>,
    },
    /// FTE's `svcfte_precache` for a model (FTEBI-30.3): the host reads the client's models
    /// again, [`Client::model_names`](super::Client::model_names) having this one.
    PrecacheModel,
    /// FTE's `svcfte_precache` for a sound (FTEBI-30.3): the sound precached at its index.
    PrecacheSound {
        /// The sound precache index.
        index: usize,
        /// Its name.
        name: String,
    },
    /// FTE's `svcfte_showpic` and `svcfte_updatepic` (FTEBI-29): the file of a picture that the
    /// screen shows now, which the host reads when it has not.
    Picture(String),
    /// `svc_signonnum`: the stage the server reached; the host answers it (CLIENT-1.5).
    Signon(i32),
    /// `svc_disconnect`.
    Disconnect,
    /// `S_StopAllSounds (true);`: the host stops every sound, as `CL_Disconnect` (CLIENT-1.10,
    /// QW-21.13) and QuakeWorld's `changing` and `reconnect` (QW-22.6) ask.
    StopAllSounds,
    /// `svc_cdtrack`: the track and the loop track (RRE-3).
    CdTrack {
        /// The track.
        track: i32,
        /// The loop track.
        loop_track: i32,
    },
    /// `svc_setpause`.
    Pause(bool),
    /// `svc_sellscreen`.
    SellScreen,
    /// A string command the client sends its server, `clc_stringcmd` (QW-14.2): QuakeWorld's
    /// signon answers and the `cmd` of stuffed text.
    ServerCommand(Vec<u8>),
    /// `Host_WriteConfiguration`: the host writes its configuration, as QuakeWorld's
    /// `CL_ParseServerData` asks before a new game directory (QW-24.6).
    WriteConfiguration,
    /// Hexen II's `svc_sound_update_pos`, `S_UpdateSoundPos` (H2-18.6): the sound playing on
    /// the entity's channel moves to the origin.
    SoundPosition {
        /// The entity.
        entity: SoundEntity,
        /// The channel.
        channel: i32,
        /// Where the sound is now.
        origin: Vec3,
    },
    /// Hexen II's `svc_midi_name` (H2-18.9): the music to play, `BGM_PlayMIDIorMusic`.
    Music(Vec<u8>),
    /// QuakeWorld's `snap` in stuffed text, which the server's `snap` stuffs as `cmd snap`:
    /// the host takes a picture of the screen for `SCR_RSShot_f` when
    /// [`Client::remote_screenshot_wanted`] (QW-18.1, QW-18.4).
    RemoteScreenshot,
}
