// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test; the test frames' offsets are small"
)]

use super::{
    CONSOLE_TOLERANCE, Frames, HEXEN2_CONSOLE_TOLERANCE, HEXEN2_MENU_TOLERANCE, HOST_PROTOCOL,
    Hexen2Class, HostWords, MENU_TOLERANCE, PPM_HEADER, Route, Side, Sound, Tolerance, ViewGame,
    compare_frames, compare_sound, host_protocol, monster_near, new_game, parse_tolerances, route,
    start_of, tolerance_of,
};

/// A 320 by 240 binary PPM of one grey `level`, its pixel `at` set to `other`.
fn frame(level: u8, at: Option<(usize, u8)>) -> Vec<u8> {
    let mut bytes = PPM_HEADER.to_vec();
    let mut pixels = vec![level; 320 * 240 * 3];
    if let Some((at, other)) = at {
        pixels[at * 3..at * 3 + 3].fill(other);
    }
    bytes.extend(pixels);
    bytes
}

/// A quarter of a second of 16-bit stereo at 11025 Hz for each of `windows`, its samples that
/// window's level.
fn sound(windows: &[i16]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for &level in windows {
        for _ in 0..2756 * 2 {
            bytes.extend(level.to_le_bytes());
        }
    }
    bytes
}

// spec VIEWDIFF-3.2: the same frame has no difference and a brightness of 1
#[test]
fn the_same_frame_matches() {
    let frames = compare_frames(&frame(100, None), &frame(100, None)).unwrap();
    assert_eq!(frames.difference, 0.0);
    assert_eq!(frames.brightness, 1.0);
}

// spec VIEWDIFF-3.1: one pixel counts a sixteenth in its block
// spec VIEWDIFF-3.2: the difference is the mean over the 4800 blocks
#[test]
fn one_pixel_counts_a_sixteenth_of_its_block() {
    let frames = compare_frames(&frame(100, None), &frame(100, Some((0, 116)))).unwrap();
    assert!(
        (frames.difference - 1.0 / 4800.0).abs() < 1e-9,
        "{frames:?}"
    );
}

// spec VIEWDIFF-3.3: a frame twice as bright fails on brightness, as GLQuake's look did; a
// dark oracle frame and a lit one of ours is infinitely bright, and two dark ones match
#[test]
fn a_lighting_fault_fails() {
    let tolerance = Tolerance {
        frame: 6.0,
        brightness: 0.15,
        sound: 0.35,
    };
    let doubled = compare_frames(&frame(40, None), &frame(80, None)).unwrap();
    assert_eq!(doubled.brightness, 2.0);
    assert!(!doubled.fits(tolerance));
    let near = compare_frames(&frame(40, None), &frame(42, None)).unwrap();
    assert!(near.fits(tolerance), "{near:?}");
    assert_eq!(
        compare_frames(&frame(0, None), &frame(1, None))
            .unwrap()
            .brightness,
        f64::INFINITY
    );
    assert_eq!(
        compare_frames(&frame(0, None), &frame(0, None))
            .unwrap()
            .brightness,
        1.0
    );
}

// spec VIEWDIFF-3.3: a file that is not a 320 by 240 binary PPM fails
#[test]
fn a_malformed_frame_fails() {
    let good = frame(1, None);
    assert!(compare_frames(b"P3\n320 240\n255\n", &good).is_err());
    assert!(compare_frames(&good, &good[..good.len() - 1]).is_err());
    let mut small = b"P6\n160 120\n255\n".to_vec();
    small.extend(vec![0; 160 * 120 * 3]);
    assert!(compare_frames(&good, &small).is_err());
}

// spec VIEWDIFF-4.2: two silent recordings pass, one silent fails, a short one fails
#[test]
fn silence_is_compared() {
    assert_eq!(
        compare_sound(&sound(&[0; 14]), &sound(&[0; 14])),
        Sound::Silent
    );
    assert_eq!(
        compare_sound(&sound(&[0; 14]), &sound(&[9; 14])),
        Sound::OneSilent
    );
    assert_eq!(
        compare_sound(&sound(&[9; 14]), &sound(&[9; 2])),
        Sound::Short
    );
    assert_eq!(compare_sound(&[], &sound(&[9; 14])), Sound::Short);
}

