// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_progs::{Game, GameProfile, Progs};

use super::CommandLine;
use crate::settings::registered_settings;
use crate::world::tests::{Running, ledge, player, player_progs, running_from};
use crate::world::{HostCommand, LoadOptions, RestartFrom};

/// Runs `text` on `run`'s console and gives back what it printed, a line each.
fn console(run: &mut Running, text: &str) -> Vec<String> {
    run.world.console(text);
    run.world.execute_console(&Progs::read(&run.progs).unwrap());
    printed(run)
}

/// What the console printed since the last call, a line each.
fn printed(run: &mut Running) -> Vec<String> {
    run.world
        .take_console_output()
        .iter()
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect()
}

/// The string commands the console sent the server, as text.
fn sent(run: &mut Running) -> Vec<String> {
    run.world
        .take_client_commands_sent()
        .iter()
        .map(|text| String::from_utf8_lossy(text).into_owned())
        .collect()
}

/// A connected player on the ledge, with `files` to exec.
fn with_files(files: Vec<(String, Vec<u8>)>) -> Running {
    let mut run = running_from(
        &ledge(),
        player_progs("", "", ""),
        "",
        files,
        LoadOptions {
            search_path: vec![
                "/q/id1".to_owned(),
                "/q/id1/pak0.pak (339 files)".to_owned(),
            ],
            ..LoadOptions::default()
        },
    );
    run.connect();
    run
}

fn connected() -> Running {
    player(&ledge(), "", "", "")
}

// spec PHYS-13.1: a line ends at a line feed or at a `;` outside quotes, counted from the
// start of the line; the first word is matched ASCII case-insensitively
#[test]
fn the_buffer_splits_at_line_feeds_and_unquoted_semicolons() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "echo \"a;b\" c; ECHO d\necho e"),
        ["a;b c ", "d ", "e "]
    );
    assert_eq!(console(&mut run, "echo \"x; echo y\n"), ["x; echo y "]);
    assert!(
        console(&mut run, ";;\n\n").is_empty(),
        "empty lines do nothing"
    );
    assert!(console(&mut run, "").is_empty());
}

// spec PHYS-13.12: wait leaves the rest of the buffer for the next frame
#[test]
fn wait_leaves_the_rest_for_the_next_frame() {
    let mut run = connected();
    assert_eq!(console(&mut run, "echo a; wait; echo b\n"), ["a "]);
    run.world.execute_console(&Progs::read(&run.progs).unwrap());
    assert_eq!(printed(&mut run), ["b "]);
}

// spec PHYS-13.12: an alias's text is each argument after the name and a space, then a line
// feed, run in the alias's place; a new alias goes first in the list, a name is redefined
// only by the same case, and a name of 32 bytes or more is refused
#[test]
fn aliases_run_their_text_in_place() {
    let mut run = connected();
    assert!(console(&mut run, "alias go \"echo one; echo two\" three\n").is_empty());
    assert_eq!(
        console(&mut run, "GO; echo after\n"),
        ["one ", "two three ", "after "]
    );
    console(&mut run, "alias stop\n");
    assert_eq!(
        console(&mut run, "alias\n"),
        [
            "Current alias commands:",
            "stop : ",
            "",
            "go : echo one; echo two three ",
            ""
        ]
    );
    console(&mut run, "alias go echo again\n");
    assert_eq!(console(&mut run, "go\n"), ["again "], "redefined in place");
    let long = "a".repeat(32);
    assert_eq!(
        console(&mut run, &format!("alias {long} echo x\n")),
        ["Alias name is too long"]
    );
    let fits = "a".repeat(31);
    assert!(console(&mut run, &format!("alias {fits} echo x\n")).is_empty());
}

// spec PHYS-13.12: exec puts a file's text before the rest of the buffer
#[test]
fn exec_runs_a_file_before_the_rest() {
    let mut run = with_files(vec![(
        "go.cfg".to_owned(),
        b"echo in; echo file\n".to_vec(),
    )]);
    assert_eq!(
        console(&mut run, "exec go.cfg; echo after\n"),
        ["execing go.cfg", "in ", "file ", "after "]
    );
    assert_eq!(
        console(&mut run, "exec none.cfg\n"),
        ["couldn't exec none.cfg"]
    );
    assert_eq!(
        console(&mut run, "exec\nexec a b\n"),
        [
            "exec <filename> : execute a script file",
            "exec <filename> : execute a script file"
        ]
    );
}

// spec PHYS-13.3: a word that is no command or alias prints or sets the setting of that
// exact name, else is unknown
#[test]
fn settings_print_and_set_by_exact_name() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "sv_gravity\n"),
        ["\"sv_gravity\" is \"800\""]
    );
    assert!(console(&mut run, "sv_gravity 100 more\n").is_empty());
    assert_eq!(
        console(&mut run, "sv_gravity\n"),
        ["\"sv_gravity\" is \"100\""]
    );
    assert_eq!(
        console(&mut run, "SV_GRAVITY\n"),
        ["Unknown command \"SV_GRAVITY\""]
    );
}

