// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's world (H2-11).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp_const,
    reason = "test code: a failed unwrap or index is a failed test; results are exact"
)]

use qc_progs::Game;
use qs_bsp::{
    BSP_H2_HULL2_MINS, BSP_H2_HULL3_MINS, BSP_H2_HULL4_MINS, BSP_H2_HULL5_MINS, BSP_HULL1_MINS,
    BspFormat,
};
use qs_units::{Bounds, Vec3};

use super::super::{HULL2, HullSet, Plane};
use super::{
    Body, CONTENTS_EMPTY, CONTENTS_SOLID, CONTENTS_WATER, Collision, CollisionError, Effect,
    FL_MONSTER, MapSpec, MoveKind, Mover, Solid, TestHost, Trace, body, bsp, hull_for_entity, link,
    link_edict, node, plane, recursive_hull_check, sv_move, trigger_at, world,
};

/// The default map, for Hexen II.
fn hexen2() -> MapSpec {
    MapSpec {
        format: BspFormat::Hexen2,
        ..MapSpec::default()
    }
}

/// A host on `spec` with `bodies` linked.
fn linked(spec: &MapSpec, bodies: Vec<Body>) -> TestHost {
    let count = bodies.len();
    let mut host = TestHost::new(spec, bodies);
    for n in 1..=count {
        link(&mut host, n);
    }
    host
}

/// The player's box.
const PLAYER: Bounds = Bounds::new(Vec3::new(-16.0, -16.0, -24.0), Vec3::new(16.0, 16.0, 32.0));

/// A box of `mins` to `maxs` moved from `from` to `to` past `pass`.
fn boxed(
    host: &TestHost,
    size: Bounds,
    (from, to): (Vec3, Vec3),
    kind: MoveKind,
    pass: Option<usize>,
) -> Trace {
    sv_move(host, (from, size.mins(), size.maxs(), to), kind, pass).unwrap()
}

// spec H2-11.1: Hexen II's hulls 1 to 5 walk the clipnodes with H2-10.3's boxes, hulls 6 and
// 7 have no clipnodes, and Quake reads any hull past 2 as hull 2
#[test]
fn hexen2_hulls_by_index() {
    let map = bsp(&hexen2());
    let set = HullSet::new(&map);
    let heads = map.models[0].headnode;
    assert_eq!(set.format(), BspFormat::Hexen2);
    assert_eq!(set.hull(0, &heads).clip_mins, Vec3::ZERO);
    assert_eq!(set.hull(1, &heads).clip_mins, Vec3::from(BSP_HULL1_MINS));
    assert_eq!(set.hull(2, &heads).clip_mins, Vec3::from(BSP_H2_HULL2_MINS));
    assert_eq!(set.hull(3, &heads).clip_mins, Vec3::from(BSP_H2_HULL3_MINS));
    assert_eq!(set.hull(4, &heads).clip_mins, Vec3::from(BSP_H2_HULL4_MINS));
    assert_eq!(set.hull(5, &heads).clip_mins, Vec3::from(BSP_H2_HULL5_MINS));
    // Hulls 1 to 5 share the clipnodes: the floor at z = 24.
    for hull in 1..=5 {
        let hull = set.hull(hull, &heads);
        assert_eq!(
            hull.point_contents(0, Vec3::new(0.0, 0.0, 30.0)).unwrap(),
            -1
        );
        assert_eq!(
            hull.point_contents(0, Vec3::new(0.0, 0.0, 20.0)).unwrap(),
            -2
        );
    }
    for hull in [6, 7] {
        let hull = set.hull(hull, &heads);
        assert!(matches!(
            hull.point_contents(0, Vec3::ZERO),
            Err(CollisionError::BadNode(_))
        ));
        assert_eq!(hull.point_contents(CONTENTS_EMPTY, Vec3::ZERO).unwrap(), -1);
    }
    let quake = bsp(&MapSpec::default());
    let quake = HullSet::new(&quake);
    assert_eq!(quake.format(), BspFormat::Quake);
    assert_eq!(quake.hull(5, &heads).clip_mins, HULL2.mins());
}

