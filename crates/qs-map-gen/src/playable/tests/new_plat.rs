// SPDX-License-Identifier: GPL-3.0-or-later

//! Dissolution of Eternity's plats (`func_new_plat`), each kind between the start's floor and a
//! ledge no jump reaches.

use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Entity, Surface};

use super::super::MOST_DOORS;
use super::{ExitReach, HIGH, LONG, Moves, Playability, Room, Skill, WIDE, cuboid, entity, rock};
use crate::playable::Ground;

/// How high the ledge is that the exit is on.
const LEDGE: f64 = 96.0;
/// The plat drawn with its top level with the ledge: a slab, and one that fills its shaft.
const SLAB: f64 = LEDGE - 8.0;
const BLOCK: f64 = -8.0;

/// The room with its floor at 0 west of a shaft from x -64 to 64, 8 deep, its east floor the
/// ledge, and over the shaft a `func_new_plat` of `pairs` drawn from `bottom` to the ledge's
/// height, with `entities` besides.
fn ledge(pairs: &[(&str, &str)], bottom: f64, entities: Vec<Entity>) -> Playability<usize> {
    ledge_under(Vec::new(), pairs, bottom, entities)
}

/// [`ledge`]'s room with `world`'s brushes in it, as water over its low floor.
fn ledge_under(
    world: Vec<Brush>,
    pairs: &[(&str, &str)],
    bottom: f64,
    entities: Vec<Entity>,
) -> Playability<usize> {
    let mut all = vec![entity("func_new_plat", pairs, vec![over(bottom, LEDGE)])];
    all.extend(entities);
    Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-64.0, WIDE, 0.0]),
            cuboid([64.0, -WIDE, -HIGH], [LONG, WIDE, LEDGE]),
            cuboid([-64.0, -WIDE, -HIGH], [64.0, WIDE, -8.0]),
        ],
        entities: all,
        world,
    }
    .checked(Moves::Player)
    .unwrap()
}

/// A brush over the whole shaft.
fn over(bottom: f64, top: f64) -> Brush {
    cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, top])
}

/// A button of `classname` by the start that fires `target`.
fn button(classname: &str, target: &str) -> Entity {
    entity(
        classname,
        &[("target", target)],
        vec![cuboid([-300.0, -WIDE, 0.0], [-284.0, -WIDE + 8.0, 64.0])],
    )
}

// spec BOT-2.5: a PLAT2 with a height below 0, or with none, spawns at its bottom and carries
// up a player who steps onto it; one of no kind stays where it is drawn
#[test]
fn a_plat2_at_its_bottom_is_ridden_up() {
    let height = |height: &str| {
        ledge(
            &[("spawnflags", "16"), ("height", height)],
            BLOCK,
            Vec::new(),
        )
        .exit
    };
    assert_eq!(height("-96"), ExitReach::Reached);
    // It goes its own height less 8 down: 104 - 8.
    assert_eq!(height(""), ExitReach::Reached);
    assert_eq!(height("0"), ExitReach::Reached);
    let no_kind = ledge(&[("height", "-96")], BLOCK, Vec::new());
    assert_eq!(no_kind.exit, ExitReach::NotReached);
    assert_eq!(no_kind.not_judged, Vec::new());
}

// spec BOT-2.5: a PLAT2 with a targetname does not move until it is fired
#[test]
fn a_named_plat2_moves_once_fired() {
    let pairs = [
        ("spawnflags", "16"),
        ("height", "-96"),
        ("targetname", "lift"),
    ];
    assert_eq!(ledge(&pairs, BLOCK, Vec::new()).exit, ExitReach::NotReached);
    let fired = ledge(&pairs, BLOCK, vec![button("func_button", "lift")]);
    assert_eq!(fired.exit, ExitReach::Reached);
}

// spec BOT-2.5: a PLAT2 with a height above 0 spawns at its top and comes down to a player under
// it, where its box leaves room for one; one that fills its shaft lets no one under it
#[test]
fn a_plat2_at_its_top_is_called_from_under_it() {
    let pairs = [("spawnflags", "16"), ("height", "96")];
    assert_eq!(ledge(&pairs, SLAB, Vec::new()).exit, ExitReach::Reached);
    assert_eq!(ledge(&pairs, BLOCK, Vec::new()).exit, ExitReach::NotReached);
}

