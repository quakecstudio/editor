// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE's world, where the vectors of `docs/spec/vectors/fte-server/moves.qc` cannot show it: a map
//! with Half-Life's hulls, one that lists its brushes, and what linking an entity records.

use qc_progs::{Engine, GameProfile};
use qs_bsp::bspx::Bspx;
use qs_bsp::{BSP_HEADNODE_SLOTS, BspVersion, ClipNode};

use super::*;
use crate::collision::fte_move::{MoveFlags, world_move};
use crate::fixtures::listed_brushes;
use crate::world::tests::quake_on;

fn ftes() -> GameProfile {
    quake_on(Engine::Fteqw)
}

fn host(spec: &MapSpec, bodies: Vec<Body>) -> TestHost {
    TestHost {
        collision: Collision::for_profile(&bsp(spec), ftes()),
        ..TestHost::new(spec, bodies)
    }
}

/// Where a box of `size` that entity `mover` moves from `start` to `end` stops.
fn stop(host: &TestHost, size: Bounds, (start, end): ([f32; 3], [f32; 3]), mover: usize) -> Vec3 {
    let line = (start.into(), size.mins(), size.maxs(), end.into());
    let moved = world_move(host, line, MoveFlags::of_program(0.0), mover).unwrap();
    moved.impact.trace.endpos
}

/// The map's floor for a box as wide as `width` and as high as `height`: the z of the box's feet
/// after a fall.
fn floor_under(host: &TestHost, width: f32, height: f32) -> f32 {
    let corner = Vec3::new(width / 2.0, width / 2.0, height / 2.0);
    let size = Bounds::new(-corner, corner);
    let fall = ([0.0, 0.0, 200.0], [0.0, 0.0, -200.0]);
    (stop(host, size, fall, 0) + size.mins()).z()
}

/// A map whose floor for a box tells which hull the box took: 10 for the first after the point's,
/// 20 for the second and 30 for the third. Each is at the height of the hull's own feet.
fn told_by_hull(version: BspVersion, feet: [f32; 3]) -> MapSpec {
    let mut planes = vec![plane([0.0, 0.0, 1.0], 0.0, 2)];
    let floors = [10.0, 20.0, 30.0].into_iter().zip(feet);
    planes.extend(floors.map(|(floor, feet)| plane([0.0, 0.0, 1.0], floor + feet, 2)));
    let clipnodes = [1, 2, 3].map(|planenum| ClipNode {
        planenum,
        children: [CONTENTS_EMPTY, CONTENTS_SOLID],
    });
    let mut heads = [0; BSP_HEADNODE_SLOTS];
    heads[2] = 1;
    heads[3] = 2;
    MapSpec {
        planes,
        clipnodes: clipnodes.to_vec(),
        version,
        heads,
        ..MapSpec::default()
    }
}

fn floors(spec: &MapSpec, sizes: &[(f32, f32)]) -> Vec<f32> {
    let host = host(spec, Vec::new());
    let floors = (sizes.iter()).map(|&(width, height)| floor_under(&host, width, height));
    floors.map(f32::round).collect()
}

// spec FTEBI-48.1: a box takes the hull of its width, and one that is low that of a player who ducks
#[test]
fn a_box_takes_half_lifes_hull_of_its_size() {
    let spec = told_by_hull(BspVersion::Valve, [36.0, 32.0, 18.0]);
    let sizes = [
        (2.9, 72.0),
        (3.0, 72.0),
        (32.0, 72.0),
        (32.1, 54.0),
        (32.0, 55.0),
        (32.2, 40.0),
        (64.0, 64.0),
    ];
    assert_eq!(
        floors(&spec, &sizes),
        [0.0, 10.0, 10.0, 30.0, 10.0, 20.0, 20.0]
    );
}

