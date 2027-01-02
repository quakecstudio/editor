// SPDX-License-Identifier: GPL-3.0-or-later

//! What stays of the clients under FTEQW when a level follows another (FTEBI-33.11, FTEBI-50.3,
//! FTEBI-50.5), and how the bots of a QuakeWorld program move (FTEBI-33.12).

use qc_builtins::info::InfoTable;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, Running, compile_for_fteqw, ledge, quake_on, running_from};
use crate::clients::Tell;
use crate::fixtures::MapSpec;
use crate::world::quakeworld::tests::{
    REPLY_FRAMES, checked_models, connect, first, frames, quake_world_progs_with, second,
    settled_with, sign_on,
};
use crate::{ClientId, LoadOptions, MaxPlayers, Signon, SpawnParms, World};

/// The second player's entity.
const SECOND: usize = P + 1;
const TIC: f64 = 0.05;

fn options() -> LoadOptions {
    LoadOptions {
        profile: quake_on(Engine::Fteqw),
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    }
}

fn parsed(progs: &[u8]) -> Progs<'_> {
    Progs::read_with(progs, ReadOptions::UNCHECKED).unwrap()
}

/// A level of the program `source` before its players.
fn level(source: &str) -> Running {
    let progs = compile_for_fteqw(source);
    running_from(&ledge(), progs, "", Vec::new(), options())
}

/// The level after that of `run`, to which the clients bring `carried`.
fn followed_by(run: &Running, map: &MapSpec, carried: Option<SpawnParms>) -> Running {
    let options = LoadOptions {
        carried,
        host: Some(run.world.host_state()),
        profile: GameProfile::new(run.world.game(), Engine::Fteqw).unwrap(),
        ..options()
    };
    let mut next = running_from(map, run.progs.clone(), "", Vec::new(), options);
    let progs = next.progs.clone();
    next.world.settle(&parsed(&progs)).unwrap();
    next
}

/// The level that a change of level leads to from `run`.
fn next_level(run: &mut Running) -> Running {
    let progs = run.progs.clone();
    let carried = run.world.save_spawn_parms(&parsed(&progs)).unwrap();
    followed_by(run, &ledge(), Some(carried))
}

/// The level that `restart` leads to from `run`.
fn restarted(run: &mut Running) -> Running {
    let carried = run.world.carried();
    followed_by(run, &ledge(), carried)
}

/// The fields `names` of entity `n`.
fn has<const N: usize>(world: &World, n: usize, names: [&str; N]) -> [f32; N] {
    names.map(|name| world.float(n, name))
}

fn user_key(world: &World, id: ClientId, key: &[u8]) -> String {
    let info = world.server.builtins.engine().cvars.info();
    let value = info.text_for_key(InfoTable::User(id.info_slot()), key);
    String::from_utf8(value).unwrap()
}

fn userid(world: &World, id: ClientId) -> i32 {
    world.server.clients.get(id).unwrap().userid()
}

/// A program whose players show what ran for them: `armortype` has a 1 for `ClientConnect`, a 2
/// for `PutClientInServer` and a 3 for `SetChangeParms`. It makes a bot when the first player has 9 rockets.
const SHOWS: &str = "entity(entity e) nextent = #0;\nentity() spawnclient = #0;\n\
    float(entity e) clienttype = #0;\n\
    float(entity e, string key, string value) forceinfokey = #0;\n\
    string(entity e, string key) infokey = #0;\n\
    entity one;\n\
    void() SetNewParms = { parm1 = 5; };\n\
    void() SetChangeParms = { parm1 = self.health; self.armortype = self.armortype * 10 + 3; };\n\
    void() ClientConnect = { self.armortype = self.armortype * 10 + 1; self.armorvalue = parm1; };\n\
    void() PutClientInServer = { self.armortype = self.armortype * 10 + 2; self.health = 50; \
    self.items = clienttype(self); \
    if (infokey(self, \"hat\") == \"red\") self.ammo_nails = 1; \
    if (self.netname == \"Robo\") self.ammo_cells = 1; };\n\
    void() StartFrame = { one = nextent(world); \
    if (one.ammo_rockets != 9) return; one.ammo_rockets = 0; entity bot = spawnclient(); \
    bot.health = 7; forceinfokey(bot, \"name\", \"Robo\"); forceinfokey(bot, \"hat\", \"red\"); };\n";
const SHOWN: [&str; 6] = [
    "armortype",
    "armorvalue",
    "health",
    "items",
    "ammo_nails",
    "ammo_cells",
];

