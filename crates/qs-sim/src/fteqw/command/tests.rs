// SPDX-License-Identifier: GPL-3.0-or-later

//! The players of a QuakeWorld program that runs under FTEQW.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Game, OpcodeSet, Progs, ReadOptions};

use super::LONGEST_IDLE;
use crate::clients::ClientId;
use crate::clients::connection::NetAdr;
use crate::world::World;
use crate::world::quakeworld::tests::{
    checked_models, quake_world_progs_with, settled_with, sign_on,
};
use crate::world::tests::P;
use crate::{EngineProfile, LoadOptions, UserCmd};

/// A settled QuakeWorld world of `progs` under FTEQW, for one player.
fn world_of(progs: &Progs<'_>, settings: &[(&str, &str)]) -> World {
    world_for(progs, 1, settings)
}

/// [`world_of`] for `players`.
pub(in crate::fteqw) fn world_for(
    progs: &Progs<'_>,
    players: i32,
    settings: &[(&str, &str)],
) -> World {
    let settings = settings
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        settings: settings.collect(),
        ..LoadOptions::default()
    };
    settled_with(progs, players, checked_models(), options)
}

/// A program whose player is an ordinary one with `more` functions.
pub(in crate::fteqw) fn program(more: &str) -> Vec<u8> {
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
        "void() PlayerPreThink = { self.frags = self.frags + 1; \
         self.armorvalue = self.armorvalue + self.impulse; self.impulse = 0; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    let id = ClientId::FIRST;
    sign_on(&mut world, &progs, id, "\\name\\a");
    let mut idle_for = |waited| {
        for field in ["frags", "armorvalue"] {
            world.set_float_field(P, field, 0.0);
        }
        world.with_call(&progs, |call| {
            let now = call.milliseconds();
            let client = call.commanded(id);
            client.independent = false;
            client.ran = now.checked_sub(waited).unwrap();
            call.run_idle_player(id).unwrap();
            assert_eq!(
                call.commanded(id).ran,
                if waited > 12 { now } else { now - waited }
            );
        });
        (world.float(P, "frags"), world.float(P, "armorvalue"))
    };
    assert_eq!(idle_for(12), (0.0, 0.0));
    assert_eq!(idle_for(13), (1.0, 0.0));
    // A quarter of a second is run in halves of halves of halves, and no more than that is.
    let (longest, _) = idle_for(LONGEST_IDLE);
    assert_eq!(longest, 8.0);
    assert_eq!(idle_for(LONGEST_IDLE * 2).0, longest);
    world.with_call(&progs, |call| {
        call.commanded(id).last.cmd = UserCmd {
            impulse: 7,
            ..UserCmd::default()
        };
    });
    let mut idle_again = || {
        world.set_float_field(P, "armorvalue", 0.0);
        world.with_call(&progs, |call| {
            let now = call.milliseconds();
            let client = call.commanded(id);
            client.independent = false;
            client.ran = now.checked_sub(20).unwrap();
            call.run_idle_player(id).unwrap();
        });
        world.float(P, "armorvalue")
    };
    assert_eq!(idle_again(), 7.0);
    assert_eq!(idle_again(), 0.0);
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
    sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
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

// spec FTEBI-21.42: bit 2 is `button1` in a program for QuakeWorld, while `pr_allowbutton1` is on
#[test]
fn a_quakeworld_program_has_button1() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let id = ClientId::FIRST;
    for (allowed, pressed) in [("1", 1.0), ("0", 0.0)] {
        let mut world = world_of(&progs, &[("pr_allowbutton1", allowed)]);
        sign_on(&mut world, &progs, id, "\\name\\a");
        world.with_call(&progs, |call| {
            let cmd = UserCmd {
                buttons: 4,
                ..UserCmd::default()
            };
            let time = call.clock() + 0.02;
            call.command_fteqw(id, cmd, time).unwrap();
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
    sign_on(
        &mut world,
        &progs,
        ClientId::FIRST,
        "\\name\\a\\spectator\\1",
    );
    assert_eq!(world.float(P, "frags"), 5.0);
    assert_eq!(world.float(P, "ammo_shells"), 0.0);
    assert_eq!(world.float(P, "movetype"), 8.0);
    assert_eq!(world.vector(P, "origin"), [10.0, 20.0, 50.0]);
    assert_eq!(world.vector(P, "view_ofs"), [0.0, 0.0, 22.0]);
}

/// What the console printed since the last call.
pub(in crate::fteqw) fn printed(world: &mut World) -> String {
    let lines = world.take_console_output().concat();
    String::from_utf8_lossy(&lines).into_owned()
}

/// What the first client was sent, and what the console printed, when the client gives `text`.
fn says(world: &mut World, progs: &Progs<'_>, text: &str) -> (String, String) {
    world.client_command(ClientId::FIRST, text);
    world.frame(progs, 0.05).unwrap();
    let packets = world.take_messages(ClientId::FIRST).packets.concat();
    let heard = String::from_utf8_lossy(&packets).into_owned();
    (heard, printed(world))
}

/// Another computer's address.
const OUTSIDE: NetAdr = NetAdr::new([10, 0, 0, 7], 27_001);

/// What the console prints when a packet of `text` comes from [`OUTSIDE`].
fn told(world: &mut World, progs: &Progs<'_>, text: &str) -> String {
    let packet = [&[u8::MAX; 4], text.as_bytes()].concat();
    world.send_connectionless(OUTSIDE, packet);
    world.frame(progs, 0.05).unwrap();
    printed(world)
}

// spec FTEBI-38.7: the program is given a packet that the server does not know, and the server
// says that it is bad when the program does not read it
#[test]
fn a_program_reads_a_packet_the_server_does_not_know() {
    let bytes = program(
        "void(string s) conprint = #339;\n\
         float(string from, string text) SV_ParseConnectionlessPacket = {\n\
         conprint(from); conprint(\" sent \"); conprint(text); conprint(\"\\n\");\n\
         if (self != world) conprint(\"known\\n\");\n\
         if (text == \"mine\") return 1; return 0; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    printed(&mut world);
    let read = told(&mut world, &progs, "mine");
    assert_eq!(read, "10.0.0.7:27001 sent mine");
    let unread = told(&mut world, &progs, "other");
    assert!(unread.starts_with("10.0.0.7:27001 sent other"), "{unread}");
    assert!(unread.contains("bad connectionless packet"), "{unread}");
    let known = told(&mut world, &progs, "ping");
    assert_eq!(known, "", "the server's own");
}

// spec FTEBI-38.3: UserCmd does a command that the engine does not know, but never `admin`
#[test]
fn a_quakeworld_program_does_the_commands_the_engine_does_not_know() {
    let bytes = program(
        "void(string s) conprint = #339;\n\
         float(string text) UserCmd = { conprint(\"asked \"); conprint(text); \
         conprint(\"\\n\"); if (text == \"mine now\") return 1; return 0; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[]);
    sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
    printed(&mut world);
    let (_, console) = says(&mut world, &progs, "mine now");
    assert_eq!(console, "asked mine now");
    let (heard, console) = says(&mut world, &progs, "other");
    assert!(console.contains("asked other"), "{console}");
    assert!(format!("{heard}{console}").contains("Bad user command: other"));
    let (_, console) = says(&mut world, &progs, "admin");
    assert!(!console.contains("asked"), "{console}");
}

// spec FTEBI-38.10: a QuakeWorld player may also move in six directions or walk on walls, when
// cheats are allowed
#[test]
fn quakeworld_has_two_cheats_more() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, &[("sv_cheats", "1")]);
    sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
    let mut turns = |command, on: &str, off: &str| {
        let walks = world.float(P, "movetype");
        let (heard, _) = says(&mut world, &progs, command);
        assert!(heard.contains(on), "{heard}");
        assert_ne!(world.float(P, "movetype").to_bits(), walks.to_bits());
        let (heard, _) = says(&mut world, &progs, command);
        assert!(heard.contains(off), "{heard}");
        assert_eq!(world.float(P, "movetype"), walks);
    };
    turns("6dof", "6dof mode ON\n", "6dof mode OFF\n");
    turns("spiderpig", "does whatever a", "Spider-Pig, Spider-Pig!\n");
}
