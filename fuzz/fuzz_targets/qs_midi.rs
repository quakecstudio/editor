// SPDX-License-Identifier: GPL-3.0-or-later

//! Feeds arbitrary bytes to Hexen II's MIDI music (H2-18.16): as a whole file, and as the
//! events of one track behind a valid header, so the fuzzer reaches past the header into the
//! events the walker checks before `rustysynth` reads them. Fails on a panic, and on a read
//! that does not fill the room it was given, since a song that opens never ends.

#![no_main]

use libfuzzer_sys::fuzz_target;
use qs_sound::{MidiStream, MusicStream, Read};

/// A format 0 header of one track at 96 ticks a quarter note, then the track's tag.
const HEADER: &[u8] = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk";

fn play(bytes: &[u8]) {
    let Ok(mut stream) = MidiStream::new(bytes) else {
        return;
    };
    let mut buffer = [0_i16; 512];
    for round in 0..2 {
        for _ in 0..16 {
            assert_eq!(stream.read(&mut buffer), Read::Samples(buffer.len()));
        }
        if round == 0 {
            assert!(stream.rewind());
        }
    }
}

fuzz_target!(|data: &[u8]| {
    play(data);
    let Ok(length) = u32::try_from(data.len()) else {
        return;
    };
    let mut file = HEADER.to_vec();
    file.extend_from_slice(&length.to_be_bytes());
    file.extend_from_slice(data);
    play(&file);
});
