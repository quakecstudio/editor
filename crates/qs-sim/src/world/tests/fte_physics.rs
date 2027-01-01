// SPDX-License-Identifier: GPL-3.0-or-later

//! How FTE moves things in a frame, where the programs of `docs/spec/vectors/fte-server/` cannot
//! show it: by the program's own functions, in Hexen II, and by settings.

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::hexen2::{hexen2_ledge, hexen2_with};
use super::host::on_fteqw;
use super::{Running, compile_for_fteqw, entity};
use crate::rerelease::BuiltinTable;
use crate::world::quakeworld::tests::{checked_models, quake_world_progs_with, settled_with};
use crate::{LoadOptions, MaxPlayers, World};

/// What the programs call.
const CALLS: &str = "void(string name, string value) cvar_set = #0;\n\
    entity(entity e) nextent = #0;\n\
    float(entity pusher, vector move, vector turn) pushmove = #0;\n";

/// `size` makes an entity 8 wide, and `large` as large as a player.
const SIZES: [(&str, &str); 2] = [
    ("$small", "setsize(self, '-4 -4 -4', '4 4 4');"),
    ("$large", "setsize(self, '-16 -16 -24', '16 16 32');"),
];

/// A level with the entity `ticker`, which the function of that name in `source` makes at
/// '0 0 50', after one frame of 0.1 seconds.
fn level(source: &str, options: LoadOptions) -> Running {
    let source = SIZES.iter().fold(source.to_owned(), |text, (name, size)| {
        text.replace(name, size)
    });
    on_fteqw(
        &format!("{CALLS}{source}"),
        "\"origin\" \"0 0 50\"\n",
        options,
    )
}

fn with_settings(settings: &[(&str, &str)]) -> LoadOptions {
    LoadOptions {
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    }
}

/// The entity `ticker`.
const TICKER: usize = 2;

fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

/// The sounds that `run` started.
fn samples(run: &mut Running) -> Vec<String> {
    let sounds = run.world.take_sounds();
    sounds.into_iter().map(|sound| sound.sample).collect()
}

/// The entity whose `frags` are 7.
fn marked(world: &World) -> usize {
    let count = world.machine.edicts().num_edicts();
    (0..count).find(|n| world.float(*n, "frags") > 6.0).unwrap()
}

// spec FTEBI-21.16: what moves the players is said by the program, the game, the number of players
// and the setting. The limit of a speed shows it.
// spec PRULE-2.2: where the frames move them each part of a speed is held by itself
#[test]
fn a_program_says_what_moves_the_players() {
    let by_frames = |more: &str, players: i32, setting: &str| {
        let source = format!(
            "{more}void() ticker = {{ $small self.movetype = 5; self.velocity = '600 800 0'; }};\n"
        );
        let options = LoadOptions {
            maxplayers: MaxPlayers::new(players),
            ..with_settings(&[("sv_maxvelocity", "500"), ("sv_nqplayerphysics", setting)])
        };
        let run = level(&source, options);
        let ticker = (0..run.world.machine.edicts().num_edicts())
            .find(|n| run.world.vector(*n, "velocity")[1] > 0.0)
            .unwrap();
        run.world.vector(ticker, "velocity")[0] > 400.0
    };
    let commands = "void() SV_RunClientCommand = {};\n";
    let frames = "void() SV_PlayerPhysics = {};\n";
    for (more, players, setting, expected) in [
        ("", 1, "auto", true),
        ("", 1, "", true),
        ("", 4, "auto", false),
        (commands, 1, "auto", false),
        (frames, 4, "auto", true),
        (&format!("{commands}{frames}"), 1, "auto", false),
        ("", 1, "0", false),
        ("", 4, "2", true),
        (commands, 4, "1", true),
    ] {
        let found = by_frames(more, players, setting);
        assert_eq!(found, expected, "{more}{players} {setting:?}");
    }
}

// spec FTEBI-21.16: the commands move the players of a program for QuakeWorld
#[test]
fn quakeworlds_players_are_moved_by_their_commands() {
    let spawned = "kept = spawn(); kept.movetype = 5; kept.frags = 7; kept.velocity = '600 800 0';";
    let bytes = quake_world_progs_with(spawned, "entity() spawn = #14;\nentity kept;\n");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..with_settings(&[("sv_maxvelocity", "500")])
    };
    let world = settled_with(&progs, 1, checked_models(), options);
    assert!(world.vector(marked(&world), "velocity")[0] < 301.0);
}