// spec BOT-2.5: a PLAT2 at its top comes down to a player under it in water too
#[test]
fn a_plat2_at_its_top_is_called_from_the_water_under_it() {
    let pairs = [("spawnflags", "16"), ("height", "96")];
    let found = |pairs: &[_]| {
        let water = Brush::cuboid(
            [-LONG, -WIDE, -8.0],
            [64.0, WIDE, 40.0],
            &Surface {
                texture: b"*water1".to_vec(),
                ..rock()
            },
        )
        .unwrap();
        ledge_under(vec![water], pairs, SLAB, Vec::new()).exit
    };
    assert_eq!(found(&pairs), ExitReach::Reached);
    assert_eq!(found(&pairs[1..]), ExitReach::NotReached, "of no kind");
}

/// The room with a pit 200 deep across it from x -64 to 64 and on under the east floor, where a
/// secret is, the pit's mouth filled by a `func_new_plat` of `pairs` whose top is level with
/// the floors.
fn over_a_pit(pairs: &[(&str, &str)], entities: Vec<Entity>) -> Vec<u8> {
    let mut all = vec![
        entity("func_new_plat", pairs, vec![over(-200.0, 0.0)]),
        entity(
            "trigger_secret",
            &[],
            vec![cuboid([200.0, -WIDE, -200.0], [300.0, WIDE, -150.0])],
        ),
    ];
    all.extend(entities);
    Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-64.0, WIDE, 0.0]),
            cuboid([64.0, -WIDE, -100.0], [LONG, WIDE, 0.0]),
            cuboid([64.0, -WIDE, -HIGH], [LONG, WIDE, -200.0]),
            cuboid([-64.0, -WIDE, -HIGH], [64.0, WIDE, -208.0]),
        ],
        entities: all,
        ..Room::default()
    }
    .map()
}

