// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::PathBuf;

use super::{Args, engine_style};
use qc_progs::{Engine, GameProfile};
use qs_sim::protocol::ProtocolVersion;
use qs_units::Vec3;

fn parse(words: &[&str]) -> Result<Args, clap::Error> {
    let line = core::iter::once("quakec-engine")
        .chain(words.iter().copied())
        .map(str::to_owned);
    <Args as clap::Parser>::try_parse_from(engine_style(line))
}

// spec BRIDGE-1.1: the IDE launches the host with `-bridge <path>`; ADR-0008's `-basedir`,
// `-game` and `-kpf` are the engine's single-dash options
#[test]
fn the_engine_options_take_one_dash() {
    let args = parse(&[
        "-basedir",
        "/run/rerelease",
        "-game",
        "mymod",
        "-kpf",
        "/g/QuakeEX.kpf",
        "-bridge",
        "/tmp/b.sock",
        "e1m1",
    ])
    .unwrap();
    assert_eq!(args.basedir, Some(PathBuf::from("/run/rerelease")));
    assert_eq!(args.game, ["mymod"]);
    assert_eq!(args.kpf, Some(PathBuf::from("/g/QuakeEX.kpf")));
    assert_eq!(args.bridge, Some(PathBuf::from("/tmp/b.sock")));
    assert_eq!(args.map.as_deref(), Some("e1m1"));
    assert_eq!(parse(&["--game", "mymod"]).unwrap().game, ["mymod"]);
    assert_eq!(parse(&[]).unwrap().map, None);
}

// ADR-0008: `-game` is a single directory name, never a path
#[test]
fn a_game_that_is_a_path_is_refused() {
    for path in ["../other", "a/b", "C:\\games", "..", ".", ""] {
        assert!(parse(&["-game", path]).is_err(), "{path:?}");
    }
    assert!(parse(&["-unknown"]).is_err());
}

// ADR-0008: the game filesystem gets the engine's own options, those after `--` last
#[test]
fn the_game_filesystem_gets_the_engine_options() {
    let args = parse(&[
        "-basedir", "/g", "-game", "mod", "--rogue", "e1m1", "--", "-path", "x",
    ])
    .unwrap();
    assert_eq!(
        args.engine(),
        ["-basedir", "/g", "-game", "mod", "-rogue", "-path", "x"]
    );
    assert!(parse(&[]).unwrap().engine().is_empty());
    assert_eq!(parse(&["--hipnotic"]).unwrap().engine(), ["-hipnotic"]);
    // The mission packs' options take one dash too, as the engines write them.
    assert_eq!(parse(&["-hipnotic"]).unwrap().engine(), ["-hipnotic"]);
    assert_eq!(parse(&["-rogue", "e1m1"]).unwrap().engine(), ["-rogue"]);
    // The words after `--` reach the filesystem as written, an engine option's one dash kept.
    let passed = parse(&["--", "-game", "rogue", "-hipnotic", "--", "-basedir"]).unwrap();
    assert_eq!(
        passed.engine(),
        ["-game", "rogue", "-hipnotic", "--", "-basedir"]
    );
    assert!(passed.game.is_empty() && !passed.hipnotic);
}

// spec H2-8.8: a project built on the mission pack is launched with -portals and its own -game,
// and both reach the game filesystem
#[test]
fn the_mission_pack_of_hexen_ii_is_given_by_portals() {
    let args = parse(&["-portals", "-game", "mod", "keep1"]).unwrap();
    assert!(args.portals);
    assert_eq!(args.engine(), ["-game", "mod", "-portals"]);
    assert_eq!(args.map.as_deref(), Some("keep1"));
}

// spec FS-1.11: -game given more than once reaches the game filesystem each time, in order
#[test]
fn every_game_option_reaches_the_game_filesystem() {
    let args = parse(&["-basedir", "/g", "-game", "mg3", "-game", "mymod"]).unwrap();
    assert_eq!(args.game, ["mg3", "mymod"]);
    assert_eq!(
        args.engine(),
        ["-basedir", "/g", "-game", "mg3", "-game", "mymod"]
    );
    assert!(parse(&["-game", "mg3", "-game", "a/b"]).is_err());
}

