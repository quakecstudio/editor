// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test"
)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use qc_edict::EdictNumber;
use qs_client::{Event, Shower, SoundEntity};
use qs_sim::client_program::{ClientSound, Effect, Listener as ProgramListener};
use qs_sound::{Listener, MusicStream, Output, Random, Read, Repeat, SoundRules};
use qs_units::Vec3;

use std::cell::RefCell;
use std::rc::Rc;

use super::fteqw::Hearing;
use super::{
    Audio, BgmType, CdImage, Device, ExtMusic, MusicFiles, MusicPlace, NoMusic, Playing, Queue,
    RootMusic, TrackFile, seconds_of_samples,
};
use qc_progs::Game;
use qs_bsp::PathId;

fn queue(most: usize) -> Queue {
    Queue {
        samples: Arc::new(Mutex::new(VecDeque::new())),
        most,
    }
}

// The queue holds at most its limit: the frames past it are dropped, so a stall does not
// build up delay
#[test]
fn the_queue_drops_what_does_not_fit() {
    let mut q = queue(4);
    q.write(&[1, 2, 3]);
    q.write(&[4, 5, 6]);
    assert_eq!(*q.samples.lock().unwrap(), [1, 2, 3, 4]);
}

// The device's frames take the left and right samples in order, silence on its other
// channels and once the queue runs dry
#[test]
fn the_device_takes_stereo_frames_and_silence() {
    let mut q = queue(16);
    q.write(&[1, 2, 3, 4, 5]);
    let mut data = [9_i16; 9];
    q.fill(&mut data, 3, |s| s);
    assert_eq!(data, [1, 2, 0, 3, 4, 0, 5, 0, 0]);
    let mut more = [9.0_f32; 2];
    q.fill(&mut more, 2, |s| f32::from(s) / 32768.0);
    assert_eq!(more, [0.0, 0.0]);
}

// A quarter second at 48000 frames a second is 24000 stereo samples
#[test]
fn a_quarter_second_of_samples() {
    assert_eq!(seconds_of_samples(0.25, 48_000), 24_000);
}

/// A CD image in a fresh directory: `game.cue` and its `game.bin` of `bin` bytes, removed when
/// the test ends.
struct Image(std::path::PathBuf);

