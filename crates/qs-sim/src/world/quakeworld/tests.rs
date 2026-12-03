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

use crate::builtins::SimCall;
use crate::clients::{ClientId, ClientSlot, Link};
use crate::fixtures::{MapSpec, bsp};
use crate::messages::PRINT_HIGH;
use crate::pmove::MoveCmd;
use crate::world::quakeworld::move_message::ClientMove;
use crate::world::{LoadOptions, MaxPlayers, World, WorldError};

/// QuakeWorld's frame of 1/72 second, as its clients send their moves.
pub(super) const TIC: f64 = 1.0 / 72.0;

/// Frames enough for a signon reply to leave the server: `spawn`'s is near 1100 bytes, which
/// at the default rate of 2500 bytes a second chokes the client's packets for a third of a
/// second (QW-12.3).
pub(super) const REPLY_FRAMES: usize = 60;

/// `svc_print`, its level and its NUL, around a print's text.
pub(super) const PRINT_EXTRA: usize = 3;

/// The progs of QuakeWorld's system definitions, a `worldspawn` that precaches the player's
/// model and an empty function for every other entry point.
pub(super) fn quake_world_progs() -> Vec<u8> {
    quake_world_progs_with("", "")
}

/// [`quake_world_progs`] with the source `rest` before `worldspawn` and `spawned` added to it;
/// an entry point `rest` defines keeps its body.
pub(super) fn quake_world_progs_with(spawned: &str, rest: &str) -> Vec<u8> {
    let defs = SystemDefs::of(Game::QuakeWorld);
    let mut bodies = format!(
        "string(string s) precache_model = #20;\n{rest}\n\
         void() worldspawn = {{ precache_model(\"progs/player.mdl\"); {spawned} }};\n",
    );
    for var in defs.globals() {
        let defined = rest.contains(&format!("void() {} =", var.name));
        if var.etype == Etype::Function && var.name != "worldspawn" && !defined {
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

/// The game's files a QuakeWorld server reads as it starts: the two models `SV_CheckModel`
/// checks (QW-13.8), and nothing else.
pub(super) fn checked_models() -> crate::ModelFiles {
    Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    })
}

/// A settled QuakeWorld world of the fixture map with `players` client slots.
pub(super) fn settled(progs: &Progs<'_>, players: i32) -> World {
    settled_with(progs, players, checked_models(), LoadOptions::default())
}

/// [`settled`] reading the game's files from `files`, with `options` besides the slots.
pub(super) fn settled_with(
    progs: &Progs<'_>,
    players: i32,
    files: crate::ModelFiles,
    options: LoadOptions,
) -> World {
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut world = World::load(
        progs,
        "room",
        &map,
        files,
        LoadOptions {
            maxplayers: MaxPlayers::new(players),
            ..options
        },
    )
    .unwrap();
    world.settle(progs).unwrap();
    world
}

/// Client `id`'s `connect` with `userinfo`, and its frame.
pub(super) fn connect(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    world.client_command(id, &format!("connect \"{userinfo}\""));
    world.frame(progs, TIC).unwrap();
}

/// Whether slot `id` holds a client connected or spawned.
pub(super) fn connected(world: &World, id: ClientId) -> bool {
    world
        .builtins
        .messages
        .clients
        .get(id)
        .is_some_and(ClientSlot::is_active)
}

/// Client `id` through `connect` with `userinfo`, then `spawn`, `soundlist` and `begin`, each
/// given the frames its reply takes to be acknowledged before the next is sent.
pub(super) fn sign_on(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    connect(world, progs, id, userinfo);
    for text in ["spawn 1 0", "soundlist 1 0", "begin 1"] {
        world.client_command(id, text);
        frames(world, progs, REPLY_FRAMES);
    }
}

pub(super) fn frames(world: &mut World, progs: &Progs<'_>, n: usize) {
    for _ in 0..n {
        world.frame(progs, TIC).unwrap();
    }
}

/// Client `id`'s link.
pub(super) fn link(world: &World, id: ClientId) -> &Link {
    world
        .builtins
        .messages
        .clients
        .get(id)
        .and_then(ClientSlot::quake_world)
        .and_then(|state| state.connection.link())
        .unwrap()
}

/// How many bytes client `id`'s reliable message holds.
pub(super) fn reliable(world: &World, id: ClientId) -> usize {
    link(world, id).netchan.message.len()
}

pub(super) fn first() -> ClientId {
    ClientId::new(0).unwrap()
}

pub(super) fn second() -> ClientId {
    ClientId::new(1).unwrap()
}

// spec QW-13.8: a game without `progs/player.mdl` or `progs/eyes.mdl` gives `SV_CheckModel`
// no file to take a CRC of, so the level does not load, naming the first model missing
#[test]
fn a_level_without_a_checked_model_does_not_load() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    for (present, missing) in [
        ("progs/eyes.mdl", "progs/player.mdl"),
        ("progs/player.mdl", "progs/eyes.mdl"),
    ] {
        let files: crate::ModelFiles =
            Rc::new(move |name: &str| (name == present).then(|| name.as_bytes().to_vec()));
        let result = World::load(&progs, "room", &map, files, LoadOptions::default());
        assert!(
            matches!(result, Err(WorldError::MissingModel(name)) if name == missing),
            "{missing}"
        );
    }
}