// spec FTEBI-33.11: a bot of the program's enters the next level before the players, by the
// functions that a player enters by, and keeps its number, its info string and its parms
// spec FTEBI-34.1: the numbers of the clients go on
#[test]
fn the_programs_bots_go_on_to_the_next_level() {
    let reenter = "void(float since) ClientReEnter = { self.armortype = 9; };\n";
    let mut run = level(&format!("{SHOWS}{reenter}"));
    run.connect();
    run.world.set_float_field(P, "ammo_rockets", 9.0);
    run.frames(2, TIC).unwrap();
    assert_eq!(run.world.float(SECOND, "health"), 7.0);
    let mut next = next_level(&mut run);
    assert_eq!(
        has(&next.world, SECOND, SHOWN),
        [12.0, 7.0, 50.0, 2.0, 1.0, 1.0]
    );
    assert_eq!(
        next.world.float(P, "armortype"),
        0.0,
        "the player is not in yet"
    );
    next.connect();
    assert_eq!(next.world.float(P, "armortype"), 9.0);
    assert_eq!(userid(&next.world, second()), 2);
    next.frames(2, TIC).unwrap();
    // A level later it is still there.
    let after = next_level(&mut next);
    assert_eq!(
        has(&after.world, SECOND, SHOWN),
        [12.0, 50.0, 50.0, 2.0, 1.0, 1.0]
    );
}

// spec FTEBI-33.11: also in a game of Hexen II's
#[test]
fn a_bot_goes_on_in_hexen_2() {
    let source = "entity(entity e) nextent = #47;\nentity() spawnclient = #0;\n\
        float(entity e) clienttype = #0;\n\
        void() ClientConnect = { self.frags = self.frags * 10 + 1; };\n\
        void() PutClientInServer = { self.frags = self.frags * 10 + 2; self.health = 50; \
        self.max_health = clienttype(self); };\n\
        void() StartFrame = { local entity one; if (serverflags != 64) return; \
        serverflags = 0; one = spawnclient(); one.health = 7; };\n";
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..options()
    };
    let mut run = hexen2_with(&hexen2_ledge(), source, "", Vec::new(), options);
    run.connect();
    run.world
        .set_global("serverflags", qc_types::Slot::from_f32(64.0));
    run.frames(1, TIC).unwrap();
    assert_eq!(run.world.float(SECOND, "health"), 7.0);
    let progs = run.progs.clone();
    let carried = run.world.save_spawn_parms(&parsed(&progs)).unwrap();
    let next = followed_by(&run, &hexen2_ledge(), Some(carried));
    let names = ["frags", "health", "max_health"];
    assert_eq!(has(&next.world, SECOND, names), [12.0, 50.0, 2.0]);
}

/// The options of a QuakeWorld game that FTEQW runs.
fn quakeworlds() -> LoadOptions {
    LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    }
}

/// The level after that of `world`, in QuakeWorld.
fn next_quakeworld(world: &World, progs: &Progs<'_>, carried: Option<SpawnParms>) -> World {
    let options = LoadOptions {
        carried,
        host: Some(world.host_state()),
        ..quakeworlds()
    };
    settled_with(progs, 2, checked_models(), options)
}

/// The first player's client answers the next level's `reconnect`.
fn sign_on_again(world: &mut World, progs: &Progs<'_>) {
    for text in ["new", "spawn 2 0", "soundlist 2 0", "begin 2"] {
        world.client_command(first(), text);
        frames(world, progs, REPLY_FRAMES);
    }
}

/// A QuakeWorld program that makes a bot when the first player has ammo, and counts the moves of
/// each player.
const QUAKEWORLD: &str = "entity(entity e) nextent = #47;\nentity() spawnclient = #454;\n\
    .vector movement;\n.entity clientcamera;\n\
    void() SetNewParms = { parm1 = 5; };\n\
    void() SetChangeParms = { parm1 = 7; };\n\
    void() ClientConnect = { self.frags = self.frags * 10 + 1; self.armorvalue = parm1; };\n\
    void() PutClientInServer = { self.frags = self.frags * 10 + 2; self.health = 50; \
    self.solid = 3; self.movetype = 3; };\n\
    void() PlayerPreThink = { self.ammo_cells = self.ammo_cells + 1; };\n\
    void() StartFrame = { local entity one; one = nextent(world); \
    if (one.ammo_shells != 1) return; one.ammo_shells = 0; one.clientcamera = nextent(one); \
    one = spawnclient(); one.solid = 3; one.movetype = 3; one.health = 7; \
    one.movement = '300 0 0'; one.v_angle = '10 90 0'; };\n";

