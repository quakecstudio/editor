// SPDX-License-Identifier: GPL-3.0-or-later

//! The bots' graph through a compiled room, and their minds on edicts made for each rule.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp_const,
    reason = "test code: a failed unwrap or index is a failed test, and the values are exact"
)]

use std::sync::LazyLock;

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_map_gen::playable::{Doorway, Ground, Mover, Moves, Skill, Touch, Wading};
use qs_sim::collision::Collision;
use qs_sim::spawn::{Deathmatch, Inhibit};
use qs_sim::{Body, BotSkill, ClientId, GameBody, Motion, Team, UserCmd};
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::aim::{FIRE_CONE, angle_between};
use crate::mind::apart;
use crate::walk::{REACHED_ACROSS, is_walked, under};
use crate::{
    Aim, Ammo, BotRng, Bots, Graph, Leap, Mind, Mode, Progress, Reach, Stride, Swim, View, Walk,
    Weapons, choose, follow_need,
};

mod hexen2;

/// A frame of 1/72 of a second.
const FRAME: f64 = 1.0 / 72.0;
/// The bot's slot in these tests, edict 2.
const SLOT: usize = 1;
/// `FL_CLIENT` and `FL_MONSTER`.
const CLIENT: f32 = 8.0;
const MONSTER: f32 = 32.0;
/// `FL_ONGROUND`.
const ON_GROUND: f32 = 512.0;
/// `IT_SHOTGUN`, `IT_SUPER_SHOTGUN`, `IT_ROCKET_LAUNCHER` and `IT_AXE`.
const SHOTGUN: f32 = 1.0;
const SUPER_SHOTGUN: f32 = 2.0;
const ROCKETS: f32 = 32.0;
const AXE: f32 = 4096.0;

fn rock() -> Surface {
    Surface {
        texture: b"rock".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    }
}

fn cuboid(min: [f64; 3], max: [f64; 3]) -> Brush {
    Brush::cuboid(
        DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
        &rock(),
    )
    .unwrap()
}

fn entity(classname: &str, pairs: &[(&str, &str)], brushes: Vec<Brush>) -> Entity {
    let mut entity = Entity::new();
    entity.set(b"classname", classname.as_bytes()).unwrap();
    for (key, value) in pairs {
        entity.set(key.as_bytes(), value.as_bytes()).unwrap();
    }
    entity.items.extend(brushes.into_iter().map(Item::Brush));
    entity
}

/// A sealed room from x -512 to 512 and y -128 to 128, its floor at 0, with the start at its west end,
/// `world` in it and `entities`.
fn sealed(world: Vec<Brush>, entities: Vec<Entity>) -> Vec<u8> {
    let (long, wide, high, wall) = (512.0, 128.0, 256.0, 16.0);
    let (far, side) = (long + wall, wide + wall);
    let mut brushes = vec![
        cuboid([-far, -side, -64.0], [far, side, 0.0]),
        cuboid([-far, -side, high], [far, side, high + wall]),
        cuboid([-far, -side, 0.0], [-long, side, high]),
        cuboid([long, -side, 0.0], [far, side, high]),
        cuboid([-long, -side, 0.0], [long, -wide, high]),
        cuboid([-long, wide, 0.0], [long, side, high]),
    ];
    brushes.extend(world);
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    let start = [("origin", "-400 0 24")];
    file.push_entity(entity("info_player_start", &start, Vec::new()));
    for entity in entities {
        file.push_entity(entity);
    }
    file.to_bytes()
}

/// The shapes of the brush models of the map `bsp`.
fn collision(bsp: &[u8]) -> Collision {
    Collision::new(&Bsp::read(bsp, BspLoader::default()).unwrap())
}

/// The shapes of a map with no brush models of its own.
static NO_SHAPES: LazyLock<Collision> =
    LazyLock::new(|| collision(&compiled(&sealed(Vec::new(), Vec::new()))));

/// A sealed room from x -512 to 512: the start at its west end, a wall at x 0 to 16 with a door
/// in it that opens upward when touched, then a lift (`func_plat`) from x 192 to 320 that
/// rises 128 to a floor at that height across the east end.
fn lift_and_door() -> Vec<u8> {
    let (long, wide, high, wall) = (512.0, 128.0, 384.0, 16.0);
    let brushes = vec![
        cuboid(
            [-long - wall, -wide - wall, -64.0],
            [long + wall, wide + wall, -48.0],
        ),
        cuboid(
            [-long - wall, -wide - wall, high],
            [long + wall, wide + wall, high + wall],
        ),
        cuboid(
            [-long - wall, -wide - wall, -48.0],
            [-long, wide + wall, high],
        ),
        cuboid(
            [long, -wide - wall, -48.0],
            [long + wall, wide + wall, high],
        ),
        cuboid([-long, -wide - wall, -48.0], [long, -wide, high]),
        cuboid([-long, wide, -48.0], [long, wide + wall, high]),
        // The floor west of the lift, the lift's shaft and the high floor east of it.
        cuboid([-long, -wide, -48.0], [192.0, wide, 0.0]),
        cuboid([192.0, -wide, -48.0], [320.0, wide, -16.0]),
        cuboid([320.0, -wide, -48.0], [long, wide, 128.0]),
        // The wall with the doorway.
        cuboid([0.0, -wide, 0.0], [16.0, -32.0, high]),
        cuboid([0.0, 32.0, 0.0], [16.0, wide, high]),
        cuboid([0.0, -32.0, 128.0], [16.0, 32.0, high]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-400 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "info_player_deathmatch",
        &[("origin", "448 0 152")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "func_door",
        &[("angle", "-1")],
        vec![cuboid([0.0, -32.0, 0.0], [16.0, 32.0, 128.0])],
    ));
    file.push_entity(entity(
        "func_plat",
        &[("height", "128")],
        vec![cuboid([192.0, -wide, 120.0], [320.0, wide, 128.0])],
    ));
    file.to_bytes()
}

fn compiled(map: &[u8]) -> Vec<u8> {
    qs_map_bsp::Compiler::default()
        .compile(map, None)
        .unwrap()
        .bsp
}

/// A sealed room from x -512 to 512: the start on its floor at 0 in the west, a shaft 8 deep from
/// x -64 to 64, a ledge 96 high east of it, and at the ledge's height over the shaft a raised plat
/// that comes down to a player under it (`func_new_plat`, `PLAT2`).
fn under_a_plat() -> Vec<u8> {
    let (long, wide, high, wall) = (512.0, 64.0, 256.0, 16.0);
    let floor = |from: f64, to: f64, top: f64| cuboid([from, -wide, -48.0], [to, wide, top]);
    let brushes = vec![
        cuboid(
            [-long - wall, -wide - wall, -64.0],
            [long + wall, wide + wall, -48.0],
        ),
        cuboid(
            [-long - wall, -wide - wall, high],
            [long + wall, wide + wall, high + wall],
        ),
        cuboid([-long - wall, -wide, -48.0], [-long, wide, high]),
        cuboid([long, -wide, -48.0], [long + wall, wide, high]),
        cuboid(
            [-long - wall, -wide - wall, -48.0],
            [long + wall, -wide, high],
        ),
        cuboid(
            [-long - wall, wide, -48.0],
            [long + wall, wide + wall, high],
        ),
        floor(-long, -64.0, 0.0),
        floor(-64.0, 64.0, -8.0),
        floor(64.0, long, 96.0),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-400 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "func_new_plat",
        &[("spawnflags", "16"), ("height", "96")],
        vec![cuboid([-64.0, -wide, 88.0], [64.0, wide, 96.0])],
    ));
    file.to_bytes()
}