// spec NET-6.11: --protocol, or -protocol, is the host's first sv_protocol, 666 when not given
#[test]
fn the_protocol_option_sets_sv_protocol() {
    let parse = |words: &[&str]| Args::parse_words(words.iter().map(|w| (*w).to_owned())).unwrap();
    assert_eq!(
        parse(&["--protocol", "15", "e1m1"]).protocol.version(),
        ProtocolVersion::NetQuake
    );
    assert_eq!(
        parse(&["-protocol", "999"]).protocol.version(),
        ProtocolVersion::Rmq
    );
    assert_eq!(parse(&[]).protocol.version(), ProtocolVersion::FitzQuake);
    assert!(Args::parse_words(["--protocol".to_owned(), "16".to_owned()]).is_err());
}

// spec BRIDGE-3.6: `--paused` starts the game paused when there is a bridge to resume it by;
// with none it is read and does nothing
#[test]
fn paused_needs_a_bridge_to_resume_by() {
    let with = parse(&["-bridge", "/tmp/qs.sock", "--paused", "start"]).unwrap();
    assert!(with.paused && with.starts_paused());
    let without = parse(&["--paused", "start"]).unwrap();
    assert!(without.paused && !without.starts_paused());
    let running = parse(&["-bridge", "/tmp/qs.sock", "start"]).unwrap();
    assert!(!running.starts_paused());
}

// spec NET-7.1: -listen takes an optional count of slots, 8 when it has none, after a map name
// as well as before it
#[test]
fn listen_takes_an_optional_count() {
    let parse = |words: &[&str]| parse(words).unwrap();
    assert_eq!(parse(&["-listen", "4", "e1m1"]).listen, Some(4));
    assert_eq!(parse(&["e1m1", "-listen"]).listen, Some(8));
    assert_eq!(
        parse(&["--listen", "0"]).listen,
        Some(0),
        "the load takes 0 as 8"
    );
    assert_eq!(parse(&[]).listen, None);
}

fn setting<'a>(settings: &'a [(String, String)], name: &str) -> Option<&'a str> {
    settings
        .iter()
        .rev()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

// spec NET-7.1: with no `-listen` the game is single player, one slot and no setting; with
// one, `-listen`'s slots and deathmatch 1
#[test]
fn the_default_is_single_player_with_no_bots() {
    let args = parse(&["e1m1"]).unwrap();
    assert_eq!(args.players, 1);
    assert_eq!(args.bots, 0);
    assert_eq!(args.rules, None);
    assert_eq!(args.maxplayers(), qs_sim::MaxPlayers::SINGLE);
    assert!(args.new_game_settings(args.maxplayers()).is_empty());
    assert!(args.bot_lines().is_empty());
    let args = parse(&["-listen", "4"]).unwrap();
    assert_eq!(args.maxplayers().get(), 4);
    let settings = args.new_game_settings(args.maxplayers());
    assert_eq!(setting(&settings, "deathmatch"), Some("1"));
    assert_eq!(setting(&settings, "coop"), None);
    assert_eq!(parse(&["-listen", "0"]).unwrap().maxplayers().get(), 8);
}

// spec DIFF-3.2: `--rules coop` sets coop 1 and deathmatch 0, the last word on deathmatch;
// `--rules deathmatch` sets deathmatch 1 even with one slot
#[test]
fn coop_sets_coop_and_not_deathmatch() {
    let args = parse(&["-listen", "4", "--rules", "coop"]).unwrap();
    let settings = args.new_game_settings(args.maxplayers());
    assert_eq!(setting(&settings, "coop"), Some("1"));
    assert_eq!(setting(&settings, "deathmatch"), Some("0"));
    let alone = parse(&["--rules", "coop"]).unwrap();
    let settings = alone.new_game_settings(alone.maxplayers());
    assert_eq!(setting(&settings, "coop"), Some("1"));
    let deathmatch = parse(&["--rules", "deathmatch"]).unwrap();
    let settings = deathmatch.new_game_settings(deathmatch.maxplayers());
    assert_eq!(setting(&settings, "deathmatch"), Some("1"));
    assert!(parse(&["--rules", "ctf"]).is_err());
}

