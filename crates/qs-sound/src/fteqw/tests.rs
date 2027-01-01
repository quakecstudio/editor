// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use std::collections::HashMap;

use qs_units::Vec3;

use super::{FteqwSoundSettings, Playing, SoundFlags};
use crate::{
    Listener, ListenerLeaf, Loaded, Mixer, MixerSpec, Output, Random, Settings, SoundEntity,
    SoundRules, SoundTable, Start,
};

/// The output's rate.
const SPEED: u32 = 8000;
/// The seconds of one update, which are the samples that it paints.
const FRAME: f64 = 0.015625;
/// The samples of one update.
const STEP: usize = 125;

/// A WAV file of 16-bit samples.
fn wav(rate: u32, channels: u16, samples: &[i16], loopstart: Option<u32>) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    wav_of(16, (rate, channels), &data, loopstart)
}

/// A WAV file of `data`, whose samples have `bits` each.
fn wav_of(bits: u16, (rate, channels): (u32, u16), data: &[u8], loopstart: Option<u32>) -> Vec<u8> {
    let mut body = b"WAVEfmt ".to_vec();
    body.extend_from_slice(&16_u32.to_le_bytes());
    body.extend_from_slice(&1_u16.to_le_bytes());
    body.extend_from_slice(&channels.to_le_bytes());
    body.extend_from_slice(&rate.to_le_bytes());
    body.extend_from_slice(&[0; 6]);
    body.extend_from_slice(&bits.to_le_bytes());
    if let Some(start) = loopstart {
        body.extend_from_slice(b"cue ");
        body.extend_from_slice(&28_u32.to_le_bytes());
        body.extend_from_slice(&[0; 24]);
        body.extend_from_slice(&start.to_le_bytes());
    }
    body.extend_from_slice(b"data");
    body.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    body.extend_from_slice(data);
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    file.extend_from_slice(&body);
    file
}

/// What was painted, a pair for each sample.
#[derive(Default)]
struct Heard(Vec<(i16, i16)>);

impl Output for Heard {
    fn write(&mut self, frames: &[i16]) {
        self.0
            .extend(frames.as_chunks::<2>().0.iter().map(|[l, r]| (*l, *r)));
    }
}

/// `rand ()` that always gives the same number.
struct Always(i32);

impl Random for Always {
    fn rand(&mut self) -> i32 {
        self.0
    }
}

/// The mixer of an FTEQW game, with `volume` 1 and one frame mixed ahead.
struct Ears {
    mixer: Mixer,
    table: SoundTable,
    listener: Listener,
    leaf: ListenerLeaf,
}

impl Ears {
    fn with(files: &[(&str, Vec<u8>)]) -> Self {
        let files: HashMap<String, Vec<u8>> = files
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), bytes.clone()))
            .collect();
        Self {
            mixer: Mixer::new(MixerSpec {
                speed: SPEED,
                rules: SoundRules::Fteqw,
                settings: Settings {
                    volume: 1.0,
                    mixahead: 0.015625,
                    ..Settings::default()
                },
                ..MixerSpec::default()
            }),
            table: SoundTable::new(SPEED, Box::new(move |path| files.get(path).cloned()))
                .with_rules(SoundRules::Fteqw),
            listener: Listener::default(),
            leaf: ListenerLeaf::NoWorld,
        }
    }

    /// A sound of entity 5's channel 1, at the listener.
    fn sound(&mut self, name: &str) -> Start {
        Start {
            entnum: SoundEntity::new(5),
            entchannel: 1,
            sfx: self.table.precache(name).unwrap(),
            origin: Vec3::ZERO,
            fvol: 1.0,
            attenuation: 0.0,
            playing: Playing::default(),
        }
    }

    fn play(&mut self, start: Start) {
        self.mixer
            .start_sound(&mut self.table, &mut Always(0), start);
    }

    /// What is heard in the next frame.
    fn hear(&mut self) -> Vec<(i16, i16)> {
        let mut heard = Heard::default();
        self.mixer
            .update(&mut self.table, self.listener, self.leaf, FRAME, &mut heard);
        assert_eq!(heard.0.len(), STEP);
        heard.0
    }

    /// What the left ear hears.
    fn left(&mut self) -> Vec<i16> {
        self.hear().into_iter().map(|(left, _)| left).collect()
    }

    /// The first pair that is heard.
    fn first(&mut self) -> (i16, i16) {
        self.hear()[0]
    }
}