/// The graph of [`under_a_plat`]'s room.
fn plat_graph() -> Graph {
    Bots::graph_of(
        &compiled(&under_a_plat()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap()
}

// spec BOT-2.15: an arch that can be broken takes up the places in its posts and none between them,
// though its box is over both, and a door that is shot open takes up none
#[test]
fn a_brush_that_breaks_takes_up_its_own_shape() {
    let arch = vec![
        cuboid([-208.0, -128.0, 0.0], [-192.0, -40.0, 96.0]),
        cuboid([-208.0, 40.0, 0.0], [-192.0, 128.0, 96.0]),
        cuboid([-208.0, -40.0, 80.0], [-192.0, 40.0, 96.0]),
    ];
    let bsp = compiled(&sealed(
        Vec::new(),
        vec![entity("breakable_brush", &[], arch)],
    ));
    let graph = Bots::graph_of(&bsp, BspFormat::Quake, quake(Deathmatch::Off)).unwrap();
    let shapes = collision(&bsp);
    let body = |classname: &[u8]| Body {
        classname: classname.to_vec(),
        solid: 4.0,
        flags: 0.0,
        takedamage: 1.0,
        modelindex: 2.0,
        abs: Bounds::new(
            Vec3::new(-209.0, -129.0, -1.0),
            Vec3::new(-191.0, 129.0, 97.0),
        ),
        ..body(9, Vec3::ZERO)
    };
    let is_free = |classname: &[u8], at: Vec3| {
        let away = crate::away(
            &graph,
            &[body(classname)],
            &self::body(1, Vec3::ZERO),
            &shapes,
        );
        graph.nearest_free(at, &away) == graph.nearest(at)
    };
    assert!(
        is_free(b"breakable_brush", Vec3::new(-200.0, 0.0, 24.0)),
        "between"
    );
    for side in [-80.0, 80.0] {
        let post = Vec3::new(-200.0, side, 24.0);
        assert!(!is_free(b"breakable_brush", post), "in a post, {side}");
        for opened in [&b"door"[..], b"door_rotating", b"func_button"] {
            assert!(is_free(opened, post), "{side}");
        }
    }
}

// spec BOT-2.15: a route goes round a tombstone that stands on it, and through it where there is no
// other way; a thing that flies, that may be walked through or that is a step high is not gone round,
// nor a monster
#[test]
fn a_route_goes_round_a_standing_thing() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let thing = |half: f32, top: f32| Body {
        solid: 2.0,
        flags: 0.0,
        abs: Bounds::new(
            Vec3::new(-300.0 - half, -half, -1.0),
            Vec3::new(-300.0 + half, half, top),
        ),
        ..body(9, Vec3::new(-300.0, 0.0, 0.0))
    };
    let nearest = |thing: Body| {
        let away = crate::away(&graph, &[thing], &self::body(1, Vec3::ZERO), &NO_SHAPES);
        let place = |x: f32| graph.nearest(Vec3::new(x, 0.0, 24.0)).unwrap();
        let route = graph
            .route_avoiding(place(-400.0), place(-200.0), &away, Wading::Through)
            .unwrap();
        let points = route.points().iter();
        points.fold(f32::INFINITY, |near, point| {
            near.min(apart(*point, Vec3::new(-300.0, 0.0, 24.0)).0)
        })
    };
    let tombstone = thing(25.0, 61.0);
    assert!(nearest(tombstone.clone()) >= 48.0);
    assert!(nearest(thing(200.0, 61.0)) < 16.0, "wall to wall");
    assert!(nearest(thing(25.0, 19.0)) < 16.0, "a step high");
    let on_top = Vec3::new(-300.0, 0.0, 60.0 + 24.0);
    let bodies = [tombstone.clone()];
    let away = crate::away(&graph, &bodies, &self::body(1, Vec3::ZERO), &NO_SHAPES);
    let start = crate::route_start(&graph, &bodies, on_top, &away).unwrap();
    assert!(
        apart(graph.point(start).unwrap(), on_top).0 >= 48.0,
        "off its top"
    );
    let hexen2s = Body {
        solid: 3.0,
        ..tombstone.clone()
    };
    assert!(nearest(hexen2s) >= 48.0);
    for (takedamage, gone_round) in [(1.0, true), (0.0, false)] {
        let brush = Body {
            solid: 4.0,
            takedamage,
            // No model of the map: its box is all there is to go by.
            modelindex: 0.0,
            ..tombstone.clone()
        };
        assert_eq!(nearest(brush) >= 48.0, gone_round, "breaks: {takedamage}");
    }
    for (solid, flags, speed) in [(1.0, 0.0, 0.0), (3.0, 32.0, 0.0), (2.0, 0.0, 100.0)] {
        let other = Body {
            solid,
            flags,
            velocity: Vec3::new(speed, 0.0, 0.0),
            ..tombstone.clone()
        };
        assert!(nearest(other) < 16.0, "{solid} {flags} {speed}");
    }
}

/// Under [`under_a_plat`]'s plat, where the graph's route rides it.
const UNDER: Vec3 = Vec3::new(32.0, 0.0, 16.0);

/// Where a walker told to go to `to` stands in [`under_a_plat`]'s room while the plat is raised.
fn on_the_floor(to: Vec3) -> Vec3 {
    let floor = if to.x().abs() < 64.0 { 16.0 } else { 24.0 };
    to.with_z(floor)
}

// spec BOT-4.8: a walk that starts under the plat it rides goes back, once it has called it, to a
// place 128 from it that its route never was at, and then to the plat again
#[test]
fn a_walk_from_under_a_plat_goes_clear_of_it() {
    let graph = plat_graph();
    let under = body(2, UNDER);
    let ledge = graph.nearest(Vec3::new(300.0, 0.0, 120.0)).unwrap();
    let route = graph.route(graph.nearest(UNDER).unwrap(), ledge).unwrap();
    let points = route.points().to_vec();
    assert!(
        points
            .iter()
            .all(|&point| apart(point, UNDER).0 < 128.0 || point.z() > 100.0),
        "{points:?}"
    );
    let mut walk = Walk::after(Walk::default(), points.clone(), 0.0);
    walk.start_clear(&graph);
    assert_eq!(walk.next_place(), Some(points[0]), "the route's start");
    for time in [0.0, 0.2, 0.4] {
        assert_eq!(stride_at(&mut walk, time, &under), None, "called at {time}");
    }
    let mut at = UNDER;
    for _ in 0..40 {
        if let Some(to) = stride_at(&mut walk, 0.5, &body(2, at)) {
            at = on_the_floor(to);
        }
    }
    let away = apart(at, UNDER).0;
    assert!(
        (128.0..160.0).contains(&away),
        "it waits clear of it: {at:?}"
    );
    let back = stride_at(&mut walk, 5.0, &body(2, at)).unwrap();
    assert!(apart(back, UNDER).0 <= away, "back to it: {back:?}");
    // A route clear of the plat before it rides it is as it was, and so is one that rides none.
    let from = graph.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
    let route = graph.route(from, ledge).unwrap();
    let mut walk = Walk::new(route.points().to_vec());
    walk.start_clear(&graph);
    assert_eq!(walk.route(), route.points());
    let mut level = Walk::new(vec![UNDER, Vec3::new(-60.0, 0.0, 24.0)]);
    level.start_clear(&graph);
    assert_eq!(level.route().len(), 2, "no plat");
    // Nor is a jump's height a plat's, however high up it is.
    for up in [48.0, 49.0] {
        let mut jump = Walk::new(vec![
            Vec3::new(32.0, 0.0, 16.0),
            Vec3::new(40.0, 0.0, 16.0 + up),
        ]);
        jump.start_clear(&graph);
        assert_eq!(jump.route().len() > 2, up > 48.0, "{up} up");
    }
}

// spec BOT-4.8: a bot that chooses its route again while it calls a plat goes on with the call
#[test]
fn a_bot_choosing_again_goes_on_with_its_call() {
    let graph = plat_graph();
    let launcher = Body {
        origin: Vec3::new(300.0, 0.0, 96.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let mut moves = |at: Vec3, time: f64| {
        let bodies = [body(2, at), launcher.clone()];
        let seen = view(&bodies[0], &bodies, &[], time);
        let cmd = mind.decide(&seen, Some(&graph), &Weapons::id());
        (cmd, mind.route().to_vec())
    };
    let (_, route) = moves(Vec3::new(-400.0, 0.0, 24.0), 0.0);
    for &place in route.iter().take_while(|place| place.z() < 100.0) {
        let time = if place.x() < 0.0 { 0.1 } else { 3.8 };
        moves(on_the_floor(place), time);
    }
    // It comes under it at 3.8, and chooses again 4 seconds after it first chose, 0.2 into the
    // call.
    let mut stands = |time: f64| {
        let (cmd, _) = moves(UNDER, time);
        cmd.forward == 0.0 && cmd.side == 0.0
    };
    for time in [3.8, 4.0, 4.05] {
        assert!(stands(time), "it calls the plat at {time}");
    }
    // Called since 3.8 it goes back by 4.3, which a call made anew at 4.0 would not yet have had.
    assert!(
        [4.11, 4.15, 4.2, 4.25, 4.28]
            .into_iter()
            .any(|time| !stands(time)),
        "it steps clear"
    );
}

// spec BOT-4.10: a walker whose route drops down a plat's shaft waits off the plat's trigger while
// the plat is up, steps onto it as it goes down, and then turns to the next place
#[test]
fn a_walk_waits_at_the_top_of_a_plat_and_rides_it_down() {
    let graph = plat_graph();
    let rim = Vec3::new(88.0, 0.0, 152.0);
    let (drop, across) = (Vec3::new(40.0, 0.0, 8.0), Vec3::new(0.0, 0.0, 8.0));
    let plat = |top: f32, speed: f32| Body {
        classname: b"plat".to_vec(),
        abs: Bounds::new(
            Vec3::new(-64.0, -64.0, top - 8.0),
            Vec3::new(64.0, 64.0, top),
        ),
        velocity: Vec3::new(0.0, 0.0, speed),
        nextthink: 1.0,
        ..body(3, Vec3::ZERO)
    };
    let start = Vec3::new(120.0, 0.0, 152.0);
    let mut walk = Walk::new(vec![start, rim, drop, across]);
    walk.advance(&body(2, start));
    let mut toward = |at: Vec3, plat: Body| {
        let me = body(2, at);
        walk.advance(&me);
        walk.watch_lifts(&graph, &[me.clone(), plat], &me);
        stride_at(&mut walk, 0.0, &me)
    };
    let on_top = Vec3::new(50.0, 0.0, 152.0);
    let near = Vec3::new(62.0, 0.0, 152.0);
    for (held, speed) in [("at its top", 0.0), ("on its way up", 150.0)] {
        // spec BOT-4.23: it waits close by, 4 short of the trigger's reach.
        assert_eq!(toward(rim, plat(128.0, speed)), Some(drop), "{held}");
        assert_eq!(toward(near, plat(128.0, speed)), None, "{held}");
        assert_eq!(toward(on_top, plat(128.0, speed)), Some(rim), "{held}");
    }
    assert_eq!(toward(rim, plat(120.0, -150.0)), Some(drop), "it goes down");
    let aboard = Vec3::new(40.0, 0.0, 144.0);
    assert_eq!(toward(aboard, plat(120.0, -150.0)), Some(across), "aboard");
}

// spec BOT-4.24: a walker that stands still at the foot of a step the graph has as 16 high, and that
// is 24 up from where it stands, jumps for it; one that moves, or stands under one no jump reaches,
// does not
#[test]
fn a_walk_caught_under_a_step_jumps_for_it() {
    let jumps = |up: f32, speed: f32| {
        let from = Vec3::new(0.0, 0.0, 8.0);
        let mut walk = Walk::new(vec![from, Vec3::new(30.0, 0.0, up)]);
        let me = Body {
            flags: 512.0,
            velocity: Vec3::new(speed, 0.0, 0.0),
            ..body(2, Vec3::ZERO)
        };
        walk.advance(&me);
        (0..12).any(|_| {
            matches!(
                walk.stride(&me),
                Some(Stride::Run {
                    leap: Leap::Jump,
                    ..
                })
            )
        })
    };
    assert!(jumps(24.0, 0.0), "caught");
    assert!(!jumps(24.0, 200.0), "it moves");
    assert!(!jumps(16.0, 0.0), "a step walks it up");
}

// spec BOT-4.22: a walker whose next place, at its own height, is on a plat's bottom waits with its
// box clear of the plat's column while the plat is at its top, on its way up or on its way down,
// steps back out from over the plat, and walks on once the plat is down
#[test]
fn a_walk_waits_at_the_foot_of_a_plat_that_is_up() {
    let graph = plat_graph();
    let plat = |top: f32, speed: f32, nextthink: f32| Body {
        classname: b"plat".to_vec(),
        abs: Bounds::new(
            Vec3::new(-64.0, -64.0, top - 8.0),
            Vec3::new(64.0, 64.0, top),
        ),
        velocity: Vec3::new(0.0, 0.0, speed),
        nextthink,
        ..body(3, Vec3::ZERO)
    };
    let (start, foot) = (Vec3::new(-120.0, 0.0, 24.0), Vec3::new(-88.0, 0.0, 24.0));
    let (bottom, across) = (Vec3::new(-40.0, 0.0, 16.0), Vec3::new(-8.0, 0.0, 16.0));
    let mut walk = Walk::new(vec![start, foot, bottom, across]);
    walk.advance(&body(2, start));
    let mut toward = |at: Vec3, plat: Body| {
        let me = body(2, at);
        walk.advance(&me);
        walk.watch_lifts(&graph, &[me.clone(), plat], &me);
        stride_at(&mut walk, 0.0, &me)
    };
    let in_trigger = Vec3::new(-58.0, 0.0, 24.0);
    for (held, top, speed) in [
        ("at its top", 96.0, 0.0),
        ("on its way up", 60.0, 150.0),
        ("on its way down", 60.0, -150.0),
    ] {
        assert_eq!(toward(foot, plat(top, speed, 1.0)), None, "{held}");
        assert_eq!(
            toward(in_trigger, plat(top, speed, 1.0)),
            Some(foot),
            "{held}"
        );
    }
    let on = toward(foot, plat(0.0, 0.0, 0.0));
    assert!(
        [Some(bottom), Some(across)].contains(&on),
        "it is down: {on:?}"
    );
    for speed in [150.0, -150.0] {
        let mut walk = Walk::new(vec![start, foot, bottom, across]);
        walk.advance(&body(2, start));
        let me = body(2, foot);
        walk.advance(&me);
        let moving = (0_u32..20).all(|half| {
            walk.watch_lifts(&graph, &[me.clone(), plat(60.0, speed, 1.0)], &me);
            walk.progress(f64::from(half) / 2.0, &me) != Progress::Stuck
        });
        assert!(moving, "not stuck while the plat moves at {speed}");
    }
}

// spec BOT-4.22: a walker that stands over a plat it is to stand clear of, with no place of its
// route behind it clear, steps out by the way the graph knows
#[test]
fn a_walk_backs_out_of_a_plat_it_is_to_stand_clear_of() {
    let graph = plat_graph();
    let plat = Body {
        classname: b"plat".to_vec(),
        abs: Bounds::new(Vec3::new(-64.0, -64.0, 88.0), Vec3::new(64.0, 64.0, 96.0)),
        nextthink: 1.0,
        ..body(3, Vec3::ZERO)
    };
    let in_trigger = Vec3::new(-50.0, 0.0, 24.0);
    let (bottom, across) = (Vec3::new(0.0, 0.0, 16.0), Vec3::new(40.0, 0.0, 16.0));
    let mut walk = Walk::new(vec![bottom, across]);
    let me = body(2, in_trigger);
    walk.advance(&me);
    walk.watch_lifts(&graph, &[me.clone(), plat], &me);
    let out = stride_at(&mut walk, 0.0, &me).unwrap();
    assert!(
        out.x() <= -64.0 - 20.0,
        "it steps out to the west, its box clear of the plat: {out:?}"
    );
}

/// Where a walker at `at`, under the plat of a lift that is up, makes for: in [`sealed`]'s room, a
/// plat 384 long and 112 wide from x -192 to 192 between rock, whose bottom is the room's floor,
/// with `beside` in the room.
fn out_from_under(at: Vec3, beside: Vec<Brush>) -> Option<Vec3> {
    let deck = cuboid([-192.0, -56.0, 112.0], [192.0, 56.0, 128.0]);
    let mut world = vec![
        cuboid([-192.0, -128.0, 0.0], [192.0, -56.0, 256.0]),
        cuboid([-192.0, 56.0, 0.0], [192.0, 128.0, 256.0]),
    ];
    world.extend(beside);
    let plat = entity("func_plat", &[("height", "128")], vec![deck]);
    let bsp = compiled(&sealed(world, vec![plat]));
    let graph = Bots::graph_of(&bsp, BspFormat::Quake, quake(Deathmatch::Off)).unwrap();
    let up = Body {
        classname: b"plat".to_vec(),
        abs: Bounds::new(
            Vec3::new(-193.0, -57.0, 111.0),
            Vec3::new(193.0, 57.0, 129.0),
        ),
        nextthink: 1.0,
        ..body(3, Vec3::ZERO)
    };
    let me = body(2, at);
    let mut walk = Walk::new(vec![at, at.with_z(at.z() + 128.0)]);
    walk.advance(&me);
    walk.watch_lifts(&graph, &[me.clone(), up], &me);
    stride_at(&mut walk, 0.0, &me)
}

// spec BOT-4.22: a walker under a plat it holds up steps out, however long the plat is, and not
// into slime or lava when another way out is dry
#[test]
fn a_walk_steps_out_from_under_a_long_plat_and_not_into_slime() {
    let middle = Vec3::new(-16.0, 0.0, 24.0);
    let out = out_from_under(middle, Vec::new()).unwrap();
    assert!(out.x() < -192.0 - 20.0, "west, the nearer end: {out:?}");
    // It starts between the first place clear of the column, at x -224, and the next one in.
    let slime = Brush::cuboid(
        DBounds::new(
            DVec3::new(-512.0, -128.0, 0.0),
            DVec3::new(-216.0, 128.0, 12.0),
        ),
        &Surface {
            texture: b"*slime0".to_vec(),
            ..rock()
        },
    )
    .unwrap();
    let out = out_from_under(middle, vec![slime]).unwrap();
    assert!(out.x() > 192.0 + 20.0, "east, away from the slime: {out:?}");
}

/// The graph of [`sealed`]'s room split by a wall at x 0, the start in the west and a teleporter 16
/// deep on a ledge `high` above the floor there, which sends a player east, where another that nothing
/// comes to sends it back.
fn teleporters(high: f64) -> Graph {
    let sends = |to: &str, min: [f64; 3], max: [f64; 3]| {
        entity(
            "trigger_teleport",
            &[("target", to)],
            vec![cuboid(min, max)],
        )
    };
    let end = |name: &str, origin: &str| {
        let keys = [("targetname", name), ("origin", origin)];
        entity("info_teleport_destination", &keys, Vec::new())
    };
    let map = sealed(
        vec![
            cuboid([0.0, -128.0, 0.0], [16.0, 128.0, 256.0]),
            cuboid([-232.0, -32.0, -48.0], [-200.0, 32.0, high]),
        ],
        vec![
            sends("east", [-224.0, -32.0, high], [-208.0, 32.0, high + 56.0]),
            end("east", "200 0 0"),
            sends("west", [192.0, 40.0, 0.0], [256.0, 48.0, 56.0]),
            end("west", "-400 64 0"),
        ],
    );
    Bots::graph_of(&compiled(&map), BspFormat::Quake, quake(Deathmatch::Off)).unwrap()
}

// spec BOT-4.12: a walker that came to the place before a teleporter walks on into the teleporter,
// jumping for one on a ledge, and to the place after the far end once it was sent there; one that
// passes a teleporter its route does not take walks past it
#[test]
fn a_walk_goes_on_into_a_teleporter() {
    for (high, leap) in [(0.0_f32, Leap::Run), (40.0, Leap::Jump)] {
        let graph = teleporters(high.into());
        let place = |x: f32| graph.nearest(Vec3::new(x, 0.0, 24.0)).unwrap();
        let route = graph.route(place(-400.0), place(300.0)).unwrap();
        let points = route.points();
        let sent: Vec<usize> = (1..points.len())
            .filter(|&n| graph.sent(points[n - 1], points[n]).is_some())
            .collect();
        assert_eq!(sent.len(), 1, "the route takes one teleporter: {sent:?}");
        let far = sent[0];
        let before = points[far - 1];
        let mut walk = Walk::new(points[far - 2..].to_vec());
        let mut stride = |at: Vec3| {
            let me = body(2, at);
            walk.advance(&me);
            walk.watch_lifts(&graph, std::slice::from_ref(&me), &me);
            let toward = match walk.stride(&me) {
                Some(Stride::Run { toward, leap, .. }) => Some((toward, leap)),
                Some(Stride::Wait) | None => None,
            };
            toward.unwrap()
        };
        let [x, y, z] = before.get();
        assert!(x < -224.0 - 16.0 && y.abs() < 48.0, "{before:?}");
        let (into, leapt) = stride(before);
        assert_eq!(into, stride(Vec3::new(x - 1.0, y, z)).0);
        assert!((-241.0..=-191.0).contains(&into.x()), "{into:?}");
        assert!((into.z() - high - 24.0).abs() < 1.0, "{into:?}");
        assert_eq!(leapt, leap, "{high} up");
        let (on, _) = stride(points[far]);
        assert!(points[far + 1..].contains(&on), "sent: {on:?}");
    }
}

// spec BOT-4.10: a walker that stands clear of a plat at its top is not stuck for four seconds, and
// is after them when the plat stays, its route chosen afresh meanwhile or not; one that cannot leave
// the trigger is stuck as anywhere
#[test]
fn a_walk_gives_up_on_a_plat_that_stays_up() {
    let graph = plat_graph();
    let plat = |speed: f32| Body {
        classname: b"plat".to_vec(),
        abs: Bounds::new(Vec3::new(-64.0, -64.0, 120.0), Vec3::new(64.0, 64.0, 128.0)),
        velocity: Vec3::new(0.0, 0.0, speed),
        nextthink: 1.0,
        ..body(3, Vec3::ZERO)
    };
    let (rim, on_top) = (Vec3::new(88.0, 0.0, 152.0), Vec3::new(50.0, 0.0, 152.0));
    let route = vec![Vec3::new(120.0, 0.0, 152.0), rim, Vec3::new(40.0, 0.0, 8.0)];
    // `chosen` is how many half seconds pass before the route is chosen afresh.
    let stuck_at = |at: Vec3, rises_until: f64, chosen: u32| {
        let mut walk = Walk::new(route.clone());
        let me = body(2, at);
        walk.advance(&body(2, Vec3::new(120.0, 0.0, 152.0)));
        walk.advance(&body(2, rim));
        (0_u32..40).find_map(|half| {
            let time = f64::from(half) / 2.0;
            if half % chosen == chosen - 1 {
                walk.follow(vec![rim, Vec3::new(40.0, 0.0, 8.0)], time);
                walk.advance(&me);
            }
            let speed = if time < rises_until { 150.0 } else { 0.0 };
            walk.watch_lifts(&graph, &[me.clone(), plat(speed)], &me);
            (walk.progress(time, &me) == Progress::Stuck).then_some(time)
        })
    };
    assert_eq!(stuck_at(rim, 0.0, 99), Some(5.5), "two past its last check");
    assert_eq!(
        stuck_at(rim, 3.0, 99),
        Some(8.5),
        "its way up is not counted"
    );
    assert_eq!(stuck_at(rim, 0.0, 8), Some(5.5), "a bot's choice");
    assert_eq!(stuck_at(rim, 0.0, 1), Some(5.5), "a chasing bot's choice");
    assert_eq!(stuck_at(on_top, 0.0, 99), Some(4.0), "held in the trigger");
}

// spec BOT-4.8: a walk asked for again once a plat it called has had its time to come down calls
// it again, and one asked for before goes on waiting
#[test]
fn a_walk_asked_again_long_after_calls_the_plat_again() {
    let (clear, floor) = (Vec3::new(0.0, 0.0, 24.0), Vec3::new(160.0, 0.0, 24.0));
    let route = vec![
        clear,
        floor,
        Vec3::new(160.0, 0.0, 38.0),
        Vec3::new(160.0, 0.0, 338.0),
    ];
    let under = body(2, floor);
    let mut walk = Walk::new(route.clone());
    walk.advance(&body(2, clear));
    assert_eq!(stride_at(&mut walk, 0.0, &under), None, "it calls the plat");
    let standing = walk.clone();
    assert_eq!(stride_at(&mut walk, 0.3, &under), None, "called, till 2.6");
    let again = |walk: &Walk, time: f64| {
        let mut walk = Walk::after(walk.clone(), route.clone(), time);
        walk.advance(&body(2, clear));
        (stride_at(&mut walk, time, &under), walk)
    };
    let (soon, mut soon_walk) = again(&walk, 2.5);
    assert_eq!(soon, None, "it waits on");
    assert_eq!(stride_at(&mut soon_walk, 2.5, &under), Some(clear));
    for (before, time) in [(&walk, 0.3 + 2.0 + 0.3), (&walk, 8.0), (&standing, 0.4)] {
        let (stride, mut walk) = again(before, time);
        assert_eq!(stride, None, "it calls it again at {time}");
        assert_eq!(stride_at(&mut walk, time + 0.2, &under), None);
        for _ in 0..2 {
            assert_eq!(stride_at(&mut walk, time + 0.4, &under), None);
        }
        assert_eq!(stride_at(&mut walk, time + 0.4, &under), Some(clear));
    }
    // On another level nothing is called yet.
    let mut gone = walk;
    gone.forget_call();
    let (stride, mut gone) = again(&gone, 1.0);
    assert_eq!(stride, None);
    assert_eq!(stride_at(&mut gone, 1.2, &under), None, "under it anew");
}

// spec BOT-4.8: the place a ledge is jumped from, a step up, is not come to from the floor below
// it and is gone back to by a walker that fell there; from as high as it, in the air, in water and
// for a move that is no jump, it is come to as any place
#[test]
fn a_ledge_is_jumped_for_from_the_step_before_it() {
    let next = |climb: f32, at: f32, below: f32, flags: f32, waterlevel: f32| {
        let step = Vec3::new(0.0, 0.0, 24.0);
        let mut walk = Walk::new(vec![
            Vec3::new(-64.0, 0.0, 16.0),
            step,
            Vec3::new(0.0, 32.0, 24.0 + climb),
        ]);
        walk.advance(&body(2, Vec3::new(-64.0, 0.0, 16.0)));
        let me = |x: f32, z: f32| Body {
            flags,
            waterlevel,
            ..body(2, Vec3::new(x, 0.0, z))
        };
        walk.advance(&me(at, 24.0 - below));
        let first = walk.next_place().unwrap()[Axis::Y];
        walk.advance(&body(2, step));
        walk.advance(&me(at, 24.0 - below));
        (first, walk.next_place().unwrap()[Axis::Y])
    };
    let ground = body(2, Vec3::ZERO).flags;
    let (step, ledge) = ((0.0, 0.0), (32.0, 32.0));
    assert_eq!(next(40.0, -16.0, 8.0, ground, 0.0), step);
    assert_eq!(next(48.0, -16.0, 8.0, ground, 0.0), step);
    assert_eq!(next(40.0, -16.0, 1.5, ground, 0.0), step);
    assert_eq!(next(40.0, -16.0, 1.0, ground, 0.0), ledge, "as high");
    assert_eq!(next(19.0, -16.0, 8.0, ground, 0.0), step);
    let no_jump = next(18.0, -16.0, 30.0, ground, 0.0);
    assert_eq!(no_jump, (0.0, 32.0), "a step, no jump");
    assert_eq!(
        next(49.0, -16.0, 8.0, ground, 0.0),
        ledge,
        "no jump reaches it"
    );
    // A little below it, as beside it on a slope, a ledge any jump reaches is jumped for.
    assert_eq!(next(36.0, -16.0, 4.0, ground, 0.0), ledge, "in reach");
    assert_eq!(next(37.0, -16.0, 4.0, ground, 0.0), step, "out of it");
    assert_eq!(next(32.0, -16.0, 4.5, ground, 0.0), step, "lower");
    assert_eq!(next(40.0, -16.0, 8.0, ground, 1.0), ledge, "in water");
    // In the air it jumps on, once it has begun.
    assert_eq!(next(40.0, -16.0, 8.0, 0.0, 0.0), (0.0, 32.0));
}

// spec BOT-4.8: a walker beside the place a ledge is jumped from, too far below it, as on a slope
// across the move there, runs at the place and not along the move; as high as it, along the move
#[test]
fn a_walker_below_its_jump_runs_at_its_place() {
    let faces = |below: f32| {
        let step = Vec3::new(0.0, 0.0, 24.0);
        let mut walk = Walk::new(vec![
            Vec3::new(-64.0, 0.0, 24.0),
            step,
            Vec3::new(32.0, 0.0, 56.0),
        ]);
        walk.advance(&body(2, Vec3::new(-64.0, 0.0, 24.0)));
        match walk.stride(&body(2, Vec3::new(0.0, -10.0, 24.0 - below))) {
            Some(Stride::Run { yaw, .. }) => Some(yaw),
            Some(Stride::Wait) | None => None,
        }
    };
    assert_eq!(faces(8.0), Some(90.0), "up the slope to it");
    assert_eq!(faces(0.0), Some(0.0), "along the move");
}

// spec BOT-4.8: a walker whose jump for a ledge came down more than 24 across from the place it is
// jumped from goes back there; nearer, on the ledge, in the air, in water and for a step or a leap
// it goes on
#[test]
fn a_jump_that_fell_short_is_made_again_from_its_place() {
    let goes_on = |to: Vec3, at: Vec3, flags: f32, waterlevel: f32| {
        let mut walk = Walk::new(vec![
            Vec3::new(0.0, 0.0, 24.0),
            to,
            Vec3::new(0.0, 300.0, 24.0),
        ]);
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        assert_eq!(walk.next_place(), Some(to));
        walk.advance(&Body {
            flags,
            waterlevel,
            ..body(2, at)
        });
        walk.next_place() == Some(to)
    };
    let ground = body(2, Vec3::ZERO).flags;
    let ledge = Vec3::new(0.0, 32.0, 56.0);
    assert!(
        !goes_on(ledge, Vec3::new(-30.0, 0.0, 24.0), ground, 0.0),
        "beside it"
    );
    assert!(
        goes_on(ledge, Vec3::new(-24.0, 0.0, 24.0), ground, 0.0),
        "near it"
    );
    assert!(
        goes_on(ledge, Vec3::new(-30.0, 20.0, 38.0), ground, 0.0),
        "a step"
    );
    assert!(
        !goes_on(ledge, Vec3::new(-30.0, 20.0, 37.0), ground, 0.0),
        "more"
    );
    assert!(
        goes_on(ledge, Vec3::new(-30.0, 0.0, 24.0), 0.0, 0.0),
        "in the air"
    );
    assert!(
        goes_on(ledge, Vec3::new(-30.0, 0.0, 24.0), ground, 1.0),
        "in water"
    );
    assert!(goes_on(
        Vec3::new(0.0, 32.0, 42.0),
        Vec3::new(-30.0, 0.0, 18.0),
        ground,
        0.0
    ));
    assert!(goes_on(
        Vec3::new(0.0, 32.0, 73.0),
        Vec3::new(-30.0, 0.0, 24.0),
        ground,
        0.0
    ));
    assert!(goes_on(
        Vec3::new(0.0, 100.0, 56.0),
        Vec3::new(-30.0, 0.0, 24.0),
        ground,
        0.0
    ));
}

/// The yaw, from 0 to 360, a walker faces at `at` on its way from the origin to `to`, the whole
/// scene turned a quarter round to the left `turns` times and moved off the origin.
fn faces(to: Vec3, at: Vec3, velocity: [f32; 2], flags: f32, turns: u8) -> f32 {
    let turned = |[x, y]: [f32; 2]| (0..turns).fold([x, y], |[x, y], _| [-y, x]);
    let moved = |at: Vec3| {
        let [x, y, z] = at.get();
        let [x, y] = turned([x, y]);
        Vec3::new(x + 300.0, y - 700.0, z)
    };
    let [speed_x, speed_y] = turned(velocity);
    let me = Body {
        velocity: Vec3::new(speed_x, speed_y, 0.0),
        flags,
        ..body(2, moved(at))
    };
    let start = moved(Vec3::new(0.0, 0.0, 24.0));
    let mut walk = Walk::new(vec![start, moved(to)]);
    walk.advance(&body(2, start));
    let yaw = match walk.stride(&me) {
        Some(Stride::Run { yaw, .. }) => Some(yaw),
        Some(Stride::Wait) | None => None,
    };
    (yaw.unwrap() - 90.0 * f32::from(turns)).rem_euclid(360.0)
}

// spec BOT-4.8: in the air over a leap or on the way up to a ledge, a walker whose drift carries it
// more than 8 wide of the move's line turns square across the line, against the drift; near enough
// the line, on the ground, at 30 or less, or on a move that is no jump, it faces as it walks
#[test]
fn a_drift_is_taken_off_in_the_air() {
    /// What it does about its drift.
    #[derive(Debug, PartialEq)]
    enum Turn {
        Right,
        Left,
        Ahead,
        Back,
    }
    let turn = |to: Vec3, at: Vec3, velocity: [f32; 2], flags: f32| {
        let turns = [0, 1, 2, 3].map(|turns| match faces(to, at, velocity, flags, turns) {
            yaw if (269.9..270.1).contains(&yaw) => Turn::Right,
            yaw if (89.9..90.1).contains(&yaw) => Turn::Left,
            yaw if (90.0..270.0).contains(&yaw) => Turn::Back,
            _ => Turn::Ahead,
        });
        let [first, others @ ..] = turns;
        assert!(
            others.iter().all(|other| *other == first),
            "{first:?}, {others:?}"
        );
        first
    };
    let (gap, ground) = (Vec3::new(200.0, 0.0, 24.0), body(2, Vec3::ZERO).flags);
    let over = Vec3::new(100.0, 0.0, 60.0);
    // 36 up it falls for 0.3 seconds, in which 28 goes 8.4 across and 25 7.5.
    assert_eq!(turn(gap, over, [200.0, 28.0], 0.0), Turn::Right);
    assert_eq!(turn(gap, over, [200.0, -28.0], 0.0), Turn::Left);
    assert_eq!(turn(gap, over, [200.0, 25.0], 0.0), Turn::Ahead);
    assert_eq!(turn(gap, over, [200.0, -25.0], 0.0), Turn::Ahead);
    // Just past the place, which it can still go back to, it drifts as long.
    let beyond = Vec3::new(202.0, 0.0, 60.0);
    assert_eq!(turn(gap, beyond, [100.0, 28.0], 0.0), Turn::Right);
    assert_eq!(turn(gap, beyond, [100.0, 25.0], 0.0), Turn::Ahead);
    for exactly in [8.0, -8.0] {
        let yaw = faces(gap, Vec3::new(100.0, exactly, 60.0), [200.0, 0.0], 0.0, 0);
        assert!(yaw.min(360.0 - yaw) < 45.0, "8 wide is near enough: {yaw}");
    }
    assert_eq!(turn(gap, over, [200.0, 60.0], ground), Turn::Ahead);
    // Wide of the line already, and drifting back to it.
    let wide = Vec3::new(100.0, 20.0, 60.0);
    assert_eq!(turn(gap, wide, [200.0, 0.0], 0.0), Turn::Right);
    assert_eq!(turn(gap, wide, [200.0, -60.0], 0.0), Turn::Ahead);
    // Under the place it has 0.675 seconds in the air; at 30 or less toward it, as against a
    // ledge's face, it runs at the place, however it drifts.
    let under = Vec3::new(100.0, 0.0, 20.0);
    assert_eq!(turn(gap, under, [31.0, 12.1], 0.0), Turn::Right);
    assert_eq!(turn(gap, under, [31.0, 11.5], 0.0), Turn::Ahead);
    assert_eq!(turn(gap, over, [30.0, 60.0], 0.0), Turn::Ahead);
    // Past the far side of a gap, and of a ledge near by or 40 across, whose place it turns back
    // to.
    let past = |to: Vec3, by: f32| turn(to, Vec3::new(to.x() + by, 0.0, 80.0), [200.0, 60.0], 0.0);
    assert_eq!(past(gap, 30.0), Turn::Back, "its floor may end there");
    assert_eq!(past(Vec3::new(32.0, 0.0, 64.0), 30.0), Turn::Back);
    assert_eq!(past(Vec3::new(40.0, 0.0, 64.0), 30.0), Turn::Back);
    // Up a ledge, and not on a move as near that climbs a step or less.
    let up = Vec3::new(4.0, 0.0, 50.0);
    assert_eq!(
        turn(Vec3::new(32.0, 0.0, 64.0), up, [50.0, 60.0], 0.0),
        Turn::Right
    );
    assert_eq!(
        turn(Vec3::new(32.0, 0.0, 42.0), up, [50.0, 60.0], 0.0),
        Turn::Ahead
    );
    assert_eq!(
        turn(Vec3::new(40.0, 0.0, 24.0), up, [50.0, 60.0], 0.0),
        Turn::Ahead
    );
}

// spec BOT-4.8: a walker in the air whose speed carries it past a leap's place, farther than its
// route walks straight on from there, by more than 160 a second less takes off that, runs back
// along the line, and does not come to the place on the way over it; else it runs on
#[test]
fn a_leap_past_the_floor_there_is_is_braked() {
    /// The place next and the yaw, of a walker of `flags` on its way from the origin to a place 200
    /// on, and then to `places`, the whole scene turned and moved as for [`faces`].
    fn after(
        places: &[Vec3],
        at: Vec3,
        velocity: Vec3,
        flags: f32,
        turns: u8,
    ) -> (Option<Vec3>, f32) {
        let turned = |[x, y]: [f32; 2]| (0..turns).fold([x, y], |[x, y], _| [-y, x]);
        let moved = |at: Vec3| {
            let [x, y, z] = at.get();
            let [x, y] = turned([x, y]);
            Vec3::new(x + 300.0, y - 700.0, z)
        };
        let start = moved(Vec3::new(0.0, 0.0, 24.0));
        let places = places.iter().copied().map(moved);
        let mut walk = Walk::new([start, moved(PLACE)].into_iter().chain(places).collect());
        walk.advance(&body(2, start));
        let [speed_x, speed_y] = turned([velocity.x(), velocity.y()]);
        let me = Body {
            velocity: Vec3::new(speed_x, speed_y, velocity.z()),
            flags,
            ..body(2, moved(at))
        };
        walk.advance(&me);
        let yaw = match walk.stride(&me) {
            Some(Stride::Run { yaw, .. }) => Some(yaw),
            Some(Stride::Wait) | None => None,
        };
        let yaw = (yaw.unwrap() - 90.0 * f32::from(turns)).rem_euclid(360.0);
        (walk.next_place(), yaw)
    }
    /// The leap's place.
    const PLACE: Vec3 = Vec3::new(200.0, 0.0, 24.0);
    /// 36 up it falls in 0.3 seconds, in which 293 a second goes 88 on, 48 past the place from 40
    /// before it, and 160 a second goes 48.
    const AT: Vec3 = Vec3::new(160.0, 0.0, 60.0);
    let ground = body(2, Vec3::ZERO).flags;
    for turns in 0..4 {
        let back = |places: &[Vec3], at: Vec3, velocity: Vec3, flags: f32| {
            let (_, yaw) = after(places, at, velocity, flags, turns);
            (90.0..270.0).contains(&yaw)
        };
        let brakes =
            |places: &[Vec3], speed: f32| back(places, AT, Vec3::new(speed, 0.0, 0.0), 0.0);
        assert!(!brakes(&[], 265.0), "{turns}");
        assert!(brakes(&[], 268.0), "{turns}");
        assert!(
            !back(&[], AT, Vec3::new(295.0, 0.0, 0.0), ground),
            "{turns}"
        );
        // 48 more of floor straight on, up to 8 aside; none farther aside, past a gap or up a
        // ledge.
        for aside in [0.0, 8.0, -8.0] {
            let on = [16.0, 32.0, 48.0].map(|x| Vec3::new(200.0 + x, aside, 24.0));
            assert!(!brakes(&on, 425.0), "{turns}, {aside}");
            assert!(brakes(&on, 428.0), "{turns}, {aside}");
        }
        for aside in [
            Vec3::new(216.0, 9.0, 24.0),
            Vec3::new(216.0, -9.0, 24.0),
            Vec3::new(250.0, 0.0, 24.0),
            Vec3::new(216.0, 0.0, 50.0),
        ] {
            assert!(brakes(&[aside], 295.0), "{turns}, {aside:?}");
        }
        // Rising it is longer in the air, falling shorter; under the place and falling, it does
        // not come up to it.
        assert!(!brakes(&[], 240.0), "{turns}");
        assert!(back(&[], AT, Vec3::new(240.0, 0.0, 200.0), 0.0), "{turns}");
        assert!(
            !back(&[], AT, Vec3::new(386.0, 0.0, -200.0), 0.0),
            "{turns}"
        );
        assert!(back(&[], AT, Vec3::new(390.0, 0.0, -200.0), 0.0), "{turns}");
        let under = Vec3::new(160.0, 0.0, 20.0);
        assert!(
            !back(&[], under, Vec3::new(400.0, 0.0, 0.0), 0.0),
            "{turns}"
        );
    }

    // 20 before the place and 36 over it, it has come to it at 60 a second, not at 80.
    let aside = Vec3::new(200.0, 16.0, 24.0);
    let next = |speed: f32| {
        after(
            &[aside],
            Vec3::new(180.0, 0.0, 60.0),
            Vec3::new(speed, 0.0, 0.0),
            0.0,
            0,
        )
        .0
    };
    assert_eq!(next(60.0), Some(Vec3::new(500.0, -684.0, 24.0)));
    assert_eq!(next(80.0), Some(Vec3::new(500.0, -700.0, 24.0)));
}

// spec BOT-4.8: a walker fast enough at a leap's near side but more than 8 off its line, as one
// that cut the corner before it, runs up to it first, along the line, and where it cannot go back
// comes on to the line at the near side
#[test]
fn a_leap_is_made_along_its_line() {
    for turns in 0..4 {
        let turned = |[x, y]: [f32; 2]| (0..turns).fold([x, y], |[x, y], _| [-y, x]);
        let moved = |[x, y]: [f32; 2]| {
            let [x, y] = turned([x, y]);
            Vec3::new(x + 300.0, y - 700.0, 24.0)
        };
        let leap = |aside: f32| {
            let [speed_x, speed_y] = turned([300.0, 0.0]);
            let me = Body {
                velocity: Vec3::new(speed_x, speed_y, 0.0),
                ..body(2, moved([0.0, aside]))
            };
            let mut walk = Walk::new(vec![moved([0.0, 0.0]), moved([120.0, 0.0])]);
            walk.advance(&me);
            match walk.stride(&me) {
                Some(Stride::Run { leap, toward, .. }) => Some((leap, toward)),
                Some(Stride::Wait) | None => None,
            }
        };
        for near in [0.0, 8.0, -8.0] {
            assert_eq!(
                leap(near),
                Some((Leap::Jump, moved([120.0, 0.0]))),
                "{near}"
            );
        }
        for wide in [9.0, -9.0] {
            assert_eq!(leap(wide), Some((Leap::Run, moved([-64.0, 0.0]))), "{wide}");
        }
        // Still for four strides, as against a wall behind it.
        let towards = |aside: f32| {
            let me = body(2, moved([0.0, aside]));
            let mut walk = Walk::new(vec![moved([0.0, 0.0]), moved([120.0, 0.0])]);
            walk.advance(&me);
            let strides = [(); 5].map(|()| match walk.stride(&me) {
                Some(Stride::Run { toward, .. }) => Some(toward),
                Some(Stride::Wait) | None => None,
            });
            strides[4]
        };
        assert_eq!(towards(9.0), Some(moved([0.0, 0.0])), "{turns}");
        assert_eq!(towards(8.0), Some(moved([120.0, 0.0])), "{turns}");
    }
}

// spec BOT-4.8: the floor a walker goes back on to run up is looked for 24 behind it along the
// move, from its origin to 18 under its feet
#[test]
fn the_floor_run_up_on_is_looked_for_along_the_move() {
    let me = body(2, Vec3::new(10.0, 20.0, 124.0));
    let from = Vec3::new(0.0, 0.0, 24.0);
    let line = |x: f32, y: f32| Some([Vec3::new(x, y, 124.0), Vec3::new(x, y, 81.0)]);
    assert_eq!(
        under(from, Vec3::new(90.0, 0.0, 24.0), &me, -24.0),
        line(-14.0, 20.0)
    );
    assert_eq!(
        under(from, Vec3::new(0.0, 90.0, 24.0), &me, -24.0),
        line(10.0, -4.0)
    );
    assert_eq!(
        under(from, Vec3::new(0.0, -90.0, 24.0), &me, -24.0),
        line(10.0, 44.0)
    );
    assert_eq!(
        under(from, Vec3::new(0.0, 90.0, 24.0), &me, 16.0),
        line(10.0, 36.0)
    );
    assert_eq!(
        under(from, Vec3::new(0.0, 0.0, 90.0), &me, 16.0),
        None,
        "straight up"
    );
}

// spec BOT-4.8: a way clear of a plat is walked, over moves at most 40 across and 18 up or down
#[test]
fn a_walked_move_is_no_leap_and_no_ledge() {
    let walked = |x: f32, z: f32| is_walked(Vec3::new(0.0, 0.0, 24.0), Vec3::new(x, 0.0, 24.0 + z));
    assert!(walked(40.0, 18.0) && walked(40.0, -18.0));
    assert!(!walked(41.0, 0.0) && !walked(0.0, 19.0) && !walked(0.0, -19.0));
}

// spec BOT-4.8: a walker that gave its run-up up runs at the gap from there, stride after stride,
// however slow, and jumps for a ledge farther on at once
#[test]
fn a_run_up_given_up_is_not_gone_back_to() {
    let mut walk = Walk::new(vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(90.0, 0.0, 24.0),
        Vec3::new(125.0, 0.0, 24.0),
        Vec3::new(165.0, 0.0, 64.0),
    ]);
    walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    let short = body(2, Vec3::new(-10.0, 0.0, 24.0));
    let run = |walk: &mut Walk, me: &Body| match walk.stride(me) {
        Some(Stride::Run { toward, leap, .. }) => Some((toward.x(), leap)),
        Some(Stride::Wait) | None => None,
    };
    let strides: Vec<_> = (0..10).map(|_| run(&mut walk, &short)).collect();
    assert_eq!(strides[..4], [Some((-64.0, Leap::Run)); 4], "back");
    assert_eq!(strides[4..], [Some((90.0, Leap::Run)); 6], "then on");
    let mut at = |x: f32| {
        let me = body(2, Vec3::new(x, 0.0, 24.0));
        walk.advance(&me);
        run(&mut walk, &me)
    };
    assert_eq!(at(90.0), Some((125.0, Leap::Run)));
    assert_eq!(at(125.0), Some((165.0, Leap::Jump)));
}

// spec BOT-4.8: a walker that has gone back once for a gap and comes to it off the leap's line
// again, as slid aside by a wall beside its way back, goes back no more: it comes on to the line at
// the near side and leaps
#[test]
fn a_run_up_is_made_once_for_a_gap() {
    let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(120.0, 0.0, 24.0)]);
    walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    let run = |walk: &mut Walk, at: Vec3, speed: f32| {
        let mut me = body(2, at);
        me.velocity = Vec3::new(speed, 0.0, 0.0);
        match walk.stride(&me) {
            Some(Stride::Run { toward, leap, .. }) => Some((toward.x(), leap)),
            Some(Stride::Wait) | None => None,
        }
    };
    let aside = Vec3::new(-10.0, 20.0, 24.0);
    assert_eq!(run(&mut walk, aside, 250.0), Some((-64.0, Leap::Run)));
    let back = Vec3::new(-70.0, 20.0, 24.0);
    assert_eq!(run(&mut walk, back, 0.0), Some((120.0, Leap::Run)));
    assert_eq!(run(&mut walk, aside, 250.0), Some((0.0, Leap::Run)));
    let near = Vec3::new(0.0, 0.0, 24.0);
    assert_eq!(run(&mut walk, near, 250.0), Some((120.0, Leap::Jump)));
}

