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
use qc_progs::{Definitions, Game, Progs, ReadOptions};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Etype;
use qc_vm::convert::double_to_float;

use crate::clients::Phase;
use crate::clients::connection::NetAdr;
use crate::clients::{ClientId, ClientSlot, Lifecycle, Link};
use crate::fixtures::{MapSpec, bsp};
use crate::messages::PRINT_HIGH;
use crate::pmove::MoveCmd;
use crate::world::quakeworld::move_message::{ClientMove, MoveMessage, NO_LOSS};
use crate::world::{LoadOptions, MaxPlayers, World, WorldError};

/// QuakeWorld's frame of 1/72 second, as its clients send their moves.
pub(super) const TIC: f64 = 1.0 / 72.0;

/// Frames enough for a signon reply to leave the server: `spawn`'s is near 1100 bytes, which
/// at the default rate of 2500 bytes a second chokes the client's packets for a third of a
/// second (QW-12.3).
pub(crate) const REPLY_FRAMES: usize = 60;

/// `svc_print`, its level and its NUL, around a print's text.
pub(super) const PRINT_EXTRA: usize = 3;

/// The progs of QuakeWorld's system definitions, a `worldspawn` that precaches the player's
/// model and an empty function for every other entry point.
pub(super) fn quake_world_progs() -> Vec<u8> {
    quake_world_progs_with("", "")
}

/// [`quake_world_progs`] with the source `rest` before `worldspawn` and `spawned` added to it;
/// an entry point `rest` defines keeps its body.
pub(crate) fn quake_world_progs_with(spawned: &str, rest: &str) -> Vec<u8> {
    let defs = SystemDefs::of(Definitions::QuakeWorld);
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
    // Only FTEQCC finds a builtin by its name.
    if rest.contains("= #0;") {
        db.set_dialect(qc_sema::Dialect::Fteqcc);
    }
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
pub(crate) fn checked_models() -> crate::ModelFiles {
    Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    })
}

/// A settled QuakeWorld world of the fixture map with `players` client slots.
pub(crate) fn settled(progs: &Progs<'_>, players: i32) -> World {
    settled_with(progs, players, checked_models(), LoadOptions::default())
}

/// [`settled`] reading the game's files from `files`, with `options` besides the slots.
pub(crate) fn settled_with(
    progs: &Progs<'_>,
    players: i32,
    files: crate::ModelFiles,
    options: LoadOptions,
) -> World {
    settled_on(&MapSpec::default(), progs, players, files, options)
}

/// [`settled_with`] on the map `spec`.
pub(crate) fn settled_on(
    spec: &MapSpec,
    progs: &Progs<'_>,
    players: i32,
    files: crate::ModelFiles,
    options: LoadOptions,
) -> World {
    let mut map = bsp(spec);
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut world = World::load(
        progs,
        "room",
        &map,
        files,
        LoadOptions {
            maxplayers: MaxPlayers::new(players),
            profile: match options.profile.game() {
                Game::QuakeWorld => options.profile,
                Game::Quake | Game::Hexen2 => qc_progs::GameProfile::own(Game::QuakeWorld),
            },
            ..options
        },
    )
    .unwrap();
    world.settle(progs).unwrap();
    world
}

/// Client `id`'s `connect` with `userinfo`, and its frame.
pub(crate) fn connect(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    world.client_command(id, format!("connect \"{userinfo}\""));
    world.frame(progs, TIC).unwrap();
}

/// Whether slot `id` holds a client connected or spawned.
pub(super) fn connected(world: &World, id: ClientId) -> bool {
    world
        .server
        .clients
        .get(id)
        .is_some_and(ClientSlot::is_active)
}

/// Client `id` through `connect` with `userinfo`, then `spawn`, `soundlist` and `begin`, each
/// given the frames its reply takes to be acknowledged before the next is sent.
pub(crate) fn sign_on(world: &mut World, progs: &Progs<'_>, id: ClientId, userinfo: &str) {
    connect(world, progs, id, userinfo);
    for text in ["spawn 1 0", "soundlist 1 0", "begin 1"] {
        world.client_command(id, text);
        frames(world, progs, REPLY_FRAMES);
    }
}

