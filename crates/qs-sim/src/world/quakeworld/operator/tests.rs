// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{
    REPLY_FRAMES, checked_models, first, frames, quake_world_progs, quake_world_progs_with, second,
    settled, settled_with, sign_on,
};
use crate::World;
use crate::clients::ClientId;
use crate::protocol::quakeworld::SVC_SERVERINFO;
use crate::world::{BotSkill, LoadOptions, Team};
use std::rc::Rc;

/// The lines `text` prints run on the host's console, each without its line feed.
fn run(world: &mut World, progs: &Progs<'_>, text: &str) -> Vec<String> {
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

/// The value of `key` in `table`.
fn info(world: &mut World, table: InfoTable, key: &[u8]) -> String {
    let value = world.info_op(|info, _| info.value_for_key(table, key).text().to_vec());
    String::from_utf8(value).unwrap()
}

/// Client `id`'s userinfo value of `key`.
fn userinfo(world: &mut World, id: ClientId, key: &str) -> String {
    info(world, InfoTable::User(id.info_slot()), key.as_bytes())
}

/// A settled QuakeWorld world under the base directory `/q`.
fn under_q(progs: &Progs<'_>) -> World {
    let options = LoadOptions {
        basedir: "/q".to_owned(),
        ..LoadOptions::default()
    };
    settled_with(progs, 2, checked_models(), options)
}

// spec QW-15.3: `gamedir` prints `com_gamedir`, refuses a path and more than one argument, and
// sets the game directory and `*gamedir`; the base directory is the host's
// spec QW-15.2: the name in use changes nothing; `id1` or `qw` takes the search path back to
// `id1` and `qw` and leaves `com_gamedir` as it was
#[test]
fn gamedir_sets_the_directory_and_star_gamedir() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = under_q(&progs);
    assert_eq!(
        run(&mut world, &progs, "gamedir"),
        ["Current gamedir: /q/qw"]
    );
    assert_eq!(
        run(&mut world, &progs, "gamedir a b"),
        ["Usage: gamedir <newdir>"]
    );
    for path in ["../x", "a/b", "a\\b", "c:d"] {
        assert_eq!(
            run(&mut world, &progs, &format!("gamedir \"{path}\"")),
            ["Gamedir should be a single filename, not a path"],
            "{path}"
        );
    }
    assert_eq!(world.builtins.quakeworld.gamedir.added(), None);
    assert!(run(&mut world, &progs, "gamedir fortress").is_empty());
    assert_eq!(info(&mut world, InfoTable::Server, b"*gamedir"), "fortress");
    assert_eq!(world.builtins.quakeworld.gamedir.added(), Some("fortress"));
    assert_eq!(
        run(&mut world, &progs, "gamedir"),
        ["Current gamedir: /q/fortress"]
    );
    assert!(run(&mut world, &progs, "gamedir qw").is_empty());
    assert_eq!(world.builtins.quakeworld.gamedir.added(), None);
    assert_eq!(info(&mut world, InfoTable::Server, b"*gamedir"), "qw");
    assert_eq!(
        run(&mut world, &progs, "gamedir"),
        ["Current gamedir: /q/fortress"]
    );
    // `qw` is the name in use: `id1` is not, and resets nothing more.
    assert!(run(&mut world, &progs, "gamedir id1").is_empty());
    assert_eq!(world.builtins.quakeworld.gamedir.added(), None);
    assert!(run(&mut world, &progs, "gamedir fortress").is_empty());
    assert_eq!(world.builtins.quakeworld.gamedir.added(), Some("fortress"));
}

