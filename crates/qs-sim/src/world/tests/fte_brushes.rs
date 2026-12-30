// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients are told of the brushes that a program adds under FTEQW (FTEBI-45).

use qc_progs::{Progs, ReadOptions};

use super::fte_messages::{ALL, Told, who};
use super::ledge;
use crate::fixtures::MapSpec;
use crate::world::signon::Signon;
use crate::{ClientId, LoadOptions};

const TIC: f64 = 0.05;

/// A cube of faces called `side`, which `cube` puts in `faces`.
const BUILTINS: &str = "typedef struct { string name; vector normal; float dist; \
    vector sdir; float sbias; vector tdir; float tbias; } brushface_t;\n\
    typedef struct { string name; int contents; int width; int height; int across; int down; \
    vector texinfo; } patchinfo_t;\n\
    typedef struct { vector xyz; vector rgb; float a; float s, t; } patchvert_t;\n\
    int(float modelidx, brushface_t *faces, int count, int contents, optional int id) \
    brush_create = #0;\n\
    void(float modelidx, int id) brush_delete = #0;\n\
    int(float modelidx, int id, brushface_t *faces, int most, int *contents) brush_get = #0;\n\
    int(int face, brushface_t *faces, int count, vector *points, int most) \
    brush_calcfacepoints = #0;\n\
    int(float modelidx, int id, patchvert_t *points, patchinfo_t info) patch_create = #0;\n\
    brushface_t faces[6]; patchvert_t points[4]; patchinfo_t info; vector corners[8];\n\
    void(int n, vector normal, float dist) face = {\n\
    faces[n].name = \"side\"; faces[n].normal = normal; faces[n].dist = dist; };\n\
    void(float low, float high) cube = {\n\
    face(0i, '1 0 0', high); face(1i, '-1 0 0', -low); face(2i, '0 1 0', high);\n\
    face(3i, '0 -1 0', -low); face(4i, '0 0 1', high); face(5i, '0 0 -1', -low); };\n";

/// The start of a message of brushes, for the map.
const EDIT: [u8; 3] = [87, 1, 0];

fn message(parts: &[&[u8]]) -> Vec<u8> {
    let mut message = EDIT.to_vec();
    message.extend(parts.concat());
    message
}

/// The message that adds the cube from `low` to `high`, with number `id`.
fn cube(id: i32, low: f32, high: f32) -> Vec<u8> {
    let mut message = message(&[
        &[1],
        &id.to_le_bytes(),
        &1_i32.to_le_bytes(),
        &6_i32.to_le_bytes(),
    ]);
    let sides = [
        ([1.0, 0.0, 0.0], high),
        ([-1.0, 0.0, 0.0], -low),
        ([0.0, 1.0, 0.0], high),
        ([0.0, -1.0, 0.0], -low),
        ([0.0, 0.0, 1.0], high),
        ([0.0, 0.0, -1.0], -low),
    ];
    for (normal, dist) in sides {
        let normal: [f32; 3] = normal;
        message.extend(b"side\0");
        message.extend(normal.iter().flat_map(|part| part.to_le_bytes()));
        message.extend(dist.to_le_bytes());
        message.extend([0; 32]);
    }
    message
}

fn deleted(id: i32) -> Vec<u8> {
    message(&[&[0], &id.to_le_bytes()])
}

fn place_of(bytes: &[u8], part: &[u8]) -> Option<usize> {
    bytes.windows(part.len()).position(|window| window == part)
}

// spec FTEBI-45.10: every client is told of a brush that is added, replaced or removed, even of
// one that was not there.
#[test]
fn every_client_is_told_of_each_change() {
    let calls = "cube(16, 32); int id = brush_create(1, faces, 6i, 1i); cube(16, 48); \
                 brush_create(1, faces, 6i, 1i, id); brush_delete(1, 77i);";
    let mut told = Told::on(&ledge(), calls, BUILTINS, &[]);
    let sent = told.go();
    let changes = [
        cube(1, 16.0, 32.0),
        deleted(1),
        cube(2, 16.0, 48.0),
        deleted(77),
    ];
    assert_eq!(who(&sent, &changes.concat()), ALL);
}