pub(crate) fn frames(world: &mut World, progs: &Progs<'_>, n: usize) {
    for _ in 0..n {
        world.frame(progs, TIC).unwrap();
    }
}

/// Client `id`'s link.
pub(super) fn link(world: &World, id: ClientId) -> &Link {
    world
        .server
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

/// The lines `text` prints run on the host's console, each without its line feed.
pub(super) fn console_lines(world: &mut World, progs: &Progs<'_>, text: &str) -> Vec<String> {
    drop(world.take_console_output());
    world.console(text);
    world.console("\n");
    world.execute_console(progs);
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

pub(crate) fn first() -> ClientId {
    ClientId::new(0).unwrap()
}

pub(crate) fn second() -> ClientId {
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
        let options = LoadOptions {
            profile: qc_progs::GameProfile::own(Game::QuakeWorld),
            ..LoadOptions::default()
        };
        let result = World::load(&progs, "room", &map, files, options);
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
    let mut expected = world.server.builtins.engine().rng;
    let _high = expected.next_rand();
    let _low = expected.next_rand();
    let (a, _) = NetAdr::local_client(0);
    let (b, _) = NetAdr::local_client(1);
    world.svc_get_challenge(a);
    assert_eq!(world.server.builtins.engine().rng, expected);
    world.svc_get_challenge(b);
    assert_eq!(world.server.builtins.engine().rng, expected);
    // Through a packet: a client's `getchallenge` before it connects, answered with the
    // challenge, which the client keeps.
    let mut world = settled(&progs, 2);
    world.client_command(first(), "getchallenge");
    world.frame(&progs, TIC).unwrap();
    assert!(
        world
            .server
            .clients
            .get(first())
            .unwrap()
            .challenge
            .is_some()
    );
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
    let state = world.server.clients.get(id).unwrap().quake_world().unwrap();
    assert_eq!(state.lastcmd.buttons, 0);
    assert_eq!(state.lastcmd.moves[0], 100);
    world.drop_quakeworld(&progs, id).unwrap();
    let read = link(&world, id).netchan.incoming_sequence;
    if let Some(state) = world
        .server
        .clients
        .get_mut(id)
        .and_then(ClientSlot::quake_world_mut)
    {
        state.lastcmd = MoveCmd::default();
    }
    frames(&mut world, &progs, 2);
    assert!(link(&world, id).netchan.incoming_sequence > read, "read");
    let state = world.server.clients.get(id).unwrap().quake_world().unwrap();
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
    world
        .call(&progs)
        .broadcast_print_quakeworld(PRINT_HIGH, b"hi\n")
        .unwrap();
    assert_eq!(reliable(&world, first()), a + 3 + PRINT_EXTRA);
    assert_eq!(reliable(&world, second()), b, "msg 3 is above the print");
    world
        .call(&progs)
        .client_print(second(), PRINT_HIGH + 1, b"hi\n")
        .unwrap();
    assert_eq!(reliable(&world, second()), b + 3 + PRINT_EXTRA);
    world.drop_quakeworld(&progs, first()).unwrap();
    let zombie = reliable(&world, first());
    world
        .call(&progs)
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
        world.link_mut(id).unwrap().netchan.message.clear();
    }
    world.link_mut(first()).unwrap().sendinfo = true;
    for _ in 0..2 {
        world.call(&progs).update_to_reliable().unwrap();
        for id in [first(), second()] {
            assert_eq!(reliable(&world, id), 24 + b"\\name\\a".len());
        }
    }
    // A connected client's details wait until it spawns.
    world.link_mut(second()).unwrap().sendinfo = true;
    world.call(&progs).update_to_reliable().unwrap();
    assert_eq!(reliable(&world, first()), 24 + b"\\name\\a".len());
}

/// Client `id`'s next datagram: its unreliable bytes and its reliable message's.
pub(super) fn datagram(world: &mut World, progs: &Progs<'_>, id: ClientId) -> (usize, usize) {
    let realtime = world.server.quakeworld.realtime;
    let packet = world
        .call(progs)
        .send_client_datagram(id, realtime)
        .unwrap()
        .unwrap();
    // The header's reliable bit says the reliable message went first.
    let reliable = if packet[3] & 0x80 == 0 {
        0
    } else {
        world.link_mut(id).unwrap().netchan.reliable_length()
    };
    let unreliable = packet
        .len()
        .checked_sub(8)
        .unwrap()
        .checked_sub(reliable)
        .unwrap();
    (unreliable, reliable)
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
        world.call(&progs).set_float(id.edict(), "health", health);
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
    world.link_mut(id).unwrap().netchan.message.clear();
    // The number of names that a list starts after is one byte: 300 is 44.
    world
        .execute_user_command(&progs, id, b"soundlist 1 300")
        .unwrap();
    let reply = link(&world, id).netchan.message.data();
    assert!(reply.starts_with(&[46, 44, 0, 0]), "{reply:?}");
    world.link_mut(id).unwrap().netchan.message.clear();
    world
        .execute_user_command(&progs, id, b"modellist 7 0")
        .unwrap();
    let print = b"SV_Modellist_f from different level\n".len() + PRINT_EXTRA;
    assert!(reliable(&world, id) > print, "new's reply");
    sign_on(&mut world, &progs, second(), "\\name\\b");
    world.link_mut(second()).unwrap().netchan.message.clear();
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
    let realtime = world.server.quakeworld.realtime;
    world.link_mut(id).unwrap().netchan.cleartime = realtime + 10.0;
    frames(&mut world, &progs, 1);
    assert_eq!(link(&world, id).chokecount, 1);
    world.server.paused = true;
    frames(&mut world, &progs, 1);
    assert_eq!(
        link(&world, id).chokecount,
        0,
        "sent with the choke in its datagram"
    );
    let realtime = world.server.quakeworld.realtime;
    assert_eq!(link(&world, id).netchan.cleartime, realtime);
}

// spec QW-13.8: `prespawn <count> 0 <check>` drops a client whose check is neither of the
// map's checksums, after printing why, unless sv_mapcheck is 0; a buffer past the last is
// buffer 0, so it is checked too
#[test]
fn prespawn_checks_the_map() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let sums = settled(&progs, 1).server.quakeworld.map_checksums;
    let prespawn = |check: String, mapcheck: f32| {
        let mut world = settled(&progs, 1);
        assert!(world.set_setting(&progs, "sv_mapcheck", mapcheck).unwrap());
        connect(&mut world, &progs, first(), "\\name\\a");
        frames(&mut world, &progs, REPLY_FRAMES);
        world.link_mut(first()).unwrap().netchan.message.clear();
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
    assert_eq!(world.call(&progs).signon_buffers(), 1);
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
        world.server.quakeworld.map_checksums,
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
    world.server.swap_map("room", &rebuilt, Game::QuakeWorld);
    assert_eq!(
        world.server.quakeworld.map_checksums,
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
    let realtime = world.server.quakeworld.realtime;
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

// spec BOT-4.29: a player is moved by what the server read of the settings when the level spawned,
// and not by one changed since, scaled and limited as the server has it for the client
#[test]
fn a_players_motion_is_what_the_server_keeps() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let before = world.motion();
    assert_eq!(before, crate::Motion::DECLARED);
    for (setting, value) in [("sv_gravity", 100.0), ("sv_maxspeed", 200.0)] {
        assert!(world.set_setting(&progs, setting, value).unwrap());
    }
    assert_eq!(world.motion(), before, "until the next level");
    let id = ClientId::FIRST;
    let slot = world.server.clients.get_mut(id).unwrap();
    if let Lifecycle::QuakeWorld(client) = slot.lifecycle_mut() {
        client.entgravity = 0.5;
        client.maxspeed = 400.0;
    }
    let own = world.motion_of(&progs, id, before);
    assert_eq!((own.gravity, own.max_speed), (400.0, 400.0));
}

// spec QW-13.16: a serverinfo change is `svc_serverinfo`, the key and the value
// spec QW-9.9: once the level has spawned, a serverinfo setting set by `Cvar_SetValue` or the
// console goes to the reliable datagram as `svc_serverinfo`, its key and the value given
#[test]
fn a_serverinfo_setting_is_sent_once_the_level_spawns() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    let reliable = |world: &World| world.server.builtins.engine().buffers.reliable;
    let before = reliable(&world);
    assert!(world.set_setting(&progs, "teamplay", 1.0).unwrap());
    // svc_serverinfo, "teamplay" and its NUL, "1.000000" and its NUL.
    assert_eq!(reliable(&world), before + 1 + 9 + 9);
    world.console("teamplay 2\n");
    world.execute_console(&progs);
    assert_eq!(reliable(&world), before + 19 + 1 + 9 + 2);
    assert!(world.set_setting(&progs, "sv_gravity", 100.0).unwrap());
    assert_eq!(reliable(&world), before + 31, "not a serverinfo setting");
    assert_eq!(
        world.server.messages.quake_world.reliable_datagram.data(),
        b"\x34teamplay\x001.000000\x00\x34teamplay\x002\x00"
    );
    let mut map = bsp(&MapSpec::default());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let mut prepared = World::prepare(
        &progs,
        "room",
        &map,
        checked_models(),
        LoadOptions {
            maxplayers: MaxPlayers::new(1),
            profile: qc_progs::GameProfile::own(Game::QuakeWorld),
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
    world.server.paused = true;
    world.link_mut(id).unwrap().netchan.message.clear();
    world.check_timeouts(&progs).unwrap();
    assert!(!world.server.paused);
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
        world
            .call(&progs)
            .run(i32::try_from(function).unwrap())
            .unwrap();
        assert_eq!(
            world.server.builtins.engine().buffers.multicast,
            0,
            "cleared"
        );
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
        world.link_mut(id).unwrap().netchan.message.clear();
        let target = progs.ed_find_function(name.as_bytes()).unwrap();
        let function = progs.functions().iter().position(|f| f == target).unwrap();
        let mut call = world.call(&progs);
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
        lossage: 0,
        cmds: [MoveCmd::default(); 3],
        calculated: 9,
    };
    let printed = |world: &mut World| {
        world.link_mut(id).unwrap().netchan.message.clear();
        let mut call = world.call(&progs);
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

/// The world of [`settled`] with one client `a` connected and not spawned, and one spawned
/// when `spawned`.
fn one_client(progs: &Progs<'_>, spawned: bool) -> World {
    let mut world = settled(progs, 1);
    if spawned {
        sign_on(&mut world, progs, first(), "\\name\\a");
    } else {
        connect(&mut world, progs, first(), "\\name\\a");
    }
    world
}

fn is_zombie(world: &World, id: ClientId) -> bool {
    matches!(
        world
            .server
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world)
            .and_then(|state| state.connection.phase()),
        Some(Phase::Zombie { .. })
    )
}

// spec QW-11.6: a byte that is no client message drops the client, and so does a read past the
// end of the packet before the next message; `clc_nop` is nothing and `clc_delta` keeps the
// frame its byte names
#[test]
fn a_client_message_the_server_cannot_read_drops_the_client() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = one_client(&progs, false);
    world
        .execute_client_message(&progs, first(), &[1, 5, 7])
        .unwrap();
    assert_eq!(link(&world, first()).delta_sequence, Some(7));
    assert!(!is_zombie(&world, first()));
    world.execute_client_message(&progs, first(), &[]).unwrap();
    assert!(!is_zombie(&world, first()), "an empty packet is read whole");
    world.execute_client_message(&progs, first(), &[2]).unwrap();
    assert!(
        is_zombie(&world, first()),
        "svc_disconnect is no client message"
    );
    let mut world = one_client(&progs, false);
    world.execute_client_message(&progs, first(), &[5]).unwrap();
    assert!(is_zombie(&world, first()), "clc_delta's byte past the end");
}

// spec QW-11.6: a second `clc_move` in one packet ends it; a move from a client not spawned is
// read, its loss kept, and not run
#[test]
fn only_one_move_is_read_from_a_packet() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = one_client(&progs, false);
    let mut message = MoveMessage::write([MoveCmd::default(); 3], 1, NO_LOSS)
        .bytes()
        .to_vec();
    message[2] = 30;
    message.extend_from_slice(&[3, 5, 9]);
    world
        .execute_client_message(&progs, first(), &message)
        .unwrap();
    assert_eq!(link(&world, first()).delta_sequence, None, "not read");
    let state = world.server.clients.get(first()).unwrap();
    assert_eq!(state.quake_world().unwrap().lossage, 30);
    assert!(!is_zombie(&world, first()));
}

// spec QW-11.6: `clc_stringcmd` runs its user command; `clc_upload`, which no `snap` asked for,
// prints "Upload denied", stuffs `stopul` and passes over the rest of the upload
#[test]
fn string_commands_run_and_uploads_are_refused() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = one_client(&progs, true);
    world.link_mut(first()).unwrap().netchan.message.clear();
    world
        .execute_client_message(&progs, first(), b"\x04pings\x00")
        .unwrap();
    // The redirect's empty print, then the ping and the loss.
    assert_eq!(reliable(&world, first()), PRINT_EXTRA + 4 + 3);
    world.link_mut(first()).unwrap().netchan.message.clear();
    world
        .execute_client_message(&progs, first(), &[7, 3, 0, 50, 1, 2, 3, 5, 9])
        .unwrap();
    let mut expected = vec![8, u8::try_from(PRINT_HIGH).unwrap()];
    expected.extend_from_slice(b"Upload denied\n\0");
    expected.extend_from_slice(b"\x09stopul\0");
    assert_eq!(link(&world, first()).netchan.message.data(), expected);
    assert_eq!(link(&world, first()).delta_sequence, Some(9));
}