// spec PHYS-13.4: a command the client's console forwards goes to the server as its name, a
// space and the rest of the line, or a line feed; `cmd` sends only the rest
#[test]
fn forwarded_commands_go_to_the_server() {
    let mut run = connected();
    assert!(console(&mut run, "god; give s 5; cmd say \"hi there\"\n").is_empty());
    assert_eq!(sent(&mut run), ["god \n", "give s 5", "say \"hi there\""]);
    for name in [
        "notarget", "fly", "noclip", "kill", "pause", "say", "say_team", "tell", "ping",
    ] {
        console(&mut run, &format!("{name}\n"));
        assert_eq!(sent(&mut run), [format!("{name} \n")], "{name}");
    }
}

// spec PHYS-13.4: with no connection a forwarded command prints that it cannot run
#[test]
fn forwarded_commands_need_a_connection() {
    let mut run = running_from(&ledge(), player_progs("", "", ""), "", Vec::new(), {
        LoadOptions::default()
    });
    assert_eq!(console(&mut run, "god\n"), ["Can't \"god\", not connected"]);
    assert_eq!(
        console(&mut run, "cmd x\n"),
        ["Can't \"cmd\", not connected"]
    );
    assert!(console(&mut run, "name bob; color 3\n").is_empty());
    assert!(sent(&mut run).is_empty(), "name and color only set");
    assert_eq!(console(&mut run, "name\n"), ["\"name\" is \"bob\""]);
}

// spec PHYS-13.4: name prints _cl_name, or sets it to the one argument or the rest of the
// line cut to 15 bytes, and forwards it unless it is unchanged
#[test]
fn name_sets_and_forwards_the_players_name() {
    let mut run = connected();
    assert_eq!(console(&mut run, "name\n"), ["\"name\" is \"player\""]);
    console(&mut run, "name player\n");
    assert!(sent(&mut run).is_empty(), "unchanged");
    console(&mut run, "name abcdefghijklmnopqrs\n");
    assert_eq!(
        sent(&mut run),
        ["name abcdefghijklmnopqrs"],
        "one word goes whole"
    );
    assert_eq!(
        console(&mut run, "name\n"),
        ["\"name\" is \"abcdefghijklmno\""]
    );
    console(&mut run, "name the long player name\n");
    assert_eq!(sent(&mut run), ["name the long player"], "the rest is cut");
}

// spec PHYS-13.4: color takes one colour for both or a top and a bottom, each its low four
// bits and at most 13, and sets _cl_color to top * 16 + bottom
#[test]
fn color_sets_both_colours() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "color\n"),
        ["\"color\" is \"0 0\"", "color <0-13> [0-13]"]
    );
    console(&mut run, "color 14\n");
    assert_eq!(sent(&mut run), ["color 14"]);
    assert_eq!(console(&mut run, "color\n")[0], "\"color\" is \"13 13\"");
    console(&mut run, "color 1 18 9\n");
    assert_eq!(console(&mut run, "color\n")[0], "\"color\" is \"1 2\"");
    console(&mut run, "color x -1\n");
    assert_eq!(console(&mut run, "color\n")[0], "\"color\" is \"0 13\"");
    assert_eq!(
        run.world.server.builtins.engine().cvars.text("_cl_color"),
        Some("13.000000")
    );
}

// spec PHYS-13.10: status, version and the signon commands print what id's host prints from
// the server's console
#[test]
fn status_and_version_print_the_host() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "status\n"),
        [
            "host:    UNNAMED",
            "version: 1.09",
            "map:     test",
            "players: 1 active (1 max)",
            "",
            "#1  player              0   0:00:00",
            "   LOCAL"
        ]
    );
    let version = console(&mut run, "version\n");
    assert_eq!(version[0], "Version 1.09");
    assert!(version[1].starts_with("Exe: QuakeC Studio "));
    assert_eq!(
        console(&mut run, "prespawn; Spawn; begin\n"),
        [
            "prespawn is not valid from the console",
            "spawn is not valid from the console",
            "begin is not valid from the console"
        ]
    );
    assert!(console(&mut run, "stuffcmds\n").is_empty());
    assert_eq!(
        console(&mut run, "stuffcmds now\n"),
        ["stuffcmds : execute command line parameters"]
    );
}

/// A command line of `words`.
fn command_line(words: &[&str]) -> CommandLine {
    CommandLine::new(words.iter().map(|word| (*word).to_owned()).collect())
}

// spec PHYS-13.13: id's stuffcmds joins the words with spaces and makes a line of each `+` to
// the next `+` or `-` character, so a `-` in an argument ends the command
#[test]
fn id_stuffcmds_cuts_the_joined_text_at_plus_and_minus() {
    let text =
        |words: &[&str]| String::from_utf8(command_line(words).commands(Game::Quake)).unwrap();
    assert_eq!(
        text(&["-basedir", "/q", "+map", "e1m1", "+skill", "2", "-listen"]),
        "map e1m1 \nskill 2 \n"
    );
    assert_eq!(text(&["+map", "e1m1-x", "+god"]), "map e1m1\ngod\n");
    assert_eq!(text(&["+"]), "\n", "a + at the end is an empty line");
    assert_eq!(text(&["-nosound"]), "");
    assert_eq!(text(&[]), "");
    assert_eq!(
        command_line(&["+god"]).commands(Game::QuakeWorld),
        command_line(&["+god"]).commands(Game::Quake),
        "QuakeWorld's is id's"
    );
}