/// The hull Hexen II's world clips the box `size` with for `mover`, and the offset.
fn pick(size: Bounds, mover: &Mover) -> Result<([f32; 3], [f32; 3]), CollisionError> {
    let collision = Collision::new(&bsp(&hexen2()));
    let mut ent = world();
    ent.origin = Vec3::new(5.0, 6.0, 7.0);
    let (hull, offset) =
        hull_for_entity(&ent, collision.model(1.0), collision.sets(), size, mover)?;
    Ok((hull.hull().clip_mins.get(), offset.get()))
}

// spec H2-11.2: a box's size picks Hexen II's hull 0, 4 (in a world whose first spawnflag is
// set), 3, 1 or 5
// spec PRULE-1.15: Hexen II's picks one of six hulls by size
#[test]
fn hexen2_picks_a_hull_by_size() {
    let mover = Mover::default();
    let mins_of = |size: Bounds, mover: &Mover| pick(size, mover).unwrap().0;
    assert_eq!(
        mins_of(Bounds::new(Vec3::splat(-1.4), Vec3::splat(1.4)), &mover),
        [0.0; 3]
    );
    assert_eq!(
        mins_of(Bounds::new(Vec3::splat(-1.5), Vec3::splat(1.5)), &mover),
        BSP_H2_HULL3_MINS
    );
    let pentacles = Mover {
        world_spawnflags: 1,
        ..mover
    };
    assert_eq!(
        mins_of(Bounds::new(Vec3::splat(-4.0), Vec3::splat(4.0)), &pentacles),
        BSP_H2_HULL4_MINS
    );
    assert_eq!(
        mins_of(Bounds::new(Vec3::splat(-4.5), Vec3::splat(4.5)), &pentacles),
        BSP_H2_HULL3_MINS
    );
    let other_flags = Mover {
        world_spawnflags: 2,
        ..mover
    };
    assert_eq!(
        mins_of(
            Bounds::new(Vec3::splat(-4.0), Vec3::splat(4.0)),
            &other_flags
        ),
        BSP_H2_HULL3_MINS
    );
    // Half a player: 32 wide, 28 high at most.
    let half = Bounds::new(Vec3::new(-16.0, -16.0, -14.0), Vec3::new(16.0, 16.0, 14.0));
    assert_eq!(mins_of(half, &mover), BSP_H2_HULL3_MINS);
    let taller = Bounds::new(Vec3::new(-16.0, -16.0, -14.0), Vec3::new(16.0, 16.0, 14.5));
    assert_eq!(mins_of(taller, &mover), BSP_HULL1_MINS);
    assert_eq!(mins_of(PLAYER, &mover), BSP_HULL1_MINS);
    let wider = Bounds::new(Vec3::new(-16.5, -16.0, -24.0), Vec3::new(16.0, 16.0, 32.0));
    assert_eq!(mins_of(wider, &mover), BSP_H2_HULL5_MINS);
    // Only x's width counts.
    let deep = Bounds::new(Vec3::new(-16.0, -40.0, -10.0), Vec3::new(16.0, 40.0, 10.0));
    assert_eq!(mins_of(deep, &mover), BSP_H2_HULL3_MINS);
}

// spec H2-11.2: `move_ent`'s `hull`, less one and truncated, names the hull; one past the
// eight is an error
#[test]
fn hexen2_picks_the_hull_an_entity_names() {
    let named = |hull: f32| {
        pick(
            PLAYER,
            &Mover {
                hull,
                ..Mover::default()
            },
        )
    };
    assert_eq!(named(3.0).unwrap().0, BSP_H2_HULL2_MINS);
    assert_eq!(named(5.0).unwrap().0, BSP_H2_HULL4_MINS);
    assert_eq!(named(1.0).unwrap().0, [0.0; 3]);
    // 0.5 - 1 truncates to 0, and 3.9 - 1 to 2.
    assert_eq!(named(0.5).unwrap().0, [0.0; 3]);
    assert_eq!(named(3.9).unwrap().0, BSP_H2_HULL2_MINS);
    assert_eq!(named(8.0).unwrap().0, [0.0; 3]);
    assert!(matches!(named(9.0), Err(CollisionError::NoSuchHull(8))));
    assert!(matches!(named(-1.0), Err(CollisionError::NoSuchHull(-2))));
    assert_eq!(
        CollisionError::NoSuchHull(8).to_string(),
        "hull 8 is past the eight hulls"
    );
    // The offset centres the box on the named hull: clip_mins less mins, plus the origin.
    assert_eq!(named(3.0).unwrap().1, [-3.0, -2.0, 11.0]);
}