// spec BOT-2.4: the bots' graph takes an entity of a class the playability check does not follow
// to fire its target once seen, so a route from the start passes a door only it opens
#[test]
fn a_route_passes_a_door_an_unjudged_entity_opens() {
    let mut file = MapFile::parse(&lift_and_door()).unwrap();
    for door in &mut file.entities {
        if door.classname() == Some(&b"func_door"[..]) {
            door.set(b"targetname", b"gate").unwrap();
        }
    }
    file.push_entity(entity(
        "trigger_damagethreshold",
        &[("target", "gate")],
        vec![cuboid([-300.0, -128.0, 0.0], [-280.0, 128.0, 64.0])],
    ));
    let graph = Bots::graph_of(
        &compiled(&file.to_bytes()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let (start, beyond) = (
        graph.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap(),
        graph.nearest(Vec3::new(100.0, 0.0, 24.0)).unwrap(),
    );
    assert!(graph.route(start, beyond).is_some());
}

// spec BOT-4.20: a walker whose next move goes into a door that only a trigger opens waits while the
// door opens, and is not stuck; in front of the door shut, it is
#[test]
fn a_walk_waits_for_a_door_to_open() {
    let mut file = MapFile::parse(&lift_and_door()).unwrap();
    for door in &mut file.entities {
        if door.classname() == Some(&b"func_door"[..]) {
            door.set(b"targetname", b"gate").unwrap();
        }
    }
    file.push_entity(entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![cuboid([-300.0, -128.0, 0.0], [-200.0, 128.0, 64.0])],
    ));
    let graph = Bots::graph_of(
        &compiled(&file.to_bytes()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    // The door is the map's first brush model.
    let door = |z: f32, up: f32| Body {
        classname: b"door".to_vec(),
        modelindex: 2.0,
        items: 0.0,
        velocity: Vec3::new(0.0, 0.0, up),
        ..body(3, Vec3::new(0.0, 0.0, z))
    };
    let shut = Mover {
        touch: Touch::Shut,
        origin: Vec3::ZERO,
        nextthink: 0.0,
        velocity: Vec3::ZERO,
    };
    let (start, beyond) = (
        graph.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap(),
        graph.nearest(Vec3::new(100.0, 0.0, 24.0)).unwrap(),
    );
    let points = graph.route(start, beyond).unwrap().points().to_vec();
    let (before, into) = points
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .find(|&(a, b)| {
            graph
                .door_ahead(a, b, |_| Some(shut))
                .map(|(doorway, _)| doorway)
                == Some(Doorway::Shut)
        })
        .unwrap();
    // The door at each tenth of a second.
    let stuck_at = |door: &dyn Fn(f32) -> Body| {
        let mut walk = Walk::new(vec![before, into]);
        // Within reach of the place before the door, and not of the one in it.
        let me = body(2, before - (into - before) * 0.625);
        (0..60_u8).find(|&tenth| {
            walk.advance(&me);
            walk.watch_lifts(&graph, &[me.clone(), door(f32::from(tenth))], &me);
            walk.progress(f64::from(tenth) / 10.0, &me) == Progress::Stuck
        })
    };
    assert_eq!(stuck_at(&|tenth| door(8.0 + tenth, 100.0)), None, "opening");
    assert!(stuck_at(&|_| door(0.0, 0.0)).is_some(), "shut");
    // A door held back as it opens keeps its speed and does not move (`door_blocked` turns back
    // none whose `wait` is below 0).
    assert!(stuck_at(&|_| door(8.0, 100.0)).is_some(), "held back");
}

// spec BOT-4.21: a bot's routes open no shut door, so an item behind a door that only a trigger opens
// is not its goal until the door is open
#[test]
fn a_bot_goes_through_no_shut_door() {
    let mut file = MapFile::parse(&lift_and_door()).unwrap();
    for door in &mut file.entities {
        if door.classname() == Some(&b"func_door"[..]) {
            door.set(b"targetname", b"gate").unwrap();
        }
    }
    file.push_entity(entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![cuboid([-300.0, -128.0, 0.0], [-200.0, 128.0, 64.0])],
    ));
    let graph = Bots::graph_of(
        &compiled(&file.to_bytes()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let goal = |z: f32| {
        let door = Body {
            classname: b"door".to_vec(),
            modelindex: 2.0,
            items: 0.0,
            ..body(3, Vec3::new(0.0, 0.0, z))
        };
        let bodies = [body(2, Vec3::new(-400.0, 0.0, 24.0)), rocket.clone(), door];
        let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
        mind.decide(
            &view(&bodies[0], &bodies, &[], 1.0),
            Some(&graph),
            &Weapons::id(),
        );
        mind.item_goal()
    };
    assert_eq!(goal(0.0), None, "shut");
    assert_eq!(goal(120.0), Some(9), "open");
}

// spec BOT-2.4, BOT-2.3: the route from the start passes the door, rides the lift and ends on
// the high floor; no route leads back down the lift's shaft to the start from the high floor
// other than the fall, and a route to the start itself is the start alone
#[test]
fn a_route_passes_a_door_and_rides_a_lift() {
    let bsp_bytes = compiled(&lift_and_door());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert_eq!(
        ground.spawns(),
        [Vec3::new(-400.0, 0.0, 24.0), Vec3::new(448.0, 0.0, 152.0)]
    );
    let route = ground
        .path(Vec3::new(-400.0, 0.0, 24.0), Vec3::new(448.0, 0.0, 152.0))
        .unwrap();
    let points = route.points();
    let through_door = points
        .iter()
        .any(|p| (0.0..=16.0).contains(&p.x()) && p.y().abs() <= 32.0 && p.z() < 64.0);
    assert!(through_door, "{points:?}");
    let rides = points
        .windows(2)
        .any(|w| (192.0..=320.0).contains(&w[0][Axis::X]) && w[1][Axis::Z] - w[0][Axis::Z] > 64.0);
    assert!(rides, "a move up the lift: {points:?}");
    let end = points.last().unwrap();
    assert!(end.x() > 320.0 && end.z() > 128.0, "{end:?}");
    assert!(route.length() > 800.0);
    let graph = Bots::graph_of(&bsp_bytes, BspFormat::Quake, quake(Deathmatch::Off)).unwrap();
    let start = graph.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
    let alone = graph.route(start, start).unwrap();
    assert_eq!(alone.points().len(), 1);
    assert_eq!(alone.length(), 0.0);
}

// spec BOT-2.2: the place of a point is the nearest, a floor above or below counting twice
// its height, and a point off the graph still finds the nearest of all
#[test]
fn a_points_place_is_the_nearest() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let low = graph.nearest(Vec3::new(-200.0, 0.0, 24.0)).unwrap();
    let point = graph.point(low).unwrap();
    assert!(
        (point.x() + 200.0).abs() <= 16.0 && point.z() < 40.0,
        "{point:?}"
    );
    let far = graph.nearest(Vec3::new(-200.0, 0.0, 5000.0)).unwrap();
    assert!(graph.point(far).is_some(), "off the graph, still a place");
    assert!(graph.place(graph.len()).is_none());
    assert!(!graph.is_empty());
}

// spec BOT-2.4: a spawn that is not reached adds its own places; none for a map with no
// spawns, and an unreadable map is an error
#[test]
fn the_graph_starts_from_the_spawns() {
    let bsp_bytes = compiled(&lift_and_door());
    let dm = Bots::graph_of(&bsp_bytes, BspFormat::Quake, quake(Deathmatch::On)).unwrap();
    let sp = Bots::graph_of(&bsp_bytes, BspFormat::Quake, quake(Deathmatch::Off)).unwrap();
    assert!(dm.len() >= sp.len());
    let high = dm.nearest(Vec3::new(448.0, 0.0, 152.0)).unwrap();
    let low = dm.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
    assert!(
        dm.route(high, low).is_some(),
        "the high floor falls back down"
    );
    assert!(Bots::graph_of(b"not a bsp", BspFormat::Quake, quake(Deathmatch::Off)).is_err());
}

// spec BOT-2.7: a walker on firm ground beside a bridge that is not in starts its route from the
// ground, though a place of the bridge is nearer; one on the bridge as it moves, from that place
#[test]
fn a_route_starts_from_the_ground_beside_a_bridge_that_is_away() {
    let name = |key: &'static str| ("targetname", key);
    let wall = 16.0;
    let mut file = MapFile::new();
    let brushes = vec![
        cuboid([-272.0, -80.0, -272.0], [272.0, 80.0, -256.0]),
        cuboid([-272.0, -80.0, 256.0], [272.0, 80.0, 256.0 + wall]),
        cuboid([-272.0, -80.0, -256.0], [-256.0, 80.0, 256.0]),
        cuboid([256.0, -80.0, -256.0], [272.0, 80.0, 256.0]),
        cuboid([-256.0, -80.0, -256.0], [256.0, -64.0, 256.0]),
        cuboid([-256.0, 64.0, -256.0], [256.0, 80.0, 256.0]),
        cuboid([-256.0, -64.0, -256.0], [0.0, 64.0, 0.0]),
        cuboid([128.0, -64.0, -256.0], [256.0, 64.0, 0.0]),
    ];
    file.push_entity(entity("worldspawn", &[], brushes));
    let origin = [("origin", "-200 0 24")];
    file.push_entity(entity("info_player_start", &origin, Vec::new()));
    let deck = vec![cuboid([0.0, -64.0, -16.0], [128.0, 64.0, 0.0])];
    let keys = [name("bridge"), ("wait", "-1"), ("angle", "-2")];
    file.push_entity(entity("func_door", &keys, deck));
    let button = vec![cuboid([200.0, 60.0, 0.0], [220.0, 64.0, 40.0])];
    let fires = [("target", "bridge")];
    file.push_entity(entity("func_button", &fires, button));
    let bsp = compiled(&file.to_bytes());
    let graph = Bots::graph_of(&bsp, BspFormat::Quake, quake(Deathmatch::Off)).unwrap();
    // The map's first brush model, as the game has it `down` below where it is drawn.
    let bridge = |down: f32| Body {
        modelindex: 2.0,
        abs: Bounds::new(
            Vec3::new(-1.0, -65.0, -17.0 - down),
            Vec3::new(129.0, 65.0, 1.0 - down),
        ),
        origin: Vec3::new(0.0, 0.0, -down),
        ..body(9, Vec3::ZERO)
    };
    let starts = |down: f32, at: Vec3| {
        let bodies = [bridge(down)];
        let away = crate::away(&graph, &bodies, &self::body(1, Vec3::ZERO), &NO_SHAPES);
        let place = crate::route_start(&graph, &bodies, at, &away).unwrap();
        graph.point(place).unwrap()
    };
    let lip = Vec3::new(14.0, 0.0, 24.0);
    assert!(
        starts(0.0, lip)[Axis::X] > 8.0,
        "in: {:?}",
        starts(0.0, lip)
    );
    assert!(
        starts(200.0, lip)[Axis::X] < 8.0,
        "away: {:?}",
        starts(200.0, lip)
    );
    let borne = Vec3::new(64.0, 0.0, 24.0 - 20.0);
    for on in [
        Vec3::new(64.0, 0.0, 4.0),
        Vec3::new(-15.0, 0.0, 4.0),
        Vec3::new(64.0, -79.0, 4.0),
    ] {
        let [x, ..] = (starts(20.0, on)).get();
        assert!((8.0..112.0).contains(&x), "on it, moving, {on:?}: {x}");
    }
    let other = Body {
        modelindex: 3.0,
        ..bridge(20.0)
    };
    let away = crate::away(
        &graph,
        std::slice::from_ref(&other),
        &self::body(1, Vec3::ZERO),
        &NO_SHAPES,
    );
    let place = crate::route_start(&graph, &[other], borne, &away).unwrap();
    assert!(!(8.0..112.0).contains(&graph.point(place).unwrap()[Axis::X]));
    for (beside, at) in [
        ("past it", Vec3::new(145.0, 0.0, 4.0)),
        ("over it", Vec3::new(64.0, 0.0, 8.0)),
        ("beside it", Vec3::new(64.0, 81.0, 4.0)),
    ] {
        let [x, ..] = (starts(20.0, at)).get();
        assert!(!(8.0..112.0).contains(&x), "{beside}: {x}");
    }
}

/// Quake's rule for what a map's spawn frees, at normal skill.
const fn quake(deathmatch: Deathmatch) -> Inhibit {
    Inhibit::Quake {
        deathmatch,
        skill: 1,
    }
}

/// A living client's edict `n` on the ground at `origin`, looking east, with the shotgun and
/// the axe.
fn body(n: usize, origin: Vec3) -> Body {
    let [x, y, z] = origin.get();
    Body {
        number: n,
        classname: b"player".to_vec(),
        origin,
        velocity: Vec3::ZERO,
        nextthink: 0.0,
        abs: Bounds::new(
            Vec3::new(x - 17.0, y - 17.0, z - 25.0),
            Vec3::new(x + 17.0, y + 17.0, z + 33.0),
        ),
        view_ofs: Vec3::new(0.0, 0.0, 22.0),
        v_angle: [0.0; 3],
        health: 100.0,
        armorvalue: 0.0,
        items: SHOTGUN + AXE,
        weapon: SHOTGUN,
        ammo: [25.0, 0.0, 0.0, 0.0],
        deadflag: 0.0,
        flags: CLIENT + ON_GROUND,
        solid: 3.0,
        takedamage: 2.0,
        frags: 0.0,
        team: Team::None,
        modelindex: 1.0,
        waterlevel: 0.0,
        motion: Motion::DECLARED,
        game: GameBody::Quake,
        pieces: Vec::new(),
    }
}

/// An item of `classname` that lies where it can be picked up, edict `n`.
fn item(n: usize, classname: &str) -> Body {
    Body {
        classname: classname.as_bytes().to_vec(),
        flags: 0.0,
        solid: 1.0,
        takedamage: 0.0,
        ..body(n, Vec3::ZERO)
    }
}

fn bot() -> ClientId {
    ClientId::new(SLOT).unwrap()
}

/// What `me` sees among `bodies` at `time`, of `seen`.
fn view<'a>(me: &'a Body, bodies: &'a [Body], seen: &'a [usize], time: f64) -> View<'a> {
    View {
        me,
        bodies,
        collision: &NO_SHAPES,
        seen,
        mode: Mode::Deathmatch,
        time,
        frametime: FRAME,
    }
}

// spec BOT-4.2: a weapon not held is worth its value and one held 5; health its missing part
// below 100; each armour below its value; ammunition 20 when low for a weapon held, else 2;
// a powerup 60; an item picked up, or anything else, nothing
#[test]
fn each_kind_of_need_is_weighed() {
    let weapons = Weapons::id();
    let me = body(2, Vec3::ZERO);
    let need = |classname: &str, me: &Body| weapons.item_need(me, &item(9, classname));
    assert_eq!(need("weapon_rocketlauncher", &me), 100.0);
    assert_eq!(need("weapon_supershotgun", &me), 50.0);
    let armed = Body {
        items: SHOTGUN + SUPER_SHOTGUN,
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(need("weapon_supershotgun", &armed), 5.0);
    assert_eq!(need("item_health", &me), 0.0, "full health");
    let hurt = Body {
        health: 40.0,
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(need("item_health", &hurt), 60.0);
    assert_eq!(need("item_armor1", &me), 30.0);
    assert_eq!(need("item_armorInv", &me), 80.0);
    let armoured = Body {
        armorvalue: 150.0,
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(need("item_armor2", &armoured), 0.0);
    assert_eq!(need("item_armorInv", &armoured), 80.0);
    assert_eq!(need("item_shells", &me), 20.0, "25 of 100 shells");
    assert_eq!(need("item_rockets", &me), 2.0, "no weapon uses them");
    let stocked = Body {
        ammo: [80.0, 0.0, 0.0, 0.0],
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(need("item_shells", &stocked), 2.0);
    assert_eq!(need("item_artifact_super_damage", &me), 60.0);
    assert_eq!(need("info_notnull", &me), 0.0);
    let taken = Body {
        solid: 0.0,
        ..item(9, "weapon_rocketlauncher")
    };
    assert_eq!(weapons.item_need(&me, &taken), 0.0, "picked up");
    assert_eq!(Ammo::of_box(b"item_spikes"), Some(Ammo::Nails));
    assert_eq!(Ammo::Nails.most(&body(2, Vec3::ZERO)), 200.0);
}

// spec BOT-4.1: the goal of the greatest need over one plus its route's length over 256, none
// for a goal with no route or no need
#[test]
fn the_goal_weighs_need_by_distance() {
    assert_eq!(choose(&[(100.0, Some(2560.0)), (50.0, Some(0.0))]), Some(1));
    assert_eq!(choose(&[(100.0, Some(256.0)), (60.0, Some(0.0))]), Some(1));
    assert_eq!(choose(&[(100.0, Some(256.0)), (40.0, Some(0.0))]), Some(0));
    assert_eq!(choose(&[(100.0, None), (1.0, Some(9000.0))]), Some(1));
    assert_eq!(choose(&[(0.0, Some(0.0))]), None);
    assert_eq!(choose(&[]), None);
    assert_eq!(crate::weigh(30.0, 256.0), 15.0);
}

// spec BOT-4.3: a bot needs its friend once more than 256 away, 100 and 1 more each unit past
#[test]
fn a_bot_follows_a_far_friend() {
    assert_eq!(follow_need(100.0), 0.0);
    assert_eq!(follow_need(256.0), 0.0);
    assert_eq!(follow_need(300.0), 144.0);
}

// spec BOT-5.1: each skill's aim errs within its bound, the bound smaller at each skill up,
// and its errors spread across the bound
#[test]
fn the_aim_error_at_each_skill() {
    let bounds: Vec<f32> = BotSkill::ALL.iter().map(|&s| Aim::of(s).error).collect();
    assert_eq!(bounds, [12.0, 7.0, 4.0, 2.0]);
    for skill in BotSkill::ALL {
        let aim = Aim::of(skill);
        let mut rng = BotRng::new(7, bot());
        let mut widest = 0.0_f32;
        for _ in 0..2000 {
            for e in aim.draw_error(&mut rng) {
                assert!(e.abs() <= aim.error, "{skill:?}: {e}");
                widest = widest.max(e.abs());
            }
        }
        assert!(widest > aim.error * 0.95, "{skill:?}: {widest}");
    }
}

// spec BOT-5.2, BOT-5.3: the turn rate and reaction time rise and fall with skill; a bot fires
// only once it has seen its foe for its reaction time and looks within 15 degrees of its aim
#[test]
fn a_bot_fires_after_its_reaction_time_when_on_target() {
    let turns: Vec<f32> = BotSkill::ALL.iter().map(|&s| Aim::of(s).turn).collect();
    assert_eq!(turns, [180.0, 360.0, 540.0, 900.0]);
    let reactions: Vec<f32> = BotSkill::ALL.iter().map(|&s| Aim::of(s).reaction).collect();
    assert_eq!(reactions, [0.6, 0.4, 0.25, 0.15]);
    assert_eq!(FIRE_CONE, 15.0);
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let foe = body(3, Vec3::new(512.0, 0.0, 24.0));
    let bodies = [me.clone(), foe];
    let mut mind = Mind::new(bot(), BotSkill::Nightmare, 1);
    let fires = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[3], time), None, &Weapons::id())
            .buttons
            & 1
    };
    assert_eq!(fires(&mut mind, 10.0), 0, "just seen");
    assert_eq!(fires(&mut mind, 10.1), 0, "before 0.15 s");
    assert_eq!(fires(&mut mind, 10.2), 1, "seen long enough, ahead");
    let behind = Body {
        v_angle: [0.0, 180.0, 0.0],
        ..me
    };
    let bodies = [behind, bodies[1].clone()];
    let mut turning = Mind::new(bot(), BotSkill::Nightmare, 1);
    let cmd = turning.decide(&view(&bodies[0], &bodies, &[3], 20.0), None, &Weapons::id());
    let turned = angle_between(180.0, cmd.angles[1]).abs();
    assert!((turned - 900.0 * (1.0 / 72.0)).abs() < 0.01, "{turned}");
    let later = turning.decide(&view(&bodies[0], &bodies, &[3], 21.0), None, &Weapons::id());
    assert_eq!(later.buttons & 1, 0, "seen long, but facing away");
}

// spec BOT-3.3: a dead bot moves nothing and presses fire every other frame, releasing it in
// between, so the mod's PlayerDeathThink sees every button released, then one pressed
#[test]
fn a_dead_bot_presses_fire_in_turn_to_respawn() {
    let dead = Body {
        deadflag: 2.0,
        health: -20.0,
        ..body(2, Vec3::ZERO)
    };
    let bodies = [dead];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let mut presses = Vec::new();
    for frame in 0..4_u8 {
        let cmd = mind.decide(
            &view(&bodies[0], &bodies, &[], f64::from(frame)),
            None,
            &Weapons::id(),
        );
        assert_eq!((cmd.forward, cmd.side, cmd.impulse), (0.0, 0.0, 0));
        presses.push(cmd.buttons);
    }
    assert_eq!(presses, [1, 0, 1, 0]);
}

// spec BOT-3.1: in deathmatch the other living, drawn clients are foes; in coop the living
// monsters that can be hurt, and never the bot itself or the dead
#[test]
fn foes_in_each_kind_of_game() {
    let me = body(2, Vec3::ZERO);
    let other = body(3, Vec3::ZERO);
    let monster = Body {
        flags: MONSTER,
        classname: b"monster_army".to_vec(),
        ..body(9, Vec3::ZERO)
    };
    let dead = Body {
        deadflag: 1.0,
        ..body(4, Vec3::ZERO)
    };
    let unseen = Body {
        modelindex: 0.0,
        ..body(5, Vec3::ZERO)
    };
    let hardy = Body {
        takedamage: 0.0,
        ..monster.clone()
    };
    assert!(Mode::Deathmatch.is_foe(&me, &other));
    assert!(!Mode::Deathmatch.is_foe(&me, &monster));
    assert!(!Mode::Deathmatch.is_foe(&me, &me));
    assert!(!Mode::Deathmatch.is_foe(&me, &dead));
    assert!(!Mode::Deathmatch.is_foe(&me, &unseen));
    assert!(Mode::Coop.is_foe(&me, &monster));
    let on = |number, team: &Team| Body {
        team: team.clone(),
        ..body(number, Vec3::ZERO)
    };
    let (blue, red) = (Team::Name(b"blue".to_vec()), Team::Name(b"red".to_vec()));
    assert!(!Mode::Teamplay.is_foe(&on(2, &blue), &on(3, &blue)));
    assert!(Mode::Teamplay.is_foe(&on(2, &blue), &on(3, &red)));
    assert!(Mode::Deathmatch.is_foe(&on(2, &blue), &on(3, &blue)));
    assert!(!Mode::Teamplay.is_foe(&on(2, &Team::Number(5.0)), &on(3, &Team::Number(5.0))));
    assert!(Mode::Teamplay.is_foe(&me, &other), "neither is on a team");
    assert!(!Mode::Coop.is_foe(&me, &other));
    assert!(!Mode::Coop.is_foe(&me, &hardy));
}

// spec BOT-3.2: a foe is in sight within 2048 and 90 degrees of the view; the bot fights the
// nearest it sees, and keeps fighting the one it fights while it sees it
#[test]
fn a_bot_sees_ahead_and_fights_the_nearest() {
    use crate::mind::in_sight;
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    assert!(in_sight(&me, &body(3, Vec3::new(1000.0, 0.0, 24.0))).is_some());
    assert!(
        in_sight(&me, &body(3, Vec3::new(0.0, 1000.0, 24.0))).is_some(),
        "90 degrees"
    );
    assert!(
        in_sight(&me, &body(3, Vec3::new(-1000.0, 10.0, 24.0))).is_none(),
        "behind"
    );
    assert!(
        in_sight(&me, &body(3, Vec3::new(3000.0, 0.0, 24.0))).is_none(),
        "too far"
    );
    let near = body(3, Vec3::new(300.0, 0.0, 24.0));
    let far = body(4, Vec3::new(600.0, 0.0, 24.0));
    let bodies = [me, near, far];
    let mut mind = Mind::new(bot(), BotSkill::Nightmare, 1);
    let aim_at = |mind: &mut Mind, seen: &[usize], time: f64| {
        mind.decide(&view(&bodies[0], &bodies, seen, time), None, &Weapons::id())
    };
    aim_at(&mut mind, &[4], 0.0);
    // The far foe is fought until it is out of sight, though the near one comes into it.
    aim_at(&mut mind, &[3, 4], 0.1);
    assert_eq!(
        aim_at(&mut mind, &[3, 4], 0.2).buttons & 1,
        1,
        "still the first, seen 0.2 s"
    );
    assert_eq!(
        aim_at(&mut mind, &[3], 0.21).buttons & 1,
        0,
        "the near one, just seen"
    );
}

// spec BOT-7.3: a bot shown a menu sends one of its numbers at its next impulse, ahead of a
// weapon's, once each time it is shown, not always the same one; another text changes nothing
#[test]
fn a_bot_takes_a_menus_choice() {
    let weapons = Weapons::id();
    let bodies = [Body {
        items: SHOTGUN + AXE,
        weapon: AXE,
        ammo: [10.0, 0.0, 0.0, 0.0],
        ..body(2, Vec3::ZERO)
    }];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let impulse = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[], time), None, &weapons)
            .impulse
    };
    let menu = b"Choose\n\x90\x95\x91 Red\n\x90\x96\x91 Blue\n";
    let mut taken = Vec::new();
    for round in 1..=16 {
        let time = f64::from(2 * round);
        mind.read(menu);
        taken.push(impulse(&mut mind, time));
        assert_eq!(impulse(&mut mind, time + 0.6), 2, "then its weapon's");
    }
    assert!(
        taken.iter().all(|choice| [3, 4].contains(choice)),
        "{taken:?}"
    );
    assert!(taken.contains(&3) && taken.contains(&4), "{taken:?}");
    mind.read(b"You need the gold key");
    assert_eq!(impulse(&mut mind, 40.0), 2);
}

