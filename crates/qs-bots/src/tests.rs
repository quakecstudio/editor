// SPDX-License-Identifier: GPL-3.0-or-later

//! The bots' minds on edicts made for each rule.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp_const,
    reason = "test code: a failed unwrap or index is a failed test, and the values are exact"
)]

use std::sync::LazyLock;

use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_nav::Goal;
use qs_sim::collision::Collision;
use qs_sim::protocol::Protocol;
use qs_sim::{Body, ClientId, GameBody, Motion, Skill, Team, UserCmd};
use qs_units::{Bounds, DBounds, DVec3, Vec3};

use crate::aim::{FIRE_CONE, angle_between};
use crate::fight::Fight;
use crate::weapons::AmmoReserve;
use crate::{
    Aim, Ammo, BotRng, Bots, Mind, Mode, Purpose, View, WeaponRange, Weapons, choose, follow_need,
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

/// A sealed room from x -512 to 512 and y -128 to 128, its floor at 0, with the start at its west
/// end, `world` in it and `entities`.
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

fn compiled(map: &[u8]) -> Vec<u8> {
    qs_map_bsp::Compiler::default()
        .compile(map, None)
        .unwrap()
        .bsp
}

/// A living client's edict `n` on the ground at `origin`, looking east, with the shotgun and
/// the axe.
pub(crate) fn body(n: usize, origin: Vec3) -> Body {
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

/// A way as long as its point is far from the west end of the room.
const ALONG: fn(Vec3) -> Option<f32> = |at| Some((at.x() + 400.0).abs());

/// What `me` sees among `bodies` at `time`, of `seen`.
pub(crate) fn view<'a>(me: &'a Body, bodies: &'a [Body], seen: &'a [usize], time: f64) -> View<'a> {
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

// spec BOT-4.25: the goal of the greatest need over one plus its route's length over 256, none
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
    let bounds: Vec<f32> = Skill::ALL.iter().map(|&s| Aim::of(s).error).collect();
    assert_eq!(bounds, [12.0, 7.0, 4.0, 2.0]);
    for skill in Skill::ALL {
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
    let turns: Vec<f32> = Skill::ALL.iter().map(|&s| Aim::of(s).turn).collect();
    assert_eq!(turns, [180.0, 360.0, 540.0, 900.0]);
    let reactions: Vec<f32> = Skill::ALL.iter().map(|&s| Aim::of(s).reaction).collect();
    assert_eq!(reactions, [0.6, 0.4, 0.25, 0.15]);
    assert_eq!(FIRE_CONE, 15.0);
    let me = body(2, Vec3::new(0.0, 0.0, 24.0));
    let foe = body(3, Vec3::new(512.0, 0.0, 24.0));
    let bodies = [me.clone(), foe];
    let mut mind = Mind::new(bot(), Skill::Nightmare, 1);
    let fires = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[3], time), &Weapons::id(), None)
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
    let mut turning = Mind::new(bot(), Skill::Nightmare, 1);
    let cmd = turning.decide(&view(&bodies[0], &bodies, &[3], 20.0), &Weapons::id(), None);
    let turned = angle_between(180.0, cmd.angles[1]).abs();
    assert!((turned - 900.0 * (1.0 / 72.0)).abs() < 0.01, "{turned}");
    let later = turning.decide(&view(&bodies[0], &bodies, &[3], 21.0), &Weapons::id(), None);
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
    let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(Purpose::Leave);
    let mut presses = Vec::new();
    for frame in 0..4_u8 {
        let cmd = mind.decide(
            &view(&bodies[0], &bodies, &[], f64::from(frame)),
            &Weapons::id(),
            None,
        );
        assert_eq!((cmd.forward, cmd.side, cmd.impulse), (0.0, 0.0, 0));
        presses.push(cmd.buttons);
    }
    assert_eq!(presses, [1, 0, 1, 0]);
}