/// `sample` as it is heard at full volume.
fn full(sample: i16) -> i16 {
    i16::try_from((i32::from(sample) * 255) >> 8).unwrap()
}

/// 1000 samples that all say 8000.
fn steady() -> Vec<u8> {
    wav(SPEED, 1, &[8000; 1000], None)
}

/// 1000 samples, each 16 more than the one before.
fn rising() -> Vec<u8> {
    let samples: Vec<i16> = (0..1000).map(|at| at * 16).collect();
    wav(SPEED, 1, &samples, None)
}

/// How `start` plays when it does not replace another sound.
fn keeping(start: Start) -> Start {
    Start {
        playing: Playing {
            flags: SoundFlags::KEEPS_OTHERS,
            ..start.playing
        },
        ..start
    }
}

const STEADY: &str = "sound/steady.wav";
const RISING: &str = "sound/rising.wav";

// spec SND-7.4: flags are put together
#[test]
fn a_flag_is_added_once() {
    let both = SoundFlags::LOOPED.with(SoundFlags::BOTH_EARS);
    assert_eq!(both, SoundFlags::new(6));
    assert_eq!(both.with(SoundFlags::LOOPED), both);
}

// spec SND-7.1: where a sound's file is looked for.
#[test]
fn a_sound_is_found_beside_its_name() {
    let mut ears = Ears::with(&[
        ("sound/a.ogg", b"OggS".to_vec()),
        ("b.wav", steady()),
        ("sound/dir.x/c.wav", steady()),
        ("music/d.wav", steady()),
        ("sound/*e.wav", steady()),
    ]);
    let mut loaded = |name: &str| {
        let id = ears.table.precache(name).unwrap();
        ears.table.loaded(id).unwrap().clone()
    };
    // The file is there, though it holds nothing.
    assert!(matches!(loaded("a.wav"), Loaded::Refused(_)));
    assert_eq!(loaded("b.wav"), Loaded::Data);
    assert_eq!(loaded("b.mp3"), Loaded::Data);
    assert_eq!(loaded("dir.x/c"), Loaded::Data);
    assert_eq!(loaded("../music/d.wav"), Loaded::Data);
    assert_eq!(loaded("d.wav"), Loaded::Missing);
    assert_eq!(loaded("*e.wav"), Loaded::Missing);
    assert!(ears.table.find(&"n".repeat(1023)).is_ok());
    assert!(ears.table.find(&"n".repeat(1024)).is_err());
}

// spec SND-7.2: an Ogg file, and a WAV file of two channels.
#[test]
fn a_sound_may_be_ogg_or_have_two_channels() {
    let ogg = include_bytes!("../ogg/tone-stereo.ogg").to_vec();
    let mut ears = Ears::with(&[
        ("sound/tone.ogg", ogg),
        (
            "sound/two.wav",
            wav(SPEED, 2, &[1000, -2000].repeat(100), None),
        ),
    ]);
    let tone = ears.table.precache("tone.ogg").unwrap();
    assert_eq!(ears.table.loaded(tone), Some(&Loaded::Data));
    assert!(ears.table.data(tone).unwrap().length() > 0);
    let two = ears.sound("two.wav");
    ears.play(two);
    assert_eq!(ears.first(), (full(1000), full(-2000)));
}

// spec SND-7.2: an Ogg file of one channel is heard in both ears
#[test]
fn an_ogg_sound_may_have_one_channel() {
    let ogg = include_bytes!("../ogg/tone-mono.ogg").to_vec();
    let mut ears = Ears::with(&[("sound/tone.ogg", ogg)]);
    let tone = ears.sound("tone.ogg");
    ears.play(tone);
    ears.hear();
    let heard = ears.hear();
    assert!(heard.iter().any(|(left, _)| *left != 0));
    assert!(heard.iter().all(|(left, right)| left == right), "{heard:?}");
}

// spec SND-7.2: a sample of one byte is the high byte of a wide one
#[test]
fn a_sound_of_bytes_is_as_loud() {
    let bytes = wav_of(8, (SPEED, 1), &[128 + 16; 100], None);
    let mut ears = Ears::with(&[("sound/bytes.wav", bytes)]);
    let sound = ears.sound("bytes.wav");
    ears.play(sound);
    assert_eq!(ears.first().0, full(16 << 8));
}