// spec BOT-6.1, BOT-6.2: id's table is best first with W_ChangeWeapon's impulses; a bot sends
// the impulse of the best weapon it can fire, at most every half second, none when in hand
#[test]
fn a_bot_holds_its_best_weapon() {
    let weapons = Weapons::id();
    let armed = Body {
        items: SHOTGUN + ROCKETS + AXE,
        ammo: [10.0, 0.0, 5.0, 0.0],
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(weapons.best(&armed).unwrap().impulse, 7);
    let empty = Body {
        ammo: [10.0, 0.0, 0.0, 0.0],
        ..armed.clone()
    };
    assert_eq!(weapons.best(&empty).unwrap().impulse, 2, "no rockets");
    let bare = Body {
        ammo: [0.0; 4],
        ..empty
    };
    assert_eq!(
        weapons.best(&bare).unwrap().impulse,
        1,
        "the axe needs nothing"
    );
    let bodies = [armed];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let impulse = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[], time), None, &weapons)
            .impulse
    };
    assert_eq!(impulse(&mut mind, 1.0), 7);
    assert_eq!(impulse(&mut mind, 1.2), 0, "within half a second");
    assert_eq!(impulse(&mut mind, 1.6), 7);
    let held = Body {
        weapon: ROCKETS,
        ..bodies[0].clone()
    };
    let bodies = [held];
    assert_eq!(
        Mind::new(bot(), BotSkill::Normal, 1)
            .decide(&view(&bodies[0], &bodies, &[], 1.0), None, &weapons)
            .impulse,
        0
    );
    let own = Weapons::new(Vec::new());
    assert!(
        own.best(&bodies[0]).is_none(),
        "a mod's table may hold none"
    );
}

