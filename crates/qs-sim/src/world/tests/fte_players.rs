// SPDX-License-Identifier: GPL-3.0-or-later

//! The players of a program that runs under FTEQW: what moves them, what they start with and what
//! a command tells the program (FTEBI-21).

use qc_progs::{Engine, Progs, ReadOptions};
use qs_bsp::ClipNode;
use qs_units::Vec3;

use super::{
    P, PLAYER_SIZE, Running, compile_for_fteqw, ledge, ledge_over, moved, quake_on, running_from,
};
use crate::fixtures::{CONTENTS_SOLID, MapSpec, node, plane};
use crate::player::angle_vectors;
use crate::pmove::Crossing;
use crate::{KeyFocus, LoadOptions, MaxPlayers, UserCmd};

/// The contents of a ladder, which FTE reads in a map of Half-Life's.
const CONTENTS_LADDER: i32 = -16;

/// How long the tests' frames are.
const TIC: f64 = 0.05;

/// How the player of a test enters and what its program does.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spec<'a> {
    /// What `PutClientInServer` does after it has made an ordinary player.
    pub(crate) put: &'a str,
    /// What `PlayerPreThink` does.
    pub(crate) pre: &'a str,
    /// The rest of the program.
    pub(crate) more: &'a str,
    pub(crate) settings: &'a [(&'a str, &'a str)],
}

impl Spec<'_> {
    pub(crate) fn on(self, map: &MapSpec) -> Running {
        self.with(map, LoadOptions::default())
    }

    pub(crate) fn with(self, map: &MapSpec, options: LoadOptions) -> Running {
        let mut run = self.loaded(map, options);
        run.connect();
        run
    }

    /// The world of the program, with no player yet.
    pub(crate) fn loaded(self, map: &MapSpec, options: LoadOptions) -> Running {
        let Self {
            put,
            pre,
            more,
            settings,
        } = self;
        let options = LoadOptions {
            profile: quake_on(Engine::Fteqw),
            settings: settings
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..options
        };
        let progs = compile_for_fteqw(&format!(
            "{more}\nvoid() PutClientInServer = {{ self.health = 100; self.solid = 3; \
             self.movetype = 3; self.view_ofs = '0 0 22'; {PLAYER_SIZE} {put} }};\n\
             void() PlayerPreThink = {{ {pre} }};\n"
        ));
        running_from(map, progs, "", Vec::new(), options)
    }
}

/// Moves of a client's commands and not of the frames.
pub(crate) const BY_COMMANDS: [(&str, &str); 1] = [("sv_nqplayerphysics", "0")];

fn ahead(speed: f32) -> UserCmd {
    UserCmd {
        forward: speed,
        ..UserCmd::default()
    }
}

/// The player's feet over the pit of [`ledge_over`] in a moment.
const AT_THE_EDGE: &str = "setorigin(self, '90 0 24');";

/// What the ordinary player of `put` and `pre` has in `field` after a frame with `cmd`.
fn after_a_frame(spec: Spec<'_>, map: &MapSpec, cmd: UserCmd, field: &str) -> f32 {
    moved(&mut spec.on(map), cmd, 1, TIC).float(P, field)
}