// spec SND-7.2: the last moments of a slow file are not mixed
#[test]
fn the_end_of_a_slow_file_is_not_mixed() {
    // A quarter more moments: the third is at 1.6.
    let slow = wav(SPEED - SPEED.div_euclid(5), 1, &[0, 1000, 3000], None);
    let mut ears = Ears::with(&[("sound/slow.wav", slow)]);
    let sound = ears.sound("slow.wav");
    ears.play(sound);
    let heard = ears.left();
    assert!((heard[1] - full(800)).abs() <= 4, "{heard:?}");
    assert_eq!(heard[2..4], [full(1000), 0]);
}

// spec SND-7.2: a slow file is mixed to fit, and a fast one loses samples.
#[test]
fn a_file_is_made_to_fit_the_output() {
    let mut ears = Ears::with(&[
        ("sound/slow.wav", wav(SPEED >> 1, 1, &[0, 1000, 3000], None)),
        ("sound/fast.wav", wav(SPEED << 1, 1, &[5, 6, 7, 8], None)),
    ]);
    let slow = ears.sound("slow.wav");
    ears.play(slow);
    let heard = ears.left();
    let near = |at: usize, sample: i16| {
        assert!((heard[at] - full(sample)).abs() <= 1, "{at}: {heard:?}");
    };
    for (at, sample) in [0, 500, 1000, 2000, 3000, 3000].into_iter().enumerate() {
        near(at, sample);
    }
    assert_eq!(heard[6], 0);
    let fast = ears.table.precache("fast.wav").unwrap();
    let data = ears.table.data(fast).unwrap();
    assert_eq!(data.length(), 2);
    assert_eq!(data.sample_16(crate::SamplePos::new(1)), Some(7));
}

// spec SND-7.3: any number of sounds play, one on each channel of an entity but channel 0.
#[test]
fn every_sound_has_a_channel() {
    let mut ears = Ears::with(&[(STEADY, wav(SPEED, 1, &[100; 1000], None))]);
    let sound = ears.sound("steady.wav");
    for entity in 10..40 {
        ears.play(Start {
            entnum: SoundEntity::new(entity),
            ..sound
        });
    }
    assert_eq!(ears.first().0, 30 * full(100));
    // The same channel's sound is replaced, and channel 0's is not.
    ears.play(Start {
        entnum: SoundEntity::new(10),
        ..sound
    });
    assert_eq!(ears.first().0, 30 * full(100));
    for _ in 0..2 {
        ears.play(Start {
            entchannel: 0,
            ..sound
        });
    }
    assert_eq!(ears.first().0, 32 * full(100));
}

// spec SND-7.3: the flag 128 keeps the sound that plays, but not one that has ended.
#[test]
fn a_sound_may_wait_for_its_channel() {
    let mut ears = Ears::with(&[
        ("sound/short.wav", wav(SPEED, 1, &[500; 100], None)),
        (STEADY, steady()),
    ]);
    let short = ears.sound("short.wav");
    let steady = Start {
        playing: Playing {
            flags: SoundFlags::KEEPS_OTHERS,
            ..Playing::default()
        },
        ..ears.sound("steady.wav")
    };
    ears.play(short);
    ears.play(steady);
    assert_eq!(ears.first().0, full(500));
    ears.hear();
    ears.play(steady);
    assert_eq!(ears.first().0, full(8000));
}

// spec SND-7.3: a sound that is too quiet to be one ends what plays on its channel
#[test]
fn a_volume_below_zero_stops_a_channel() {
    let mut ears = Ears::with(&[(STEADY, wav(SPEED, 1, &[1000; 1000], None))]);
    let sound = ears.sound("steady.wav");
    let on = |entchannel| Start {
        entchannel,
        ..sound
    };
    for channel in 0..3 {
        ears.play(on(channel));
    }
    let end = |entchannel| Start {
        fvol: -1.0,
        ..on(entchannel)
    };
    ears.play(end(0));
    assert_eq!(ears.first().0, 3 * full(1000));
    ears.play(end(1));
    assert_eq!(ears.first().0, 2 * full(1000));
    // Nothing plays there now.
    ears.play(keeping(on(1)));
    assert_eq!(ears.first().0, 3 * full(1000));
    // One with no volume plays, though nobody hears it.
    ears.play(Start { fvol: 0.0, ..on(1) });
    ears.play(keeping(on(1)));
    assert_eq!(ears.first().0, 2 * full(1000));
}