// spec FTEBI-48.1: Quake's map has no hull for a player who ducks
#[test]
fn a_low_box_takes_a_players_hull_in_quakes_map() {
    let spec = told_by_hull(BspVersion::Bsp29, [24.0, 24.0, 24.0]);
    let sizes = [(2.0, 2.0), (32.0, 36.0), (32.0, 56.0), (64.0, 88.0)];
    assert_eq!(floors(&spec, &sizes), [0.0, 10.0, 10.0, 20.0]);
}

// spec FTEBI-48.1: a hull that starts past the last node is not there
#[test]
fn a_hull_past_the_last_node_is_not_there() {
    let whole = told_by_hull(BspVersion::Valve, [36.0, 32.0, 18.0]);
    let without = |hulls: &[usize]| {
        let mut spec = whole.clone();
        for &hull in hulls {
            spec.heads[hull] = 99;
        }
        floors(&spec, &[(32.0, 40.0), (32.0, 72.0), (64.0, 64.0)])
    };
    assert_eq!(without(&[3]), [10.0, 10.0, 20.0]);
    assert_eq!(without(&[2]), [30.0, 10.0, 10.0]);
    assert_eq!(without(&[1]), [0.0, 0.0, 0.0]);
}

// spec FTEBI-21.6: a box is 1 past an entity's, and 15 to the sides of an item's; a turned model's
// has room for it however it turns
#[test]
fn a_linked_entity_has_room_around_it() {
    let bodies = vec![
        Body {
            origin: Vec3::new(100.0, 0.0, 50.0),
            ..body()
        },
        Body {
            flags: FL_ITEM,
            ..body()
        },
        Body {
            solid: Solid::Bsp,
            modelindex: 2.0,
            angles: [0.0, 45.0, 0.0],
            ..body()
        },
        Body {
            solid: Solid::Bsp,
            modelindex: 2.0,
            ..body()
        },
    ];
    let spec = MapSpec {
        submodels: vec![([-8.0, -40.0, 0.0], [8.0, 20.0, 4.0])],
        ..MapSpec::default()
    };
    let mut host = host(&spec, bodies);
    for n in 1..=4 {
        link(&mut host, n);
    }
    let abs = |n: usize| {
        let abs = host.bodies[n].abs;
        (abs.mins().get(), abs.maxs().get())
    };
    assert_eq!(abs(1), ([83.0, -17.0, 33.0], [117.0, 17.0, 67.0]));
    assert_eq!(abs(2), ([-31.0, -31.0, -17.0], [31.0, 31.0, 17.0]));
    assert_eq!(abs(3), ([-41.0; 3], [41.0; 3]));
    assert_eq!(abs(4), ([-9.0, -41.0, -1.0], [9.0, 21.0, 5.0]));
}

// spec FTEBI-21.6: an entity in more than 32 leaves is seen from everywhere
#[test]
fn an_entity_in_many_leaves_is_seen_from_everywhere() {
    let across = |planes: u8| Body {
        bounds: Bounds::new(
            Vec3::splat(-5.0),
            Vec3::splat(f32::from(planes) * 10.0 - 5.0),
        ),
        ..body()
    };
    // It is in front of each plane that it is across, and behind them all.
    let mut host = host(&row_of(40), vec![across(31), across(32)]);
    link(&mut host, 1);
    link(&mut host, 2);
    let unseen = [0; 6];
    assert!(!host.collision.in_pvs(1, &unseen));
    assert!(host.collision.in_pvs(2, &unseen));
    assert!(host.collision.in_pvs(1, &[1, 0, 0, 0, 0, 0]));
}

// spec PRULE-2.24: where an entity is linked
// spec FTEBI-21.6: what is not solid is listed too, unless the setting says not to
#[test]
fn what_is_not_solid_is_listed_by_a_setting() {
    for (links_nonsolid, expected) in [(true, 16.0), (false, -100.0)] {
        let ghost = Body {
            solid: Solid::Not,
            origin: Vec3::new(0.0, 0.0, 50.0),
            ..body()
        };
        let mut host = host(&MapSpec::default(), vec![ghost]);
        host.links_nonsolid = links_nonsolid;
        link(&mut host, 1);
        // It turns solid and is not linked again.
        host.bodies[1].solid = Solid::BBox;
        let line = ([100.0, 0.0, 50.0], [-100.0, 0.0, 50.0]);
        let end = stop(&host, Bounds::at(Vec3::ZERO), line, 0).x();
        assert!((end - expected).abs() < 0.1, "{end} and not {expected}");
    }
}