// spec FTEBI-21.17: `force_retouch` links every entity again in as many frames as it says
#[test]
fn a_program_has_everything_touch_again() {
    let mut run = level(
        "void() met = { other.frags = other.frags + 1; };\n\
         void() ticker = { $small self.solid = 2; setorigin(self, self.origin); \
         local entity was = self; self = spawn(); self.solid = 1; self.touch = met; $large \
         setorigin(self, was.origin); self = was; };\n",
        LoadOptions::default(),
    );
    let mut touches = |left: f32| {
        run.set_raw_global("force_retouch", left.to_bits().cast_signed());
        [0; 3].map(|_| {
            let before = run.world.float(TICKER, "frags");
            run.frames(1, 0.1).unwrap();
            run.world.float(TICKER, "frags") - before
        })
    };
    assert_eq!(touches(2.0), [1.0, 1.0, 0.0]);
    assert_eq!(touches(0.5), [0.0; 3]);
}

// spec FTEBI-21.17: in Hexen II a `movetype` of 13 falls to the ground
// spec FTEBI-21.27: a monster of Hexen II lands without a sound
#[test]
fn hexen2s_pushable_things_stand_and_fall() {
    for (flags, landing) in [("0", 1), ("32", 0)] {
        let source = format!(
            "void() ticker = {{ self.movetype = 13; self.solid = 3; self.frags = 7; \
             self.flags = {flags}; setsize(self, '-16 -16 -24', '16 16 32'); \
             setorigin(self, self.origin); }};\n"
        );
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            ..with_settings(&[("sv_sound_land", "thud.wav")])
        };
        let entities = entity("ticker", "0 0 90", "");
        let mut run = hexen2_with(&hexen2_ledge(), &source, &entities, Vec::new(), options);
        run.frames(20, 0.1).unwrap();
        let on_ground = run.world.float(marked(&run.world), "flags") >= 512.0;
        assert!(on_ground);
        let landed = samples(&mut run);
        let landed = landed.iter().filter(|name| *name == "thud.wav").count();
        assert_eq!(landed, landing);
    }
}

// spec FTEBI-21.20: a think that is late runs at the time the frame begins, any other at its own
// spec PRULE-2.3: and a think that sets one no later than itself has to wait for the next frame
#[test]
fn a_late_think_runs_as_the_frame_begins() {
    let mut run = level(
        "float began;\nvoid() StartFrame = { began = time; };\n\
         void() tick = { self.frags = self.frags + 1; self.health = time - began; \
         self.nextthink = time; };\nvoid() ticker = { self.think = tick; };\n",
        LoadOptions::default(),
    );
    let now = run.world.time();
    for (at, expected) in [(now - 0.25, 0.0), (now + 0.15, 0.05)] {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: a time of a level"
        )]
        run.world.set_float_field(TICKER, "nextthink", at as f32);
        let before = run.world.float(TICKER, "frags");
        run.frames(1, 0.1).unwrap();
        assert!((run.world.float(TICKER, "health") - expected).abs() < 1e-4);
        assert_eq!(run.world.float(TICKER, "frags"), before + 1.0);
    }
}

// spec FTEBI-21.23: in Hexen II a missile of `solid` 5 touches a monster, and goes on past all that
// is no brush model
// spec PRULE-2.17: but stops at what is no monster
#[test]
fn a_phased_missile_goes_through_a_monster() {
    let source = "void() met = { self.health = self.health * 10 + other.impulse; };\n\
        entity(float x, float kind, float number) box = { local entity e = spawn(); \
        e.solid = 2; e.flags = kind; e.impulse = number; \
        setsize(e, '-8 -8 -8', '8 8 8'); setorigin(e, '0 0 50' + x * '1 0 0'); return e; };\n\
        void() ticker = { box(-50, FLAGS, 1); box(50, 0, 2); self.solid = 5; self.movetype = 9; \
        self.touch = met; self.frags = 7; self.velocity = '5000 0 0'; };\n";
    for (flags, stops) in [("32", 300.0), ("0", -58.0)] {
        let source = source.replace("FLAGS", flags);
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            ..LoadOptions::default()
        };
        let entities = entity("ticker", "-200 0 50", "");
        let mut run = hexen2_with(&hexen2_ledge(), &source, &entities, Vec::new(), options);
        run.frames(1, 0.1).unwrap();
        let missile = marked(&run.world);
        assert!((run.world.vector(missile, "origin")[0] - stops).abs() < 2.0);
        assert_eq!(run.world.float(missile, "health"), 1.0);
    }
}