// spec SND-7.6: a sound that nobody hears ends when it is past its last moment
#[test]
fn an_unheard_sound_ends() {
    for (length, heard) in [(STEP, 0), (STEP - 1, full(8000))] {
        let sound = wav(SPEED, 1, &vec![8000; length], None);
        let mut ears = Ears::with(&[("sound/short.wav", sound), (STEADY, steady())]);
        let short = ears.sound("short.wav");
        ears.play(Start {
            origin: Vec3::new(5000.0, 0.0, 0.0),
            attenuation: 1.0,
            ..short
        });
        assert_eq!(ears.first().0, 0);
        let next = keeping(ears.sound("steady.wav"));
        ears.play(next);
        assert_eq!(ears.first().0, heard, "{length}");
    }
}

// spec SND-7.4: a sound fades with its distance, and is louder in the ear on its side.
#[test]
fn a_sound_is_heard_from_its_place() {
    let mut ears = Ears::with(&[(STEADY, steady())]);
    let beside = Start {
        // The listener's right is -y.
        origin: Vec3::new(0.0, -500.0, 0.0),
        attenuation: 1.0,
        ..ears.sound("steady.wav")
    };
    ears.play(beside);
    let (left, right) = ears.first();
    assert_eq!((left, right), (0, full(8000)));
    // The listener goes to its other side.
    ears.listener.origin = Vec3::new(0.0, -1000.0, 0.0);
    assert_eq!(ears.first(), (full(8000), 0));
    ears.listener.origin = Vec3::ZERO;
    let flagged = |bits| Start {
        playing: Playing {
            flags: SoundFlags::new(bits),
            ..Playing::default()
        },
        ..beside
    };
    ears.play(flagged(4));
    let (left, right) = ears.first();
    assert_eq!(left, right);
    assert!(left > 0 && left < full(8000));
    // Past its distance.
    ears.play(Start {
        origin: Vec3::new(1000.0, 0.0, 0.0),
        ..beside
    });
    assert_eq!(ears.first(), (0, 0));
}

// spec SND-7.4: the settings that a sound's volume follows.
#[test]
fn a_volume_follows_its_setting() {
    let mut ears = Ears::with(&[(STEADY, steady())]);
    ears.mixer.set_settings(Settings {
        volume: 0.0,
        ..*ears.mixer.settings()
    });
    let sound = ears.sound("steady.wav");
    ears.play(sound);
    assert_eq!(ears.first().0, 0);
    let own = Start {
        playing: Playing {
            flags: SoundFlags::OWN_VOLUME,
            ..Playing::default()
        },
        ..sound
    };
    ears.play(own);
    assert_eq!(ears.first().0, full(8000));
    ears.mixer.set_fteqw_settings(FteqwSoundSettings {
        own_volume: 0.0,
        ..FteqwSoundSettings::default()
    });
    assert_eq!(ears.first().0, full(8000));
    ears.mixer.set_view_entity(sound.entnum);
    assert_eq!(ears.first().0, 0);
}

// spec SND-7.4: a volume is the product of the sound's and the settings'
#[test]
fn volumes_are_multiplied() {
    let mut ears = Ears::with(&[(STEADY, steady())]);
    ears.mixer.set_settings(Settings {
        volume: 0.5,
        ..*ears.mixer.settings()
    });
    let settings = FteqwSoundSettings {
        master_volume: 0.5,
        own_volume: 0.5,
        ..FteqwSoundSettings::default()
    };
    ears.mixer.set_fteqw_settings(settings);
    let part = |parts: i32| i16::try_from((8000 * 255_i32.div_euclid(parts)) >> 8).unwrap();
    let sound = ears.sound("steady.wav");
    ears.play(sound);
    assert_eq!(ears.first().0, part(4));
    ears.play(Start { fvol: 0.5, ..sound });
    // The sound's own volume is a whole number first.
    assert_eq!(ears.first().0, part(8));
    // In front, and heard in each ear.
    ears.play(Start {
        origin: Vec3::new(500.0, 0.0, 0.0),
        attenuation: 1.0,
        ..sound
    });
    assert_eq!(ears.first(), (part(8), part(8)));
    // To the right and in front: a fifth of it is on the left.
    ears.play(Start {
        origin: Vec3::new(300.0, -400.0, 0.0),
        attenuation: 1.0,
        ..sound
    });
    let (left, right) = ears.first();
    assert!(
        left > 0 && (right - 9 * left).abs() <= 9 * 32,
        "{left} {right}"
    );
    ears.play(sound);
    ears.mixer.set_view_entity(sound.entnum);
    assert_eq!(ears.first().0, part(8));
}

