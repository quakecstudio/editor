// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use proptest::prelude::*;

use super::{Channels, Recording, RecordingError, Samples};
use crate::fixtures::{ChunkSpec, WavSpec, chunk, cue, fmt, list};

/// The file whose format chunk is `format` and whose samples are the bytes `data`.
fn file(format: ChunkSpec, data: &[u8]) -> Vec<u8> {
    WavSpec {
        chunks: vec![format, chunk(*b"data", data)],
        ..WavSpec::default()
    }
    .build()
}

/// The samples of the file of `format` and `data`.
fn samples(format: ChunkSpec, data: &[u8]) -> Samples {
    Recording::read(&file(format, data)).unwrap().samples
}

// spec WAV-4.3: a byte's silence is 128.
#[test]
fn bytes_are_read_around_their_silence() {
    let read = Recording::read(&WavSpec::default().build()).unwrap();
    assert_eq!(read.samples, Samples::Eight(vec![0, 32, 127, -128, -32]));
    assert_eq!((read.rate, read.channels), (11025, Channels::One));
    assert_eq!(read.loopstart, None);
}

// spec WAV-4.2: two channels take turns.
#[test]
fn a_file_has_one_channel_or_two() {
    let read = Recording::read(&file(fmt(1, 2, 8000, 16), &[1, 0, 2, 0, 3, 0, 4, 0, 5, 0]));
    let read = read.unwrap();
    assert_eq!(read.channels, Channels::Two);
    // The last moment has no right sample.
    assert_eq!(read.samples, Samples::Sixteen(vec![1, 2, 3, 4]));
    for channels in [0, 3] {
        assert_eq!(
            Recording::read(&file(fmt(1, channels, 8000, 16), &[0; 4])),
            Err(RecordingError::Channels)
        );
    }
    for rate in [0, -1] {
        assert_eq!(
            Recording::read(&file(fmt(1, 1, rate, 16), &[0; 4])),
            Err(RecordingError::Rate(rate))
        );
    }
}

// spec WAV-4.3: the two highest bytes of a wide sample are kept.
#[test]
fn wide_samples_keep_their_highest_bytes() {
    let of = |bits, data: &[u8]| samples(fmt(1, 1, 8000, bits), data);
    assert_eq!(of(12, &[0x34, 0x12]), Samples::Sixteen(vec![0x1234]));
    assert_eq!(of(24, &[9, 0x34, 0x12]), Samples::Sixteen(vec![0x1234]));
    assert_eq!(of(20, &[9, 0x34, 0x12]), Samples::Sixteen(vec![0x1234]));
    assert_eq!(of(32, &[9, 9, 0xff, 0xff]), Samples::Sixteen(vec![-1]));
}

// spec WAV-4.3: floating-point samples are held inside 16 bits.
#[test]
fn floating_point_samples_become_whole_ones() {
    let mut data = Vec::new();
    for sample in [0.5_f32, -1.0, 4.0, -4.0] {
        data.extend_from_slice(&sample.to_le_bytes());
    }
    assert_eq!(
        samples(fmt(3, 1, 8000, 32), &data),
        Samples::Sixteen(vec![16383, -32767, i16::MAX, i16::MIN])
    );
    assert_eq!(
        samples(fmt(3, 1, 8000, 64), &0.5_f64.to_le_bytes()),
        Samples::Sixteen(vec![16383])
    );
}

// spec WAV-4.3: any other pair is an error.
#[test]
fn other_formats_are_refused() {
    let refused = |format, bits| Recording::read(&file(fmt(format, 1, 8000, bits), &[0; 8]));
    for (format, bits) in [(1, 4), (1, 40), (3, 16), (3, 8)] {
        assert_eq!(
            refused(format, bits),
            Err(RecordingError::Width(u16::try_from(bits).unwrap()))
        );
    }
    assert_eq!(refused(1, 0), Err(RecordingError::Width(0)));
    assert_eq!(refused(6, 8), Err(RecordingError::Format(6)));
}

