// SPDX-License-Identifier: GPL-3.0-or-later

//! Maps compiled for Hexen II (H2-31): `qs-map-bsp` in both dialects writes Hexen II's models
//! and its five clipping hulls, which `qs-sim` reads as Hexen II's engine does.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_map_bsp::{Compiler, Dialect, Hexen2Hulls};
use qs_map_light::{Light, Sampling};
use qs_map_vis::{Mode, Vis};
use qs_sim::collision::HullSet;
use qs_units::{DBounds, DVec3, Vec3};

/// `CONTENTS_SOLID` (BSP-10.2).
const SOLID: i32 = -2;
/// The room's half width; its floor is at `-ROOM`.
const ROOM: f32 = 512.0;
/// The pillar's half width, floor to ceiling at the room's middle.
const PILLAR: f32 = 64.0;
/// Each clipping hull's number and the `maxs` of the box qbsp grows a brush by, `hull_size_mp`
/// (H2-31.2): the creature's box turned about, so a wall's face moves out by `maxs`.
const HULLS: [(usize, [f32; 3]); 5] = [
    (1, [16.0, 16.0, 24.0]),
    (2, [24.0, 24.0, 20.0]),
    (3, [16.0, 16.0, 12.0]),
    (4, [8.0, 8.0, 8.0]),
    (5, [28.0, 28.0, 40.0]),
];
/// The same of `hull_size_h2`, `-oldhullsize`'s table (H2-31.2).
const ORIGINAL_HULLS: [(usize, [f32; 3]); 5] = [
    (1, [16.0, 16.0, 24.0]),
    (2, [24.0, 24.0, 20.0]),
    (3, [16.0, 16.0, 12.0]),
    (4, [40.0, 40.0, 42.0]),
    (5, [48.0, 48.0, 50.0]),
];

fn rock() -> Surface {
    Surface {
        texture: b"rock".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0, 0.0],
            rotate: 0.0,
            scale: [1.0, 1.0],
        },
    }
}

/// A sealed room with a pillar at its middle and a `func_wall` in its corner.
fn room() -> Vec<u8> {
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"-300 -300 -400\"\n}\n\
          {\n\"classname\" \"func_wall\"\n}\n\
          {\n\"classname\" \"light\"\n\"origin\" \"-300 -300 -300\"\n}\n",
    )
    .unwrap();
    let (lo, hi, t) = (-f64::from(ROOM), f64::from(ROOM), 16.0);
    let pillar = f64::from(PILLAR);
    let walls = [
        ([lo - t, lo - t, lo - t], [hi + t, hi + t, lo]),
        ([lo - t, lo - t, hi], [hi + t, hi + t, hi + t]),
        ([lo - t, lo - t, lo], [lo, hi + t, hi]),
        ([hi, lo - t, lo], [hi + t, hi + t, hi]),
        ([lo, lo - t, lo], [hi, lo, hi]),
        ([lo, hi, lo], [hi, hi + t, hi]),
        ([-pillar, -pillar, lo], [pillar, pillar, hi]),
    ];
    for (min, max) in walls {
        let brush = Brush::cuboid(
            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
            &rock(),
        )
        .unwrap();
        file.entities[0].items.push(Item::Brush(brush));
    }
    let wall = Brush::cuboid(
        DBounds::new(
            DVec3::new(400.0, 400.0, lo),
            DVec3::new(448.0, 448.0, lo + 64.0),
        ),
        &rock(),
    )
    .unwrap();
    file.entities[2].items.push(Item::Brush(wall));
    file.to_bytes()
}

