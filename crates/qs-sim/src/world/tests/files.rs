// SPDX-License-Identifier: GPL-3.0-or-later

//! The files and the settings of a program in a level, and what of them the next level has.

use std::rc::Rc;

use qc_builtins::system::Host;
use qc_progs::{Engine, Game, GameProfile, Progs};
use qs_vfs::{FS_POP_PATH, FS_POP_TABLE, StdFs, Vfs};

use super::clients::global_float;
use super::vkquake::text;
use super::{Running, compile, compile_for_fteqw, entity, ledge, quake_on, running_from};
use crate::fixtures::folder::Folder;
use crate::settings::Setting;
use crate::{GameFolder, HostState, LoadOptions, SaveGame};

const BUILTINS: &str = "\
float(string name, float mode) fopen = #110;
void(float file) fclose = #111;
string(float file) fgets = #112;
void(float file, string text) fputs = #113;
float(string name) cvar = #45;
string(string name) cvar_string = #448;
float(string name) checkextension = #99;
float(string text) strlen = #114;
string(string a, string b) strcat = #115;
string(string text, float start, float length) substring = #116;
vector(string text) stov = #117;
string(string text) strzone = #118;
void(string text) strunzone = #119;
float answer;
string said;
";

/// A folder with Quake and the mod `mod`.
fn quake(name: &str) -> Folder {
    let files = [
        ("id1/pak0.pak", "PACK\x0c\0\0\0\0\0\0\0"),
        ("id1/maps.txt", "start"),
        ("mod/pak.txt", ""),
        ("secret.txt", "secret"),
    ];
    let folder = Folder::new(name, &files);
    // The full game, which reads files in folders of its game folder.
    let pop: Vec<u8> = FS_POP_TABLE
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect();
    std::fs::create_dir_all(folder.path().join("id1/gfx")).unwrap();
    std::fs::write(folder.path().join("id1").join(FS_POP_PATH), pop).unwrap();
    folder
}

/// The files of the game in `folder` as `engine` finds them.
fn system(folder: &Folder, engine: Engine) -> Host {
    let words = ["-game".to_owned(), "mod".to_owned()];
    let base = folder.path().to_string_lossy().into_owned();
    let files = if quake_on(engine).starts_as_fte() {
        Vfs::fteqw(StdFs, &words, &base)
    } else {
        Vfs::new(StdFs, &words, &base).unwrap()
    };
    Host::Given(Rc::new(GameFolder::new(Rc::new(files))))
}

/// A level of the game in `folder` on `engine`, after the level that `host` is of, whose
/// `worldspawn` does `body`.
fn level(folder: &Folder, engine: Engine, body: &str, host: Option<HostState>) -> Running {
    level_with(folder, engine, "", body, host)
}

/// [`level`] of a program that has `declared` too.
fn level_with(
    folder: &Folder,
    engine: Engine,
    declared: &str,
    body: &str,
    host: Option<HostState>,
) -> Running {
    let source = format!("{BUILTINS}{declared}\nvoid() worldspawn = {{ {body} }};\n");
    let program = if quake_on(engine).starts_as_fte() {
        compile_for_fteqw(&source)
    } else {
        compile(&source)
    };
    let options = LoadOptions {
        profile: quake_on(engine),
        system: Some(system(folder, engine)),
        host,
        ..LoadOptions::default()
    };
    running_from(&ledge(), program, "", Vec::new(), options)
}

/// The engines whose programs have files.
const ENGINES: [Engine; 2] = [Engine::VkQuake, Engine::Fteqw];

// spec BUILTIN-18.52, FTEBI-11.1: a program reads back in a later game the file that it wrote,
// which is in the folder `data` of the game's own folder
#[test]
fn a_later_game_reads_the_file() {
    for engine in ENGINES {
        let folder = quake("later");
        let write = "local float f; f = fopen(\"save.txt\", 2); fputs(f, \"kept\\n\"); fclose(f);";
        drop(level(&folder, engine, write, None));
        let on_disk = std::fs::read(folder.path().join("mod").join("data/save.txt")).unwrap();
        assert_eq!(on_disk, b"kept\n");
        let read =
            "local float f; f = fopen(\"save.txt\", 0); said = strzone(fgets(f)); fclose(f);";
        let run = level(&folder, engine, read, None);
        assert_eq!(text(&run, "said"), "kept", "{engine:?}");
    }
}