// spec BOT-8.1: each bot's numbers come from the seed and its slot: the same on every run, and
// another slot's or seed's differ
#[test]
fn each_bot_draws_its_own_numbers() {
    let draws = |seed, slot| {
        let mut rng = BotRng::new(seed, ClientId::new(slot).unwrap());
        (0..8).map(|_| rng.unit()).collect::<Vec<f32>>()
    };
    assert_eq!(draws(1, 1), draws(1, 1));
    assert_ne!(draws(1, 1), draws(1, 2));
    assert_ne!(draws(1, 1), draws(2, 1));
    let mut rng = BotRng::new(3, bot());
    for _ in 0..1000 {
        let u = rng.unit();
        assert!((0.0..1.0).contains(&u));
        assert!(rng.below(5) < 5);
    }
    assert_eq!(rng.below(0), 0);
}

// spec BOT-7.2, BOT-7.1: with no graph a bot stands and still fights; with one it runs toward
// its route at 400 units a second, split between forward and side by where it looks
#[test]
fn a_bot_runs_along_its_route() {
    let me = body(2, Vec3::new(-400.0, 0.0, 24.0));
    let bodies = [me.clone(), item(9, "weapon_rocketlauncher")];
    let still = Mind::new(bot(), BotSkill::Normal, 1).decide(
        &view(&bodies[0], &bodies, &[], 0.0),
        None,
        &Weapons::id(),
    );
    assert_eq!((still.forward, still.side), (0.0, 0.0));
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let bodies = [me, rocket];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let cmd: UserCmd = mind.decide(
        &view(&bodies[0], &bodies, &[], 0.0),
        Some(&graph),
        &Weapons::id(),
    );
    let speed = cmd.forward.hypot(cmd.side);
    assert!((speed - 400.0).abs() < 0.5, "{cmd:?}");
    assert!(cmd.forward > 300.0, "the item is ahead, east: {cmd:?}");
}

// spec BOT-6.4: a bot whose weapon in hand strikes only within reach, id's axe, chases the foe
// it fights along its graph, and runs straight at it once within 128 across and a step up or
// down; with a weapon that strikes from afar it does not chase, and with no graph it stands
#[test]
fn a_bot_with_a_blade_chases_its_foe() {
    let weapons = Weapons::id();
    let reach = |weapon| {
        let me = Body {
            weapon,
            ..body(2, Vec3::ZERO)
        };
        weapons.in_hand(&me).map(|held| held.reach)
    };
    assert_eq!(reach(AXE), Some(Reach::Melee));
    assert_eq!(reach(SHOTGUN), Some(Reach::Ranged));
    assert_eq!(reach(0.0), None, "no weapon of the table in hand");
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    // The bot looks east, at its foe.
    let fight = |weapon, foe_at, graph: Option<&Graph>| {
        let me = Body {
            weapon,
            ..body(2, Vec3::new(-400.0, 0.0, 24.0))
        };
        let bodies = [me, body(3, foe_at)];
        let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
        let cmd = mind.decide(&view(&bodies[0], &bodies, &[3], 0.0), graph, &weapons);
        (cmd, mind.foe_goal())
    };
    let near = Vec3::new(-300.0, 0.0, 24.0);
    let (at_foe, chased) = fight(AXE, near, Some(&graph));
    assert!(
        at_foe.forward > 350.0 && at_foe.side.abs() < 100.0,
        "{at_foe:?}"
    );
    assert_eq!(chased, Some(3));
    // Past the doorway and up the lift: along its route, chasing.
    let (_, chased) = fight(AXE, Vec3::new(448.0, 0.0, 152.0), Some(&graph));
    assert_eq!(chased, Some(3));
    let (_, chased) = fight(SHOTGUN, near, Some(&graph));
    assert_eq!(chased, None, "it shoots from where it is");
    let (still, _) = fight(AXE, near, None);
    assert_eq!((still.forward, still.side), (0.0, 0.0), "no graph");
}

/// Two sealed rooms side by side, the start in the west one and a deathmatch spawn in the east
/// one, with no way between them.
fn two_rooms() -> Vec<u8> {
    let (long, wide, high, wall) = (512.0, 128.0, 256.0, 16.0);
    let brushes = vec![
        cuboid(
            [-long - wall, -wide - wall, -wall],
            [long + wall, wide + wall, 0.0],
        ),
        cuboid(
            [-long - wall, -wide - wall, high],
            [long + wall, wide + wall, high + wall],
        ),
        cuboid(
            [-long - wall, -wide - wall, 0.0],
            [-long, wide + wall, high],
        ),
        cuboid([long, -wide - wall, 0.0], [long + wall, wide + wall, high]),
        cuboid([-long, -wide - wall, 0.0], [long, -wide, high]),
        cuboid([-long, wide, 0.0], [long, wide + wall, high]),
        cuboid([0.0, -wide, 0.0], [wall, wide, high]),
    ];
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-400 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "info_player_deathmatch",
        &[("origin", "400 0 24")],
        Vec::new(),
    ));
    file.to_bytes()
}

// spec BOT-6.4: a foe it sees with a blade in hand but has no route to does not make it choose
// again each frame: it keeps the goal it chose instead
#[test]
fn a_foe_out_of_reach_is_not_chased() {
    let graph = Bots::graph_of(
        &compiled(&two_rooms()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let me = Body {
        weapon: AXE,
        ..body(2, Vec3::new(-400.0, 0.0, 24.0))
    };
    let bodies = [me, body(3, Vec3::new(400.0, 0.0, 24.0))];
    let weapons = Weapons::id();
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let mut routes = Vec::new();
    for frame in 0..72_u32 {
        let time = f64::from(frame) / 72.0;
        mind.decide(
            &view(&bodies[0], &bodies, &[3], time),
            Some(&graph),
            &weapons,
        );
        assert_eq!(mind.foe_goal(), None, "no route to it");
        routes.push(mind.route().to_vec());
    }
    routes.dedup();
    assert_eq!(routes.len(), 1, "it chose once in a second");
}

/// The move of a bot at `me` walking `route`, with no graph to choose another.
fn steered(me: &Body, route: Vec<Vec3>) -> UserCmd {
    let bodies = [me.clone()];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    mind.follow(route, 0.0);
    mind.decide(&view(&bodies[0], &bodies, &[], 0.0), None, &Weapons::id())
}

/// `body` running east at `sv_maxspeed`.
fn running(body: Body) -> Body {
    Body {
        velocity: Vec3::new(320.0, 0.0, 0.0),
        ..body
    }
}

// spec BOT-4.8: a bot takes the next place once within 24 across and 48 up or down; it jumps
// onto a ledge up to 48 above within 64 across and, running, along a move past 40 across; it
// waits under a place more than 48 above it within 4 across, and runs to one within 24; it swims
// up in water toward a place above and down toward one below
#[test]
fn a_bot_walks_jumps_waits_and_swims_along_its_route() {
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let walk = steered(
        &me,
        vec![Vec3::new(20.0, 0.0, 24.0), Vec3::new(36.0, 0.0, 24.0)],
    );
    assert_eq!(
        walk.buttons & 2,
        0,
        "the first place is reached, the next walked to"
    );
    assert!(walk.forward > 0.0);
    let ledge = steered(&me, vec![Vec3::new(30.0, 0.0, 60.0)]);
    assert_eq!(ledge.buttons & 2, 2, "36 up, 30 across");
    let step = steered(&me, vec![Vec3::new(30.0, 0.0, 40.0)]);
    assert_eq!(step.buttons & 2, 0, "16 up is a step");
    let gap = steered(
        &running(me.clone()),
        vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(90.0, 0.0, 24.0)],
    );
    assert_eq!(gap.buttons & 2, 2, "a move of 90 across is a leap");
    let far = steered(&me, vec![Vec3::new(90.0, 0.0, 24.0)]);
    assert_eq!(
        far.buttons & 2,
        0,
        "far from the route's start, but no leap"
    );
    let lift = steered(
        &me,
        vec![Vec3::new(4.0, 0.0, 24.0), Vec3::new(4.0, 0.0, 152.0)],
    );
    assert_eq!((lift.forward, lift.side), (0.0, 0.0), "waits for the lift");
    let beside = steered(
        &me,
        vec![Vec3::new(10.0, 0.0, 24.0), Vec3::new(10.0, 0.0, 152.0)],
    );
    assert!(beside.forward > 0.0, "comes to its place on the lift");
    let wet = Body {
        waterlevel: 3.0,
        ..me.clone()
    };
    assert_eq!(steered(&wet, vec![Vec3::new(60.0, 0.0, 40.0)]).up, 200.0);
    assert_eq!(
        steered(&wet, vec![Vec3::new(60.0, 0.0, 8.0)]).up,
        -200.0,
        "down to a place below"
    );
    assert_eq!(
        steered(&me, vec![Vec3::new(60.0, 0.0, 40.0)]).up,
        0.0,
        "out of water"
    );
    let south = steered(&me, vec![Vec3::new(0.0, -100.0, 24.0)]);
    assert!(
        south.forward.abs() < 40.0 && south.side > 395.0,
        "to the right: {south:?}"
    );
}

// spec BOT-4.8: a bot still on the ground runs along its stride's heading, as an agent's walk
// does: straight at its place for 4 strides, then 45 degrees aside
#[test]
fn a_bot_runs_along_its_strides_heading() {
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let bodies = [me];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    mind.follow(vec![Vec3::new(200.0, 0.0, 24.0)], 0.0);
    let cmds: Vec<UserCmd> = (0..5)
        .map(|_| mind.decide(&view(&bodies[0], &bodies, &[], 0.0), None, &Weapons::id()))
        .collect();
    assert!(cmds[..4].iter().all(|cmd| cmd.side.abs() < 1.0), "{cmds:?}");
    assert!(cmds[4].side.abs() > 200.0, "aside: {:?}", cmds[4]);
}

// spec BOT-4.7: the jump is pressed on the ground for one place and held in the air; it is let
// go when the place changes, by coming to it or by a new route, and when the bot lands short
#[test]
fn a_bot_lets_go_of_its_jump_between_leaps() {
    let jumps = |stride: Option<Stride>| match stride {
        Some(Stride::Run { leap, .. }) => leap,
        Some(Stride::Wait) | None => Leap::Run,
    };
    let me = running(body(2, Vec3::new(0.0, 0.0, 24.0)));
    let aloft = |body: &Body| Body {
        flags: CLIENT,
        ..body.clone()
    };
    let route = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(90.0, 0.0, 24.0),
        Vec3::new(180.0, 0.0, 24.0),
    ];
    let mut walk = Walk::new(route);
    walk.advance(&me);
    assert_eq!(
        jumps(walk.stride(&aloft(&me))),
        Leap::Run,
        "not pressed in the air"
    );
    assert_eq!(jumps(walk.stride(&me)), Leap::Jump, "pressed on the ground");
    assert_eq!(jumps(walk.stride(&me)), Leap::Jump, "held on the ground");
    assert_eq!(
        jumps(walk.stride(&aloft(&me))),
        Leap::Jump,
        "held in the air"
    );
    assert_eq!(jumps(walk.stride(&me)), Leap::Run, "let go landing short");
    assert_eq!(jumps(walk.stride(&me)), Leap::Jump, "and jumped again");
    let landed = running(body(2, Vec3::new(90.0, 0.0, 24.0)));
    walk.advance(&landed);
    assert_eq!(
        jumps(walk.stride(&landed)),
        Leap::Run,
        "let go for the next place"
    );
    assert_eq!(
        jumps(walk.stride(&landed)),
        Leap::Jump,
        "pressed for it anew"
    );
    walk.follow(
        vec![Vec3::new(90.0, 0.0, 24.0), Vec3::new(180.0, 0.0, 24.0)],
        0.0,
    );
    walk.advance(&landed);
    assert_eq!(
        jumps(walk.stride(&landed)),
        Leap::Run,
        "a new route lets it go"
    );
    assert_eq!(jumps(walk.stride(&landed)), Leap::Jump);
    let mut level = Walk::new(vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(90.0, 0.0, 24.0),
        Vec3::new(130.0, 0.0, 24.0),
    ]);
    level.advance(&me);
    assert_eq!(jumps(level.stride(&me)), Leap::Jump);
    level.advance(&landed);
    assert_eq!(jumps(level.stride(&landed)), Leap::Run, "a run lets it go");
    level.follow(
        vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(90.0, 0.0, 24.0)],
        0.0,
    );
    level.advance(&me);
    assert_eq!(
        jumps(level.stride(&me)),
        Leap::Jump,
        "nothing held, so pressed at once"
    );
}