// spec QW-15.4: `sv_gamedir` prints `*gamedir`, refuses a path and more than one argument, and
// sets `*gamedir` with the search path left as it is
#[test]
fn sv_gamedir_sets_only_star_gamedir() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = under_q(&progs);
    // No `*gamedir` until one is set: `SV_New_f` sends `qw` for an empty one.
    assert_eq!(
        run(&mut world, &progs, "sv_gamedir"),
        ["Current *gamedir: "]
    );
    assert_eq!(
        run(&mut world, &progs, "sv_gamedir a b"),
        ["Usage: sv_gamedir <newgamedir>"]
    );
    assert_eq!(
        run(&mut world, &progs, "sv_gamedir \"a/b\""),
        ["*Gamedir should be a single filename, not a path"]
    );
    assert!(run(&mut world, &progs, "sv_gamedir fortress").is_empty());
    assert_eq!(
        run(&mut world, &progs, "sv_gamedir"),
        ["Current *gamedir: fortress"]
    );
    assert_eq!(world.builtins.quakeworld.gamedir.added(), None);
    assert_eq!(
        run(&mut world, &progs, "gamedir"),
        ["Current gamedir: /q/qw"]
    );
}

// spec QW-15.5: `serverinfo` prints the serverinfo, refuses a star key and other counts, and
// sets a key, a setting of the same name, and sends the change once a level runs
#[test]
fn serverinfo_sets_a_key_and_its_setting() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    let printed = run(&mut world, &progs, "serverinfo");
    assert_eq!(
        printed.first().map(String::as_str),
        Some("Server info settings:")
    );
    assert!(
        printed.iter().any(|line| line.starts_with("*version")),
        "{printed:?}"
    );
    assert_eq!(
        run(&mut world, &progs, "serverinfo a"),
        ["usage: serverinfo [ <key> <value> ]"]
    );
    assert_eq!(
        run(&mut world, &progs, "serverinfo *gamedir x"),
        ["Star variables cannot be changed."]
    );
    world
        .builtins
        .messages
        .quake_world
        .reliable_datagram
        .clear();
    assert!(run(&mut world, &progs, "serverinfo timelimit 20").is_empty());
    assert_eq!(info(&mut world, InfoTable::Server, b"timelimit"), "20");
    assert_eq!(
        world.builtins.mock.engine().cvars.value("timelimit"),
        Some(20.0)
    );
    let mut sent = vec![SVC_SERVERINFO];
    sent.extend_from_slice(b"timelimit\0");
    sent.extend_from_slice(b"20\0");
    assert_eq!(
        world.builtins.messages.quake_world.reliable_datagram.data(),
        sent
    );
    assert!(run(&mut world, &progs, "serverinfo team1 red").is_empty());
    assert_eq!(info(&mut world, InfoTable::Server, b"team1"), "red");
}

// spec QW-15.6: `localinfo` prints and sets the localinfo, refusing a star key, and sends nothing
#[test]
fn localinfo_sets_a_key() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert_eq!(
        run(&mut world, &progs, "localinfo"),
        ["Local info settings:"]
    );
    assert_eq!(
        run(&mut world, &progs, "localinfo a b c"),
        ["usage: localinfo [ <key> <value> ]"]
    );
    assert_eq!(
        run(&mut world, &progs, "localinfo *a b"),
        ["Star variables cannot be changed."]
    );
    world
        .builtins
        .messages
        .quake_world
        .reliable_datagram
        .clear();
    assert!(run(&mut world, &progs, "localinfo e1m1 start").is_empty());
    assert_eq!(info(&mut world, InfoTable::Local, b"e1m1"), "start");
    assert!(
        world
            .builtins
            .messages
            .quake_world
            .reliable_datagram
            .data()
            .is_empty()
    );
    assert_eq!(
        run(&mut world, &progs, "localinfo"),
        ["Local info settings:", "e1m1                start"]
    );
}

// spec QW-15.7: `user` prints the userinfo of the client in use with the userid, or that the
// userid is not on the server
#[test]
fn user_prints_a_clients_userinfo() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\alice");
    let userid = world
        .builtins
        .messages
        .clients
        .get(first())
        .and_then(|slot| slot.quake_world())
        .unwrap()
        .userid;
    assert_eq!(run(&mut world, &progs, "user"), ["Usage: info <userid>"]);
    assert_eq!(
        run(&mut world, &progs, "user 99"),
        ["Userid 99 is not on the server"]
    );
    let printed = run(&mut world, &progs, &format!("user {userid}"));
    assert!(
        printed
            .iter()
            .any(|line| line == "name                alice"),
        "{printed:?}"
    );
}

