// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use qc_codegen::compile_module;
use qc_edict::system::SystemDefs;
use qc_progs::{Game, Progs, ReadOptions};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Etype;

use crate::clients::ClientId;
use crate::fixtures::{MapSpec, bsp};
use crate::world::{LoadOptions, MaxPlayers, World};

/// QuakeWorld's frame of 1/72 second, as its clients send their moves.
const TIC: f64 = 1.0 / 72.0;

/// The progs of QuakeWorld's system definitions, a `worldspawn` that precaches the player's
/// model and an empty function for every other entry point.
fn quake_world_progs() -> Vec<u8> {
    let defs = SystemDefs::of(Game::QuakeWorld);
    let mut bodies = String::from(
        "string(string s) precache_model = #20;\n\
         void() worldspawn = { precache_model(\"progs/player.mdl\"); };\n",
    );
    for var in defs.globals() {
        if var.etype == Etype::Function && var.name != "worldspawn" {
            writeln!(bodies, "void() {} = {{}};", var.name).unwrap();
        }
    }
    let files = [("defs.qc", defs.defs_source()), ("bodies.qc", bodies)];
    let names = files.each_ref().map(|(name, _)| (*name).to_owned());
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.into_iter().enumerate() {
        db.set_file(FileId::new(i), PathBuf::from(name), text.into_bytes());
        input.compiled.push(FileId::new(i));
    }
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone()).unwrap();
    qc_progs::write(&compiled.progs).unwrap()
}

/// A settled QuakeWorld world of the fixture map with `players` client slots.
fn settled(progs: &Progs<'_>, players: i32) -> World {
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut world = World::load(
        progs,
        "room",
        &map,
        Rc::new(|_: &str| None),
        LoadOptions {
            maxplayers: MaxPlayers::new(players),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    world.settle(progs).unwrap();
    world
}

/// Client `id` through `connect` with `userinfo`, `spawn`, `soundlist` and `begin`, a frame
/// each.
fn sign_on(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    for text in [
        format!("connect \"{userinfo}\""),
        "spawn 1 0".to_owned(),
        "soundlist 1 0".to_owned(),
        "begin 1".to_owned(),
    ] {
        world.client_command(id, &text);
        world.frame(progs, TIC).unwrap();
    }
}

fn frames(world: &mut World, progs: &Progs<'_>, n: usize) {
    for _ in 0..n {
        world.frame(progs, TIC).unwrap();
    }
}

// spec QW-9.5: a client may change its name six times within five seconds of its first
// change; the seventh drops it
#[test]
fn a_seventh_quick_rename_drops_the_client() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    for (renames, spawned) in [(6, true), (7, false)] {
        let mut world = settled(&progs, 1);
        let id = ClientId::new(0).unwrap();
        sign_on(&mut world, &progs, id, "\\name\\a");
        for n in 0..renames {
            world.client_command(id, &format!("setinfo name b{n}"));
            world.frame(&progs, TIC).unwrap();
        }
        assert_eq!(world.is_spawned(id), spawned, "{renames}");
    }
}

// spec QW-9.5: a player past `maxclients` is refused, "server is full"
// spec QW-9.7: a dropped client's slot is a zombie, counted as in use until `zombietime` has
// passed
#[test]
fn a_zombie_fills_the_server_until_its_time_is_up() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert!(world.set_setting("maxclients", 1.0));
    let (first, second) = (ClientId::new(0).unwrap(), ClientId::new(1).unwrap());
    sign_on(&mut world, &progs, first, "\\name\\a");
    sign_on(&mut world, &progs, second, "\\name\\b");
    assert!(!world.is_spawned(second), "full");
    world.drop_quakeworld(&progs, first).unwrap();
    sign_on(&mut world, &progs, second, "\\name\\b");
    assert!(!world.is_spawned(second), "the zombie holds the slot");
    // `zombietime` 2 is 144 frames of 1/72 second: the connect 135 frames after the drop is
    // refused, the one 149 after taken.
    frames(&mut world, &progs, 130);
    sign_on(&mut world, &progs, second, "\\name\\b");
    assert!(!world.is_spawned(second), "1.875 seconds");
    frames(&mut world, &progs, 10);
    sign_on(&mut world, &progs, second, "\\name\\b");
    assert!(world.is_spawned(second));
}

// spec QW-9.7: a paused server with no player connected is unpaused; one with a player stays
// paused
#[test]
fn a_paused_server_without_players_unpauses() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    world.builtins.paused = true;
    frames(&mut world, &progs, 1);
    assert!(!world.builtins.paused);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\a");
    world.builtins.paused = true;
    frames(&mut world, &progs, 1);
    assert!(world.builtins.paused);
}