// spec H2-26.7: uHexen2's stuffcmds takes a word starting with `+` and the words after it up
// to one starting with `+` or `-`, a `-` inside a word kept, each command after the first
// following a space
#[test]
fn hexen2_stuffcmds_reads_whole_words() {
    let text =
        |words: &[&str]| String::from_utf8(command_line(words).commands(Game::Hexen2)).unwrap();
    assert_eq!(
        text(&[
            "-portals",
            "+_cl_playerclass",
            "1",
            "+map",
            "e1m1-x",
            "-nosound"
        ]),
        "_cl_playerclass 1\n map e1m1-x\n"
    );
    assert_eq!(text(&["+god", "+notarget"]), "god\n notarget\n");
    assert_eq!(
        text(&["x", "+god"]),
        "god\n",
        "words before a command are skipped"
    );
    assert_eq!(text(&["-portals"]), "");
}

// spec PHYS-13.13: stuffcmds puts the command line's commands before the rest of the buffer
#[test]
fn stuffcmds_runs_the_command_line_first() {
    let mut run = running_from(
        &ledge(),
        player_progs("", "", ""),
        "",
        Vec::new(),
        LoadOptions {
            command_line: command_line(&["-nosound", "+echo", "one", "+echo", "two"]),
            ..LoadOptions::default()
        },
    );
    run.connect();
    assert_eq!(
        console(&mut run, "stuffcmds; echo after\n"),
        ["one ", "two ", "after "]
    );
}

// spec PHYS-13.6: a command the host carries out stops the buffer until it has, and the rest
// runs after
#[test]
fn host_commands_wait_for_the_host() {
    let mut run = connected();
    let host = |run: &mut Running, text: &str| {
        let out = console(run, text);
        (run.world.take_host_command(), out)
    };
    assert_eq!(
        host(&mut run, "map e1m1 x; echo later\n"),
        (Some(HostCommand::Map("e1m1".to_owned())), Vec::new())
    );
    run.world.execute_console(&Progs::read(&run.progs).unwrap());
    assert_eq!(printed(&mut run), ["later "], "the rest runs after");
    assert_eq!(host(&mut run, "map\n"), (None, Vec::new()));
    assert_eq!(
        host(&mut run, "changelevel e1m2\n").0,
        Some(HostCommand::Changelevel {
            map: "e1m2".to_owned(),
            spot: None
        })
    );
    assert_eq!(
        host(&mut run, "changelevel a b\n"),
        (
            None,
            vec!["changelevel <levelname> : continue game on a new level".to_owned()]
        )
    );
    assert_eq!(
        host(&mut run, "restart\n").0,
        Some(HostCommand::Restart(RestartFrom::Map))
    );
    assert_eq!(
        host(&mut run, "save s1\n").0,
        Some(HostCommand::Save("s1".to_owned()))
    );
    assert_eq!(
        host(&mut run, "save ../s1\n"),
        (None, vec!["Relative pathnames are not allowed.".to_owned()])
    );
    assert_eq!(
        host(&mut run, "save\n").1,
        ["save <savename> : save a game"]
    );
    assert_eq!(
        host(&mut run, "load s1\n").0,
        Some(HostCommand::Load("s1".to_owned()))
    );
    assert_eq!(
        host(&mut run, "load a b\n").1,
        ["load <savename> : load a game"]
    );
    assert_eq!(host(&mut run, "quit\n").0, Some(HostCommand::Quit));
}

// spec PHYS-13.7: edict prints an edict's fields that are not all zero, each name padded to
// 15 and its value as PR_ValueString prints it; a number past the last edict, or below 0, is
// bad
#[test]
fn edict_prints_the_fields_that_are_set() {
    let mut run = connected();
    let lines = console(&mut run, "edict 1\n");
    assert_eq!(&lines[..2], ["", "EDICT 1:"]);
    assert!(
        lines.contains(&"health         100.0".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"view_ofs       '  0.0   0.0  22.0'".to_owned()));
    assert!(
        lines.iter().all(|l| !l.starts_with("view_ofs_")),
        "no _x, _y, _z"
    );
    assert!(
        lines.contains(&"netname        player".to_owned()),
        "a string"
    );
    assert!(
        lines.contains(&"movetype         3.0".to_owned()),
        "a float"
    );
    assert_eq!(console(&mut run, "edict 999\n"), ["Bad edict number"]);
    assert_eq!(console(&mut run, "edict -1\n"), ["Bad edict number"]);
    let mut run = player(
        &ledge(),
        "self.goalentity = self; self.think = PlayerPreThink;",
        "",
        "void() PlayerPreThink;\n",
    );
    let lines = console(&mut run, "edict 1\n");
    assert!(
        lines.contains(&"goalentity     entity 1".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"think          PlayerPreThink()".to_owned()));
    let world = console(&mut run, "edict\n");
    assert_eq!(world[1], "EDICT 0:", "no number is edict 0");
    let all = console(&mut run, "edicts\n");
    assert_eq!(all[0], format!("{} entities", run.world.num_edicts()));
}