/// A map without a floor whose file lists a wedge as a brush: what is below the plane through x 16
/// and z 16.
fn wedge() -> Vec<u8> {
    let slope = 0.5_f32.sqrt();
    let floats = |values: &[f32]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    };
    let head = [1_u32, 0, 1, 1].into_iter().flat_map(u32::to_le_bytes);
    let mut lump: Vec<u8> = head.collect();
    lump.extend(floats(&[0.0, 0.0, 0.0, 16.0, 16.0, 16.0]));
    lump.extend(CONTENTS_SOLID_LEAF.to_le_bytes());
    lump.extend(1_u16.to_le_bytes());
    lump.extend(floats(&[slope, 0.0, slope, 16.0 * slope]));
    assert_eq!(Bspx::read(&listed_brushes(lump.clone())).names().count(), 1);
    listed_brushes(lump)
}

const CONTENTS_SOLID_LEAF: i16 = -2;

/// How far along x a box of 8 by 8 by 24 gets towards the wedge, with its feet at the floor.
fn along_wedge(geomtype: f32) -> f32 {
    let file = wedge();
    let mut map = bsp(&MapSpec::default());
    map.bytes = &file;
    let mut host = TestHost::new(&MapSpec::default(), vec![body()]);
    host.collision = Collision::for_profile(&map, ftes());
    let shaped = FteBody {
        geomtype,
        ..FteBody::default()
    };
    host.fte.insert(1, shaped);
    let size = Bounds::new(Vec3::new(-4.0, -4.0, -12.0), Vec3::new(4.0, 4.0, 12.0));
    let line = ([100.0, 8.0, 20.0], [-100.0, 8.0, 20.0]);
    stop(&host, size, line, 1).x()
}

// spec FTEBI-47.2: brushes that a map lists stand for its hulls, which would stop this in the floor
// spec FTEBI-47.3: a pillar with round ends gets further along a slope than a box does
#[test]
fn a_map_that_lists_brushes_stops_a_mover_by_them() {
    let (boxed, round) = (along_wedge(0.0), along_wedge(3.0));
    // The box's lower corner is at the slope: 4 out and 8 up.
    assert!((boxed - 12.0).abs() < 0.1, "{boxed}");
    assert!(round < boxed - 1.0, "{round}");
}

// spec FTEBI-21.5: a map that is built again while it runs keeps FTE's world
#[test]
fn a_map_built_again_has_ftes_world() {
    let spec = MapSpec {
        submodels: vec![([-8.0; 3], [8.0; 3])],
        ..MapSpec::default()
    };
    let map = bsp(&spec);
    let mut old = Collision::for_profile(&map, ftes());
    old.add_brush(5, &map);
    let listed = |submodel: qs_bsp::Submodel| submodel.get().checked_add(2);
    let built = Collision::rebuilt(&map, listed, &old);
    let has_faces = |modelindex: f32| built.surfaces(modelindex).is_some();
    assert_eq!(
        [1.0, 2.0, 3.0, 5.0].map(has_faces),
        [true, false, true, true]
    );
    let ids = Collision::new(&map);
    assert!(
        Collision::rebuilt(&map, listed, &ids)
            .surfaces(1.0)
            .is_none()
    );
}

/// A map that [`told_by_hull`] makes, with a mover 32 wide and 72 high that asks for `hull`.
fn asks_for(hull: f32) -> TestHost {
    let corner = Vec3::new(16.0, 16.0, 36.0);
    let mover = Body {
        bounds: Bounds::new(-corner, corner),
        ..body()
    };
    let spec = told_by_hull(BspVersion::Valve, [36.0, 32.0, 18.0]);
    let mut host = host(&spec, vec![mover]);
    let asking = FteBody {
        hull,
        ..FteBody::default()
    };
    host.fte.insert(1, asking);
    host
}

