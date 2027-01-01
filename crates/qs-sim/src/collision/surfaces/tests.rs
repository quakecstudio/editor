// SPDX-License-Identifier: GPL-3.0-or-later

//! The faces of a brush model, for what FTE's dedicated server does not load and the vectors of
//! `docs/spec/vectors/fte-server/surfaces.qc` so do not show.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test, and the numbers are small"
)]

use qs_bsp::{BSP_MAXLIGHTMAPS, Face, MipLevels};

use super::*;
use crate::fixtures::{MapSpec, bsp, plane};

/// A texture of the file.
#[derive(Clone, Copy)]
pub(crate) struct Painted {
    pub(crate) name: &'static [u8],
    pub(crate) size: [u32; 2],
    pub(crate) shift: u32,
}

impl Default for Painted {
    fn default() -> Self {
        Self {
            name: b"stone",
            size: [64, 32],
            shift: 0,
        }
    }
}

/// A square of 64 on the floor, whose texture is number `miptex` of `textures`.
pub(crate) struct Floor<'a> {
    pub(crate) textures: &'a [Option<Painted>],
    pub(crate) miptex: i32,
    pub(crate) flags: i32,
    pub(crate) version: BspVersion,
}

impl Default for Floor<'_> {
    fn default() -> Self {
        Self {
            textures: &[],
            miptex: 0,
            flags: 0,
            version: BspVersion::Bsp29,
        }
    }
}

impl Floor<'_> {
    fn surfaces(&self) -> Surfaces {
        let bsp = self.bsp();
        Surfaces::new(&Arc::new(Shape::new(&bsp)), &bsp.models[0])
    }

    /// The map itself.
    pub(crate) fn bsp(&self) -> Bsp<'static> {
        let mut bsp = bsp(&MapSpec::default());
        bsp.version = self.version;
        bsp.vertexes = vec![
            [0.0, 0.0, 0.0],
            [0.0, 64.0, 0.0],
            [64.0, 64.0, 0.0],
            [64.0, 0.0, 0.0],
        ];
        bsp.edges = vec![[0, 0], [0, 1], [1, 2], [2, 3], [3, 0]];
        bsp.surfedges = vec![1, 2, 3, 4];
        bsp.texinfo = vec![Texinfo {
            vecs: [[1.0, 0.0, 0.0, 0.0], [0.0, -1.0, 0.0, 0.0]],
            miptex: self.miptex,
            texture: None,
            flags: self.flags,
            mipadjust: 0,
        }];
        bsp.faces = vec![Face {
            planenum: 0,
            side: 0,
            firstedge: 0,
            numedges: 4,
            texinfo: 0,
            styles: [0; BSP_MAXLIGHTMAPS],
            lightofs: -1,
            texturemins: [0, -64],
            extents: [64, 64],
            flags: 0,
            lightmap_size: [5, 5],
        }];
        bsp.textures = (self.textures.iter())
            .map(|painted| {
                painted.map(|painted| Texture {
                    name: painted.name.to_vec(),
                    width: painted.size[0],
                    height: painted.size[1],
                    offsets: [0; 4],
                    pixels: b"",
                    sky: false,
                    palette: None,
                    animation: None,
                    shift: painted.shift,
                    levels: MipLevels::Four,
                })
            })
            .collect();
        bsp.models[0].numfaces = 1;
        bsp
    }

    fn name(&self) -> String {
        let surfaces = self.surfaces();
        let surface = surfaces.surface(0).unwrap();
        String::from_utf8_lossy(surfaces.texture_of(surface).unwrap()).into_owned()
    }

    /// The place in the texture of the corner that is 64 along each side.
    fn far_corner(&self) -> [f32; 3] {
        let surfaces = self.surfaces();
        let surface = surfaces.surface(0).unwrap();
        let place = surfaces.attribute(surface, 2, Attribute::Texture);
        place.unwrap().get()
    }
}