// spec QW-8.6: the first `getchallenge` draws two random numbers; every later one, from any of
// the clients sharing the address, draws none
#[test]
fn only_the_first_challenge_draws() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    let mut expected = world.builtins.mock.engine().rng;
    let _high = expected.next_rand();
    let _low = expected.next_rand();
    world.get_challenge();
    assert_eq!(world.builtins.mock.engine().rng, expected);
    world.get_challenge();
    assert_eq!(world.builtins.mock.engine().rng, expected);
    // Through a packet: a client's `getchallenge` before it connects.
    let mut world = settled(&progs, 2);
    world.client_command(first(), "getchallenge");
    world.frame(&progs, TIC).unwrap();
    assert!(world.builtins.quakeworld.challenge_issued);
}

// spec QW-13.1: a zombie's packets are read but not run, and a spawned client's move is kept
// as its last with no buttons
#[test]
fn a_zombie_is_read_and_not_run() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    world.set_command(
        id,
        crate::UserCmd {
            buttons: 3,
            forward: 100.0,
            ..crate::UserCmd::default()
        },
    );
    frames(&mut world, &progs, 1);
    let state = world
        .builtins
        .messages
        .clients
        .get(id)
        .unwrap()
        .quake_world()
        .unwrap();
    assert_eq!(state.lastcmd.buttons, 0);
    assert_eq!(state.lastcmd.moves[0], 100);
    world.drop_quakeworld(&progs, id).unwrap();
    let read = link(&world, id).netchan.incoming_sequence;
    if let Some(state) = world
        .builtins
        .messages
        .clients
        .get_mut(id)
        .and_then(ClientSlot::quake_world_mut)
    {
        state.lastcmd = MoveCmd::default();
    }
    frames(&mut world, &progs, 2);
    assert!(link(&world, id).netchan.incoming_sequence > read, "read");
    let state = world
        .builtins
        .messages
        .clients
        .get(id)
        .unwrap()
        .quake_world()
        .unwrap();
    assert_eq!(state.lastcmd, MoveCmd::default(), "not run");
}

// spec QW-13.2: a command not in `ucmds` prints "Bad user command", and what a command prints
// is sent after it, three bytes even for nothing
// spec QW-8.4: there is no `god`
#[test]
fn a_bad_user_command_prints_into_the_reply() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let before = reliable(&world, id);
    world.execute_user_command(&progs, id, b"god").unwrap();
    let printed = b"Bad user command: god\n".len() + PRINT_EXTRA;
    assert_eq!(reliable(&world, id), before + printed);
}