// spec SND-7.4: `mastervolume` is a part of every volume
#[test]
fn the_master_volume_is_in_every_sound() {
    let mut ears = Ears::with(&[(STEADY, steady()), ("sound/ambience/water1.wav", steady())]);
    assert_eq!(ears.mixer.master_volume().to_bits(), 1.0_f32.to_bits());
    ears.mixer.set_fteqw_settings(FteqwSoundSettings {
        master_volume: 0.0,
        ..FteqwSoundSettings::default()
    });
    assert_eq!(ears.mixer.master_volume().to_bits(), 0);
    let sound = ears.sound("steady.wav");
    ears.play(sound);
    assert_eq!(ears.first(), (0, 0));
    ears.mixer.stop_all();
    ears.mixer.precache_ambients(&mut ears.table);
    ears.leaf = ListenerLeaf::In([255, 0, 0, 0]);
    for _ in 0..50 {
        assert_eq!(ears.first(), (0, 0));
    }
    ears.mixer.set_fteqw_settings(FteqwSoundSettings::default());
    assert!(ears.first().0 > 0);
}

// spec SND-7.11: the surroundings are as loud after a second of short frames as of long ones
#[test]
fn the_surroundings_fade_in_at_any_frame_rate() {
    let after_half_a_second = |frames: u32| {
        let mut ears = Ears::with(&[("sound/ambience/water1.wav", steady())]);
        ears.mixer.precache_ambients(&mut ears.table);
        ears.leaf = ListenerLeaf::In([255, 0, 0, 0]);
        let mut heard = Heard::default();
        for _ in 0..frames {
            ears.mixer.update(
                &mut ears.table,
                ears.listener,
                ears.leaf,
                0.5 / f64::from(frames),
                &mut heard,
            );
        }
        heard.0.last().unwrap().0
    };
    let usual = after_half_a_second(16);
    assert!(usual > 1000, "{usual}");
    let fast = after_half_a_second(128);
    assert!((usual - fast).abs() * 16 <= usual, "{usual} {fast}");
}

// spec SND-1.7: a recording that would fill the memory is refused
#[test]
fn a_recording_that_is_too_slow_is_refused() {
    let mut ears = Ears::with(&[("sound/slow.wav", wav(1, 1, &vec![1; 10_000], None))]);
    let id = ears.table.precache("slow.wav").unwrap();
    assert!(matches!(ears.table.loaded(id), Some(Loaded::Refused(_))));
}

// spec SND-7.5: a sound moves with its entity, and keeps its place without it.
#[test]
fn a_sound_follows_its_entity() {
    let mut ears = Ears::with(&[(STEADY, steady())]);
    let far = Start {
        origin: Vec3::new(2000.0, 0.0, 0.0),
        attenuation: 1.0,
        playing: Playing {
            flags: SoundFlags::FOLLOWS,
            ..Playing::default()
        },
        ..ears.sound("steady.wav")
    };
    ears.play(far);
    assert_eq!(ears.first(), (0, 0));
    ears.mixer
        .follow(&|entity| (entity == far.entnum).then_some(Vec3::new(100.0, 0.0, 0.0)));
    let near = ears.first();
    assert!(near.0 > 0);
    ears.mixer.follow(&|_| None);
    assert_eq!(ears.first(), near);
}

// spec SND-7.5: a thing that goes away sounds lower.
#[test]
fn a_speed_changes_the_rate() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    ears.mixer.set_fteqw_settings(FteqwSoundSettings {
        doppler: 1.0,
        ..FteqwSoundSettings::default()
    });
    let ahead = Start {
        origin: Vec3::new(10.0, 0.0, 0.0),
        attenuation: 0.001,
        ..ears.sound("rising.wav")
    };
    let mut reach = |speed: f32| {
        ears.play(Start {
            playing: Playing {
                velocity: Vec3::new(speed, 0.0, 0.0),
                ..Playing::default()
            },
            ..ahead
        });
        ears.left()[STEP - 1]
    };
    let still = reach(0.0);
    let (slow, fast) = (reach(-4500.0), reach(4500.0));
    assert!(slow < still && still < fast);
    // The rate is held at half and at twice.
    assert_eq!(reach(-90000.0), slow);
    assert!(reach(90000.0) > fast);
}

