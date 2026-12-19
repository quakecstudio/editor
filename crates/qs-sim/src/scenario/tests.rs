// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test; the values compared are \
              exact"
)]

use qc_progs::Progs;
use qs_units::Vec3;

use super::{Edict, Expected, Op, Report, SCN_FRAMETIME, Scenario, SignonSchedule, Step, Target};
use crate::LoadOptions;
use crate::clients::ClientId;
use crate::world::tests::{Running, ledge, player_progs, running_from};

/// The progs the runs play: a walking player whose `PutClientInServer` sets its health to
/// 100, an `item_marker` in the map, a global counting server frames (the settle's two among
/// them) and a global drawing the random source each frame; the progs stops with a run error
/// when its count reaches `fail`, never when it is 0.
fn progs(fail: u32) -> Vec<u8> {
    let more = format!(
        "void(string e) error = #10;\nfloat frames;\nfloat drawn;\nfloat fail = {fail};\n\
        void() StartFrame = {{ frames = frames + 1; drawn = random(); \
        if (frames == fail) error(\"stopped\"); }};\n\
        void() item_marker = {{ self.count = 3; }};\n"
    );
    player_progs("", "", &more)
}

/// A world of [`progs`] failing in frame `fail` on the ledge with a marker, settled, not yet
/// connected, with `options`.
fn world(options: LoadOptions, fail: u32) -> Running {
    let entities = "{\n\"classname\" \"item_marker\"\n\"origin\" \"8 8 8\"\n}\n";
    let mut run = running_from(&ledge(), progs(fail), entities, Vec::new(), options);
    let progs = Progs::read(&run.progs).unwrap();
    run.world.settle(&progs).unwrap();
    run
}

/// `text` played in a fresh world with the scenario's seed.
fn played(text: &str) -> Report {
    let scenario = Scenario::parse(text).unwrap();
    let mut run = world(
        LoadOptions {
            seed: scenario.seed,
            ..LoadOptions::default()
        },
        0,
    );
    let progs = Progs::read(&run.progs).unwrap();
    scenario.run(&mut run.world, &progs, &mut super::NoDriver)
}

// spec SCN-1.1: blank lines and # lines are skipped, a \r before a line's end is left out, and
// an unknown word is refused with its line
// spec SCN-1.2: the route's lines read as DIFF-16.1's, the last map counting and the frame
// 1/72 s when no frametime line is given
#[test]
fn a_route_is_a_scenario() {
    let text = "# a route\r\n\nengine -basedir x\nmap e1m1\nmap start\ncmd god\n\
        console sv_gravity 100\nmove 1 2 3 200 -350 0 1 2\nframes 3\n";
    let scenario = Scenario::parse(text).unwrap();
    assert_eq!(scenario.map, "start");
    assert_eq!(scenario.engine, ["-basedir x"]);
    assert_eq!(scenario.frametime, SCN_FRAMETIME);
    assert_eq!(scenario.seed, None);
    assert!(matches!(&scenario.steps[0], Step::Command(_, c) if c == "god"));
    assert!(matches!(&scenario.steps[1], Step::Console(c) if c == "sv_gravity 100"));
    let Step::Move(_, cmd) = scenario.steps[2] else {
        panic!("not a move");
    };
    assert_eq!(cmd.angles, [1.0, 2.0, 3.0]);
    assert_eq!(
        (cmd.forward, cmd.side, cmd.buttons, cmd.impulse),
        (200.0, -350.0, 1, 2)
    );
    assert_eq!(scenario.steps[3], Step::Frames(3));
    for (bad, line) in [
        ("map a\nfly\n", 2),
        ("map a\nframes 0\n", 2),
        ("map a\nmove 1 2 3\n", 2),
        ("map a\nmove 0 0 0 40000 0 0 0 0\n", 2),
        ("map a\nframetime 2\n", 2),
        ("map a\nframetime 0\n", 2),
    ] {
        assert_eq!(Scenario::parse(bad).unwrap_err().line, line, "{bad:?}");
    }
    let none = Scenario::parse("frames 1\n").unwrap_err();
    assert_eq!((none.line, none.to_string()), (0, "no map line".to_owned()));
    assert!(
        Scenario::parse("map a\nfly\n")
            .unwrap_err()
            .to_string()
            .starts_with("line 2: ")
    );
}

