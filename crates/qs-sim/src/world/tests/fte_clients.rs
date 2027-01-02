// SPDX-License-Identifier: GPL-3.0-or-later

//! How a client enters under FTEQW (FTEBI-21.57, FTEBI-21.58), and what it carries to the next
//! level (FTEBI-50).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_types::Slot;
use qs_bsp::BspVersion;

use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, Running, compile_for_fteqw, ledge, player_from, quake_on, running_from};
use crate::fixtures::MapSpec;
use crate::world::quakeworld::tests::{
    checked_models, first, quake_world_progs_with, second, settled_with, sign_on,
};
use crate::{LoadOptions, SaveGame, Signon};

fn options() -> LoadOptions {
    LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    }
}

/// The program of a player that `put` makes, with `more` before it.
fn program(put: &str, more: &str) -> Vec<u8> {
    compile_for_fteqw(&format!(
        "{more}void() PutClientInServer = {{ self.solid = 3; self.movetype = 3; {put} }};\n"
    ))
}

/// The same player on the level after the one that `run` plays.
fn next_level(run: &mut Running) -> Running {
    let parsed = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let carried = run.world.save_spawn_parms(&parsed).unwrap();
    let options = LoadOptions {
        carried: Some(carried),
        host: Some(run.world.host_state()),
        ..options()
    };
    player_from(&ledge(), run.progs.clone(), options)
}

/// The fields `names` of the player.
fn has<const N: usize>(run: &Running, names: [&str; N]) -> [f32; N] {
    names.map(|name| run.world.float(P, name))
}

// spec FTEBI-50.1: the last parm and the text go along
// spec FTEBI-50.2: a new client has what SetNewParms gives
// spec FTEBI-50.3: SetChangeParms finds what the client came with
#[test]
fn a_client_carries_64_parms_and_a_text() {
    let more = "float parm64; string parm_string;\n\
        void() SetNewParms = { parm1 = 5; parm64 = 6; parm_string = \"new\"; };\n\
        void() SetChangeParms = { parm64 = parm64 + self.health; parm_string = \"changed\"; };\n\
        void() StartFrame = { parm1 = 0; parm64 = 0; parm_string = \"\"; };\n";
    let put = "self.health = parm64; self.armorvalue = parm1; \
        if (parm_string == \"new\") self.ammo_cells = 1; \
        if (parm_string == \"changed\") self.ammo_cells = 2;";
    let mut first = player_from(&ledge(), program(put, more), options());
    first.frames(5, 0.1).unwrap();
    let next = next_level(&mut first);
    let names = ["health", "armorvalue", "ammo_cells"];
    assert_eq!(has(&first, names), [6.0, 5.0, 1.0]);
    assert_eq!(has(&next, names), [12.0, 5.0, 2.0]);
}

// spec FTEBI-50.1: a client without a text leaves none in the global
#[test]
fn a_client_without_a_text_clears_the_global() {
    let more = "string parm_string;\nvoid() SetNewParms = { parm_string = \"\"; };\n\
        void() worldspawn = { precache_model(\"progs/player.mdl\"); parm_string = \"old\"; };\n";
    let put = "self.ammo_cells = 1; if (parm_string == \"\") self.ammo_cells = 2;";
    let run = player_from(&ledge(), program(put, more), options());
    assert_eq!(has(&run, ["ammo_cells"]), [2.0]);
}

// spec FTEBI-50.2: the globals as they are without SetNewParms
// spec FTEBI-50.3: what the client came with goes on without SetChangeParms
#[test]
fn a_program_without_the_functions_keeps_the_parms() {
    let progs = program("self.health = parm1;", "");
    let mut first = running_from(&ledge(), progs, "", Vec::new(), options());
    first.set_raw_global("SetNewParms", 0);
    first.set_raw_global("SetChangeParms", 0);
    first.world.set_global("parm1", Slot::from_f32(3.0));
    first.connect();
    first.world.set_global("parm1", Slot::from_f32(4.0));
    let next = next_level(&mut first);
    assert_eq!(has(&first, ["health"]), [3.0]);
    assert_eq!(has(&next, ["health"]), [3.0]);
}