impl Image {
    fn new(name: &str, cue: &str, bin: &[u8]) -> Self {
        let dir =
            std::env::temp_dir().join(format!("quakec-engine-cd-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("game.cue"), cue).unwrap();
        std::fs::write(dir.join("game.bin"), bin).unwrap();
        Self(dir)
    }

    fn open(&self) -> CdImage {
        CdImage::open(&self.0.join("game.cue")).unwrap()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// spec SND-6.4: a track is read from its INDEX 01 as 16-bit little-endian stereo, whole frames
// only, to the next track's start, and rewinds to its own start
#[test]
fn a_cd_track_reads_whole_frames_of_its_own() {
    // Track 2 at sector 1, track 3 at sector 2; a sector is 2352 bytes.
    let mut bin = vec![0_u8; 2352 * 2 + 6];
    for (i, byte) in bin.iter_mut().enumerate().skip(2352) {
        *byte = u8::try_from(i % 251).unwrap();
    }
    let cue = "FILE \"game.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n\
               TRACK 02 AUDIO\nINDEX 01 00:00:01\nTRACK 03 AUDIO\nINDEX 01 00:00:02\n";
    let image = Image::new("frames", cue, &bin);
    let cd = image.open();
    let mut two = cd.stream(2).unwrap();
    assert_eq!((two.rate(), two.channels()), (44100, 2));
    let mut out = [0_i16; 3];
    // Three samples asked: one whole frame of two read, the half frame left for the next read.
    assert_eq!(two.read(&mut out), Read::Samples(2));
    let first = i16::from_le_bytes([bin[2352], bin[2353]]);
    assert_eq!(out[0], first);
    let mut rest = vec![0_i16; 4096];
    assert_eq!(two.read(&mut rest), Read::Samples(1176 - 2));
    assert_eq!(
        rest[0],
        i16::from_le_bytes([bin[2356], bin[2357]]),
        "in step after the short read"
    );
    assert_eq!(two.read(&mut rest), Read::End, "track 3 starts there");
    assert!(two.rewind());
    assert_eq!(two.read(&mut out), Read::Samples(2));
    assert_eq!(out[0], first);
    // The last track runs to the end of the file, 6 bytes: one whole frame.
    let mut three = cd.stream(3).unwrap();
    assert_eq!(three.read(&mut rest), Read::Samples(2));
    assert_eq!(three.read(&mut rest), Read::End);
    assert!(cd.stream(1).is_none(), "the data track is not music");
    assert!(cd.stream(9).is_none());
}

// spec SND-6.4: a sheet that does not read, or names a file that is not there, gives no music
#[test]
fn a_cd_image_that_does_not_open() {
    let image = Image::new("broken", "TRACK 02 AUDIO\n", b"");
    assert!(CdImage::open(&image.0.join("game.cue")).is_none());
    assert!(CdImage::open(&image.0.join("missing.cue")).is_none());
    let lost = Image::new(
        "lost",
        "FILE \"other.bin\" BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
        b"",
    );
    assert!(lost.open().stream(2).is_none());
}

/// The tone `qs-sound`'s Ogg tests decode, generated for them (ATTRIBUTION.md).
const TONE: &[u8] = include_bytes!("../../../../crates/qs-sound/src/ogg/tone-stereo.ogg");

/// A standard MIDI file: piano's middle C for a quarter note at 96 ticks a quarter.
const SONG: &[u8] = &[
    b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0, 96, b'M', b'T', b'r', b'k', 0, 0, 0, 15,
    0x00, 0xC0, 0x00, 0x00, 0x90, 60, 100, 0x60, 0x80, 60, 0, 0x00, 0xFF, 0x2F, 0x00,
];

/// The first game directory's files, `data1`'s.
const DATA1: MusicPlace = MusicPlace::SearchPath(PathId::FIRST);
/// The game directory after it, a mod's or the mission pack's.
const MOD: MusicPlace = MusicPlace::SearchPath(PathId::FIRST.next());

/// Music files by name, each where it was found, and each name read, in turn.
struct Files {
    files: Vec<(&'static str, MusicPlace, &'static [u8])>,
    read: Rc<RefCell<Vec<String>>>,
}

impl MusicFiles for Files {
    fn place(&self, name: &str) -> Option<MusicPlace> {
        self.files
            .iter()
            .find(|(path, _, _)| *path == name)
            .map(|&(_, place, _)| place)
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.read.borrow_mut().push(name.to_owned());
        self.files
            .iter()
            .find(|(path, _, _)| *path == name)
            .map(|&(_, _, bytes)| bytes.to_vec())
    }
}

/// Music files by name, each where it was found.
fn music_files(files: &[(&'static str, MusicPlace, &'static [u8])]) -> Box<dyn MusicFiles> {
    logged_music_files(files).0
}

/// [`music_files`] and the names read from it.
fn logged_music_files(
    files: &[(&'static str, MusicPlace, &'static [u8])],
) -> (Box<dyn MusicFiles>, Rc<RefCell<Vec<String>>>) {
    let read = Rc::default();
    let files = Files {
        files: files.to_vec(),
        read: Rc::clone(&read),
    };
    (Box::new(files), read)
}

// spec RRE-3.5: with no CD image the host plays `music/track<NN>.ogg` from the search path,
// `NN` the track as two digits, looping; no file is "Couldn't find a cdrip", and a file that
// does not open "Couldn't handle music file", and either leaves no music
#[test]
fn a_track_with_no_cd_plays_its_ogg_file() {
    let files = music_files(&[
        ("music/track02.ogg", DATA1, TONE),
        ("music/track05.ogg", DATA1, b"not ogg"),
    ]);
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        files,
    );
    let TrackFile::Found(stream) = audio.track_file(2) else {
        panic!("track 2's file");
    };
    assert_eq!((stream.rate(), stream.channels()), (44100, 2));
    assert!(matches!(audio.track_file(3), TrackFile::Missing));
    assert!(matches!(audio.track_file(12), TrackFile::Missing));
    assert!(matches!(
        audio.track_file(5),
        TrackFile::Undecodable(name) if name == "music/track05.ogg"
    ));
    audio.play_track(2, Repeat::Loop);
    assert!(audio.music.playing());
    audio.play_track(5, Repeat::Loop);
    assert!(
        !audio.music.playing(),
        "the track before stopped, and this one does not open"
    );
    audio.play_track(258, Repeat::Loop);
    assert!(audio.music.playing(), "(byte)cl.cdtrack: 258 is track 2");
    audio.play_track(3, Repeat::Loop);
    assert!(!audio.music.playing());
}

// spec H2-18.15: Hexen II's music plays `music/<name>.ogg` looping, a name with the extension
// as it is; an extension the host does not decode, a missing or undecodable file, or an empty
// name each leave no music, the music before it stopped
#[test]
fn hexen2_plays_its_music_by_name() {
    let files = music_files(&[
        ("music/casa1.ogg", DATA1, TONE),
        ("music/casa2.ogg", DATA1, b"not ogg"),
        ("music/casa1.mp3", DATA1, TONE),
    ]);
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        files,
    );
    audio.set_bgmtype(BgmType::Midi, ExtMusic::On);
    let music = |audio: &mut Audio, name: &[u8]| {
        audio.handle(&[Event::Music(b"casa1".to_vec())], &mut NoRand);
        assert!(audio.music.playing());
        audio.handle(&[Event::Music(name.to_vec())], &mut NoRand);
        audio.music.playing()
    };
    assert!(music(&mut audio, b"casa1"));
    assert!(music(&mut audio, b"casa1.ogg"), "the extension as it is");
    for none in [&b"casa1.mp3"[..], b"casa2", b"casa3", b""] {
        assert!(
            !music(&mut audio, none),
            "{}",
            String::from_utf8_lossy(none)
        );
    }
}

/// The host's sound with `files`, under `bgmtype midi` with `bgm_extmusic` at `extmusic`,
/// after the server named the song `casa1`: which music plays.
fn casa1_from(files: &[(&'static str, MusicPlace, &'static [u8])], extmusic: ExtMusic) -> Audio {
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        music_files(files),
    );
    audio.set_bgmtype(BgmType::Midi, extmusic);
    audio.handle(&[Event::Music(b"casa1".to_vec())], &mut NoRand);
    audio
}

// spec H2-18.15: under `bgmtype midi` a song with no Ogg file plays `midi/<name>.mid`, looping,
// and a song named with a `.mid` extension, in any case, plays from `midi/` by the name as
// given; a MIDI file that does not read plays nothing
#[test]
fn hexen2_plays_its_midi_songs() {
    let audio = casa1_from(&[("midi/casa1.mid", DATA1, SONG)], ExtMusic::On);
    assert_eq!(audio.playing, Playing::Song);
    assert_eq!(audio.music.repeat(), Some(Repeat::Loop));
    // `BGM_Play` matches the extension with `q_strcasecmp` and keeps the name as it is given.
    let mut audio = casa1_from(&[("midi/casa2.MID", DATA1, SONG)], ExtMusic::On);
    assert!(!audio.music.playing(), "no casa1 anywhere");
    audio.handle(&[Event::Music(b"casa2.MID".to_vec())], &mut NoRand);
    assert!(audio.music.playing(), "BGM_Play: the handler's directory");
    let audio = casa1_from(&[("midi/casa1.mid", DATA1, b"MThd")], ExtMusic::On);
    assert!(!audio.music.playing());
    assert_eq!(audio.playing, Playing::Nothing);
}

// spec H2-18.15: of a song's Ogg and MIDI files the one from the highest search path plays, the
// Ogg file on a tie, and the install's own `music/` is below every game directory
#[test]
fn the_highest_search_path_chooses_the_song() {
    // The file not chosen does not open, so the song plays only when the other one is chosen.
    let midi_wins = |ogg: MusicPlace, midi: MusicPlace| {
        let files = [
            ("music/casa1.ogg", ogg, &b"not ogg"[..]),
            ("midi/casa1.mid", midi, SONG),
        ];
        casa1_from(&files, ExtMusic::On).music.playing()
    };
    assert!(midi_wins(DATA1, MOD), "the mod's MIDI over data1's Ogg");
    assert!(!midi_wins(MOD, DATA1), "the mod's Ogg over data1's MIDI");
    assert!(!midi_wins(DATA1, DATA1), "a tie keeps the first handler's");
    assert!(midi_wins(MusicPlace::InstallRoot, DATA1));
    let ogg_wins = |midi: MusicPlace| {
        let files = [
            ("music/casa1.ogg", DATA1, TONE),
            ("midi/casa1.mid", midi, &b"not midi"[..]),
        ];
        casa1_from(&files, ExtMusic::On).music.playing()
    };
    assert!(ogg_wins(DATA1));
    assert!(!ogg_wins(MOD));
}

// spec H2-18.15: only where each player's file is found is asked, and the chosen file alone is
// read
#[test]
fn only_the_chosen_song_file_is_read() {
    let (files, read) = logged_music_files(&[
        ("music/casa1.ogg", DATA1, TONE),
        ("midi/casa1.mid", MOD, SONG),
    ]);
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        files,
    );
    audio.set_bgmtype(BgmType::Midi, ExtMusic::On);
    audio.handle(&[Event::Music(b"casa1".to_vec())], &mut NoRand);
    assert_eq!(audio.playing, Playing::Song);
    assert_eq!(*read.borrow(), ["midi/casa1.mid"]);
}

