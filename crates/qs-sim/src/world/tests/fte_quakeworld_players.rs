// SPDX-License-Identifier: GPL-3.0-or-later

//! The players of a QuakeWorld program that runs under FTEQW (FTEBI-21, FTEBI-38.10).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::P;
use crate::pmove::MoveCmd;
use crate::run_cmd::fteqw::Turn;
use crate::world::quakeworld::tests::{
    checked_models, first, quake_world_progs_with, settled_with, sign_on,
};
use crate::{LoadOptions, World};

/// What the first client is sent when it gives `text`.
fn says(world: &mut World, progs: &Progs<'_>, text: &str) -> String {
    world.client_command(first(), text);
    world.frame(progs, 0.05).unwrap();
    let packets = world.take_messages(first()).packets.concat();
    String::from_utf8_lossy(&packets).into_owned()
}

/// A settled QuakeWorld world of `progs` under FTEQW, for one player.
pub(crate) fn world_of(progs: &Progs<'_>, settings: &[(&str, &str)]) -> World {
    let settings = settings
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        settings: settings.collect(),
        ..LoadOptions::default()
    };
    settled_with(progs, 1, checked_models(), options)
}

/// A program whose player is an ordinary one with `more` functions.
pub(crate) fn program(more: &str) -> Vec<u8> {
    quake_world_progs_with(
        "",
        &format!(
            "void(entity e, vector min, vector max) setsize = #4;\n\
             void(entity e, vector o) setorigin = #2;\n\
             void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
             self.movetype = 3; self.view_ofs = '0 0 22'; \
             setsize(self, '-16 -16 -24', '16 16 32'); setorigin(self, '0 0 100'); }};\n{more}"
        ),
    )
}

// spec FTEBI-21.45: the last command of a client that sends none goes on, its impulse done once
#[test]
fn a_silent_players_last_command_goes_on() {
    let bytes = program(
        "void() PlayerPreThink = { self.frags = self.frags + frametime; \
         self.armorvalue = self.armorvalue + self.impulse; self.impulse = 0; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.with_call(&progs, |call| {
        let cmd = MoveCmd {
            msec: 10,
            moves: [200, 0, 0],
            impulse: 7,
            ..MoveCmd::default()
        };
        call.client_move(first(), [cmd; 3], 0).unwrap();
    });
    assert_eq!(world.float(P, "armorvalue"), 7.0);
    world.set_float_field(P, "frags", 0.0);
    let from = world.vector(P, "origin")[0];
    for frame in 1_u8..=10 {
        world.frame(&progs, 0.02).unwrap();
        let played = world.float(P, "frags");
        let length = f32::from(frame) * 0.02;
        assert!((played - length).abs() < 0.021, "{frame}: {played}");
    }
    assert!(world.vector(P, "origin")[0] > from, "it walks on");
    assert_eq!(world.float(P, "armorvalue"), 7.0);
}

// spec FTEBI-21.45: the frames of a client that sends nothing run its command as its own do, so it
// goes ever faster
#[test]
fn a_silent_player_speeds_up() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.with_call(&progs, |call| {
        let cmd = MoveCmd {
            msec: 10,
            moves: [200, 0, 0],
            ..MoveCmd::default()
        };
        call.client_move(first(), [cmd; 3], 0).unwrap();
        // The frames take a player over whose command could not run as it came.
        let slot = call.server.clients.get_mut(first()).unwrap();
        slot.fte.commands.turn = Turn::Waits;
        for _ in 0..5 {
            call.server.builtins.engine_mut().clock += 0.02;
            call.server.frames.now += 0.02;
            call.physics(0.02, &[]).unwrap();
        }
    });
    // A command of 10 milliseconds makes it go at 20.
    let speed = world.vector(P, "velocity")[0];
    assert!(speed > 60.0, "{speed}");
}