// spec BOT-4.8: waist deep in water, a place 19 below is not come to but dived to, and one 18
// below is; out of the water a place 48 below is come to
#[test]
fn a_swimmer_dives_to_a_place_below() {
    let wet = Body {
        waterlevel: 2.0,
        ..body(2, Vec3::new(0.0, 0.0, 24.0))
    };
    let mut deep = Walk::new(vec![Vec3::new(0.0, 0.0, 5.0)]);
    deep.advance(&wet);
    assert!(!deep.is_done(), "19 below is not come to waist deep");
    let swim = match deep.stride(&wet) {
        Some(Stride::Run { swim, .. }) => Some(swim),
        Some(Stride::Wait) | None => None,
    };
    assert_eq!(swim, Some(Swim::Down));
    let mut near = Walk::new(vec![Vec3::new(0.0, 0.0, 6.0)]);
    near.advance(&wet);
    assert!(near.is_done(), "18 below is come to waist deep");
    let mut dry = Walk::new(vec![Vec3::new(0.0, 0.0, -24.0)]);
    dry.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    assert!(dry.is_done(), "48 below is come to out of the water");
}

// spec BOT-4.19: falling the route's last place is not come to, though a place before it is;
// landed out of its reach, as below a lip run over, the walk is not done; landed at it, or standing
// on a monster there, it is
#[test]
fn the_last_place_is_come_to_only_once_landed() {
    let route = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(100.0, 0.0, 24.0),
        Vec3::new(200.0, 0.0, 24.0),
    ];
    let aloft = |x: f32, z: f32| Body {
        flags: CLIENT,
        velocity: Vec3::new(0.0, 0.0, -10.0),
        ..body(2, Vec3::new(x, 0.0, z))
    };
    // Standing still on a monster or a player, off any brush, it has no FL_ONGROUND.
    let mut on_a_monster = Walk::new(route.clone());
    on_a_monster.advance(&aloft(0.0, 24.0));
    on_a_monster.advance(&aloft(100.0, 24.0));
    on_a_monster.advance(&Body {
        flags: CLIENT,
        ..body(2, Vec3::new(196.0, 0.0, 24.0))
    });
    assert!(on_a_monster.is_done(), "standing on a monster at it");
    let mut walk = Walk::new(route);
    walk.advance(&aloft(0.0, 24.0));
    walk.advance(&aloft(100.0, 24.0));
    assert_eq!(
        walk.next_place(),
        Some(Vec3::new(200.0, 0.0, 24.0)),
        "a place before the last"
    );
    walk.advance(&aloft(196.0, 20.0));
    assert!(!walk.is_done(), "in the air at the last place");
    walk.advance(&body(2, Vec3::new(196.0, 0.0, -48.0)));
    assert!(!walk.is_done(), "landed 72 below it");
    walk.advance(&body(2, Vec3::new(196.0, 0.0, 24.0)));
    assert!(walk.is_done(), "landed at it");
}

// spec BOT-4.19: a walker rising at the route's last place, as a push throws it up, has come to it
#[test]
fn the_last_place_is_come_to_rising() {
    let route = vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(100.0, 0.0, 24.0)];
    let thrown = |z: f32| Body {
        flags: CLIENT,
        velocity: Vec3::new(0.0, 0.0, z),
        ..body(2, Vec3::new(96.0, 0.0, 28.0))
    };
    let mut walk = Walk::new(route.clone());
    walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    walk.advance(&thrown(-10.0));
    assert!(!walk.is_done(), "falling");
    let mut walk = Walk::new(route);
    walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    walk.advance(&thrown(400.0));
    assert!(walk.is_done(), "rising");
}

// spec BOT-4.8: out of the water and off the ground, a ledge's place, whose move climbs more
// than a step, is not come to, below it or above it beside its edge; on the ground a step under
// it, it is; and in the air a place whose move climbs less is come to as on the ground
#[test]
fn a_ledge_is_come_to_only_once_landed() {
    let route = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(16.0, 0.0, 62.0),
        Vec3::new(16.0, -64.0, 70.0),
    ];
    let aloft = |z: f32| Body {
        flags: CLIENT,
        ..body(2, Vec3::new(4.0, 0.0, z))
    };
    let mut jumping = Walk::new(route.clone());
    for z in [50.0, 62.0, 80.0] {
        jumping.advance(&aloft(z));
        assert_eq!(
            jumping.next_place(),
            Some(Vec3::new(16.0, 0.0, 62.0)),
            "aloft at {z}"
        );
    }
    let mut landed = Walk::new(route);
    landed.advance(&body(2, Vec3::new(4.0, 0.0, 50.0)));
    assert_eq!(
        landed.next_place(),
        Some(Vec3::new(16.0, -64.0, 70.0)),
        "a step under it on the ground"
    );
    let mut level = Walk::new(vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(16.0, 0.0, 40.0),
        Vec3::new(16.0, -64.0, 40.0),
    ]);
    level.advance(&aloft(30.0));
    assert_eq!(
        level.next_place(),
        Some(Vec3::new(16.0, -64.0, 40.0)),
        "a climb of less than a step, aloft"
    );
}

// spec BOT-4.8: on the ground past the far side of a leap, along its line, the leap's place is
// come to, though more than 24 across from it; not beside the line, nor in the air, nor past a
// move no longer than a gap
#[test]
fn a_leap_overshot_is_come_to() {
    let leap = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(200.0, 0.0, 24.0),
        Vec3::new(200.0, 200.0, 24.0),
    ];
    let taken = |route: &[Vec3], me: &Body| {
        let mut walk = Walk::new(route.to_vec());
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        walk.advance(me);
        walk.next_place()
    };
    let past = body(2, Vec3::new(240.0, 10.0, 24.0));
    assert_eq!(
        taken(&leap, &past),
        Some(Vec3::new(200.0, 200.0, 24.0)),
        "past it"
    );
    let aside = body(2, Vec3::new(240.0, 40.0, 24.0));
    assert_eq!(
        taken(&leap, &aside),
        Some(Vec3::new(200.0, 0.0, 24.0)),
        "beside the line"
    );
    let aloft = Body {
        flags: CLIENT,
        ..past
    };
    assert_eq!(
        taken(&leap, &aloft),
        Some(Vec3::new(200.0, 0.0, 24.0)),
        "in the air"
    );
    let pace = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(32.0, 0.0, 24.0),
        Vec3::new(32.0, 200.0, 24.0),
    ];
    let beyond = body(2, Vec3::new(72.0, 0.0, 24.0));
    assert_eq!(
        taken(&pace, &beyond),
        Some(Vec3::new(32.0, 0.0, 24.0)),
        "past a short move"
    );
}

// spec BOT-4.8: waist deep in water, a bot under a place more than 48 above it swims up toward
// it, not waiting as on a lift, facing along the move to it from the place before
#[test]
fn a_swimmer_climbs_out_facing_the_rim() {
    let wet = Body {
        waterlevel: 2.0,
        ..body(2, Vec3::new(0.0, 0.0, 24.0))
    };
    let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(4.0, 16.0, 120.0)]);
    walk.advance(&wet);
    let run = match walk.stride(&wet) {
        Some(Stride::Run { yaw, swim, .. }) => Some((yaw, swim)),
        Some(Stride::Wait) | None => None,
    };
    let (yaw, swim) = run.unwrap();
    assert_eq!(swim, Swim::Up, "swims, does not wait");
    assert!(
        (yaw - 75.96).abs() < 0.01,
        "along the move, not from the origin: {yaw}"
    );
    let dry = body(2, Vec3::new(4.0, 16.0, 24.0));
    let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(4.0, 16.0, 120.0)]);
    walk.advance(&dry);
    assert_eq!(
        walk.stride(&dry),
        Some(Stride::Wait),
        "out of water it waits"
    );
}

// spec BOT-4.8: a walker under a plat it calls down stands there 0.3 seconds, goes back along
// its route clear of it, waits the plat's way down at 150 a second, never stuck, then walks on;
// on the plat's lowered top, it waits as on any lift
#[test]
fn a_walker_under_a_plat_calls_it_down_and_steps_clear() {
    let top = Vec3::new(160.0, 0.0, 38.0);
    let floor = [0.0, 40.0, 80.0, 120.0, 160.0].map(|x| Vec3::new(x, 0.0, 24.0));
    let mut route = floor.to_vec();
    route.extend([top, Vec3::new(160.0, 0.0, 338.0)]);
    let mut walk = Walk::new(route);
    for at in floor {
        walk.advance(&body(2, at));
    }
    let [clear, _, _, _, under] = floor;
    let mut at = |time: f64, at: Vec3| stride_at(&mut walk, time, &body(2, at));
    assert_eq!(at(1.0, under), None, "it calls the plat");
    assert_eq!(at(1.2, under), None, "still under it");
    assert_eq!(at(1.4, under), None, "called");
    for back in floor.windows(2).rev() {
        assert_eq!(at(1.5, back[1]), None, "{back:?}: not clear of it");
        assert_eq!(at(1.5, back[1]), Some(back[0]), "back");
    }
    assert_eq!(at(2.0, clear), None, "clear of it");
    // Down 300 at 150 takes 2 seconds, and 0.3 more, from 1.4.
    assert_eq!(at(3.6, clear), None, "not yet down");
    assert_eq!(at(3.75, clear), Some(clear), "the route again");
    for on in floor.windows(2) {
        assert_eq!(at(3.8, on[0]), Some(on[1]), "back to it");
    }
    assert_eq!(at(4.2, top), None, "it rides it");
}

/// Where `walk` runs to at `time`, once it has taken the places come to; `None` when it waits.
fn stride_at(walk: &mut Walk, time: f64, me: &Body) -> Option<Vec3> {
    walk.advance(me);
    assert_eq!(walk.progress(time, me), Progress::Moving, "at {time}");
    let stride = walk.stride(me);
    assert_ne!(stride, None, "the walk is done at {time}");
    match stride {
        Some(Stride::Run { toward, .. }) => Some(toward),
        Some(Stride::Wait) | None => None,
    }
}

// spec BOT-4.8: a walk chosen while a plat is called goes on with the call, back the way the
// walker came though it starts under the plat; one that does not ride the plat drops it
#[test]
fn a_walk_asked_again_under_a_called_plat_goes_on() {
    let (clear, floor) = (Vec3::new(0.0, 0.0, 24.0), Vec3::new(160.0, 0.0, 24.0));
    let (top, up) = (Vec3::new(160.0, 0.0, 38.0), Vec3::new(160.0, 0.0, 338.0));
    let under = body(2, floor);
    let mut walk = Walk::new(vec![clear, floor, top, up]);
    walk.advance(&body(2, clear));
    assert_eq!(stride_at(&mut walk, 1.0, &under), None, "it calls the plat");
    let mut walk = Walk::after(walk, vec![floor, top, up], 1.2);
    assert_eq!(stride_at(&mut walk, 1.2, &under), None, "called since 1.0");
    assert_eq!(stride_at(&mut walk, 1.35, &under), None, "called");
    assert_eq!(stride_at(&mut walk, 1.4, &under), None, "not clear");
    let elsewhere = Walk::after(walk.clone(), vec![floor, Vec3::new(190.0, 0.0, 24.0)], 1.45);
    let mut walk = Walk::after(walk, vec![floor, top, up], 1.45);
    assert_eq!(stride_at(&mut walk, 1.5, &under), Some(clear), "back");
    let mut elsewhere = elsewhere;
    assert_eq!(
        stride_at(&mut elsewhere, 1.5, &under),
        Some(Vec3::new(190.0, 0.0, 24.0))
    );
    // Had time to come down, and not there: a walk asked again calls it again.
    assert_eq!(stride_at(&mut walk, 4.0, &under), None, "called no more");
    let mut walk = Walk::after(walk, vec![floor, top, up], 4.05);
    for time in [4.1, 4.45, 4.5] {
        assert_eq!(stride_at(&mut walk, time, &under), None, "at {time}");
    }
    assert_eq!(stride_at(&mut walk, 4.6, &under), Some(clear), "back again");
}

// spec BOT-4.8: a plat that does not come is called once, and then the walker is stuck
#[test]
fn a_plat_that_does_not_come_leaves_the_walker_stuck() {
    let mut walk = Walk::new(vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(0.0, 0.0, 38.0),
        Vec3::new(0.0, 0.0, 188.0),
    ]);
    let under = body(2, Vec3::new(0.0, 0.0, 24.0));
    walk.advance(&under);
    let stuck = (0..100)
        .map(f64::from)
        .map(|tick| tick / 10.0)
        .find(|&time| {
            let progress = walk.progress(time, &under);
            let _waits = walk.stride(&under);
            progress == Progress::Stuck
        });
    // Called at 0, left at 0.3, given up at 1.6, and measured still 2 seconds on.
    assert!(
        stuck.is_some_and(|time| (3.4..=3.9).contains(&time)),
        "{stuck:?}"
    );
}

// spec BOT-4.8: a plat is called by a walker on the ground under both its lowered top, more than 2
// above it, and the next place, more than 48 above that top
#[test]
fn a_plat_is_called_only_from_under_it() {
    let back = Vec3::new(0.0, 0.0, 24.0);
    let called = |top: Vec3, up: Vec3, flags: f32| {
        let under = Body {
            flags,
            ..body(2, Vec3::new(200.0, 0.0, 24.0))
        };
        let mut walk = Walk::new(vec![back, under.origin, top, up]);
        walk.advance(&body(2, back));
        walk.advance(&body(2, under.origin));
        for time in [1.0, 1.5, 1.5] {
            let _moving = walk.progress(time, &under);
            let _waits = walk.stride(&under);
        }
        walk.progress(1.6, &under);
        matches!(
            walk.stride(&under),
            Some(Stride::Run { toward, .. }) if apart(toward, back).0 < 1.0
        )
    };
    let (top, up) = (Vec3::new(200.0, 0.0, 38.0), Vec3::new(200.0, 0.0, 338.0));
    let ground = body(2, back).flags;
    assert!(called(top, up, ground));
    assert!(!called(top, up, 0.0), "in the air");
    assert!(
        !called(top, Vec3::new(200.0, 0.0, 86.0), ground),
        "48 over its top"
    );
    assert!(called(top, Vec3::new(200.0, 0.0, 86.5), ground));
    assert!(!called(Vec3::new(200.0, 0.0, 26.0), up, ground), "stood on");
    assert!(called(Vec3::new(200.0, 0.0, 26.5), up, ground));
    assert!(
        !called(top, Vec3::new(240.0, 0.0, 338.0), ground),
        "beside it"
    );
}

// spec BOT-4.8: called 0.3 seconds, the plat is left to come down for exactly the time its way
// takes and 0.3 more; a walker within reach of a place of the way back goes on to the next
#[test]
fn a_called_plat_is_waited_for_to_the_tick() {
    let (clear, floor) = (Vec3::new(0.0, 0.0, 24.0), Vec3::new(160.0, 0.0, 24.0));
    let (top, up) = (Vec3::new(160.0, 0.0, 38.0), Vec3::new(160.0, 0.0, 338.0));
    let under = body(2, floor);
    let mut walk = Walk::new(vec![clear, floor, top, up]);
    walk.advance(&body(2, clear));
    assert_eq!(stride_at(&mut walk, 0.0, &under), None, "it calls the plat");
    assert_eq!(stride_at(&mut walk, 0.3, &under), None, "called");
    assert_eq!(stride_at(&mut walk, 0.3, &under), None, "from under it");
    assert_eq!(stride_at(&mut walk, 0.3, &under), Some(clear), "back");
    let near = body(2, Vec3::new(REACHED_ACROSS, 0.0, 24.0));
    let until = 0.3 + 2.0 + 0.3;
    assert_eq!(stride_at(&mut walk, 2.0, &near), None, "clear of it");
    assert_eq!(stride_at(&mut walk, until, &near), Some(clear), "down");
    stride_at(&mut walk, until, &body(2, clear));
    // It did not come: the walker waits under it and does not call it a second time.
    for time in [3.0, 3.4, 3.4, 3.4] {
        assert_eq!(
            stride_at(&mut walk, time, &under),
            None,
            "under it at {time}"
        );
    }
}

// spec BOT-4.8: each plat of a route is called in its turn, and one called before does not lend
// its way back to another
#[test]
fn a_second_plat_is_called_after_the_first() {
    let first = [
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(160.0, 0.0, 24.0),
        Vec3::new(160.0, 0.0, 38.0),
    ];
    let up = Vec3::new(160.0, 0.0, 338.0);
    let second = [
        Vec3::new(320.0, 0.0, 338.0),
        Vec3::new(480.0, 0.0, 338.0),
        Vec3::new(480.0, 0.0, 352.0),
    ];
    let top = Vec3::new(480.0, 0.0, 652.0);
    let mut route = first.to_vec();
    route.push(up);
    route.extend(second);
    route.push(top);
    let mut walk = Walk::new(route);
    let [clear, floor, lowered] = first;
    walk.advance(&body(2, clear));
    for time in [0.0, 0.4, 0.5] {
        assert_eq!(stride_at(&mut walk, time, &body(2, floor)), None);
    }
    assert_eq!(stride_at(&mut walk, 0.5, &body(2, clear)), None);
    assert_eq!(stride_at(&mut walk, 3.0, &body(2, clear)), Some(clear));
    for (time, at) in [
        (3.0, clear),
        (3.1, floor),
        (3.2, lowered),
        (3.3, up),
        (3.4, second[0]),
    ] {
        stride_at(&mut walk, time, &body(2, at));
    }
    assert_eq!(stride_at(&mut walk, 3.5, &body(2, second[1])), None);
    // Under the first again, with no way back of its own.
    let again = vec![floor, lowered, up, second[1], second[2], top];
    let mut under = Walk::after(walk.clone(), again, 3.5);
    for time in [3.6, 3.9, 3.9, 4.0] {
        assert_eq!(
            stride_at(&mut under, time, &body(2, floor)),
            None,
            "at {time}"
        );
    }
    for time in [3.9, 3.9] {
        assert_eq!(stride_at(&mut walk, time, &body(2, second[1])), None);
    }
    let to = stride_at(&mut walk, 4.0, &body(2, second[1]));
    assert_eq!(to, Some(second[0]), "back from the second");
}

// spec BOT-4.8: a leap whose far side is so far below that running off the edge at 200 crosses
// it while falling there (sv_gravity 800) is run off, with no run-up and no jump, even from a
// standstill; one a unit longer across is a gap, run up to
#[test]
fn a_deep_drop_is_run_off_not_leapt() {
    // Falling 208 takes sqrt(2 * 208 / 800) seconds, in which 200 a second goes 144.2 across.
    let stride = |across: f32| {
        let standing = body(2, Vec3::new(0.0, 0.0, 24.0));
        let mut walk = Walk::new(vec![
            Vec3::new(0.0, 0.0, 24.0),
            Vec3::new(across, 0.0, -184.0),
        ]);
        walk.advance(&standing);
        match walk.stride(&standing) {
            Some(Stride::Run { toward, leap, .. }) => Some((toward, leap)),
            Some(Stride::Wait) | None => None,
        }
    };
    assert_eq!(
        stride(144.0),
        Some((Vec3::new(144.0, 0.0, -184.0), Leap::Run)),
        "run off"
    );
    assert_eq!(
        stride(145.0),
        Some((Vec3::new(-64.0, 0.0, 24.0), Leap::Run)),
        "a gap: back to run up"
    );
}