// spec H2-27.14: `bgm_extmusic` 0, MIDI ONLY, leaves out the Ogg file but still plays the MIDI one
#[test]
fn midi_only_still_plays_midi() {
    let files = [
        ("music/casa1.ogg", MOD, TONE),
        ("midi/casa1.mid", DATA1, SONG),
    ];
    let audio = casa1_from(&files, ExtMusic::Off);
    assert_eq!(audio.playing, Playing::Song);
    let audio = casa1_from(&files[..1], ExtMusic::Off);
    assert!(!audio.music.playing());
}

// spec H2-26.10: under `bgmtype cd` a map's MIDI song does not play, and its track does
#[test]
fn bgmtype_cd_plays_no_midi() {
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        music_files(&[("midi/casa1.mid", DATA1, SONG)]),
    );
    audio.set_bgmtype(BgmType::Cd, ExtMusic::On);
    audio.handle(&[Event::Music(b"casa1".to_vec())], &mut NoRand);
    assert!(!audio.music.playing());
    assert_eq!(audio.playing, Playing::Nothing);
}

/// The host's sound with track 2's file and the song `casa1`, under `bgmtype`.
fn music_under(bgmtype: BgmType) -> Audio {
    let files = music_files(&[
        ("music/track02.ogg", DATA1, TONE),
        ("music/casa1.ogg", DATA1, TONE),
    ]);
    let mut audio = Audio::open(
        Box::new(|_: &str| None),
        SoundRules::Id,
        Device::None,
        None,
        files,
    );
    audio.set_bgmtype(bgmtype, ExtMusic::On);
    audio
}