// spec FTEBI-50.4: the player comes back with its own fields, and no spawn function runs
#[test]
fn a_program_may_keep_its_players() {
    let more = ".float stats_restored;\n\
        void() SetChangeParms = { parm1 = 7; };\n\
        void(float since) ClientReEnter = { self.ammo_nails = since; self.armorvalue = parm1; \
        self.ammo_cells = self.stats_restored; };\n";
    let put = "self.ammo_shells = self.ammo_shells + 25; self.health = 50;";
    let mut first = player_from(&ledge(), program(put, more), options());
    first.frames(5, 0.1).unwrap();
    let left = first.world.time();
    let next = next_level(&mut first);
    let names = ["ammo_shells", "health", "ammo_cells", "armorvalue"];
    assert_eq!(has(&next, names), [25.0, 50.0, 1.0, 7.0]);
    // The new level's clock starts again.
    let [since] = has(&next, ["ammo_nails"]);
    assert!(
        f64::from(since) < 0.0 && f64::from(since) >= -left,
        "{since}"
    );
}

// spec FTEBI-50.4: a player with long texts comes back whole
#[test]
fn a_player_with_long_texts_is_kept() {
    const TEXTS: usize = 80;
    let (mut fields, mut fills) = (String::new(), String::new());
    for n in 0..TEXTS {
        fields.push_str(".string t_text");
        fields.push_str(&n.to_string());
        fields.push_str(";\n");
        fills.push_str("self.t_text");
        fills.push_str(&n.to_string());
        fills.push_str(" = long; ");
    }
    let more = format!(
        "{fields}.float t_after;\nstring(string a, ...) strcat = #115;\n\
         void() SetChangeParms = {{}};\n\
         void(float since) ClientReEnter = {{ self.ammo_cells = self.t_after; }};\n"
    );
    let put = format!(
        "string long = \"12345678\"; float i; for (i = 0; i < 7; i++) long = strcat(long, long); \
         {fills}self.t_after = 3;"
    );
    let mut first = player_from(&ledge(), program(&put, &more), options());
    let next = next_level(&mut first);
    assert_eq!(has(&first, ["ammo_cells"]), [0.0]);
    assert_eq!(has(&next, ["ammo_cells"]), [3.0]);
}

// spec FTEBI-21.57: a client of a NetQuake program finds what its entity had, and the engine sets
// the rest
// spec FTEBI-21.58: ClientConnect runs, then PutClientInServer
#[test]
fn a_client_enters_by_the_programs_functions() {
    let more = ".float gravity, maxspeed;\n.string netaddress;\n\
        entity(entity e) nextent = #47;\n\
        void() worldspawn = { precache_model(\"progs/player.mdl\"); \
        entity e = nextent(world); e.armorvalue = 7; e.frags = 9; };\n\
        void() ClientConnect = { self.armortype = self.armortype * 10 + 1; \
        self.ammo_shells = self.gravity; self.ammo_nails = self.maxspeed; \
        self.ammo_rockets = self.movetype; if (self.netname == \"player\") self.ammo_cells = 1; \
        if (self.netaddress == \"local\") self.items = 1; };\n";
    let put = "self.armortype = self.armortype * 10 + 2;";
    let run = player_from(&ledge(), program(put, more), options());
    let names = ["armorvalue", "frags", "armortype"];
    assert_eq!(has(&run, names), [7.0, 0.0, 12.0]);
    let names = [
        "ammo_shells",
        "ammo_nails",
        "ammo_rockets",
        "ammo_cells",
        "items",
    ];
    assert_eq!(has(&run, names), [1.0, 320.0, 8.0, 1.0, 1.0]);
}

// spec FTEBI-21.58: without PutClientInServer a player has its own size and 100 health
#[test]
fn a_program_without_put_client_in_server_has_a_player() {
    let mut run = running_from(&ledge(), compile_for_fteqw(""), "", Vec::new(), options());
    run.set_raw_global("PutClientInServer", 0);
    run.set_raw_global("ClientConnect", 0);
    run.connect();
    assert_eq!(has(&run, ["health", "movetype"]), [100.0, 8.0]);
    assert_eq!(run.world.vector(P, "mins"), [-16.0, -16.0, -24.0]);
    assert_eq!(run.world.vector(P, "maxs"), [16.0, 16.0, 32.0]);
    assert_eq!(run.world.vector(P, "view_ofs"), [0.0, 0.0, 22.0]);
}

// spec FTEBI-21.58: its size is the one that the map has a hull for
#[test]
fn a_player_has_the_size_of_the_maps_hull() {
    let map = MapSpec {
        version: BspVersion::Valve,
        ..ledge()
    };
    let mut run = running_from(&map, compile_for_fteqw(""), "", Vec::new(), options());
    run.set_raw_global("PutClientInServer", 0);
    run.connect();
    assert_eq!(run.world.vector(P, "mins"), [-16.0, -16.0, -36.0]);
    assert_eq!(run.world.vector(P, "maxs"), [16.0, 16.0, 36.0]);
}