/// A portal at '0 0 50' that looks along x, and `SHOWN`, what it does with a move.
const PORTAL: &str = ".vector(vector, vector) camera_transform;\n\
    void(float x) portal = { local entity e = spawn(); e.solid = 21; \
    setsize(e, '-4 -64 -64', '4 64 64'); setorigin(e, '0 0 50' + x * '1 0 0'); SHOWN };\n";

// spec FTEBI-21.23: it goes on from the far side of a portal, to where the portal sends it
#[test]
fn a_phased_missile_goes_on_past_a_portal() {
    let source = PORTAL.replace("SHOWN", "e.camera_transform = far;");
    let source = format!(
        "vector(vector from, vector facing) far = {{ return '200 0 50'; }};\n{source}\
         void() ticker = {{ local entity e = spawn(); e.solid = 2; e.flags = 32; \
         setsize(e, '-8 -8 -8', '8 8 8'); setorigin(e, '230 0 50'); portal(-100); \
         self.solid = 5; self.movetype = 9; self.frags = 7; self.velocity = '2000 0 0'; }};\n"
    );
    let options = LoadOptions {
        profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let entities = entity("ticker", "-200 0 50", "");
    let mut run = hexen2_with(&hexen2_ledge(), &source, &entities, Vec::new(), options);
    run.frames(1, 0.1).unwrap();
    let missile = marked(&run.world);
    // 96 of the 200 are before the portal.
    let place = run.world.vector(missile, "origin")[0];
    assert!((place - 304.0).abs() < 2.0, "{place}");
}

// spec FTEVM-15.1: a portal with no function to say where it leads does not stop the game
#[test]
fn a_portal_may_lead_nowhere() {
    let source = format!(
        "{}void() ticker = {{ $small portal(20); self.solid = 2; self.movetype = 5; \
         self.velocity = '1000 0 0'; }};\n",
        PORTAL.replace("SHOWN", "")
    );
    let run = level(&source, LoadOptions::default());
    let line = "PR_ExecuteProgram: NULL function from exe\n";
    assert_eq!(console(&run).matches(line).count(), 2, "{}", console(&run));
}

// spec FTEBI-21.25: out of a liquid too, and the setting may name no sound
// spec FTEBI-21.27: and so for a landing, but only after a fall faster than 80
// spec PRULE-2.12: the settings name the sounds
#[test]
fn settings_name_the_sounds_of_movers() {
    let wet =
        "void() ticker = { $small self.solid = 2; self.movetype = 6; self.watertype = -3; };\n";
    let heavy = "void() ticker = { $large self.solid = 3; self.movetype = 4; \
        self.velocity = '0 0 -300'; };\n";
    let light = "void() ticker = { $large self.solid = 3; self.movetype = 4; \
        setorigin(self, '0 0 24.5'); };\n";
    for (source, name, sample, expected) in [
        (wet, "sv_sound_watersplash", "a.wav", 1),
        (wet, "sv_sound_watersplash", "", 0),
        (heavy, "sv_sound_land", "a.wav", 1),
        (heavy, "sv_sound_land", "", 0),
        (light, "sv_sound_land", "a.wav", 0),
    ] {
        let mut run = level(source, with_settings(&[(name, sample)]));
        run.frames(5, 0.1).unwrap();
        let found = samples(&mut run);
        let found = found
            .iter()
            .filter(|found| *found == sample || found.is_empty());
        assert_eq!(found.count(), expected, "{name} {sample:?}");
    }
}

// spec PRULE-2.5: a corpse falls once what it lay on is removed, unless the setting says not to
#[test]
fn a_corpse_falls_when_its_ground_is_gone() {
    let fell = |setting: &str| {
        let run = level(
            "void() ticker = { $small self.solid = 2; self.movetype = 6; self.flags = 512; \
             self.groundentity = spawn(); remove(self.groundentity); };\n",
            with_settings(&[("sv_gameplayfix_noairborncorpse", setting)]),
        );
        run.world.vector(TICKER, "origin")[2] < 50.0
    };
    assert_eq!([fell("1"), fell("0")], [true, false]);
}

/// A builtin that only the re-release's programs declare.
const RERELEASE: &str = "void(entity e, string s, ...) sv_centerprint = #90;\n\
    void() says = { sv_centerprint(self, \"\"); };\n";

// spec PRULE-2.6: what bounces without falling falls in a program for the re-release
// spec PRULE-2.10: whose pushers do not turn
// spec FTEBI-21.32: as they do in any other
#[test]
fn the_rereleases_programs_keep_its_rules() {
    let source = "void() ticker = { $small self.solid = 2; self.movetype = 11; \
        local entity was = self; self = spawn(); $small self.movetype = 7; self.solid = 2; \
        setorigin(self, '-300 0 50'); pushmove(self, '0 0 0', '0 30 0'); \
        was.health = self.angles_y; self = was; };\n";
    for (more, falls, turned) in [("", false, 30.0), (RERELEASE, true, 0.0)] {
        let run = level(&format!("{more}{source}"), LoadOptions::default());
        assert_eq!(run.world.vector(TICKER, "velocity")[2] < 0.0, falls);
        assert_eq!(run.world.float(TICKER, "health"), turned);
    }
}

// spec FTEBI-21.26: `MOVETYPE_BOUNCEMISSILE` keeps its speed, or half of it in a program for the
// re-release
// spec PRULE-2.4: where half the gravity pulls it
#[test]
fn the_rereleases_missiles_bounce_as_its_grenades_do() {
    let source = "void() ticker = { $small self.solid = 2; self.movetype = 11; \
        setorigin(self, self.origin); self.velocity = '0 0 -1000'; };\n";
    for (more, rise) in [("", 1000.0), (RERELEASE, 520.0)] {
        let run = level(&format!("{more}{source}"), LoadOptions::default());
        let found = run.world.vector(TICKER, "velocity")[2];
        assert!((found - rise).abs() < 0.01, "{found}");
    }
}

// spec FTEBI-21.17: what walks and is no player goes where its velocity takes it
#[test]
fn a_walker_that_is_no_player_walks() {
    let run = level(
        "void() ticker = { $large self.solid = 3; self.movetype = 3; \
         setorigin(self, self.origin); self.velocity = '100 0 0'; };\n",
        LoadOptions::default(),
    );
    assert!(run.world.vector(TICKER, "origin")[0] > 5.0);
}

// spec FTEBI-22.6: in Hexen II a monster that flies steps as a walker does while it hunts a face or
// keeps its height
#[test]
fn hexen2s_fliers_may_step_as_walkers() {
    for (flags, steps) in [
        (1, 1.0),
        (1 | 65_536, 0.0),
        (1 | 131_072, 0.0),
        (2 | 65_536, 0.0),
    ] {
        let source = format!(
            "float(float yaw, float dist) walkmove = #32;\n\
             void() ticker = {{ self.movetype = 4; self.solid = 3; self.frags = 7; \
             self.flags = {flags}; setsize(self, '-16 -16 -24', '16 16 32'); \
             setorigin(self, self.origin); self.health = walkmove(0, 10); }};\n"
        );
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            ..LoadOptions::default()
        };
        let entities = entity("ticker", "0 0 90", "");
        let run = hexen2_with(&hexen2_ledge(), &source, &entities, Vec::new(), options);
        assert_eq!(
            run.world.float(marked(&run.world), "health"),
            steps,
            "{flags}"
        );
    }
}