// spec H2-11.2: a monster's box is not moved across, only up or down
#[test]
fn hexen2_keeps_a_monsters_box_in_place() {
    let monster = Mover {
        flags: FL_MONSTER,
        ..Mover::default()
    };
    let narrow = Bounds::new(Vec3::new(-10.0, -10.0, -24.0), Vec3::new(10.0, 10.0, 32.0));
    assert_eq!(pick(narrow, &Mover::default()).unwrap().1, [-1.0, 0.0, 7.0]);
    assert_eq!(pick(narrow, &monster).unwrap().1, [5.0, 6.0, 7.0]);
    // A box moved only up or down keeps its height.
    let low = Bounds::new(Vec3::new(-16.0, -16.0, -20.0), Vec3::new(16.0, 16.0, 36.0));
    assert_eq!(pick(low, &monster).unwrap().1, [5.0, 6.0, 3.0]);
    // Only x moved: y is cleared with it.
    let shifted = Bounds::new(Vec3::new(-15.0, -16.0, -24.0), Vec3::new(17.0, 16.0, 32.0));
    assert_eq!(pick(shifted, &monster).unwrap().1, [5.0, 6.0, 7.0]);
    // Quake moves a monster's box as any other.
    let collision = Collision::new(&bsp(&MapSpec::default()));
    let (_, offset) = hull_for_entity(
        &world(),
        collision.model(1.0),
        collision.sets(),
        narrow,
        &monster,
    )
    .unwrap();
    assert_eq!(offset, Vec3::new(-6.0, -6.0, 0.0));
}

/// A general plane, the normal (0.6, 0.8, 0), through the origin.
fn slanted() -> Plane {
    plane(
        [
            f32::from_bits(0x3f19_999a),
            f32::from_bits(0x3f4c_cccd),
            0.0,
        ],
        0.0,
        3,
    )
}

/// A point on [`slanted`] that floats put on its front and doubles a hair behind it.
fn on_the_edge() -> [f32; 3] {
    [
        f32::from_bits(0x3e12_4925),
        f32::from_bits(0xbddb_6db8),
        0.0,
    ]
}

// spec H2-11.3: Hexen II places a point against a general plane in doubles
// spec PRULE-1.18: Hexen II's takes the distance in double
#[test]
fn hexen2_places_points_in_double() {
    let spec = MapSpec {
        planes: vec![slanted()],
        nodes: vec![node(0, [-2, -1])],
        ..hexen2()
    };
    let p = on_the_edge();
    assert_eq!(slanted().distance(p), 0.0);
    assert!(slanted().distance_double(p) < 0.0);
    let hexen2_map = bsp(&spec);
    let set = HullSet::new(&hexen2_map);
    let hull = set.hull(0, &[0]);
    assert_eq!(
        hull.point_contents(0, Vec3::from(p)).unwrap(),
        CONTENTS_SOLID
    );
    let quake_map = bsp(&MapSpec {
        format: BspFormat::Quake,
        ..spec.clone()
    });
    let quake = HullSet::new(&quake_map);
    assert_eq!(
        quake
            .hull(0, &[0])
            .point_contents(0, Vec3::from(p))
            .unwrap(),
        -1
    );
    // The line check reads the plane the same way: from just in front, the move to the point
    // is cut short in Hexen II and made whole in Quake.
    let start = [p[0] + 1.0, p[1] + 1.0, 0.0];
    let mut trace = Trace::new(Vec3::from(p));
    recursive_hull_check(&hull, 0, (Vec3::from(start), Vec3::from(p)), &mut trace).unwrap();
    assert!(trace.fraction < 1.0);
    let mut trace = Trace::new(Vec3::from(p));
    recursive_hull_check(
        &quake.hull(0, &[0]),
        0,
        (Vec3::from(start), Vec3::from(p)),
        &mut trace,
    )
    .unwrap();
    assert_eq!(trace.fraction, 1.0);
}