// spec PRULE-2.22: the hull of a mover
// spec FTEBI-21.2: an entity asks for a hull of the map in its `hull`, which a program's own move
// does not use
#[test]
fn an_entity_asks_for_a_hull() {
    let size = body_of(&asks_for(0.0), 1).bounds;
    let fall = |hull: f32, kind: MoveKind| {
        let host = asks_for(hull);
        let (start, end) = (Vec3::new(0.0, 0.0, 200.0), Vec3::new(0.0, 0.0, -200.0));
        let line = (start, size.mins(), size.maxs(), end);
        let trace = sv_move(&host, line, kind, Some(1)).unwrap();
        (trace.endpos.z() + size.mins().z()).round()
    };
    let floors = [0.0, 1.0, 2.0, 3.0, 4.0].map(|hull| fall(hull, MoveKind::Normal));
    assert_eq!(floors, [10.0, 0.0, 10.0, 20.0, 30.0]);
    let own = stop(
        &asks_for(4.0),
        size,
        ([0.0, 0.0, 200.0], [0.0, 0.0, -200.0]),
        1,
    );
    assert_eq!((own.z() + size.mins().z()).round(), 10.0);
}

fn body_of(host: &TestHost, n: usize) -> Body {
    host.bodies[n]
}

// spec FTEBI-21.10: the kinds of move that the engine itself asks for
#[test]
fn the_engines_own_moves_have_their_kinds() {
    let at = |x: f32, flags: i32| Body {
        origin: Vec3::new(x, 0.0, 50.0),
        flags,
        ..body()
    };
    let mut host = host(&MapSpec::default(), vec![at(0.0, 0), at(200.0, FL_MONSTER)]);
    link(&mut host, 1);
    link(&mut host, 2);
    let meets = |x: f32, kind: MoveKind| {
        // 20 to the side of a box that is 16 wide each way: the missile's own box is 15 more.
        let y = if kind == MoveKind::Missile { 20.0 } else { 0.0 };
        let (start, end) = (Vec3::new(x + 90.0, y, 50.0), Vec3::new(x - 90.0, y, 50.0));
        let line = (start, Vec3::ZERO, Vec3::ZERO, end);
        sv_move(&host, line, kind, None).unwrap().ent
    };
    assert_eq!(meets(0.0, MoveKind::Normal), Some(1));
    assert_eq!(meets(0.0, MoveKind::NoMonsters), None);
    assert_eq!(meets(0.0, MoveKind::Missile), None);
    assert_eq!(meets(200.0, MoveKind::Missile), Some(2));
    assert_eq!(meets(200.0, MoveKind::Phase), None);
}

// spec FTEBI-21.13: what stops nothing is stuck only in the map, and for id in a box as well
#[test]
fn a_ghost_is_not_stuck_in_a_box() {
    let ghost = |z: f32| Body {
        solid: Solid::Not,
        origin: Vec3::new(0.0, 0.0, z),
        ..body()
    };
    let solid = Body {
        origin: Vec3::new(0.0, 0.0, 50.0),
        ..body()
    };
    let bodies = vec![ghost(50.0), solid, ghost(-50.0), solid];
    let stuck = |mut host: TestHost| {
        for n in 1..=4 {
            link(&mut host, n);
        }
        [1, 2, 3].map(|n| test_entity_position(&host, n).unwrap())
    };
    let spec = MapSpec::default();
    assert_eq!(stuck(host(&spec, bodies.clone())), [false, true, true]);
    assert_eq!(stuck(TestHost::new(&spec, bodies)), [true, true, true]);
}

