// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/snd_dma.c, S_StartSound, S_UpdateListener, SND_Spatialize

//! The sounds of a game that FTEQW runs: those that its server and its programs name, and how the
//! settings change them (SND-7).

use qs_client::{Shower, SoundEntity};
use qs_sim::World;
use qs_sim::client_program::{ClientSound, Effect, QueuedAudio};
use qs_sound::{Channels, FteqwSoundSettings, Listener, Playing, Random, SfxId, SoundFlags, Start};
use qs_units::Vec3;

use super::Audio;

/// What a volume of 1 and an attenuation of 1 are in a message about a sound of the map.
const VOLUME_SCALE: f32 = 255.0;
const ATTENUATION_SCALE: f32 = 64.0;

/// A game that is said to go slower than this goes at its usual speed.
const SLOWEST: f32 = 0.1;

/// Where the things are that a frame's sounds come from.
pub(crate) struct Hearing<'h> {
    /// The entity whose own sounds are in the player's head.
    pub(crate) viewer: SoundEntity,
    /// How fast the player goes.
    pub(crate) velocity: Vec3,
    /// Where each entity is, `None` when it is not there.
    pub(crate) places: &'h dyn Fn(SoundEntity) -> Option<Vec3>,
}

impl Audio {
    /// The setting of FTEQW's that the mixer goes by, as `world` has them.
    pub(super) fn follow_fteqw_settings(&mut self, world: &World) {
        let otherwise = FteqwSoundSettings::default();
        let number = |name: &str, otherwise| world.setting(name).unwrap_or(otherwise);
        let (slowest, fastest) = otherwise.doppler_limits;
        let speed = Some(number("sv_gamespeed", 1.0))
            .filter(|speed| number("snd_ignoregamespeed", 0.0) == 0.0 && *speed >= SLOWEST)
            .unwrap_or(1.0);
        self.mixer.set_fteqw_settings(FteqwSoundSettings {
            master_volume: number("mastervolume", otherwise.master_volume),
            own_volume: number("s_localvolume", otherwise.own_volume),
            nominal_distance: number("s_nominaldistance", otherwise.nominal_distance),
            doppler: number("s_doppler", otherwise.doppler),
            doppler_limits: (
                number("s_doppler_min", slowest),
                number("s_doppler_max", fastest),
            ),
            rate: number("snd_playbackrate", 1.0) * speed,
        });
    }

    /// A sound that the server named in the middle of the level.
    pub(super) fn name_sound(&mut self, number: usize, name: &str) {
        let Some(at) = number.checked_sub(1) else {
            return;
        };
        if self.precache.len() <= at {
            self.precache.resize(number, None);
        }
        let sfx = self.table.precache(name).ok();
        if let Some(sound) = self.precache.get_mut(at) {
            *sound = sfx;
        }
    }

    /// The part of `effect` that is heard. The entities in it are those of `shower`.
    pub(super) fn hear(&mut self, shower: Shower, effect: &Effect, rand: &mut dyn Random) {
        match effect {
            Effect::Sound(sound) => {
                if let Some(start) = self.start_of(shower, sound) {
                    self.mixer.start_sound(&mut self.table, rand, start);
                }
            }
            Effect::ChangeSound(sound) => {
                if let Some(start) = self.start_of(shower, sound) {
                    self.mixer.change_sound(&mut self.table, rand, start);
                }
            }
            Effect::StopSound { entity, channel } => {
                let entity = SoundEntity::new(shower.number(*entity));
                self.mixer.stop_sound(entity, *channel);
            }
            Effect::StaticSound {
                place,
                name,
                volume,
                attenuation,
            } => {
                if let Some(sfx) = self.named(name) {
                    self.mixer.static_sound(
                        &mut self.table,
                        sfx,
                        *place,
                        volume * VOLUME_SCALE,
                        attenuation * ATTENUATION_SCALE,
                    );
                }
            }
            Effect::Audio(QueuedAudio {
                rate,
                channels,
                samples,
            }) => {
                let channels = if *channels == 1 {
                    Channels::One
                } else {
                    Channels::Two
                };
                self.mixer.queue_audio(*rate, channels, samples);
            }
            Effect::Listener(listener) => {
                let place = Listener {
                    origin: listener.origin,
                    forward: listener.forward,
                    right: listener.right,
                    up: listener.up,
                    velocity: listener.velocity,
                };
                let viewer = Shower::Server.number(listener.entity);
                self.placed = Some((SoundEntity::new(viewer), place));
            }
            // Every other effect is seen, and no echo is heard: this mixer has none.
            _ => {}
        }
    }

    fn named(&mut self, name: &[u8]) -> Option<SfxId> {
        self.table.precache(&String::from_utf8_lossy(name)).ok()
    }

    /// The sound with no name is the one that the channel plays already.
    fn start_of(&mut self, shower: Shower, sound: &ClientSound) -> Option<Start> {
        let entnum = SoundEntity::new(shower.number(sound.entity));
        let sfx = if sound.name.is_empty() {
            self.mixer.sound_on(entnum, sound.channel)
        } else {
            self.named(&sound.name)
        }?;
        let flags = SoundFlags::new(sound.flags.cast_unsigned());
        let (origin, attenuation, flags) = match sound.place {
            Some(place) => (place, sound.attenuation, flags),
            None => {
                let here = self.mixer.listener().origin;
                (here, 0.0, flags.with(SoundFlags::BOTH_EARS))
            }
        };
        Some(Start {
            entnum,
            entchannel: sound.channel,
            sfx,
            origin,
            fvol: sound.volume,
            attenuation,
            playing: Playing {
                velocity: sound.velocity,
                rate: sound.rate,
                offset: sound.offset,
                flags,
            },
        })
    }

    /// Where the frame is heard from: where the player looks from, `eye`, unless a program has
    /// put its ears somewhere else since the frame before.
    pub(super) fn listen(&mut self, eye: Listener, hearing: &Hearing<'_>) -> Listener {
        self.mixer.follow(hearing.places);
        let eye = Listener {
            velocity: hearing.velocity,
            ..eye
        };
        let (viewer, listener) = self.placed.take().unwrap_or((hearing.viewer, eye));
        self.mixer.set_view_entity(viewer);
        listener
    }
}