// spec FTEBI-21.16: what moves the players
// spec FTEBI-21.44: a command longer than 50 milliseconds is done in halves
#[test]
fn the_program_and_the_game_say_what_moves_a_player() {
    // A command of a tenth of a second thinks twice, and a frame once.
    let thinks = |more, slots| {
        let spec = Spec {
            pre: "self.frags = self.frags + 1;",
            more,
            ..Spec::default()
        };
        let options = LoadOptions {
            maxplayers: MaxPlayers::new(slots),
            ..LoadOptions::default()
        };
        let mut run = spec.with(&ledge(), options);
        run.world.set_float_field(P, "frags", 0.0);
        moved(&mut run, ahead(100.0), 1, 2.0 * TIC).float(P, "frags")
    };
    assert_eq!(thinks("", 1), 1.0);
    assert_eq!(thinks("", 2), 2.0);
    assert_eq!(thinks("void() SV_PlayerPhysics = {};", 2), 1.0);

    // The program has both. Its own function for commands comes first, whatever else says.
    let both = Spec {
        more: "void() SV_PlayerPhysics = { self.ammo_shells = 1; };\n\
               void() SV_RunClientCommand = { self.ammo_nails = 1; };",
        ..Spec::default()
    };
    for settings in [&[][..], &[("sv_nqplayerphysics", "1")]] {
        let mut run = Spec { settings, ..both }.on(&ledge());
        run.world.set_float_field(P, "ammo_nails", 0.0);
        let world = moved(&mut run, ahead(100.0), 1, TIC);
        assert_eq!(world.float(P, "ammo_nails"), 1.0);
        assert_eq!(world.float(P, "ammo_shells"), 0.0);
    }
    assert_eq!(thinks("void() SV_RunClientCommand = {};", 1), 1.0);
}

// spec FTEBI-21.38: its last command sets a player's velocity, unless the program does
#[test]
fn a_command_sets_the_velocity_that_a_frame_moves_by() {
    let spec = Spec {
        put: "self.movetype = 8;",
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    let velocity = moved(&mut run, ahead(200.0), 1, TIC).vector(P, "velocity");
    assert!((velocity[0] - 200.0).abs() < 0.01, "{velocity:?}");

    let own = Spec {
        more: "void() SV_PlayerPhysics = { self.velocity = '0 30 0'; };",
        ..spec
    };
    let mut run = own.on(&ledge());
    let world = moved(&mut run, ahead(200.0), 1, TIC);
    assert_eq!(world.vector(P, "velocity"), [0.0, 30.0, 0.0]);
}

// spec FTEBI-21.39: friction is twice as strong for a player whose feet are over a drop
#[test]
fn a_player_at_an_edge_is_slowed_twice_as_much() {
    let slowed_from = |put: &str, map: &MapSpec| {
        let spec = Spec {
            put: &format!("{put} self.flags = self.flags | 512; self.velocity = '200 0 0';"),
            ..Spec::default()
        };
        200.0 - moved(&mut spec.on(map), UserCmd::default(), 1, TIC).vector(P, "velocity")[0]
    };
    let deep = ledge_over(100.0);
    let inside = slowed_from("setorigin(self, '0 0 24');", &deep);
    let edge = slowed_from(AT_THE_EDGE, &deep);
    assert!(inside > 1.0);
    assert!((edge - 2.0 * inside).abs() < 0.01, "{edge} {inside}");
    // The floor of a pit less deep than the look down is no drop.
    let shallow = slowed_from(AT_THE_EDGE, &ledge());
    assert!((shallow - inside).abs() < 0.01, "{shallow} {inside}");
}

// spec FTEBI-21.34: a stuck player goes back to where it last was free, or up to a place near it
#[test]
fn a_stuck_player_is_brought_out() {
    let sunk = Spec {
        put: "setorigin(self, '0 0 20');",
        ..Spec::default()
    };
    let height = |spec: Spec<'_>| {
        let mut run = spec.on(&ledge());
        moved(&mut run, UserCmd::default(), 1, TIC).vector(P, "origin")[2]
    };
    assert!((24.0..25.0).contains(&height(sunk)));
    let too_deep = Spec {
        put: "setorigin(self, '0 0 -20');",
        ..Spec::default()
    };
    assert_eq!(height(too_deep), -20.0);

    let thrown = Spec {
        put: "setorigin(self, '0 0 24'); self.flags = self.flags | 512;",
        pre: "self.frags = self.frags + 1; if (self.frags == 2) self.origin = '0 0 -20';",
        ..Spec::default()
    };
    let mut run = thrown.on(&ledge());
    let world = moved(&mut run, UserCmd::default(), 2, TIC);
    assert!((world.vector(P, "origin")[2] - 24.0).abs() < 1.0);
}