// spec BUILTIN-18.55: FRIK_FILE is answered, and a program can use each builtin that it has
#[test]
fn a_program_can_use_all_of_frik_file() {
    let folder = quake("frik");
    // No call stands in another's arguments: id's compiler writes both calls' to the same place.
    let body = "local float f, last; local string word; local vector v; \
        word = strcat(\"x1 2 \", \"3\"); \
        f = fopen(\"v.txt\", 2); fputs(f, word); fclose(f); \
        f = fopen(\"v.txt\", 0); word = fgets(f); said = strzone(word); fclose(f); \
        last = strlen(said) - 1; word = substring(said, 1, last); v = stov(word); \
        strunzone(said); \
        if (checkextension(\"FRIK_FILE\")) answer = v_x + v_y * 10 + v_z * 100;";
    let run = level(&folder, Engine::VkQuake, body, None);
    assert_eq!(global_float(&run, "answer"), 321.0);
}

// spec BUILTIN-18.52, FTEBI-11.3: no name that a program gives leads out of the game's folders
#[test]
fn a_program_stays_in_the_games_folders() {
    let outside = [
        "../secret.txt",
        "../../secret.txt",
        "data/../../secret.txt",
        "/secret.txt",
        "//secret.txt",
        "c:secret.txt",
    ];
    for engine in ENGINES {
        let folder = quake("outside");
        let absolute = folder.path().join("secret.txt");
        let absolute = absolute.to_string_lossy().replace('\\', "/");
        // FTEQCC's escape for a backslash, which id's compiler has none of.
        let has_escape = quake_on(engine).starts_as_fte();
        let backslash = has_escape.then_some("..\\\\secret.txt");
        let names = outside.into_iter().chain([absolute.as_str()]);
        for name in names.chain(backslash) {
            for mode in 0..3 {
                let body = format!(
                    "answer = fopen(\"{name}\", {mode}); if (answer >= 0) {{ \
                    fputs(answer, \"changed\"); fclose(answer); }}"
                );
                let run = level(&folder, engine, &body, None);
                assert!(
                    global_float(&run, "answer") < 0.0,
                    "{engine:?} {name} {mode}"
                );
            }
        }
        let secret = std::fs::read(folder.path().join("secret.txt")).unwrap();
        assert_eq!(secret, b"secret");
        assert!(!folder.path().join("mod").join("data").exists());
    }
}

// spec BUILTIN-18.53, FTEBI-11.7: a file left open is closed when the program ends, before the next
// level's program starts
#[test]
fn a_file_left_open_is_closed_at_the_end() {
    for engine in ENGINES {
        let folder = quake("left-open");
        let write = "fputs(fopen(\"left.txt\", 2), \"kept\");";
        let mut first = level(&folder, engine, write, None);
        let mut host = first.world.host_state();
        let _open = first.world.end_program(&mut host);
        let read = "said = strzone(fgets(fopen(\"left.txt\", 0)));";
        let second = level(&folder, engine, read, Some(host));
        assert_eq!(text(&second, "said"), "kept", "{engine:?}");
    }
}

// spec FTEBI-11.7: a level that stays when no other loads has the files and the tables that its
// program had
#[test]
fn a_program_resumes_with_what_it_had_open() {
    for engine in ENGINES {
        let folder = quake("resumed");
        let write = "answer = fopen(\"left.txt\", 2); fputs(answer, \"kept\");";
        let mut run = level(&folder, engine, write, None);
        let before = run.world.server.builtins.engine().clone();
        let mut host = run.world.host_state();
        let open = run.world.end_program(&mut host);
        let ended = run.world.server.builtins.engine();
        assert_ne!(
            (&ended.files, &ended.fte),
            (&before.files, &before.fte),
            "{engine:?}"
        );
        run.world.resume_program(open);
        let resumed = run.world.server.builtins.engine();
        assert_eq!(
            (&resumed.files, &resumed.fte),
            (&before.files, &before.fte),
            "{engine:?}"
        );
    }
}