// spec H2-11.3: an impact on the back of a plane takes its normal negated, a zero component -0
#[test]
fn hexen2_negates_an_impact_plane() {
    // Solid in front of the floor, open behind it.
    let spec = |format| MapSpec {
        nodes: vec![node(0, [-1, -2])],
        format,
        ..MapSpec::default()
    };
    let up = |format| {
        let map = bsp(&spec(format));
        let set = HullSet::new(&map);
        let mut trace = Trace::new(Vec3::new(0.0, 0.0, 10.0));
        let line = (Vec3::new(0.0, 0.0, -10.0), Vec3::new(0.0, 0.0, 10.0));
        recursive_hull_check(&set.hull(0, &[0]), 0, line, &mut trace).unwrap();
        trace.plane
    };
    let negated = up(BspFormat::Hexen2);
    assert_eq!(negated.normal, Vec3::new(0.0, 0.0, -1.0));
    assert!(negated.normal.x().is_sign_negative() && negated.normal.y().is_sign_negative());
    assert_eq!(negated.dist, -0.0);
    let quake = up(BspFormat::Quake);
    assert!(quake.normal.x().is_sign_positive() && quake.normal.y().is_sign_positive());
    // A box hull in a Hexen II world is walked as Hexen II walks one.
    let mut host = linked(&spec(BspFormat::Hexen2), vec![body()]);
    host.bodies[1].origin = Vec3::new(0.0, 0.0, 100.0);
    link(&mut host, 1);
    let from_below = (Vec3::new(0.0, 0.0, 50.0), Vec3::new(0.0, 0.0, 150.0));
    let open_world = linked(&hexen2(), vec![host.bodies[1]]);
    let trace = boxed(
        &open_world,
        Bounds::at(Vec3::ZERO),
        from_below,
        MoveKind::Normal,
        None,
    );
    assert_eq!(trace.ent, Some(1));
    assert!(trace.plane.normal.x().is_sign_negative());
    let quake_world = linked(&MapSpec::default(), vec![host.bodies[1]]);
    let trace = boxed(
        &quake_world,
        Bounds::at(Vec3::ZERO),
        from_below,
        MoveKind::Normal,
        None,
    );
    assert!(trace.plane.normal.x().is_sign_positive());
}

/// A brush model on `*1`, which shares the world's floor, raised to z = 200.
fn platform() -> Body {
    Body {
        solid: Solid::Bsp,
        pusher: true,
        modelindex: 2.0,
        origin: Vec3::new(0.0, 0.0, 200.0),
        bounds: Bounds::new(Vec3::splat(-100.0), Vec3::splat(100.0)),
        size: Vec3::splat(200.0),
        ..body()
    }
}

/// [`hexen2`] with `*1`.
fn with_platform(format: BspFormat) -> MapSpec {
    MapSpec {
        submodels: vec![([-100.0; 3], [100.0; 3])],
        format,
        ..MapSpec::default()
    }
}