// spec FTEBI-33.11: a bot goes on in QuakeWorld, where the players sign on again
#[test]
fn a_bot_goes_on_in_quakeworld() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.set_float_field(P, "ammo_shells", 1.0);
    frames(&mut world, &progs, 2);
    assert_eq!(world.float(SECOND, "health"), 7.0);
    let numbers = [first(), second()].map(|id| userid(&world, id));
    let carried = world.save_spawn_parms(&progs).unwrap();
    let next = next_quakeworld(&world, &progs, Some(carried));
    let names = ["frags", "health", "armorvalue"];
    assert_eq!(has(&next, SECOND, names), [12.0, 50.0, 7.0]);
    assert_eq!(has(&next, P, names), [0.0, 0.0, 0.0]);
    assert_eq!([first(), second()].map(|id| userid(&next, id)), numbers);
}

// spec FTEBI-33.12: a bot waits for 1/77 of a second, and moves by its fields for at most 0.25
#[test]
fn a_quakeworld_bot_moves_as_its_fields_say() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.set_float_field(P, "ammo_shells", 1.0);
    frames(&mut world, &progs, 1);
    let before = world.float(SECOND, "ammo_cells");
    frames(&mut world, &progs, 1);
    let moved = world.float(SECOND, "ammo_cells");
    assert!(moved > before, "a frame of the game moves it");
    let msecs = |world: &World| {
        let slot = world.server.clients.get(second()).unwrap();
        slot.fte.unmoved
    };
    let wait = |world: &mut World, seconds: f64| {
        let before = world.float(SECOND, "ammo_cells");
        let moved = world.with_call(&progs, |call| call.move_bot(second(), seconds));
        moved.unwrap();
        world.float(SECOND, "ammo_cells") - before
    };
    let slot = world.server.clients.get_mut(second()).unwrap();
    slot.fte.unmoved = 0.0;
    // The frame that the bot came in has moved it once, by a command that looks nowhere.
    world.with_call(&progs, |call| {
        call.set_angles(SECOND, "v_angle", [10.0, 90.0, 0.0]);
        call.set_angles(SECOND, "velocity", [0.0; 3]);
    });
    assert_eq!(wait(&mut world, 0.0125), 0.0);
    assert_eq!(wait(&mut world, 0.0125), 1.0, "both waits together");
    assert!(msecs(&world) < 1.0);
    // A long move is made in pieces.
    assert!(wait(&mut world, 0.9) > 1.0);
    assert!((msecs(&world) - 250.0).abs() < 1.0, "it has the rest to go");
    world.set_float_field(SECOND, "button0", 1.0);
    wait(&mut world, 0.02);
    assert_eq!(has(&world, SECOND, ["button0", "button2"]), [1.0, 0.0]);
    world.set_float_field(SECOND, "button0", 0.0);
    world.set_float_field(SECOND, "button2", 1.0);
    wait(&mut world, 0.02);
    assert_eq!(has(&world, SECOND, ["button0", "button2"]), [0.0, 1.0]);
    // It goes where it looks, along y.
    let [x, y, _] = world.vector(SECOND, "velocity");
    assert!(y > 10.0 && x.abs() < 1.0, "{x} {y}");
    let [pitch, yaw, _] = world.vector(SECOND, "v_angle");
    assert!(
        (pitch - 10.0).abs() < 0.1 && (yaw - 90.0).abs() < 0.1,
        "{pitch} {yaw}"
    );
}

// spec FTEBI-50.5: restart leaves each client its number, its keys and its parms, and runs no
// SetChangeParms, on the first level of a game too
#[test]
fn a_restart_keeps_the_clients() {
    let mut run = level(SHOWS);
    run.connect();
    let table = InfoTable::User(first().info_slot());
    let progs = run.progs.clone();
    run.world.with_call(&parsed(&progs), |call| {
        call.set_info(table, b"hat", b"red");
    });
    run.world.set_float_field(P, "health", 70.0);
    let mut next = restarted(&mut run);
    assert_eq!(run.world.float(P, "armortype"), 12.0, "no SetChangeParms");
    next.connect();
    assert_eq!(has(&next.world, P, SHOWN), [12.0, 5.0, 50.0, 1.0, 1.0, 0.0]);
    assert_eq!(userid(&next.world, first()), 1);
    // A client that has not come back yet keeps its place for a second restart.
    let mut twice = restarted(&mut run);
    let mut twice = restarted(&mut twice);
    twice.connect();
    assert_eq!(
        has(&twice.world, P, SHOWN),
        [12.0, 5.0, 50.0, 1.0, 1.0, 0.0]
    );
}