// spec VIEWDIFF-4.1: only the last 12 windows count
// spec VIEWDIFF-4.3: the difference is relative to the oracle's level, at the best shift of up
// to two windows
#[test]
fn sound_is_compared_over_the_last_windows_at_the_best_shift() {
    let mut early = vec![0_i16; 14];
    early[0] = 900;
    let mut later = vec![100_i16; 14];
    later[1] = 5000;
    let Sound::Difference(same) = compare_sound(&sound(&later), &sound(&later)) else {
        panic!("not compared");
    };
    assert_eq!(same, 0.0);
    // A loud first window, before the last 12, is not heard.
    assert_eq!(
        compare_sound(&sound(&early), &sound(&[0; 14])),
        Sound::Silent
    );
    let pattern: Vec<i16> = (0..14).map(|n| if n % 4 == 0 { 1000 } else { 0 }).collect();
    let mut shifted = vec![0_i16];
    shifted.extend(&pattern[..13]);
    let Sound::Difference(by_one) = compare_sound(&sound(&pattern), &sound(&shifted)) else {
        panic!("not compared");
    };
    assert!(by_one < 0.2, "{by_one}");
    let Sound::Difference(twice) = compare_sound(&sound(&[100; 14]), &sound(&[200; 14])) else {
        panic!("not compared");
    };
    assert!((twice - 1.0).abs() < 1e-9, "{twice}");
}

/// Quake's table's markers.
const QUAKE: (&str, &str) = ViewGame::Quake.markers();

// spec VIEWDIFF-5.2: a map's row, else the `*` row; a table without either is refused
#[test]
fn tolerances_are_read_per_map() {
    let doc = "<!-- view-diff -->\n| Map | Frame | Brightness | Sound | Why |\n| --- | --- | --- | --- | --- |\n\
               | `*` | 6 | 0.15 | 0.35 | |\n| `e4m7` | 12 | 0.15 | 0.5 | a sky |\n<!-- /view-diff -->\n";
    let rows = parse_tolerances(doc, QUAKE).unwrap();
    assert_eq!(tolerance_of(&rows, "e4m7").unwrap().frame, 12.0);
    assert_eq!(tolerance_of(&rows, "e4m7").unwrap().sound, 0.5);
    assert_eq!(tolerance_of(&rows, "e1m1").unwrap().sound, 0.35);
    assert!(tolerance_of(&rows[1..], "e1m1").is_err());
    assert!(parse_tolerances("no table", QUAKE).is_err());
    assert!(parse_tolerances(&doc.replace("| 0.35 |", "| loud |"), QUAKE).is_err());
    assert!(parse_tolerances(&doc.replace(" a sky |", ""), QUAKE).is_err());
}

// spec VIEWDIFF-7.3: Hexen II's tolerances are a table of their own, between their own markers,
// beside Quake's
#[test]
fn hexen2_tolerances_are_their_own_table() {
    let doc = "<!-- view-diff -->\n| Map | Frame | Brightness | Sound | Why |\n| --- | --- | --- | --- | --- |\n\
               | `*` | 6 | 0.15 | 0.35 | |\n<!-- /view-diff -->\n\
               <!-- view-diff hexen2 -->\n| Map | Frame | Brightness | Sound | Why |\n| --- | --- | --- | --- | --- |\n\
               | `*` | 9 | 0.2 | 0.4 | |\n<!-- /view-diff hexen2 -->\n";
    let quake = parse_tolerances(doc, QUAKE).unwrap();
    let hexen2 = parse_tolerances(doc, ViewGame::Hexen2.markers()).unwrap();
    assert_eq!(tolerance_of(&quake, "e1m1").unwrap().frame, 6.0);
    assert_eq!(tolerance_of(&hexen2, "demo1").unwrap().frame, 9.0);
    assert_eq!(hexen2.len(), 1);
    let quake_only = doc
        .get(..doc.find("<!-- view-diff hexen2").unwrap())
        .unwrap();
    assert!(parse_tolerances(quake_only, ViewGame::Hexen2.markers()).is_err());
}