// spec H2-11.4: the world is clipped for the entity passed, each other entity for itself
#[test]
fn hexen2_clips_each_entity_for_its_own_move_ent() {
    let crouching = Body {
        hull: 4.0,
        origin: Vec3::new(500.0, 0.0, 500.0),
        ..body()
    };
    let host = linked(&hexen2(), vec![crouching]);
    let down = (Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO);
    // The player's box takes hull 1, standing on the floor at 24.
    let alone = boxed(&host, PLAYER, down, MoveKind::Normal, None);
    assert_eq!(alone.endpos, Vec3::new(0.0, 0.0, 24.03125));
    // Passed an entity that names hull 4, the box is clipped in hull 3, 12 higher.
    let passed = boxed(&host, PLAYER, down, MoveKind::Normal, Some(1));
    assert_eq!(passed.endpos, Vec3::new(0.0, 0.0, 36.031_254));
    // Quake reads no hull.
    let quake = linked(&MapSpec::default(), vec![crouching]);
    let passed = boxed(&quake, PLAYER, down, MoveKind::Normal, Some(1));
    assert_eq!(passed.endpos, Vec3::new(0.0, 0.0, 24.03125));
    // The platform is clipped with its own hull, not the passed entity's.
    let onto = (Vec3::new(0.0, 0.0, 400.0), Vec3::new(0.0, 0.0, 210.0));
    let host = linked(
        &with_platform(BspFormat::Hexen2),
        vec![platform(), crouching],
    );
    let trace = boxed(&host, PLAYER, onto, MoveKind::Normal, Some(2));
    assert_eq!(trace.ent, Some(1));
    assert_eq!(trace.endpos, Vec3::new(0.0, 0.0, 224.03125));
    let mut named = platform();
    named.hull = 4.0;
    let host = linked(&with_platform(BspFormat::Hexen2), vec![named, crouching]);
    let trace = boxed(&host, PLAYER, onto, MoveKind::Normal, None);
    assert_eq!(trace.endpos, Vec3::new(0.0, 0.0, 236.03125));
    // Each entity's own hull and flags, so a monster's box is kept in place for it.
    let monster = Body {
        flags: FL_MONSTER,
        hull: 3.0,
        ..body()
    };
    let own = Mover::default().for_entity(&monster);
    assert_eq!((own.hull, own.flags), (3.0, FL_MONSTER));
}

// spec H2-11.4: the touch and clip walks go down an area node's back before its front
// spec PRULE-1.17: Hexen II's goes down the back child first
#[test]
fn hexen2_walks_area_nodes_back_first() {
    let triggers = vec![
        trigger_at(Vec3::new(600.0, 0.0, 0.0)),
        trigger_at(Vec3::new(-600.0, 0.0, 0.0)),
    ];
    let mut wide = body();
    wide.bounds = Bounds::new(
        Vec3::new(-700.0, -16.0, -16.0),
        Vec3::new(700.0, 16.0, 16.0),
    );
    for (format, order) in [
        (BspFormat::Hexen2, [(2, 3), (1, 3)]),
        (BspFormat::Quake, [(1, 3), (2, 3)]),
    ] {
        let spec = MapSpec {
            format,
            ..MapSpec::default()
        };
        let mut host = linked(&spec, triggers.clone());
        host.bodies.push(wide);
        link_edict(&mut host, 3, true).unwrap();
        assert_eq!(host.touched, order, "{format:?}");
    }
    // Two boxes the move starts in: the first the walk reaches leaves the trace all solid,
    // and the walk stops there.
    let east = Body {
        origin: Vec3::new(600.0, 0.0, 50.0),
        ..body()
    };
    let west = Body {
        origin: Vec3::new(-600.0, 0.0, 50.0),
        ..body()
    };
    let still = (Vec3::new(0.0, 0.0, 50.0), Vec3::new(0.0, 0.0, 50.0));
    for (format, first) in [(BspFormat::Hexen2, 2), (BspFormat::Quake, 1)] {
        let spec = MapSpec {
            format,
            ..MapSpec::default()
        };
        let host = linked(&spec, vec![east, west]);
        let trace = boxed(&host, wide.bounds, still, MoveKind::Normal, None);
        assert!(trace.allsolid, "{format:?}");
        assert_eq!(trace.ent, Some(first), "{format:?}");
    }
}

// spec H2-11.4: a trigger in the clipping list is an error that names its classname
#[test]
fn hexen2_names_a_trigger_in_the_clip_list() {
    for (format, message) in [
        (BspFormat::Hexen2, "Trigger in clipping list (entity 1)"),
        (BspFormat::Quake, "Trigger in clipping list"),
    ] {
        let spec = MapSpec {
            format,
            ..MapSpec::default()
        };
        let mut host = TestHost::new(&spec, vec![trigger_at(Vec3::new(0.0, 0.0, 50.0))]);
        link(&mut host, 1);
        host.collision.area.insert_at(1, 0, false);
        let line = (Vec3::new(-100.0, 0.0, 50.0), Vec3::new(100.0, 0.0, 50.0));
        let error = sv_move(
            &host,
            (line.0, Vec3::ZERO, Vec3::ZERO, line.1),
            MoveKind::Normal,
            None,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), message);
    }
}

