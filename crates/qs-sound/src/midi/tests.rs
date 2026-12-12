// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are the file's"
)]

use super::*;
use crate::{Mixer, MixerSpec, Music, Repeat};

/// A standard MIDI file of format `format` whose tracks hold `tracks`' events, each track
/// ended by an end-of-track event, at 96 ticks a quarter note.
struct SongSpec<'a> {
    format: u16,
    tracks: &'a [&'a [u8]],
}

/// Piano, then middle C struck and let go a quarter note, half a second at 120 beats a
/// minute, later.
const MIDDLE_C: &[u8] = &[0x00, 0xC0, 0x00, 0x00, 0x90, 60, 100, 0x60, 0x80, 60, 0];

impl Default for SongSpec<'_> {
    fn default() -> Self {
        Self {
            format: 0,
            tracks: &[MIDDLE_C],
        }
    }
}

impl SongSpec<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut file = b"MThd".to_vec();
        file.extend_from_slice(&6_u32.to_be_bytes());
        file.extend_from_slice(&self.format.to_be_bytes());
        file.extend_from_slice(&u16::try_from(self.tracks.len()).unwrap().to_be_bytes());
        file.extend_from_slice(&96_u16.to_be_bytes());
        for events in self.tracks {
            let mut track = events.to_vec();
            track.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
            file.extend_from_slice(b"MTrk");
            file.extend_from_slice(&u32::try_from(track.len()).unwrap().to_be_bytes());
            file.extend_from_slice(&track);
        }
        file
    }
}

/// Every frame of `stream` to its end, a block of 1024 frames at a time.
fn render_all(stream: &mut MidiStream) -> Vec<i16> {
    let mut all = Vec::new();
    let mut block = [0_i16; 2048];
    loop {
        match stream.read(&mut block) {
            Read::Samples(n) => all.extend_from_slice(&block[..n]),
            Read::End => return all,
            Read::Failed(code) => panic!("read failed: {code}"),
        }
    }
}

// spec H2-18.16: the host bundles GeneralUser GS, which the synthesizer reads
#[test]
fn the_bundled_soundfont_reads() {
    let font = SOUND_FONT.as_ref().unwrap();
    assert!(font.get_info().get_bank_name().contains("GeneralUser GS"));
    assert!(
        font.get_presets().len() >= 128,
        "every General MIDI program"
    );
}

// spec H2-18.16: a song renders at 44100 Hz in stereo until its last event, and rewound plays
// the same frames again, which the music's loop does at its end
#[test]
fn a_song_renders_and_plays_again_from_its_start() {
    let mut stream = MidiStream::new(&SongSpec::default().bytes()).unwrap();
    assert_eq!((stream.rate(), stream.channels()), (44100, 2));
    let first = render_all(&mut stream);
    let frames = first.len() / 2;
    // The note off is at half a second, and the read that passes it fills its 1024 frames.
    assert!((22050..22050 + 1024).contains(&frames), "{frames} frames");
    assert!(
        first.iter().any(|&s| s.unsigned_abs() > 1000),
        "the note sounds"
    );
    assert_eq!(stream.read(&mut [0; 64]), Read::End);
    assert!(stream.rewind());
    assert_eq!(render_all(&mut stream), first);
}

// spec H2-18.16: the music loops a song: three quarters of a second of raw samples at 11025 Hz
// hold more than the half-second song, which plays again to fill them
#[test]
fn a_song_loops_in_the_music() {
    let mut mixer = Mixer::new(MixerSpec {
        speed: 11025,
        ..MixerSpec::default()
    });
    let mut music = Music::new();
    let stream = MidiStream::new(&SongSpec::default().bytes()).unwrap();
    music.play(&mut mixer, Box::new(stream), Repeat::Loop);
    assert!(music.update(&mut mixer, 1.0).is_empty());
    assert_eq!(mixer.raw_room(), 0, "looped to fill the buffer");
    assert!(music.playing());
}