/// The server's two music messages in `SV_SendServerinfo`'s order.
fn serverinfo_music() -> [Event; 2] {
    [
        Event::CdTrack {
            track: 2,
            loop_track: 2,
        },
        Event::Music(b"casa1".to_vec()),
    ]
}

// spec H2-26.10: `bgmtype` is compared as `q_strcasecmp` compares it, `cd` with no setting
#[test]
fn bgmtype_reads_as_uhexen2_compares_it() {
    assert_eq!(BgmType::read(None), BgmType::Cd);
    assert_eq!(BgmType::read(Some("CD")), BgmType::Cd);
    assert_eq!(BgmType::read(Some("Midi")), BgmType::Midi);
    assert_eq!(BgmType::read(Some("none")), BgmType::Neither);
    assert_eq!(BgmType::read(Some("")), BgmType::Neither);
}

// spec H2-26.10: under `cd` the song's message stops only background music, so the CD's track
// the server sent before it plays on; under `midi` the track's message stops the CD and the
// song plays; under neither, nothing plays
#[test]
fn bgmtype_chooses_the_track_or_the_song() {
    let mut cd = music_under(BgmType::Cd);
    cd.handle(&serverinfo_music(), &mut NoRand);
    assert!(cd.music.playing());
    assert_eq!(cd.playing, Playing::CdTrack);
    let mut midi = music_under(BgmType::Midi);
    midi.handle(&serverinfo_music(), &mut NoRand);
    assert_eq!(midi.playing, Playing::Song);
    midi.handle(&serverinfo_music()[..1], &mut NoRand);
    assert_eq!(midi.playing, Playing::Song, "CDAudio_Stop leaves the song");
    assert!(midi.music.playing());
    let mut neither = music_under(BgmType::Neither);
    neither.handle(&serverinfo_music(), &mut NoRand);
    assert!(!neither.music.playing());
    assert_eq!(neither.playing, Playing::Nothing);
}