// spec PHYS-13.7: edictcount counts the edicts in use, with a model, solid and MOVETYPE_STEP
#[test]
fn edictcount_counts_the_edicts() {
    let mut run = connected();
    let lines = console(&mut run, "edictcount\n");
    assert_eq!(lines[0], format!("num_edicts:{:3}", run.world.num_edicts()));
    assert_eq!(lines[1], "active    :  2");
    assert_eq!(
        lines[3], "touch     :  2",
        "the world and the player are solid"
    );
    assert_eq!(lines[4], "step      :  0");
}

// spec PHYS-13.7: profile prints the ten functions that ran the most statements, most first,
// then clears every count
#[test]
fn profile_prints_the_busiest_functions_once() {
    let mut run = connected();
    run.frames(3, 0.1).unwrap();
    let lines = console(&mut run, "profile\n");
    assert!(!lines.is_empty() && lines.len() <= 10, "{lines:?}");
    let counts: Vec<u64> = lines
        .iter()
        .map(|l| l.get(..7).unwrap().trim().parse().unwrap())
        .collect();
    assert!(counts.windows(2).all(|w| w[0] >= w[1]), "most first");
    assert!(
        lines.iter().any(|l| l.ends_with(" PlayerPreThink")),
        "{lines:?}"
    );
    assert!(console(&mut run, "profile\n").is_empty(), "cleared");
}

// spec PHYS-13.7: path prints the search path the host gave
#[test]
fn path_prints_the_search_path() {
    let mut run = with_files(Vec::new());
    assert_eq!(
        console(&mut run, "path\n"),
        [
            "Current search path:",
            "/q/id1",
            "/q/id1/pak0.pak (339 files)"
        ]
    );
}

// spec PHYS-13.11: where the preview host's console differs from id's on purpose: the Exe line,
// a negative edict, map with no name, and the remote-server commands
#[test]
fn the_deliberate_differences_from_ids_host() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "version\n")[1],
        format!("Exe: QuakeC Studio {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(console(&mut run, "edict -1\n"), ["Bad edict number"]);
    assert!(console(&mut run, "map\n").is_empty());
    assert_eq!(run.world.take_host_command(), None);
    for name in [
        "connect",
        "reconnect",
        "changelevel2",
        "please",
        "viewmodel",
        "viewframe",
        "viewnext",
        "viewprev",
        "mcache",
    ] {
        assert_eq!(
            console(&mut run, &format!("{name}\n")),
            [format!("Unknown command \"{name}\"")]
        );
    }
}

// spec PHYS-13.6: while a host command waits for the host, the buffer does not run, so a
// second one cannot replace it and nothing after it runs on the old level
#[test]
fn a_waiting_host_command_holds_the_buffer() {
    let mut run = connected();
    assert!(console(&mut run, "save s1; quit; echo after\n").is_empty());
    assert!(console(&mut run, "").is_empty(), "still waiting");
    assert_eq!(
        run.world.take_host_command(),
        Some(HostCommand::Save("s1".to_owned()))
    );
    assert!(console(&mut run, "").is_empty());
    assert_eq!(run.world.take_host_command(), Some(HostCommand::Quit));
    assert_eq!(console(&mut run, ""), ["after "]);
}

// spec PHYS-13.6: a frame that stops at a host command runs no server frame and gives back
// its random draw, as id draws once for the command and the frame after it
#[test]
fn a_frame_stopped_for_the_host_keeps_the_random_source() {
    let mut run = connected();
    let before = run.world.server.builtins.engine().rng;
    let time = run.world.time();
    run.world.console("save s1\n");
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.server.builtins.engine().rng, before);
    assert!(
        (run.world.time() - time).abs() < f64::EPSILON,
        "no server frame ran"
    );
    assert!(run.world.take_host_command().is_some());
    run.frames(1, 0.1).unwrap();
    assert_ne!(
        run.world.server.builtins.engine().rng,
        before,
        "the next frame draws"
    );
}

// spec CON-4.3: a command is completed first, then a setting, the first by name; an empty or
// unknown prefix completes nothing
#[test]
fn the_console_completes_commands_then_settings() {
    let run = connected();
    assert_eq!(run.world.complete("noc").as_deref(), Some("noclip"));
    assert_eq!(run.world.complete("edict").as_deref(), Some("edict"));
    assert_eq!(run.world.complete("sv_g").as_deref(), Some("sv_gravity"));
    assert_eq!(run.world.complete("s").as_deref(), Some("save"));
    assert_eq!(run.world.complete(""), None);
    assert_eq!(run.world.complete("zz"), None);
}

// spec CON-4.3: the names the console takes are its commands by name, then its settings by
// name, each setting with the default it is declared with
#[test]
fn the_console_lists_its_commands_then_its_settings() {
    let names = super::ConsoleName::of(GameProfile::own(Game::Quake));
    let commands: Vec<&str> = names
        .iter()
        .take_while(|name| matches!(name, super::ConsoleName::Command(_)))
        .map(super::ConsoleName::name)
        .collect();
    let mut sorted = commands.clone();
    sorted.sort_unstable();
    assert_eq!(commands, sorted);
    assert!(commands.contains(&"noclip") && commands.contains(&"map"));
    let (_, settings) = names.split_at(commands.len());
    assert!(
        settings
            .iter()
            .all(|name| matches!(name, super::ConsoleName::Setting { .. }))
    );
    assert!(settings.contains(&super::ConsoleName::Setting {
        name: "sv_gravity",
        default: "800",
    }));
    let names: Vec<&str> = settings.iter().map(super::ConsoleName::name).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
}

