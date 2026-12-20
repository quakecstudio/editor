// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use qs_map_edit::EntityIndex;
use qs_units::{Bounds, DBounds, DVec3, Vec3};
use qs_workbench::{Config, FsLoader, Workbench};

use super::{ClassLook, LinkView, Scene};

/// The keep fixture's map, open in a workbench.
fn keep() -> Workbench<FsLoader> {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/maps/keep.map");
    workbench
        .maps_mut()
        .open_map(&map, qs_bsp::BspFormat::Quake)
        .unwrap();
    workbench
}

// No spec statement: P5-06: the world's six brushes give 36 faces of four edges; a point
// entity's box is its class's around its origin, else 8 units each way; a brush entity's is
// its brushes'
#[test]
fn the_scene_holds_the_brushes_and_the_entities_boxes() {
    let workbench = keep();
    let document = workbench.map().unwrap();
    let classes = HashMap::from([(
        "monster_ogre".to_owned(),
        ClassLook {
            size: Some(Bounds::new(
                Vec3::new(-32.0, -32.0, -24.0),
                Vec3::new(32.0, 32.0, 64.0),
            )),
            ..ClassLook::default()
        },
    )]);
    let scene = Scene::build(document, &classes, &[], &mut |_| None);
    // The world's six boxes and the door's one, six faces of four edges each.
    assert_eq!(scene.lines.len(), 7 * 6 * 4);
    // The door's brush, six faces of four edges, is drawn for the door, so hiding it hides them.
    let door = scene
        .lines
        .iter()
        .filter(|(owner, _)| *owner == EntityIndex::new(4))
        .count();
    assert_eq!(door, 6 * 4);
    let shape = |index: usize| {
        scene
            .entities
            .iter()
            .find(|s| s.index == EntityIndex::new(index))
            .unwrap()
    };
    assert_eq!(
        shape(2).bounds,
        Bounds::new(Vec3::new(64.0, 32.0, 0.0), Vec3::new(128.0, 96.0, 88.0))
    );
    assert!((shape(2).yaw.get() - 180.0).abs() < f32::EPSILON);
    assert_eq!(
        shape(3).bounds,
        Bounds::new(Vec3::new(-8.0, -8.0, 184.0), Vec3::new(8.0, 8.0, 200.0))
    );
    assert!(shape(4).brush);
    assert_eq!(
        shape(4).bounds,
        Bounds::new(Vec3::new(224.0, -64.0, 0.0), Vec3::new(240.0, 64.0, 128.0))
    );
    assert_eq!(
        scene.entities.len(),
        4,
        "the world is not an entity to pick"
    );
}

// No spec statement: P7-08: Focus on Selection frames the box around every selected entity and
// brush; with nothing drawn selected there is nothing to frame
#[test]
fn the_selection_s_box_holds_its_entities_and_brushes() {
    let workbench = keep();
    let document = workbench.map().unwrap();
    let scene = Scene::build(document, &HashMap::new(), &[], &mut |_| None);
    let ogre = EntityIndex::new(2);
    let door = EntityIndex::new(4);
    assert_eq!(
        scene.bounds_of(core::iter::once(ogre), None),
        Some(Bounds::new(
            Vec3::new(88.0, 56.0, 16.0),
            Vec3::new(104.0, 72.0, 32.0)
        ))
    );
    assert_eq!(
        scene.bounds_of([ogre, door].into_iter(), None),
        Some(Bounds::new(
            Vec3::new(88.0, -64.0, 0.0),
            Vec3::new(240.0, 72.0, 128.0)
        ))
    );
    assert_eq!(
        scene.bounds_of(
            core::iter::once(ogre),
            Some(DBounds::new(
                DVec3::new(-16.0, 0.0, 0.0),
                DVec3::new(0.0, 8.0, 300.0)
            ))
        ),
        Some(Bounds::new(
            Vec3::new(-16.0, 0.0, 0.0),
            Vec3::new(104.0, 72.0, 300.0)
        ))
    );
    assert_eq!(
        scene.bounds_of(core::iter::once(EntityIndex::new(0)), None),
        None
    );
    assert_eq!(scene.bounds_of(core::iter::empty(), None), None);
}