// spec QW-13.3: a print goes to a client whose `msg` level is not above it, and a broadcast
// to every slot in use, zombies too
#[test]
fn prints_follow_the_level_and_reach_zombies() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\b\\msg\\3");
    let (a, b) = (reliable(&world, first()), reliable(&world, second()));
    SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
        .broadcast_print_quakeworld(PRINT_HIGH, b"hi\n")
        .unwrap();
    assert_eq!(reliable(&world, first()), a + 3 + PRINT_EXTRA);
    assert_eq!(reliable(&world, second()), b, "msg 3 is above the print");
    SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
        .client_print(second(), PRINT_HIGH + 1, b"hi\n")
        .unwrap();
    assert_eq!(reliable(&world, second()), b + 3 + PRINT_EXTRA);
    world.drop_quakeworld(&progs, first()).unwrap();
    let zombie = reliable(&world, first());
    SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
        .broadcast_print_quakeworld(PRINT_HIGH, b"hi\n")
        .unwrap();
    assert_eq!(reliable(&world, first()), zombie + 3 + PRINT_EXTRA);
}

// spec QW-13.5: a spawned client just connected sends every client connected or spawned its
// details, 24 bytes and its userinfo without the keys starting `_`, once
#[test]
fn a_new_client_sends_its_details_without_underscore_keys() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a\\_x\\y");
    connect(&mut world, &progs, second(), "\\name\\b");
    frames(&mut world, &progs, REPLY_FRAMES);
    for id in [first(), second()] {
        world.link_mut(id).unwrap().netchan.clear_message();
    }
    world.link_mut(first()).unwrap().sendinfo = true;
    for _ in 0..2 {
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
            .update_to_reliable()
            .unwrap();
        for id in [first(), second()] {
            assert_eq!(reliable(&world, id), 24 + b"\\name\\a".len());
        }
    }
    // A connected client's details wait until it spawns.
    world.link_mut(second()).unwrap().sendinfo = true;
    SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
        .update_to_reliable()
        .unwrap();
    assert_eq!(reliable(&world, first()), 24 + b"\\name\\a".len());
}

/// Client `id`'s next datagram: its unreliable bytes and its reliable message's.
pub(super) fn datagram(world: &mut World, progs: &Progs<'_>, id: ClientId) -> (usize, usize) {
    let realtime = world.builtins.quakeworld.realtime;
    let packet = SimCall::frame(&mut world.machine, progs, &mut world.builtins)
        .send_client_datagram(id, realtime)
        .unwrap()
        .unwrap();
    (packet.unreliable, packet.reliable.map_or(0, |r| r.size))
}

// spec QW-13.6: the chokes since the last datagram are 2 bytes of it
#[test]
fn a_datagram_carries_the_chokes() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let (plain, _) = datagram(&mut world, &progs, id);
    world.link_mut(id).unwrap().chokecount = 3;
    assert_eq!(datagram(&mut world, &progs, id).0, plain + 2);
    assert_eq!(link(&world, id).chokecount, 0);
    assert_eq!(datagram(&mut world, &progs, id).0, plain);
}

// spec QW-13.7: a stat that changed goes on the reliable message, 3 bytes for 0 to 255 and 6
// for any other, once
#[test]
fn a_changed_stat_is_sent_reliably_once() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    for (health, sent) in [(100.0, 3), (255.0, 3), (256.0, 6), (-1.0, 6), (-1.0, 0)] {
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins).set_float(
            id.edict(),
            "health",
            health,
        );
        assert_eq!(datagram(&mut world, &progs, id).1, sent, "{health}");
        // The reliable message goes again until the client acknowledges it.
        frames(&mut world, &progs, REPLY_FRAMES);
    }
}