// spec H2-26.10: a CD track the song's message would not stop is stopped by the track's
// message once `bgmtype` leaves `cd`, and a song by the song's once it leaves `midi`
#[test]
fn each_message_stops_only_its_own_music() {
    let mut audio = music_under(BgmType::Cd);
    audio.handle(&serverinfo_music()[..1], &mut NoRand);
    audio.set_bgmtype(BgmType::Midi, ExtMusic::On);
    audio.handle(&serverinfo_music()[1..], &mut NoRand);
    assert_eq!(
        audio.playing,
        Playing::Song,
        "BGM_PlayMIDIorMusic takes the music"
    );
    audio.set_bgmtype(BgmType::Cd, ExtMusic::On);
    audio.handle(&serverinfo_music()[1..], &mut NoRand);
    assert!(!audio.music.playing(), "BGM_Stop stops the song");
    audio.handle(&serverinfo_music()[..1], &mut NoRand);
    audio.set_bgmtype(BgmType::Neither, ExtMusic::On);
    audio.handle(&serverinfo_music()[..1], &mut NoRand);
    assert!(!audio.music.playing(), "CDAudio_Stop stops the track");
}

// spec H2-26.10: `BGM_RestartMusic` plays the song under `midi`, the track under `cd`, and
// stops both otherwise
#[test]
fn restarting_the_music_follows_bgmtype() {
    let mut audio = music_under(BgmType::Cd);
    audio.handle(&serverinfo_music(), &mut NoRand);
    audio.set_bgmtype(BgmType::Midi, ExtMusic::On);
    audio.restart_music(2, b"casa1");
    assert_eq!(audio.playing, Playing::Song);
    audio.set_bgmtype(BgmType::Cd, ExtMusic::On);
    audio.restart_music(2, b"casa1");
    assert_eq!(audio.playing, Playing::CdTrack);
    audio.set_bgmtype(BgmType::Neither, ExtMusic::On);
    audio.restart_music(2, b"casa1");
    assert!(!audio.music.playing());
    assert_eq!(audio.playing, Playing::Nothing);
}

// spec H2-27.14: `bgm_extmusic` is off only at zero, of either sign, and on for a game with no
// such setting
#[test]
fn extmusic_reads_as_c_tests_it() {
    assert_eq!(ExtMusic::read(None), ExtMusic::On);
    assert_eq!(ExtMusic::read(Some(1.0)), ExtMusic::On);
    assert_eq!(ExtMusic::read(Some(0.5)), ExtMusic::On);
    assert_eq!(ExtMusic::read(Some(0.0)), ExtMusic::Off);
    assert_eq!(ExtMusic::read(Some(-0.0)), ExtMusic::Off);
}

// spec H2-27.14: with `bgm_extmusic` off a song named with no extension and a CD track with no
// CD play no file; a song named with its extension still plays
#[test]
fn extmusic_off_plays_no_file_but_one_named_whole() {
    let mut audio = music_under(BgmType::Midi);
    audio.set_bgmtype(BgmType::Midi, ExtMusic::Off);
    audio.handle(&[Event::Music(b"casa1".to_vec())], &mut NoRand);
    assert!(!audio.music.playing(), "MIDI ONLY: no Ogg file");
    audio.handle(&[Event::Music(b"casa1.ogg".to_vec())], &mut NoRand);
    assert!(audio.music.playing(), "BGM_Play uses the name as it is");
    let mut cd = music_under(BgmType::Cd);
    cd.set_bgmtype(BgmType::Cd, ExtMusic::Off);
    cd.handle(&serverinfo_music()[..1], &mut NoRand);
    assert!(!cd.music.playing(), "no CD and no ripped track");
    cd.set_bgmtype(BgmType::Cd, ExtMusic::On);
    cd.handle(&serverinfo_music()[..1], &mut NoRand);
    assert!(cd.music.playing());
}

