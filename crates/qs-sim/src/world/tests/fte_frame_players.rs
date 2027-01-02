// SPDX-License-Identifier: GPL-3.0-or-later

//! The players that a frame moves under FTEQW, as Quake moves its own (FTEBI-21.37, FTEBI-21.38).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qs_bsp::ClipNode;

use super::fte_players::Spec;
use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, ledge, ledge_over, moved};
use crate::clients::ClientId;
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID, MapSpec, plane};
use crate::pmove::MoveCmd;
use crate::world::Signon;
use crate::world::quakeworld::tests::{
    checked_models, first, quake_world_progs_with, settled_with, sign_on,
};
use crate::{LoadOptions, UserCmd};

/// How long the tests' frames are.
const TIC: f64 = 0.05;

// spec FTEBI-21.38: a client that is not in the game yet thinks all the same in Quake, unless
// `sv_gameplayfix_spawnbeforethinks` is on
#[test]
fn a_client_thinks_before_it_is_in_the_game() {
    let thinks = |settings| {
        let spec = Spec {
            pre: "self.frags = self.frags + 1;",
            settings,
            ..Spec::default()
        };
        let mut run = spec.loaded(&ledge(), LoadOptions::default());
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        let stage = Signon::Connect;
        run.world.signon(&progs, ClientId::FIRST, stage).unwrap();
        run.frames(2, TIC).unwrap();
        run.world.float(P, "frags")
    };
    assert_eq!(thinks(&[]), 2.0);
    assert_eq!(thinks(&[("sv_gameplayfix_spawnbeforethinks", "1")]), 0.0);
}

/// How fast up a QuakeWorld player goes after a frame, whose program does `pre` before it. The
/// player holds `buttons`, and has `flags` and the speed `up`.
fn jump(pre: &str, (buttons, flags, up): (u8, f32, f32)) -> f32 {
    let bytes = quake_world_progs_with(
        "",
        &format!(
            "void(entity e, vector min, vector max) setsize = #4;\n\
             void(entity e, vector o) setorigin = #2;\n\
             void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
             self.movetype = 3; self.view_ofs = '0 0 22'; \
             setsize(self, '-16 -16 -24', '16 16 32'); setorigin(self, '0 0 100'); }};\n\
             void() PlayerPreThink = {{ if (self.armortype) {{ {pre} }} }};\n"
        ),
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        settings: [("sv_nqplayerphysics", "1"), ("sv_gravity", "0")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 1, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    for (field, value) in [("armortype", 1.0), ("flags", flags), ("velocity", 0.0)] {
        world.set_float_field(P, field, value);
    }
    world.with_call(&progs, |call| {
        call.set_vector(P, "velocity", qs_units::Vec3::new(0.0, 0.0, up));
        let cmd = MoveCmd {
            msec: 50,
            buttons,
            ..MoveCmd::default()
        };
        call.client_move(first(), [cmd; 3], 0).unwrap();
        call.server.builtins.engine_mut().clock += TIC;
        call.physics(TIC, &[true]).unwrap();
    });
    world.vector(P, "velocity")[2]
}

// spec FTEBI-21.38: a QuakeWorld program takes the button's press for a jump, and the frame makes
// the jump
#[test]
fn a_frame_jumps_for_a_quakeworld_program() {
    const RELEASED: f32 = 4096.0;
    const JUMPS: &str = "if (self.button2) if (self.flags & 4096) { \
        self.flags = self.flags - 4096; self.button2 = 0; }";
    assert_eq!(jump(JUMPS, (2, RELEASED, 0.0)), 270.0);
    assert_eq!(jump(JUMPS, (2, RELEASED, -20.0)), 250.0);
    assert_eq!(jump(JUMPS, (2, RELEASED, 20.0)), 20.0);
    // It held the button already, or does not press it.
    assert_eq!(jump("self.button2 = 0;", (2, 0.0, 0.0)), 0.0);
    let lands = "self.flags = self.flags - (self.flags & 4096);";
    assert_eq!(jump(lands, (0, RELEASED, 0.0)), 0.0);
    // The program does not take both.
    assert_eq!(jump("self.button2 = 0;", (2, RELEASED, 0.0)), 0.0);
    assert_eq!(jump(lands, (2, RELEASED, 0.0)), 0.0);
}

// spec FTEBI-21.38: a player that walks touches what it is in once a frame
#[test]
fn a_walking_player_touches_once() {
    let spec = Spec {
        put: "setorigin(self, '0 0 24'); local entity e = spawn(); e.solid = 1; e.touch = met; \
              setsize(e, '-50 -50 0', '50 50 50'); setorigin(e, '0 0 0');",
        more: "void() met = { other.frags = other.frags + 1; };",
        ..Spec::default()
    };
    let mut run = spec.on(&ledge());
    run.world.set_float_field(P, "frags", 0.0);
    assert_eq!(
        moved(&mut run, UserCmd::default(), 3, TIC).float(P, "frags"),
        3.0
    );
}

