// SPDX-License-Identifier: GPL-3.0-or-later

//! The client slots, the info strings and the server's work under FTEQW (FTEBI-33 to FTEBI-35),
//! and how the info strings follow a program's players (FTENET-6).

use qc_builtins::info::InfoTable;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::fte_messages::{ALL, FIRST, NONE, Setup, TIC, Told, holds, who};
use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, compile_for_fteqw, ledge, player_from, quake_on};
use crate::clients::Tell;
use crate::world::quakeworld::tests::{
    checked_models, first, frames, quake_world_progs_with, second, settled_with, sign_on,
};
use crate::{ClientCommand, ClientId, HostCommand, LoadOptions};

const BUILTINS: &str = "string(entity e, string key) infokey = #0;\n\
    float(entity e, string key) infokeyf = #0;\n\
    int(entity e, string key, ...) infokey_blob = #0;\n\
    float(entity e, string key, string value) forceinfokey = #0;\n\
    float(entity e, string key, void *data, int size) forceinfokeyblob = #0;\n\
    void(string key, ...) setserverkey = #0;\nint(string key, ...) serverkeyblob = #0;\n\
    void(entity e, float colors) setcolor = #0;\nvoid*(int size) memalloc = #0;\n\
    entity() spawnclient = #0;\nvoid(entity e) dropclient = #0;\n\
    float(entity e) clienttype = #0;\nvoid(entity e) setspawnparms = #0;\n\
    void(string map, ...) change = #0:changelevel;\nfloat(float pause) setpause = #0;\n\
    void(string to, string text) SendPacket = #0:sendpacket;\nvoid(entity by, entity of) logfrag = #0;\n\
    string(entity player, ...) clustertransfer = #0;\n\
    void(string to, string from, string cmd, string info) clusterevent = #0;\n\
    float(float kind, float load, string name) resourcestatus = #0;\n\
    float() ex_finaleFinished = #0;\n\
    void(float n) line = { print(ftos(n), \" \"); };\n\
    void(int n) whole = { print(ftos((float)n), \" \"); };\n\
    void(string s) text = { print(\"[\", s, \"]\"); };\n";

/// The game of a program that does `calls` with the builtins above.
fn asking<'a>(calls: &'a str, settings: &'a [(&'a str, &'a str)]) -> Setup<'a> {
    Setup {
        calls,
        more: BUILTINS,
        settings,
        ..Setup::default()
    }
}

fn says(calls: &str) -> String {
    asking(calls, &[]).printed()
}

/// What client `id` has for `key`.
fn user_key(told: &Told, id: ClientId, key: &[u8]) -> String {
    let cvars = &told.run.world.server.builtins.engine().cvars;
    let table = InfoTable::User(id.info_slot());
    let value = cvars.info().blob_for_key(table, key).unwrap_or_default();
    String::from_utf8_lossy(&value).into_owned()
}

fn second_client() -> ClientId {
    ClientId::new(1).unwrap()
}

/// Has client `id` send the command `text`, and gives what each player was sent for it.
fn command(told: &mut Told, id: ClientId, text: &str) -> [Vec<u8>; 2] {
    told.run.world.client_command(id, text);
    told.run.frames(1, TIC).unwrap();
    told.sent()
}

// spec FTEBI-33.4: the host's own player leaves by a command, and another at the end of the frame
#[test]
fn a_program_drops_a_client() {
    let mut told = asking("dropclient(world); dropclient(second);", &[]).played();
    told.go();
    let is_active = |told: &Told, n: u8| {
        let id = ClientId::new(n.into()).unwrap();
        told.run.world.server.clients.get(id).unwrap().is_active()
    };
    assert!(is_active(&told, 0) && !is_active(&told, 1));
    let mut told = asking("dropclient(first);", &[]).played();
    told.run.world.set_float_field(P, "ammo_cells", 1.0);
    told.run.frames(1, TIC).unwrap();
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    told.run.world.execute_console(&progs);
    let commands = told.run.world.take_client_commands();
    assert_eq!(commands, [ClientCommand::Disconnect]);
}