// spec H2-11.5: a turned brush model links with a box it fills at any angle
// spec PRULE-1.16: Hexen II's links a turned brush model by its turned box
#[test]
fn hexen2_links_a_turned_brush_model_with_room_to_turn() {
    let lopsided = Body {
        bounds: Bounds::new(Vec3::new(-10.0, -20.0, -5.0), Vec3::new(30.0, 5.0, 5.0)),
        origin: Vec3::new(1.0, 2.0, 3.0),
        ..platform()
    };
    let abs = |format, angles, solid| {
        let spec = with_platform(format);
        let mut host = linked(&spec, Vec::new());
        host.bodies.push(Body {
            angles,
            solid,
            ..lopsided
        });
        link(&mut host, 1);
        (host.bodies[1].abs.mins(), host.bodies[1].abs.maxs())
    };
    let turned = (Vec3::new(-30.0, -29.0, -28.0), Vec3::new(32.0, 33.0, 34.0));
    let straight = (Vec3::new(-10.0, -19.0, -3.0), Vec3::new(32.0, 8.0, 9.0));
    let hexen2 = BspFormat::Hexen2;
    assert_eq!(abs(hexen2, [0.0, 0.5, 0.0], Solid::Bsp), turned);
    assert_eq!(abs(hexen2, [-0.5, 0.0, 0.0], Solid::Bsp), turned);
    assert_eq!(abs(hexen2, [0.0, 0.0, 90.0], Solid::Bsp), turned);
    assert_eq!(abs(hexen2, [0.0; 3], Solid::Bsp), straight);
    assert_eq!(abs(hexen2, [0.0, 0.5, 0.0], Solid::BBox), straight);
    assert_eq!(abs(BspFormat::Quake, [0.0, 0.5, 0.0], Solid::Bsp), straight);
}

/// The world model, turned to `angles`, clipping a point moved from `from` to `to`.
fn through_turned(format: BspFormat, angles: [f32; 3], (from, to): (Vec3, Vec3)) -> Trace {
    let collision = Collision::new(&bsp(&MapSpec {
        format,
        ..MapSpec::default()
    }));
    let ent = Body { angles, ..world() };
    Mover::default()
        .clip_move_to_entity(
            (0, &ent),
            collision.model(1.0),
            collision.sets(),
            (from, Vec3::ZERO, Vec3::ZERO, to),
        )
        .unwrap()
}