// spec QW-11.6: `clc_tmove`'s three coordinates move a spectator and nothing else
#[test]
fn a_teleport_moves_only_a_spectator() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let tmove = [6, 8, 0, 16, 0, 0xf8, 0xff];
    for (userinfo, moved) in [("\\name\\s\\spectator\\1", true), ("\\name\\a", false)] {
        let mut world = settled(&progs, 1);
        sign_on(&mut world, &progs, first(), userinfo);
        world
            .execute_client_message(&progs, first(), &tmove)
            .unwrap();
        let origin = world.call(&progs).vector(first().edict(), "origin");
        let teleported = origin.get().map(f32::to_bits) == [1.0_f32, 2.0, -1.0].map(f32::to_bits);
        assert_eq!(teleported, moved, "{userinfo}");
    }
}

// spec QW-11.7: with fewer than 20 packets lost, the client's last command runs for each lost
// past two, then the oldest and older of the three for the two before, then the newest; with
// 20 or more only the newest
#[test]
fn lost_packets_run_the_commands_they_carried() {
    let bytes = quake_world_progs_with(
        "",
        "void() PlayerPreThink = { self.frags = self.frags + 1; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = one_client(&progs, true);
    let cmd = MoveCmd {
        msec: 10,
        ..MoveCmd::default()
    };
    for (net_drop, runs) in [
        (0, 1.0),
        (1, 2.0),
        (2, 3.0),
        (5, 6.0),
        (19, 20.0),
        (20, 1.0),
        (40, 1.0),
    ] {
        let mut call = world.call(&progs);
        let before = call.float(first().edict(), "frags");
        call.client_move(first(), [cmd; 3], net_drop).unwrap();
        let ran = call.float(first().edict(), "frags") - before;
        assert_eq!(ran, runs, "{net_drop} lost");
    }
}

// spec QW-13.15: a client's details are its frags as last sent, ping, loss, time connected and
// userinfo after its userid, which counts up with each connect past the passwords
#[test]
fn a_clients_details_carry_its_userid() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    connect(&mut world, &progs, second(), "\\name\\b");
    let userid = |world: &World, id| {
        let slot = world.server.clients.get(id).unwrap();
        slot.quake_world().unwrap().userid
    };
    assert_eq!((userid(&world, first()), userid(&world, second())), (1, 2));
    world.link_mut(first()).unwrap().netchan.message.clear();
    world.link_mut(first()).unwrap().sendinfo = true;
    world.call(&progs).update_to_reliable().unwrap();
    let data = link(&world, first()).netchan.message.data().to_vec();
    let ping = link(&world, first()).ping();
    assert_eq!(data[..4], [14, 0, 0, 0], "svc_updatefrags");
    let [low, high] = i16::try_from(ping).unwrap().to_le_bytes();
    assert_eq!(data[4..8], [36, 0, low, high]);
    assert_eq!(data[8..11], [53, 0, 0], "svc_updatepl");
    assert_eq!(data[11..13], [37, 0]);
    let started = world
        .server
        .clients
        .get(first())
        .unwrap()
        .quake_world()
        .unwrap()
        .connection_started;
    let connected = double_to_float(world.server.quakeworld.realtime - started);
    assert_eq!(data[13..17], connected.to_le_bytes());
    assert_eq!(
        data[17..23],
        [40, 0, 1, 0, 0, 0],
        "svc_updateuserinfo and the userid"
    );
    assert_eq!(&data[23..], b"\\name\\a\0");
}

