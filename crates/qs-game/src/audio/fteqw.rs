// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Where the sounds of a frame come from, and the settings of FTEQW's mixer (SND-7).

use qs_client::SoundEntity;
use qs_sim::World;
use qs_sound::{FteqwSoundSettings, Listener};
use qs_units::Vec3;

use super::Audio;

/// Where a frame is heard from, and where the things are that its sounds come from.
pub(crate) struct Hearing<'h> {
    pub(crate) origin: Vec3,
    pub(crate) angles: [f32; 3],
    /// The entity whose own sounds are in the player's head, `cl.viewentity`.
    pub(crate) viewer: SoundEntity,
    /// How fast the player goes.
    pub(crate) velocity: Vec3,
    /// Where each entity is, `None` when it is not there.
    pub(crate) places: &'h dyn Fn(SoundEntity) -> Option<Vec3>,
}

impl Audio {
    /// The settings of FTEQW's mixer, as `world` has them.
    pub(super) fn follow_fteqw_settings(&mut self, world: &World) {
        let usual = FteqwSoundSettings::default();
        let number = |name: &str, usual| world.setting(name).unwrap_or(usual);
        let (slowest, fastest) = usual.doppler_limits;
        self.mixer.set_fteqw_settings(FteqwSoundSettings {
            master_volume: number("mastervolume", usual.master_volume),
            own_volume: number("s_localvolume", usual.own_volume),
            map_volume: number("cl_staticsounds", usual.map_volume),
            nominal_distance: number("s_nominaldistance", usual.nominal_distance),
            doppler: number("s_doppler", usual.doppler),
            doppler_limits: (
                number("s_doppler_min", slowest),
                number("s_doppler_max", fastest),
            ),
            rate: number("snd_playbackrate", usual.rate),
        });
    }

    /// Who hears the frame. The sounds that move with their entities go to where these are.
    pub(super) fn listen(&mut self, hearing: &Hearing<'_>) -> Listener {
        self.mixer.follow(hearing.places);
        self.mixer.set_view_entity(hearing.viewer);
        Listener {
            velocity: hearing.velocity,
            ..Listener::looking(hearing.origin, hearing.angles)
        }
    }
}