// spec BOT-4.8: at a short gap's near side, slower than 200 toward its far side, a bot goes back
// 64 from the near side and runs up from there; it jumps the gap only at the near side or past it
#[test]
fn a_bot_runs_up_to_a_gap() {
    let stride = |walk: &mut Walk, me: &Body| {
        let run = match walk.stride(me) {
            Some(Stride::Run { toward, leap, .. }) => Some((toward, leap)),
            Some(Stride::Wait) | None => None,
        };
        run.unwrap()
    };
    let route = vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(90.0, 0.0, 24.0)];
    let standing = body(2, Vec3::new(0.0, 0.0, 24.0));
    let mut walk = Walk::new(route.clone());
    walk.advance(&standing);
    assert_eq!(
        stride(&mut walk, &standing),
        (Vec3::new(-64.0, 0.0, 24.0), Leap::Run),
        "standing at the edge, it goes back"
    );
    let backing = Body {
        velocity: Vec3::new(-320.0, 0.0, 0.0),
        ..body(2, Vec3::new(-40.0, 0.0, 24.0))
    };
    assert_eq!(
        stride(&mut walk, &backing).0,
        Vec3::new(-64.0, 0.0, 24.0),
        "until 64 back"
    );
    let back = body(2, Vec3::new(-64.0, 0.0, 24.0));
    assert_eq!(
        stride(&mut walk, &back),
        (Vec3::new(90.0, 0.0, 24.0), Leap::Run),
        "then runs at the gap"
    );
    let short = running(body(2, Vec3::new(-30.0, 0.0, 24.0)));
    assert_eq!(
        stride(&mut walk, &short).1,
        Leap::Run,
        "not jumped 30 short"
    );
    let near = running(body(2, Vec3::new(-1.0, 0.0, 24.0)));
    assert_eq!(
        stride(&mut walk, &near).1,
        Leap::Run,
        "not jumped 1 short of the place before"
    );
    let edge = running(body(2, Vec3::new(0.0, 0.0, 24.0)));
    assert_eq!(
        stride(&mut walk, &edge).1,
        Leap::Jump,
        "jumped at the place before, running"
    );
    let slow = Body {
        velocity: Vec3::new(199.0, 0.0, 0.0),
        ..body(2, Vec3::new(0.0, 0.0, 24.0))
    };
    let mut walk = Walk::new(route.clone());
    walk.advance(&slow);
    assert_eq!(stride(&mut walk, &slow).1, Leap::Run, "199 is too slow");
    let fast = Body {
        velocity: Vec3::new(200.0, 0.0, 0.0),
        ..body(2, Vec3::new(0.0, 0.0, 24.0))
    };
    let mut walk = Walk::new(route);
    walk.advance(&fast);
    assert_eq!(stride(&mut walk, &fast).1, Leap::Jump, "200 jumps");
}

// spec BOT-4.13: at a gap whose far side is a ledge within a jump's reach, a bot at 51 units a
// second, as it comes out of water, goes back to run up and does not jump short; at speed it jumps
// at once
#[test]
fn a_bot_runs_up_to_a_ledge_across_a_gap() {
    for (speed, toward, jumps) in [(51.0, -64.0, Leap::Run), (320.0, 60.0, Leap::Jump)] {
        let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(60.0, 0.0, 56.0)]);
        let mut me = body(2, Vec3::new(0.0, 0.0, 24.0));
        me.velocity = Vec3::new(speed, 0.0, 0.0);
        walk.advance(&me);
        let run = match walk.stride(&me) {
            Some(Stride::Run { toward, leap, .. }) => Some((toward.x(), leap)),
            Some(Stride::Wait) | None => None,
        };
        assert_eq!(run, Some((toward, jumps)), "{speed}");
    }
}

// spec BOT-4.13: a bot that came down short of a ledge it leapt for, on floor at the ledge's foot,
// jumps up it from there however slow it is
#[test]
fn a_bot_at_the_foot_of_a_ledge_it_leapt_for_jumps() {
    let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(120.0, 0.0, 56.0)]);
    walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
    let foot = body(2, Vec3::new(80.0, 0.0, 24.0));
    assert!(matches!(
        walk.stride(&foot),
        Some(Stride::Run {
            leap: Leap::Jump,
            ..
        })
    ));
}

// spec BOT-4.15: in the air on a leap, a bot whose course passes the place wide runs square across
// it, toward the place; one slower than 30, or on its way from the place, runs at the place
#[test]
fn a_bot_sliding_past_a_ledge_turns_to_it() {
    for (velocity, square) in [
        (Vec3::new(0.0, 88.0, 0.0), true),
        (Vec3::new(0.0, 20.0, 0.0), false),
        (Vec3::new(0.0, -88.0, 0.0), false),
    ] {
        let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(48.0, 48.0, 56.0)]);
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        let mut me = body(2, Vec3::new(26.0, 20.0, 60.0));
        (me.flags, me.velocity) = (0.0, velocity);
        let yaw = match walk.stride(&me) {
            Some(Stride::Run { yaw, .. }) => Some(yaw),
            Some(Stride::Wait) | None => None,
        };
        let turned = yaw.is_some_and(|yaw| yaw.abs() < 1.0);
        assert_eq!(turned, square, "{velocity:?}: {yaw:?}");
    }
}

// spec BOT-4.8: a bot going back to run up to a gap that stays still on the ground for four
// strides, as against a wall behind it, gives up the run-up, runs up from where it stands and
// leaps once it is fast enough
#[test]
fn a_run_up_blocked_behind_is_made_from_where_it_stands() {
    let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(90.0, 0.0, 24.0)]);
    let standing = body(2, Vec3::new(0.0, 0.0, 24.0));
    walk.advance(&standing);
    let mut strides = Vec::new();
    let slow = Body {
        velocity: Vec3::new(199.0, 0.0, 0.0),
        ..standing.clone()
    };
    let fast = Body {
        velocity: Vec3::new(200.0, 0.0, 0.0),
        ..standing.clone()
    };
    for me in [
        &standing, &standing, &standing, &standing, &standing, &slow, &fast,
    ] {
        if let Some(Stride::Run { toward, leap, .. }) = walk.stride(me) {
            strides.push((toward, leap));
        }
    }
    let back = (Vec3::new(-64.0, 0.0, 24.0), Leap::Run);
    assert_eq!(
        strides[..4],
        [back; 4],
        "back, until still for four strides"
    );
    let on = |leap: Leap| (Vec3::new(90.0, 0.0, 24.0), leap);
    assert_eq!(
        strides[4..],
        [on(Leap::Run), on(Leap::Run), on(Leap::Jump)],
        "then on, and leaps"
    );
}

// spec BOT-4.8: a walker that came down on floor the leap goes over, more than 40 past the place
// before it, runs on there however fast it is; one that came down more than a step below, as in a
// trench, jumps again
#[test]
fn a_leap_that_came_down_on_the_way_is_run_on() {
    let leaps = |x: f32, z: f32| {
        let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(180.0, 0.0, 24.0)]);
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        let me = Body {
            velocity: Vec3::new(320.0, 0.0, 0.0),
            ..body(2, Vec3::new(x, 0.0, z))
        };
        match walk.stride(&me) {
            Some(Stride::Run { leap, .. }) => Some(leap),
            Some(Stride::Wait) | None => None,
        }
    };
    assert_eq!(leaps(40.0, 24.0), Some(Leap::Jump));
    assert_eq!(leaps(41.0, 24.0), Some(Leap::Run));
    assert_eq!(leaps(80.0, 6.0), Some(Leap::Run), "a step down");
    assert_eq!(leaps(80.0, -16.0), Some(Leap::Jump), "out of a trench");
}

// spec BOT-4.8: a walker within 24 across of its next place faces along the move there, and once
// it is past one below it, as on a lip over where a leap lands, back to it
#[test]
fn a_place_below_and_behind_is_turned_to() {
    let faces = |x: f32, z: f32| {
        let mut walk = Walk::new(vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(100.0, 0.0, 24.0)]);
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        match walk.stride(&body(2, Vec3::new(x, 0.0, z))) {
            Some(Stride::Run { yaw, .. }) => Some(yaw.abs()),
            Some(Stride::Wait) | None => None,
        }
    };
    assert_eq!(faces(110.0, 80.0), Some(180.0), "past it");
    assert_eq!(faces(90.0, 80.0), Some(0.0), "before it");
    assert_eq!(faces(100.0, 80.0), Some(0.0), "over it");
    assert_eq!(faces(110.0, 0.0), Some(0.0), "under it");
    // A move of 3 across to 4 up the map from a place off its middle, the line square to it
    // through the place it ends in 1 before that place, through it and 1 past it.
    let along = |past: f32| {
        let (from, to) = (Vec3::new(20.0, 30.0, 24.0), Vec3::new(80.0, 110.0, 24.0));
        let mut walk = Walk::new(vec![from, to]);
        walk.advance(&body(2, from));
        let (x, y) = (to.x() + past * 0.6 + 8.0, to.y() + past * 0.8 - 6.0);
        match walk.stride(&body(2, Vec3::new(x, y, 80.0))) {
            Some(Stride::Run { yaw, .. }) => (yaw - 53.13).abs() < 0.1,
            Some(Stride::Wait) | None => false,
        }
    };
    assert!(along(-1.0) && !along(1.0));
}

// spec BOT-4.8: a gap as long as the graph's leap needs 288 toward its far side, and one of
// 180, three quarters of it, 240: slower, a bot at its near side goes back and runs up; a gap whose
// far side is lower needs less and one whose far side is higher more
#[test]
fn a_longer_gap_needs_a_faster_run() {
    let leaps_to = |[across, up]: [f32; 2], speed: f32| {
        let me = Body {
            velocity: Vec3::new(speed, 0.0, 0.0),
            ..body(2, Vec3::new(0.0, 0.0, 24.0))
        };
        let mut walk = Walk::new(vec![
            Vec3::new(0.0, 0.0, 24.0),
            Vec3::new(across, 0.0, 24.0 + up),
        ]);
        walk.advance(&me);
        let leap = match walk.stride(&me) {
            Some(Stride::Run { leap, .. }) => Some(leap),
            Some(Stride::Wait) | None => None,
        };
        leap.unwrap()
    };
    let leaps = |across: f32, speed: f32| leaps_to([across, 0.0], speed);
    assert_eq!(leaps(240.0, 287.0), Leap::Run, "287 is too slow for 240");
    assert_eq!(leaps(240.0, 288.0), Leap::Jump, "288 leaps 240");
    assert_eq!(leaps(400.0, 288.0), Leap::Jump, "288 is the most asked");
    assert_eq!(leaps(180.0, 239.0), Leap::Run, "239 is too slow for 180");
    assert_eq!(leaps(180.0, 240.0), Leap::Jump, "240 leaps 180");
    // 57 down a jump is in the air 1.25 times as long, and 34 up 0.75 times.
    let down = -56.953_125;
    assert_eq!(leaps_to([240.0, down], 255.0), Leap::Run, "240, 57 down");
    assert_eq!(leaps_to([240.0, down], 257.0), Leap::Jump, "240, 57 down");
    let up = 34.171_875;
    assert_eq!(leaps_to([150.0, up], 265.0), Leap::Run, "150, 34 up");
    assert_eq!(leaps_to([150.0, up], 268.0), Leap::Jump, "150, 34 up");
}

/// Whether a bot that stands at a gap's near side, running at `speed` toward a far side `across`
/// away in a game that moves it by `motion`, leaps.
fn leaps_by(motion: Motion, across: f32, speed: f32) -> Option<Leap> {
    let me = Body {
        velocity: Vec3::new(speed, 0.0, 0.0),
        motion,
        ..body(2, Vec3::new(0.0, 0.0, 24.0))
    };
    let mut walk = Walk::new(vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(across, 0.0, 24.0),
    ]);
    walk.advance(&me);
    match walk.stride(&me) {
        Some(Stride::Run { leap, .. }) => Some(leap),
        Some(Stride::Wait) | None => None,
    }
}

// spec BOT-4.16: the speed a leap needs follows the gravity, from 200, and is at most nine tenths of
// the speed the walker runs at: 288 at 320, 180 at 200, and 360 in Hexen II, whose 640 lets it run
// at the 400 it asks for
#[test]
fn a_leap_needs_the_speed_the_games_numbers_ask() {
    let with = |gravity: f32, max_speed: f32| Motion {
        gravity,
        max_speed,
        ..Motion::DECLARED
    };
    for (motion, across, needs) in [
        (with(800.0, 320.0), 240.0, 288.0),
        (with(400.0, 320.0), 240.0, 200.0),
        (with(1600.0, 320.0), 96.0, 256.0),
        (with(800.0, 200.0), 240.0, 180.0),
        (with(800.0, 640.0), 240.0, 320.0),
        (with(800.0, 640.0), 400.0, 360.0),
    ] {
        let leaps = |speed: f32| leaps_by(motion, across, speed);
        assert_eq!(
            leaps(needs - 1.0),
            Some(Leap::Run),
            "{motion:?}, {across} across"
        );
        assert_eq!(
            leaps(needs + 1.0),
            Some(Leap::Jump),
            "{motion:?}, {across} across"
        );
    }
}

// spec BOT-4.18: a bot that has moved less than 32 in two seconds is stuck on the ground and in water,
// and in the air only a standing jump's time later: 0.675 seconds, or 5.4 at a gravity of 100
#[test]
fn a_bot_in_the_air_is_not_stuck_until_it_lands() {
    let ground = body(2, Vec3::ZERO).flags;
    let at = |gravity: f32, flags: f32, waterlevel: f32, time: f64| {
        let me = Body {
            flags,
            waterlevel,
            motion: Motion {
                gravity,
                ..Motion::DECLARED
            },
            ..body(2, Vec3::new(0.0, 0.0, 24.0))
        };
        let mut walk = Walk::new(vec![Vec3::new(100.0, 0.0, 24.0)]);
        assert_eq!(walk.progress(100.0, &me), Progress::Moving, "noted");
        walk.progress(100.0 + time, &me)
    };
    assert_eq!(at(800.0, ground, 0.0, 2.1), Progress::Stuck);
    assert_eq!(at(800.0, 0.0, 1.0, 2.1), Progress::Stuck, "in water");
    assert_eq!(at(800.0, 0.0, 0.0, 2.6), Progress::Moving);
    assert_eq!(at(800.0, 0.0, 0.0, 2.7), Progress::Stuck);
    assert_eq!(at(100.0, 0.0, 0.0, 7.3), Progress::Moving);
    assert_eq!(at(100.0, 0.0, 0.0, 7.5), Progress::Stuck);
    for floating in [1.0, 0.0, -100.0] {
        assert_eq!(at(floating, 0.0, 0.0, 11.9), Progress::Moving, "{floating}");
        assert_eq!(at(floating, 0.0, 0.0, 12.1), Progress::Stuck, "{floating}");
    }
}

// spec BOT-4.16: a bot whose top speed is 100 falls 100 in half a second, so it leaps to a far side
// so far below and 80 across, and runs off to one 48 across; at 320 it runs off to both
#[test]
fn a_slow_bot_leaps_where_a_fast_one_runs_off() {
    let leaps = |max_speed: f32, across: f32| {
        let me = Body {
            velocity: Vec3::new(max_speed, 0.0, 0.0),
            motion: Motion {
                max_speed,
                ..Motion::DECLARED
            },
            ..body(2, Vec3::new(0.0, 0.0, 24.0))
        };
        let mut walk = Walk::new(vec![
            Vec3::new(0.0, 0.0, 24.0),
            Vec3::new(across, 0.0, -76.0),
        ]);
        walk.advance(&me);
        matches!(
            walk.stride(&me),
            Some(Stride::Run {
                leap: Leap::Jump,
                ..
            })
        )
    };
    assert!(leaps(100.0, 80.0));
    assert!(!leaps(100.0, 48.0));
    assert!(!leaps(320.0, 80.0));
    assert!(!leaps(320.0, 48.0));
}

// spec BOT-4.17: on the ground far past the place of a leap, a bot has come to each place its route
// walks straight on to that it has flown past, and to none ahead of it, off the leap's line, or down
// a drop, nor to any when it stands off the line itself
#[test]
fn a_bot_far_past_a_leap_does_not_turn_back() {
    let next = |after: &[Vec3], at: [f32; 2]| {
        let mut route = vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(100.0, 0.0, 24.0)];
        route.extend_from_slice(after);
        let mut walk = Walk::new(route);
        walk.advance(&body(2, Vec3::new(0.0, 0.0, 24.0)));
        walk.advance(&body(2, Vec3::new(at[0], at[1], 24.0)));
        walk.next_place()
    };
    let places = [132.0, 164.0, 196.0, 228.0].map(|x| Vec3::new(x, 0.0, 24.0));
    assert_eq!(next(&places, [171.0, 0.0]), Some(places[2]), "past two");
    assert_eq!(next(&places, [171.0, 9.0]), Some(places[0]), "it is off");
    let aside = [Vec3::new(132.0, 0.0, 24.0), Vec3::new(132.0, 32.0, 24.0)];
    assert_eq!(next(&aside, [180.0, 0.0]), Some(aside[1]), "a corner");
    let drop = [Vec3::new(132.0, 0.0, 5.0)];
    assert_eq!(next(&drop, [180.0, 0.0]), Some(drop[0]), "a drop");
}

// spec BOT-4.5: an item the bot came within 48 of is passed over as a goal for ten seconds
#[test]
fn an_item_reached_is_passed_over() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(-200.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let at = |mind: &mut Mind, x: f32, time: f64| {
        let bodies = [body(2, Vec3::new(x, 0.0, 24.0)), rocket.clone()];
        mind.decide(
            &view(&bodies[0], &bodies, &[], time),
            Some(&graph),
            &Weapons::id(),
        );
        mind.item_goal()
    };
    assert_eq!(at(&mut mind, -400.0, 0.0), Some(9));
    assert_eq!(
        at(&mut mind, -200.0, 1.0),
        None,
        "reached, and passed over at once"
    );
    assert_eq!(at(&mut mind, -200.0, 1.1), None);
    assert_eq!(at(&mut mind, -400.0, 5.2), None, "still within ten seconds");
    // It chooses again four seconds after it last chose: at 3, 7, then 12.9 or 13 seconds.
    let after = |last: f64| {
        let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
        at(&mut mind, -400.0, 0.0);
        at(&mut mind, -200.0, 3.0);
        at(&mut mind, -400.0, 7.0);
        at(&mut mind, -400.0, last)
    };
    assert_eq!(after(12.9), None, "9.9 seconds on");
    assert_eq!(after(13.0), Some(9), "ten seconds on");
    let mut near = Mind::new(bot(), BotSkill::Normal, 1);
    assert_eq!(at(&mut near, -400.0, 0.0), Some(9));
    assert_eq!(at(&mut near, -240.0, 0.1), None, "within 48 across");
    let mut short = Mind::new(bot(), BotSkill::Normal, 1);
    assert_eq!(at(&mut short, -400.0, 0.0), Some(9));
    assert_eq!(at(&mut short, -251.0, 0.1), Some(9), "49 across");
}