/// A map that is a ladder's contents all over, with a wall at x = 100.
fn ladder() -> MapSpec {
    MapSpec {
        planes: vec![
            plane([1.0, 0.0, 0.0], 100.0, 0),
            plane([1.0, 0.0, 0.0], 84.0, 0),
        ],
        nodes: vec![node(0, [-1, -2])],
        leafs: vec![CONTENTS_SOLID, CONTENTS_LADDER],
        clipnodes: vec![ClipNode {
            planenum: 1,
            children: [CONTENTS_SOLID, CONTENTS_LADDER],
        }],
        ..MapSpec::default()
    }
}

// spec FTEBI-21.35: a player is on a ladder in its contents with a wall within 24 units in front
#[test]
fn a_ladder_needs_a_wall_in_front() {
    let flags_at = |put: &str| {
        let spec = Spec {
            put,
            more: ".float pmove_flags;\n\
                   void() PlayerPostThink = { self.frags = self.pmove_flags; };",
            ..Spec::default()
        };
        after_a_frame(spec, &ladder(), UserCmd::default(), "frags")
    };
    assert_eq!(flags_at("setorigin(self, '70 0 100');"), 2.0);
    assert_eq!(flags_at("setorigin(self, '50 0 100');"), 0.0);
    let away = "setorigin(self, '70 0 100'); self.angles = self.v_angle = '0 180 0';";
    let turned = Spec {
        put: away,
        ..Spec::default()
    };
    let looks_away = UserCmd {
        angles: [0.0, 180.0, 0.0],
        ..UserCmd::default()
    };
    let more = ".float pmove_flags;\n\
                void() PlayerPostThink = { self.frags = self.pmove_flags; };";
    let turned = Spec { more, ..turned };
    assert_eq!(after_a_frame(turned, &ladder(), looks_away, "frags"), 0.0);
}