// spec FTEBI-11.7: the console says so of a file that was written, and not of one that was read
#[test]
fn ftes_console_tells_of_a_file_left_open() {
    let folder = quake("told");
    let body = "fopen(\"maps.txt\", 0); fputs(fopen(\"left.txt\", 2), \"kept\");";
    let mut run = level(&folder, Engine::Fteqw, body, None);
    run.world.shut_down_server();
    let console = String::from_utf8_lossy(&run.world.server.console_out);
    assert!(
        console.contains("qc file data/left.txt was still open\n"),
        "{console}"
    );
    assert!(!console.contains("maps.txt was"), "{console}");
}

// spec FTEBI-12.6: a developer's console says so of a search that was left open
#[test]
fn ftes_console_tells_a_developer_of_an_open_search() {
    let folder = quake("searching");
    let search = "void(string name, string value) cvar_set = #72;\n\
        float(string pattern, float flags, float quiet) search_begin = #0;";
    for (developer, is_told) in [("0", false), ("1", true)] {
        let body =
            format!("cvar_set(\"developer\", \"{developer}\"); search_begin(\"*.txt\", 0, 1);");
        let mut run = level_with(&folder, Engine::Fteqw, search, &body, None);
        run.world.shut_down_server();
        let console = String::from_utf8_lossy(&run.world.server.console_out);
        let told = console.contains("search was still active (pattern: *.txt)\n");
        assert_eq!(told, is_told, "{console}");
    }
}

// spec FTEBI-7.6: the table that outlives a map has in the next level what it was given in this one
#[test]
fn one_table_outlives_the_level() {
    let folder = quake("lasting");
    let hash = "void(float table, string name, string value) hash_add = #289;\n\
        string(float table, string name) hash_get = #290;\n";
    let on = |body: &str, host| {
        let source = format!("{BUILTINS}{hash}void() worldspawn = {{ {body} }};\n");
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            system: Some(system(&folder, Engine::Fteqw)),
            host,
            ..LoadOptions::default()
        };
        let program = compile_for_fteqw(&source);
        running_from(&ledge(), program, "", Vec::new(), options)
    };
    let mut first = on("hash_add(0, \"key\", \"value\");", None);
    let mut host = first.world.host_state();
    let _open = first.world.end_program(&mut host);
    let second = on("said = strzone(hash_get(0, \"key\"));", Some(host));
    assert_eq!(text(&second, "said"), "value");
}

// spec FTEBI-14.2: the time that the server has run goes on in the next level
#[test]
fn the_servers_clock_goes_on_in_the_next_level() {
    let folder = quake("clock");
    let clock = "float(float clock) gettime = #0;\n";
    let body = "answer = gettime(0);";
    let mut first = level_with(&folder, Engine::Fteqw, clock, body, None);
    first.frames(30, 0.1).unwrap();
    let mut host = first.world.host_state();
    let _open = first.world.end_program(&mut host);
    let second = level_with(&folder, Engine::Fteqw, clock, body, Some(host));
    let answer = global_float(&second, "answer");
    assert!(answer > 2.0, "{answer}");
}

// spec FTEBI-6.7, FTEBI-7.7: after a load the program has the buffers and the tables of its spawn
// functions, as they made them, and none that it made or changed later
#[test]
fn a_saved_game_has_no_buffers_and_tables() {
    let source = format!(
        "{BUILTINS}float() buf_create = #0;\n\
         float(float buffer, string text, float order) bufstr_add = #0;\n\
         float(float lists) hash_createtab = #0;\n\
         void() make = {{ bufstr_add(buf_create(), \"text\", 1); hash_createtab(8); }};\n\
         void() PutClientInServer = {{ self.health = 100; }};\n\
         void() worldspawn = {{ make(); }};\nvoid() StartFrame = {{ make(); }};\n"
    );
    let program = compile_for_fteqw(&source);
    let start = || {
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            ..LoadOptions::default()
        };
        running_from(&ledge(), program.clone(), "", Vec::new(), options)
    };
    let stores = |run: &Running| run.world.server.builtins.engine().fte.clone();
    let progs = Progs::read_with(&program, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let mut run = start();
    run.world.connect(&progs).unwrap();
    run.frames(2, 0.1).unwrap();
    let save = SaveGame::read(&run.world.save_game(&progs).unwrap()).unwrap();

    let mut loaded = start();
    let fresh = stores(&loaded);
    assert_ne!(stores(&run), fresh);
    loaded.world.restore(&progs, &save).unwrap();
    assert_eq!(stores(&loaded), fresh);
}