// spec H2-25.15: Hexen II's viewsize is 110, its own default standing over Quake's 100 in the
// settings the host registers and the console lists
#[test]
fn hexen2s_own_viewsize_stands_over_quakes() {
    let viewsize = |game| {
        registered_settings(GameProfile::own(game))
            .find(|(name, _)| *name == "viewsize")
            .map(|&(_, default)| default)
    };
    assert_eq!(viewsize(Game::Hexen2), Some("110"));
    assert_eq!(viewsize(Game::Quake), Some("100"));
    let listed = super::ConsoleName::of(GameProfile::own(Game::Hexen2));
    let defaults: Vec<_> = listed
        .iter()
        .filter(|name| name.name() == "viewsize")
        .collect();
    assert_eq!(
        defaults,
        [&super::ConsoleName::Setting {
            name: "viewsize",
            default: "110",
        }]
    );
}

// spec CON-6.5: the client's commands go to the client in order, with nothing printed and the
// server's commands of the line run; help is one of them
#[test]
fn the_clients_commands_go_to_the_client() {
    use crate::world::ClientCommand;
    let mut run = connected();
    assert_eq!(
        console(&mut run, "help; echo a; TOGGLEMENU; clear\n"),
        ["a "]
    );
    assert_eq!(
        run.world.take_client_commands(),
        [
            ClientCommand::Help,
            ClientCommand::ToggleMenu,
            ClientCommand::Clear
        ]
    );
    assert!(run.world.take_client_commands().is_empty(), "taken once");
    assert!(console(&mut run, "menu_keys; disconnect\n").is_empty());
    assert_eq!(
        run.world.take_client_commands(),
        [ClientCommand::MenuKeys, ClientCommand::Disconnect]
    );
    // CLIENT-10.3, CLIENT-10.5, CLIENT-10.8, CLIENT-10.9: the demo commands, with their words.
    let words = |line: &str| -> Vec<Vec<u8>> {
        line.split(' ')
            .map(|word| word.as_bytes().to_vec())
            .collect()
    };
    for (line, command) in [
        (
            "record run e1m1 2",
            ClientCommand::Record(words("record run e1m1 2")),
        ),
        ("stop", ClientCommand::StopDemo),
        (
            "playdemo run",
            ClientCommand::PlayDemo(words("playdemo run")),
        ),
        (
            "timedemo run",
            ClientCommand::TimeDemo(words("timedemo run")),
        ),
        // CLIENT-10.11 to CLIENT-10.13: the demo loop's.
        (
            "startdemos a b",
            ClientCommand::StartDemos(words("startdemos a b")),
        ),
        ("demos", ClientCommand::DemoLoop),
        ("stopdemo", ClientCommand::StopPlayback),
    ] {
        assert!(console(&mut run, &format!("{line}\n")).is_empty());
        assert_eq!(run.world.take_client_commands(), [command], "{line}");
    }
    // CLIENT-10.10: what the console forwarded to the server can be taken from it unread.
    assert!(console(&mut run, "god\n").is_empty());
    run.world.client_command(crate::ClientId::FIRST, "fly");
    let sent = run.world.take_client_commands_sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].starts_with(b"god") && sent[1] == b"fly");
    assert!(run.world.take_client_commands_sent().is_empty());
    for (name, command) in ClientCommand::ALL {
        assert!(console(&mut run, &format!("{name}\n")).is_empty());
        assert_eq!(run.world.take_client_commands(), [command], "{name}");
    }
    assert_eq!(
        run.world.complete("menu_s").as_deref(),
        Some("menu_save"),
        "the first by name"
    );
    assert_eq!(
        console(&mut run, "menu_setup\n"),
        ["Unknown command \"menu_setup\""]
    );
}

// spec CON-6.2: cmdlist prints every command in strcmp order and the count; with a prefix only
// the names starting with it, case-sensitively
#[test]
fn cmdlist_lists_the_commands() {
    let mut run = connected();
    let all = console(&mut run, "cmdlist\n");
    let names: Vec<&str> = all[..all.len() - 1]
        .iter()
        .map(|l| l.trim_start())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    assert!(all[0].starts_with("   "));
    assert!(names.contains(&"help") && names.contains(&"cmdlist") && names.contains(&"map"));
    assert_eq!(all.last().unwrap(), &format!("{} commands", names.len()));
    assert_eq!(
        console(&mut run, "cmdlist ch\n"),
        ["   changelevel", "1 commands beginning with \"ch\""]
    );
    assert_eq!(
        console(&mut run, "cmdlist CH\n"),
        ["0 commands beginning with \"CH\""]
    );
}