// spec FTEBI-21.59: as many frames run as bring the server up to its clock, `sv_limittics` at
// most, each `sv_maxtic` long at most and `sv_mintic` at least
#[test]
fn a_server_catches_up_in_frames() {
    let bytes = program(
        "entity(entity e) nextent = #47;\nfloat starts, longest;\n\
         void() StartFrame = { starts = starts + 1; if (frametime > longest) longest = frametime; \
         local entity e; e = nextent(world); e.ammo_shells = starts; e.ammo_nails = longest; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let frames_of = |world: &mut World, length: f64| {
        let before = world.float(P, "ammo_shells");
        world.frame(&progs, length).unwrap();
        world.float(P, "ammo_shells") - before
    };
    let mut world = world_of(&progs, &[]);
    assert_eq!(frames_of(&mut world, 0.5), 1.0, "no client is there");
    sign_on(&mut world, &progs, first(), "\\name\\a");
    assert_eq!(frames_of(&mut world, 0.05), 1.0);
    assert_eq!(frames_of(&mut world, 0.25), 3.0);
    assert_eq!(frames_of(&mut world, 0.9), 3.0);
    assert_eq!(
        frames_of(&mut world, 0.05),
        1.0,
        "the rest of it is not made up for"
    );
    assert!((world.float(P, "ammo_nails") - 0.1).abs() < 0.0001);

    let mut slow = world_of(&progs, &[("sv_mintic", "0.05")]);
    // The level begins with its clock a frame ahead.
    frames_of(&mut slow, 0.0);
    let runs = [0.02, 0.02, 0.02, 0.02].map(|length| frames_of(&mut slow, length));
    assert_eq!(runs, [0.0, 0.0, 1.0, 0.0]);
}

// spec FTEBI-21.59: a part of time is left for the next frame when it is under `sv_mintic`, and cut
// in parts only when it is over `sv_maxtic`
#[test]
fn a_frame_lasts_as_long_as_it_may() {
    let bytes = program(
        "entity(entity e) nextent = #47;\nvoid() StartFrame = { local entity e; \
         e = nextent(world); e.frags = e.frags * 100 + frametime * 64; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    // How long each frame is, in parts of 64 of a second, as the digits of a number. Its clock is
    // ahead by `ahead`.
    let frames = |settings: &[(&str, &str)], ahead: f64, length: f64| {
        let mut world = world_of(&progs, settings);
        sign_on(&mut world, &progs, first(), "\\name\\a");
        world.server.builtins.engine_mut().clock = 8.0;
        world.server.frames.ran_to = 8.0 - ahead;
        world.set_float_field(P, "frags", 0.0);
        world.frame(&progs, length).unwrap();
        (world.float(P, "frags"), world.server.frames.ran_to)
    };
    let least = [("sv_mintic", "0.0625"), ("sv_maxtic", "0.125")];
    assert_eq!(frames(&least, 0.0, 0.0625), (4.0, 8.0625));
    assert_eq!(frames(&least, 0.0, 0.046_875), (0.0, 8.0));
    assert_eq!(frames(&least, 0.0, 0.125), (8.0, 8.125));
    assert_eq!(frames(&least, 0.0, 0.1875), (804.0, 8.1875));
    assert_eq!(frames(&least, -1.0, 0.0625), (0.0, 8.0625));
    let once = [least[0], least[1], ("sv_limittics", "1")];
    assert_eq!(frames(&once, 0.0, 0.25), (808.0, 8.25));
    assert_eq!(frames(&once, 0.0, 0.5), (8.0, 8.5));
    let any = [("sv_mintic", "0"), ("sv_maxtic", "0")];
    assert_eq!(frames(&any, 0.0, 0.5), (32.0, 8.5));
}

// spec FTEBI-21.59: a level begins with its clock a frame ahead
#[test]
fn a_level_begins_a_frame_behind_its_clock() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let world = world_of(&progs, &[]);
    let ahead = world.server.builtins.engine().clock - world.server.frames.ran_to;
    assert!((ahead - 0.1).abs() < 0.0001, "{ahead}");
}

// spec FTEBI-25.12: a player whom the frames move answers with its moves too, and does not go there
#[test]
fn a_player_of_the_frames_answers_a_question() {
    let bytes = program(
        ".vector movement;\n\
         void(entity e, string s, float choices) ex_prompt = #0;\n\
         void(entity e, string s, float impulse) ex_promptchoice = #0;\n\
         void() asks = { ex_prompt(self, \"Which?\", 2); ex_promptchoice(self, \"One\", 11); \
         ex_promptchoice(self, \"Two\", 12); };\n\
         void() PlayerPreThink = { if (!self.armortype) { self.armortype = 1; asks(); } };\n\
         void() PlayerPostThink = { if (self.impulse) self.frags = self.impulse; \
         self.impulse = 0; self.movedir = self.movedir + self.movement; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[("sv_nqplayerphysics", "1")]);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.frame(&progs, 0.05).unwrap();
    for moves in [[-200, 0, 0], [0; 3], [0, 200, 0], [0; 3]] {
        world.with_call(&progs, |call| {
            let cmd = MoveCmd {
                msec: 50,
                moves,
                ..MoveCmd::default()
            };
            call.client_move(first(), [cmd; 3], 0).unwrap();
        });
        world.frame(&progs, 0.05).unwrap();
    }
    assert_eq!(world.vector(P, "movedir"), [0.0; 3]);
    assert_eq!(world.float(P, "frags"), 12.0);
}

// spec FTEBI-21.49: with `sv_brokenmovetypes` a spectator is QuakeWorld's own, which stays where it
// is as it slows down, as its client has it
#[test]
fn a_spectator_slows_down_in_its_place() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    for setting in ["0", "1"] {
        let mut world = world_of(&progs, &[("sv_brokenmovetypes", setting)]);
        sign_on(&mut world, &progs, first(), "\\name\\a\\spectator\\1");
        let from = world.vector(P, "origin");
        world.with_call(&progs, |call| {
            call.set_vector(P, "velocity", [300.0, 0.0, 0.0].into());
            let cmd = MoveCmd {
                msec: 50,
                ..MoveCmd::default()
            };
            call.client_move(first(), [cmd; 3], 0).unwrap();
        });
        assert_eq!(world.vector(P, "origin"), from, "{setting}");
    }
}