/// `map` compiled, for `use_it`.
fn with_ground<T>(map: &[u8], use_it: impl FnOnce(&Ground<'_>) -> T) -> T {
    let compiled = qs_map_bsp::Compiler::default().compile(map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    use_it(&Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap())
}

// spec BOT-2.5: a PLAT2 at its top is a floor where it is, carries a player down, and is left at
// its bottom by the way out there; from beside its shaft below, filled again, it is not ridden
// back up, and no one falls down the shaft past it
#[test]
fn a_plat2_at_its_top_is_ridden_down() {
    let map = over_a_pit(&[("spawnflags", "16"), ("height", "200")], Vec::new());
    with_ground(&map, |ground| {
        let found = ground.playability(Some).unwrap();
        assert_eq!(found.exit, ExitReach::Reached);
        assert_eq!(found.unreached, Vec::new());
        assert_eq!(found.not_judged, Vec::new());
        // The route to the pit stands on the plat at its top, then at its bottom under it.
        let below = [250.0, 0.0, -176.0];
        let route = ground.path([-400.0, 0.0, 24.0], below).unwrap();
        let down = route
            .points()
            .windows(2)
            .find(|pair| pair[1][2] < -100.0)
            .unwrap();
        assert_eq!(down[0][..2], down[1][..2], "{:?}", route.points());
        assert!((down[0][2] - 24.0).abs() < 2.0, "{down:?}");
        assert!((down[1][2] + 176.0).abs() < 2.0, "{down:?}");
        assert!(down[0][0].abs() <= 48.0, "{down:?}");
        assert!(
            ground
                .path(below, [-400.0, 0.0, 24.0])
                .is_none_or(|way| { way.points().last().is_none_or(|end| end[2] < -100.0) })
        );
    });
}

// spec BOT-2.5: a DN_N_WAIT plat waits at its top until fired, then goes down and comes back up,
// carrying a player each way; one that spawns at its bottom is never moved (`dn_and_wait_use`)
#[test]
fn a_plat_that_goes_down_and_waits_is_ridden_once_fired() {
    let pairs = |height| {
        [
            ("spawnflags", "1"),
            ("height", height),
            ("targetname", "lift"),
        ]
    };
    let fired = || vec![button("func_button", "lift")];
    assert_eq!(ledge(&pairs("96"), BLOCK, fired()).exit, ExitReach::Reached);
    assert_eq!(
        ledge(&pairs("96"), BLOCK, Vec::new()).exit,
        ExitReach::NotReached
    );
    assert_eq!(
        ledge(&pairs("-96"), BLOCK, fired()).exit,
        ExitReach::NotReached
    );
    // Over the pit, the trigger on it: solid where it waits, then ridden down.
    let on_it = entity("trigger_once", &[("target", "lift")], vec![over(0.0, 32.0)]);
    let down = [
        ("spawnflags", "1"),
        ("height", "200"),
        ("targetname", "lift"),
    ];
    let found = |entities| {
        with_ground(&over_a_pit(&down, entities), |ground| {
            ground.playability(Some).unwrap()
        })
    };
    assert_eq!(found(vec![on_it]).unreached, Vec::new());
    let unfired = found(Vec::new());
    assert_eq!(unfired.exit, ExitReach::Reached);
    assert_eq!(unfired.unreached.len(), 1);
}

// spec BOT-2.5: a PLT_TOGGLE plat goes to its other place each time it is fired, whichever it
// spawns at, and the flag comes before PLAT2's
#[test]
fn a_toggled_plat_is_ridden_once_fired() {
    for (flags, height) in [("2", "-96"), ("2", "96"), ("18", "-96")] {
        let pairs = [
            ("spawnflags", flags),
            ("height", height),
            ("targetname", "lift"),
        ];
        let fired = ledge(&pairs, BLOCK, vec![button("func_button", "lift")]);
        assert_eq!(fired.exit, ExitReach::Reached, "{flags} {height}");
        let left = ledge(&pairs, BLOCK, Vec::new());
        assert_eq!(left.exit, ExitReach::NotReached, "{flags} {height}");
    }
}

// spec BOT-2.5: an ELEVATOR stops at `cnt` floors `height` apart, up from where it is drawn or,
// with START_AT_TOP, down from there, and only a func_elvtr_button moves it
#[test]
fn an_elevator_is_moved_by_its_button() {
    let drawn_below = |cnt, classname: &str| {
        let pairs = [
            ("spawnflags", "4"),
            ("height", "48"),
            ("cnt", cnt),
            ("targetname", "lift"),
        ];
        let plat = entity("func_new_plat", &pairs, vec![over(-8.0, 0.0)]);
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-64.0, WIDE, 0.0]),
                cuboid([64.0, -WIDE, -HIGH], [LONG, WIDE, LEDGE]),
                cuboid([-64.0, -WIDE, -HIGH], [64.0, WIDE, -8.0]),
            ],
            entities: vec![plat, button(classname, "lift")],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(drawn_below("3", "func_elvtr_button"), ExitReach::Reached);
    assert_eq!(drawn_below("3", "func_button"), ExitReach::NotReached);
    // One floor up is 48 short of the ledge, past a jump.
    assert_eq!(drawn_below("2", "func_elvtr_button"), ExitReach::NotReached);
    let drawn_above = [
        ("spawnflags", "12"),
        ("height", "48"),
        ("cnt", "3"),
        ("targetname", "lift"),
    ];
    let found = ledge(
        &drawn_above,
        SLAB,
        vec![button("func_elvtr_button", "lift")],
    );
    assert_eq!(found.exit, ExitReach::Reached);
    assert_eq!(found.not_judged, Vec::new());
}

// spec BOT-2.5: past the doors a check follows, a plat stays where it spawns and is listed as not
// judged
#[test]
fn a_plat_past_the_most_doors_is_not_judged() {
    let plat2 = |x: f64| {
        entity(
            "func_new_plat",
            &[("spawnflags", "16"), ("height", "-96")],
            vec![cuboid([x, 100.0, 100.0], [x + 2.0, 102.0, 110.0])],
        )
    };
    let mut x = -400.0;
    let mut plats = Vec::new();
    while plats.len() <= MOST_DOORS {
        plats.push(plat2(x));
        x += 4.0;
    }
    let found = Room {
        entities: plats,
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.not_judged.len(), 1);
    assert_eq!(found.not_judged[0].classname, "func_new_plat");
}