// spec CON-7.1: the client's settings are in the one table, with id's defaults, read and set by
// the console and by the host
#[test]
fn the_clients_settings_have_ids_defaults() {
    let mut run = connected();
    for (name, value) in [
        ("cl_upspeed", 200.0),
        ("cl_forwardspeed", 200.0),
        ("cl_backspeed", 200.0),
        ("cl_sidespeed", 350.0),
        ("cl_movespeedkey", 2.0),
        ("lookspring", 0.0),
        ("lookstrafe", 0.0),
        ("sensitivity", 3.0),
        ("m_pitch", 0.022),
        ("m_yaw", 0.022),
        ("viewsize", 100.0),
        ("gamma", 1.0),
        ("bgmvolume", 1.0),
        ("volume", 0.7),
    ] {
        assert_eq!(run.world.setting(name), Some(value), "{name}");
    }
    assert_eq!(console(&mut run, "viewsize\n"), ["\"viewsize\" is \"100\""]);
    assert!(console(&mut run, "viewsize 110\n").is_empty());
    assert_eq!(run.world.setting("viewsize"), Some(110.0));
    let progs_bytes = run.progs.clone();
    let progs = Progs::read(&progs_bytes).unwrap();
    assert!(run.world.set_setting(&progs, "volume", 0.8).unwrap());
    assert_eq!(
        console(&mut run, "volume\n"),
        ["\"volume\" is \"0.800000\""]
    );
    assert!(
        !run.world
            .set_setting(&progs, "no_such_setting", 1.0)
            .unwrap()
    );
    assert_eq!(run.world.setting("no_such_setting"), None);
    assert_eq!(run.world.complete("sensi").as_deref(), Some("sensitivity"));
}

// spec INPUT-4.1: Cvar_WriteVariables writes the archived settings with their text, and only them
#[test]
fn the_archived_settings_are_written() {
    let mut run = connected();
    console(&mut run, "volume 0.5; cl_upspeed 999\n");
    let text = run.world.archived_settings();
    assert!(
        text.starts_with("_cl_name \"player\"\n_cl_color \"0\"\n"),
        "{text}"
    );
    assert!(text.contains("\nvolume \"0.5\"\n"), "{text}");
    assert!(!text.contains("cl_upspeed"), "not archived");
    assert!(text.contains("\ncrosshair \"0\"\n"), "{text}");
    assert_eq!(text.lines().count(), 42);
}

// spec PHYS-12.4: the settings PR_Init registers for the progs exist at "0" in Quake and Hexen II
// and not in QuakeWorld, and the configuration keeps the saved ones a progs sets
#[test]
fn the_progs_own_settings_are_registered() {
    const KEPT: [&str; 5] = ["savedgamecfg", "saved1", "saved2", "saved3", "saved4"];
    const DROPPED: [&str; 6] = [
        "nomonsters",
        "gamecfg",
        "scratch1",
        "scratch2",
        "scratch3",
        "scratch4",
    ];
    let default = |game, name: &str| {
        registered_settings(GameProfile::own(game))
            .find(|(n, _)| *n == name)
            .map(|(_, default)| *default)
    };
    for name in KEPT.into_iter().chain(DROPPED) {
        assert_eq!(default(Game::Quake, name), Some("0"), "{name}");
        assert_eq!(default(Game::Hexen2, name), Some("0"), "{name}");
        assert_eq!(default(Game::QuakeWorld, name), None, "{name}");
    }
    let mut run = connected();
    for name in KEPT.into_iter().chain(DROPPED) {
        console(&mut run, &format!("{name} 7\n"));
    }
    let text = run.world.archived_settings();
    for name in KEPT {
        assert!(text.contains(&format!("\n{name} \"7\"\n")), "{text}");
    }
    for name in DROPPED {
        assert_eq!(run.world.setting(name), Some(7.0), "{name}");
        assert!(!text.contains(&format!("\n{name} ")), "{text}");
    }
}

// spec CON-7.6: the later engines' settings exist with their defaults, Ironwail's two
// archived ones written after id's, r_litwater not
#[test]
fn the_later_engines_settings_are_registered() {
    let mut run = connected();
    for (name, value) in [
        ("r_lerplightstyles", 1.0),
        ("gl_zfix", 1.0),
        ("r_litwater", 1.0),
    ] {
        assert_eq!(run.world.setting(name), Some(value), "{name}");
    }
    console(&mut run, "gl_zfix 0; r_litwater 0\n");
    let text = run.world.archived_settings();
    assert!(
        text.contains("\nr_lerplightstyles \"1\"\ngl_zfix \"0\"\nscr_menuscale"),
        "{text}"
    );
    assert!(!text.contains("r_litwater"));
    assert_eq!(run.world.complete("gl_z").as_deref(), Some("gl_zfix"));
}