// spec SND-7.5: the rate that a speed gives is the nearest 64th
#[test]
fn a_rate_is_rounded() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    ears.mixer.set_fteqw_settings(FteqwSoundSettings {
        doppler: 1.0,
        ..FteqwSoundSettings::default()
    });
    let ahead = Start {
        origin: Vec3::new(10.0, 0.0, 0.0),
        attenuation: 0.0001,
        playing: Playing {
            // 64.64
            velocity: Vec3::new(90.0, 0.0, 0.0),
            ..Playing::default()
        },
        ..ears.sound("rising.wav")
    };
    ears.play(ahead);
    // 64 steps of 65, and a volume of 254.
    let wanted = (65 * 16 * 254) >> 8;
    assert_eq!(i32::from(ears.left()[64]), wanted);
}

// spec SND-7.6: a rate moves through the sound faster or slower.
#[test]
fn a_rate_changes_the_pitch() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let sound = ears.sound("rising.wav");
    let mut at_rate = |rate| {
        ears.play(Start {
            playing: Playing {
                rate,
                ..Playing::default()
            },
            ..sound
        });
        ears.left()
    };
    let normal = at_rate(1.0);
    assert_eq!(normal[10], full(160));
    assert_eq!(at_rate(0.0), normal);
    assert_eq!(at_rate(2.0)[10], full(320));
    // Between two samples it is a mix of them.
    assert_eq!(at_rate(0.5)[11], full(88));
    // `snd_playbackrate` is a part of each.
    ears.mixer.set_fteqw_settings(FteqwSoundSettings {
        rate: 2.0,
        ..FteqwSoundSettings::default()
    });
    ears.play(sound);
    assert_eq!(ears.left()[10], full(320));
}

// spec SND-7.6: where a sound goes at its end.
#[test]
fn a_sound_loops_as_its_file_or_its_flag_says() {
    let mut ears = Ears::with(&[
        (
            "sound/looped.wav",
            wav(SPEED, 1, &[1000, 2000, 3000], Some(1)),
        ),
        ("sound/plain.wav", wav(SPEED, 1, &[1000, 2000, 3000], None)),
    ]);
    let looped = ears.sound("looped.wav");
    ears.play(looped);
    let heard = ears.left();
    let expected = [1000, 2000, 3000, 2000, 3000, 2000].map(full);
    assert_eq!(heard[..expected.len()], expected);
    let plain = ears.sound("plain.wav");
    ears.play(plain);
    assert_eq!(ears.left()[3], 0);
    ears.play(Start {
        playing: Playing {
            flags: SoundFlags::LOOPED,
            ..Playing::default()
        },
        ..plain
    });
    let expected = [1000, 2000, 3000, 1000].map(full);
    assert_eq!(ears.left()[..expected.len()], expected);
}

// spec SND-7.6: a sound that nobody hears moves on, and ends.
#[test]
fn an_unheard_sound_moves_on() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let sound = Start {
        attenuation: 1.0,
        ..ears.sound("rising.wav")
    };
    ears.play(Start {
        origin: Vec3::new(5000.0, 0.0, 0.0),
        ..sound
    });
    assert_eq!(ears.first(), (0, 0));
    ears.mixer
        .update_sound_pos(sound.entnum, sound.entchannel, Vec3::ZERO);
    assert_eq!(ears.first().0, full(125 * 16));
    ears.mixer
        .update_sound_pos(sound.entnum, sound.entchannel, Vec3::new(5000.0, 0.0, 0.0));
    for _ in 0..12 {
        ears.hear();
    }
    // One that waits for the channel starts only when nothing plays there.
    let flags = SoundFlags::KEEPS_OTHERS;
    ears.play(Start {
        playing: Playing {
            flags,
            ..Playing::default()
        },
        ..sound
    });
    assert_eq!(ears.left()[1], full(16));
}