// spec FTEBI-33.5: no function of the program is told of a bot, which is sent nothing, and there is
// none without a free slot
// spec FTEBI-33.6: the kinds of client
#[test]
fn a_program_makes_bots() {
    let calls = "entity bot = spawnclient(); line(num_for_edict(bot)); \
        line(num_for_edict(spawnclient())); line(bot.health); \
        line(clienttype(first)); line(clienttype(bot)); line(clienttype(world)); \
        dropclient(bot);";
    let more = format!("float(entity e) num_for_edict = #0;\n{BUILTINS}");
    let setup = Setup {
        more: &more,
        empty_slots: 1,
        ..asking(calls, &[])
    };
    let mut told = setup.played();
    told.go();
    assert!(told.printed().starts_with("3 0 0 1 2 3 "));
    let third = ClientId::new(2).unwrap();
    assert!(told.run.world.take_messages(third).packets.is_empty());
}

// spec FTEBI-33.7: the parms of a client, and of nothing else
#[test]
fn a_program_reads_what_a_client_carried() {
    let more = format!("{BUILTINS}void() SetNewParms = {{ parm1 = 5; }};\n");
    let setup = Setup {
        more: &more,
        ..asking("parm1 = 0; setspawnparms(second); line(parm1);", &[])
    };
    assert_eq!(setup.printed(), "5 ");
    let mut told = asking("setspawnparms(world);", &[]).played();
    told.run.world.set_float_field(P, "ammo_cells", 1.0);
    let error = told.run.frames(1, TIC).unwrap_err().to_string();
    assert!(error.contains("Entity is not a client"), "{error}");
}

/// The host command that the console comes to after the program has done `calls`.
fn host_command(calls: &str) -> Option<HostCommand> {
    let mut told = asking(calls, &[]).played();
    told.go();
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    told.run.world.execute_console(&progs);
    told.run.world.take_host_command()
}

fn level(map: &str, spot: Option<&str>) -> Option<HostCommand> {
    Some(HostCommand::Changelevel {
        map: map.to_owned(),
        spot: spot.map(str::to_owned),
    })
}

// spec FTEBI-33.8: the first of two asked for, with its start spot
// spec FTEBI-33.9: the parts of a map's name
#[test]
fn a_level_changes_once() {
    let twice = "change(\"e1m2\", \"north\"); change(\"e1m3\");";
    assert_eq!(host_command(twice), level("e1m2", Some("north")));
    assert_eq!(host_command("change(\"e1m2\");"), level("e1m2", None));
    let joined = host_command("change(\"*e1m2$south\");");
    assert_eq!(joined, level("e1m2", Some("south")));
    let both = host_command("change(\"e1m2$south\", \"north\");");
    assert_eq!(both, level("e1m2$south", Some("north")));
    let same = host_command("change(\".\", \"north\");");
    let Some(HostCommand::Changelevel { map, spot }) = same else {
        panic!("{same:?}");
    };
    assert_eq!(spot.as_deref(), Some("north"));
    assert_eq!(host_command("change(\".\");"), level(&map, None));
    assert_eq!(host_command("change(\".\", \".\");"), level(&map, None));
}

// spec FTEBI-33.8: a program of Hexen II's always names a spot
// spec FTEBI-33.10: the level is kept, unless the flags say that it is a new part of the game
#[test]
fn hexen_2_keeps_the_level_that_is_left() {
    let asked = |flags: i32| {
        let source = format!(
            "void(string map, string spot) change = #70;\n\
             void() PutClientInServer = {{ self.health = 100; serverflags = {flags}; \
             change(\"demo2\", \"north\"); }};\n"
        );
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            ..LoadOptions::default()
        };
        let mut run = hexen2_with(&hexen2_ledge(), &source, "", Vec::new(), options);
        run.connect();
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        run.world.execute_console(&progs);
        run.world.take_host_command()
    };
    let kept = HostCommand::Changelevel2 {
        map: "demo2".to_owned(),
        spot: Some("north".to_owned()),
    };
    assert_eq!(asked(0), Some(kept));
    assert_eq!(asked(16), level("demo2", Some("north")));
}