// spec REND-13.10: QuakeSpasm's screen settings exist with its defaults, the ones it declares
// CVAR_ARCHIVE written in its order, scr_showfps and scr_clock not
#[test]
fn quakespasms_screen_settings_are_registered() {
    let mut run = connected();
    for (name, value) in [
        ("scr_menuscale", 1.0),
        ("scr_sbarscale", 1.0),
        ("scr_sbaralpha", 0.75),
        ("scr_conwidth", 0.0),
        ("scr_conscale", 1.0),
        ("scr_crosshairscale", 1.0),
        ("scr_showfps", 0.0),
        ("scr_clock", 0.0),
        ("scr_conalpha", 0.5),
        ("fov_adapt", 1.0),
        ("cl_gun_fovscale", 1.0),
        ("devstats", 0.0),
    ] {
        assert_eq!(run.world.setting(name), Some(value), "{name}");
    }
    console(&mut run, "scr_sbaralpha 1; scr_clock 1\n");
    let text = run.world.archived_settings();
    assert!(
        text.ends_with(
            "scr_menuscale \"1\"\nscr_sbarscale \"1\"\nscr_sbaralpha \"1\"\n\
             scr_conwidth \"0\"\nscr_conscale \"1\"\nscr_crosshairscale \"1\"\n\
             scr_conalpha \"0.5\"\nfov_adapt \"1\"\ncl_gun_fovscale \"1\"\nhost_maxfps \"72\"\ncontrast \"1\"\n\
             gl_fullbrights \"1\"\ngl_overbright \"1\"\ngl_overbright_models \"1\"\n\
             gl_texturemode \"GL_LINEAR_MIPMAP_LINEAR\"\ngl_texture_anisotropy \"1\"\n\
             external_ents \"1\"\nexternal_textures \"1\"\nexternal_vis \"1\"\n"
        ),
        "{text}"
    );
    assert!(!text.contains("scr_clock") && !text.contains("scr_showfps"));
}

// spec CLIENT-11.2: QuakeSpasm's host_maxfps, 72 and archived, and host_timescale, 0 and not
#[test]
fn quakespasms_clock_settings_are_registered() {
    let mut run = connected();
    assert_eq!(run.world.setting("host_maxfps"), Some(72.0));
    assert_eq!(run.world.setting("host_timescale"), Some(0.0));
    console(&mut run, "host_timescale 0.5\n");
    let text = run.world.archived_settings();
    assert!(text.contains("host_maxfps \"72\"\n"), "{text}");
    assert!(!text.contains("host_timescale"), "{text}");
}

// spec REND-13.14: QuakeSpasm's contrast is a setting, 1 by default and archived
#[test]
fn the_contrast_setting_is_registered() {
    let mut run = connected();
    assert_eq!(run.world.setting("contrast"), Some(1.0));
    console(&mut run, "contrast 1.5\n");
    assert!(run.world.archived_settings().contains("contrast \"1.5\"\n"));
}

// spec REND-13.15: QuakeSpasm's gl_fullbrights, gl_overbright and gl_overbright_models are
// settings, 1 by default and archived
// spec REND-13.16: gl_texturemode is GL_LINEAR_MIPMAP_LINEAR by default and archived
// spec REND-13.17: gl_texture_anisotropy is 1 by default and archived
#[test]
fn quakespasms_surface_settings_are_registered() {
    let mut run = connected();
    for name in [
        "gl_fullbrights",
        "gl_overbright",
        "gl_overbright_models",
        "gl_texture_anisotropy",
    ] {
        assert_eq!(run.world.setting(name), Some(1.0), "{name}");
    }
    assert_eq!(
        run.world.setting_text("gl_texturemode"),
        Some("GL_LINEAR_MIPMAP_LINEAR")
    );
    assert_eq!(run.world.setting_text("no_such_setting"), None);
    console(&mut run, "gl_texturemode gl_nearest; gl_overbright 0\n");
    assert_eq!(run.world.setting_text("gl_texturemode"), Some("gl_nearest"));
    let text = run.world.archived_settings();
    assert!(text.contains("gl_texturemode \"gl_nearest\"\n"), "{text}");
    assert!(text.contains("gl_overbright \"0\"\n"), "{text}");
}

// spec RRE-5.1: scr_usekfont is a setting, 0 by default, set as the rerelease's quake.rc
// sets it and never written to a configuration
#[test]
fn the_font_setting_is_registered_and_not_archived() {
    let mut run = connected();
    assert_eq!(run.world.setting("scr_usekfont"), Some(0.0));
    console(
        &mut run,
        "// opt into unicode font rendering\nscr_usekfont 1\n",
    );
    assert_eq!(run.world.setting("scr_usekfont"), Some(1.0));
    assert!(!run.world.archived_settings().contains("scr_usekfont"));
    assert_eq!(run.world.complete("scr_u").as_deref(), Some("scr_usekfont"));
}

// spec VIEW-6.2: Quake registers every view setting, `lcd_yaw` and the eye's offsets among
// them, with id's defaults, and not QuakeWorld's own; the view's commands are the client's
#[test]
fn quakes_view_settings_are_registered() {
    let run = connected();
    for (name, value) in [
        ("fov", 90.0),
        ("v_idlescale", 0.0),
        ("v_iyaw_cycle", 2.0),
        ("cl_bob", 0.02),
        ("crosshair", 0.0),
        ("gl_cshiftpercent", 100.0),
        ("lcd_yaw", 0.0),
        ("scr_ofsx", 0.0),
        ("scr_ofsz", 0.0),
    ] {
        assert_eq!(run.world.setting(name), Some(value), "{name}");
    }
    for name in ["v_contentblend", "crosshaircolor"] {
        assert_eq!(run.world.setting(name), None, "{name}");
    }
}