// spec SND-7.7: a sound starts inside itself, or later.
#[test]
fn a_sound_starts_early_or_late() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let from = |offset, start: Start| Start {
        playing: Playing {
            offset,
            ..Playing::default()
        },
        ..start
    };
    let sound = ears.sound("rising.wav");
    ears.play(from(0.0125, sound));
    assert_eq!(ears.first().0, full(100 * 16));
    ears.play(from(-0.005, sound));
    let heard = ears.left();
    assert!(heard[..=40].iter().all(|sample| *sample == 0));
    assert_eq!(heard[41], full(16));
}

// spec SND-7.7: one of two identical sounds is late.
#[test]
fn identical_sounds_do_not_start_together() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let sound = ears.sound("rising.wav");
    ears.play(sound);
    // 830 is 30 past the tenth of a second.
    ears.mixer.start_sound(
        &mut ears.table,
        &mut Always(830),
        Start {
            entnum: SoundEntity::new(6),
            ..sound
        },
    );
    let heard = ears.left();
    assert_eq!(heard[30], full(30 * 16));
    assert_eq!(heard[31], full(31 * 16) + full(16));
}

// spec SND-7.7: only the same sound on another channel makes one late
#[test]
fn different_sounds_start_together() {
    let mut ears = Ears::with(&[(RISING, rising()), ("sound/silent.wav", steady())]);
    let rising = ears.sound("rising.wav");
    let other = Start {
        entnum: SoundEntity::new(6),
        ..ears.sound("silent.wav")
    };
    for start in [other, rising, rising] {
        ears.mixer
            .start_sound(&mut ears.table, &mut Always(830), start);
    }
    assert_eq!(ears.left()[10], full(8000) + full(160));
}

// spec SND-7.11: a map's sound is heard from its place, at its own rate
#[test]
fn a_map_s_sound_has_a_place() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let sfx = ears.table.precache("rising.wav").unwrap();
    // The listener's right is -y, and an attenuation of 64 is 1.
    let place = Vec3::new(0.0, -500.0, 0.0);
    ears.mixer
        .static_sound(&mut ears.table, sfx, place, 255.0, 64.0);
    assert_eq!(ears.hear()[10], (0, full(160)));
}

// spec SND-7.11: a second one of a map's sounds makes the first louder, where that is
#[test]
fn a_map_s_sounds_play_as_one() {
    let mut ears = Ears::with(&[(RISING, rising())]);
    let sfx = ears.table.precache("rising.wav").unwrap();
    let add = |ears: &mut Ears| {
        ears.mixer
            .static_sound(&mut ears.table, sfx, Vec3::ZERO, 255.0, 0.0);
    };
    add(&mut ears);
    ears.hear();
    add(&mut ears);
    assert_eq!(i32::from(ears.first().0), (125 * 16 * 510) >> 8);
}

// spec SND-7.11: a map's sound never ends, and is mixed with the same sound elsewhere.
#[test]
fn a_map_s_sound_plays_all_the_time() {
    let mut ears = Ears::with(&[("sound/short.wav", wav(SPEED, 1, &[1000; 10], None))]);
    let short = ears.table.precache("short.wav").unwrap();
    for _ in 0..2 {
        ears.mixer
            .static_sound(&mut ears.table, short, Vec3::ZERO, 255.0, 1.0);
    }
    for _ in 0..3 {
        let heard = ears.left();
        assert!(heard.iter().all(|sample| *sample == 1992), "{heard:?}");
    }
}

// spec SND-7.11: the surroundings' sounds fade away outside of the map.
#[test]
fn the_surroundings_fade() {
    let mut ears = Ears::with(&[(
        "sound/ambience/water1.wav",
        wav(SPEED, 1, &[8000; 10], None),
    )]);
    ears.mixer.precache_ambients(&mut ears.table);
    ears.leaf = ListenerLeaf::In([255, 0, 0, 0]);
    for _ in 0..50 {
        ears.hear();
    }
    let loud = ears.first().0;
    assert!(loud > 0);
    ears.leaf = ListenerLeaf::Outside;
    let faded = ears.first().0;
    assert!(
        faded > loud - loud.div_euclid(8) && faded < loud,
        "{loud} {faded}"
    );
    for _ in 0..100 {
        ears.hear();
    }
    assert_eq!(ears.first(), (0, 0));
}