// spec SCN-1.3: one seed, a whole number from 0 to 4294967295
// spec SCN-1.4: one start, x y z yaw
// spec SCN-1.6: a screenshot is named with letters, digits, - and _
#[test]
fn seed_start_and_screenshot_lines() {
    let scenario =
        Scenario::parse("map a\nseed 4294967295\nstart 1 2 3.5 90\nscreenshot hall-2_b\n").unwrap();
    assert_eq!(scenario.seed, Some(u32::MAX));
    let start = scenario.start.unwrap();
    assert_eq!(
        (start.origin, start.yaw),
        (Vec3::new(1.0, 2.0, 3.5), super::Degrees::new(90.0))
    );
    assert_eq!(scenario.steps, [Step::Screenshot("hall-2_b".to_owned())]);
    for bad in [
        "map a\nseed 1\nseed 2\n",
        "map a\nseed -1\n",
        "map a\nseed 4294967296\n",
        "map a\nstart 1 2 3\n",
        "map a\nstart 1 2 3 4\nstart 1 2 3 4\n",
        "map a\nscreenshot\n",
        "map a\nscreenshot a/b\n",
    ] {
        assert_eq!(
            Scenario::parse(bad).unwrap_err().line,
            bad.lines().count(),
            "{bad:?}"
        );
    }
}