/// A floor at 0 that goes on `height` higher past x 100.
fn stair(height: f32) -> MapSpec {
    let lower = ledge_over(0.0);
    let mut spec = MapSpec {
        planes: vec![
            plane([1.0, 0.0, 0.0], 100.0, 0),
            plane([0.0, 0.0, 1.0], 0.0, 2),
            plane([0.0, 0.0, 1.0], height, 2),
            plane([1.0, 0.0, 0.0], 84.0, 0),
            plane([0.0, 0.0, 1.0], 24.0, 2),
            plane([0.0, 0.0, 1.0], 24.0 + height, 2),
        ],
        ..lower
    };
    spec.clipnodes[2] = ClipNode {
        planenum: 5,
        children: [CONTENTS_EMPTY, CONTENTS_SOLID],
    };
    spec
}

// spec FTEBI-21.37: a player that flies goes up a step too
#[test]
fn a_flying_player_goes_up_a_step() {
    let ends = |movetype: u8| {
        let put = format!(
            "self.movetype = {movetype}; setorigin(self, '80 0 30'); self.velocity = '300 0 0';"
        );
        let spec = Spec {
            put: &put,
            ..Spec::default()
        };
        moved(&mut spec.on(&stair(16.0)), UserCmd::default(), 2, TIC).vector(P, "origin")
    };
    let [x, _, z] = ends(5);
    assert!(x > 90.0 && z > 39.0, "{x} {z}");
}

// spec FTEBI-21.37: with `sv_gameplayfix_stepdown` a player stays on the ground down a step, when
// that is no more than a thirty-second of a unit higher than the highest
#[test]
fn a_walking_player_goes_down_a_step() {
    let falls = |pit: f32, fix: &str| {
        let spec = Spec {
            put: "setorigin(self, '110 0 24'); self.velocity = '300 0 0';",
            settings: &[
                ("sv_gameplayfix_stepdown", fix),
                ("sv_gravity", "0"),
                ("sv_friction", "0"),
            ],
            ..Spec::default()
        };
        let run = &mut spec.on(&ledge_over(pit));
        // It is on the ground before it goes over the edge.
        run.world.set_float_field(P, "flags", 512.0);
        let height = moved(run, UserCmd::default(), 1, TIC).vector(P, "origin")[2];
        (24.0 - height).round()
    };
    assert_eq!(falls(16.0, "0"), 0.0);
    assert_eq!(falls(16.0, "1"), 16.0);
    assert_eq!(falls(18.5, "1"), 0.0);
}

// spec FTEBI-21.38: a command turns where the player looks, unless the program has
#[test]
fn a_command_turns_a_player_of_the_frames() {
    let looks = |fixangle: f32| {
        let spec = Spec {
            put: "setorigin(self, '0 0 24');",
            ..Spec::default()
        };
        let mut run = spec.on(&ledge());
        run.world.set_float_field(P, "fixangle", fixangle);
        let cmd = UserCmd {
            angles: [0.0, 90.0, 0.0],
            ..UserCmd::default()
        };
        moved(&mut run, cmd, 1, TIC).vector(P, "v_angle")[1]
    };
    assert_eq!(looks(0.0), 90.0);
    assert_eq!(looks(1.0), 0.0);
}

// spec FTEBI-21.38: a player swims the way that its command says
#[test]
fn a_command_says_where_to_swim() {
    let swims = |cmd: UserCmd| {
        let spec = Spec {
            put: "setorigin(self, '0 0 100');",
            pre: "self.waterlevel = 3;",
            settings: &[("sv_gravity", "0")],
            ..Spec::default()
        };
        let mut run = spec.on(&ledge());
        run.world.set_float_field(P, "waterlevel", 3.0);
        moved(&mut run, cmd, 1, TIC).vector(P, "velocity")
    };
    let [_, side, _] = swims(UserCmd {
        side: 200.0,
        ..UserCmd::default()
    });
    assert!(side < -20.0, "{side}");
    let [_, _, up] = swims(UserCmd {
        up: 200.0,
        ..UserCmd::default()
    });
    assert!(up > 20.0, "{up}");
}

// spec FTEBI-21.38: in Hexen II a player that flies goes up by its command, and one that walks
// does not
#[test]
fn a_hexen2_player_flies() {
    let rises = |movetype: u8| {
        let source = format!(
            "void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
             self.movetype = {movetype}; self.view_ofs = '0 0 22'; \
             setsize(self, '-16 -16 -24', '16 16 32'); setorigin(self, '0 0 100'); }};\n"
        );
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            settings: vec![("sv_gravity".to_owned(), "0".to_owned())],
            ..LoadOptions::default()
        };
        let mut run = hexen2_with(&hexen2_ledge(), &source, "", Vec::new(), options);
        run.connect();
        let cmd = UserCmd {
            up: 200.0,
            ..UserCmd::default()
        };
        moved(&mut run, cmd, 1, TIC).vector(P, "velocity")[2]
    };
    assert!(rises(5) > 20.0);
    assert_eq!(rises(3), 0.0);
}