// spec FTEBI-45.10: a patch is told with the colours that are not 1.
#[test]
fn a_patch_is_told_with_its_colours() {
    let calls = "for (int i = 0i; i < 4i; i++) { points[i].xyz = '1 2 3'; points[i].rgb = '1 1 1'; \
                 points[i].a = 0.5; points[i].s = 4; points[i].t = 5; } \
                 info.name = \"bent\"; info.contents = 1i; info.width = info.height = 2i; \
                 info.across = -1i; patch_create(1, 0i, points, info);";
    let mut told = Told::on(&ledge(), calls, BUILTINS, &[]);
    let sent = told.go();
    let point: Vec<u8> = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 0.5]
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect();
    let expected = message(&[
        &[4, 1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 2, 0, 8],
        b"bent\0",
        &[0xff, 0xff, 0, 0],
        &point.repeat(4),
    ]);
    assert_eq!(who(&sent, &expected), ALL);
}

// spec FTEBI-45.11: a client that comes in later is told of every brush there is, by their
// numbers, after it is told to forget its own.
#[test]
fn a_client_that_comes_in_is_told_of_the_brushes() {
    let calls = "cube(16, 32); brush_create(1, faces, 6i, 1i); brush_create(1, faces, 6i, 1i); \
                 for (float n = 0; n < 200; n++) brush_create(1, faces, 6i, 1i); \
                 brush_delete(1, 2i);";
    let options = LoadOptions::default();
    let mut told = Told::with_slots(&ledge(), calls, BUILTINS, &[], options, 3);
    told.go();
    let third = ClientId::new(2).unwrap();
    let run = &mut told.run;
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    for stage in [
        Signon::Connect,
        Signon::Prespawn,
        Signon::Spawn,
        Signon::Begin,
    ] {
        run.world.signon(&progs, third, stage).unwrap();
    }
    let mut sent = Vec::new();
    for _ in 0..40 {
        run.frames(1, TIC).unwrap();
        sent.push(run.world.take_messages(third).packets.concat());
    }
    let sizes: Vec<usize> = sent.iter().map(Vec::len).collect();
    // The brushes together are longer than one message.
    assert!(
        sizes
            .iter()
            .filter(|size| **size > cube(1, 0.0, 1.0).len())
            .count()
            > 1
    );
    let sent = sent.concat();
    let mut last = place_of(&sent, &message(&[&[2]])).unwrap();
    for id in (1..=202).filter(|id| *id != 2) {
        let place = place_of(&sent, &cube(id, 16.0, 32.0)).unwrap();
        assert!(place > last, "brush {id}");
        last = place;
    }
    assert_eq!(place_of(&sent, &cube(2, 16.0, 32.0)), None);
}

/// What the game says when a program makes `calls`.
fn failure_of(calls: &str) -> String {
    let mut told = Told::on(&ledge(), calls, BUILTINS, &[("developer", "1")]);
    told.go();
    told.printed()
}

// spec FTEBI-45.1: an array that is too long, not the program's, or not given is refused.
#[test]
fn an_array_that_cannot_be_is_refused() {
    let long = failure_of("brush_create(1, faces, 65537i, 1i);");
    assert!(
        long.contains("brush: elementcount 65537 is too large\n"),
        "{long}"
    );
    let most = failure_of("brush_create(1, (brushface_t*)0x7ffffff0i, 1i, 1i);");
    assert!(most.contains("brush: invalid qc pointer\n"), "{most}");
    let none = failure_of("brush_create(1, __NULL__, 6i, 1i);");
    assert!(none.contains("brush: null qc pointer\n"), "{none}");
    let nothing = failure_of("brush_create(1, __NULL__, 0i, 1i);");
    assert!(!nothing.contains("brush:"), "{nothing}");
}

// spec FTEBI-45.2: a developer is told of the faces that are left out.
#[test]
fn a_developer_is_told_of_faces_left_out() {
    let twice = failure_of("cube(16, 32); faces[5] = faces[0]; brush_create(1, faces, 6i, 1i);");
    assert!(twice.contains("duplicate plane\n"), "{twice}");
    let away = failure_of(
        "cube(16, 32); faces[5].dist = 90; faces[4].dist = -100; \
                           brush_create(1, faces, 6i, 1i);",
    );
    assert!(away.contains("redundant face\n"), "{away}");
}

// spec FTEBI-45.2: a part of the map, and no model, take no brushes.
#[test]
fn only_a_map_takes_brushes() {
    let map = MapSpec {
        submodels: vec![([-1.0, -2.0, -3.0], [4.0, 5.0, 6.0])],
        ..ledge()
    };
    let calls = "cube(16, 32); print(\"made \", ftos(brush_create(2, faces, 6i, 1i)), \" \", \
                 ftos(brush_create(0, faces, 6i, 1i)), \" \", \
                 ftos(brush_create(1, faces, 6i, 1i)), \"\\n\");";
    let mut told = Told::on(&map, calls, BUILTINS, &[]);
    told.go();
    assert!(told.printed().contains("made 0 0 1\n"));
}
