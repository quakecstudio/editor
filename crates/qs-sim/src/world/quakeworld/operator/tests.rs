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
use crate::world::{BotSkill, LoadOptions};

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

// spec QW-15.9: a userinfo setting alone prints its value; with an argument the connected
// client sends `setinfo`; `color` masks each colour to 15 and holds it to 13; a client not in
// use sends nothing
#[test]
fn the_console_sets_the_clients_userinfo() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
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
    sign_on(&mut world, &progs, first(), "\\name\\alice\\skin\\base");
    assert_eq!(run(&mut world, &progs, "skin"), ["\"skin\" is \"base\""]);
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

// spec QW-15.10: what a local client is stuffed joins its own console and runs in the next
// frame: the host's for the first, its own for another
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
