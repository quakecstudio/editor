// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::rc::Rc;

use qc_progs::{Game, Progs, ReadOptions};
use qc_types::Slot;

use super::super::tests::{
    REPLY_FRAMES, connect, first, frames, link, quake_world_progs_with, second, settled_with,
    sign_on,
};
use crate::builtins::SimCall;
use crate::clients::{ClientSlot, Phase};
use crate::fixtures::{MapSpec, bsp};
use crate::protocol::quakeworld::SVC_STUFFTEXT;
use crate::world::KeptLevel;
use crate::world::{BotChange, BotSkill, HostCommand, LoadOptions, World};

/// The progs' `SetNewParms` and `SetChangeParms`, which tell the two apart by `parm1`, and a
/// `ClientConnect` that shows the parms the player came in with as its frags.
const PARMS: &str = "void() SetNewParms = { parm1 = 3; };\n\
                     void() SetChangeParms = { parm1 = 7; };\n\
                     void() ClientConnect = { self.frags = parm1; };\n";

/// The game's files: the checked models and the level `next`.
fn files() -> crate::ModelFiles {
    Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl", "maps/next.bsp"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    })
}

/// The progs of [`PARMS`].
fn progs_bytes() -> Vec<u8> {
    quake_world_progs_with("", PARMS)
}

/// A settled world with `players` slots and the level `next` on its search path.
fn played(progs: &Progs<'_>, players: i32) -> World {
    settled_with(progs, players, files(), LoadOptions::default())
}

/// The lines the world printed on the host's console since the last call.
fn printed(world: &mut World) -> Vec<String> {
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

/// Everything slot `id` was sent since the last call, its packets run together.
fn sent(world: &mut World, id: crate::ClientId) -> Vec<u8> {
    world.take_messages(id).packets.concat()
}

/// Whether `bytes` holds `svc_stufftext` and `text` with its 0.
fn stuffed(bytes: &[u8], text: &str) -> bool {
    let mut wanted = vec![SVC_STUFFTEXT];
    wanted.extend_from_slice(text.as_bytes());
    wanted.push(0);
    bytes.windows(wanted.len()).any(|window| window == wanted)
}

/// The next level, `next`, as the host loads it: what `world` kept, its host's state, then
/// spawned and settled.
fn next_level(world: &mut World, progs: &Progs<'_>) -> World {
    let parms = world.save_spawn_parms(progs).unwrap();
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut next = World::load(
        progs,
        "next",
        &map,
        files(),
        LoadOptions {
            maxplayers: world.maxplayers(),
            carried: Some(parms),
            host: Some(world.host_state()),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    next.settle(progs).unwrap();
    next
}

/// The first player's frags.
fn frags(world: &mut World, progs: &Progs<'_>) -> f32 {
    SimCall::frame(&mut world.machine, progs, &mut world.builtins).float(first().edict(), "frags")
}

/// Slot `id` of `world`.
fn slot(world: &World, id: crate::ClientId) -> &ClientSlot {
    world.builtins.messages.clients.get(id).unwrap()
}

// spec QW-22.1: `map` takes exactly one word, and a level not on the search path is not found;
// either way the server goes on
#[test]
fn map_needs_one_level_that_is_there() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 2);
    drop(printed(&mut world));
    for (text, answer) in [
        ("map\n", "map <levelname> : continue game on a new level"),
        (
            "map next room\n",
            "map <levelname> : continue game on a new level",
        ),
        ("map missing\n", "Can't find maps/missing.bsp"),
    ] {
        world.console(text);
        frames(&mut world, &progs, 1);
        assert_eq!(printed(&mut world), [answer], "{text:?}");
        assert_eq!(world.take_host_command(), None, "{text:?}");
    }
}

// spec QW-22.2: `map` of a level that is there tells every client connected or spawned
// `changing` at once, then asks the host for the level
#[test]
fn map_tells_every_client_it_is_changing() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\one");
    connect(&mut world, &progs, second(), "\\name\\two");
    frames(&mut world, &progs, REPLY_FRAMES);
    drop(sent(&mut world, first()));
    drop(sent(&mut world, second()));
    world.console("map next\n");
    frames(&mut world, &progs, 1);
    assert_eq!(
        world.take_host_command(),
        Some(HostCommand::Map("next".to_owned()))
    );
    for id in [first(), second()] {
        assert!(stuffed(&sent(&mut world, id), "changing\n"), "{id:?}");
    }
}