// spec QW-15.9: a userinfo setting alone prints the client's own value; with an argument it
// sets the client's own userinfo, and the connected client sends `setinfo`; `color` masks each
// colour to 15 and holds it to 13; a client not in use sends nothing
#[test]
fn the_console_sets_the_clients_userinfo() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert_eq!(run(&mut world, &progs, "skin"), ["\"skin\" is \"\""]);
    assert!(run(&mut world, &progs, "skin tf_sold").is_empty());
    assert!(
        world
            .builtins
            .messages
            .clients
            .get(first())
            .unwrap()
            .commands
            .is_empty()
    );
    assert_eq!(run(&mut world, &progs, "skin"), ["\"skin\" is \"tf_sold\""]);
    assert_eq!(
        run(&mut world, &progs, "skin a\\b"),
        ["Can't use keys or values with a \\"]
    );
    sign_on(&mut world, &progs, first(), "\\name\\alice\\skin\\base");
    assert_eq!(userinfo(&mut world, first(), "skin"), "base");
    assert!(run(&mut world, &progs, "skin tf_sold").is_empty());
    assert!(run(&mut world, &progs, "team blue").is_empty());
    assert!(run(&mut world, &progs, "color 30 3").is_empty());
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(userinfo(&mut world, first(), "skin"), "tf_sold");
    assert_eq!(userinfo(&mut world, first(), "team"), "blue");
    assert_eq!(userinfo(&mut world, first(), "topcolor"), "13");
    assert_eq!(userinfo(&mut world, first(), "bottomcolor"), "3");
    assert_eq!(
        run(&mut world, &progs, "color"),
        ["\"color\" is \"13 3\"", "color <0-13> [0-13]"]
    );
    assert!(run(&mut world, &progs, "color 4").is_empty());
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(userinfo(&mut world, first(), "topcolor"), "4");
    assert_eq!(userinfo(&mut world, first(), "bottomcolor"), "4");
}

// spec QW-15.9: a local player joins with the userinfo its console set before it was in use
#[test]
fn a_local_player_joins_with_what_its_console_set() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert!(run(&mut world, &progs, "name Ranger").is_empty());
    assert!(run(&mut world, &progs, "team red").is_empty());
    assert!(world.connect_in(&progs, first()).unwrap());
    assert_eq!(userinfo(&mut world, first(), "name"), "Ranger");
    assert_eq!(userinfo(&mut world, first(), "team"), "red");
    assert!(world.connect_in(&progs, second()).unwrap());
    assert_eq!(userinfo(&mut world, second(), "name"), "player2");
}

// spec QW-15.9: on the host's console `password` is the server's setting, which the server
// registers too, and `spectator`, which it does not, is the first player's userinfo
#[test]
fn the_hosts_password_is_the_servers() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert!(run(&mut world, &progs, "password secret").is_empty());
    assert!(run(&mut world, &progs, "spectator 1").is_empty());
    assert_eq!(
        world.builtins.mock.engine().cvars.text("password"),
        Some("secret")
    );
    assert_eq!(
        run(&mut world, &progs, "spectator"),
        ["\"spectator\" is \"1\""]
    );
    world.stuff_text(first(), b"password guess\n");
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(
        world.builtins.mock.engine().cvars.text("password"),
        Some("secret")
    );
}