// spec VIEWDIFF-7.7: every route the spec's Hexen II table names is one a run takes, a map
// darkened by the GL build's lightmap among them, and the `*` row stays the tightest
// spec VIEWDIFF-7.6: each new game has its own row for its status bar's shot
#[test]
fn hexen2s_rows_name_its_routes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let doc = std::fs::read_to_string(root.join("docs/spec/engine/view-diff.md")).unwrap();
    let rows = parse_tolerances(&doc, ViewGame::Hexen2.markers()).unwrap();
    let routes: Vec<String> = ViewGame::Hexen2.routes().iter().map(Route::name).collect();
    let all = tolerance_of(&rows, "*").unwrap();
    for (name, tolerance) in &rows {
        if name != "*" {
            assert!(routes.contains(name), "{name} is not a route");
            assert!(tolerance.frame >= all.frame && tolerance.brightness >= all.brightness);
        }
    }
    for class in Hexen2Class::ALL {
        let name = Route::NewGame(class).name();
        assert!(rows.iter().any(|(row, _)| *row == name), "{name}");
    }
    assert!(tolerance_of(&rows, "village4").unwrap().brightness > all.brightness);
}

// spec VIEWDIFF-5.7: the host turns its fog off; a route settles, shoots the start's view and
// the one behind it, the main menu and the console over the start's view each after a place,
// closes them, keeps a second quiet, then holds for the sound
#[test]
fn a_route_shoots_the_start_both_ways() {
    let text = route("e1m1", ([480.0, -352.0, 88.0], 90.0), Side::Id);
    let ahead = "place 480 -352 88 0 90\nframes 18\n";
    assert_eq!(
        text,
        format!(
            "map e1m1\nframes 216\n{ahead}shot id-ahead.ppm\n\
             place 480 -352 88 0 270\nframes 18\nshot id-behind.ppm\n\
             {ahead}togglemenu\nframes 18\nshot id-menu.ppm\ntogglemenu\n\
             {ahead}toggleconsole\nframes 90\nshot id-console.ppm\ntoggleconsole\n\
             frames 72\nframes 216\n"
        )
    );
    let host = route("e1m1", ([480.0, -352.0, 88.0], 90.0), Side::Host);
    assert_eq!(
        host,
        text.replace("map e1m1\n", "map e1m1\nfog 0\n")
            .replace("id-", "qs-")
    );
    let entities = "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"info_player_start\"\n\
                    \"origin\" \"480 -352 88\"\n\"angle\" \"90\"\n}\n";
    assert_eq!(start_of(entities), Some(([480.0, -352.0, 88.0], 90.0)));
    assert_eq!(
        start_of("{\n\"classname\" \"info_player_start\"\n\"origin\" \"1 2 3\"\n}\n"),
        Some(([1.0, 2.0, 3.0], 0.0))
    );
    assert_eq!(start_of("{\n\"classname\" \"worldspawn\"\n}\n"), None);
}

// spec VIEWDIFF-7.6: with no `--map`, Hexen II's routes are its maps' starts, then a new game
// in each class on demo1, named by the map and the class; Quake has no new-game routes
#[test]
fn hexen2_runs_a_new_game_in_each_class() {
    let routes = ViewGame::Hexen2.routes();
    let names: Vec<String> = routes.iter().map(Route::name).collect();
    assert_eq!(names.first().map(String::as_str), Some("demo1"));
    assert_eq!(
        &names[names.len() - 4..],
        [
            "demo1-paladin",
            "demo1-crusader",
            "demo1-necromancer",
            "demo1-assassin"
        ]
    );
    let new_game = routes.last().unwrap();
    assert_eq!(new_game.map(), "demo1");
    assert_eq!(new_game.shots(), ["class", "difficulty", "hud"]);
    assert!(
        ViewGame::Quake
            .routes()
            .iter()
            .all(|route| matches!(route, Route::Start(_)))
    );
}