// spec DIFF-3.2: `--skill` sets the new game's skill, in single player as in deathmatch; none
// leaves the game's own
#[test]
fn skill_sets_the_new_games_skill() {
    let args = parse(&["--skill", "0"]).unwrap();
    let settings = args.new_game_settings(args.maxplayers());
    assert_eq!(settings, [("skill".to_owned(), "0".to_owned())]);
    let args = parse(&["-listen", "4", "--skill", "3"]).unwrap();
    let settings = args.new_game_settings(args.maxplayers());
    assert_eq!(setting(&settings, "skill"), Some("3"));
    assert_eq!(setting(&settings, "deathmatch"), Some("1"));
    let args = parse(&[]).unwrap();
    assert_eq!(
        setting(&args.new_game_settings(args.maxplayers()), "skill"),
        None
    );
    assert!(parse(&["--skill", "4"]).is_err(), "skill is 0 to 3");
}

// spec BOT-9.3: `--bots n` types `addbot` n times, with `--bot-skill` when given
#[test]
fn bots_are_typed_as_addbot() {
    let args = parse(&["-listen", "4", "--bots", "3", "--bot-skill", "2"]).unwrap();
    assert_eq!(args.bot_lines(), vec!["addbot 2\n"; 3]);
    let args = parse(&["-listen", "4", "--bots", "1"]).unwrap();
    assert_eq!(args.bot_lines(), vec!["addbot\n"]);
    assert!(parse(&["--bot-skill", "4"]).is_err(), "skill is 0 to 3");
}

// spec NET-7.4: the local players are 1 to 4
#[test]
fn the_local_players_are_one_to_four() {
    assert_eq!(parse(&["--players", "4"]).unwrap().players, 4);
    assert!(parse(&["--players", "0"]).is_err());
    assert!(parse(&["--players", "5"]).is_err());
    let two = parse(&["--players", "2"]).unwrap();
    assert!(two.check_players(two.maxplayers()).is_err(), "one slot");
    let room = parse(&["--players", "2", "-listen", "2"]).unwrap();
    assert!(room.check_players(room.maxplayers()).is_ok());
}

// spec QW-14.9: with `--definition quakeworld` and no `-listen` the server has QuakeWorld's 8
// slots, and `-listen` still chooses them
// spec QW-1.1: `--definition quakeworld` plays QuakeWorld's game definition
#[test]
fn quakeworld_has_its_eight_slots() {
    let args = parse(&["--definition", "quakeworld", "start"]).unwrap();
    assert_eq!(args.maxplayers().get(), 8);
    assert_eq!(args.profile.game(), qc_progs::Game::QuakeWorld);
    let args = parse(&["--definition", "quakeworld", "-listen", "4", "start"]).unwrap();
    assert_eq!(args.maxplayers().get(), 4);
    assert_eq!(
        parse(&["start"]).unwrap().profile.game(),
        qc_progs::Game::Quake
    );
}

// spec ENGT-3.16: `--engine` names the engine the game is played as, and without it the game's own
// plays it
#[test]
fn the_games_own_engine_plays_it_unless_another_is_named() {
    use super::HostGame;
    let engine = |words: &[&str]| parse(words).unwrap().profile.engine();
    assert_eq!(engine(&["start"]), Engine::Vanilla);
    assert_eq!(engine(&["--definition", "quakeworld"]), Engine::QuakeWorld);
    assert_eq!(engine(&["--definition", "hexen2"]), Engine::Hexen2);
    for profile in GameProfile::all() {
        let args = parse(&[
            "--definition",
            profile.game().value_name(),
            "--engine",
            profile.engine().id(),
        ])
        .unwrap();
        assert_eq!(*args.profile, profile);
    }
    assert!(parse(&["--engine", "zdoom", "start"]).is_err());
}