// spec FTEBI-21.6: a free entity is not linked
#[test]
fn a_free_entity_is_not_linked() {
    let free = Body {
        free: true,
        origin: Vec3::new(0.0, 0.0, 50.0),
        ..body()
    };
    let mut host = host(&MapSpec::default(), vec![free]);
    link(&mut host, 1);
    assert_eq!(host.bodies[1].abs, body().abs);
}

// spec FTEBI-21.8, FTEBI-21.9: 5 is a corpse in Quake, and in Hexen II it is a thing that a move
// goes on through corpses for
#[test]
fn hexen2_has_no_corpses() {
    let five = Body {
        solid: Solid::Corpse,
        origin: Vec3::new(0.0, 0.0, 50.0),
        ..body()
    };
    let line = ([100.0, 0.0, 50.0], [-100.0, 0.0, 50.0]);
    let met_by = |game: Game, solid: Solid| {
        let mover = Body { solid, ..body() };
        let mut host = host(&MapSpec::default(), vec![five, mover]);
        let profile = GameProfile::new(game, Engine::Fteqw).unwrap();
        host.collision = Collision::for_profile(&bsp(&MapSpec::default()), profile);
        link(&mut host, 1);
        stop(&host, Bounds::at(Vec3::ZERO), line, 2).x() > -99.0
    };
    // A trigger is stopped by bodies, and not by corpses.
    assert!(!met_by(Game::Quake, Solid::Trigger));
    assert!(!met_by(Game::Quake, Solid::Corpse));
    assert!(met_by(Game::Hexen2, Solid::Trigger));
    assert!(met_by(Game::Quake, Solid::BBox));
}

// spec FTEBI-21.9: what is filled as a corpse is stops a mover of `solid` 5 in Hexen II alone
#[test]
fn a_corpse_passes_what_is_filled_as_one() {
    let met_by_five = |game: Game| {
        let filled = Body {
            origin: Vec3::new(0.0, 0.0, 50.0),
            ..body()
        };
        let mover = Body {
            solid: Solid::Corpse,
            ..body()
        };
        let mut host = host(&MapSpec::default(), vec![filled, mover]);
        let profile = GameProfile::new(game, Engine::Fteqw).unwrap();
        host.collision = Collision::for_profile(&bsp(&MapSpec::default()), profile);
        let corpse = FteBody {
            skin: -19.0,
            ..FteBody::default()
        };
        host.fte.insert(1, corpse);
        link(&mut host, 1);
        let line = ([100.0, 0.0, 50.0], [-100.0, 0.0, 50.0]);
        stop(&host, Bounds::at(Vec3::ZERO), line, 2).x() > -99.0
    };
    assert_eq!([Game::Quake, Game::Hexen2].map(met_by_five), [false, true]);
}

// spec FTEBI-21.8: a move that starts in an entity and leaves it names the entity
#[test]
fn a_move_out_of_an_entity_names_it() {
    let solid = Body {
        origin: Vec3::new(0.0, 0.0, 50.0),
        ..body()
    };
    let mut host = host(&MapSpec::default(), vec![solid]);
    link(&mut host, 1);
    let (start, end) = (Vec3::new(0.0, 0.0, 50.0), Vec3::new(100.0, 0.0, 50.0));
    let line = (start, Vec3::ZERO, Vec3::ZERO, end);
    let trace = sv_move(&host, line, MoveKind::Normal, None).unwrap();
    assert!(trace.startsolid && !trace.allsolid);
    assert_eq!(trace.ent, Some(1));
    let floor = Vec3::new(200.0, 0.0, -10.0);
    let line = (floor, Vec3::ZERO, Vec3::ZERO, Vec3::new(200.0, 0.0, 50.0));
    let out_of_the_map = sv_move(&host, line, MoveKind::Normal, None).unwrap();
    assert!(out_of_the_map.startsolid && !out_of_the_map.allsolid);
    assert_eq!(out_of_the_map.ent, Some(0));
}