// No spec statement: P7-08: an orbit turns about the first brush the pointer's ray enters, at
// that distance; a hidden brush is passed by, and a ray that meets none has no distance
#[test]
fn a_ray_s_hit_is_its_first_brush() {
    let workbench = keep();
    let document = workbench.map().unwrap();
    let scene = Scene::build(document, &HashMap::new(), &[], &mut |_| None);
    let inside = [0.0, 0.0, 64.0];
    let east = [1.0, 0.0, 0.0];
    let door = EntityIndex::new(4);
    let to_door = scene
        .hit_distance(Vec3::from(inside), Vec3::from(east), &BTreeSet::new())
        .unwrap();
    assert!((to_door - 224.0).abs() < 1e-3, "{to_door}");
    let past = scene
        .hit_distance(
            Vec3::from(inside),
            Vec3::from(east),
            &BTreeSet::from([door]),
        )
        .unwrap();
    assert!(past > to_door, "{past}");
    assert_eq!(
        scene.hit_distance(
            Vec3::new(0.0, 0.0, 9999.0),
            Vec3::new(0.0, 0.0, 1.0),
            &BTreeSet::new()
        ),
        None
    );
}

// No spec statement: P5-06: a ray picks the nearest box it enters, and none when it misses
#[test]
fn a_ray_picks_the_nearest_box() {
    let workbench = keep();
    let scene = Scene::build(workbench.map().unwrap(), &HashMap::new(), &[], &mut |_| {
        None
    });
    // Along +x at the door's height: the ogre's 8-unit default box is off this line, the door
    // is on it.
    assert_eq!(
        scene.pick(
            Vec3::new(0.0, 0.0, 64.0),
            Vec3::new(1.0, 0.0, 0.0),
            &BTreeSet::new()
        ),
        Some(EntityIndex::new(4))
    );
    assert_eq!(
        scene.pick(
            Vec3::new(0.0, 64.0, 24.0),
            Vec3::new(1.0, 0.0, 0.0),
            &BTreeSet::new()
        ),
        Some(EntityIndex::new(2))
    );
    assert_eq!(
        scene.pick(
            Vec3::new(0.0, 200.0, 24.0),
            Vec3::new(1.0, 0.0, 0.0),
            &BTreeSet::new()
        ),
        None
    );
    assert_eq!(
        scene.pick(
            Vec3::new(0.0, 0.0, 64.0),
            Vec3::new(-1.0, 0.0, 0.0),
            &BTreeSet::new()
        ),
        None,
        "behind the ray"
    );
    // From inside the door's box, the ogre ahead is picked, and the door when nothing is.
    assert_eq!(
        scene.pick(
            Vec3::new(232.0, 64.0, 24.0),
            Vec3::new(-1.0, 0.0, 0.0),
            &BTreeSet::new()
        ),
        Some(EntityIndex::new(2))
    );
    assert_eq!(
        scene.pick(
            Vec3::new(232.0, 0.0, 120.0),
            Vec3::new(0.0, 0.0, 1.0),
            &BTreeSet::new()
        ),
        Some(EntityIndex::new(4))
    );
}

// No spec statement: P5-13, MAP-27, MAP-8.8: a key the code fires entities by links its entity
// to the entity whose targetname it holds; the view draws every link or those of the selection,
// and none to a hidden entity, which a ray does not pick either
#[test]
fn links_follow_the_keys_the_code_fires_by() {
    let workbench = keep();
    let targeting = ["target".to_owned()];
    let scene = Scene::build(
        workbench.map().unwrap(),
        &HashMap::new(),
        &targeting,
        &mut |_| None,
    );
    let none = BTreeSet::new();
    let ogre_to_door = [Vec3::new(96.0, 64.0, 24.0), Vec3::new(232.0, 0.0, 64.0)];
    assert_eq!(scene.links(LinkView::All, &none, &none), [ogre_to_door]);
    assert!(scene.links(LinkView::Selection, &none, &none).is_empty());
    let door = BTreeSet::from([EntityIndex::new(4)]);
    assert_eq!(
        scene.links(LinkView::Selection, &door, &none),
        [ogre_to_door]
    );
    let light = BTreeSet::from([EntityIndex::new(3)]);
    assert!(scene.links(LinkView::Selection, &light, &none).is_empty());
    assert!(scene.links(LinkView::All, &none, &door).is_empty());
    assert_eq!(
        scene.pick(Vec3::new(0.0, 0.0, 64.0), Vec3::new(1.0, 0.0, 0.0), &door),
        None
    );
    // A key the code does not fire by links nothing.
    let other = Scene::build(workbench.map().unwrap(), &HashMap::new(), &[], &mut |_| {
        None
    });
    assert!(other.links(LinkView::All, &none, &none).is_empty());
    assert_eq!(
        scene.values.get("angle"),
        Some(&BTreeSet::from(["0".to_owned(), "180".to_owned()]))
    );
}