// spec BOT-4.6: an item a bot is stuck short of, moving less than 32 units in two seconds, is
// passed over as a goal for ten seconds, as one it reached
#[test]
fn an_item_stuck_short_of_is_passed_over() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    // It stands where it is, as against a wall it cannot pass.
    let bodies = [body(2, Vec3::new(-400.0, 0.0, 24.0)), rocket];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let mut goal_at = |time: f64| {
        mind.decide(
            &view(&bodies[0], &bodies, &[], time),
            Some(&graph),
            &Weapons::id(),
        );
        mind.item_goal()
    };
    assert_eq!(goal_at(0.0), Some(9));
    // Its first check, at 2 seconds, starts from where it stands.
    assert_eq!(goal_at(2.0), Some(9));
    assert_eq!(goal_at(3.9), Some(9));
    assert_eq!(goal_at(4.0), None, "stuck two seconds: passed over");
    assert_eq!(goal_at(13.9), None, "within ten seconds");
    // Past ten seconds, at its next choice, it goes for the item again.
    assert_eq!(goal_at(18.0), Some(9));
}

// spec BOT-8.1: the source is SplitMix64: started at 0 (the seed GOLDEN for slot 0), its first
// numbers are SplitMix64's; its unit numbers fill 0 to 1, signed ones -1 to 1 on both sides,
// and whole numbers spread below their bound
#[test]
fn the_source_is_splitmix64() {
    let mut rng = BotRng::new(0x9E37_79B9_7F4A_7C15, ClientId::FIRST);
    assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
    assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    assert_eq!(rng.next_u64(), 0x06C4_5D18_8009_454F);
    let mut rng = BotRng::new(5, bot());
    let (mut low, mut high, mut negative, mut positive) = (1.0_f32, 0.0_f32, false, false);
    let mut seen = [false; 5];
    for _ in 0..1000 {
        let u = rng.unit();
        low = low.min(u);
        high = high.max(u);
        let s = rng.signed();
        negative |= s < -0.5;
        positive |= s > 0.5;
        seen[rng.below(5)] = true;
    }
    assert!(low < 0.01 && high > 0.99, "{low} {high}");
    assert!(negative && positive);
    assert_eq!(seen, [true; 5]);
}

// spec BOT-5.1: each of the error's two parts spreads across its bound
#[test]
fn both_parts_of_the_error_spread() {
    let aim = Aim::of(BotSkill::Nightmare);
    let mut rng = BotRng::new(3, bot());
    let mut widest = [0.0_f32; 2];
    for _ in 0..2000 {
        let error = aim.draw_error(&mut rng);
        for (w, e) in widest.iter_mut().zip(error) {
            *w = w.max(e.abs());
        }
    }
    assert!(widest.iter().all(|&w| w > 1.9), "{widest:?}");
}

// spec BOT-5.1, BOT-5.2: the angles to a point: yaw counterclockwise from east, pitch down
// positive; the turn toward an aim the short way round, at most its step on each axis
#[test]
fn the_angles_and_turns_of_the_aim() {
    use crate::aim::{angles_to, turned};
    assert_eq!(angle_between(10.0, 30.0), 20.0);
    assert_eq!(angle_between(350.0, 10.0), 20.0);
    assert_eq!(angle_between(10.0, 350.0), -20.0);
    assert_eq!(angle_between(0.0, 180.0), -180.0);
    let [pitch, yaw] = angles_to(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 100.0, 0.0));
    assert!((yaw - 90.0).abs() < 1e-4 && pitch.abs() < 1e-4);
    let [pitch, yaw] = angles_to(Vec3::new(10.0, 10.0, 10.0), Vec3::new(10.0, -90.0, 110.0));
    assert!(
        (yaw + 90.0).abs() < 1e-4 && (pitch + 45.0).abs() < 1e-4,
        "{pitch} {yaw}"
    );
    assert_eq!(turned([0.0, 350.0], [-30.0, 20.0], 10.0), [-10.0, 360.0]);
    assert_eq!(turned([0.0, 0.0], [5.0, -5.0], 10.0), [5.0, -5.0]);
}

// spec BOT-3.2, BOT-5.1: a bot aims from its eye at the middle of its foe's box, off by an error
// within its bound, the same error for half a second and a fresh one after
#[test]
fn a_bot_aims_at_its_foes_middle() {
    use crate::mind::{apart, eye, middle};
    let leaning = Body {
        view_ofs: Vec3::new(2.0, 3.0, 22.0),
        ..body(2, Vec3::new(5.0, 7.0, 24.0))
    };
    assert_eq!(eye(&leaning), Vec3::new(7.0, 10.0, 46.0));
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let foe = Body {
        abs: Bounds::new(Vec3::new(90.0, -10.0, 0.0), Vec3::new(110.0, 30.0, 92.0)),
        ..body(3, Vec3::new(100.0, 0.0, 24.0))
    };
    assert_eq!(middle(&foe), Vec3::new(100.0, 10.0, 46.0));
    assert_eq!(
        apart(Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 4.0, -5.0)),
        (5.0, -5.0)
    );
    assert_eq!(
        apart(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 6.0, 1.0)),
        (5.0, -2.0)
    );
    let bodies = [me, foe];
    let mut mind = Mind::new(bot(), BotSkill::Easy, 1);
    let mut aims = Vec::new();
    for time in [0.0, 0.2, 0.4, 0.6] {
        mind.decide(&view(&bodies[0], &bodies, &[3], time), None, &Weapons::id());
        aims.push(mind.aim_at(&view(&bodies[0], &bodies, &[3], time)).unwrap());
    }
    let true_yaw = 10.0_f32.atan2(100.0).to_degrees();
    for [pitch, yaw] in &aims {
        assert!(
            pitch.abs() <= 12.0 && (yaw - true_yaw).abs() <= 12.0,
            "{aims:?}"
        );
    }
    assert_eq!(aims[0], aims[1], "within half a second");
    assert_eq!(aims[0], aims[2], "0.4 s on");
    assert_ne!(aims[0], aims[3], "past half a second");
    let [ep, ey] = Aim::of(BotSkill::Easy).draw_error(&mut BotRng::new(1, bot()));
    assert_eq!(
        aims[0],
        [ep, true_yaw + ey],
        "the first draw of its own numbers"
    );
}

// spec BOT-3.3: a dead bot keeps looking where it looked
#[test]
fn a_dead_bot_keeps_its_view() {
    let dead = Body {
        deadflag: 2.0,
        v_angle: [10.0, 45.0, 0.0],
        ..body(2, Vec3::ZERO)
    };
    let bodies = [dead];
    let cmd = Mind::new(bot(), BotSkill::Normal, 1).decide(
        &view(&bodies[0], &bodies, &[], 0.0),
        None,
        &Weapons::id(),
    );
    assert_eq!(cmd.angles, [10.0, 45.0, 0.0]);
}

// spec BOT-4.8: at each bound exactly: a step of 18 is walked and a ledge of 48 jumped, not
// waited under; a move of 40 is walked; a swimmer level with the next place does not swim up
#[test]
fn the_route_bounds_are_exact() {
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    assert_eq!(
        steered(&me, vec![Vec3::new(30.0, 0.0, 42.0)]).buttons & 2,
        0,
        "18 up"
    );
    let ledge = steered(&me, vec![Vec3::new(20.0, 0.0, 72.0)]);
    assert_eq!(ledge.buttons & 2, 2, "48 up, 20 across");
    assert!(ledge.forward > 0.0, "jumps, does not wait");
    assert_eq!(
        steered(&me, vec![Vec3::new(64.0, 0.0, 60.0)]).buttons & 2,
        2,
        "64 across"
    );
    assert_eq!(
        steered(&me, vec![Vec3::new(65.0, 0.0, 60.0)]).buttons & 2,
        0,
        "past 64 across"
    );
    let walk = steered(
        &me,
        vec![Vec3::new(0.0, 0.0, 24.0), Vec3::new(40.0, 0.0, 24.0)],
    );
    assert_eq!(walk.buttons & 2, 0, "a move of 40");
    let wet = Body {
        waterlevel: 2.0,
        ..me
    };
    assert_eq!(
        steered(&wet, vec![Vec3::new(60.0, 0.0, 24.0)]).up,
        0.0,
        "level"
    );
    assert_eq!(
        steered(&wet, vec![Vec3::new(60.0, 0.0, 25.0)]).up,
        200.0,
        "waist deep, above"
    );
}

// spec BOT-3.1, BOT-3.2: health 0 is dead; a foe 2048 away is in range
#[test]
fn the_sight_bounds_are_exact() {
    use crate::mind::in_sight;
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let none = Body {
        health: 0.0,
        ..body(3, Vec3::ZERO)
    };
    assert!(!Mode::Deathmatch.is_foe(&me, &none));
    let edge = Body {
        abs: Bounds::new(Vec3::new(2048.0, 0.0, 46.0), Vec3::new(2048.0, 0.0, 46.0)),
        ..body(3, Vec3::new(2048.0, 0.0, 46.0))
    };
    assert!(in_sight(&me, &edge).is_some());
}

// spec BOT-4.2, BOT-4.1: ammunition at exactly half is not low; of two goals that weigh the
// same, the first
#[test]
fn the_need_bounds_are_exact() {
    let weapons = Weapons::id();
    let half = Body {
        ammo: [50.0, 0.0, 0.0, 0.0],
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(weapons.item_need(&half, &item(9, "item_shells")), 2.0);
    assert_eq!(Ammo::of_box(b"item_cells"), Some(Ammo::Cells));
    assert_eq!(Ammo::Cells.most(&body(2, Vec3::ZERO)), 100.0);
    assert_eq!(choose(&[(10.0, Some(0.0)), (10.0, Some(0.0))]), Some(0));
}

// spec BOT-4.3: in coop a bot far from its friend goes to it, and to none within 256 or dead
#[test]
fn a_bot_in_coop_goes_to_its_friend() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let goal = |friend: Body| {
        let bodies = [body(2, Vec3::new(-400.0, 0.0, 24.0)), friend];
        let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
        let coop = View {
            mode: Mode::Coop,
            ..view(&bodies[0], &bodies, &[], 0.0)
        };
        mind.decide(&coop, Some(&graph), &Weapons::id());
        mind.friend_goal()
    };
    assert_eq!(goal(body(1, Vec3::new(-100.0, 0.0, 24.0))), Some(1));
    assert_eq!(
        goal(body(1, Vec3::new(-200.0, 0.0, 24.0))),
        None,
        "200 away"
    );
    let dead = Body {
        deadflag: 2.0,
        ..body(1, Vec3::new(-100.0, 0.0, 24.0))
    };
    assert_eq!(goal(dead), None);
    let monster = Body {
        flags: MONSTER,
        ..body(1, Vec3::new(-100.0, 0.0, 24.0))
    };
    assert_eq!(goal(monster), None, "no client");
}

// spec BOT-4.1: a bot that has moved less than 32 in two seconds with a route jumps and chooses
// again; one that moves does not
#[test]
fn a_stuck_bot_jumps() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let jumps = |mind: &mut Mind, x: f32, time: f64| {
        let bodies = [body(2, Vec3::new(x, 0.0, 24.0)), rocket.clone()];
        mind.decide(
            &view(&bodies[0], &bodies, &[], time),
            Some(&graph),
            &Weapons::id(),
        )
        .buttons
            & 2
    };
    assert_eq!(jumps(&mut mind, -400.0, 0.0), 0);
    assert_eq!(
        jumps(&mut mind, -400.0, 2.0),
        0,
        "where it was at 0: its first check"
    );
    assert_eq!(jumps(&mut mind, -395.0, 3.0), 0, "a second after the check");
    assert_eq!(jumps(&mut mind, -390.0, 4.0), 2, "10 in two seconds");
    assert_eq!(jumps(&mut mind, -358.0, 6.0), 0, "32 in two seconds");
}

// spec BOT-4.1: a bot keeps its route until four seconds have passed, then chooses again
#[test]
fn a_bot_chooses_again_every_four_seconds() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let far = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_supershotgun")
    };
    let near = Body {
        origin: Vec3::new(-300.0, 0.0, 0.0),
        ..item(10, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let goal = |mind: &mut Mind, items: &[Body], time: f64, x: f32| {
        let mut bodies = vec![body(2, Vec3::new(x, 0.0, 24.0))];
        bodies.extend_from_slice(items);
        mind.decide(
            &view(&bodies[0], &bodies, &[], time),
            Some(&graph),
            &Weapons::id(),
        );
        mind.item_goal()
    };
    assert_eq!(
        goal(&mut mind, std::slice::from_ref(&far), 10.0, -400.0),
        Some(9)
    );
    let both = [far, near];
    assert_eq!(
        goal(&mut mind, &both, 11.0, -380.0),
        Some(9),
        "its route holds"
    );
    assert_eq!(goal(&mut mind, &both, 13.9, -360.0), Some(9));
    assert_eq!(
        goal(&mut mind, &both, 14.0, -340.0),
        Some(10),
        "four seconds on"
    );
}

// spec BOT-6.1, BOT-7.2: the bots hold weapons by id's table unless given one, and have no
// graph until given one; a map that does not read says why
#[test]
fn the_bots_take_a_table_a_graph_and_a_seed() {
    let bots = Bots::default();
    assert_eq!(bots.weapons(), &Weapons::id());
    assert!(bots.graph().is_none());
    assert!(bots.is_empty());
    assert_eq!(bots.len(), 0);
    let mut own = Bots::new(None)
        .with_weapons(Weapons::new(Vec::new()))
        .with_seed(9);
    assert_eq!(own.weapons(), &Weapons::new(Vec::new()));
    own.set_graph(
        Bots::graph_of(
            &compiled(&lift_and_door()),
            BspFormat::Quake,
            quake(Deathmatch::Off),
        )
        .unwrap(),
    );
    assert!(own.graph().is_some());
    let error = Bots::graph_of(b"no", BspFormat::Quake, quake(Deathmatch::Off)).unwrap_err();
    assert!(
        error.to_string().starts_with("the map did not read"),
        "{error}"
    );
    assert!(own.skill(bot()).is_none());
}

// spec BOT-6.3: waist deep in water a bot does not hold the lightning gun, which discharges
// there, but the next weapon it has; at the surface it does
#[test]
fn a_bot_in_water_does_not_hold_the_lightning_gun() {
    use crate::Water;
    const LIGHTNING: f32 = 64.0;
    let weapons = Weapons::id();
    let armed = |waterlevel: f32| Body {
        items: SHOTGUN + LIGHTNING + AXE,
        ammo: [10.0, 0.0, 0.0, 50.0],
        waterlevel,
        ..body(2, Vec3::ZERO)
    };
    assert_eq!(weapons.best(&armed(1.0)).unwrap().impulse, 8);
    assert_eq!(weapons.best(&armed(2.0)).unwrap().impulse, 2);
    assert_eq!(weapons.best(&armed(3.0)).unwrap().impulse, 2);
    let (lightning, _) = weapons.by_pickup(&armed(1.0), b"weapon_lightning").unwrap();
    assert_eq!(lightning.water, Water::Discharges);
    let (rockets, _) = weapons
        .by_pickup(&armed(1.0), b"weapon_rocketlauncher")
        .unwrap();
    assert_eq!(rockets.water, Water::Fires);
}

// spec BOT-4.1: a bot whose route is done, or that found none, chooses again at most every
// half second
#[test]
fn a_bot_with_nowhere_to_go_chooses_twice_a_second() {
    let graph = Bots::graph_of(
        &compiled(&lift_and_door()),
        BspFormat::Quake,
        quake(Deathmatch::Off),
    )
    .unwrap();
    let rocket = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let goal = |mind: &mut Mind, bodies: &[Body], time: f64| {
        mind.decide(
            &view(&bodies[0], bodies, &[], time),
            Some(&graph),
            &Weapons::id(),
        );
        mind.item_goal()
    };
    let alone = [body(2, Vec3::new(-400.0, 0.0, 24.0))];
    let with_rocket = [alone[0].clone(), rocket];
    assert_eq!(goal(&mut mind, &alone, 0.0), None, "nothing it needs");
    mind.follow(Vec::new(), 0.0);
    assert_eq!(
        goal(&mut mind, &with_rocket, 0.4),
        None,
        "not yet half a second"
    );
    assert_eq!(goal(&mut mind, &with_rocket, 0.5), Some(9));
}

// spec BOT-4.1: the first check of a walk only notes where the walker stands, even beside the
// map's origin; it is stuck at the next, two seconds on, having not moved
#[test]
fn a_walks_first_check_measures_nothing() {
    let mut walk = Walk::new(vec![Vec3::new(512.0, 0.0, 24.0)]);
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    assert_eq!(walk.progress(1.0, &me), Progress::Moving);
    assert_eq!(walk.progress(2.0, &me), Progress::Moving, "its first check");
    assert_eq!(walk.progress(3.9, &me), Progress::Moving);
    assert_eq!(walk.progress(4.0, &me), Progress::Stuck);
}

// spec BOT-4.8: a bot still on the ground for 4 strides running toward its place turns 45
// degrees aside for 4 strides, to the left, and the next time to the right; a moving one runs
// straight at it
#[test]
fn a_bot_caught_on_a_corner_runs_aside() {
    let yaws = |me: &Body| {
        let mut walk = Walk::new(vec![Vec3::new(200.0, 0.0, 24.0)]);
        (0..16)
            .map(|_| match walk.stride(me) {
                Some(Stride::Run { yaw, .. }) => yaw.round(),
                Some(Stride::Wait) | None => f32::NAN,
            })
            .collect::<Vec<f32>>()
    };
    let caught = body(2, Vec3::new(0.0, 0.0, 24.0));
    let straight = [0.0; 4];
    let left = [45.0; 4];
    let right = [-45.0; 4];
    assert_eq!(
        yaws(&caught),
        [straight, left, straight, right].concat(),
        "aside after 4 still strides"
    );
    let moving = Body {
        velocity: Vec3::new(10.0, 0.0, 0.0),
        ..caught
    };
    assert_eq!(yaws(&moving), [0.0; 16], "10 a second is moving");
}

// spec BOT-2.27: a key door opens to the touch of a player that holds its key: in Quake every key
// bit of the door's `items`, in Hexen II every puzzle piece the door names. A door with no key, a
// player without it, or one holding only some of the pieces, it does not open to
#[test]
fn a_key_door_opens_to_a_player_with_its_key() {
    // `defs.qc`: "`float IT_KEY1 = 131072;`" and "`float IT_KEY2 = 262144;`".
    const IT_KEY1: f32 = 131_072.0;
    const IT_KEY2: f32 = 262_144.0;
    let door = |items: f32, pieces: &[&[u8]]| Body {
        items,
        pieces: pieces.iter().map(|piece| piece.to_vec()).collect(),
        ..body(9, Vec3::ZERO)
    };
    let player = |items: f32, pieces: &[&[u8]]| Body {
        items,
        pieces: pieces.iter().map(|piece| piece.to_vec()).collect(),
        ..body(1, Vec3::ZERO)
    };
    let gold = door(IT_KEY2, &[]);
    assert!(gold.opens_to(&player(IT_KEY2, &[])), "the gold key");
    assert!(gold.opens_to(&player(IT_KEY1 + IT_KEY2, &[])), "both keys");
    assert!(!gold.opens_to(&player(IT_KEY1, &[])), "the silver key");
    assert!(!gold.opens_to(&player(0.0, &[])), "no key");
    assert!(
        !door(0.0, &[]).opens_to(&player(IT_KEY2, &[b"gem"])),
        "no key door"
    );
    let gems = door(0.0, &[b"gem", b"crown"]);
    assert!(
        gems.opens_to(&player(0.0, &[b"crown", b"gem", b"cup"])),
        "every piece"
    );
    assert!(!gems.opens_to(&player(0.0, &[b"gem"])), "one piece");
}