// spec QW-5.3: the frame of id's server leaves a client to its packets
#[test]
fn a_frame_of_ids_leaves_the_clients() {
    let bytes = program("void() thinks = { self.frags = 1; };");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::QuakeWorld).unwrap(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 1, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.with_call(&progs, |call| {
        let thinks = call.function_named(b"thinks");
        call.set_entity_raw(P, "think", thinks);
        call.set_float(P, "nextthink", 0.01);
        call.physics(0.05, &[]).unwrap();
    });
    assert_eq!(world.float(P, "frags"), 0.0);
}

// spec FTEBI-21.42: bit 2 is `button1` in a program for QuakeWorld, while `pr_allowbutton1` is on
#[test]
fn a_quakeworld_program_has_button1() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let id = first();
    for (allowed, pressed) in [("1", 1.0), ("0", 0.0)] {
        let mut world = world_of(&progs, &[("pr_allowbutton1", allowed)]);
        sign_on(&mut world, &progs, id, "\\name\\a");
        world.with_call(&progs, |call| {
            let cmd = MoveCmd {
                msec: 20,
                buttons: 4,
                ..MoveCmd::default()
            };
            call.client_move(id, [cmd; 3], 0).unwrap();
        });
        assert_eq!(world.float(P, "button1"), pressed);
    }
}

// spec FTEBI-21.57: the entity of a client of a QuakeWorld program starts empty
// spec FTEBI-21.58: a spectator starts at the first `info_player_start`
#[test]
fn a_spectator_enters_by_its_own_function() {
    let bytes = program(
        "entity() spawn = #14;\nentity(entity e) nextent = #47;\n\
         float made;\n\
         void() StartFrame = { local entity e; if (made) return; made = 1; e = nextent(world); \
         e.armorvalue = 7; e = spawn(); e.classname = \"info_player_start\"; \
         e.origin = '10 20 50'; e = spawn(); e.classname = \"info_player_start\"; };\n\
         void() SpectatorConnect = { self.frags = 5; self.ammo_shells = self.armorvalue; };\n\
         void() ClientConnect = { self.frags = 6; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    sign_on(&mut world, &progs, first(), "\\name\\a\\spectator\\1");
    assert_eq!(world.float(P, "frags"), 5.0);
    assert_eq!(world.float(P, "ammo_shells"), 0.0);
    assert_eq!(world.float(P, "movetype"), 8.0);
    assert_eq!(world.vector(P, "origin"), [10.0, 20.0, 50.0]);
    assert_eq!(world.vector(P, "view_ofs"), [0.0, 0.0, 22.0]);
}

// spec FTEBI-38.10: a QuakeWorld player may also move in six directions or walk on walls, when
// cheats are allowed
#[test]
fn quakeworld_has_two_cheats_more() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[("sv_cheats", "1")]);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let mut turns = |command, on: &str, off: &str| {
        let walks = world.float(P, "movetype");
        let heard = says(&mut world, &progs, command);
        assert!(heard.contains(on), "{heard}");
        assert_ne!(world.float(P, "movetype").to_bits(), walks.to_bits());
        let heard = says(&mut world, &progs, command);
        assert!(heard.contains(off), "{heard}");
        assert_eq!(world.float(P, "movetype"), walks);
    };
    turns("6dof", "6dof mode ON\n", "6dof mode OFF\n");
    turns("spiderpig", "does whatever a", "Spider-Pig, Spider-Pig!\n");
}