/// The spec's `base` BSP vector, from its `xxd` dump.
fn base_bsp() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec/vectors/bsp/base.txt");
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let Some((_, rest)) = line.split_once(": ") else {
            continue;
        };
        for group in rest.get(..39).unwrap_or(rest).split_whitespace() {
            for pair in group.as_bytes().chunks(2) {
                out.push(u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap());
            }
        }
    }
    out
}

// No spec statement: P5-06, BUILTIN-10.3, BSP-15.4: a brush entity read from a BSP, which names a
// submodel and has no brushes, is a brush entity boxed by its submodel
#[test]
fn a_bsp_brush_entity_is_boxed_by_its_submodel() {
    let dir = std::env::temp_dir().join(format!("qs-map-scene-bsp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bsp = dir.join("base.bsp");
    std::fs::write(&bsp, base_bsp()).unwrap();
    std::fs::write(
        dir.join("base.ent"),
        "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"func_door\"\n\"model\" \"*1\"\n}\n",
    )
    .unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench
        .maps_mut()
        .open_map(&bsp, qs_bsp::BspFormat::Quake)
        .unwrap();
    let scene = Scene::build(workbench.map().unwrap(), &HashMap::new(), &[], &mut |_| {
        None
    });
    let door = scene.entities.first().unwrap();
    assert!(door.brush);
    // Submodel 1's (0, 0, 0) to (64, 64, 8), widened by 1 as the engine loads it (BSP-15.4).
    assert_eq!(
        door.bounds,
        Bounds::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(65.0, 65.0, 9.0))
    );
}

// No spec statement: P5-06, P7-13: the camera starts behind and above the player start, facing
// as it does, and no further back than 16 units short of the first brush behind it, so it
// starts in the player's room; with no brush behind, 128 units back
#[test]
fn the_camera_starts_behind_the_player_start() {
    let workbench = keep();
    let document = workbench.map().unwrap();
    let scene = Scene::build(document, &HashMap::new(), &[], &mut |_| None);
    let camera = scene.start_camera(document);
    // The player start is at x -192 and the room's west wall's inner face at x -256.
    assert_eq!(camera.origin, Vec3::new(-240.0, 0.0, 88.0));
    let open = Scene::default().start_camera(document);
    assert_eq!(open.origin, Vec3::new(-320.0, 0.0, 88.0));
    assert!(camera.yaw.get().abs() < f32::EPSILON);
    assert!(camera.pitch.get() > 0.0, "looking down at it");
}

// spec MAP-14.6: an external map instance draws the map it names in place, as its own lines,
// its box the placed brushes'; one whose file cannot be read draws its default box
#[test]
fn an_instance_draws_its_map_in_place() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-instance-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("instance.map");
    std::fs::write(
        &map,
        "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"misc_external_map\"\n\
         \"_external_map\" \"pillar.map\"\n\"_external_map_classname\" \"func_wall\"\n\
         \"origin\" \"100 0 0\"\n\"_external_map_angle\" \"90\"\n}\n",
    )
    .unwrap();
    let pillar = "{\n\"classname\" \"worldspawn\"\n{\n\
        ( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) rock 0 0 0 1 1\n\
        ( 32 0 0 ) ( 32 0 1 ) ( 32 1 0 ) rock 0 0 0 1 1\n\
        ( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) rock 0 0 0 1 1\n\
        ( 0 8 0 ) ( 1 8 0 ) ( 0 8 1 ) rock 0 0 0 1 1\n\
        ( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) rock 0 0 0 1 1\n\
        ( 0 0 64 ) ( 0 1 64 ) ( 1 0 64 ) rock 0 0 0 1 1\n}\n}\n";
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench
        .maps_mut()
        .open_map(&map, qs_bsp::BspFormat::Quake)
        .unwrap();
    let document = workbench.map().unwrap();
    let mut asked = Vec::new();
    let scene = Scene::build(document, &HashMap::new(), &[], &mut |name| {
        asked.push(name.to_owned());
        Some(pillar.as_bytes().to_vec())
    });
    assert_eq!(asked, ["pillar.map"]);
    let instance = EntityIndex::new(1);
    let lines = scene
        .lines
        .iter()
        .filter(|(owner, _)| *owner == instance)
        .count();
    assert_eq!(lines, 6 * 4);
    let shape = scene.entities.iter().find(|s| s.index == instance).unwrap();
    // Turned a quarter about z, 32 along x becomes 32 along y; then moved 100 along x.
    let (min, max) = (shape.bounds.mins(), shape.bounds.maxs());
    let near = |a: Vec3, b: Vec3| (a - b).get().iter().all(|c| c.abs() < 1e-3);
    assert!(near(min, Vec3::new(92.0, 0.0, 0.0)), "{min:?}");
    assert!(near(max, Vec3::new(100.0, 32.0, 64.0)), "{max:?}");
    assert!(
        scene.brushes.is_empty(),
        "an instance's brushes are not the map's to edit"
    );
    let unread = Scene::build(document, &HashMap::new(), &[], &mut |_| None);
    assert_eq!(
        unread
            .lines
            .iter()
            .filter(|(owner, _)| *owner == instance)
            .count(),
        0
    );
}