// spec H2-11.5: a brush model turned more than a degree on some axis clips the move in its own
// frame, and turns the end and the plane back
// spec PRULE-1.16: Hexen II's clips in the brush model's frame
#[test]
fn hexen2_clips_a_turned_brush_model_in_its_frame() {
    // Rolled over, the floor faces down: a move up from below hits it from beneath.
    let up = (Vec3::new(0.0, 0.0, -100.0), Vec3::new(0.0, 0.0, 20.0));
    let rolled = through_turned(BspFormat::Hexen2, [0.0, 0.0, 180.0], up);
    assert!(!rolled.startsolid);
    assert!(rolled.fraction < 1.0);
    assert!(
        (rolled.endpos.z() + 0.031_25).abs() < 1e-4,
        "{:?}",
        rolled.endpos
    );
    assert!(
        (rolled.plane.normal.z() + 1.0).abs() < 1e-4,
        "{:?}",
        rolled.plane
    );
    assert_eq!(rolled.ent, Some(0));
    // Turned exactly one degree, or in Quake, it is not turned: the move starts in the solid
    // below the floor and leaves it.
    for (format, angles) in [
        (BspFormat::Hexen2, [0.0, 0.0, 1.0]),
        (BspFormat::Hexen2, [-1.0, 1.0, 0.0]),
        (BspFormat::Quake, [0.0, 0.0, 180.0]),
    ] {
        let straight = through_turned(format, angles, up);
        assert!(straight.startsolid, "{format:?} {angles:?}");
        assert_eq!(straight.fraction, 1.0, "{format:?} {angles:?}");
        assert_eq!(straight.endpos, up.1);
    }
    // Turned only on yaw, the floor stays a floor, and a move that misses it is not turned
    // back.
    let yawed = through_turned(
        BspFormat::Hexen2,
        [0.0, 45.0, 0.0],
        (Vec3::new(1.0, 2.0, 50.0), Vec3::new(3.0, 4.0, 60.0)),
    );
    assert_eq!(yawed.fraction, 1.0);
    assert_eq!(yawed.endpos, Vec3::new(3.0, 4.0, 60.0));
    let down = through_turned(
        BspFormat::Hexen2,
        [0.0, 45.0, 0.0],
        (Vec3::new(10.0, 0.0, 10.0), Vec3::new(10.0, 0.0, -10.0)),
    );
    assert!(down.fraction < 1.0);
    assert!((down.endpos.x() - 10.0).abs() < 1e-4, "{:?}", down.endpos);
    assert!(down.endpos.y().abs() < 1e-4, "{:?}", down.endpos);
    assert!(
        (down.plane.normal.z() - 1.0).abs() < 1e-6,
        "{:?}",
        down.plane
    );
    // Pitched past a degree, the floor rises across a long move just above it; pitched by
    // exactly one degree either way, the model is not turned and the move misses it.
    let skim = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(500.0, 0.0, 1.0));
    let pitched = through_turned(BspFormat::Hexen2, [-1.5, 0.0, 0.0], skim);
    assert!(pitched.fraction < 1.0, "{pitched:?}");
    for pitch in [1.0, -1.0] {
        let level = through_turned(BspFormat::Hexen2, [pitch, 0.0, 0.0], skim);
        assert_eq!(level.fraction, 1.0, "{pitch}");
    }
}

// spec H2-11.6: Hexen II's progs pass MOVE_WATER as 3 and MOVE_PHASE as 4
#[test]
fn hexen2_move_kinds() {
    assert_eq!(MoveKind::from_int(3, Game::Hexen2), MoveKind::Water);
    assert_eq!(MoveKind::from_int(4, Game::Hexen2), MoveKind::Phase);
    assert_eq!(MoveKind::from_int(1, Game::Hexen2), MoveKind::NoMonsters);
    assert_eq!(MoveKind::from_int(2, Game::Hexen2), MoveKind::Missile);
    assert_eq!(MoveKind::from_int(5, Game::Hexen2), MoveKind::Normal);
    for game in [Game::Quake, Game::QuakeWorld] {
        assert_eq!(MoveKind::from_int(3, game), MoveKind::Normal);
        assert_eq!(MoveKind::from_int(4, game), MoveKind::Normal);
    }
    assert_eq!(MoveKind::default(), MoveKind::Normal);
}

// spec H2-11.6: a MOVE_WATER move that would end out of water does not move
#[test]
fn hexen2_water_moves_stay_in_water() {
    let flooded = MapSpec {
        leafs: vec![CONTENTS_SOLID, CONTENTS_WATER],
        ..hexen2()
    };
    let line = (Vec3::new(0.0, 0.0, 100.0), Vec3::new(0.0, 0.0, 50.0));
    let point = Bounds::at(Vec3::ZERO);
    let host = linked(&hexen2(), Vec::new());
    let dry = boxed(&host, point, line, MoveKind::Water, None);
    assert_eq!(dry.fraction, 0.0);
    assert_eq!(dry.endpos, line.0);
    assert_eq!(dry.ent, Some(0));
    let wet = boxed(
        &linked(&flooded, Vec::new()),
        point,
        line,
        MoveKind::Water,
        None,
    );
    assert_eq!(wet.fraction, 1.0);
    assert_eq!(wet.endpos, line.1);
    // A current is water.
    let current = MapSpec {
        leafs: vec![CONTENTS_SOLID, -9],
        ..hexen2()
    };
    let swept = boxed(
        &linked(&current, Vec::new()),
        point,
        line,
        MoveKind::Water,
        None,
    );
    assert_eq!(swept.fraction, 1.0);
    // A move cut short in water ends where it hit.
    let into_floor = (Vec3::new(0.0, 0.0, 100.0), Vec3::new(0.0, 0.0, -100.0));
    let floored = boxed(
        &linked(&flooded, Vec::new()),
        point,
        into_floor,
        MoveKind::Water,
        None,
    );
    assert_eq!(floored.endpos, Vec3::new(0.0, 0.0, 0.031_25));
    // Any other kind, or in Quake, moves.
    let normal = boxed(&host, point, line, MoveKind::Normal, None);
    assert_eq!(normal.fraction, 1.0);
    let quake = linked(&MapSpec::default(), Vec::new());
    assert_eq!(
        boxed(&quake, point, line, MoveKind::Water, None).fraction,
        1.0
    );
    // An offset box ends where it started, in the world's frame.
    let player = boxed(&host, PLAYER, line, MoveKind::Water, None);
    assert_eq!(player.endpos, line.0);
}

