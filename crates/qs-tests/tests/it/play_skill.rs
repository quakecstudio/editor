// SPDX-License-Identifier: GPL-3.0-or-later

//! Play at a skill (L-245): the skill `preview.play` and `map.play_from_here` take reaches the
//! preview host's command line, and the host starts the game at it, so the map keeps only the
//! entities that skill plays.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::rc::Rc;

use qc_progs::Progs;
use qs_bsp::{Bsp, BspLoader};
use qs_sim::{LoadOptions, MapPlace, World};
use qs_workbench::GameOptions;
use qs_workbench::map_filter::Skill;

use crate::play_from_here::map;
use crate::shape_stairs::{PLAYER, progs_of};

/// The map's monster: the fourth entity, after the world, the player start and the light.
const MONSTER: usize = 3;

/// `spawnflags` 256, not on Easy (EDICT-8.4).
const NOT_ON_EASY: u32 = 256;

/// The world the preview host starts for a Play at `skill`: the host's command line from the
/// Play's options, read as the host reads its own, and its new game's settings.
fn played_at(skill: Skill, progs: &Progs<'_>, bsp: &Bsp<'_>) -> World {
    let words = GameOptions {
        skill: Some(skill),
        ..GameOptions::default()
    }
    .host_words()
    .unwrap();
    let args = qs_game::Args::parse_words(words).unwrap();
    let maxplayers = args.maxplayers();
    let options = LoadOptions {
        maxplayers,
        settings: args.new_game_settings(maxplayers),
        ..LoadOptions::default()
    };
    World::load(progs, "skill", bsp, Rc::new(|_: &str| None), options).unwrap()
}

// spec DIFF-3.2, EDICT-8.4: a Play at Easy and at Hard on a map whose monster is flagged not on
// Easy starts the game at that skill: the monster is spawned only at Hard
#[test]
fn a_play_keeps_the_monsters_of_its_skill() {
    let mut text = map();
    text.extend_from_slice(
        format!(
            "{{\n\"classname\" \"monster_army\"\n\"origin\" \"200 0 24\"\n\
             \"spawnflags\" \"{NOT_ON_EASY}\"\n}}\n"
        )
        .as_bytes(),
    );
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&text, None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let bytes = progs_of(&format!("{PLAYER}void() monster_army = {{}};\n"));
    let progs = Progs::read(&bytes).unwrap();
    let monster = |skill| {
        let mut world = played_at(skill, &progs, &bsp);
        world.settle(&progs).unwrap();
        (
            world.setting("skill"),
            world.map_entity(&progs, MapPlace::new(MONSTER)),
        )
    };
    let (setting, easy) = monster(Skill::Easy);
    assert_eq!(setting, Some(0.0));
    assert_eq!(easy, None, "not spawned at Easy");
    let (setting, hard) = monster(Skill::Hard);
    assert_eq!(setting, Some(2.0));
    assert!(hard.is_some(), "spawned at Hard");
}