// spec FTEBI-21.2: the hull that a mover asks for is the map's alone
#[test]
fn an_entity_is_met_by_the_hull_of_the_movers_size() {
    let platform = Body {
        solid: Solid::Bsp,
        pusher: true,
        modelindex: 2.0,
        origin: Vec3::new(0.0, 0.0, 50.0),
        ..body()
    };
    let size = body_of(&asks_for(0.0), 1).bounds;
    let mover = Body {
        bounds: size,
        ..body()
    };
    let spec = MapSpec {
        submodels: vec![([-64.0, -64.0, 0.0], [64.0, 64.0, 16.0])],
        ..told_by_hull(BspVersion::Valve, [36.0, 32.0, 18.0])
    };
    let mut host = host(&spec, vec![mover, platform]);
    let asking = FteBody {
        hull: 1.0,
        ..FteBody::default()
    };
    host.fte.insert(1, asking);
    link(&mut host, 2);
    let (start, end) = (Vec3::new(0.0, 0.0, 200.0), Vec3::new(0.0, 0.0, 60.0));
    let line = (start, size.mins(), size.maxs(), end);
    let trace = sv_move(&host, line, MoveKind::Normal, Some(1)).unwrap();
    // The platform's floor is 10 up for the hull of its size, and 0 up for a point's.
    assert_eq!((trace.endpos.z() + size.mins().z()).round(), 60.0);
}

// spec FTEBI-21.3: a part of a move that is past a plane is not looked for on the near side of it
#[test]
fn a_move_past_a_corner_is_not_stopped() {
    // Solid is where x is above 0 and y below 0.
    let spec = MapSpec {
        planes: vec![
            plane([1.0, 0.0, 0.0], 0.0, 0),
            plane([0.0, 1.0, 0.0], 0.0, 1),
        ],
        nodes: vec![node(0, [1, -2]), node(1, [-2, -1])],
        ..MapSpec::default()
    };
    let host = host(&spec, Vec::new());
    let point = Bounds::at(Vec3::ZERO);
    let past = [-10.0, -5.0, 0.0];
    assert_eq!(
        stop(&host, point, ([10.0, 10.0, 0.0], past), 0),
        Vec3::from(past)
    );
    let into = stop(&host, point, ([10.0, 10.0, 0.0], [5.0, -10.0, 0.0]), 0);
    assert!((0.0..0.1).contains(&into.y()), "{into:?}");
}

// spec WORLD-5.2, FTEBI-21.6: what a box may meet is found in id's halves on each side that the
// box goes past, and in the squares of FTE's grid that it is over
#[test]
fn what_is_near_is_found_by_either_engine() {
    let at = |x: f32, y: f32| Body {
        origin: Vec3::new(x, y, 50.0),
        ..body()
    };
    // The world is split at x 0, and each half at y -250.
    let bodies = vec![
        at(0.0, 0.0),
        at(300.0, 0.0),
        at(-300.0, 0.0),
        at(300.0, -400.0),
    ];
    let spec = MapSpec::default();
    let near = |mut host: TestHost| {
        for n in 1..=4 {
            link(&mut host, n);
        }
        [
            ([-400.0, -500.0], [400.0, 400.0]),
            ([0.0, 0.0], [20.0, 20.0]),
            ([-20.0, 0.0], [0.0, 20.0]),
            ([10.0, -400.0], [20.0, -300.0]),
        ]
        .map(|([left, low], [right, high])| {
            let reach = Bounds::new(Vec3::new(left, low, 0.0), Vec3::new(right, high, 100.0));
            let mut found = host.collision.linked_near(reach);
            found.sort_unstable();
            found
        })
    };
    let ids = near(TestHost::new(&spec, bodies.clone()));
    assert_eq!(ids, [vec![1, 2, 3, 4], vec![1, 2], vec![1, 3], vec![1, 4]]);
    let ftes = near(host(&spec, bodies));
    assert_eq!(ftes, [vec![1, 2, 3, 4], vec![1], vec![1], vec![]]);
}
