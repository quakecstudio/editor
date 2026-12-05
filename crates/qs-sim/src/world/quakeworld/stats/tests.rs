// SPDX-License-Identifier: GPL-3.0-or-later

use super::{FrameStats, STATFRAMES};

// spec QW-23.1: the packets read are latched every hundred frames, and counting starts again
#[test]
fn the_counts_latch_every_hundred_frames() {
    let mut stats = FrameStats::default();
    for frame in 1..=STATFRAMES {
        let start = stats.begin_frame();
        stats.count_packet();
        stats.count_packet();
        stats.end_frame(start);
        if frame < STATFRAMES {
            assert_eq!(stats.latched_packets, 0);
        }
    }
    assert_eq!(stats.latched_packets, 2 * STATFRAMES);
    let start = stats.begin_frame();
    stats.count_packet();
    stats.end_frame(start);
    assert_eq!(stats.latched_packets, 2 * STATFRAMES);
    assert_eq!(stats.packets, 1);
    assert_eq!(stats.count, 1);
}
