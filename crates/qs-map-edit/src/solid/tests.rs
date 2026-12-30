// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_map::MapFile;
use qs_units::{Bounds, DBounds, DVec3, Vec3};

use super::{ClassBox, PlayerBox, Solids};
use crate::Placement;

/// A box brush from `min` to `max`, faced with `texture`.
fn cuboid(min: [i32; 3], max: [i32; 3], texture: &str) -> String {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    format!(
        "{{\n( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {texture} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {texture} 0 0 0 1 1\n}}\n"
    )
}

/// The solids of a map whose world is `world` and whose other entities are `rest`.
fn solids(world: &str, rest: &str) -> Solids {
    let text = format!("{{\n\"classname\" \"worldspawn\"\n{world}}}\n{rest}");
    Solids::of(&MapFile::parse(text.as_bytes()).unwrap())
}

/// The ogre's box in id1's `/*QUAKED*/` comment.
const OGRE: ClassBox = ClassBox {
    bounds: DBounds::new(
        DVec3::new(-32.0, -32.0, -24.0),
        DVec3::new(32.0, 32.0, 64.0),
    ),
    placement: Placement::Live,
};

// spec START-4.3: a class whose spawn function raises its origin, as id's
// info_teleport_destination does by 27 units, has its box tested where the game moves it: on
// the floor it is clear, where unmoved it would be in the floor; the way out is a map origin
#[test]
fn a_box_is_tested_where_the_spawn_function_moves_it() {
    let floor = solids(&cuboid([-128, -128, -16], [128, 128, 0], "wall"), "");
    let box_of = Bounds::new(Vec3::new(-8.0, -8.0, -8.0), Vec3::new(8.0, 8.0, 8.0));
    let raised = ClassBox::new(
        Some(box_of),
        Some(Vec3::new(0.0, 0.0, 27.0)),
        Placement::Live,
    )
    .unwrap();
    assert_eq!(
        raised.at(DVec3::new(0.0, 0.0, 0.0)),
        DBounds::new(DVec3::new(-8.0, -8.0, 19.0), DVec3::new(8.0, 8.0, 35.0))
    );
    assert!(
        floor
            .in_solid(
                "info_teleport_destination",
                raised,
                DVec3::new(0.0, 0.0, 0.0)
            )
            .is_none()
    );
    // A move along every axis moves both corners by it.
    assert_eq!(
        ClassBox::new(
            Some(box_of),
            Some(Vec3::new(2.0, -3.0, 0.0)),
            Placement::Live
        )
        .unwrap()
        .at(DVec3::new(0.0, 0.0, 0.0)),
        DBounds::new(DVec3::new(-6.0, -11.0, -8.0), DVec3::new(10.0, 5.0, 8.0))
    );
    let unmoved = ClassBox::new(Some(box_of), None, Placement::Live).unwrap();
    let found = floor
        .in_solid(
            "info_teleport_destination",
            unmoved,
            DVec3::new(0.0, 0.0, 0.0),
        )
        .unwrap();
    assert_eq!(found.free, Some(DVec3::new(0.0, 0.0, 8.0)));
    let lowered = ClassBox::new(
        Some(box_of),
        Some(Vec3::new(0.0, 0.0, -27.0)),
        Placement::Live,
    )
    .unwrap();
    assert_eq!(
        floor
            .in_solid("x", lowered, DVec3::new(0.0, 0.0, 30.0))
            .unwrap()
            .free,
        Some(DVec3::new(0.0, 0.0, 35.0))
    );
}