// spec ENGT-3.16: a game with an engine that does not play it is refused, naming both
#[test]
fn an_engine_that_does_not_play_the_game_is_refused() {
    let error = parse(&["--definition", "hexen2", "--engine", "quakespasm"]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the QuakeSpasm engine does not play Hexen II"),
        "{error}"
    );
}

// spec NET-6.11, H2-28.1: --protocol and --look win over what the engine starts with
#[test]
fn the_protocol_and_the_look_are_chosen_apart_from_the_engine() {
    use qs_render::Look;
    let engine = ["--definition", "hexen2", "--engine", "fteqw"];
    let plain = parse(&engine).unwrap();
    assert_eq!(plain.drawn_look(), Look::Hexen2);
    assert_eq!(plain.protocol.version(), ProtocolVersion::FitzQuake);
    let chosen = [&engine[..], &["--look", "glquake", "--protocol", "15"]].concat();
    let chosen = parse(&chosen).unwrap();
    assert_eq!(chosen.drawn_look(), Look::GlQuake);
    assert_eq!(chosen.protocol.version(), ProtocolVersion::NetQuake);
    assert_eq!(*chosen.profile, *plain.profile);
}

// spec H2-28.1: --look uhexen2 chooses uHexen2's look for any game; with no --look the game's
// own is taken
#[test]
fn each_game_has_its_own_look() {
    use super::LookArg;
    use qs_render::Look;
    let args = parse(&["--look", "uhexen2"]).unwrap();
    assert_eq!(args.look.map(LookArg::look), Some(Look::Hexen2));
    assert_eq!(parse(&[]).unwrap().look, None);
}

// spec H2-28.1: with no --look Hexen II is drawn in uHexen2's GL look
// spec REND-13.1: and Quake and QuakeWorld in QuakeSpasm's; --look overrides either
#[test]
fn the_drawn_look_is_the_games_unless_chosen() {
    use qs_render::Look;
    let drawn = |words: &[&str]| parse(words).unwrap().drawn_look();
    assert_eq!(drawn(&["--definition", "hexen2"]), Look::Hexen2);
    assert_eq!(drawn(&["--definition", "quakeworld"]), Look::QuakeSpasm);
    assert_eq!(drawn(&[]), Look::QuakeSpasm);
    assert_eq!(
        drawn(&["--definition", "hexen2", "--look", "glquake"]),
        Look::GlQuake
    );
}

// --definition takes each game by its name, and --help says what each one is
#[test]
fn definition_takes_each_games_name() {
    use super::HostGame;
    for game in qc_progs::Game::ALL {
        let args = parse(&["--definition", game.value_name()]).unwrap();
        assert_eq!(args.profile.game(), game);
    }
    assert!(parse(&["--definition", "quake2"]).is_err());
    let help = <super::Args as clap::CommandFactory>::command()
        .render_long_help()
        .to_string();
    assert!(help.contains("hexen2:     Hexen II"), "{help}");
    // Players read it, and the sections of our spec mean nothing to them.
    for ours in ["BOT-", "H2-", "NET-", "QW-", "REND-", "(L-", "::"] {
        assert!(!help.contains(ours), "{ours}: {help}");
    }
}

// No spec statement: L-145: the window's title names the map alone, and the frame's figures
// follow it only with `--stats title`
#[test]
fn the_title_names_the_map_and_the_figures_only_when_asked() {
    use super::{FrameFigures, Stats};
    assert_eq!(parse(&[]).unwrap().stats, Stats::Hidden);
    assert_eq!(parse(&["--stats", "title"]).unwrap().stats, Stats::Title);
    assert!(parse(&["--stats", "loud"]).is_err());
    let figures = FrameFigures {
        triangles: 15818,
        entities: 45,
        eye: Vec3::new(544.0, 288.0, 50.0),
        fps: 465.0,
    };
    assert_eq!(
        Stats::Hidden.title("start", &figures),
        "QuakeC Studio preview: start"
    );
    assert_eq!(
        Stats::Title.title("start", &figures),
        "QuakeC Studio preview: start  15818 triangles  45 entities  (544 288 50)  465 fps"
    );
}