// spec FTEBI-34.1: what the server knows of a person
#[test]
fn a_persons_keys_are_the_servers() {
    let out = says(
        "text(infokey(first, \"ip\")); text(infokey(first, \"protocol\")); \
         text(infokey(first, \"download\")); text(infokey(first, \"csqcactive\")); \
         text(infokey(first, \"guid\")); text(infokey(first, \"*cert_dn\")); \
         line(infokeyf(second, \"*userid\") - infokeyf(first, \"*userid\")); \
         line(infokeyf(first, \"ping\") >= 0);",
    );
    assert_eq!(out, "[QLoopBack][fitz666+fte2][-1][0][][]1 1 ");
    let quake = asking(
        "text(infokey(world, \"*version\"));",
        &[("pr_imitatemvdsv", "1")],
    );
    assert_eq!(quake.printed(), "[2.40]");
}

// spec FTEBI-34.1: a client keeps its number and its info string on the next level
// spec FTEBI-34.13: the info string goes on
#[test]
fn a_client_keeps_its_info_string() {
    let source = "string(entity e, string key) infokey = #0;\n\
         float(entity e, string key, string value) forceinfokey = #0;\n\
         void(string s, ...) say = #0:print;\n\
         void() PutClientInServer = { say(\"<\", infokey(self, \"name\"), \
         infokey(self, \"hat\"), infokey(self, \"*userid\"), \">\"); \
         forceinfokey(self, \"hat\", \"red\"); };\n";
    let options = || LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let mut run = player_from(&ledge(), compile_for_fteqw(source), options());
    let parsed = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let carried = run.world.save_spawn_parms(&parsed).unwrap();
    let options = LoadOptions {
        carried: Some(carried),
        host: Some(run.world.host_state()),
        ..options()
    };
    let next = player_from(&ledge(), run.progs.clone(), options);
    let printed = |out: &[u8]| String::from_utf8_lossy(out).into_owned();
    let before = printed(&run.world.server.console_out);
    assert!(before.contains("<player1>"), "{before}");
    let after = printed(&next.world.server.console_out);
    assert!(after.contains("red1>"), "{after}");
}

// spec FTEBI-34.2, FTEBI-34.3
#[test]
fn a_place_outside_memory_is_refused() {
    let refused = |calls: &str| {
        let mut told = asking(calls, &[]).played();
        told.run.world.set_float_field(P, "ammo_cells", 1.0);
        told.run.frames(1, TIC).unwrap_err().to_string()
    };
    let error = refused("infokey_blob(first, \"name\", (void*)0x7ffffff0i, 8i);");
    assert!(error.contains("PF_infokey_blob: invalid pointer/size"));
    let error = refused("setserverkey(\"name\", (void*)0x7ffffff0i, 8i);");
    assert!(
        error.contains("PF_setserverkey: invalid pointer/size"),
        "{error}"
    );
}

// spec FTEBI-34.5: who has a key to set
#[test]
fn a_program_sets_a_key() {
    let calls = "line(forceinfokey(first, \"*a\", \"b\")); line(forceinfokey(world, \"*a\", \"c\")); \
        text(infokey(first, \"*a\")); text(infokey(world, \"*a\")); entity e = spawn(); \
        line(forceinfokey(e, \"*a\", \"d\")); line(forceinfokey(nextent(second), \"*a\", \"d\"));";
    let setup = Setup {
        empty_slots: 1,
        ..asking(calls, &[])
    };
    assert_eq!(setup.printed(), "1 2 [b][c]0 0 ");
}