// spec QW-13.16: a `Write*` to `MSG_BROADCAST`, `MSG_ALL` or `MSG_MULTICAST` writes its bytes
// to the server's datagram, reliable datagram or multicast buffer, and to `MSG_ONE`, to
// `msg_entity`'s client's reliable message
#[test]
fn writes_go_to_the_buffer_they_name() {
    let bytes = quake_world_progs_with(
        "",
        "void(float to, float f) WriteByte = #52; void(float to, float f) WriteShort = #54; \
         void() send = { WriteByte(0, 5); WriteShort(2, 513); WriteByte(4, 9); \
         msg_entity = self; WriteByte(1, 66); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = one_client(&progs, true);
    world.link_mut(first()).unwrap().netchan.message.clear();
    let mut call = world.call(&progs);
    let player = call.value_of(first().edict());
    call.set_global("self", qc_types::Slot::from_i32(player));
    let send = call.function_named(b"send");
    call.run(send).unwrap();
    let buffers = &world.server.messages.quake_world;
    assert_eq!(buffers.datagram.data(), [5]);
    assert_eq!(buffers.reliable_datagram.data(), [1, 2]);
    assert_eq!(buffers.multicast.data(), [9]);
    assert_eq!(link(&world, first()).netchan.message.data(), [66]);
}

// spec QW-13.16: a baseline is `svc_spawnbaseline`, the edict's short, its model, frame,
// colormap and skin, then each axis's coordinate and angle, in the signon buffer
#[test]
fn a_baseline_is_written_to_the_signon_buffer() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let world = settled(&progs, 1);
    let signon = world.server.messages.quake_world.signon(0);
    // The world: edict 0, model 1, the rest 0.
    assert_eq!(signon[..7], [22, 0, 0, 1, 0, 0, 0]);
    assert_eq!(signon[7..16], [0; 9]);
    // Then every client slot's, from the player's model, its colormap its edict.
    assert_eq!(signon[16..23], [22, 1, 0, 2, 0, 1, 0]);
    assert_eq!(signon.len(), 16 * (1 + 32));
}