// spec VIEWDIFF-7.6: a new game opens the main menu over demo1's start, takes SINGLE PLAYER and
// NEW GAME, answers the running level's prompt with `y`, moves down to the class and shoots
// its menu, then the difficulty's, starts on the first difficulty and shoots the status bar
// at demo1's start
#[test]
fn a_new_game_shoots_its_menus_and_the_status_bar() {
    let start = ([16.0, -8.0, 24.0], 90.0);
    let text = new_game(Hexen2Class::Necromancer, start, Side::Id);
    let place = "place 16 -8 24 0 90\n";
    assert_eq!(
        text,
        format!(
            "map demo1\nframes 216\n{place}frames 18\ntogglemenu\nframes 36\nkey enter\n\
             frames 36\nkey enter\nkey y\nframes 36\nkey downarrow\nkey downarrow\n\
             frames 18\nshot id-class.ppm\nkey enter\nframes 36\nshot id-difficulty.ppm\n\
             key enter\nframes 216\n{place}hud\nframes 18\nshot id-hud.ppm\nframes 216\n"
        )
    );
    let paladin = new_game(Hexen2Class::Paladin, start, Side::Host);
    assert!(
        !paladin.contains("downarrow"),
        "the cursor starts on the paladin"
    );
    assert_eq!(paladin.matches("fog 0\n").count(), 2, "after each map");
    assert!(paladin.contains("shot qs-hud.ppm"));
    assert_eq!(
        Route::NewGame(Hexen2Class::Assassin).script(start, Side::Id),
        new_game(Hexen2Class::Assassin, start, Side::Id)
    );
}

/// The view oracle's harness.
fn harness() -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::read_to_string(root.join("oracles/engine/view_host.c")).unwrap()
}

// spec VIEWDIFF-1.4: the oracle reads no `fog` line: its harness passes only `toggleconsole`
// and `togglemenu` to id's commands and refuses every line it does not read
#[test]
fn the_oracle_refuses_fog() {
    let c = harness();
    assert!(!c.contains("\"fog"), "view_host.c reads a fog line");
    assert!(c.contains("!strcmp(text, \"toggleconsole\") || !strcmp(text, \"togglemenu\")"));
    assert!(c.contains("view-oracle: refused: %s"));
}

// spec VIEWDIFF-1.3: the oracle copies out what the card played, by the clock, at 11025 Hz in
// 16-bit stereo
// spec VIEWDIFF-2.1: at 320 by 240 with square pixels
#[test]
fn the_oracle_plays_and_draws_as_the_host_does() {
    let c = harness();
    for line in [
        "shm->samplebits = 16;",
        "shm->speed = 11025;",
        "shm->channels = 2;",
        "long until = (long)(qs_time * 11025.0);",
        "#define QS_WIDTH 320",
        "#define QS_HEIGHT 240",
        "vid.aspect = 1.0;",
    ] {
        assert!(c.contains(line), "{line}");
    }
}

// spec VIEWDIFF-2.2: no status bar, crosshair, weapon or notices
// spec VIEWDIFF-2.4: drawing only from a place to its shot, the console up
#[test]
fn the_oracle_draws_only_the_view_from_a_place_to_its_shot() {
    let c = harness();
    let place = c.find("place(v);").unwrap();
    for setting in [
        r#"Cvar_Set("viewsize", "120");"#,
        r#"Cvar_Set("crosshair", "0");"#,
        r#"Cvar_Set("r_drawviewmodel", "0");"#,
        r#"Cvar_Set("con_notifytime", "0");"#,
    ] {
        assert!(c[place..].contains(setting), "{setting}");
    }
    let shot = c.find("write_shot(text + 5)").unwrap();
    let drawing = c[place..].find("block_drawing = false;").unwrap() + place;
    let blocked = c[shot..].find("block_drawing = true;").unwrap() + shot;
    assert!(drawing < shot && blocked > shot);
    assert!(c[place..drawing].contains("scr_con_current = 0;"));
}

// spec VIEWDIFF-2.5: no demos at start
#[test]
fn the_oracle_plays_no_demos() {
    assert!(harness().contains("cls.demonum = -1;"));
}