// spec FTEBI-21.28: sixteen of a chain move, and are linked where they are
// spec PRULE-2.18: in Quake too
#[test]
fn sixteen_of_a_chain_move() {
    let mut run = level(
        ".entity movechain;\n.void() chainmoved;\nfloat told;\n\
         void() tells = { told = told + 1; };\n\
         void() ticker = { $small self.movetype = 8; local entity last = self; local float i; \
         for (i = 0; i < 20; i++) { local entity e = spawn(); e.solid = 2; e.chainmoved = tells; \
         setorigin(e, '0 0 50'); last.movechain = e; last = e; } \
         self.velocity = '100 0 0'; };\n",
        LoadOptions::default(),
    );
    run.frames(1, 0.1).unwrap();
    let edicts = run.world.machine.edicts().num_edicts();
    let moved = (TICKER + 1..edicts)
        .filter(|n| run.world.vector(*n, "origin")[0] > 15.0)
        .inspect(|n| assert!(run.world.vector(*n, "absmin")[0] > 10.0))
        .count();
    assert_eq!(moved, 16);
}

// spec FTEBI-21.31: a push takes 8192 entities along
#[test]
fn a_push_takes_so_many_along() {
    let run = level(
        "void() ticker = { $small self.movetype = 7; local float i; \
         for (i = 0; i < 8200; i++) { local entity e = spawn(); e.movetype = 5; e.flags = 512; \
         e.groundentity = self; \
         setorigin(e, [0, i - 4096, 0]); } pushmove(self, '8 0 0', '0 0 0'); };\n",
        LoadOptions::default(),
    );
    let edicts = run.world.machine.edicts().num_edicts();
    let moved = (TICKER + 1..edicts)
        .filter(|n| run.world.vector(*n, "origin")[0] > 7.0)
        .count();
    assert_eq!(moved, 8192);
}