// spec BOT-3.6: a bot that plays stays dead for one to two seconds before it presses fire, each time
// it dies, and not every bot for as long
#[test]
fn a_bot_that_plays_waits_before_it_respawns() {
    let dead = Body {
        deadflag: 2.0,
        health: -20.0,
        ..body(2, Vec3::ZERO)
    };
    let first_press = |mind: &mut Mind, from: f64| {
        let bodies = [dead.clone()];
        (0..300_u16)
            .map(|frame| from + f64::from(frame) / 100.0)
            .find(|&time| {
                let cmd = mind.decide(&view(&bodies[0], &bodies, &[], time), &Weapons::id(), None);
                cmd.buttons & 1 == 1
            })
            .unwrap()
            - from
    };
    let mut waits = Vec::new();
    for seed in 1..=8 {
        let mut mind = Mind::new(bot(), Skill::Normal, seed);
        waits.push(first_press(&mut mind, 10.0));
        let alive = [body(2, Vec3::ZERO)];
        mind.decide(&view(&alive[0], &alive, &[], 20.0), &Weapons::id(), None);
        waits.push(first_press(&mut mind, 30.0));
    }
    assert!(
        waits.iter().all(|wait| (1.0..=2.02).contains(wait)),
        "{waits:?}"
    );
    assert!(waits.iter().any(|wait| (wait - waits[0]).abs() > 0.1));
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

// spec BOT-3.4, BOT-3.5: a foe is in sight within 2048 and 90 degrees of the view. The bot fights the
// nearest that it sees. It fires at once at one that comes nearer than the one it fights, and reacts
// first to one that it sees after none
#[test]
fn a_bot_sees_ahead_and_fights_the_nearest() {
    use crate::view::in_sight;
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
    let mut mind = Mind::new(bot(), Skill::Nightmare, 1);
    let aim_at = |mind: &mut Mind, seen: &[usize], time: f64| {
        mind.decide(&view(&bodies[0], &bodies, seen, time), &Weapons::id(), None)
    };
    assert_eq!(aim_at(&mut mind, &[4], 0.0).buttons & 1, 0, "just seen");
    assert_eq!(aim_at(&mut mind, &[3, 4], 0.01).buttons & 1, 1, "nearer");
    aim_at(&mut mind, &[], 0.02);
    assert_eq!(aim_at(&mut mind, &[3], 0.03).buttons & 1, 0, "seen anew");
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
    let mut mind = Mind::new(bot(), Skill::Normal, 1);
    let impulse = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[], time), &weapons, None)
            .impulse
    };
    let menu = b"Choose\n\x90\x95\x91 Red\n\x90\x96\x91 Blue\n";
    let mut taken = Vec::new();
    for round in 1..=16 {
        let time = f64::from(2 * round);
        mind.read_centerprint(menu);
        taken.push(impulse(&mut mind, time));
        assert_eq!(impulse(&mut mind, time + 0.6), 2, "then its weapon's");
    }
    assert!(
        taken.iter().all(|choice| [3, 4].contains(choice)),
        "{taken:?}"
    );
    assert!(taken.contains(&3) && taken.contains(&4), "{taken:?}");
    mind.read_centerprint(b"You need the gold key");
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
    let mut mind = Mind::new(bot(), Skill::Normal, 1);
    let impulse = |mind: &mut Mind, time: f64| {
        mind.decide(&view(&bodies[0], &bodies, &[], time), &weapons, None)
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
        Mind::new(bot(), Skill::Normal, 1)
            .decide(&view(&bodies[0], &bodies, &[], 1.0), &weapons, None)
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

// spec BOT-6.4: a bot whose weapon in hand strikes only within reach, id's axe, chases the foe it
// fights before all else, when it knows a way to it; with a weapon that strikes from afar it does
// not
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
    assert_eq!(reach(AXE), Some(WeaponRange::Melee));
    assert_eq!(reach(SHOTGUN), Some(WeaponRange::Ranged));
    assert_eq!(reach(0.0), None, "no weapon of the table in hand");
    let goal = |weapon, foe_at: f32, way: Option<f32>| {
        let me = Body {
            weapon,
            ..body(2, Vec3::new(-400.0, 0.0, 24.0))
        };
        let foe = body(3, Vec3::new(foe_at, 0.0, 24.0));
        let bodies = [me, foe, item(9, "weapon_rocketlauncher")];
        let mut mind = Mind::new(bot(), Skill::Normal, 1);
        let long = |at: Vec3| {
            if (at.x() - foe_at).abs() < 1.0 {
                way
            } else {
                Some(0.0)
            }
        };
        mind.test_destination(&view(&bodies[0], &bodies, &[3], 0.0), &weapons, &long);
        (mind.foe_goal(), mind.item_goal())
    };
    assert_eq!(goal(AXE, -300.0, Some(100.0)), (Some(3), None));
    assert_eq!(goal(AXE, 448.0, Some(9000.0)), (Some(3), None), "far off");
    assert_eq!(goal(AXE, 448.0, None), (None, Some(9)), "no way to it");
    assert_eq!(
        goal(SHOTGUN, -300.0, Some(100.0)),
        (None, Some(9)),
        "it shoots from where it is"
    );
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
    let aim = Aim::of(Skill::Nightmare);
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

// spec BOT-3.4, BOT-5.1: a bot aims from its eye at the middle of its foe's box, off by an error
// within its bound, the same error for half a second and a fresh one after
#[test]
fn a_bot_aims_at_its_foes_middle() {
    use crate::view::{apart, eye, middle};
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
    let mut mind = Mind::new(bot(), Skill::Easy, 1);
    let mut aims = Vec::new();
    for time in [0.0, 0.2, 0.4, 0.6] {
        mind.decide(&view(&bodies[0], &bodies, &[3], time), &Weapons::id(), None);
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
    let [ep, ey] = Aim::of(Skill::Easy).draw_error(&mut BotRng::new(1, bot()));
    assert_eq!(
        aims[0],
        [ep, true_yaw + ey],
        "the first draw of its own numbers"
    );
}

// spec BOT-7.1: a bot that looks at its foe runs on the way it goes, as fast: its speeds are split
// between forward and side by where it looks
#[test]
fn a_bot_runs_on_as_it_looks_at_its_foe() {
    let bodies = [body(2, Vec3::ZERO), body(3, Vec3::new(0.0, 300.0, 0.0))];
    let mut fight = Fight::new(Skill::Nightmare);
    let going = UserCmd {
        forward: 400.0,
        ..UserCmd::default()
    };
    let cmd = fight.fight(
        &view(&bodies[0], &bodies, &[3], 0.0),
        &Weapons::id(),
        &mut BotRng::new(1, bot()),
        going,
        None,
    );
    let yaw = cmd.angles[1];
    assert!(
        (yaw - 12.5).abs() < 0.1,
        "900 degrees a second to the foe: {yaw}"
    );
    // The server reads the yaw as 11.25 degrees, 8 of its steps.
    let (sin, cos) = 11.25_f32.to_radians().sin_cos();
    assert!((cmd.forward - 400.0 * cos).abs() < 0.6, "{cmd:?}");
    assert!(
        (cmd.side - 400.0 * sin).abs() < 0.6,
        "to its right: {cmd:?}"
    );
}

// spec BOT-4.30: a bot looks all round though the game cuts its view to steps, wherever it looks first and
// however slowly it turns
#[test]
fn a_bot_looks_round_by_steps_that_the_game_keeps() {
    let fight = Fight::new(Skill::Easy);
    let mut view_yaw = 0.0;
    for frame in 0..200 {
        let me = Body {
            v_angle: [0.0, view_yaw, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me];
        let view = View {
            frametime: 1.0 / 144.0,
            ..view(&bodies[0], &bodies, &[], 0.0)
        };
        let [_, yaw, _] = fight.turn_left(&view);
        let turned = angle_between(view_yaw, Protocol::NETQUAKE.wire_angle(yaw));
        assert!(turned > 0.0, "frame {frame}: from {view_yaw} to {yaw}");
        view_yaw = Protocol::NETQUAKE.wire_angle(yaw);
    }
}

// spec NAV-6.4: a player shoots at the thing that it uses though it sees a foe, at its middle, or
// with an axe at what is nearest of it; one that swims up meanwhile so as not to sink shoots too
#[test]
fn a_bot_shoots_at_a_thing_before_its_foes() {
    let panel = Body {
        abs: Bounds::new(Vec3::new(-90.0, -90.0, -40.0), Vec3::new(10.0, 10.0, -30.0)),
        ..body(4, Vec3::ZERO)
    };
    for (weapon, pitch, yaw, up) in [
        (SHOTGUN, 41.0, -135.0, 0.0),
        (SHOTGUN, 41.0, -135.0, 60.0),
        (AXE, 90.0, 0.0, 0.0),
    ] {
        let me = Body {
            weapon,
            items: weapon,
            v_angle: [pitch, yaw, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, body(3, Vec3::new(0.0, 300.0, 0.0)), panel.clone()];
        let cmd = Fight::new(Skill::Nightmare).fight(
            &view(&bodies[0], &bodies, &[3], 0.0),
            &Weapons::id(),
            &mut BotRng::new(1, bot()),
            UserCmd {
                up,
                ..UserCmd::default()
            },
            Some(&panel),
        );
        let [at_pitch, at_yaw, _] = cmd.angles;
        assert!(
            (at_pitch - pitch).abs() < 1.0 && (at_yaw - yaw).abs() < 1.5,
            "{weapon} {up}: {:?}",
            cmd.angles
        );
        assert_eq!(cmd.buttons & 1, 1, "{weapon} {up}: it fires");
    }
}

// spec BOT-6.5: a bot that looks for the way out fires its last five shells at no foe, takes the
// axe, and shoots at a panel with the last one; one that plays fires them all
#[test]
fn a_bot_that_leaves_keeps_its_last_shots() {
    let panel = body(4, Vec3::new(200.0, 0.0, 0.0));
    let acts = |keeps, shells, target: Option<&Body>| {
        let me = Body {
            weapon: SHOTGUN,
            items: SHOTGUN + AXE,
            ammo: [shells, 0.0, 0.0, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, body(3, Vec3::new(200.0, 0.0, 0.0)), panel.clone()];
        let mut fight = Fight::new(Skill::Nightmare);
        fight.reserve = keeps;
        let mut rng = BotRng::new(1, bot());
        let mut at = |time| {
            let view = view(&bodies[0], &bodies, &[3], time);
            fight.fight(&view, &Weapons::id(), &mut rng, UserCmd::default(), target)
        };
        let first = at(0.0);
        (first.impulse, at(5.0).buttons & 1)
    };
    assert_eq!(acts(AmmoReserve::LastShots, 5.0, None), (1, 0));
    assert_eq!(acts(AmmoReserve::LastShots, 6.0, None), (0, 1));
    assert_eq!(acts(AmmoReserve::LastShots, 1.0, Some(&panel)), (0, 1));
    assert_eq!(acts(AmmoReserve::Nothing, 1.0, None), (0, 1));
}

// spec BOT-6.7, BOT-6.9: a bot with its feet in water does not fire the lightning gun that it has in
// hand, at a foe or at a thing, while it waits to change it
#[test]
fn a_bot_in_water_does_not_fire_the_lightning_gun() {
    const LIGHTNING: f32 = 64.0;
    let panel = body(4, Vec3::new(400.0, 0.0, 0.0));
    let fires = |waterlevel, target: Option<&Body>| {
        let me = Body {
            weapon: LIGHTNING,
            items: LIGHTNING,
            ammo: [0.0, 0.0, 0.0, 50.0],
            waterlevel,
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, body(3, Vec3::new(200.0, 0.0, 0.0)), panel.clone()];
        let mut fight = Fight::new(Skill::Nightmare);
        let mut rng = BotRng::new(1, bot());
        let mut at = |time| {
            let view = view(&bodies[0], &bodies, &[3], time);
            fight.fight(&view, &Weapons::id(), &mut rng, UserCmd::default(), target)
        };
        at(0.0);
        at(5.0).buttons & 1 != 0
    };
    for target in [None, Some(&panel)] {
        assert!(fires(0.0, target));
        assert!(!fires(1.0, target));
        assert!(!fires(2.0, target));
    }
}

// spec BOT-6.6: a bot shoots at a thing near it with a weapon that does not burst, waiting until it
// holds that; at one far off, or with nothing else, it fires its rockets
#[test]
fn a_bot_does_not_blow_itself_off_a_ledge() {
    let acts = |far: f32, shells| {
        let me = Body {
            weapon: ROCKETS,
            items: SHOTGUN + ROCKETS + AXE,
            ammo: [shells, 0.0, 5.0, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, body(4, Vec3::new(far, 0.0, 0.0))];
        let mut fight = Fight::new(Skill::Nightmare);
        let mut rng = BotRng::new(1, bot());
        let mut at = |time| {
            let view = view(&bodies[0], &bodies, &[], time);
            let going = UserCmd::default();
            fight.fight(&view, &Weapons::id(), &mut rng, going, Some(&bodies[1]))
        };
        let first = at(0.0);
        (first.impulse, at(5.0).buttons & 1)
    };
    assert_eq!(acts(100.0, 10.0), (2, 0));
    assert_eq!(acts(300.0, 10.0), (0, 1));
    assert_eq!(acts(100.0, 0.0), (0, 1));
}

// spec BOT-7.4: wherever a bot looks at a foe, its move takes it the way that it walks, on land and in
// the water
#[test]
fn a_bot_that_looks_at_its_foe_keeps_to_its_way() {
    let mut turned = 0;
    for (waterlevel, step) in [0.0, 2.0].into_iter().zip([0_u16, 1]) {
        for n in 0..72_u16 {
            let (sin, cos) = f32::from(5 * n).to_radians().sin_cos();
            let foe = Vec3::new(300.0 * cos, 300.0 * sin, f32::from(n % 7) * 60.0 - 180.0);
            let me = Body {
                waterlevel,
                v_angle: [0.0, f32::from(5 * n), 0.0],
                ..body(2, Vec3::ZERO)
            };
            let bodies = [me, body(3, foe)];
            let walk = UserCmd {
                angles: [0.0, f32::from(37 * (n + step) % 360), 0.0],
                forward: 400.0,
                ..UserCmd::default()
            };
            let cmd = Fight::new(Skill::Nightmare).fight(
                &view(&bodies[0], &bodies, &[3], 0.0),
                &Weapons::id(),
                &mut BotRng::new(1, bot()),
                walk,
                None,
            );
            let way = |cmd: UserCmd| {
                let (forward, right) = bodies[0].move_vectors(cmd.angles);
                forward * cmd.forward + right * cmd.side + Vec3::new(0.0, 0.0, cmd.up)
            };
            assert!((way(cmd) - way(walk)).length() < 1.5, "{walk:?} {cmd:?}");
            turned += usize::from(cmd.side.abs() > 1.0);
        }
    }
    assert!(turned > 100, "{turned}");
}

// spec BOT-7.2: a bot in no level that it can go about in stands, though there is something it
// needs, and still fires at the foe it sees
#[test]
fn a_bot_with_no_level_stands_and_fights() {
    let bodies = [
        body(2, Vec3::ZERO),
        body(3, Vec3::new(300.0, 0.0, 0.0)),
        item(9, "weapon_rocketlauncher"),
    ];
    let mut mind = Mind::new(bot(), Skill::Nightmare, 1);
    let mut fires = false;
    for time in [0.0, 0.5, 1.0] {
        let seen = view(&bodies[0], &bodies, &[3], time);
        let cmd = mind.decide(&seen, &Weapons::id(), None);
        assert_eq!((cmd.forward, cmd.side), (0.0, 0.0));
        fires |= cmd.buttons & 1 != 0;
    }
    assert!(fires);
}

/// When a bot that chooses ten times a second goes for `goal`, in seconds: whether it does in each
/// of `spans`, all along.
fn goes_for_all_along(
    bodies: &[Body],
    seen: &[usize],
    spans: &[(std::ops::Range<u16>, bool)],
    way: f32,
    goal: impl Fn(&Mind) -> Option<usize>,
) {
    let mut mind = Mind::new(bot(), Skill::Normal, 1);
    let mut was = Vec::new();
    for tenth in 0..spans
        .last()
        .map_or(0, |(span, _)| span.end.saturating_mul(10))
    {
        let view = View {
            frametime: 0.1,
            ..view(&bodies[0], bodies, seen, f64::from(tenth) / 10.0)
        };
        mind.test_destination(&view, &Weapons::id(), &|_| Some(way));
        was.push(goal(&mind).is_some());
    }
    for (span, does) in spans {
        let span = usize::from(span.start) * 10..usize::from(span.end) * 10;
        assert!(
            was[span.clone()].iter().all(|is| is == does),
            "{span:?}: {was:?}"
        );
    }
}

// spec BOT-4.26: an item that a bot has gone for longer than its way takes is passed over for ten
// seconds, and the next time for twice as long, and so is a foe that a bot with a blade does not
// get the better of
#[test]
fn what_is_not_got_in_time_is_passed_over() {
    let spans = [
        (0..10, true),
        (12..21, false),
        (22..32, true),
        (34..52, false),
        (55..63, true),
    ];
    let rocket = [body(2, Vec3::ZERO), item(9, "weapon_rocketlauncher")];
    // At 160 units to a second the way takes one, besides the ten.
    goes_for_all_along(&rocket, &[], &spans, 160.0, Mind::item_goal);
    let long = [(0..59, true), (62..70, false), (73..100, true)];
    goes_for_all_along(&rocket, &[], &long, 100_000.0, Mind::item_goal);
    let me = Body {
        weapon: AXE,
        ..body(2, Vec3::ZERO)
    };
    let foe = [me, body(3, Vec3::new(100.0, 0.0, 0.0))];
    goes_for_all_along(&foe, &[3], &spans, 160.0, Mind::foe_goal);
}

// spec BOT-4.25: a bot that is there to leave takes only what it is short of, and heads for the
// exit otherwise; one that plays takes all it needs, and looks about with nothing to take
#[test]
fn a_bot_that_leaves_takes_only_what_it_is_short_of() {
    let goes_to = |purpose, classname: &str, health| {
        let me = Body {
            health,
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, item(9, classname)];
        let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(purpose);
        mind.test_destination(&view(&bodies[0], &bodies, &[], 0.0), &Weapons::id(), &ALONG)
    };
    let at_item = Goal::Place(Vec3::new(0.0, 0.0, 24.0));
    assert_eq!(goes_to(Purpose::Play, "item_health", 96.0), at_item);
    assert_eq!(goes_to(Purpose::Leave, "item_health", 96.0), Goal::Exit);
    assert_eq!(goes_to(Purpose::Leave, "item_health", 40.0), at_item);
    assert_eq!(
        goes_to(Purpose::Leave, "item_health", 100.0),
        Goal::Exit,
        "nothing to take"
    );
    assert_eq!(goes_to(Purpose::Play, "item_health", 100.0), Goal::Explore);
}

// spec BOT-4.31: a bot on its way through a level goes for an item that is near, and for no far one, with
// or without something to shoot with; one that plays goes for either
#[test]
fn a_bot_that_leaves_goes_out_of_its_way_only_a_little() {
    let goes = |purpose, shells, length| {
        let me = Body {
            health: 40.0,
            ammo: [shells, 0.0, 0.0, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, item(9, "item_health")];
        let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(purpose);
        let view = view(&bodies[0], &bodies, &[], 0.0);
        mind.test_destination(&view, &Weapons::id(), &|_| Some(length));
        mind.item_goal() == Some(9)
    };
    for purpose in [Purpose::Leave, Purpose::SeeAll] {
        assert!(goes(purpose, 25.0, 480.0), "{purpose:?}");
        assert!(!goes(purpose, 25.0, 481.0), "{purpose:?}");
        assert!(!goes(purpose, 0.0, 481.0), "{purpose:?}");
    }
    assert!(goes(Purpose::Play, 25.0, 481.0));
}

// spec BOT-4.32: a bot that has no way on fetches an item from afar when it has nothing to shoot with, and
// keeps to it when it chooses again, until it has the item; then a far item is no goal again
#[test]
fn a_bot_with_no_way_on_and_no_shots_fetches_an_item() {
    let far = |_: Vec3| Some(5000.0);
    let me = |shells, health| Body {
        health,
        ammo: [shells, 0.0, 0.0, 0.0],
        ..body(2, Vec3::ZERO)
    };
    let fetches = |shells, health, length: &dyn Fn(Vec3) -> Option<f32>| {
        let bodies = [me(shells, health), item(9, "item_health")];
        let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(Purpose::Leave);
        let view = view(&bodies[0], &bodies, &[], 0.0);
        let does = mind.test_fetch_item(&view, &Weapons::id(), length);
        assert_eq!(does, mind.item_goal() == Some(9));
        does.then_some(mind)
    };
    assert!(fetches(25.0, 40.0, &far).is_none(), "it has shells");
    assert!(fetches(0.0, 100.0, &far).is_none(), "it needs none");
    assert!(fetches(0.0, 40.0, &|_| None).is_none(), "no way there");
    let mut mind = fetches(0.0, 40.0, &far).unwrap();
    let mut goal_at = |time, health| {
        let bodies = [me(0.0, health), item(9, "item_health")];
        let view = view(&bodies[0], &bodies, &[], time);
        mind.test_destination(&view, &Weapons::id(), &far);
        mind.item_goal()
    };
    assert_eq!(goal_at(5.0, 40.0), Some(9), "still on its way");
    assert_eq!(goal_at(6.0, 100.0), None);
    assert_eq!(goal_at(60.0, 40.0), None, "a far one is no goal again");
}

// spec BOT-4.31: a bot on its way through a level that turns from an item, because there is no way to
// it now, does not go back for it for 30 seconds, and the next time for 60; one that plays may at once
#[test]
fn a_bot_that_leaves_does_not_go_back_and_forth_between_items() {
    let times = |purpose| {
        let bodies = [body(2, Vec3::ZERO), item(9, "weapon_rocketlauncher")];
        let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(purpose);
        let mut set_out = Vec::new();
        for time in 0..100_u8 {
            // The way there is lost as soon as the bot has gone for it.
            let is_lost = mind.item_goal().is_some();
            let last = mind.item_goal();
            let time = f64::from(time) * 5.0;
            mind.test_destination(
                &view(&bodies[0], &bodies, &[], time),
                &Weapons::id(),
                &|_| (!is_lost).then_some(100.0),
            );
            if last.is_none() && mind.item_goal().is_some() {
                set_out.push(time);
            }
        }
        set_out
    };
    assert_eq!(times(Purpose::Leave), [0.0, 35.0, 100.0, 225.0, 470.0]);
    assert_eq!(times(Purpose::Play)[..3], [0.0, 10.0, 20.0]);
}

// spec BOT-6.4: a bot with a blade chases a foe when it is there to play, and goes on when it is
// there to leave
#[test]
fn a_bot_that_leaves_chases_no_foe() {
    let goes_to = |purpose| {
        let me = Body {
            weapon: AXE,
            ..body(2, Vec3::ZERO)
        };
        let bodies = [me, body(3, Vec3::new(100.0, 0.0, 0.0))];
        let mut mind = Mind::new(bot(), Skill::Normal, 1).with_purpose(purpose);
        mind.test_destination(
            &view(&bodies[0], &bodies, &[3], 0.0),
            &Weapons::id(),
            &ALONG,
        )
    };
    assert!(matches!(goes_to(Purpose::Play), Goal::Place(_)));
    assert_eq!(goes_to(Purpose::Leave), Goal::Exit);
    assert_eq!(goes_to(Purpose::SeeAll), Goal::ExploreEverything);
}

// spec BOT-6.8: a bot stays to shoot at a foe that it sees for as long as its shots do something, and
// for four seconds more; not without ammunition to spare, and not at a foe out of sight
#[test]
fn a_bot_stays_to_shoot_at_a_foe_that_it_hurts() {
    let stays = |fight: &mut Fight, shells, health, seen: &[usize], frames: u16| {
        let me = Body {
            ammo: [shells, 0.0, 0.0, 0.0],
            ..body(2, Vec3::ZERO)
        };
        let foe = Body {
            health,
            ..body(3, Vec3::new(200.0, 0.0, 0.0))
        };
        let bodies = [me, foe];
        let mut stayed = true;
        for _ in 0..frames {
            let view = view(&bodies[0], &bodies, seen, 0.0);
            fight.pick_foe(&view);
            stayed = fight.is_worth_a_stay(&view, &Weapons::id());
        }
        stayed
    };
    let new = || {
        let mut fight = Fight::new(Skill::Hard);
        fight.reserve = AmmoReserve::LastShots;
        fight
    };
    // Four seconds are 288 frames.
    let mut fight = new();
    assert!(stays(&mut fight, 25.0, 60.0, &[3], 280));
    assert!(!stays(&mut fight, 25.0, 60.0, &[3], 20), "in vain");
    assert!(stays(&mut fight, 25.0, 40.0, &[3], 280), "it hurt the foe");
    assert!(!stays(&mut fight, 25.0, 40.0, &[3], 20), "in vain again");
    fight.forget_stays();
    assert!(
        stays(&mut fight, 25.0, 40.0, &[3], 1),
        "the level began again"
    );
    assert!(!stays(&mut new(), 5.0, 60.0, &[3], 1), "its last shots");
    assert!(!stays(&mut new(), 25.0, 60.0, &[], 1), "out of sight");
}

// spec BOT-4.33: a bot that strikes a foe with its axe for four seconds and does nothing to it does so in
// vain, until the foe is hurt or the bot has another weapon; one that is too far to strike does not
#[test]
fn a_bot_knows_that_its_axe_does_nothing() {
    let strikes = |fight: &mut Fight, health, away, frames: u16| {
        let me = Body {
            weapon: AXE,
            items: AXE,
            ..body(2, Vec3::ZERO)
        };
        let foe = Body {
            health,
            // As high as the bot's eye, so that it need not turn.
            ..body(3, Vec3::new(away, 0.0, 20.0))
        };
        let bodies = [me, foe];
        let mut rng = BotRng::new(1, bot());
        for frame in 0..frames {
            let view = view(&bodies[0], &bodies, &[3], f64::from(frame) / 72.0);
            let still = view.stand_still();
            fight.fight(&view, &Weapons::id(), &mut rng, still, None);
        }
        let armed = Body {
            weapon: SHOTGUN,
            ..bodies[0].clone()
        };
        let in_vain = |me| fight.attacks_in_vain(&view(me, &bodies, &[3], 0.0), 3);
        [in_vain(&bodies[0]), in_vain(&armed)]
    };
    let mut fight = Fight::new(Skill::Hard);
    assert_eq!(strikes(&mut fight, 60.0, 40.0, 280), [false, false]);
    assert_eq!(strikes(&mut fight, 60.0, 40.0, 100), [true, false]);
    assert_eq!(strikes(&mut fight, 40.0, 40.0, 60), [false, false], "hurt");
    let mut fight = Fight::new(Skill::Hard);
    assert_eq!(strikes(&mut fight, 60.0, 200.0, 400), [false, false], "far");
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
    let cmd = Mind::new(bot(), Skill::Normal, 1).decide(
        &view(&bodies[0], &bodies, &[], 0.0),
        &Weapons::id(),
        None,
    );
    assert_eq!(cmd.angles, [10.0, 45.0, 0.0]);
}

// spec BOT-3.1, BOT-3.4: health 0 is dead; a foe 2048 away is in range
#[test]
fn the_sight_bounds_are_exact() {
    use crate::view::in_sight;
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

// spec BOT-4.2, BOT-4.25: ammunition at exactly half is not low; of two goals that weigh the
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
    let goal = |friend: Body| {
        let bodies = [body(2, Vec3::new(-400.0, 0.0, 24.0)), friend];
        let mut mind = Mind::new(bot(), Skill::Normal, 1);
        let coop = View {
            mode: Mode::Coop,
            ..view(&bodies[0], &bodies, &[], 0.0)
        };
        mind.test_destination(&coop, &Weapons::id(), &ALONG);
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

// spec BOT-4.25: a bot keeps its goal until four seconds have passed, then chooses again
#[test]
fn a_bot_chooses_again_every_four_seconds() {
    let far = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_supershotgun")
    };
    let near = Body {
        origin: Vec3::new(-300.0, 0.0, 0.0),
        ..item(10, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), Skill::Normal, 1);
    let goal = |mind: &mut Mind, items: &[Body], time: f64, x: f32| {
        let mut bodies = vec![body(2, Vec3::new(x, 0.0, 24.0))];
        bodies.extend_from_slice(items);
        mind.test_destination(
            &view(&bodies[0], &bodies, &[], time),
            &Weapons::id(),
            &ALONG,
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

// spec BOT-6.1: the bots hold weapons by id's table unless given one
#[test]
fn the_bots_take_a_table_and_a_seed() {
    let bots = Bots::default();
    assert_eq!(bots.weapons(), &Weapons::id());
    assert!(bots.is_empty());
    assert_eq!(bots.len(), 0);
    let own = Bots::default()
        .with_weapons(Weapons::new(Vec::new()))
        .with_seed(9);
    assert_eq!(own.weapons(), &Weapons::new(Vec::new()));
    assert!(own.skill(bot()).is_none());
}

// spec BOT-6.3, BOT-6.9: in water a bot does not hold the lightning gun, which discharges there, but
// the next weapon it has; on land it does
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
    assert_eq!(weapons.best(&armed(0.0)).unwrap().impulse, 8);
    assert_eq!(weapons.best(&armed(1.0)).unwrap().impulse, 2);
    assert_eq!(weapons.best(&armed(2.0)).unwrap().impulse, 2);
    assert_eq!(weapons.best(&armed(3.0)).unwrap().impulse, 2);
    let (lightning, _) = weapons.by_pickup(&armed(1.0), b"weapon_lightning").unwrap();
    assert_eq!(lightning.water, Water::Discharges);
    let (rockets, _) = weapons
        .by_pickup(&armed(1.0), b"weapon_rocketlauncher")
        .unwrap();
    assert_eq!(rockets.water, Water::Fires);
}

// spec BOT-4.25: a bot that only looks about, or has come to its goal, chooses again at most every
// half second
#[test]
fn a_bot_with_nowhere_to_go_chooses_twice_a_second() {
    let rocket = Body {
        origin: Vec3::new(-100.0, 0.0, 0.0),
        ..item(9, "weapon_rocketlauncher")
    };
    let mut mind = Mind::new(bot(), Skill::Normal, 1);
    let goal = |mind: &mut Mind, bodies: &[Body], time: f64| {
        mind.test_destination(&view(&bodies[0], bodies, &[], time), &Weapons::id(), &ALONG);
        mind.item_goal()
    };
    let alone = [body(2, Vec3::new(-400.0, 0.0, 24.0))];
    let with_rocket = [alone[0].clone(), rocket];
    assert_eq!(goal(&mut mind, &alone, 0.0), None, "nothing it needs");
    assert_eq!(
        goal(&mut mind, &with_rocket, 0.4),
        None,
        "not yet half a second"
    );
    assert_eq!(goal(&mut mind, &with_rocket, 0.5), Some(9));
}

// spec BOT-1.11: a box that stands is a thing, and so is a brush model that can be broken; what
// moves, a client, a monster, a trigger, a wall and a door that takes damage are not
#[test]
fn a_thing_stands_in_the_way() {
    let of = |solid: f32| Body {
        solid,
        velocity: Vec3::ZERO,
        flags: 0.0,
        takedamage: 0.0,
        ..body(9, Vec3::ZERO)
    };
    let breakable = |classname: &[u8]| Body {
        classname: classname.to_vec(),
        takedamage: 1.0,
        ..of(4.0)
    };
    assert!(of(2.0).is_thing() && of(3.0).is_thing(), "a box");
    assert!(breakable(b"breakable_brush").is_thing(), "a crate");
    let moves = Body {
        velocity: Vec3::new(1.0, 0.0, 0.0),
        ..of(2.0)
    };
    assert!(!moves.is_thing(), "it moves");
    // `FL_CLIENT` and `FL_MONSTER`.
    for flags in [8.0, 32.0] {
        assert!(!Body { flags, ..of(3.0) }.is_thing(), "{flags}");
    }
    assert!(!of(1.0).is_thing(), "a trigger");
    assert!(!of(4.0).is_thing(), "a wall");
    for class in [b"door".as_slice(), b"door_rotating", b"func_button"] {
        assert!(!breakable(class).is_thing(), "{class:?}");
    }
}
