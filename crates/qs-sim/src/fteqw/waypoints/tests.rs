// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_units::Vec3;

use super::{Journey, Nearness, Network, WaypointId};
use crate::spawn::ParseRules;

/// A file of the re-release's: three waypoints in a row, 100 apart, each with a link to the next.
struct NavSpec {
    magic: &'static [u8; 4],
    version: u32,
    /// The kinds of the two links, and the hint of the second.
    kinds: [u16; 2],
    hint: u16,
    /// Where the second link goes.
    to: u16,
    /// How many links the last waypoint has.
    last_links: u16,
    /// The link of the one entity.
    entity_link: u16,
    after: &'static [u8],
}

impl Default for NavSpec {
    fn default() -> Self {
        Self {
            magic: b"NAV2",
            version: 12,
            kinds: [0, 3],
            hint: 0,
            to: 2,
            last_links: 0,
            entity_link: 1,
            after: b"",
        }
    }
}

impl NavSpec {
    fn file(&self) -> Vec<u8> {
        let mut file = self.magic.to_vec();
        let is_quake2 = self.magic == b"NAV3";
        for number in [self.version, 3, 2, 1] {
            file.extend(number.to_le_bytes());
        }
        if is_quake2 || self.version >= 16 {
            file.extend(1.0_f32.to_le_bytes());
        }
        for node in [[0, 1, 0, 32], [0, 1, 1, 16], [0, self.last_links, 2, 8]] {
            file.extend(node.into_iter().flat_map(u16::to_le_bytes));
        }
        let floats =
            |numbers: &[f32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_le_bytes()).collect() };
        for x in [0.0, 100.0, 200.0] {
            file.extend(floats(&[x, 10.0, 0.0]));
        }
        for link in [
            [1, self.kinds[0], 0xffff],
            [self.to, self.kinds[1], self.hint],
        ] {
            file.extend(link.into_iter().flat_map(u16::to_le_bytes));
        }
        let corners = if is_quake2 && self.version >= 6 {
            12
        } else {
            9
        };
        file.extend(floats(&vec![7.0; corners]));
        file.extend(1_u32.to_le_bytes());
        file.extend(self.entity_link.to_le_bytes());
        file.extend(floats(&[0.0; 6]));
        let numbers = match (is_quake2, self.version) {
            (false, ..=13) => 0,
            (false, 14) => 8,
            _ => 4,
        };
        file.extend(vec![9; numbers]);
        file.extend(self.after);
        file
    }

    fn network(&self) -> Network {
        Network::read(&self.file(), ParseRules::Quake)
    }
}

/// The places and the flags of the way from the first waypoint of `network` to its last.
fn way(network: &Network, denied: u32) -> Option<Vec<([f32; 3], u32)>> {
    let journey = Journey {
        start: Vec3::ZERO,
        end: Vec3::new(1.0, 2.0, 3.0),
        denied,
    };
    let route = network.route(&journey, WaypointId(0), WaypointId(2))?;
    let places = route.iter().map(|place| (place.origin.get(), place.flags));
    Some(places.collect())
}

// spec FTEBI-42.1: a map in `maps` has three names for its waypoints' file, and another has one
#[test]
fn a_map_has_the_file_beside_it() {
    assert_eq!(
        Network::file_names("maps/e1m1.bsp"),
        [
            "data/e1m1.way",
            "bots/navigation/e1m1.nav",
            "maps/e1m1.bsp.way"
        ]
    );
    assert_eq!(Network::file_names("progs/box.bsp"), ["progs/box.bsp.way"]);
}