// spec PRULE-2.4: what has no `gravitydir` falls the program's way
#[test]
fn a_program_says_which_way_all_falls() {
    let run = level(
        "vector global_gravitydir = '1 0 0';\n\
         void() ticker = { $small self.solid = 2; self.movetype = 6; };\n",
        LoadOptions::default(),
    );
    assert_eq!(run.world.vector(TICKER, "velocity"), [80.0, 0.0, 0.0]);
}

// spec FTEBI-21.65: `newmis` runs first, for 0.05 seconds, and only while the setting is on
#[test]
fn a_new_missile_runs_when_the_setting_says_so() {
    for (setting, moved) in [("1", 5.0), ("0", 10.0)] {
        let mut run = level(
            "entity newmis;\nvoid() StartFrame = { newmis = nextent(nextent(world)); };\n\
             void() ticker = { self.movetype = 8; self.velocity = '100 0 0'; };\n",
            with_settings(&[("sv_gameplayfix_multiplethinks", setting)]),
        );
        let before = run.world.vector(TICKER, "origin")[0];
        run.frames(1, 0.1).unwrap();
        let after = run.world.vector(TICKER, "origin")[0];
        assert!(
            (after - before - moved).abs() < 0.01,
            "{setting}: {}",
            after - before
        );
    }
}

// spec FTEBI-22.9: a goal that is as far along each axis is gone to along either
#[test]
fn a_monster_draws_which_way_to_go_first() {
    let run = level(
        "void() ticker = { $large self.solid = 3; self.movetype = 4; self.yaw_speed = 360; \
         local entity post = spawn(); post.solid = 2; setsize(post, '0 0 0', '16 16 60'); \
         setorigin(post, '18 18 0'); self.goalentity = spawn(); \
         setorigin(self.goalentity, '100 100 24'); local float i; \
         for (i = 0; i < 40; i++) { setorigin(self, '0 0 24'); self.flags = 512; \
         self.ideal_yaw = 45; movetogoal(8); if (self.origin_x > 4) self.frags = self.frags + 1; \
         if (self.origin_y > 4) self.health = self.health + 1; } };\n",
        LoadOptions::default(),
    );
    let (along_x, along_y) = (
        run.world.float(TICKER, "frags"),
        run.world.float(TICKER, "health"),
    );
    assert!(along_x > 5.0 && along_y > 5.0, "{along_x} {along_y}");
    assert_eq!(along_x + along_y, 40.0);
}

// spec FTEBI-21.67: a push by nothing leaves what is stuck where it is
#[test]
fn a_push_by_nothing_is_blocked_by_what_is_stuck() {
    let run = level(
        "void() ticker = { $large self.solid = 2; self.movetype = 7; \
         setorigin(self, self.origin); local entity was = self; self = spawn(); $large \
         self.solid = 2; self.movetype = 5; self.frags = 7; setorigin(self, was.origin); \
         self = was; self.health = 1 + pushmove(self, '0 0 0', '0 0 0'); };\n",
        LoadOptions::default(),
    );
    assert_eq!(run.world.float(TICKER, "health"), 1.0);
    let stuck = marked(&run.world);
    assert_eq!(run.world.vector(stuck, "origin"), [0.0, 0.0, 50.0]);
}