// spec FTEBI-20.3: a place in the texture counts its whole width as 1
#[test]
fn a_place_in_the_texture_is_a_part_of_its_size() {
    let textures = [Some(Painted::default())];
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    assert_eq!(floor.far_corner(), [1.0, -2.0, 0.0]);
    let textures = [Some(Painted {
        shift: 1,
        ..Painted::default()
    })];
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    assert_eq!(floor.far_corner(), [0.5, -1.0, 0.0]);
    let textures = [Some(Painted {
        size: [0, 0],
        ..Painted::default()
    })];
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    assert_eq!(floor.far_corner(), [64.0, -64.0, 0.0]);
}

// spec FTEBI-20.9: the texture of a face, and one that the file does not have
#[test]
fn a_missing_texture_has_a_name_and_a_size() {
    assert_eq!(Floor::default().name(), "unnamed0");
    assert_eq!(Floor::default().far_corner(), [4.0, -4.0, 0.0]);
    let blank = Painted {
        name: b"",
        ..Painted::default()
    };
    let textures = [None, Some(blank), Some(Painted::default())];
    let named = |miptex| {
        let textures = &textures;
        Floor {
            textures,
            miptex,
            ..Floor::default()
        }
        .name()
    };
    assert_eq!([0, 1, 2].map(named), ["unnamed0", "unnamed1", "stone"]);
    // A number past the last starts again from the first.
    assert_eq!(named(5), "stone");
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    let surfaces = floor.surfaces();
    assert_eq!(surfaces.texture(2), Some(&b"stone"[..]));
    assert_eq!(surfaces.texture(3), None);
}

// spec FTEBI-20.9: a liquid with light says so
#[test]
fn a_lit_liquid_says_so() {
    let named = |name, flags, version| {
        let textures = [Some(Painted {
            name,
            ..Painted::default()
        })];
        Floor {
            textures: &textures,
            flags,
            version,
            ..Floor::default()
        }
        .name()
    };
    assert_eq!(named(b"*lava", 0, BspVersion::Bsp29), "*lava#LIT");
    assert_eq!(named(b"*lava", BSP_TEX_SPECIAL, BspVersion::Bsp29), "*lava");
    assert_eq!(named(b"*la#va", 0, BspVersion::Bsp29), "*la#va");
    assert_eq!(named(b"!lava", 0, BspVersion::Bsp29), "!lava");
    assert_eq!(named(b"!lava", 0, BspVersion::Valve), "!lava#LIT");
    assert_eq!(named(b"stone", 0, BspVersion::Valve), "stone");
}

// spec FTEBI-20.4: a point goes away from the plane for Quake's map and onto it for Half-Life's
#[test]
fn a_point_goes_onto_a_face_of_half_lifes() {
    let onto = |version, point: [f32; 3]| {
        let floor = Floor {
            version,
            ..Floor::default()
        };
        let surfaces = floor.surfaces();
        let surface = surfaces.surface(0).unwrap();
        surfaces.onto(surface, Vec3::from(point)).get()
    };
    let above = [16.0, 32.0, 10.0];
    assert_eq!(onto(BspVersion::Bsp29, above), [16.0, 32.0, 20.0]);
    assert_eq!(onto(BspVersion::Valve, above), [16.0, 32.0, 0.0]);
    let past = [80.0, 32.0, 10.0];
    assert_eq!(onto(BspVersion::Bsp29, past), [64.0, 32.0, 20.0]);
    assert_eq!(onto(BspVersion::Valve, past), [64.0, 32.0, 0.0]);
    // A point in the second triangle of the fan is as near as one in the first.
    assert_eq!(
        onto(BspVersion::Valve, [48.0, 16.0, -5.0]),
        [48.0, 16.0, 0.0]
    );
}