// spec SND-7.11: the surroundings have both settings of the volume
#[test]
fn the_surroundings_follow_the_volume() {
    let after = |volume, master_volume| {
        let water = wav(SPEED, 1, &[8000; 10], None);
        let mut ears = Ears::with(&[("sound/ambience/water1.wav", water)]);
        ears.mixer.set_settings(Settings {
            volume,
            ..*ears.mixer.settings()
        });
        ears.mixer.set_fteqw_settings(FteqwSoundSettings {
            master_volume,
            ..FteqwSoundSettings::default()
        });
        ears.mixer.precache_ambients(&mut ears.table);
        ears.leaf = ListenerLeaf::In([255, 0, 0, 0]);
        for _ in 0..60 {
            ears.hear();
        }
        ears.first().0
    };
    let (whole, quarter) = (after(1.0, 1.0), after(0.5, 0.5));
    assert!((whole - 4 * quarter).abs() <= 128, "{whole} {quarter}");
}

// spec SND-7.11: a level below 1 does not fade to 0, so the next one starts there
#[test]
fn a_part_of_a_level_is_kept() {
    let water = wav(SPEED, 1, &[i16::MAX; 10], None);
    let mut ears = Ears::with(&[("sound/ambience/water1.wav", water)]);
    ears.mixer.precache_ambients(&mut ears.table);
    let inside = ListenerLeaf::In([255, 0, 0, 0]);
    // The level would change by 0.6 in each, and only a whole one is heard.
    for (leaf, is_heard) in [
        (inside, false),
        (ListenerLeaf::Outside, false),
        (inside, true),
    ] {
        let mut heard = Heard::default();
        ears.mixer
            .update(&mut ears.table, ears.listener, leaf, 0.006, &mut heard);
        assert!(!heard.0.is_empty());
        assert_eq!(heard.0.iter().any(|(left, _)| *left != 0), is_heard);
    }
}

// spec SND-7.11: the client's own sounds are in the player's head.
#[test]
fn a_local_sound_is_as_loud_everywhere() {
    let mut ears = Ears::with(&[(STEADY, steady())]);
    ears.mixer
        .local_sound(&mut ears.table, &mut Always(0), "steady.wav");
    ears.listener.origin = Vec3::new(9000.0, 0.0, 0.0);
    assert_eq!(ears.first(), (full(8000), full(8000)));
}

// spec SND-7.3: a stopped channel is silent, and channel 0 stops them all.
#[test]
fn sounds_are_stopped() {
    let mut ears = Ears::with(&[(STEADY, wav(SPEED, 1, &[1000; 1000], None))]);
    let sound = ears.sound("steady.wav");
    for entchannel in 1..=3 {
        ears.play(Start {
            entchannel,
            ..sound
        });
    }
    ears.mixer.stop_sound(sound.entnum, 2);
    assert_eq!(ears.first().0, 2 * full(1000));
    // That channel is free, and another entity's is not its own.
    ears.play(keeping(Start {
        entchannel: 2,
        ..sound
    }));
    let other = Start {
        entnum: SoundEntity::new(6),
        entchannel: 2,
        ..sound
    };
    ears.play(other);
    assert_eq!(ears.first().0, 4 * full(1000));
    ears.mixer.stop_sound(sound.entnum, 2);
    assert_eq!(ears.first().0, 3 * full(1000));
    ears.mixer.stop_sound(other.entnum, 2);
    assert_eq!(ears.first().0, 2 * full(1000));
    ears.mixer.stop_sound(sound.entnum, 0);
    assert_eq!(ears.first().0, 0);
    ears.play(sound);
    ears.mixer.stop_all();
    assert_eq!(ears.first().0, 0);
}

// spec SND-7.11: the volume of the map's sounds, which do not play below 0.
#[test]
fn a_map_s_sounds_have_a_volume() {
    for (map_volume, heard) in [(1.0, full(8000)), (0.5, 3968), (0.0, 0), (-1.0, 0)] {
        let mut ears = Ears::with(&[(STEADY, steady())]);
        ears.mixer.set_fteqw_settings(FteqwSoundSettings {
            map_volume,
            ..FteqwSoundSettings::default()
        });
        let sfx = ears.table.precache("steady.wav").unwrap();
        ears.mixer
            .static_sound(&mut ears.table, sfx, Vec3::ZERO, 255.0, 0.0);
        assert_eq!(ears.first().0, heard, "{map_volume}");
    }
}