// spec FTEBI-21.67: the height of a step is the setting's from the time it is set
// spec FTEBI-22.6: and 18 when that is empty
// spec PRULE-2.30: down as well as up
#[test]
fn a_program_sets_how_high_a_step_is() {
    let run = level(
        "void() ticker = { $large self.solid = 3; self.movetype = 4; self.flags = 512 | 1024; \
         setorigin(self, '110 0 24'); self.health = walkmove(0, 10); \
         self.armorvalue = self.origin_z; self.flags = 512; setorigin(self, '110 0 24'); \
         cvar_set(\"pm_stepheight\", \"40.9\"); self.frags = walkmove(0, 10); };\n",
        LoadOptions::default(),
    );
    // With a step of 18 it goes over the edge, for it may, and stays as high as it was.
    assert_eq!(run.world.float(TICKER, "armorvalue"), 24.0);
    assert_eq!(run.world.float(TICKER, "health"), 1.0);
    assert_eq!(run.world.float(TICKER, "frags"), 1.0);
    assert!(run.world.vector(TICKER, "origin")[2] < 0.0);
}

// spec FTEBI-22.9: a monster steps on towards its goal
// spec FTEBI-22.8: and only turns while it faces another way
#[test]
fn a_monster_goes_to_its_goal_once_it_faces_it() {
    for (facing, turned, stepped) in [(0.0, 0.0, 8.0), (40.0, 20.0, 8.0), (180.0, 200.0, 0.0)] {
        let source = format!(
            "void() ticker = {{ $large self.solid = 3; self.movetype = 4; self.flags = 512; \
             setorigin(self, '-200 0 24'); self.goalentity = spawn(); \
             setorigin(self.goalentity, '50 0 24'); self.yaw_speed = 20; \
             self.angles_y = {facing}; movetogoal(8); }};\n"
        );
        let run = level(&source, LoadOptions::default());
        assert_eq!(run.world.vector(TICKER, "origin")[0], -200.0 + stepped);
        let yaw = run.world.vector(TICKER, "angles")[1];
        assert!((yaw - turned).abs() < 0.01, "{facing}: {yaw}");
    }
}

// spec PRULE-2.28: an entity that has nothing to think is told of, and there may be no `StartFrame`
#[test]
fn a_program_may_lack_what_the_engine_calls() {
    let mut run = level(
        "void() ticker = { self.nextthink = time + 0.01; };\n",
        LoadOptions::default(),
    );
    let line = "SSQC entity \"ticker\" has nextthink with no think function\n";
    assert!(console(&run).contains(line), "{}", console(&run));
    run.set_raw_global("StartFrame", 0);
    run.frames(1, 0.1).unwrap();
}

// spec WORLD-10.7: what the engine calls by name is looked for again in a program loaded again
#[test]
fn a_program_loaded_again_has_its_own_end_frame() {
    let source = |before: &str, step: &str| {
        format!(
            "{before}void() EndFrame = {{ local entity e = nextent(nextent(world)); \
             e.frags = e.frags + {step}; }};\nvoid() ticker = {{}};\n"
        )
    };
    let mut run = level(&source("", "1"), LoadOptions::default());
    let before = run.world.float(TICKER, "frags");
    // `another` has the number that `EndFrame` had.
    let text = source("void() another = {};\n", "10");
    let new = compile_for_fteqw(&format!("{CALLS}{text}"));
    let old = core::mem::replace(&mut run.progs, new);
    let old = Progs::read(&old).unwrap();
    let new = Progs::read(&run.progs).unwrap();
    let _migration = run.world.reload(&old, &new, BuiltinTable::Id).unwrap();
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(TICKER, "frags"), before + 10.0);
}

// spec FTEBI-21.68: `EndFrame` runs for the world once all has moved, at the time the frame ends
#[test]
fn end_frame_runs_last() {
    let run = level(
        "float began;\nvoid() StartFrame = { began = time; };\n\
         void() EndFrame = { if (self || other) return; \
         local entity e = nextent(nextent(world)); e.health = time - began; \
         e.armorvalue = e.origin_x; };\n\
         void() ticker = { $small self.movetype = 8; self.velocity = '100 0 0'; };\n",
        LoadOptions::default(),
    );
    assert!((run.world.float(TICKER, "health") - 0.1).abs() < 1e-5);
    let place = run.world.vector(TICKER, "origin")[0];
    assert!(place > 0.0);
    assert_eq!(run.world.float(TICKER, "armorvalue"), place);
}