// spec START-4.1: a box sharing a volume with a world brush is in solid, one only touching it
// is not, and the box is the class's size placed at the origin
#[test]
fn a_box_in_a_brush_is_in_solid_and_one_touching_is_not() {
    let floor = solids(&cuboid([-128, -128, -16], [128, 128, 0], "wall"), "");
    assert_eq!(
        OGRE.at(DVec3::new(0.0, 0.0, 24.0)),
        DBounds::new(DVec3::new(-32.0, -32.0, 0.0), DVec3::new(32.0, 32.0, 88.0))
    );
    assert!(!floor.hold(OGRE.at(DVec3::new(0.0, 0.0, 24.0))));
    assert!(floor.hold(OGRE.at(DVec3::new(0.0, 0.0, 23.0))));
    assert!(
        floor
            .in_solid("monster_ogre", OGRE, DVec3::new(0.0, 0.0, 24.0))
            .is_none()
    );
    let found = floor
        .in_solid("monster_ogre", OGRE, DVec3::new(0.0, 0.0, 0.0))
        .unwrap();
    assert!(
        found
            .message
            .starts_with("this monster_ogre's box is in a solid brush")
            && found
                .message
                .ends_with("the nearest place out of solid is 0 0 24"),
        "{}",
        found.message
    );
}

// spec START-4.1: liquid brushes, an illusionary brush entity and a point entity are not
// solid; a func_ brush entity's brushes are
#[test]
fn only_solid_brushes_hold_a_box() {
    let at = OGRE.at(DVec3::new(0.0, 0.0, 0.0));
    let slab = |texture| cuboid([-128, -128, -16], [128, 128, 0], texture);
    assert!(!solids(&slab("*water"), "").hold(at));
    let illusion = format!(
        "{{\n\"classname\" \"func_illusionary\"\n{}}}\n",
        slab("wall")
    );
    assert!(!solids("", &illusion).hold(at));
    let door = format!("{{\n\"classname\" \"func_door\"\n{}}}\n", slab("wall"));
    assert!(solids("", &door).hold(at));
    let light = "{\n\"classname\" \"light\"\n\"origin\" \"0 0 0\"\n}\n";
    assert!(!solids("", light).hold(at));
}

// spec START-4.6: the way out is the nearest free height above, then below, then the nearest place
// across, 8 units at a time, and none when none is free
#[test]
fn the_way_out_is_up_then_down_then_aside() {
    let floor = cuboid([-128, -128, -16], [128, 128, 0], "wall");
    assert_eq!(
        solids(&floor, "").free_near(OGRE, DVec3::new(0.0, 0.0, 10.0)),
        Some(DVec3::new(0.0, 0.0, 24.0))
    );
    // A slab just above, too thick to climb over within reach: the nearest place is below it.
    let slab = cuboid([-128, -128, 0], [128, 128, 200], "wall");
    assert_eq!(
        solids(&slab, "").free_near(OGRE, DVec3::new(0.0, 0.0, 0.0)),
        Some(DVec3::new(0.0, 0.0, -64.0))
    );
    // A pillar too tall to climb out of: east of it is free.
    let pillar = cuboid([-24, -24, -512], [24, 24, 512], "wall");
    assert_eq!(
        solids(&pillar, "").free_near(OGRE, DVec3::new(0.0, 0.0, 0.0)),
        Some(DVec3::new(56.0, 0.0, 0.0))
    );
    // A block bigger than the reach: none is free.
    let block = cuboid([-512, -512, -512], [512, 512, 512], "wall");
    let solid = solids(&block, "");
    assert_eq!(solid.free_near(OGRE, DVec3::new(0.0, 0.0, 0.0)), None);
    let found = solid
        .in_solid("monster_ogre", OGRE, DVec3::new(0.0, 0.0, 0.0))
        .unwrap();
    assert_eq!(found.free, None);
    assert!(
        found
            .message
            .ends_with("no place within 64 units of it is out of solid")
    );
}