// spec H2-27.15: `CL_Disconnect` stops every sound, the song and the CD
#[test]
fn disconnecting_stops_the_music() {
    let mut cd = music_under(BgmType::Cd);
    cd.handle(&serverinfo_music(), &mut NoRand);
    assert!(cd.music.playing());
    cd.stop_everything();
    assert!(!cd.music.playing());
    assert_eq!(cd.playing, Playing::Nothing);
    let mut midi = music_under(BgmType::Midi);
    midi.handle(&serverinfo_music(), &mut NoRand);
    midi.stop_everything();
    assert!(!midi.music.playing());
    assert_eq!(midi.playing, Playing::Nothing);
}

// spec H2-27.10: the credits' `CDAudio_Play (12, false)` plays the track once, not looping
#[test]
fn the_credits_track_plays_once() {
    let mut audio = music_under(BgmType::Cd);
    audio.play_cd_once(2);
    assert!(audio.music.playing());
    assert_eq!(audio.playing, Playing::CdTrack);
    assert_eq!(audio.music.repeat(), Some(Repeat::Once));
    audio.play_track(2, Repeat::Loop);
    assert_eq!(audio.music.repeat(), Some(Repeat::Loop));
}

// spec H2-26.6: Hexen II's install's root `music/` is read by name with the case ignored, only
// under `music/`; Quake and QuakeWorld, and an install with no such directory, have none
#[test]
fn hexen2_reads_the_install_root_music() {
    let dir = std::env::temp_dir().join(format!("quakec-engine-root-music-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("music")).unwrap();
    std::fs::write(dir.join("music").join("Track02.ogg"), TONE).unwrap();
    let root = RootMusic::open(Game::Hexen2, &dir).unwrap();
    assert_eq!(root.read("music/track02.ogg").as_deref(), Some(TONE));
    assert_eq!(root.read("music/TRACK02.OGG").as_deref(), Some(TONE));
    assert!(root.read("music/track03.ogg").is_none());
    assert!(root.read("sound/track02.ogg").is_none());
    assert!(root.read("musictrack02.ogg").is_none());
    for other in [Game::Quake, Game::QuakeWorld] {
        assert!(RootMusic::open(other, &dir).is_none());
    }
    assert!(RootMusic::open(Game::Hexen2, &dir.join("missing")).is_none());
    std::fs::remove_dir_all(&dir).ok();
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// A RIFF WAVE file of 8-bit mono PCM at 11025 Hz, 100 samples.
fn short_wav() -> Vec<u8> {
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1_i16.to_le_bytes());
    fmt.extend_from_slice(&1_i16.to_le_bytes());
    fmt.extend_from_slice(&11025_i32.to_le_bytes());
    fmt.extend_from_slice(&11025_i32.to_le_bytes());
    fmt.extend_from_slice(&1_i16.to_le_bytes());
    fmt.extend_from_slice(&8_i16.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    for (id, data) in [(*b"fmt ", fmt), (*b"data", vec![200; 100])] {
        body.extend_from_slice(&id);
        body.extend_from_slice(&i32::try_from(data.len()).unwrap().to_le_bytes());
        body.extend_from_slice(&data);
    }
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&i32::try_from(body.len()).unwrap().to_le_bytes());
    file.extend_from_slice(&body);
    file
}

// spec CLIENT-1.10: the client's disconnect stops every sound, `S_StopAllSounds (true);`
#[test]
fn a_disconnect_stops_every_sound() {
    let mut audio = Audio::open(
        Box::new(|_: &str| Some(short_wav())),
        SoundRules::Id,
        Device::None,
        None,
        Box::new(NoMusic),
    );
    let new_map = Event::NewMap {
        level: Vec::new(),
        models: Vec::new(),
        sounds: vec!["blip.wav".to_owned()],
    };
    audio.handle(&[new_map, Event::LocalSound(1)], &mut NoRand);
    let playing = |audio: &Audio| audio.mixer.channels().iter().any(|c| c.sfx.is_some());
    assert!(playing(&audio));
    audio.handle(&[Event::StopAllSounds], &mut NoRand);
    assert!(!playing(&audio));
}

/// The sounds of a game of FTEQW's, whose file of any name is [`short_wav`].
fn fteqw_audio() -> Audio {
    Audio::open(
        Box::new(|_: &str| Some(short_wav())),
        SoundRules::Fteqw,
        Device::None,
        None,
        Box::new(NoMusic),
    )
}

const ENTITY: usize = 5;
const CHANNEL: i32 = 1;

fn blip(name: &str) -> ClientSound {
    ClientSound {
        entity: EdictNumber::new(ENTITY),
        channel: CHANNEL,
        name: name.as_bytes().to_vec(),
        place: None,
        velocity: Vec3::ZERO,
        volume: 1.0,
        attenuation: 1.0,
        rate: 1.0,
        flags: 0,
        offset: 0.0,
    }
}

// spec SND-7.8: a program changes the sound on a channel of its own entity by giving no name
#[test]
fn a_programs_sounds_are_not_the_servers() {
    let mut audio = fteqw_audio();
    let on = |audio: &Audio, entity| audio.mixer.sound_on(SoundEntity::new(entity), CHANNEL);
    audio.hear(Shower::Program, &Effect::Sound(blip("")), &mut NoRand);
    assert_eq!(on(&audio, -5), None);
    audio.hear(
        Shower::Program,
        &Effect::Sound(blip("one.wav")),
        &mut NoRand,
    );
    let one = on(&audio, -5);
    assert!(one.is_some());
    assert_eq!(on(&audio, 5), None);
    audio.hear(Shower::Server, &Effect::Sound(blip("two.wav")), &mut NoRand);
    assert!(on(&audio, 5).is_some_and(|two| Some(two) != one));
    audio.hear(Shower::Program, &Effect::ChangeSound(blip("")), &mut NoRand);
    assert_eq!(on(&audio, -5), one);
    let stop = Effect::StopSound {
        entity: EdictNumber::new(ENTITY),
        channel: CHANNEL,
    };
    audio.hear(Shower::Program, &stop, &mut NoRand);
    assert_eq!(on(&audio, -5), None);
    assert!(on(&audio, 5).is_some());
}

// A sound that the server names late has its number, and those before it that have no name none
#[test]
fn a_sound_named_late_has_its_number() {
    let mut audio = fteqw_audio();
    audio.name_sound(3, "late.wav");
    audio.name_sound(0, "none.wav");
    let named: Vec<bool> = audio.precache.iter().map(Option::is_some).collect();
    assert_eq!(named, [false, false, true]);
}

// The player hears from its eyes at its own speed, and for one frame from where a program says
#[test]
fn a_program_puts_the_ears_somewhere_for_a_frame() {
    let mut audio = fteqw_audio();
    let hearing = Hearing {
        viewer: SoundEntity::new(1),
        velocity: Vec3::new(0.0, 9.0, 0.0),
        places: &|_| None,
    };
    let eye = Listener::default();
    let own = Listener {
        velocity: hearing.velocity,
        ..eye
    };
    assert_eq!(audio.listen(eye, &hearing), own);
    let there = ProgramListener {
        seat: 0,
        entity: EdictNumber::new(1),
        origin: Vec3::splat(64.0),
        velocity: Vec3::ZERO,
        forward: Vec3::ZERO,
        right: Vec3::ZERO,
        up: Vec3::ZERO,
        reverb: 0,
    };
    audio.hear(Shower::Program, &Effect::Listener(there), &mut NoRand);
    assert_eq!(audio.listen(eye, &hearing).origin, Vec3::splat(64.0));
    assert_eq!(audio.listen(eye, &hearing), own);
}