// spec QW-13.8: a list reply is 2 bytes, its names and 2 more, none for an `n` below 0; each
// signon command but `new` refuses a spawned client with a print, and starts a client of
// another level over with `new`
#[test]
fn signon_replies_check_the_client_and_the_level() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    let id = first();
    connect(&mut world, &progs, id, "\\name\\a");
    frames(&mut world, &progs, REPLY_FRAMES);
    let before = reliable(&world, id);
    world
        .execute_user_command(&progs, id, b"soundlist 1 -1")
        .unwrap();
    assert_eq!(reliable(&world, id), before + 4 + PRINT_EXTRA);
    world.link_mut(id).unwrap().netchan.clear_message();
    world
        .execute_user_command(&progs, id, b"modellist 7 0")
        .unwrap();
    let print = b"SV_Modellist_f from different level\n".len() + PRINT_EXTRA;
    assert!(reliable(&world, id) > print, "new's reply");
    sign_on(&mut world, &progs, second(), "\\name\\b");
    world.link_mut(second()).unwrap().netchan.clear_message();
    world
        .execute_user_command(&progs, second(), b"soundlist 1 0")
        .unwrap();
    let refused = b"soundlist not valid -- allready spawned\n".len() + PRINT_EXTRA;
    assert_eq!(reliable(&world, second()), refused);
}

// spec QW-13.9: a client whose packet may not go yet counts a choke, unless the server is
// paused, which clears the choke after the packet
#[test]
fn the_rate_chokes_a_client_unless_paused() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let realtime = world.builtins.quakeworld.realtime;
    world.link_mut(id).unwrap().netchan.cleartime = realtime + 10.0;
    frames(&mut world, &progs, 1);
    assert_eq!(link(&world, id).chokecount, 1);
    world.builtins.paused = true;
    frames(&mut world, &progs, 1);
    assert_eq!(
        link(&world, id).chokecount,
        0,
        "sent with the choke in its datagram"
    );
    let realtime = world.builtins.quakeworld.realtime;
    assert_eq!(link(&world, id).netchan.cleartime, realtime);
}

// spec QW-13.8: `prespawn <count> 0 <check>` drops a client whose check is neither of the
// map's checksums, after printing why, unless sv_mapcheck is 0; a buffer past the last is
// buffer 0, so it is checked too
#[test]
fn prespawn_checks_the_map() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let sums = settled(&progs, 1).builtins.quakeworld.map_checksums;
    let prespawn = |check: String, mapcheck: f32| {
        let mut world = settled(&progs, 1);
        assert!(world.set_setting(&progs, "sv_mapcheck", mapcheck).unwrap());
        connect(&mut world, &progs, first(), "\\name\\a");
        frames(&mut world, &progs, REPLY_FRAMES);
        world.link_mut(first()).unwrap().netchan.clear_message();
        world
            .execute_user_command(&progs, first(), format!("prespawn 1 0 {check}").as_bytes())
            .unwrap();
        (connected(&world, first()), reliable(&world, first()))
    };
    let (kept, sent) = prespawn(sums.checksum.cast_signed().to_string(), 1.0);
    assert!(kept);
    let (kept, sent2) = prespawn(sums.checksum2.cast_signed().to_string(), 1.0);
    assert!(kept);
    assert_eq!(sent, sent2, "either checksum gets the same reply");
    let wrong = sums.checksum.wrapping_add(1).cast_signed().to_string();
    let (kept, _) = prespawn(wrong.clone(), 1.0);
    assert!(!kept, "dropped");
    assert!(
        prespawn(wrong.clone(), 0.0).0,
        "sv_mapcheck 0 checks nothing"
    );
    // A buffer past the last is buffer 0, which is checked: the fixture map has one.
    let mut world = settled(&progs, 1);
    assert_eq!(
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins).signon_buffers(),
        1
    );
    connect(&mut world, &progs, first(), "\\name\\a");
    frames(&mut world, &progs, REPLY_FRAMES);
    world
        .execute_user_command(&progs, first(), format!("prespawn 1 1 {wrong}").as_bytes())
        .unwrap();
    assert!(!connected(&world, first()));
}