// spec QW-22.3: saving the parms takes `serverflags`, puts each spawned client back to
// connected with `SetChangeParms`' parms, and leaves a client still signing on as it was
// spec QW-22.4: the parms carry every slot
#[test]
fn spawned_clients_need_to_reconnect() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\one");
    connect(&mut world, &progs, second(), "\\name\\two");
    world.set_global("serverflags", Slot::from_f32(4.0));
    let parms = world.save_spawn_parms(&progs).unwrap();
    assert_eq!(parms.serverflags(), 4.0);
    assert_eq!(parms.client_parms(first()).unwrap()[0], 7.0);
    assert_eq!(parms.client_parms(second()), None);
    let state = |id| slot(&world, id).quake_world().unwrap().connection.phase();
    assert_eq!(state(first()), Some(Phase::Connected));
    assert_eq!(state(second()), Some(Phase::Connected));
    assert_eq!(slot(&world, first()).spawn_parms[0].as_f32(), 7.0);
    assert_eq!(slot(&world, second()).spawn_parms[0].as_f32(), 3.0);
    assert!(matches!(&parms.kept, KeptLevel::QuakeWorld(Some(kept)) if kept.slots.len() == 2));
}

// spec QW-22.4: the next level keeps every slot, its link, its userinfo and its parms, with
// `old_frags` 0, and the world's own clients' userinfo
// spec QW-22.5: once it has spawned, every client is told `reconnect`
#[test]
fn the_next_level_keeps_the_clients() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\one");
    world
        .builtins
        .messages
        .clients
        .get_mut(first())
        .unwrap()
        .old_frags = 5;
    let before = link(&world, first()).clone();
    let userid = slot(&world, first()).quake_world().unwrap().userid;
    let userinfo = world.local_userinfo.get(&first()).cloned();
    let mut next = next_level(&mut world, &progs);
    let kept = slot(&next, first());
    assert_eq!(kept.old_frags, 0);
    assert_eq!(kept.name, b"one");
    assert_eq!(kept.spawn_parms[0].as_f32(), 7.0);
    let state = kept.quake_world().unwrap();
    assert_eq!(state.connection.phase(), Some(Phase::Connected));
    assert_eq!(state.userid, userid);
    assert_eq!(link(&next, first()), &before);
    assert!(!slot(&next, second()).is_in_use());
    assert_eq!(next.local_userinfo.get(&first()).cloned(), userinfo);
    assert!(next.is_client_active(first()));
    assert!(!next.is_client_active(second()));
    assert_eq!(
        next.builtins.mock.engine().clients_active,
        [true, false],
        "the builtins see the kept client"
    );
    assert_eq!(
        next.builtins.quakeworld.spawncount,
        world.builtins.quakeworld.spawncount + 1
    );
    frames(&mut next, &progs, 1);
    assert!(stuffed(&sent(&mut next, first()), "reconnect\n"));
}

// spec QW-22.5: a new server, which kept no clients, tells no one to reconnect
#[test]
fn a_new_server_tells_no_one_to_reconnect() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\one");
    assert!(!stuffed(&sent(&mut world, first()), "reconnect\n"));
}

// spec QW-22.7: a kept player signs on again and comes in with the parms `SetChangeParms`
// gave it
#[test]
fn a_kept_player_comes_in_with_its_parms() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\one");
    assert_eq!(frags(&mut world, &progs), 3.0);
    let mut next = next_level(&mut world, &progs);
    next.client_command(first(), "new");
    frames(&mut next, &progs, REPLY_FRAMES);
    for text in ["spawn 2 0", "soundlist 2 0", "begin 2"] {
        next.client_command(first(), text);
        frames(&mut next, &progs, REPLY_FRAMES);
    }
    assert!(slot(&next, first()).is_spawned());
    assert_eq!(frags(&mut next, &progs), 7.0);
}

// spec QW-22.8: a bot the host drives, kept in its slot, sends `new` and its signon commands
// at once as it rejoins, and is in the game again
#[test]
fn a_kept_bot_signs_on_again_at_once() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = played(&progs, 2);
    let id = world
        .add_bot(&progs, BotSkill::Normal, Some(b"bot"))
        .unwrap()
        .unwrap();
    frames(&mut world, &progs, REPLY_FRAMES);
    assert!(slot(&world, id).is_spawned());
    let mut next = next_level(&mut world, &progs);
    assert!(
        next.rejoin_bot(&progs, id, BotSkill::Normal, b"bot")
            .unwrap()
    );
    let commands = &slot(&next, id).commands;
    assert_eq!(commands.first().map(Vec::as_slice), Some(&b"new"[..]));
    assert_eq!(commands.len(), 6, "{commands:?}");
    assert!(next.take_bot_changes().contains(&BotChange::Joined {
        id,
        skill: BotSkill::Normal
    }));
    frames(&mut next, &progs, REPLY_FRAMES);
    assert!(slot(&next, id).is_spawned());
}