// spec FTEBI-21.58: the team of a Quake player is its bottom colour
#[test]
fn a_player_is_in_the_team_of_its_color() {
    let options = LoadOptions {
        settings: vec![("_cl_color".to_owned(), "35".to_owned())],
        ..options()
    };
    let progs = program("self.ammo_cells = self.team;", "");
    let run = player_from(&ledge(), progs, options);
    assert_eq!(has(&run, ["ammo_cells"]), [3.0]);
}

// spec FTEBI-21.58: the program of a Hexen II game finds the class that its player has chosen
#[test]
fn a_hexen_2_player_enters_with_its_class() {
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let source = "void() ClientConnect = { self.max_health = self.playerclass; };\n";
    let mut run = hexen2_with(&hexen2_ledge(), source, "", Vec::new(), options);
    let progs = run.progs.clone();
    let progs = Progs::read_with(&progs, ReadOptions::UNCHECKED).unwrap();
    for stage in [Signon::Connect, Signon::Prespawn, Signon::Spawn] {
        run.world.signon(&progs, first(), stage).unwrap();
        if stage == Signon::Connect {
            run.world
                .with_call(&progs, |call| call.take_class(first(), 2.0));
        }
    }
    assert_eq!(has(&run, ["max_health"]), [2.0]);
}

// spec FTEBI-21.58: the program is told that a saved game has been loaded, in place of the player
// that enters
#[test]
fn a_program_is_told_of_a_loaded_game() {
    let more = "void() RestoreGame = { self.ammo_cells = self.ammo_cells + 5; };\n\
        void() ClientConnect = { self.ammo_nails = self.ammo_nails + 1; };\n";
    let put = "self.health = 100; self.ammo_shells = self.ammo_shells + 1;";
    let mut saved = player_from(&ledge(), program(put, more), options());
    saved.frames(2, 0.1).unwrap();
    let progs = saved.progs.clone();
    let progs = Progs::read_with(&progs, ReadOptions::UNCHECKED).unwrap();
    let text = saved.world.save_game(&progs).unwrap();
    let save = SaveGame::read(&text).unwrap();
    let mut loaded = running_from(&ledge(), saved.progs.clone(), "", Vec::new(), options());
    loaded.world.restore(&progs, &save).unwrap();
    loaded.connect();
    let names = ["ammo_shells", "ammo_nails", "ammo_cells"];
    assert_eq!(has(&saved, names), [1.0, 1.0, 0.0]);
    assert_eq!(has(&loaded, names), [1.0, 1.0, 5.0]);
}

// spec FTEBI-21.57: the keys of the player's looks are in the program's fields
#[test]
fn a_program_reads_a_players_looks() {
    let more = ".string playermodel, playerskin;\n\
        float(entity e, string key, string value) forceinfokey = #0;\n\
        void() SetChangeParms = { forceinfokey(self, \"model\", \"m\"); \
        forceinfokey(self, \"skin\", \"s\"); };\n";
    let put = "self.ammo_cells = 0; if (self.playermodel == \"m\") self.ammo_cells = 1; \
        if (self.playerskin == \"s\") self.ammo_cells = self.ammo_cells + 2;";
    let mut first = player_from(&ledge(), program(put, more), options());
    let next = next_level(&mut first);
    assert_eq!(has(&first, ["ammo_cells"]), [0.0]);
    assert_eq!(has(&next, ["ammo_cells"]), [3.0]);
}

// spec FTEBI-21.58: a spectator enters by its own function, and follows no one yet
#[test]
fn a_spectator_enters_by_its_own_function() {
    let bytes = quake_world_progs_with(
        "",
        "void() PutClientInServer = { self.frags = 1; };\n\
         void() SpectatorConnect = { self.ammo_cells = 7; if (!self.goalentity) \
         self.ammo_shells = 1; self.ammo_nails = self.movetype; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 2, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\s\\spectator\\1");
    let has = |n: usize| {
        ["frags", "ammo_cells", "ammo_shells", "ammo_nails"].map(|name| world.float(n, name))
    };
    assert_eq!(has(1), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(has(2), [0.0, 7.0, 1.0, 8.0]);
}