// spec QW-7.5: the map's checksums are taken when it loads, and a new build swapped in takes
// its own
#[test]
fn a_swapped_build_takes_its_checksums() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let loaded = bsp(&MapSpec::default());
    assert_eq!(
        world.builtins.quakeworld.map_checksums,
        loaded.map_checksums()
    );
    let raw = [7_u8; 8];
    let mut rebuilt = bsp(&MapSpec::default());
    rebuilt.bytes = &raw;
    rebuilt.lumps[qs_bsp::LumpId::Planes.index()] = qs_bsp::Lump {
        fileofs: 0,
        filelen: 8,
    };
    assert_ne!(rebuilt.map_checksums(), loaded.map_checksums());
    world.builtins.swap_map("room", &rebuilt, Game::QuakeWorld);
    assert_eq!(
        world.builtins.quakeworld.map_checksums,
        rebuilt.map_checksums()
    );
}

// spec QW-13.9: a spawned client whose reliable message overflowed is dropped and sent only
// its reliable message, the disconnect, not a datagram
#[test]
fn an_overflowed_client_is_sent_only_its_disconnect() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let sending = world.link_mut(id).unwrap();
    sending.netchan.message.mark_overflowed();
    sending.send_message = true;
    world.send_client_messages(&progs).unwrap();
    let realtime = world.builtins.quakeworld.realtime;
    let netchan = &link(&world, id).netchan;
    // The header, the broadcast `a overflowed\n` it is still spawned to read, and the
    // 1-byte svc_disconnect.
    let sent = 8 + b"a overflowed\n".len() + PRINT_EXTRA + 1;
    let took = f64::from(netchan.rate * f32::from(u8::try_from(sent).unwrap()));
    assert!(
        (netchan.cleartime - realtime - took).abs() < 1e-9,
        "{sent} bytes, cleartime {} at {realtime}",
        netchan.cleartime
    );
}

// spec QW-9.9: once the level has spawned, a serverinfo setting set by `Cvar_SetValue` or the
// console goes to the reliable datagram as `svc_serverinfo`, its key and the value given
#[test]
fn a_serverinfo_setting_is_sent_once_the_level_spawns() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let reliable = |world: &World| world.builtins.mock.engine().buffers.reliable;
    let before = reliable(&world);
    assert!(world.set_setting(&progs, "teamplay", 1.0).unwrap());
    // svc_serverinfo, "teamplay" and its NUL, "1.000000" and its NUL.
    assert_eq!(reliable(&world), before + 1 + 9 + 9);
    world.console("teamplay 2\n");
    world.execute_console(&progs);
    assert_eq!(reliable(&world), before + 19 + 1 + 9 + 2);
    assert!(world.set_setting(&progs, "sv_gravity", 100.0).unwrap());
    assert_eq!(reliable(&world), before + 31, "not a serverinfo setting");
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut prepared = World::prepare(
        &progs,
        "room",
        &map,
        checked_models(),
        LoadOptions {
            maxplayers: MaxPlayers::new(1),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    assert!(prepared.set_setting(&progs, "teamplay", 1.0).unwrap());
    assert_eq!(reliable(&prepared), 0, "before the level spawns");
}

// spec QW-9.7: a paused server whose last player has gone is unpaused by `SV_TogglePause`,
// which prints why and sends `svc_setpause` to every slot in use, a spectator too
#[test]
fn a_released_pause_tells_the_spectators() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\s\\spectator\\1");
    world.builtins.paused = true;
    world.link_mut(id).unwrap().netchan.clear_message();
    world.check_timeouts(&progs).unwrap();
    assert!(!world.builtins.paused);
    let print = b"Pause released since no players are left.\n".len() + PRINT_EXTRA;
    assert_eq!(reliable(&world, id), print + 2);
    world.check_timeouts(&progs).unwrap();
    assert_eq!(
        reliable(&world, id),
        print + 2,
        "an unpaused server sends nothing"
    );
}