/// The faces of a map of `version` whose floors of 64 are at each of `heights`.
fn floors(version: BspVersion, heights: &[f32]) -> Surfaces {
    let floor = Floor {
        version,
        ..Floor::default()
    };
    let mut bsp = floor.bsp();
    let square = bsp.vertexes.clone();
    (bsp.vertexes, bsp.edges) = (Vec::new(), vec![[0, 0]]);
    (bsp.surfedges, bsp.planes) = (Vec::new(), Vec::new());
    let face = bsp.faces.remove(0);
    for (number, &height) in heights.iter().enumerate() {
        let first = bsp.vertexes.len();
        bsp.planes.push(plane([0.0, 0.0, 1.0], height, 2));
        bsp.vertexes
            .extend(square.iter().map(|&[x, y, _]| [x, y, height]));
        for corner in 0..square.len() {
            let next = (corner + 1) % square.len();
            bsp.surfedges.push(i32::try_from(bsp.edges.len()).unwrap());
            bsp.edges
                .push([corner, next].map(|n| u32::try_from(first + n).unwrap()));
        }
        bsp.faces.push(Face {
            planenum: number,
            firstedge: first,
            ..face
        });
    }
    bsp.models[0].numfaces = heights.len();
    Surfaces::new(&Arc::new(Shape::new(&bsp)), &bsp.models[0])
}

// spec FTEBI-20.5: the nearest face, and the first of two that are as near
#[test]
fn the_nearest_face_is_found() {
    for version in [BspVersion::Bsp29, BspVersion::Valve] {
        for (heights, z, expected) in [
            (&[100.0, 101.0, 102.0][..], 100.75, 1),
            (&[102.0, 101.0, 100.0], 100.25, 2),
            (&[100.0, 104.0], 102.0, 0),
            (&[-100.0, -104.0], -103.0, 1),
            (&[100.0, 100.3], 101.5, 1),
            (&[103.0, 102.7], 101.5, 1),
        ] {
            let found = floors(version, heights).nearest(Vec3::new(40.0, 20.0, z));
            assert_eq!(found, Some(expected), "{version:?} {heights:?}");
        }
    }
}

// spec FTEBI-20.4: a point goes onto a face that is away from the origin
#[test]
fn a_point_goes_onto_a_face_that_is_high_up() {
    let onto = |point: [f32; 3]| {
        let surfaces = floors(BspVersion::Valve, &[100.0]);
        let surface = surfaces.surface(0).unwrap();
        surfaces.onto(surface, Vec3::from(point)).get()
    };
    assert_eq!(onto([48.0, 16.0, 110.0]), [48.0, 16.0, 100.0]);
    assert_eq!(onto([80.0, 32.0, 90.0]), [64.0, 32.0, 100.0]);
    assert_eq!(onto([-9.0, 32.0, 90.0]), [0.0, 32.0, 100.0]);
}

// spec FTEBI-20.3: a texture's axis that leans out of the face is laid onto it
#[test]
fn a_leaning_axis_is_laid_onto_the_face() {
    let mut bsp = Floor::default().bsp();
    bsp.texinfo[0].vecs = [[0.6, 0.0, 0.8, 0.0], [0.0, -0.6, 0.8, 0.0]];
    let surfaces = Surfaces::new(&Arc::new(Shape::new(&bsp)), &bsp.models[0]);
    let surface = surfaces.surface(0).unwrap();
    let way = |attribute| surfaces.attribute(surface, 0, attribute).unwrap().get();
    assert_eq!(way(Attribute::Across), [1.0, 0.0, 0.0]);
    assert_eq!(way(Attribute::Up), [0.0, 1.0, 0.0]);
}

// spec FTEBI-20.5: no face
#[test]
fn a_face_past_the_last_is_none() {
    let surfaces = Floor::default().surfaces();
    assert!(surfaces.surface(0).is_some() && surfaces.surface(1).is_none());
    assert_eq!(surfaces.nearest(Vec3::ZERO), Some(0));
}

// spec FTEBI-20.3: a texture is moved along the face by its offsets
#[test]
fn a_texture_has_its_offsets() {
    let textures = [Some(Painted::default())];
    let floor = Floor {
        textures: &textures,
        ..Floor::default()
    };
    let mut bsp = floor.bsp();
    bsp.texinfo[0].vecs = [[1.0, 0.0, 0.0, 16.0], [0.0, -1.0, 0.0, 8.0]];
    let surfaces = Surfaces::new(&Arc::new(Shape::new(&bsp)), &bsp.models[0]);
    let surface = surfaces.surface(0).unwrap();
    let place = surfaces.attribute(surface, 0, Attribute::Texture).unwrap();
    // The first corner is at the origin, in a texture of 64 by 32.
    assert_eq!(place.get(), [0.25, 0.25, 0.0]);
}