// spec NAV-3.6: a copy to try moves in reads the game's files, and what it writes is lost
#[test]
fn a_copy_to_try_changes_no_file() {
    let folder = quake("tried");
    let source = format!(
        "{BUILTINS}void() write = {{ local float f; f = fopen(\"maps.txt\", 0); \
         if (f >= 0) answer = 1; fclose(f); \
         f = fopen(\"tried.txt\", 2); fputs(f, \"x\"); fclose(f); }};\n\
         void() ticker = {{ self.think = write; self.nextthink = time + 0.1; }};\n"
    );
    let options = LoadOptions {
        profile: quake_on(Engine::VkQuake),
        system: Some(system(&folder, Engine::VkQuake)),
        ..LoadOptions::default()
    };
    let ticker = entity("ticker", "0 0 0", "");
    let mut run = running_from(&ledge(), compile(&source), &ticker, Vec::new(), options);
    let written = folder.path().join("mod/data/tried.txt");
    let progs_bytes = run.progs.clone();
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut copy = run.world.copy_to_try();
    for _ in 0..3 {
        copy.frame(&progs, 0.1).unwrap();
    }
    assert!(!written.exists());
    run.frames(3, 0.1).unwrap();
    assert_eq!(global_float(&run, "answer"), 1.0);
    assert!(written.exists());
}

// spec FTEBI-2.1, FTEBI-2.7: the settings start at FTE's values, those that Quake's server has too
#[test]
fn settings_start_at_ftes_values() {
    let folder = quake("values");
    let fte = level(&folder, Engine::Fteqw, "", None);
    let id = level(&folder, Engine::VkQuake, "", None);
    let text = |run: &Running, name: &str| run.world.setting_text(name).map(str::to_owned);
    assert_eq!(text(&fte, "sv_maxvelocity").as_deref(), Some("10000"));
    assert_eq!(text(&id, "sv_maxvelocity").as_deref(), Some("2000"));
    assert_eq!(text(&fte, "fraglimit").as_deref(), Some(""));
    assert_eq!(text(&id, "fraglimit").as_deref(), Some("0"));
    assert_eq!(text(&fte, "pr_droptofloorunits").as_deref(), Some("256"));
    assert_eq!(text(&id, "pr_droptofloorunits"), None);
}

// spec FTEBI-2.7: QuakeWorld's server under FTE tells its clients FTE's values
#[test]
fn a_quakeworld_servers_info_has_ftes_values() {
    let fraglimit = |profile| {
        let options = LoadOptions {
            profile,
            ..LoadOptions::default()
        };
        let host = HostState::at_start(Game::QuakeWorld, &options);
        host.setting("fraglimit").map(str::to_owned)
    };
    let fte = GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap();
    assert_eq!(fraglimit(fte).as_deref(), Some(""));
    let own = GameProfile::own(Game::QuakeWorld);
    assert_eq!(fraglimit(own).as_deref(), Some("0"));
}

// spec FTEBI-2.7: an empty `pm_edgefriction` is 2, and with an empty `pausable` a player may pause
// but not in deathmatch; id's engine takes an empty setting for 0
#[test]
fn an_empty_setting_has_its_own_meaning() {
    let folder = quake("empty");
    let read = |engine, settings: &[(&str, &str)], setting: Setting| {
        let mut run = level(&folder, engine, "", None);
        let progs_bytes = run.progs.clone();
        let progs = Progs::read(&progs_bytes).unwrap();
        for (name, value) in settings {
            assert!(run.world.cvar_set(&progs, name, value).unwrap());
        }
        run.world.call(&progs).setting(setting)
    };
    let fte = Engine::Fteqw;
    assert_eq!(read(fte, &[], Setting::EdgeFriction), 2.0);
    let set = [("edgefriction", "3")];
    assert_eq!(read(fte, &set, Setting::EdgeFriction), 3.0);
    assert_eq!(read(fte, &[], Setting::Pausable), 1.0);
    let deathmatch = [("deathmatch", "1")];
    assert_eq!(read(fte, &deathmatch, Setting::Pausable), 0.0);
    assert_eq!(read(fte, &[], Setting::IdealPitchScale), 0.8);
    let blank = [("edgefriction", ""), ("pausable", "")];
    assert_eq!(read(Engine::VkQuake, &blank, Setting::EdgeFriction), 0.0);
    assert_eq!(read(Engine::VkQuake, &blank, Setting::Pausable), 0.0);
}