// spec QW-13.16: `makestatic` writes `svc_spawnstatic`, the model's entry, frame, colormap and
// skin, then each axis's coordinate and angle, to the signon buffer
#[test]
fn a_static_is_written_to_the_signon_buffer() {
    let bytes = quake_world_progs_with(
        "local entity e; e = spawn(); setmodel(e, \"progs/player.mdl\"); e.frame = 2; \
         e.colormap = 3; e.skin = 1; setorigin(e, '8 16 24'); e.angles = '0 90 0'; \
         makestatic(e);",
        "void(entity e, vector o) setorigin = #2; void(entity e, string m) setmodel = #3; \
         entity() spawn = #14; void(entity e) makestatic = #69;",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let world = settled(&progs, 1);
    let signon = world.server.messages.quake_world.signon(0);
    // svc_spawnstatic and the player's model, after the map's; then 8, 16 and 24 in eighths,
    // each with its angle's byte.
    assert_eq!(
        signon[..14],
        [20, 2, 2, 3, 1, 64, 0, 0, 128, 0, 64, 192, 0, 0]
    );
}

// spec VIEW-6.2: QuakeWorld registers `v_contentblend` and `crosshaircolor` and not Quake's
// `lcd_yaw` or eye offsets, and archives the crosshair's settings
#[test]
fn quakeworlds_view_settings_are_registered() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let world = settled(&progs, 2);
    for (name, value) in [
        ("v_contentblend", 1.0),
        ("crosshaircolor", 79.0),
        ("fov", 90.0),
        ("v_idlescale", 0.0),
    ] {
        assert_eq!(world.setting(name), Some(value), "{name}");
    }
    for name in ["lcd_yaw", "scr_ofsx", "scr_ofsy", "scr_ofsz"] {
        assert_eq!(world.setting(name), None, "{name}");
    }
    let text = world.archived_settings();
    for line in [
        "crosshair \"0\"",
        "crosshaircolor \"79\"",
        "cl_crossx \"0\"",
        "cl_crossy \"0\"",
    ] {
        assert!(text.lines().any(|l| l == line), "{line} in {text}");
    }
}

