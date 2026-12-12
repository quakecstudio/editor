// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's bots (BOT-10): their classes' weapons, their goals and their flasks.

#![expect(
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "test code: a failed unwrap is a failed test, and a class number is a small integer"
)]

use qc_progs::Game;
use qs_sim::spawn::PlayerClass;
use qs_sim::{Body, BotSkill, Hexen2Body};

use super::{bot, item, view};
use crate::{Mind, Weapons};

/// `IT_WEAPON1` to `IT_WEAPON4` (`constant.hc`).
const WEAPON1: f32 = 4096.0;
const WEAPON2: f32 = 1.0;
const WEAPON3: f32 = 2.0;
const WEAPON4: f32 = 4.0;
/// Hexen II's impulse for the health flask.
const FLASK: u8 = 101;

/// A living Hexen II player of `class`, edict 2, holding its first two weapons, with `blue` and
/// `green` mana of 100 at most, 70 health of 100 and no flask or armour.
fn player(class: PlayerClass, blue: f32, green: f32) -> Body {
    Body {
        items: WEAPON1 + WEAPON2,
        weapon: WEAPON1,
        health: 70.0,
        hexen2: Some(Hexen2Body {
            playerclass: class.number() as f32,
            bluemana: blue,
            greenmana: green,
            max_mana: 100.0,
            max_health: 100.0,
            ..Hexen2Body::default()
        }),
        ..super::body(2, [0.0; 3])
    }
}

/// `body`'s Hexen II fields changed by `change`.
fn with(body: Body, change: impl FnOnce(&mut Hexen2Body)) -> Body {
    let mut body = body;
    change(body.hexen2.as_mut().unwrap());
    body
}

// spec BOT-10.3: each class's weapons are its own four, best first, by W_ChangeWeapon's
// impulses, each fired with the mana W_CheckNoAmmo asks of the class
#[test]
fn a_bot_holds_its_classes_best_weapon() {
    let weapons = Weapons::hexen2();
    assert_eq!(Weapons::of(Game::Hexen2), weapons);
    assert_eq!(Weapons::of(Game::Quake), Weapons::id());
    assert_eq!(Weapons::of(Game::QuakeWorld), Weapons::id());
    let all = WEAPON1 + WEAPON2 + WEAPON3 + WEAPON4;
    let impulse = |class, blue, green| {
        let body = Body {
            items: all,
            ..player(class, blue, green)
        };
        weapons.best(&body).unwrap().impulse
    };
    // Each class's fourth weapon at its least of both manas, and below it.
    for (class, least) in [
        (PlayerClass::PALADIN, 2.0),
        (PlayerClass::CRUSADER, 2.0),
        (PlayerClass::NECROMANCER, 8.0),
        (PlayerClass::ASSASSIN, 1.0),
    ] {
        assert_eq!(impulse(class, least, least), 4, "{class:?}");
        assert_ne!(
            impulse(class, least, least - 1.0),
            4,
            "{class:?} short of green"
        );
        assert_ne!(
            impulse(class, least - 1.0, least),
            4,
            "{class:?} short of blue"
        );
    }
    // The third on green alone, at each class's least.
    for (class, least) in [
        (PlayerClass::PALADIN, 2.0),
        (PlayerClass::CRUSADER, 8.0),
        (PlayerClass::NECROMANCER, 1.0),
        (PlayerClass::ASSASSIN, 3.0),
    ] {
        assert_eq!(impulse(class, 0.0, least), 3, "{class:?}");
        assert_ne!(impulse(class, 0.0, least - 1.0), 3, "{class:?} short");
    }
    // The second on blue alone; the Paladin's needs none, and the first needs none at all.
    for (class, least, empty) in [
        (PlayerClass::PALADIN, 0.0, 2),
        (PlayerClass::CRUSADER, 1.0, 1),
        (PlayerClass::NECROMANCER, 2.0, 1),
        (PlayerClass::ASSASSIN, 3.0, 1),
    ] {
        assert_eq!(impulse(class, least, 0.0), 2, "{class:?}");
        assert_eq!(impulse(class, 0.0, 0.0), empty, "{class:?} with no mana");
    }
}

// spec BOT-10.3: a weapon is held by its own class only, and a Quake player holds none of
// Hexen II's
#[test]
fn another_classes_weapon_is_not_held() {
    let weapons = Weapons::hexen2();
    let paladin = player(PlayerClass::PALADIN, 50.0, 50.0);
    let held: Vec<_> = weapons
        .best(&paladin)
        .into_iter()
        .map(|weapon| weapon.class)
        .collect();
    assert_eq!(held, [Some(PlayerClass::PALADIN)]);
    let quake = Body {
        hexen2: None,
        ..paladin
    };
    assert!(weapons.best(&quake).is_none());
}