// spec LIGHT-7.4: the scene draws each light's preview, a sphere of three circles at its radius,
// for the selection or every light, none hidden; a light edited in the map is drawn as it now is
#[test]
fn a_light_is_drawn_at_its_reach() {
    let workbench = keep();
    let scene = Scene::build(workbench.map().unwrap(), &HashMap::new(), &[], &mut |_| {
        None
    });
    let light = EntityIndex::new(3);
    assert_eq!(scene.lights.len(), 1);
    assert_eq!(scene.lights[0].index, light);
    let reach = |scene: &Scene| (scene.lights[0].lines[0][0] - Vec3::new(0.0, 0.0, 192.0)).length();
    assert!((reach(&scene) - 300.0).abs() < 0.01, "{}", reach(&scene));
    let none = BTreeSet::new();
    let chosen = BTreeSet::from([light]);
    assert_eq!(scene.lights(LinkView::Selection, &none, &none).count(), 0);
    assert_eq!(scene.lights(LinkView::Selection, &chosen, &none).count(), 1);
    assert_eq!(scene.lights(LinkView::All, &none, &none).count(), 1);
    assert_eq!(
        scene.lights(LinkView::All, &none, &chosen).count(),
        0,
        "hidden"
    );

    // A bad key on another entity, as one being typed, takes out only that entity.
    let dir = std::env::temp_dir().join(format!("qs-scene-light-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/maps/keep.map");
    let text = std::fs::read_to_string(map)
        .unwrap()
        .replace("\"light\" \"300\"", "\"light\" \"150\"")
        .replace("\"origin\" \"96 64 24\"", "\"origin\" \"96 64\"");
    let edited = dir.join("keep.map");
    std::fs::write(&edited, text).unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench
        .maps_mut()
        .open_map(&edited, qs_bsp::BspFormat::Quake)
        .unwrap();
    drop(std::fs::remove_dir_all(&dir));
    let scene = Scene::build(workbench.map().unwrap(), &HashMap::new(), &[], &mut |_| {
        None
    });
    assert!((reach(&scene) - 150.0).abs() < 0.01, "{}", reach(&scene));
}