// spec QW-15.7: text stuffed into a client runs none of the server's commands: `gamedir`,
// `sv_gamedir` and `localinfo` are unknown to it and `serverinfo` is forwarded to the server,
// which prints the serverinfo to it
#[test]
fn stuffed_text_runs_no_server_command() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\alice");
    sign_on(&mut world, &progs, second(), "\\name\\bob");
    // QW-15.11: as the host's startup leaves it.
    let _warns = run(&mut world, &progs, "cl_warncmd 1");
    drop(world.take_console_output());
    for id in [first(), second()] {
        world.stuff_text(
            id,
            b"gamedir fortress\nsv_gamedir fortress\nlocalinfo k v\nserverinfo k v\n",
        );
    }
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(info(&mut world, InfoTable::Server, b"*gamedir"), "");
    assert_eq!(info(&mut world, InfoTable::Server, b"k"), "");
    assert_eq!(info(&mut world, InfoTable::Local, b"k"), "");
    let printed: Vec<String> = world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect();
    for name in ["gamedir", "sv_gamedir", "localinfo"] {
        let unknown = format!("Unknown command \"{name}\"");
        assert_eq!(
            printed.iter().filter(|line| **line == unknown).count(),
            2,
            "{printed:?}"
        );
    }
}

// spec QW-15.11: QuakeWorld's console prints an unknown command and exec's file only with
// cl_warncmd or developer set, cl_warncmd 0 as it is registered; couldn't exec always
#[test]
fn cl_warncmd_says_what_the_console_cannot_run() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files: crate::ModelFiles = Rc::new(|name: &str| {
        let models = checked_models();
        (name == "go.cfg")
            .then(|| b"echo in\n".to_vec())
            .or_else(|| models(name))
    });
    let mut world = settled_with(&progs, 1, files, LoadOptions::default());
    assert_eq!(world.setting("cl_warncmd"), Some(0.0));
    assert_eq!(run(&mut world, &progs, "is_aliased"), Vec::<String>::new());
    assert_eq!(run(&mut world, &progs, "exec go.cfg"), ["in "]);
    assert_eq!(
        run(&mut world, &progs, "exec none.cfg"),
        ["couldn't exec none.cfg"]
    );
    let _set = run(&mut world, &progs, "cl_warncmd 1");
    assert_eq!(
        run(&mut world, &progs, "is_aliased"),
        ["Unknown command \"is_aliased\""]
    );
    assert_eq!(
        run(&mut world, &progs, "exec go.cfg"),
        ["execing go.cfg", "in "]
    );
    let _set = run(&mut world, &progs, "cl_warncmd 0; developer 1");
    assert_eq!(
        run(&mut world, &progs, "is_aliased"),
        ["Unknown command \"is_aliased\""]
    );
}

// spec QW-15.10: what a local client is stuffed joins its own console and runs in the next
// frame, the first player's included
#[test]
fn stuffed_text_runs_in_the_clients_console() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\alice");
    sign_on(&mut world, &progs, second(), "\\name\\bob");
    world.stuff_text(first(), b"color ");
    world.stuff_text(first(), b"5\n");
    world.stuff_text(second(), b"color 6\n");
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(userinfo(&mut world, first(), "bottomcolor"), "5");
    assert_eq!(userinfo(&mut world, second(), "bottomcolor"), "6");
}

// spec BOT-1.8: what the server stuffs into a bot runs in the bot's console, and what that
// console prints goes nowhere, a bot in the first slot included
#[test]
fn a_bot_runs_what_it_is_stuffed() {
    let rest = "void(entity e, string s) stuffcmd = #21;\n\
                void() PutClientInServer = { stuffcmd(self, \"color \"); \
                stuffcmd(self, \"9\\n\"); stuffcmd(self, \"nosuchcommand\\n\"); };";
    let bytes = quake_world_progs_with("", rest);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    let bot = world
        .add_bot(&progs, BotSkill::from_setting(1.0), None)
        .unwrap()
        .unwrap();
    assert_eq!(bot, first());
    drop(world.take_console_output());
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(userinfo(&mut world, bot, "bottomcolor"), "9");
    assert_eq!(userinfo(&mut world, bot, "topcolor"), "9");
    let printed = world.take_console_output();
    assert!(
        !printed
            .iter()
            .any(|line| line.starts_with(b"Unknown command")),
        "{printed:?}"
    );
}