// spec H2-11.6: MOVE_PHASE passes all but brush models, and meets a monster with the ±15 box
#[test]
fn hexen2_phase_moves_pass_monsters() {
    let in_the_way = Body {
        origin: Vec3::new(100.0, 0.0, 50.0),
        ..body()
    };
    let across = (Vec3::new(0.0, 0.0, 50.0), Vec3::new(200.0, 0.0, 50.0));
    let point = Bounds::at(Vec3::ZERO);
    let host = linked(&hexen2(), vec![in_the_way]);
    assert_eq!(
        boxed(&host, point, across, MoveKind::Phase, None).fraction,
        1.0
    );
    assert_eq!(
        boxed(&host, point, across, MoveKind::Normal, None).ent,
        Some(1)
    );
    // A brush model flagged a monster is met with the ±15 box: hull 1, the box 9 lower, so a
    // line 10 above its floor starts in it.
    let monster = Body {
        flags: FL_MONSTER,
        ..platform()
    };
    let host = linked(&with_platform(BspFormat::Hexen2), vec![monster]);
    let over = (Vec3::new(-50.0, 0.0, 210.0), Vec3::new(50.0, 0.0, 210.0));
    let phased = boxed(&host, point, over, MoveKind::Phase, None);
    assert!(phased.startsolid);
    assert_eq!(phased.ent, Some(1));
    let skimmed = boxed(&host, point, over, MoveKind::NoMonsters, None);
    assert!(!skimmed.startsolid);
    assert_eq!(skimmed.fraction, 1.0);
}

// spec PRULE-1.20: Hexen II's touch loop goes on past an unlinked trigger
// spec H2-11.7: a touch that unlinks the next trigger moves the walk on past it, unless the
// touch linked an entity with its triggers first
#[test]
fn hexen2_touch_walk_follows_link_next() {
    let triggers = vec![trigger_at(Vec3::ZERO); 3];
    let far = Body {
        origin: Vec3::new(0.0, 300.0, 0.0),
        ..body()
    };
    let bodies = [triggers, vec![body(), far]].concat();
    for (format, effects, touched) in [
        (
            BspFormat::Hexen2,
            vec![(1, Effect::Unlink(2))],
            vec![(1, 4), (3, 4)],
        ),
        (BspFormat::Quake, vec![(1, Effect::Unlink(2))], vec![(1, 4)]),
        (
            BspFormat::Hexen2,
            vec![(1, Effect::Link(5)), (1, Effect::Unlink(2))],
            vec![(1, 4)],
        ),
        // Unlinking another entity leaves the walk as it was.
        (
            BspFormat::Hexen2,
            vec![(1, Effect::Unlink(5))],
            vec![(1, 4), (2, 4), (3, 4)],
        ),
        // The last trigger taking itself out ends the walk.
        (
            BspFormat::Hexen2,
            vec![(3, Effect::Unlink(3))],
            vec![(1, 4), (2, 4), (3, 4)],
        ),
    ] {
        let spec = MapSpec {
            format,
            ..MapSpec::default()
        };
        let mut host = TestHost::new(&spec, bodies.clone());
        for n in [1, 2, 3, 5] {
            link(&mut host, n);
        }
        host.effects = effects.clone();
        link_edict(&mut host, 4, true).unwrap();
        assert_eq!(host.touched, touched, "{format:?} {effects:?}");
    }
}