// spec START-4.5: where a player arrives is tested with the player's box, moved as the spawn function
// moves the origin: 10 units from a wall the class's own box is clear and the player is stuck. The way
// out is away from the wall. A class with no box of its own is tested too
// spec START-1.4: Hexen II's player stands with its feet at its origin
#[test]
fn a_teleporter_leads_to_room_for_a_player() {
    let room = solids(
        &[
            cuboid([-128, -128, -16], [128, 128, 0], "wall"),
            cuboid([10, -128, 0], [26, 128, 512], "wall"),
        ]
        .concat(),
        "",
    );
    let marker = Bounds::new(Vec3::new(-8.0, -8.0, -8.0), Vec3::new(8.0, 8.0, 32.0));
    let raised = Some(Vec3::new(0.0, 0.0, 27.0));
    let floor = DVec3::new(0.0, 0.0, 0.0);
    let own = ClassBox::new(Some(marker), raised, Placement::Live).unwrap();
    assert!(!room.hold(own.at(floor)));
    for (player, area) in [
        (PlayerBox::Quake, "'-16 -16 -24' to '16 16 32'"),
        (PlayerBox::Hexen2, "'-16 -16 0' to '16 16 56'"),
    ] {
        for size in [Some(marker), None] {
            let arrival = ClassBox::new(size, raised, Placement::Arrival(player)).unwrap();
            let found = room
                .in_solid("info_teleport_destination", arrival, floor)
                .unwrap();
            assert_eq!(found.free, Some(DVec3::new(-8.0, 0.0, 0.0)));
            assert!(
                found.message.starts_with("a player arriving at this")
                    && found.message.contains(area),
                "{}",
                found.message
            );
        }
    }
    // A sill 20 units high is in the way of Quake's player, not of Hexen II's, who arrives above it.
    let sill = solids(&cuboid([-128, -128, 0], [128, 128, 20], "wall"), "");
    let arrives = |player| {
        ClassBox::new(None, raised, Placement::Arrival(player))
            .unwrap()
            .at(floor)
    };
    assert!(sill.hold(arrives(PlayerBox::Quake)));
    assert!(!sill.hold(arrives(PlayerBox::Hexen2)));
    assert_eq!(ClassBox::new(None, raised, Placement::Live), None);
}

/// The wall torch's box in id1's `/*QUAKED*/` comment.
const TORCH_BOX: Bounds = Bounds::new(Vec3::new(-10.0, -10.0, -20.0), Vec3::new(10.0, 10.0, 20.0));

// spec START-4.4: a static class, as id's wall torch is, is in solid only when its origin is:
// its box crossing a brush above it is not, its origin inside one is
#[test]
fn a_static_entity_is_in_solid_by_its_origin() {
    let slab = solids(&cuboid([-128, -128, 112], [128, 128, 128], "wall"), "");
    let torch = ClassBox::new(Some(TORCH_BOX), None, Placement::Static).unwrap();
    assert!(
        slab.in_solid(
            "light_torch_small_walltorch",
            torch,
            DVec3::new(0.0, 0.0, 96.0)
        )
        .is_none()
    );
    assert!(
        slab.in_solid(
            "light_torch_small_walltorch",
            torch,
            DVec3::new(0.0, 0.0, 120.0)
        )
        .is_some()
    );
    let live = ClassBox::new(Some(TORCH_BOX), None, Placement::Live).unwrap();
    assert!(
        slab.in_solid(
            "light_torch_small_walltorch",
            live,
            DVec3::new(0.0, 0.0, 96.0)
        )
        .is_some()
    );
}

// spec START-4.4: no wall torch of a generated level of any size, seeds 1000 to 1049, is in
// solid, read as a static class is
#[test]
fn no_generated_wall_torch_is_in_solid() {
    use qs_map_gen::{Classes, Request, Roster, Size, TORCH};

    let textures: Vec<String> = [
        "tech04_1",
        "tech01_1",
        "sfloor4_1",
        "ceiling4",
        "wbrick1_5",
        "city4_7",
        "wizwood1_8",
        "door02_2",
        "*lava1",
        "*water1",
        "sky1",
        "trigger",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect();
    let torch = ClassBox::new(Some(TORCH_BOX), None, Placement::Static).unwrap();
    for size in [Size::Small, Size::Medium, Size::Large] {
        for seed in 1000..1050 {
            let level = Request {
                seed,
                size,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Quake,
            }
            .generate()
            .unwrap();
            let solids = Solids::of(&level.map);
            for entity in &level.map.entities {
                if entity.classname() == Some(TORCH.as_bytes()) {
                    assert!(
                        solids.in_solid(TORCH, torch, entity.origin()).is_none(),
                        "seed {seed} {size:?} at {:?}",
                        entity.origin()
                    );
                }
            }
        }
    }
}