// spec VIEWDIFF-2.3: every id file of the view oracle calls rand through the shared generator
#[test]
fn the_oracle_shares_the_generator() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let source = std::fs::read_to_string(root.join("xtask/src/oracles.rs")).unwrap();
    let view = &source[source.find("fn compile_view(").unwrap()..];
    assert!(view.contains(r#"let rand = root.join("oracles/engine/rand.h");"#));
    assert!(view.contains("Code::Upstream | Code::UpstreamCommon => Some(rand.as_path()),"));
    assert!(source.contains(r#"const VIEW_HARNESS: [&str; 2] = ["oracles/engine/view_host.c", "oracles/engine/rand.c"];"#));
}

// spec VIEWDIFF-5.3: a monster within 1000 units of the start is in earshot; one at 1000 or
// farther, or any other entity, is not
#[test]
fn a_monster_in_earshot_is_found() {
    let text = |class: &str, origin: &str| {
        format!("{{\n\"classname\" \"{class}\"\n\"origin\" \"{origin}\"\n}}\n")
    };
    let start = [0.0, 0.0, 0.0];
    assert!(monster_near(&text("monster_ogre", "300 400 0"), start));
    assert!(!monster_near(&text("monster_ogre", "600 800 0"), start));
    assert!(!monster_near(&text("item_health", "10 0 0"), start));
    assert!(!monster_near(&text("monster_ogre", "nowhere"), start));
}

// spec VIEWDIFF-2.6: the view oracle is not built on Windows
#[test]
fn the_oracle_is_not_built_on_windows() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let source = std::fs::read_to_string(root.join("xtask/src/oracles.rs")).unwrap();
    assert!(source.contains("if !cfg!(windows) {\n        let view_objects = compile_view("));
}

// spec VIEWDIFF-5.5: the menu's and the console's shots are held to their own tolerances, the
// view's shots to the map's
#[test]
fn the_menu_and_console_have_their_own_tolerances() {
    let map = Tolerance {
        frame: 6.0,
        brightness: 0.15,
        sound: 0.35,
    };
    let quake = ViewGame::Quake;
    assert_eq!(quake.shot_tolerance("ahead", map), map);
    assert_eq!(quake.shot_tolerance("behind", map), map);
    assert_eq!(quake.shot_tolerance("menu", map), MENU_TOLERANCE);
    assert_eq!(quake.shot_tolerance("console", map), CONSOLE_TOLERANCE);
    // The widest measured on LibreQuake's maps fits; no menu or console at all does not.
    let measured = |difference, brightness| Frames {
        difference,
        brightness,
    };
    assert!(measured(28.54, 1.555).fits(MENU_TOLERANCE));
    assert!(measured(19.26, 0.747).fits(CONSOLE_TOLERANCE));
    assert!(!measured(40.0, 1.0).fits(MENU_TOLERANCE));
    assert!(!measured(10.0, 0.6).fits(CONSOLE_TOLERANCE));
}

// spec VIEWDIFF-6.1: the host plays the route at id's protocol 15, unless the run's
// --host-arg names a protocol, which is then the only one
#[test]
fn the_host_runs_at_protocol_15() {
    assert_eq!(HOST_PROTOCOL, ["--protocol", "15"]);
    assert_eq!(host_protocol(&[]), HOST_PROTOCOL);
    assert_eq!(host_protocol(&["--nozfix".to_owned()]), HOST_PROTOCOL);
    assert!(host_protocol(&["--protocol".to_owned(), "666".to_owned()]).is_empty());
    assert!(host_protocol(&["--protocol=999".to_owned()]).is_empty());
    assert!(host_protocol(&["-protocol".to_owned(), "666".to_owned()]).is_empty());
}

/// The Hexen II view oracle's harness.
fn hexen2_harness() -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::read_to_string(root.join("oracles/hexen2/view_host.c")).unwrap()
}

// spec VIEWDIFF-7.1: the host plays Hexen II by its definition and takes no protocol; the
// oracle's clock moves a frame at each frame and a millisecond at each read
#[test]
fn hexen2_runs_by_its_definition_on_a_reading_clock() {
    assert_eq!(ViewGame::Hexen2.host_words(&[]), ["--definition", "hexen2"]);
    assert_eq!(ViewGame::Quake.host_words(&[]), HOST_PROTOCOL);
    let c = hexen2_harness();
    for line in [
        "#define QS_FRAME (1.0 / 72.0)",
        "#define QS_READ_STEP 0.001",
        "double next = qs_read + QS_READ_STEP;",
        "qs_read = next > qs_time ? next : qs_time;",
    ] {
        assert!(c.contains(line), "{line}");
    }
}

// spec VIEWDIFF-7.2: at each place the oracle sets viewsize 130, no crosshair, weapon or
// notices
#[test]
fn hexen2_oracle_draws_the_whole_view() {
    let c = hexen2_harness();
    let place = c.find("place(v);").unwrap();
    for setting in [
        r#"Cvar_Set("viewsize", "130");"#,
        r#"Cvar_Set("crosshair", "0");"#,
        r#"Cvar_Set("r_drawviewmodel", "0");"#,
        r#"Cvar_Set("con_notifytime", "0");"#,
    ] {
        assert!(c[place..].contains(setting), "{setting}");
    }
    assert!(!c.contains(r#"Cvar_Set("viewsize", "120");"#));
}

// spec VIEWDIFF-1.5: Hexen II's oracle presses the queued keys at the next other line and at
// the end, answers a prompt from the keys still queued and fails on one left waiting, and its
// hud line draws the bar and the weapon; id's view oracle reads neither line
#[test]
fn hexen2_oracle_presses_the_scripts_keys() {
    let c = hexen2_harness();
    for line in [
        "if (mapped && strncmp(text, \"key \", 4))\n            press_keys();",
        "Sys_Error(\"a prompt waits for a key the script does not give\");",
        "press(qs_keys[qs_key_next++]);",
        r#"Cvar_Set("viewsize", "100");"#,
        r#"Cvar_Set("r_drawviewmodel", "1");"#,
    ] {
        assert!(c.contains(line), "{line}");
    }
    let end = c.rfind("fclose(script);").unwrap();
    assert!(
        c[end..].contains("press_keys();"),
        "the last keys are pressed"
    );
    let id = harness();
    assert!(!id.contains("\"key ") && !id.contains("\"hud\""));
}

// spec VIEWDIFF-7.8: Hexen II's menu and console are held to their own tolerances, the view's
// shots to the map's
#[test]
fn hexen2_menu_and_console_have_their_own_tolerances() {
    let map = Tolerance {
        frame: 6.0,
        brightness: 0.15,
        sound: 0.35,
    };
    let hexen2 = ViewGame::Hexen2;
    assert_eq!(hexen2.shot_tolerance("ahead", map), map);
    assert_eq!(hexen2.shot_tolerance("behind", map), map);
    assert_eq!(hexen2.shot_tolerance("menu", map), HEXEN2_MENU_TOLERANCE);
    assert_eq!(
        hexen2.shot_tolerance("console", map),
        HEXEN2_CONSOLE_TOLERANCE
    );
    assert_ne!(HEXEN2_MENU_TOLERANCE, MENU_TOLERANCE);
    assert_ne!(HEXEN2_CONSOLE_TOLERANCE, CONSOLE_TOLERANCE);
}

// spec VIEWDIFF-7.5: a Hexen II map with a rider anywhere has its sound not compared; Quake's
// has no riders, and a rider's path is not a rider
#[test]
fn a_hexen2_rider_rides_into_earshot() {
    let text =
        |class: &str| format!("{{\n\"classname\" \"{class}\"\n\"origin\" \"9000 0 0\"\n}}\n");
    for rider in [
        "rider_famine",
        "rider_death",
        "rider_pestilence",
        "rider_war",
    ] {
        assert!(ViewGame::Hexen2.rider_in(&text(rider)), "{rider}");
        assert!(!ViewGame::Quake.rider_in(&text(rider)), "{rider}");
    }
    assert!(!ViewGame::Hexen2.rider_in(&text("rider_path")));
    assert!(!ViewGame::Hexen2.rider_in("{\n\"target\" \"rider_war\"\n}\n"));
}

// spec VIEWDIFF-7.3: the host takes -basedir, -game, -rogue and -hipnotic as its own options and
// every other engine word, the mission pack's -portals among them, after `--`
#[test]
fn the_host_takes_other_engine_words_after_the_separator() {
    let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let split = HostWords::split(&words(&[
        "-basedir",
        "/games/h2",
        "-portals",
        "-game",
        "mod",
        "-rogue",
        "+skill",
        "2",
    ]));
    assert_eq!(
        split.options,
        words(&["-basedir", "/games/h2", "-game", "mod", "-rogue"])
    );
    assert_eq!(split.engine, words(&["-portals", "+skill", "2"]));
    assert_eq!(HostWords::split(&[]), HostWords::default());
    assert_eq!(
        HostWords::split(&words(&["-basedir"])).options,
        words(&["-basedir"])
    );
}