// spec QW-13.4: a sound goes into the multicast buffer after what QuakeC wrote there, and the
// whole buffer is multicast and cleared
#[test]
fn a_sound_takes_the_multicast_buffer_with_it() {
    let bytes = quake_world_progs_with(
        "precache_sound(\"a.wav\");",
        "string(string s) precache_sound = #19;\n\
         void(entity e, float chan, string samp, float vol, float atten) sound = #8;\n\
         void(float to, float f) WriteByte = #52;\n\
         void() quiet = { sound(world, 0, \"a.wav\", 1, 1); };\n\
         void() noisy = { WriteByte(4, 1); WriteByte(4, 2); sound(world, 0, \"a.wav\", 1, 1); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let mut sent = |name: &str| {
        world.link_mut(id).unwrap().datagram.clear();
        let target = progs.ed_find_function(name.as_bytes()).unwrap();
        let function = progs.functions().iter().position(|f| f == target).unwrap();
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins)
            .run(i32::try_from(function).unwrap())
            .unwrap();
        assert_eq!(world.builtins.mock.engine().buffers.multicast, 0, "cleared");
        link(&world, id).datagram.len()
    };
    let quiet = sent("quiet");
    assert!(quiet > 0, "the client hears the sound");
    assert_eq!(sent("noisy"), quiet + 2);
}

// spec QW-13.3: `sprint` and `centerprint` print "tried to sprint to a non-client" only for an
// edict outside 1 to 32; one in range past the world's slots writes to a client nothing reads
#[test]
fn a_print_to_an_unused_client_says_nothing() {
    let bytes = quake_world_progs_with(
        "",
        "entity(entity e) nextent = #47;\n\
         void(entity client, float level, string s) sprint = #24;\n\
         void(entity client, string s) centerprint = #73;\n\
         void() unused = { local entity e; e = nextent(nextent(world));\n\
             sprint(e, 2, \"hi\\n\"); centerprint(e, \"hi\"); };\n\
         void() nobody = { sprint(world, 2, \"hi\\n\"); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    // What the command printed, sent to its client when the redirect ends.
    let mut printed = |name: &str| {
        world.link_mut(id).unwrap().netchan.clear_message();
        let target = progs.ed_find_function(name.as_bytes()).unwrap();
        let function = progs.functions().iter().position(|f| f == target).unwrap();
        let mut call = SimCall::frame(&mut world.machine, &progs, &mut world.builtins);
        call.begin_redirect(id);
        call.run(i32::try_from(function).unwrap()).unwrap();
        call.end_redirect().unwrap();
        reliable(&world, id) - PRINT_EXTRA
    };
    assert_eq!(printed("unused"), 0);
    assert_eq!(
        printed("nobody"),
        b"tried to sprint to a non-client\n".len()
    );
}

// spec QW-11.5: a failed command checksum is a `Con_DPrintf`, printed only with `developer`
// set, here into a user command's redirect
#[test]
fn a_failed_checksum_prints_only_for_a_developer() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let id = first();
    sign_on(&mut world, &progs, id, "\\name\\a");
    let read = ClientMove {
        checksum: 7,
        cmds: [MoveCmd::default(); 3],
        calculated: 9,
    };
    let printed = |world: &mut World| {
        world.link_mut(id).unwrap().netchan.clear_message();
        let mut call = SimCall::frame(&mut world.machine, &progs, &mut world.builtins);
        call.begin_redirect(id);
        call.failed_command_checksum(id, 12, read).unwrap();
        call.end_redirect().unwrap();
        reliable(world, id) - PRINT_EXTRA
    };
    assert_eq!(printed(&mut world), 0);
    assert!(world.cvar_set(&progs, "developer", "1").unwrap());
    assert_eq!(
        printed(&mut world),
        b"Failed command checksum for a(12) (7 != 9)\n".len()
    );
}