// spec BOT-10.4: health to its max_health; a missing armour piece 30 and one worn nothing; a
// mana box as an ammunition box; a weapon's pickups, both halves of the fourth, at its value
// when not held and 5 when held; an artifact 60, and nothing to a Quake player
#[test]
fn a_hexen2_bot_weighs_its_own_items() {
    let weapons = Weapons::hexen2();
    let me = with(player(PlayerClass::CRUSADER, 90.0, 10.0), |h2| {
        h2.max_health = 120.0;
        h2.armour = [0.0, 20.0, 0.0, 0.0];
    });
    let need = |me: &Body, classname| weapons.item_need(me, &item(5, classname));
    assert_eq!(need(&me, "item_health"), 50.0);
    assert_eq!(need(&me, "item_armor_amulet"), 30.0);
    assert_eq!(need(&me, "item_armor_bracer"), 0.0, "worn");
    assert_eq!(
        need(&me, "item_mana_green"),
        2.0,
        "no weapon uses green alone yet"
    );
    assert_eq!(need(&me, "item_mana_blue"), 2.0, "not low");
    let low = with(me.clone(), |h2| h2.bluemana = 10.0);
    assert_eq!(
        need(&low, "item_mana_blue"),
        20.0,
        "low, for the second weapon"
    );
    assert_eq!(need(&me, "wp_weapon2"), 5.0, "held");
    assert_eq!(need(&me, "wp_weapon3"), 70.0);
    assert_eq!(need(&me, "wp_weapon4_head"), 100.0);
    assert_eq!(need(&me, "wp_weapon4_staff"), 100.0);
    assert_eq!(need(&me, "art_haste"), 60.0);
    assert_eq!(need(&me, "art_HealthBoost"), 60.0);
    let quake = Body { hexen2: None, ..me };
    assert_eq!(need(&quake, "art_haste"), 0.0);
    assert_eq!(need(&quake, "item_armor_amulet"), 0.0);
}

// spec BOT-10.5: a bot below half its max_health with a flask drinks it, impulse 101, at most
// every half second, before a change of weapon; one with none, or at half or above, does not
#[test]
fn a_hurt_bot_drinks_a_flask() {
    let weapons = Weapons::hexen2();
    let armed = Body {
        items: WEAPON1 + WEAPON2 + WEAPON3,
        ..player(PlayerClass::NECROMANCER, 50.0, 50.0)
    };
    let impulse = |body: &Body, time| {
        let bodies = [body.clone()];
        let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
        mind.decide(&view(&bodies[0], &bodies, &[], time), None, &weapons)
            .impulse
    };
    let hurt = with(
        Body {
            health: 49.0,
            ..armed
        },
        |h2| h2.cnt_h_boost = 1.0,
    );
    assert_eq!(impulse(&hurt, 1.0), FLASK);
    let half = Body {
        health: 50.0,
        ..hurt.clone()
    };
    assert_eq!(impulse(&half, 1.0), 3, "the best weapon instead");
    let none = with(hurt.clone(), |h2| h2.cnt_h_boost = 0.0);
    assert_eq!(impulse(&none, 1.0), 3);
    let bodies = [hurt];
    let mut mind = Mind::new(bot(), BotSkill::Normal, 1);
    let mut send = |time| {
        mind.decide(&view(&bodies[0], &bodies, &[], time), None, &weapons)
            .impulse
    };
    assert_eq!(send(1.0), FLASK);
    assert_eq!(send(1.2), 0, "within half a second");
    assert_eq!(send(1.6), FLASK);
}

// spec BOT-10.3, BOT-5.3: a Hexen II bot fights a foe it sees with its class's weapon
#[test]
fn a_hexen2_bot_fights() {
    let weapons = Weapons::hexen2();
    let me = Body {
        items: WEAPON1 + WEAPON2,
        weapon: WEAPON2,
        origin: [0.0, 0.0, 24.0],
        ..player(PlayerClass::ASSASSIN, 50.0, 0.0)
    };
    let foe = Body {
        origin: [512.0, 0.0, 24.0],
        ..super::body(3, [512.0, 0.0, 24.0])
    };
    let bodies = [me, foe];
    let mut mind = Mind::new(bot(), BotSkill::Nightmare, 1);
    let mut fired = false;
    for frame in 0..72_u32 {
        let time = f64::from(frame) / 72.0;
        let cmd = mind.decide(&view(&bodies[0], &bodies, &[3], time), None, &weapons);
        assert_eq!(cmd.impulse, 0, "its second weapon is in hand");
        fired |= cmd.buttons & 1 != 0;
    }
    assert!(fired, "it fires within a second");
}