// spec BOT-3.1: a QuakeWorld player's team is its userinfo's `team`, none while it is empty
#[test]
fn a_bodys_team_is_its_userinfos() {
    let bytes = quake_world_progs_with("", "");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\alice\\team\\blue");
    sign_on(&mut world, &progs, second(), "\\name\\bob");
    let bodies = world.bodies(&progs);
    let team = |id: ClientId| {
        let body = bodies.iter().find(|body| body.number == id.edict());
        body.unwrap().team.clone()
    };
    assert_eq!(team(first()), Team::Name(b"blue".to_vec()));
    assert_eq!(team(second()), Team::None);
}

// spec BOT-1.9: the text `centerprint` shows a bot is kept for its mind, the last one, and read
// once
#[test]
fn a_bots_centre_print_is_kept_for_its_mind() {
    let rest = "void(entity e, string s) centerprint = #73;\n\
                void() PutClientInServer = { centerprint(self, \"one\"); \
                centerprint(self, \"two\"); };";
    let bytes = quake_world_progs_with("", rest);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    let bot = world
        .add_bot(&progs, BotSkill::from_setting(1.0), None)
        .unwrap()
        .unwrap();
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(world.take_centre_print(bot), Some(b"two".to_vec()));
    assert_eq!(world.take_centre_print(bot), None);
}

// spec QW-16.1: QuakeWorld's client registers cl_sbar and cl_hudswap at 0 and archives them
// spec QW-17.1: and r_netgraph at 0, which it does not archive
// spec QW-16.8: +showteamscores and -showteamscores are its client's commands, beside Quake's
// +showscores and -showscores
#[test]
fn the_status_bars_settings_and_commands_are_quakeworlds() {
    use crate::world::ClientCommand;
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    for name in ["cl_sbar", "cl_hudswap"] {
        assert_eq!(world.setting(name), Some(0.0), "{name}");
    }
    // QW-17.1: `r_netgraph` 0, not archived.
    assert_eq!(world.setting("r_netgraph"), Some(0.0));
    let _set = run(&mut world, &progs, "cl_sbar 1; cl_hudswap 1; r_netgraph 1");
    let text = world.archived_settings();
    for line in ["cl_sbar \"1\"", "cl_hudswap \"1\""] {
        assert!(text.lines().any(|l| l == line), "{line} in {text}");
    }
    assert!(!text.contains("r_netgraph"), "{text}");
    drop(world.take_client_commands());
    let printed = run(
        &mut world,
        &progs,
        "+showscores; -showscores; +showteamscores; -showteamscores",
    );
    assert!(printed.is_empty(), "{printed:?}");
    assert_eq!(
        world.take_client_commands(),
        [
            ClientCommand::ShowScores,
            ClientCommand::HideScores,
            ClientCommand::ShowTeamScores,
            ClientCommand::HideTeamScores
        ]
    );
}

// spec CON-4.3: QuakeWorld's console completes the commands it runs, its operator commands
// among them, and the settings its host registers, its userinfo's with id's defaults; Quake's
// has none of them
// spec CON-6.2: QuakeWorld's `cmdlist` lists them, each once
#[test]
fn quakeworlds_console_completes_its_own_names() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    assert_eq!(world.complete("setm").as_deref(), Some("setmaster"));
    assert_eq!(world.complete("filterb").as_deref(), Some("filterban"));
    assert_eq!(world.complete("noai").as_deref(), Some("noaim"));
    assert_eq!(world.complete("+showt").as_deref(), Some("+showteamscores"));
    assert_eq!(world.complete("rco").as_deref(), Some("rcon"));
    let names = crate::ConsoleName::of(Game::QuakeWorld);
    assert!(names.contains(&crate::ConsoleName::Setting {
        name: "rate",
        default: "2500"
    }));
    let quake = crate::ConsoleName::of(Game::Quake);
    assert!(!quake.iter().any(|name| name.name() == "setmaster"));
    assert!(!quake.iter().any(|name| name.name() == "filterban"));
    let listed = run(&mut world, &progs, "cmdlist addip");
    assert_eq!(listed, ["   addip", "1 commands beginning with \"addip\""]);
    assert_eq!(
        run(&mut world, &progs, "cmdlist snap").len(),
        3,
        "snap and snapall, once"
    );
}