// spec WAV-4.3: what FTE says of a file that it does not play
#[test]
fn an_error_says_what_is_wrong() {
    for (error, text) in [
        (RecordingError::MissingRiff, "Missing RIFF/WAVE chunks"),
        (RecordingError::MissingFmt, "Missing/truncated fmt chunk"),
        (RecordingError::MissingData, "Missing data chunk"),
        (
            RecordingError::Channels,
            "has an unsupported quantity of channels.",
        ),
        (
            RecordingError::Width(4),
            "has an unsupported width (4 bits).",
        ),
        (
            RecordingError::Format(17),
            "has an unsupported format (0x11).",
        ),
        (RecordingError::Rate(-1), "has a bad sample rate (-1)."),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

/// An extensible format chunk of 16 bits whose subformat is `subformat`.
fn extensible(size: i16, subformat: [u8; 16]) -> ChunkSpec {
    let mut format = fmt(-2, 1, 8000, 16);
    format.data.extend_from_slice(&size.to_le_bytes());
    format.data.extend_from_slice(&[0; 6]);
    format.data.extend_from_slice(&subformat);
    format
}

// spec WAV-4.4: the subformat says what the samples are.
#[test]
fn an_extension_names_the_format() {
    let whole = *b"\x01\x00\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71";
    assert_eq!(
        samples(extensible(22, whole), &[7, 0]),
        Samples::Sixteen(vec![7])
    );
    let refused = Err(RecordingError::Format(0xfffe));
    assert_eq!(
        Recording::read(&file(extensible(21, whole), &[7, 0])),
        refused
    );
    let mut other = whole;
    other[15] = 0;
    assert_eq!(
        Recording::read(&file(extensible(22, other), &[7, 0])),
        refused
    );
    let mut law = whole;
    law[0] = 6;
    assert_eq!(
        Recording::read(&file(extensible(22, law), &[7, 0])),
        refused
    );
}

// spec WAV-4.5: the loop's start and length.
#[test]
fn a_file_says_where_it_loops() {
    let read = |chunks| Recording::read(&WavSpec::before_data(chunks).build()).unwrap();
    let count = |read: &Recording| match &read.samples {
        Samples::Eight(samples) => samples.len(),
        Samples::Sixteen(samples) => samples.len(),
    };
    let plain = read(vec![cue(3)]);
    assert_eq!((plain.loopstart, count(&plain)), (Some(3), 5));
    let short = read(vec![cue(1), list(2, *b"mark")]);
    assert_eq!((short.loopstart, count(&short)), (Some(1), 3));
    let long = read(vec![cue(1), list(20, *b"mark")]);
    assert_eq!((long.loopstart, count(&long)), (Some(1), 5));
    // No sample before the loop's end is no end.
    let empty = read(vec![cue(0), list(0, *b"mark")]);
    assert_eq!((empty.loopstart, count(&empty)), (Some(0), 5));
    let unmarked = read(vec![cue(1), list(2, *b"rgn ")]);
    assert_eq!(count(&unmarked), 5);
    assert_eq!(read(vec![cue(9)]).loopstart, Some(5));
    assert_eq!(read(vec![cue(-1)]).loopstart, None);
    assert_eq!(read(vec![chunk(*b"cue ", &[0; 27])]).loopstart, None);
}

// spec WAV-4.1: a chunk is no longer than the rest of the file.
#[test]
fn a_file_that_was_cut_plays_what_it_has() {
    let mut spec = WavSpec::default();
    spec.chunks.last_mut().unwrap().len = Some(500);
    let mut bytes = spec.build();
    // The byte that fills the chunk up.
    bytes.pop();
    let read = Recording::read(&bytes).unwrap();
    assert_eq!(read.samples, Samples::Eight(vec![0, 32, 127, -128, -32]));
    assert_eq!(Recording::read(b"RIFF"), Err(RecordingError::MissingRiff));
    let mut spec = WavSpec::default();
    spec.chunks.remove(0);
    assert_eq!(
        Recording::read(&spec.build()),
        Err(RecordingError::MissingFmt)
    );
    let mut spec = WavSpec::default();
    spec.chunks.pop();
    assert_eq!(
        Recording::read(&spec.build()),
        Err(RecordingError::MissingData)
    );
}

proptest! {
    // spec WAV-4.1: no bytes make the reader fail otherwise than with an error.
    #[test]
    fn any_bytes_are_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        let mut file = WavSpec::default().build();
        for (at, byte) in bytes.iter().enumerate() {
            if at % 3 == 0 && let Some(old) = file.get_mut(at) {
                *old = *byte;
            }
        }
        drop(Recording::read(&file));
        drop(Recording::read(&bytes));
    }
}
