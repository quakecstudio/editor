// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use proptest::prelude::*;

use crate::spr::{
    SPR_GROUP, SPR_SINGLE, SPR_ST_RAND, SPR_VP_PARALLEL, SprError, SprWriteError, Sprite,
    SpriteFrame, SpriteFrameEntry, SpriteGroup,
};

fn frame(width: i32, height: i32, pixels: &[u8]) -> SpriteFrame<'_> {
    SpriteFrame {
        origin: [-(width >> 1), height >> 1],
        width,
        height,
        pixels,
    }
}

// spec SPR-3.1: the header's size is the largest frame's, groups' frames among them, the
// radius the distance to a corner of half that box, as id's s_bubble.spr holds 16 by 16 and
// 11.313708; the sync is written as an int
#[test]
fn a_made_sprite_sizes_its_header_from_its_frames() {
    let (small, wide, tall) = ([1; 4], [2; 16 * 2], [3; 2 * 16]);
    let group = SpriteGroup::timed(vec![(frame(2, 16, &tall), 0.1)]).unwrap();
    let sprite = Sprite::made(
        SPR_VP_PARALLEL,
        SPR_ST_RAND,
        vec![
            SpriteFrameEntry::Single(frame(2, 2, &small)),
            SpriteFrameEntry::Single(frame(16, 2, &wide)),
            SpriteFrameEntry::Group(group),
        ],
    )
    .unwrap();
    let header = sprite.header;
    assert_eq!((header.width, header.height, header.numframes), (16, 16, 3));
    assert_eq!(header.bounding_radius.to_bits(), 11.313_708_f32.to_bits());
    assert_eq!(header.beam_length.to_bits(), 0);
    let bytes = sprite.to_bytes().unwrap();
    assert_eq!(&bytes[32..36], &SPR_ST_RAND.to_le_bytes());
    assert_eq!(Sprite::read(&bytes).unwrap(), sprite);
}

// spec SPR-3.2: the entries follow the header in order, each its frame type, then its frame
// or its group's count, intervals and frames
#[test]
fn entries_are_laid_out_as_sprgen_writes_them() {
    let pixels = [7, 8];
    let group = SpriteGroup::timed(vec![(frame(1, 1, &pixels[..1]), 0.5)]).unwrap();
    let sprite = Sprite::made(
        SPR_VP_PARALLEL,
        0,
        vec![
            SpriteFrameEntry::Single(frame(2, 1, &pixels)),
            SpriteFrameEntry::Group(group),
        ],
    )
    .unwrap();
    let bytes = sprite.to_bytes().unwrap();
    let mut expected = SPR_SINGLE.to_le_bytes().to_vec();
    for value in [-1_i32, 0, 2, 1] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    expected.extend_from_slice(&pixels);
    expected.extend_from_slice(&SPR_GROUP.to_le_bytes());
    expected.extend_from_slice(&1_i32.to_le_bytes());
    expected.extend_from_slice(&0.5_f32.to_le_bytes());
    for value in [0_i32, 0, 1, 1] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    expected.push(7);
    assert_eq!(&bytes[36..], expected.as_slice());
}

// spec SPR-3.3: a group's intervals are the times its frames end, the running sum of each
// frame's time
#[test]
fn a_group_ends_each_frame_at_the_sum_of_the_times() {
    let pixel = [1];
    let group = SpriteGroup::timed(vec![
        (frame(1, 1, &pixel), 0.1),
        (frame(1, 1, &pixel), 0.2),
        (frame(1, 1, &pixel), 0.1),
    ])
    .unwrap();
    assert_eq!(group.frame_type, SPR_GROUP);
    assert_eq!(group.intervals, [0.1, 0.1_f32 + 0.2, 0.1_f32 + 0.2 + 0.1]);
    assert_eq!(
        SpriteGroup::timed(Vec::new()),
        Err(SprWriteError::EmptyGroup)
    );
    for time in [0.0, -1.0, f32::NAN] {
        let refused = SpriteGroup::timed(vec![(frame(1, 1, &pixel), time)]).unwrap_err();
        assert!(
            matches!(refused, SprWriteError::BadInterval { .. }),
            "{time}"
        );
    }
}