// spec FTEBI-50.5: in QuakeWorld too, where the clients keep their slots
#[test]
fn a_restart_keeps_quakeworlds_clients() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let number = userid(&world, first());
    let carried = world.carried();
    let mut next = next_quakeworld(&world, &progs, carried);
    sign_on_again(&mut next, &progs);
    assert_eq!(has(&next, P, ["frags", "armorvalue"]), [12.0, 5.0]);
    assert_eq!(userid(&next, first()), number);
}

// spec FTEBI-50.5: after `changelevel . .` the players are back as they were
#[test]
fn players_are_kept_on_the_same_level() {
    let more = ".float stats_restored;\nvoid(float since) ClientReEnter = { \
        self.ammo_shells = 1; };\n";
    let source = format!("{SHOWS}{more}");
    let mut run = level(&source);
    run.connect();
    run.world.set_float_field(P, "health", 70.0);
    let mut anew = restarted(&mut run);
    anew.connect();
    assert_eq!(has(&anew.world, P, ["health", "ammo_shells"]), [50.0, 0.0]);
    let progs = run.progs.clone();
    run.world.keep_players(&parsed(&progs));
    let mut kept = restarted(&mut run);
    kept.connect();
    assert_eq!(has(&kept.world, P, ["health", "ammo_shells"]), [70.0, 1.0]);
}

// spec FTEBI-50.3: a client that is not in the game yet goes on with what it came with
#[test]
fn a_client_that_has_not_spawned_keeps_its_parms() {
    let mut run = level(SHOWS);
    let progs = run.progs.clone();
    let connected = run.world.signon(&parsed(&progs), first(), Signon::Connect);
    connected.unwrap();
    let mut next = next_level(&mut run);
    assert_eq!(run.world.float(P, "armortype"), 0.0, "no SetChangeParms");
    next.connect();
    assert_eq!(next.world.float(P, "armorvalue"), 5.0);
    assert_eq!(userid(&next.world, first()), 1);
}

// spec FTEBI-50.3: also in QuakeWorld
#[test]
fn a_quakeworld_client_that_has_not_spawned_keeps_its_parms() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    connect(&mut world, &progs, first(), "\\name\\a");
    let carried = world.save_spawn_parms(&progs).unwrap();
    let mut next = next_quakeworld(&world, &progs, Some(carried));
    sign_on_again(&mut next, &progs);
    assert_eq!(has(&next, P, ["frags", "armorvalue"]), [12.0, 5.0]);
}

// spec FTEBI-50.2: the next client in the slot of one that has left is new to the game
// spec FTEBI-34.1: a number is given once
#[test]
fn a_client_in_the_slot_of_another_is_new() {
    let mut run = level(SHOWS);
    run.connect();
    let mut next = next_level(&mut run);
    next.connect();
    assert_eq!(next.world.float(P, "armorvalue"), 50.0);
    let progs = next.progs.clone();
    next.world.disconnect(&parsed(&progs), first()).unwrap();
    next.connect();
    assert_eq!(next.world.float(P, "armorvalue"), 5.0);
    assert_eq!(userid(&next.world, first()), 2);
}

// spec FTEBI-35.1: the log of the frags goes on over a change of level
#[test]
fn the_log_goes_on() {
    let more = "void(entity killer, entity killed) logfrag = #0;\n\
        void() ClientDisconnect = { logfrag(self, self); };\n";
    let mut run = level(&format!("{SHOWS}{more}"));
    run.connect();
    run.connect();
    let progs = run.progs.clone();
    run.world.disconnect(&parsed(&progs), second()).unwrap();
    let logged = run.world.server.quakeworld.log.lines();
    assert!(!logged.is_empty());
    let next = next_level(&mut run);
    assert_eq!(next.world.server.quakeworld.log.lines(), logged);
}

// spec FTENET-6.2: on the next level a client looks through its own eyes again
#[test]
fn a_camera_stays_behind() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let own = world.server.clients.get(first()).unwrap().fte.clone();
    world.set_float_field(P, "ammo_shells", 1.0);
    frames(&mut world, &progs, 2);
    let moved = world.server.clients.get(first()).unwrap().fte.clone();
    assert_ne!(moved.camera(), own.camera());
    let carried = world.save_spawn_parms(&progs).unwrap();
    let next = next_quakeworld(&world, &progs, Some(carried));
    let slot = next.server.clients.get(first()).unwrap();
    assert_eq!(slot.fte.camera(), own.camera());
}

// spec FTEBI-33.4: a program without ClientDisconnect is told of no one that leaves
#[test]
fn a_client_leaves_a_program_without_the_function() {
    let mut run = level(SHOWS);
    run.set_raw_global("ClientDisconnect", 0);
    run.connect();
    let progs = run.progs.clone();
    run.world.disconnect(&parsed(&progs), first()).unwrap();
    assert!(!run.world.server.clients.get(first()).unwrap().is_active());
    let printed = String::from_utf8_lossy(&run.world.server.console_out);
    assert!(!printed.contains("NULL function"), "{printed}");
}