// spec SCN-1.5: a target is a global or a field of an edict by number, player or classname;
// an op compares, the ordering ones floats only; a value is a number, a vector, a string or an
// edict
#[test]
fn assertions_read_their_target_op_and_value() {
    let scenario = Scenario::parse(
        "map a\nexpect global frames >= 4\nexpect field player origin == '1 2 3'\n\
         expect field classname=item_marker count != 2\nexpect field 3 netname == \"x y\"\n\
         expect field 0 enemy == #1\n",
    )
    .unwrap();
    let expectations: Vec<_> = scenario
        .steps
        .iter()
        .map(|step| match step {
            Step::Expect(e) => (e.line, e.target.clone(), e.op, e.value.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        expectations,
        [
            (
                2,
                Target::Global("frames".into()),
                Op::Ge,
                Expected::Float(4.0)
            ),
            (
                3,
                Target::Field(Edict::Player, "origin".into()),
                Op::Eq,
                Expected::Vector([1.0, 2.0, 3.0])
            ),
            (
                4,
                Target::Field(Edict::Classname("item_marker".into()), "count".into()),
                Op::Ne,
                Expected::Float(2.0)
            ),
            (
                5,
                Target::Field(Edict::Number(3), "netname".into()),
                Op::Eq,
                Expected::String("x y".into())
            ),
            (
                6,
                Target::Field(Edict::Number(0), "enemy".into()),
                Op::Eq,
                Expected::Entity(1)
            ),
        ]
    );
    for bad in [
        "map a\nexpect global frames\n",
        "map a\nexpect global frames ~ 1\n",
        "map a\nexpect global frames < '1 2 3'\n",
        "map a\nexpect global name > \"a\"\n",
        "map a\nexpect field player\n",
        "map a\nexpect field monster health == 1\n",
        "map a\nexpect field classname= health == 1\n",
        "map a\nexpect field 1 health == lots\n",
        "map a\nexpect field 1 origin == '1 2'\n",
        "map a\nexpect edict 1 health == 1\n",
    ] {
        assert_eq!(Scenario::parse(bad).unwrap_err().line, 2, "{bad:?}");
    }
}

// spec SCN-2.11: the player enters in frame 4 and the start puts it there before frame 5;
// frames counts every frame run
// spec SCN-1.4: the start sets the origin and the yaw and stops the player
#[test]
fn the_player_enters_and_starts_where_the_scenario_says() {
    let report = played(
        "map test\nstart 16 32 64 90\nframes 4\nexpect field player origin == '16 32 64'\n\
         expect field player angles == '0 90 0'\nexpect field player velocity == '0 0 0'\n\
         expect field player health == 100\nexpect global frames == 6\nframes 2\n\
         expect global frames == 8\n",
    );
    assert!(report.passed, "{report:?}");
    assert_eq!(report.frames, 6);
    assert_eq!(report.checks.len(), 6);
    assert!(report.error.is_none());
}

// spec SCN-2.2: a failed comparison gives the value read; a target with no value, or a value
// of another type, says so; a failed assertion does not stop the run
#[test]
fn failed_assertions_say_what_was_read() {
    let report = played(
        "map test\nframes 4\nexpect field player health < 50\nexpect global nosuch == 1\n\
         expect field 40 health == 1\nexpect field classname=monster_dog health == 1\n\
         expect field player health == '1 2 3'\nexpect field player nosuch == 1\n\
         expect field classname=item_marker count == 3\nframes 1\nexpect global frames == 7\n",
    );
    assert!(!report.passed);
    let found: Vec<(bool, &str)> = report
        .checks
        .iter()
        .map(|c| (c.passed, c.found.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (false, "100"),
            (false, "no global nosuch"),
            (false, "edict 40 is not in use"),
            (false, "no edict in use with classname monster_dog"),
            (false, "100, not of the type expected"),
            (false, "no field nosuch"),
            (true, "3"),
            (true, "7"),
        ]
    );
    assert_eq!(report.checks[0].line, 3);
    assert_eq!(report.checks[0].text, "field player health < 50");
    assert_eq!(report.frames, 5, "the run went on");
}

// spec SCN-2.3: a run error stops the run at its frame, and the assertions after it are not
// checked
#[test]
fn a_run_error_stops_the_run() {
    let text =
        "map test\nframes 4\nexpect global frames == 6\nframes 8\nexpect global frames == 14\n";
    let report = played(text);
    assert!(report.passed, "{report:?}");
    let scenario = Scenario::parse(
        "map test\nframes 4\nexpect global frames == 6\nframes 8\nexpect global frames == 14\n",
    )
    .unwrap();
    // The settle's two frames count too (MOVE-6.2): the progs' frame 12 is the run's 10.
    let mut run = world(LoadOptions::default(), 12);
    let progs = Progs::read(&run.progs).unwrap();
    let stopped = scenario.run(&mut run.world, &progs, &mut super::NoDriver);
    assert!(!stopped.passed);
    assert_eq!(stopped.frames, 10, "{stopped:?}");
    assert!(stopped.error.as_deref().unwrap().starts_with("frame 10: "));
    assert_eq!(
        stopped.checks.len(),
        1,
        "the assertion after it is not checked"
    );
}

// spec SCN-1.3: the seed is where the server's random source starts; none is MOVE-6.1's 1
// spec SCN-2.5: the same scenario gives the same result on every run
#[test]
fn the_seed_decides_the_draws_and_runs_repeat() {
    let drawn = |seed: &str| {
        let report = played(&format!(
            "map test\n{seed}frames 6\nexpect global drawn == -1\n"
        ));
        report.checks[0].found.clone()
    };
    assert_eq!(drawn(""), drawn("seed 1\n"));
    assert_ne!(drawn(""), drawn("seed 7\n"));
    let text = "map test\nseed 42\nstart 0 0 64 45\nmove 0 45 0 200 0 0 0 0\nframes 30\n\
        expect field player origin == '0 0 0'\nexpect global drawn > 0\nscreenshot here\n";
    let first = played(text);
    for _ in 0..9 {
        assert_eq!(played(text), first);
    }
}

// spec SCN-1.6: a screenshot keeps the frame and the player's eye: its origin plus view_ofs,
// and its v_angle
// spec SCN-2.4: the result lists the screenshots
#[test]
fn a_screenshot_keeps_the_players_eye() {
    let report = played(
        "map test\nstart 16 32 64 90\nmove 10 90 0 0 0 0 0 0\nframes 5\nscreenshot hall\n\
         expect field player origin == '0 0 0'\n",
    );
    let shot = &report.screenshots[0];
    assert_eq!((shot.name.as_str(), shot.frame), ("hall", 5));
    assert_eq!(shot.angles[1], 90.0);
    let origin: Vec<f32> = report.checks[0]
        .found
        .trim_matches('\'')
        .split(' ')
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(shot.eye, Vec3::new(origin[0], origin[1], origin[2] + 22.0));
}

// spec SCN-1.2: `frametime <seconds>` is the server frame's length
#[test]
fn a_frametime_line_sets_the_frame_length() {
    let scenario = Scenario::parse("map a\nframetime 0.05\n").unwrap();
    assert_eq!(scenario.frametime.get().to_bits(), 0.05_f64.to_bits());
    assert_eq!(SCN_FRAMETIME.get().to_bits(), (1.0_f64 / 72.0).to_bits());
}

// spec SCN-1.5: an expect line that does not parse says what an assertion is
#[test]
fn a_bad_expect_line_says_why() {
    for (line, why) in [
        ("expect global x", "expect global <name> <op> <value>"),
        ("expect field 1", "expect field <edict> <name> <op> <value>"),
        (
            "expect field classname= health == 1",
            "classname= names a classname",
        ),
        (
            "expect field e health == 1",
            "an edict is a number, player or classname=<name>",
        ),
        (
            "expect local x == 1",
            "expect global ... or expect field ...",
        ),
        ("expect global x ==", "expect ... <op> <value>"),
        ("expect global x =~ 1", "an op is ==, !=, <, <=, > or >="),
        (
            "expect global x == ?",
            "a value is a number, a vector 'x y z', a string in double quotes or an edict #n",
        ),
        ("expect global x < \"a\"", "<, <=, > and >= compare floats"),
    ] {
        let error = Scenario::parse(&format!("map a\n{line}\n")).unwrap_err();
        assert_eq!(error.to_string(), format!("line 2: {why}"), "{line:?}");
    }
}

// spec SCN-1.7: a vector field's _x, _y and _z are its components, as floats; another suffix,
// or one on a field that is no vector, names no field
#[test]
fn a_vector_fields_components_are_read() {
    let report = played(
        "map test\nstart 16 32 64 90\nframes 4\nexpect field player origin_x == 16\n\
         expect field player origin_y < 33\nexpect field player origin_z >= 64\n\
         expect field player origin_w == 1\nexpect field player health_x == 1\n",
    );
    let found: Vec<(bool, &str)> = report
        .checks
        .iter()
        .map(|c| (c.passed, c.found.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (true, "16"),
            (true, "32"),
            (true, "64"),
            (false, "no field origin_w"),
            (false, "no field health_x"),
        ]
    );
}

// spec DIFF-16.8: sim-diff reads the engine words as Host_FindMaxClients and stuffcmds do
// spec BOT-9.2: -listen gives n slots, 8 with no number or one below 1, at most 16, and
// deathmatch 1 for more than one; each +name value pair after it is a setting
#[test]
fn the_engine_words_choose_the_slots_and_settings() {
    let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
    let pairs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect()
    };
    let single = super::HostWords::of(&words("-basedir /q"));
    assert_eq!(single.maxplayers, crate::MaxPlayers::SINGLE);
    assert!(single.settings.is_empty());
    let four = super::HostWords::of(&words("-listen 4 +deathmatch 0 +coop 1"));
    assert_eq!(four.maxplayers.get(), 4);
    assert_eq!(
        four.settings,
        pairs(&[("deathmatch", "1"), ("deathmatch", "0"), ("coop", "1")])
    );
    assert_eq!(super::HostWords::of(&words("-listen")).maxplayers.get(), 8);
    assert_eq!(
        super::HostWords::of(&words("-dedicated 4"))
            .maxplayers
            .get(),
        4
    );
    assert_eq!(
        super::HostWords::of(&words("-dedicated")).maxplayers.get(),
        8
    );
    assert_eq!(
        super::HostWords::of(&words("-dedicated 4 -listen 3"))
            .maxplayers
            .get(),
        3,
        "-listen read after -dedicated"
    );
    assert_eq!(
        super::HostWords::of(&words("-listen 0")).maxplayers.get(),
        8
    );
    assert_eq!(
        super::HostWords::of(&words("-listen 99")).maxplayers.get(),
        16
    );
    assert_eq!(
        super::HostWords::of(&words("-listen 1 +skill")).settings,
        Vec::new(),
        "one slot, and a pair with no value"
    );
    assert_eq!(
        super::HostWords::of(&words("+skill -listen")).settings,
        pairs(&[("deathmatch", "1")])
    );
}

// spec DIFF-16.7: `players <n>` gives n local clients, 1 without it; `#<k>` names client k on a
// move or cmd line, the first without it; a count past 16 or a client past the players is refused
#[test]
fn players_and_their_moves_are_read() {
    use crate::ClientId;
    let one = Scenario::parse("map m\nframes 1\n").unwrap();
    assert_eq!(one.players, 1);
    let two = Scenario::parse("map m\nplayers 2\ncmd #2 god\nmove #2 0 90 0 0 0 0 0 0\ncmd say\n")
        .unwrap();
    assert_eq!(two.players, 2);
    let second = ClientId::new(1).unwrap();
    assert!(matches!(&two.steps[0], Step::Command(id, text) if *id == second && text == "god"));
    let Step::Move(id, cmd) = two.steps[1] else {
        panic!("a move");
    };
    assert_eq!((id, cmd.angles[1]), (second, 90.0));
    assert!(matches!(&two.steps[2], Step::Command(id, _) if *id == ClientId::FIRST));
    for bad in [
        "map m\nplayers 0\n",
        "map m\nplayers 17\n",
        "map m\ncmd #0 god\n",
        "map m\ncmd #x god\n",
        "map m\ncmd #2\n",
        "map m\nmove #17 0 0 0 0 0 0 0 0\n",
    ] {
        assert!(Scenario::parse(bad).is_err(), "{bad:?}");
    }
    let past = Scenario::parse("map m\nplayers 2\ncmd #3 god\n").unwrap_err();
    assert!(
        past.message
            .contains("#3 names a client past the 2 players"),
        "{past}"
    );
}

// spec DIFF-16.7: each local client connects in frame 1 and enters in frame 4, the first named
// player and client k after it player<k>; each client's move is its own
#[test]
fn every_local_client_enters_with_its_own_name_and_move() {
    use crate::{ClientId, MaxPlayers};
    let scenario = Scenario::parse(
        "map m\nplayers 3\nmove #3 0 90 0 0 0 0 0 0\nmove 0 45 0 0 0 0 0 0\nframes 20\n\
         expect field 1 netname == \"player\"\n\
         expect field 2 netname == \"player2\"\n\
         expect field 3 netname == \"player3\"\n\
         expect field 1 v_angle_y == 45\n\
         expect field 2 v_angle_y == 0\n\
         expect field 3 v_angle_y == 90\n",
    )
    .unwrap();
    let mut run = world(
        LoadOptions {
            maxplayers: MaxPlayers::new(3),
            ..LoadOptions::default()
        },
        0,
    );
    let progs = Progs::read(&run.progs).unwrap();
    let report = scenario.run(&mut run.world, &progs, &mut super::NoDriver);
    assert!(report.passed, "{report:?}");
    for slot in 0..3 {
        assert!(run.world.is_spawned(ClientId::new(slot).unwrap()), "{slot}");
    }
}

// spec QW-8.5: a QuakeWorld route's clients send the commands the oracle's schedule gives for
// each frame, in order, connecting with the oracle's userinfo under the names player and
// player2; a line that is not a frame from 1, a client from 1 and a command is refused
#[test]
fn the_signon_schedule_gives_each_frames_commands() {
    let schedule =
        SignonSchedule::parse("1 1 connect\n1 2 connect\n3 1 spawn 1 0\n3 1 begin 1\n").unwrap();
    let first = ClientId::new(0).unwrap();
    let second = ClientId::new(1).unwrap();
    let at = |frame, client| schedule.at(frame, client).collect::<Vec<_>>();
    let userinfo = |name: &str| {
        format!(
            "connect \"\\name\\{name}\\topcolor\\0\\bottomcolor\\0\\rate\\2500\\msg\\1\\noaim\\0\""
        )
    };
    assert_eq!(at(1, first), [userinfo("player")]);
    assert_eq!(at(1, second), [userinfo("player2")]);
    assert_eq!(at(3, first), ["spawn 1 0", "begin 1"]);
    assert!(at(2, first).is_empty());
    for bad in ["0 1 connect", "1 0 connect", "1 1", "x 1 connect"] {
        assert_eq!(SignonSchedule::parse(bad).unwrap_err().line, 1, "{bad}");
    }
}

// spec SCN-2.11: a QuakeWorld scenario with no schedule signs its client on as QuakeWorld's
// client does, `connect` in frame 1, `new` and the commands answering the server's lists,
// `prespawn` with the map's `checksum2`, `spawn` and `begin` in frame 2, so the player is in
// the game by frame 5 and the start puts it there
#[test]
fn a_quake_world_scenarios_player_enters_the_game() {
    use crate::world::quakeworld::tests::{quake_world_progs_with, settled};

    let bytes = quake_world_progs_with(
        "",
        "void() PutClientInServer = { self.classname = \"player\"; };",
    );
    let progs = Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let mut world = settled(&progs, 1);
    let scenario = Scenario::parse(
        "map room\nstart 16 32 64 90\nframes 5\nexpect field player classname == \"player\"\n\
         expect field player origin == '16 32 64'\n",
    )
    .unwrap();
    let report = scenario.run(&mut world, &progs, &mut super::NoDriver);
    assert!(report.passed, "{report:?}");
    assert!(world.is_spawned(ClientId::FIRST));
}