// spec FTEBI-42.3: each version of the re-releases' files gives the same network
#[test]
fn every_version_is_read() {
    let ways = Some(vec![
        ([1.0, 2.0, 3.0], 0x8000_0000),
        ([200.0, 10.0, 24.0], 8),
        ([100.0, 10.0, 24.0], 1),
        ([0.0, 10.0, 24.0], 0),
        ([0.0; 3], 0),
    ]);
    let versions = (12..=17).map(|version| (b"NAV2", version));
    for (magic, version) in versions.chain((2..=6).map(|version| (b"NAV3", version))) {
        let spec = NavSpec {
            magic,
            version,
            ..NavSpec::default()
        };
        assert_eq!(way(&spec.network(), 0), ways, "{magic:?} {version}");
        assert_eq!(way(&spec.network(), 8), None);
    }
    // The number of a flag has five bits.
    let far = NavSpec {
        kinds: [32, 33],
        ..NavSpec::default()
    };
    assert_eq!(way(&far.network(), 0).unwrap()[1].1, 2);
    assert_eq!(way(&far.network(), 0).unwrap()[2].1, 1);
}

// spec FTEBI-42.3: a damaged file, and one of another version, has no waypoints
#[test]
fn a_damaged_file_has_no_waypoints() {
    let empty = Network::default();
    let good = NavSpec::default().file();
    for length in 0..good.len() {
        assert_eq!(Network::read(&good[..length], ParseRules::Quake), empty);
    }
    for damaged in [
        NavSpec {
            after: b"x",
            ..NavSpec::default()
        },
        NavSpec {
            hint: 1,
            ..NavSpec::default()
        },
        NavSpec {
            to: 3,
            ..NavSpec::default()
        },
        NavSpec {
            last_links: 1,
            ..NavSpec::default()
        },
        NavSpec {
            entity_link: 2,
            ..NavSpec::default()
        },
        NavSpec {
            version: 11,
            ..NavSpec::default()
        },
        NavSpec {
            version: 18,
            ..NavSpec::default()
        },
        NavSpec {
            magic: b"NAV3",
            version: 7,
            ..NavSpec::default()
        },
        NavSpec {
            magic: b"NAV3",
            version: 1,
            ..NavSpec::default()
        },
    ] {
        assert_eq!(damaged.network(), empty);
    }
}

fn text(file: &[u8]) -> Network {
    Network::read(file, ParseRules::Quake)
}

// spec FTEBI-42.2: a file has no more links than it has lines for them, a line that says nothing
// is one of them, and a cost below 0 is 0
#[test]
fn a_text_has_as_many_links_as_lines() {
    let whole = text(b"3\n0 0 0 1 1\n1 5 1\n9 0 0 1 1\n2 5 2\n20 0 0 1 0\n");
    assert_eq!(way(&whole, 0).unwrap().len(), 5);
    let unended = text(b"3\n0 0 0 1 1\n1 5 1\n9 0 0 1 1\n2 5 2\n20 0 0 1 0");
    assert_eq!(way(&unended, 0), None, "the last link has no line");
    let blank = text(b"3\n0 0 0 1 2\n\n1 5 1\n9 0 0 1 1\n2 5 2\n20 0 0 1 0\n");
    assert_eq!(way(&blank, 0).unwrap().len(), 5);
    // Two waypoints whose links cost less than nothing are not gone round for ever.
    let below = text(b"3\n0 0 0 1 2\n1 -5 1\n-1 0 0\n9 0 0 1 2\n0 -5 0\n2 5 2\n20 0 0 1 0\n");
    assert_eq!(way(&below, 0).unwrap().len(), 5);
    assert_eq!(text(b""), Network::default());
    assert_eq!(text(b"-1\n0 0 0 1 0\n"), Network::default());
    assert_eq!(text(b"1\n0 0 0 1 0\n5 5 5 1 0\n").0.len(), 1);
}

// spec FTEBI-42.4: the nearest is first, one whose radius the point is in before the others
#[test]
fn the_nearest_waypoint_is_first() {
    let network = text(b"4\n30 0 0 0 0\n50 0 0 60 0\n10 0 0 0 0\n0 0 0 0 0\n");
    let sorted: Vec<_> = network
        .by_distance(Vec3::ZERO)
        .into_iter()
        .map(|(id, nearness)| (id.0, nearness))
        .collect();
    assert_eq!(
        sorted,
        [
            (1, Nearness::Within),
            (3, Nearness::Within),
            (2, Nearness::Outside),
            (0, Nearness::Outside),
        ]
    );
}