// spec FTEBI-21.40: a command lasts as long as it is since the last one, in whole milliseconds
// spec FTEBI-21.41: the command is in the `input_` globals
// spec FTEBI-21.43: `SV_RunClientCommand` runs after `PlayerPreThink` and the player's think
#[test]
fn a_program_that_runs_commands_is_told_of_them() {
    let spec = Spec {
        put: "self.think = thinks;",
        pre: "self.armortype = self.armortype * 10 + 1;",
        more: "float input_timelength, input_buttons, input_impulse, input_sequence;\n\
               vector input_angles, input_movevalues;\n\
               void() thinks = { self.armortype = self.armortype * 10 + 2; };\n\
               void() SV_RunClientCommand = { self.armortype = self.armortype * 10 + 3; \
               self.frags = input_timelength; self.ammo_shells = input_buttons; \
               self.ammo_nails = input_impulse; self.ammo_rockets = input_sequence; \
               self.view_ofs = input_angles; self.velocity = input_movevalues; };\n\
               void() PlayerPostThink = { self.armortype = self.armortype * 10 + 4; };",
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    // Entering ends with a command of no time.
    run.world.set_float_field(P, "armortype", 0.0);
    run.world.set_float_field(P, "nextthink", 0.01);
    let cmd = UserCmd {
        angles: [0.0, 90.0, 0.0],
        forward: 100.0,
        side: -30.0,
        up: 20.0,
        buttons: 5,
        impulse: 9,
        ..UserCmd::default()
    };
    let world = moved(&mut run, cmd, 1, 0.075);
    assert_eq!(world.float(P, "armortype"), 1234.0);
    let lasted = world.float(P, "frags");
    assert!((0.074..=0.0751).contains(&lasted), "{lasted}");
    assert!((lasted * 1000.0 - (lasted * 1000.0).round()).abs() < 0.001);
    assert_eq!(world.float(P, "ammo_shells"), 5.0);
    assert_eq!(world.float(P, "ammo_nails"), 9.0);
    assert_eq!(world.vector(P, "view_ofs"), [0.0, 90.0, 0.0]);
    assert_eq!(world.vector(P, "velocity"), [100.0, -30.0, 20.0]);
    let sequence = world.float(P, "ammo_rockets");
    run.frames(1, TIC).unwrap();
    assert_eq!(run.world.float(P, "ammo_rockets"), sequence + 1.0);

    // A command of no time has an impulse all the same.
    let cmd = UserCmd {
        impulse: 3,
        ..UserCmd::default()
    };
    let world = moved(&mut run, cmd, 1, 0.0);
    assert_eq!(world.float(P, "ammo_nails"), 3.0);
    assert_eq!(world.float(P, "frags"), 0.0);
}

// spec FTEBI-21.42: each button is a field of its own; bit 2 is `button3` and not `button1`
#[test]
fn a_programs_buttons_are_the_commands_bits() {
    let pressed = |buttons| {
        let spec = Spec {
            more: ".float button3, button4, button8;\n\
                   void() PlayerPostThink = { self.frags = self.button0 + self.button1 * 10 \
                   + self.button2 * 100 + self.button3 * 1000 + self.button4 * 10000 \
                   + self.button8 * 100000; };",
            settings: &BY_COMMANDS,
            ..Spec::default()
        };
        let cmd = UserCmd {
            buttons,
            ..UserCmd::default()
        };
        after_a_frame(spec, &ledge(), cmd, "frags")
    };
    assert_eq!(pressed(0), 0.0);
    assert_eq!(pressed(1), 1.0);
    assert_eq!(pressed(2), 100.0);
    assert_eq!(pressed(4), 1000.0);
    assert_eq!(pressed(8), 10_000.0);
    assert_eq!(pressed(128), 100_000.0);
}

// spec FTEBI-21.44: the impulse is in the first half alone, and `PlayerPostThink` runs once
#[test]
fn a_long_command_has_one_impulse() {
    let spec = Spec {
        pre: "self.frags = self.frags + 1; self.ammo_shells = self.ammo_shells + self.impulse; \
              self.impulse = 0; self.ammo_nails = self.ammo_nails + frametime;",
        more: "void() PlayerPostThink = { self.ammo_rockets = self.ammo_rockets + 1; };",
        settings: &BY_COMMANDS,
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    for field in ["frags", "ammo_nails", "ammo_rockets"] {
        run.world.set_float_field(P, field, 0.0);
    }
    let cmd = UserCmd {
        impulse: 7,
        ..UserCmd::default()
    };
    let world = moved(&mut run, cmd, 1, 2.0 * TIC);
    assert_eq!(world.float(P, "frags"), 2.0);
    assert_eq!(world.float(P, "ammo_shells"), 7.0);
    assert_eq!(world.float(P, "ammo_rockets"), 1.0);
    assert!((world.float(P, "ammo_nails") - 0.1).abs() < 0.002);
}

// spec FTEBI-21.53: a player that keeps the button down jumps once
#[test]
fn a_held_button_is_one_jump() {
    let mut run = JUMPS.on(&ledge());
    let held = UserCmd {
        buttons: 2,
        ..UserCmd::default()
    };
    // It is up for most of a second, and another jump would begin at once.
    let world = moved(&mut run, held, 30, TIC);
    assert_eq!(world.vector(P, "velocity")[2], 0.0);
    assert!(world.float(P, "flags").rem_euclid(1024.0) >= 512.0);
    moved(&mut run, UserCmd::default(), 1, TIC);
    let world = moved(&mut run, held, 1, TIC);
    assert!(world.vector(P, "velocity")[2] > 100.0);
}

/// A player on the floor who may jump, as Quake's own program lets it: `PlayerJump`.
const JUMPS: Spec<'_> = Spec {
    put: "setorigin(self, '0 0 24'); self.flags = self.flags | 4096 | 512; \
          self.velocity = '300 0 0';",
    pre: "if (self.button2) if (self.flags & 512) if (self.flags & 4096) { \
          self.flags = self.flags - 4096; self.velocity_z = self.velocity_z + 270; }",
    more: "",
    settings: &BY_COMMANDS,
};

// spec FTEBI-21.44: the engine jumps, and what the program adds for its own jump is taken off
// spec FTEBI-21.47: a player jumps before the ground slows it
#[test]
fn a_jump_is_the_engines_and_comes_before_friction() {
    let after = |buttons| {
        let cmd = UserCmd {
            buttons,
            ..UserCmd::default()
        };
        moved(&mut JUMPS.on(&ledge()), cmd, 1, 0.02).vector(P, "velocity")
    };
    let [across, _, up] = after(2);
    assert_eq!(across, 300.0);
    assert!((200.0..=270.0).contains(&up), "{up}");
    let [across, _, up] = after(0);
    assert!(across < 299.0, "{across}");
    assert_eq!(up, 0.0);
}

// spec FTEBI-21.56: the model of a player on a wall stands on it, and leans the way it looks
#[test]
fn a_model_stands_on_the_wall() {
    let spec = Spec {
        put: "self.gravitydir = '1 0 0'; setorigin(self, '0 0 100');",
        more: ".vector gravitydir;",
        settings: &BY_COMMANDS,
        ..Spec::default()
    };
    let stands = |yaw: f32| {
        let cmd = UserCmd {
            angles: [0.0, yaw, 0.0],
            ..UserCmd::default()
        };
        let run = moved(&mut spec.on(&ledge()), cmd, 1, TIC).vector(P, "angles");
        // A model's pitch is upside down.
        let [pitch, yaw, roll] = run;
        let (ahead, _, up) = angle_vectors([-pitch, yaw, roll]);
        (ahead, up)
    };
    let (ahead, up) = stands(90.0);
    assert!(ahead.y() > 0.999 && up.x() < -0.999, "{ahead:?} {up:?}");
    // It looks halfway off the wall, and leans less than that.
    let (ahead, up) = stands(135.0);
    assert!((-0.7..-0.1).contains(&ahead.x()), "{ahead:?}");
    assert!(up.x() < -0.7, "{up:?}");
}

// spec FTEBI-21.57: a client of a NetQuake program finds what the entity had, and the engine
// sets the rest
// spec FTEBI-21.58: `ClientConnect` runs, then `PutClientInServer`
#[test]
fn a_client_enters_by_the_programs_functions() {
    let spec = Spec {
        put: "self.armortype = self.armortype * 10 + 2;",
        more: ".float gravity, maxspeed;\nentity(entity e) nextent = #47;\n\
               void() worldspawn = { precache_model(\"progs/player.mdl\"); entity e = nextent(world); \
               e.armorvalue = 7; e.frags = 9; };\n\
               void() ClientConnect = { self.armortype = self.armortype * 10 + 1; \
               self.ammo_shells = self.gravity; self.ammo_nails = self.maxspeed; \
               self.ammo_rockets = self.movetype; if (self.netname == \"player\") \
               self.ammo_cells = 1; };",
        ..Spec::default()
    };
    let run = spec.on(&ledge());
    let has = |field| run.world.float(P, field);
    assert_eq!(has("armorvalue"), 7.0);
    assert_eq!(has("frags"), 0.0);
    assert_eq!(has("armortype"), 12.0);
    assert_eq!(has("ammo_shells"), 1.0);
    assert_eq!(has("ammo_nails"), 320.0);
    assert_eq!(has("ammo_rockets"), 8.0);
    assert_eq!(has("ammo_cells"), 1.0);
}

// spec FTEBI-21.58: without `PutClientInServer` a player has its own size and 100 health
#[test]
fn a_program_without_put_client_in_server_has_a_player() {
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let mut run = running_from(&ledge(), compile_for_fteqw(""), "", Vec::new(), options);
    run.set_raw_global("PutClientInServer", 0);
    run.connect();
    assert_eq!(run.world.float(P, "health"), 100.0);
    assert_eq!(run.world.float(P, "movetype"), 8.0);
    assert_eq!(run.world.vector(P, "mins"), [-16.0, -16.0, -24.0]);
    assert_eq!(run.world.vector(P, "maxs"), [16.0, 16.0, 32.0]);
    assert_eq!(run.world.vector(P, "view_ofs"), [0.0, 0.0, 22.0]);
}

/// `spec`'s player on the ledge once the level has settled, which the player comes in after.
fn settled(spec: Spec<'_>) -> Running {
    let mut run = spec.loaded(&ledge(), LoadOptions::default());
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    run.world.settle(&progs).unwrap();
    run.connect();
    run
}

// spec FTEBI-21.60: a level keeps the friction it settled with
#[test]
fn a_level_keeps_its_friction() {
    let speed_with = |put: &str, more: &str| {
        let put = format!("{} {put}", JUMPS.put);
        let spec = Spec {
            put: &put,
            more: &format!("void(string name, string to) cvar_set = #72;\n{more}"),
            ..JUMPS
        };
        moved(&mut settled(spec), UserCmd::default(), 1, TIC).vector(P, "velocity")[0]
    };
    let slowed = speed_with("", "");
    assert!(slowed < 299.0, "{slowed}");
    assert_eq!(speed_with("cvar_set(\"sv_friction\", \"0\");", ""), slowed);
    let at_the_start = "void() worldspawn = { precache_model(\"progs/player.mdl\"); \
                        cvar_set(\"sv_friction\", \"0\"); };";
    assert_eq!(speed_with("", at_the_start), 300.0);
}

// spec FTEBI-21.61: a player is on a grid of eighths, unless `sv_bigcoords` is 1 or the map is
// large
#[test]
fn a_moved_player_is_on_the_grid_of_the_map() {
    let height = |settings: &[(&str, &str)], more: &str| {
        let settings = [&BY_COMMANDS, settings].concat();
        let spec = Spec {
            put: "self.movetype = 5; setorigin(self, '0 0 100.06');",
            more,
            settings: &settings,
            ..Spec::default()
        };
        moved(&mut settled(spec), UserCmd::default(), 1, TIC).vector(P, "origin")[2]
    };
    let empty = [("sv_bigcoords", "")];
    assert_eq!(height(&empty, ""), 100.0);
    assert_eq!(height(&[], ""), 100.06, "it is 1 by itself");
    assert_eq!(height(&[("sv_bigcoords", "0")], ""), 100.0);
    assert_eq!(height(&[("sv_bigcoords", "1")], ""), 100.06);
    let far = "void() worldspawn = { precache_model(\"progs/player.mdl\"); \
               entity e = spawn(); e.origin = '4097 0 0'; };";
    assert_eq!(height(&empty, far), 100.06);
}

// spec FTEBI-21.62: a frame is as long as the host makes it, and the first frames have the step
// height of the setting
#[test]
fn a_short_frame_is_a_frame() {
    let spec = Spec {
        pre: "self.frags = self.frags + 1; self.ammo_shells = frametime;",
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    run.world.set_float_field(P, "frags", 0.0);
    run.frames(3, 0.001).unwrap();
    assert_eq!(run.world.float(P, "frags"), 3.0);
    assert_eq!(run.world.float(P, "ammo_shells"), 0.001);
}

// spec FTEBI-21.40: a command that comes while the game is paused moves nobody
#[test]
fn a_paused_players_command_does_nothing() {
    let moves = |paused| {
        let spec = Spec {
            put: "setorigin(self, '0 0 24');",
            settings: &BY_COMMANDS,
            ..Spec::default()
        };
        let mut run = spec.on(&ledge());
        run.world.server.paused = paused;
        moved(&mut run, ahead(200.0), 2, TIC).vector(P, "velocity")[0] > 0.0
    };
    assert_eq!([false, true].map(moves), [true, false]);
}

// spec FTEBI-21.40: nor does a command think for its player while the keys go to the console
#[test]
fn a_command_waits_for_the_console() {
    let thinks = |focus| {
        let spec = Spec {
            pre: "self.frags = self.frags + 1;",
            settings: &BY_COMMANDS,
            ..Spec::default()
        };
        let mut run = spec.on(&ledge());
        run.world.set_focus(focus);
        run.world.set_float_field(P, "frags", 0.0);
        moved(&mut run, ahead(200.0), 2, TIC).float(P, "frags")
    };
    assert_eq!(
        [KeyFocus::Game, KeyFocus::Elsewhere].map(thinks),
        [2.0, 0.0]
    );
}

/// A portal that sends what goes into it to '200 0 50', turned as `turn` says.
fn portal(turn: &str) -> String {
    format!(
        ".vector(vector, vector) camera_transform;\n\
         vector(vector from, vector facing) far = {{ self.frags = self.frags + 1; {turn} \
         return '200.07 0 50'; }};\n"
    )
}

// spec FTEBI-21.49: a player comes out of a portal at an eighth of a unit, turned as the portal
// turns it, or not at all where it does not fit
#[test]
fn a_portal_turns_a_player() {
    // What goes along x goes along y.
    const SIDEWAYS: &str = "v_forward = '0 1 0' * v_forward_x - '1 0 0' * v_forward_y + \
        '0 0 1' * v_forward_z; v_right = '0 1 0' * v_right_x - '1 0 0' * v_right_y + \
        '0 0 1' * v_right_z;";
    /// What goes down goes along x.
    const TIPPED: &str = "v_up = '-1 0 0' * v_up_z;";
    let crosses = |turn: &str, speed: f32, fits: bool| {
        let more = portal(turn);
        let spec = Spec {
            put: "local entity e = spawn(); e.camera_transform = far; self.owner = e;",
            more: &more,
            ..Spec::default()
        };
        let mut run = spec.on(&ledge());
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        let down = Vec3::new(0.0, 0.0, -1.0);
        let goes = Vec3::new(speed, 0.0, 0.0);
        run.world.with_call(&progs, |call| {
            let portal = P + 1;
            let was = call.global("self").as_i32();
            let crossing = Crossing {
                from: Vec3::new(0.0, 0.0, 50.0),
                rest: goes * 0.5,
                velocity: goes,
                angles: [10.0, 0.0, 0.0],
                down,
            };
            let mut tried = None;
            let beyond = call.cross_portal(portal, crossing, |_, place| {
                tried = Some(place);
                Ok(fits)
            });
            assert_eq!(tried, Some(Vec3::new(200.125, 0.0, 50.0)));
            assert_eq!(call.global("self").as_i32(), was);
            beyond.unwrap()
        })
    };
    assert!(crosses(SIDEWAYS, 100.0, false).is_none());
    let beyond = crosses(SIDEWAYS, 100.0, true).unwrap();
    assert_eq!(beyond.from, Vec3::new(200.125, 0.0, 50.0));
    assert_eq!(beyond.velocity, Vec3::new(0.0, 100.0, 0.0));
    assert_eq!(beyond.rest, Vec3::new(0.0, 50.0, 0.0));
    assert_eq!(beyond.down, Vec3::new(0.0, 0.0, -1.0));
    let [pitch, yaw, _] = beyond.angles;
    assert!(
        (pitch - 10.0).abs() < 0.1 && (yaw - 90.0).abs() < 0.1,
        "{beyond:?}"
    );

    // One that comes out another way up goes at 200 at least.
    let speed = |before| crosses(TIPPED, before, true).unwrap().velocity;
    assert_eq!(speed(100.0), Vec3::new(200.0, 0.0, 0.0));
    assert_eq!(speed(300.0), Vec3::new(300.0, 0.0, 0.0));
    // So far is the same way down still.
    let leans = crosses("v_up = '0 0 0.7' * v_up_z;", 100.0, true).unwrap();
    assert_eq!(leans.velocity, Vec3::new(100.0, 0.0, 0.0));
}

// spec FTEBI-21.38: each part of a player's `punchangle` goes back to 0, 10 degrees in a second
#[test]
fn a_kick_fades() {
    let punch = |by: &str| {
        let spec = Spec {
            put: &format!("self.punchangle = {by};"),
            ..Spec::default()
        };
        moved(&mut spec.on(&ledge()), UserCmd::default(), 1, TIC).vector(P, "punchangle")
    };
    assert_eq!(punch("'-3 2 0'"), [-2.5, 1.5, 0.0]);
    assert_eq!(punch("'-0.2 0.2 0'"), [0.0; 3]);
}

// spec FTEBI-21.35: a player climbs a ladder by where it looks, more slowly than it walks, and
// leaves it with the ladder's contents
#[test]
fn a_player_climbs_a_ladder() {
    const AT_THE_WALL: &str = "setorigin(self, '70 0 100');";
    let climbs = |put: &str, up| {
        let spec = Spec {
            put,
            settings: &[("sv_gravity", "0")],
            ..Spec::default()
        };
        let cmd = UserCmd {
            up,
            ..UserCmd::default()
        };
        moved(&mut spec.on(&ladder()), cmd, 3, TIC).vector(P, "velocity")[2]
    };
    assert!(climbs(AT_THE_WALL, 200.0) > 20.0);
    // It does not sink, as a swimmer does.
    assert_eq!(climbs(AT_THE_WALL, 0.0), 0.0);
    assert_eq!(climbs("setorigin(self, '20 0 100');", 200.0), 0.0);
}

// spec FTEBI-21.53: a player that commands move climbs a ladder in front of it
#[test]
fn a_command_climbs_a_ladder() {
    let climbs = |x: u8| {
        // What commands move meets only the ladders that are entities.
        let put = format!(
            "local entity e = spawn(); e.solid = 20; setsize(e, '-8 -64 -200', '8 64 200'); \
             setorigin(e, '{x} 0 100'); setorigin(self, '{x} 0 100');"
        );
        let spec = Spec {
            put: &put,
            settings: &[("sv_nqplayerphysics", "0"), ("sv_gravity", "0")],
            ..Spec::default()
        };
        let cmd = UserCmd {
            up: 200.0,
            ..UserCmd::default()
        };
        moved(&mut spec.on(&ladder()), cmd, 3, TIC).vector(P, "velocity")[2]
    };
    let up = climbs(70);
    assert!(up > 100.0, "{up}");
    assert_eq!(climbs(20), 0.0);
}

// spec FTEBI-21.49: a command takes its player through a portal
#[test]
fn a_command_goes_through_a_portal() {
    let spec = Spec {
        put: "local entity e = spawn(); e.solid = 21; e.camera_transform = far; \
              setsize(e, '-4 -64 -64', '4 64 64'); setorigin(e, '60 0 50'); \
              setorigin(self, '30 0 50'); self.velocity = '400 0 0';",
        more: &portal(""),
        settings: &[("sv_nqplayerphysics", "0"), ("sv_gravity", "0")],
        ..Spec::default()
    };
    let place = moved(&mut spec.on(&ledge()), UserCmd::default(), 1, TIC).vector(P, "origin");
    // 10 of the 20 are before the portal.
    assert!((place[0] - 210.0).abs() < 1.0, "{place:?}");
}

// spec FTEBI-21.35: the other bits of `pmove_flags` are the program's
#[test]
fn a_ladder_is_one_bit() {
    let flags = |put: &str, before: u8| {
        let put = format!("{put} self.pmove_flags = {before};");
        let spec = Spec {
            put: &put,
            more: ".float pmove_flags;\n\
                   void() PlayerPostThink = { self.frags = self.pmove_flags; };",
            ..Spec::default()
        };
        let run = &mut spec.on(&ladder());
        let after = |count| moved(run, UserCmd::default(), count, TIC).float(P, "frags");
        let each = [1, 1].map(after);
        assert_eq!(each[0], each[1], "{put}");
        each[0]
    };
    assert_eq!(flags("setorigin(self, '70 0 100');", 6), 6.0);
    assert_eq!(flags("setorigin(self, '20 0 100');", 6), 4.0);
}

// spec FTEBI-21.38: a player that goes through walls flies at the full speed of its command, in
// water too
#[test]
fn a_player_without_a_body_does_not_swim() {
    let spec = Spec {
        put: "self.movetype = 8;",
        pre: "self.waterlevel = 3;",
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    run.world.set_float_field(P, "waterlevel", 3.0);
    let speed = moved(&mut run, ahead(200.0), 1, TIC).vector(P, "velocity")[0];
    assert!((speed - 200.0).abs() < 0.01, "{speed}");
}