// spec H2-31.1: a map compiled for Hexen II, in either dialect, is read only as Hexen II's,
// each model with five clipping hulls and none in slots 6 and 7
// spec H2-31.2: each clipping hull is solid where Hexen II's box for it reaches from a wall
// and from the floor, and not beyond, by the mission pack's table unless the original game's
// is chosen
#[test]
fn a_map_compiled_for_hexen2_has_its_hulls() {
    let text = room();
    let cases = [
        (Dialect::Id, None, HULLS),
        (Dialect::Extended, None, HULLS),
        (Dialect::Id, Some(Hexen2Hulls::Original), ORIGINAL_HULLS),
        (
            Dialect::Extended,
            Some(Hexen2Hulls::Original),
            ORIGINAL_HULLS,
        ),
        (Dialect::Id, Some(Hexen2Hulls::MissionPack), HULLS),
    ];
    for (dialect, table, sizes) in cases {
        let compiler = Compiler::default()
            .with_dialect(dialect)
            .for_game(BspFormat::Hexen2);
        let compiled = table
            .map_or(compiler, |table| compiler.with_hexen2_hulls(table))
            .compile(&text, None)
            .unwrap();
        assert!(
            Bsp::read_format(&compiled.bsp, BspLoader::default(), BspFormat::Quake, &[]).is_err(),
            "{dialect:?}: not a Quake map"
        );
        let bsp =
            Bsp::read_format(&compiled.bsp, BspLoader::default(), BspFormat::Hexen2, &[]).unwrap();
        assert_eq!(bsp.models.len(), 2, "{dialect:?}");
        for model in &bsp.models {
            assert_eq!(model.headnode[6..], [0, 0], "{dialect:?}");
        }
        let hulls = HullSet::new(&bsp);
        let heads = bsp.models[0].headnode;
        let (lo, pillar) = (-ROOM, PILLAR);
        for (number, maxs) in sizes {
            let hull = hulls.hull(number, &heads);
            let contents = |p: [f32; 3]| hull.point_contents(heads[number], Vec3::from(p)).unwrap();
            for gap in [
                4.0, 10.0, 14.0, 18.0, 22.0, 26.0, 30.0, 36.0, 38.0, 44.0, 46.0, 52.0, 54.0,
            ] {
                let solid = gap < maxs[0];
                let beside = contents([pillar + gap, 0.0, 0.0]) == SOLID;
                assert_eq!(
                    beside, solid,
                    "{dialect:?} {table:?} hull {number} {gap} from the pillar"
                );
                let solid = gap < maxs[2];
                let above = contents([-300.0, -300.0, lo + gap]) == SOLID;
                assert_eq!(
                    above, solid,
                    "{dialect:?} {table:?} hull {number} {gap} above the floor"
                );
            }
        }
    }
}

// spec H2-31.1: a Quake map keeps Quake's models, read only as Quake's
#[test]
fn a_map_compiled_for_quake_is_not_hexen2s() {
    let compiled = Compiler::default().compile(&room(), None).unwrap();
    let quake = Bsp::read_format(&compiled.bsp, BspLoader::default(), BspFormat::Quake, &[]);
    assert_eq!(quake.unwrap().models[0].headnode[3..], [0; 5]);
}

// spec H2-31.3: vis and light read a map compiled for Hexen II as Hexen II's and write it back
// so, with its visibility and its lightmaps; read as Quake's, it is refused
#[test]
fn vis_and_light_keep_a_hexen2_map_hexen2s() {
    let compiled = Compiler::default()
        .for_game(BspFormat::Hexen2)
        .compile(&room(), None)
        .unwrap();
    let portals = String::from_utf8(compiled.portal_file.unwrap()).unwrap();
    assert!(
        Vis::new(Mode::default())
            .run(&compiled.bsp, &portals)
            .is_err()
    );
    assert!(Light::new(Sampling::Fast).run(&compiled.bsp).is_err());
    let seen = Vis::new(Mode::default())
        .for_game(BspFormat::Hexen2)
        .run(&compiled.bsp, &portals)
        .unwrap();
    let lit = Light::new(Sampling::Fast)
        .for_game(BspFormat::Hexen2)
        .run(&seen)
        .unwrap();
    let bsp = Bsp::read_format(&lit.bsp, BspLoader::default(), BspFormat::Hexen2, &[]).unwrap();
    assert!(!bsp.visibility.is_empty());
    assert!(bsp.lighting.iter().any(|&sample| sample > 0));
    assert_eq!(bsp.models.len(), 2);
    assert!(
        Bsp::read_format(&lit.bsp, BspLoader::default(), BspFormat::Quake, &[]).is_err(),
        "still not a Quake map"
    );
}