// spec QW-16.1: Quake has no cl_sbar or cl_hudswap, and QW-16.8: no +showteamscores
// spec QW-17.1: nor r_netgraph
// spec QW-18.1: nor scr_allowsnap, nextul or stopul
#[test]
fn quake_has_none_of_quakeworlds_bar() {
    let mut run = connected();
    for name in ["cl_sbar", "cl_hudswap", "r_netgraph", "scr_allowsnap"] {
        assert_eq!(run.world.setting(name), None, "{name}");
    }
    // QW-18.1: nor its upload's commands.
    assert_eq!(
        console(&mut run, "nextul\n"),
        ["Unknown command \"nextul\""]
    );
    assert_eq!(
        console(&mut run, "+showteamscores\n"),
        ["Unknown command \"+showteamscores\""]
    );
    assert!(run.world.take_client_commands().is_empty());
}

// spec VIEW-6.5: `sizeup` and `sizedown` set `viewsize` 10 up or down with `Cvar_SetValue`,
// past the bounds the client keeps it to, and the value written as `%f` writes it
#[test]
fn sizeup_and_sizedown_step_the_view_size() {
    let mut run = connected();
    console(&mut run, "sizeup\n");
    assert_eq!(run.world.setting("viewsize"), Some(110.0));
    console(&mut run, "sizeup\nsizeup\n");
    assert_eq!(run.world.setting("viewsize"), Some(130.0));
    console(&mut run, "sizedown\n");
    assert_eq!(run.world.setting("viewsize"), Some(120.0));
    let printed = console(&mut run, "viewsize\n");
    assert_eq!(printed, ["\"viewsize\" is \"120.000000\""]);
}

// spec VIEW-7.1: Quake registers `screen.c`'s and `console.c`'s settings with id's defaults,
// and not QuakeWorld's `show_fps`
#[test]
fn quakes_screen_settings_are_registered() {
    let run = connected();
    for (name, value) in [
        ("scr_conspeed", 300.0),
        ("scr_centertime", 2.0),
        ("scr_printspeed", 8.0),
        ("con_notifytime", 3.0),
        ("showram", 1.0),
        ("showturtle", 0.0),
        ("showpause", 1.0),
    ] {
        assert_eq!(run.world.setting(name), Some(value), "{name}");
    }
    assert_eq!(run.world.setting("show_fps"), None);
}

// spec H2-17.7: `+crouch` is Hexen II's, not Quake's
#[test]
fn quake_has_no_crouch() {
    let mut run = connected();
    assert_eq!(
        console(&mut run, "+crouch\n"),
        ["Unknown command \"+crouch\""]
    );
    assert!(run.world.take_client_commands().is_empty());
    assert_eq!(run.world.complete("+crou"), None);
}

// spec REND-10.6: `fog` is the client's, QuakeSpasm's `Fog_FogCommand_f`, taking its words to
// the renderer: a mod's stuffed `fog` is never an unknown command
#[test]
fn fog_is_the_clients_command() {
    use crate::world::ClientCommand;

    let mut run = connected();
    assert!(console(&mut run, "fog 0.1 0.5 0.2 0.2\n").is_empty());
    assert_eq!(
        run.world.take_client_commands(),
        [ClientCommand::Fog(
            ["fog", "0.1", "0.5", "0.2", "0.2"]
                .map(|word| word.as_bytes().to_vec())
                .to_vec()
        )]
    );
    assert!(console(&mut run, "fog\n").is_empty());
    assert_eq!(
        run.world.take_client_commands(),
        [ClientCommand::Fog(vec![b"fog".to_vec()])]
    );
}

// spec BUILTIN-11.3: dprint's joined text is on the console with `developer` set, and nothing
// is without it
#[test]
fn dprint_prints_only_for_a_developer() {
    let source = "void(string a, string b) dprint = #25;\n\
        void() StartFrame = { dprint(\"two\", \" parts\\n\"); };\n";
    let mut run = player(&ledge(), "setorigin(self, '0 0 24');", "", source);
    run.connect();
    printed(&mut run);
    run.frames(1, 0.1).unwrap();
    assert!(printed(&mut run).is_empty());
    console(&mut run, "developer 1\n");
    run.frames(1, 0.1).unwrap();
    assert_eq!(printed(&mut run), ["two parts"]);
}

// spec PHYS-8.7: a developer is told of a player that was stuck, and of one that still is
#[test]
fn a_developer_is_told_of_a_stuck_player() {
    let told = |at: &str, old: &str| {
        let put = format!("setorigin(self, '{at}'); self.oldorigin = '{old}';");
        let mut run = player(&ledge(), &put, "", "");
        run.connect();
        console(&mut run, "developer 1\n");
        run.frames(1, 0.01).unwrap();
        printed(&mut run)
    };
    assert!(told("50 0 24", "0 0 0").is_empty());
    assert_eq!(told("50 0 20", "60 5 40"), ["Unstuck."]);
    assert_eq!(told("50 0 20", "0 0 0"), ["Unstuck."]);
    assert_eq!(told("50 0 -100", "0 0 0"), ["player is stuck."]);
}