// spec FTEBI-11.13: an address opens no connection, and is not a name that is refused
#[test]
fn an_address_opens_nothing() {
    let folder = quake("address");
    for address in ["tcp://localhost:80", "tls://localhost", "ws:x", "wss:x"] {
        let body = format!("answer = fopen(\"{address}\", -1);");
        let mut run = level(&folder, Engine::Fteqw, &body, None);
        assert_eq!(global_float(&run, "answer"), -1.0, "{address}");
        run.world.shut_down_server();
        let console = String::from_utf8_lossy(&run.world.server.console_out);
        assert!(!console.contains("Access denied"), "{address}: {console}");
    }
}

// spec FTEBI-11.6: a copy that cannot be written gives -2
#[test]
fn a_copy_finds_a_folder_of_its_name() {
    let folder = quake("copy");
    std::fs::create_dir_all(folder.path().join("mod/data/there")).unwrap();
    let copy = "float(string from, string to) fcopy = #0;";
    let body = "answer = fcopy(\"maps.txt\", \"there\") * 10; \
        answer = answer + fcopy(\"maps.txt\", \"copy.txt\");";
    let run = level_with(&folder, Engine::Fteqw, copy, body, None);
    assert_eq!(global_float(&run, "answer"), -20.0);
    let copy = std::fs::read(folder.path().join("mod/data/copy.txt")).unwrap();
    assert_eq!(copy, b"start");
}

// spec FTEBI-12.4: when a file in a folder was written, and nothing when that is not known
#[test]
fn a_search_tells_when_a_file_was_written() {
    let written = |seconds| {
        let folder = quake("written");
        let file = std::fs::File::options()
            .write(true)
            .open(folder.path().join("id1/maps.txt"))
            .unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        file.set_modified(time).unwrap();
        let search = "float(string pattern, float flags, float quiet) search_begin = #0;\n\
            string(float search, float number) search_getfilemtime = #0;";
        let body = "said = strzone(search_getfilemtime(search_begin(\"maps.txt\", 0, 1), 0));";
        let run = level_with(&folder, Engine::Fteqw, search, body, None);
        text(&run, "said")
    };
    // 01:46:40 on the 9th in Greenwich, and the 8th to the west of it.
    let local = written(1_000_000_000);
    assert!(local.starts_with("2001-09-0"), "{local}");
    assert_eq!(local.len(), "2001-09-09 01:46:40".len());
    assert_eq!(written(0), "");
}

// spec FTEBI-9.6: the last word of memory is outside it, and the one before is not
#[test]
fn the_last_word_of_memory_is_not_read() {
    let source = "__variant(__variant *from, float word) memgetval = #0;\n\
        float read;\n\
        void() StartFrame = { if (parm1) { memgetval(__NULL__, parm1); read = read + 1; } };\n\
        void() worldspawn = {};\n";
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let program = compile_for_fteqw(source);
    let mut run = running_from(&ledge(), program, "", Vec::new(), options);
    let edicts = run.world.machine().edicts();
    let memory = edicts.layout().fte_memory().unwrap();
    let words = f64::from(memory.used(edicts.num_edicts())) / 4.0;
    let mut reads = |word: f64| {
        let word = word.to_string().parse::<f32>().unwrap();
        run.set_raw_global("parm1", word.to_bits().cast_signed());
        run.frames(1, 0.1).is_ok()
    };
    assert!(reads(words - 2.0));
    assert!(!reads(words - 1.0));
}

// spec FTEBI-8.3: a flag of `registercvar` makes a setting that the clients are told of
#[test]
fn a_registered_setting_is_told_to_the_clients() {
    let folder = quake("registered");
    let register = "float(string name, string value, optional float flags) registercvar = #0;";
    let body = "registercvar(\"served\", \"5\", 256); registercvar(\"served\", \"6\", 256); \
        registercvar(\"odd name\", \"5\", 256); registercvar(\"saved\", \"5\", 32);";
    let run = level_with(&folder, Engine::Fteqw, register, body, None);
    let cvars = &run.world.server.builtins.engine().cvars;
    let is_told = |name| cvars.server_info_name(name).is_some();
    assert_eq!(
        ["served", "odd name", "saved"].map(is_told),
        [true, false, false]
    );
}