// spec SPR-3.4: the writer refuses each sprite the loader would refuse or read otherwise
#[test]
fn a_sprite_the_loader_would_refuse_is_not_written() {
    let pixels = [1, 2, 3];
    let write = |entry: SpriteFrameEntry<'_>| {
        Sprite::made(SPR_VP_PARALLEL, 0, vec![entry])
            .unwrap()
            .to_bytes()
            .unwrap_err()
    };
    assert_eq!(
        write(SpriteFrameEntry::Single(frame(2, 2, &pixels))),
        SprWriteError::FrameSize {
            width: 2,
            height: 2,
            pixels: 3
        }
    );
    assert!(matches!(
        write(SpriteFrameEntry::Single(frame(-1, -3, &pixels))),
        SprWriteError::FrameSize { .. }
    ));
    let group = |frame_type, intervals: Vec<f32>, frames| {
        SpriteFrameEntry::Group(SpriteGroup {
            frame_type,
            intervals,
            frames,
        })
    };
    let one = frame(1, 1, &pixels[..1]);
    assert_eq!(
        write(group(SPR_GROUP, Vec::new(), Vec::new())),
        SprWriteError::EmptyGroup
    );
    assert_eq!(
        write(group(SPR_GROUP, vec![0.1, 0.2], vec![one])),
        SprWriteError::IntervalCount {
            intervals: 2,
            frames: 1
        }
    );
    assert!(matches!(
        write(group(SPR_GROUP, vec![0.0], vec![one])),
        SprWriteError::BadInterval { .. }
    ));
    assert_eq!(
        write(group(SPR_SINGLE, vec![0.1], vec![one])),
        SprWriteError::GroupTypeSingle
    );
    // What the writer refuses, the reader refuses too: a zero interval.
    let mut bytes = Sprite::made(
        SPR_VP_PARALLEL,
        0,
        vec![group(SPR_GROUP, vec![0.1], vec![one])],
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    let interval = 36 + 8;
    bytes[interval..interval + 4].copy_from_slice(&0.0_f32.to_le_bytes());
    assert!(matches!(
        Sprite::read(&bytes),
        Err(SprError::BadInterval { .. })
    ));
}

/// A frame of a generated sprite: its origin, size, pixels and time.
type FrameParts = ([i32; 2], i32, i32, Vec<u8>, f32);

fn frame_parts() -> impl Strategy<Value = FrameParts> {
    (any::<[i32; 2]>(), 0..6_i32, 0..6_i32).prop_flat_map(|(origin, width, height)| {
        let size = usize::try_from(width * height).unwrap();
        (
            Just(origin),
            Just(width),
            Just(height),
            proptest::collection::vec(any::<u8>(), size),
            0.001_f32..4.0,
        )
    })
}

proptest! {
    // spec SPR-3.5: a sprite written and read again is the same sprite: its header, frames,
    // groups and intervals
    #[test]
    fn a_written_sprite_reads_back_the_same(
        sprite_type in 0..5_i32,
        sync_type in 0..2_i32,
        entries in proptest::collection::vec(
            (any::<bool>(), proptest::collection::vec(frame_parts(), 1..4)),
            1..5,
        ),
    ) {
        let entries: Vec<SpriteFrameEntry<'_>> = entries
            .iter()
            .map(|(grouped, parts)| {
                let frames: Vec<_> = parts
                    .iter()
                    .map(|(origin, width, height, pixels, time)| {
                        let frame = SpriteFrame {
                            origin: *origin,
                            width: *width,
                            height: *height,
                            pixels,
                        };
                        (frame, *time)
                    })
                    .collect();
                if *grouped {
                    SpriteFrameEntry::Group(SpriteGroup::timed(frames).unwrap())
                } else {
                    SpriteFrameEntry::Single(frames[0].0)
                }
            })
            .collect();
        let sprite = Sprite::made(sprite_type, sync_type, entries).unwrap();
        let bytes = sprite.to_bytes().unwrap();
        prop_assert_eq!(Sprite::read(&bytes).unwrap(), sprite);
    }
}