// spec FTEBI-34.6: what the program has put in `clientcolors` stays while the colours do
#[test]
fn colors_of_the_programs_stay() {
    let more = ".float clientcolors;\n\
        void() PlayerPreThink = { self.ammo_rockets = self.clientcolors; };\n";
    let mut run = level(&format!("{SHOWS}{more}"));
    run.connect();
    run.frames(1, TIC).unwrap();
    let progs = run.progs.clone();
    let mut read = |keys: &[(&[u8], &[u8])]| {
        run.world.with_call(&parsed(&progs), |call| {
            call.set_progs_field(P, "clientcolors", qc_types::Slot::from_f32(300.0));
            for (key, value) in keys {
                call.set_info(InfoTable::User(first().info_slot()), key, value);
            }
            call.read_userinfo(first(), Tell::NoOne).unwrap();
            call.progs_float(P, "clientcolors")
        })
    };
    assert_eq!(read(&[(b"hat", b"red")]), 300.0);
    assert_eq!(read(&[(b"topcolor", b"2"), (b"bottomcolor", b"3")]), 35.0);
}

// spec FTEBI-34.2: a value has no greatest length
// spec FTEBI-34.13: `setinfo` takes no backslash
#[test]
fn a_quakeworld_client_sets_a_long_key() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let long = "x".repeat(300);
    for (value, held) in [(long.as_str(), long.as_str()), ("a\\\\b", &long), ("", "")] {
        world.client_command(first(), format!("setinfo hat \"{value}\""));
        frames(&mut world, &progs, 2);
        assert_eq!(user_key(&world, first(), b"hat"), held);
    }
}

// spec FTEBI-34.8: a client that is on its way out is not one of them
#[test]
fn a_client_that_leaves_has_no_name() {
    let bytes = quake_world_progs_with("", QUAKEWORLD);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    sign_on(&mut world, &progs, first(), "\\name\\ranger");
    let named = |world: &mut World| world.with_call(&progs, |call| call.clients_named(b"*"));
    assert_eq!(named(&mut world), [first()]);
    world.client_command(first(), "drop");
    frames(&mut world, &progs, 2);
    assert!(world.server.clients.get(first()).unwrap().is_in_use());
    assert!(named(&mut world).is_empty());
}

// spec FTEBI-50.4: a level whose program has no ClientReEnter puts the player in anew
#[test]
fn another_program_may_not_keep_the_players() {
    let reenter = "void(float since) ClientReEnter = { self.armortype = 9; };\n";
    let mut run = level(&format!("{SHOWS}{reenter}"));
    run.connect();
    let progs = run.progs.clone();
    let carried = run.world.save_spawn_parms(&parsed(&progs)).unwrap();
    run.progs = compile_for_fteqw(SHOWS);
    let mut next = followed_by(&run, &ledge(), Some(carried));
    next.connect();
    assert_eq!(next.world.float(P, "armortype"), 12.0);
}

// spec FTEBI-33.4: a bot in the first slot is dropped as any other is
#[test]
fn a_bot_in_the_first_slot_is_dropped() {
    let source = "entity() spawnclient = #0;\nvoid(entity e) dropclient = #0;\n\
        void() StartFrame = { if (!serverflags) return; \
        entity bot = spawnclient(); dropclient(bot); serverflags = 0; };\n";
    let mut run = level(source);
    run.world
        .set_global("serverflags", qc_types::Slot::from_f32(1.0));
    run.frames(1, TIC).unwrap();
    let progs = run.progs.clone();
    run.world.execute_console(&parsed(&progs));
    assert!(run.world.take_client_commands().is_empty());
    assert!(!run.world.server.clients.get(first()).unwrap().is_active());
}

// spec FTEBI-21.57: a player enters with the colours that the server reads of its keys, of which
// a number above 15 keeps its lowest four bits
#[test]
fn a_quakeworld_player_enters_with_its_colors() {
    let source = ".float clientcolors;\n\
        void() PutClientInServer = { self.ammo_nails = self.clientcolors; };\n";
    let bytes = quake_world_progs_with("", source);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled_with(&progs, 2, checked_models(), quakeworlds());
    let info = "\\name\\a\\topcolor\\20\\bottomcolor\\15";
    sign_on(&mut world, &progs, first(), info);
    assert_eq!(world.float(P, "ammo_nails"), 77.0);
}