// spec FTEBI-34.6: a name that no one else has, and colours of Quake's
#[test]
fn the_server_reads_a_persons_keys() {
    let calls = "forceinfokey(first, \"name\", \"Ranger\"); \
        forceinfokey(second, \"name\", \"ranger\"); text(second.netname); \
        forceinfokey(second, \"name\", \"(2)Ranger\"); text(second.netname); \
        forceinfokey(second, \"name\", \"The Console\"); text(second.netname); \
        forceinfokey(second, \"name\", \" _ \"); text(second.netname); \
        forceinfokey(second, \"topcolor\", \"14\"); forceinfokey(second, \"bottomcolor\", \"3\"); \
        text(infokey(second, \"team\"));";
    let mut told = asking(calls, &[]).played();
    told.go();
    assert_eq!(
        told.printed(),
        "[(1)ranger][(2)Ranger][unnamed][unnamed][t3]"
    );
    let slot = told.run.world.server.clients.get(second_client()).unwrap();
    assert_eq!(slot.colors, 13 * 16 + 3);
}

// spec FTEBI-34.6: what the server reads of a client of QuakeWorld's
#[test]
fn a_quakeworld_clients_keys_are_read() {
    let bytes = quake_world_progs_with(
        "",
        "void(entity e, float level, string s) sprint = #24;\nentity(entity e) nextent = #47;\n\
         void() StartFrame = { local entity e; e = nextent(world); if (!e.frags) return; \
         e.frags = 0; sprint(e, 2, \"a mark\"); };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 2, checked_models(), options);
    let info = world.server.builtins.engine_mut().cvars.info_mut();
    let _set = info.set_blob_for_key(InfoTable::Local, b"team4", b"red");
    sign_on(
        &mut world,
        &progs,
        first(),
        "\\name\\a\\msg\\3\\bottomcolor\\4",
    );
    sign_on(
        &mut world,
        &progs,
        second(),
        "\\name\\a\\bottomcolor\\5\\team\\own",
    );
    let key = |world: &crate::World, id: ClientId, key: &[u8]| {
        let info = world.server.builtins.engine().cvars.info();
        let value = info.blob_for_key(InfoTable::User(id.info_slot()), key);
        String::from_utf8(value.unwrap_or_default()).unwrap()
    };
    assert_eq!(key(&world, first(), b"team"), "red");
    assert_eq!(key(&world, second(), b"team"), "own");
    assert_eq!(key(&world, second(), b"name"), "(1)a");
    drop(world.take_messages(first()));
    world.set_float_field(P, "frags", 1.0);
    frames(&mut world, &progs, 2);
    let sent = world.take_messages(first()).packets.concat();
    assert!(!holds(&sent, b"a mark"), "below the level that it asks for");
    // FTEBI-34.10: the clients are told by QuakeWorld's own message.
    world.client_command(second(), "setinfo hat red");
    frames(&mut world, &progs, 2);
    let sent = world.take_messages(first()).packets.concat();
    assert!(holds(&sent, b"\x33\x01hat\0red\0"), "{sent:?}");
}

// spec FTEBI-34.6: a class for a player that has none, of those that the game has pictures of
#[test]
fn a_hexen_2_player_takes_the_class_of_its_key() {
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let source = "void() PutClientInServer = { self.health = 100; };\n";
    let mut run = hexen2_with(&hexen2_ledge(), source, "", Vec::new(), options);
    run.connect();
    let parsed = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let table = InfoTable::User(ClientId::FIRST.info_slot());
    let mut ask = |wanted: &[u8], own: f32| {
        run.world.set_float_field(P, "playerclass", own);
        run.world.with_call(&parsed, |call| {
            call.set_info(table, b"cl_playerclass", wanted);
            call.read_userinfo(ClientId::FIRST, Tell::NoOne).unwrap();
            call.info_text(table, b"cl_playerclass")
        })
    };
    assert_eq!(ask(b"6", 0.0), b"6", "no class of Hexen II's");
    assert_eq!(ask(b"3", 0.0), b"1", "the game has pictures of none");
    assert_eq!(ask(b"2", 0.0), b"1");
    assert_eq!(ask(b"5", 4.0), b"4", "the program's own");
}

// spec FTEBI-34.7: no client, no colours
#[test]
fn a_thing_has_no_colors() {
    let out = says("setcolor(second, 0x4d); line(second.team); setcolor(world, 3);");
    assert_eq!(out, "14 tried to setcolor a non-client\n");
}

// spec FTEBI-34.10: every client is told of a key, by id's message when there is one
#[test]
fn a_changed_key_is_told() {
    let sent = |calls: &str| asking(calls, &[]).sent();
    let hat = sent("forceinfokey(second, \"hat\", \"red\");");
    assert_eq!(who(&hat, b"\x09//ui 1 \"hat\" \"red\"\n\0"), ALL);
    let name = sent("forceinfokey(second, \"name\", \"Grunt\");");
    assert_eq!(who(&name, b"\x0d\x01Grunt\0"), ALL);
    let colors = sent("setcolor(second, 0x4d);");
    assert_eq!(who(&colors, b"\x11\x01\x4d"), ALL);
    let private = sent("forceinfokey(second, \"_hat\", \"red\");");
    assert_eq!(who(&private, b"_hat"), NONE);
    let server = sent("setserverkey(\"rule\", \"none\");");
    assert_eq!(who(&server, b"\x09//svi \"rule\" \"none\"\n\0"), ALL);
    let long = format!("setserverkey(\"rule\", \"{}\");", "x".repeat(64));
    assert_eq!(who(&sent(&long), b"rule"), NONE);
    let most = format!("setserverkey(\"rule\", \"{}\");", "x".repeat(63));
    assert_eq!(who(&sent(&most), b"rule"), ALL);
    let same = sent("setserverkey(\"rule\", \"\");");
    assert_eq!(who(&same, b"rule"), NONE, "nothing has changed");
}

// spec FTEBI-34.14: a rule of the game is a key of the server's
#[test]
fn a_rule_of_the_game_is_told() {
    let more = format!("void(string name, string value) cvar_set = #0;\n{BUILTINS}");
    let setup = Setup {
        more: &more,
        ..asking(
            "text(infokey(world, \"pm_airstep\")); cvar_set(\"pm_airstep\", \"1\"); \
             text(infokey(world, \"pm_airstep\")); cvar_set(\"sv_gravity\", \"100\"); \
             text(infokey(world, \"sv_gravity\")); text(infokey(world, \"hostname\"));",
            &[],
        )
    };
    let mut told = setup.played();
    let sent = told.go();
    assert_eq!(told.printed(), "[][1][][unnamed]");
    assert_eq!(who(&sent, b"//svi \"pm_airstep\" \"1\"\n"), ALL);
    assert_eq!(who(&sent, b"sv_gravity"), NONE);
}

// spec FTEBI-34.11: a name keeps its colours and loses what would spoil a line
#[test]
fn a_name_keeps_its_colors() {
    let named = |name: &str, settings: &[(&str, &str)]| {
        let calls = format!("forceinfokey(first, \"name\", \"{name}\"); text(first.netname);");
        asking(&calls, settings).printed()
    };
    assert_eq!(named("^1Red^7 Ranger", &[]), "[^1Red^7 Ranger]");
    assert_eq!(named("  a:b  ", &[]), "[ab]");
    for name in ["a$b", "a;b", "^[link^]", &"x".repeat(64)] {
        assert_eq!(named(name, &[]), "[unnamed]", "{name}");
    }
    let high = "\\{225}bc";
    assert_ne!(named(high, &[("sv_highchars", "1")]), "[unnamed]");
    assert_eq!(named(high, &[("sv_highchars", "0")]), "[unnamed]");
}

// spec FTEBI-34.12: a player's new name is told, and a seventh one in five seconds is not taken
// spec FTEBI-34.13: the command `name`
#[test]
fn a_player_changes_its_name() {
    let mut told = asking("forceinfokey(second, \"name\", \"Silent\");", &[]).played();
    let sent = told.go();
    assert_eq!(who(&sent, b"changed their name"), NONE);
    let sent = command(&mut told, second_client(), "name \"Grunt\"");
    assert_eq!(who(&sent, b"Silent changed their name to Grunt\n"), ALL);
    assert_eq!(user_key(&told, second_client(), b"name"), "Grunt");
    for n in 0..8 {
        command(&mut told, second_client(), &format!("name \"n{n}\""));
    }
    let name = user_key(&told, second_client(), b"name");
    assert_eq!(name, "n3");
    told.run.frames(1, 6.0).unwrap();
    command(&mut told, second_client(), "name \"Later\"");
    assert_eq!(user_key(&told, second_client(), b"name"), "Later");
}

// spec FTEBI-34.13: the command `color`, with one word, with two, and with a colour of its own
#[test]
fn a_player_changes_its_colors() {
    let mut told = asking("", &[]).played();
    let keys = |told: &Told| {
        [b"topcolor".as_slice(), b"bottomcolor", b"team"]
            .map(|key| user_key(told, second_client(), key))
    };
    let sent = command(&mut told, second_client(), "color 3");
    assert_eq!(keys(&told), ["3", "3", "t3"]);
    assert_eq!(who(&sent, b"\x11\x01\x33"), ALL);
    command(&mut told, second_client(), "color 2 15");
    assert_eq!(keys(&told), ["2", "13", "t13"]);
    command(&mut told, second_client(), "color 0xff8000 0x10");
    assert_eq!(keys(&told), ["0xff8000", "0x10", "t0"]);
    assert_eq!(told.run.world.float(2, "team"), -16_777_199.0);
}

// spec FTEBI-35.1: the parts that the setting asks for
#[test]
fn a_kill_is_logged() {
    let logged = |details: &str| {
        let calls = "forceinfokey(first, \"name\", \"A\"); forceinfokey(second, \"name\", \"B\"); \
            first.weapon = 32; logfrag(first, second); logfrag(world, second);";
        let settings = [("fraglog_details", details)];
        let mut told = asking(calls, &settings).played();
        told.go();
        String::from_utf8(told.run.world.server.quakeworld.log.lines()).unwrap()
    };
    assert_eq!(logged("0"), "");
    assert_eq!(logged("1"), "\\A\\B\\\n");
    assert_eq!(logged("3"), "\\\\3\\A\\B\\t0\\t0\\\n");
    assert_eq!(logged("24"), "\\\\24\\32\\\\\\\n");
    let as_mvdsv = logged("7");
    assert!(as_mvdsv.starts_with("\\frag\\A\\B\\t0\\t0\\"), "{as_mvdsv}");
}

// spec FTEBI-35.7: a full buffer makes room for the next line, and one goes on for ten minutes
#[test]
fn a_full_log_begins_another() {
    let calls = "forceinfokey(first, \"name\", \"A\"); forceinfokey(second, \"name\", \"B\"); \
        float n = first.frags; first.frags = 0; while (n) { n--; logfrag(first, second); }";
    let mut told = asking(calls, &[]).played();
    let mut log = |lines: f32| {
        told.run.world.set_float_field(P, "frags", lines);
        told.go();
        let begun = told.printed().contains("beginning fraglog sequence");
        (begun, told.run.world.server.quakeworld.log.lines().len())
    };
    // A line has six bytes, and a buffer 1450.
    assert_eq!(log(240.0), (false, 1440));
    assert_eq!(log(1.0), (false, 1446));
    assert_eq!(log(1.0), (true, 6));
    told.run.frames(1, 601.0).unwrap();
    assert!(told.printed().contains("beginning fraglog sequence 3\n"));
    assert_eq!(told.run.world.server.quakeworld.log.lines(), b"");
    told.run.frames(1, 601.0).unwrap();
    assert_eq!(told.printed(), "", "there is nothing in it");
}

// spec FTEBI-35.2: the clients are told once that the game stops
// spec FTEBI-35.6: the program counts the time that the game has stopped, and says who may stop it
#[test]
fn a_program_stops_the_game() {
    let more = format!(
        "{BUILTINS}void(float time) SV_PausedTic = {{ print(\"<\", ftos(time), \">\"); }};\n\
         float(float stops) SV_ShouldPause = {{ print(\"?\", ftos(stops)); \
         return self == first; }};\n"
    );
    let setup = Setup {
        more: &more,
        ..asking("line(setpause(1)); line(setpause(1));", &[])
    };
    let mut told = setup.played();
    let pauses = told.go();
    assert_eq!(who(&pauses, b"\x18\x01"), ALL);
    let twice = pauses[0].windows(2).filter(|part| *part == b"\x18\x01");
    assert_eq!(twice.count(), 1);
    assert!(told.printed().starts_with("0 1 "));
    told.run.frames(1, 0.5).unwrap();
    let said = told.printed();
    let time: f32 = said.trim_matches(['<', '>']).parse().unwrap();
    assert!((0.5..0.7).contains(&time), "{said}");

    // The second player may not let it go on, and the first may.
    command(&mut told, second_client(), "pause");
    assert!(told.printed().contains("?0"));
    assert!(told.run.world.server.paused);
    command(&mut told, ClientId::FIRST, "pause");
    assert!(!told.run.world.server.paused);
}

// spec FTEBI-35.3: what is in the lists
#[test]
fn a_program_asks_what_is_loaded() {
    let calls = "line(resourcestatus(0, 0, \"progs/player.mdl\")); \
        line(resourcestatus(0, 0, \"\")); line(resourcestatus(1, 0, \"none.wav\")); \
        line(resourcestatus(2, 0, \"none\"));";
    let more =
        format!("{BUILTINS}void() worldspawn = {{ precache_model(\"progs/player.mdl\"); }};");
    let setup = Setup {
        more: &more,
        ..asking(calls, &[])
    };
    assert_eq!(setup.printed(), "4 0 0 -1 ");
}

// spec FTEBI-35.4: no packet is sent
// spec FTEBI-35.5: there is no other server
#[test]
fn a_program_reaches_no_other_server() {
    let calls = "SendPacket(\"127.0.0.1:1\", \"a mark\"); \
        clusterevent(\"a mark\", \"a mark\", \"a mark\", \"a mark\"); \
        text(clustertransfer(first, \"a mark\"));";
    let mut told = asking(calls, &[]).played();
    assert_eq!(who(&told.go(), b"a mark"), NONE);
    assert_eq!(told.printed(), "[]");
}

// spec FTENET-6.2: the clients follow what the program changes of its players
#[test]
fn a_player_follows_its_fields() {
    let more = format!(".float clientcolors;\n.entity clientcamera;\n{BUILTINS}");
    let setup = Setup {
        more: &more,
        ..asking(
            "first.clientcolors = 18; second.netname = \"Grunt\"; first.clientcamera = second;",
            &[],
        )
    };
    let mut told = setup.played();
    let sent = told.go();
    assert_eq!(who(&sent, b"\x11\0\x12"), ALL);
    assert_eq!(who(&sent, b"\x0d\x01Grunt\0"), ALL);
    assert_eq!(who(&sent, b"\x05\x02\0"), FIRST);
    assert_eq!(user_key(&told, ClientId::FIRST, b"topcolor"), "1");
    assert_eq!(user_key(&told, ClientId::FIRST, b"bottomcolor"), "2");
    // Nothing changes a second time.
    let sent = told.go();
    assert_eq!(who(&sent, b"\x05\x02\0"), NONE);
    assert_eq!(who(&sent, b"Grunt"), NONE);
}

// spec FTENET-6.3: the program finds the pings in its fields
#[test]
fn a_program_reads_the_pings() {
    let more = format!(".float ping, ping_packetloss;\n{BUILTINS}");
    let setup = Setup {
        more: &more,
        ..asking(
            "line(first.ping >= 0); line(first.ping_packetloss); \
             first.ping = first.ping_packetloss = -5;",
            &[],
        )
    };
    let mut told = setup.played();
    told.go();
    told.go();
    assert_eq!(told.printed(), "1 0 1 0 ");
}