// spec VIEW-7.1: QuakeWorld's client registers `screen.c`'s and `console.c`'s settings with
// id's defaults, and `show_fps`
#[test]
fn quakeworlds_screen_settings_are_registered() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let world = settled(&progs, 2);
    for (name, value) in [
        ("scr_conspeed", 300.0),
        ("scr_centertime", 2.0),
        ("scr_printspeed", 8.0),
        ("con_notifytime", 3.0),
        ("showram", 1.0),
        ("showturtle", 0.0),
        ("showpause", 1.0),
        ("show_fps", 0.0),
    ] {
        assert_eq!(world.setting(name), Some(value), "{name}");
    }
}

// spec QW-9.10: a client connected or spawned that has sent nothing for `timeout` seconds is
// told to everyone as timed out, dropped and its slot freed at once, no zombie
// spec QW-13.17: the broadcast is printed on the server's console
#[test]
fn a_silent_client_times_out() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\b");
    assert!(world.cvar_set(&progs, "timeout", "1").unwrap());
    world.drive_from_outside(first());
    drop(world.take_console_output());
    frames(&mut world, &progs, 72 + 2);
    let printed = world.take_console_output();
    assert!(
        printed.iter().any(|line| line == b"a timed out"),
        "{printed:?}"
    );
    assert!(!connected(&world, first()));
    assert!(
        world
            .server
            .clients
            .get(first())
            .and_then(ClientSlot::quake_world)
            .is_some_and(|state| !state.connection.is_in_use()),
        "freed, not a zombie"
    );
    assert!(connected(&world, second()), "b keeps sending");
}

// spec QW-9.10: `if (cl->netchan.last_received < droptime)`
#[test]
fn a_client_times_out_after_its_time() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    assert!(world.cvar_set(&progs, "timeout", "10").unwrap());
    world.server.quakeworld.realtime = 100.0;
    for (heard, stays) in [(91.0, true), (90.0, true), (88.0, false)] {
        world.link_mut(first()).unwrap().netchan.last_received = heard;
        world.check_timeouts(&progs).unwrap();
        assert_eq!(connected(&world, first()), stays, "{heard}");
    }
}

// spec QW-15.8, QW-15.11: a new QuakeWorld host runs `gamedir` with its game directory before
// its startup text, and `cl_warncmd 1` after it; with no game directory, only the warning
#[test]
fn a_new_hosts_startup_text_sets_its_gamedir_and_warns() {
    assert_eq!(
        LoadOptions::quake_world_startup(Some("fortress"), b"exec x.cfg"),
        b"gamedir \"fortress\"\nexec x.cfg\ncl_warncmd 1\n"
    );
    assert_eq!(
        LoadOptions::quake_world_startup(None, b""),
        b"\ncl_warncmd 1\n"
    );
}