// spec H2-18.16: a song's status carries over to the events after it that leave it out
#[test]
fn running_status_reads() {
    let running: &[u8] = &[0x00, 0x90, 60, 100, 0x00, 64, 100, 0x60, 60, 0, 0x00, 64, 0];
    let mut stream = MidiStream::new(
        &SongSpec {
            tracks: &[running],
            ..SongSpec::default()
        }
        .bytes(),
    )
    .unwrap();
    assert!(render_all(&mut stream).iter().any(|&s| s != 0));
}

/// What `bytes` is refused with.
fn refused(bytes: &[u8]) -> MidiError {
    match MidiStream::new(bytes) {
        Ok(_) => panic!("{bytes:02x?} played"),
        Err(error) => error,
    }
}

// spec H2-18.16: a file that is not a standard MIDI file, or whose events run past its end,
// is refused with an error before the synthesizer reads it
#[test]
fn a_malformed_file_is_refused() {
    let mut song = SongSpec::default().bytes();
    let malformed = |bytes: &[u8]| match refused(bytes) {
        MidiError::Malformed(malformed) => malformed,
        other => panic!("{other}"),
    };
    assert_eq!(malformed(b""), Malformed::Truncated);
    assert_eq!(malformed(&song[..song.len() - 1]), Malformed::Truncated);
    assert_eq!(
        malformed(b"RIFF\0\0\0\x06\0\0\0\x01\0\x60"),
        Malformed::Header
    );
    let mut long_header = song.clone();
    long_header[7] = 7;
    assert_eq!(malformed(&long_header), Malformed::Header);
    let mut not_a_track = song.clone();
    not_a_track[14..18].copy_from_slice(b"MTrq");
    assert_eq!(malformed(&not_a_track), Malformed::Track);
    song[18..22].copy_from_slice(&(-1_i32).to_be_bytes());
    assert_eq!(malformed(&song), Malformed::TrackLength);
    let five_bytes: &[u8] = &[0x81, 0x81, 0x81, 0x81, 0x00, 0x90, 60, 100];
    let tracks = [five_bytes];
    let spec = SongSpec {
        tracks: &tracks,
        ..SongSpec::default()
    };
    assert_eq!(malformed(&spec.bytes()), Malformed::Number);
    // Nine of the longest delta, 2^28 - 1 ticks each, pass 2^31 - 1.
    let longest: Vec<u8> = (0..9)
        .flat_map(|_| [0xFF, 0xFF, 0xFF, 0x7F, 0x90, 60, 100])
        .collect();
    let tracks = [&longest[..]];
    let spec = SongSpec {
        tracks: &tracks,
        ..SongSpec::default()
    };
    assert_eq!(malformed(&spec.bytes()), Malformed::Ticks);
    let sysex_past_the_end: &[u8] = &[0x00, 0xF0, 0xFF, 0xFF, 0xFF, 0x7F];
    let tracks = [sysex_past_the_end];
    let spec = SongSpec {
        tracks: &tracks,
        ..SongSpec::default()
    };
    assert_eq!(malformed(&spec.bytes()), Malformed::Truncated);
}

// spec H2-18.16: a file of the shape whose contents the synthesizer refuses, a format 2 file
// or a tempo of other than three bytes, is refused with its error
#[test]
fn a_file_the_synthesizer_refuses_is_refused() {
    let format_two = SongSpec {
        format: 2,
        ..SongSpec::default()
    };
    assert!(matches!(refused(&format_two.bytes()), MidiError::File(_)));
    let short_tempo: &[u8] = &[0x00, 0xFF, 0x51, 0x02, 0x07, 0xA1];
    let tracks = [short_tempo];
    let spec = SongSpec {
        tracks: &tracks,
        ..SongSpec::default()
    };
    let error = refused(&spec.bytes());
    assert!(matches!(error, MidiError::File(_)), "{error}");
    assert!(error.to_string().starts_with("not a MIDI file"));
}
