// SPDX-License-Identifier: GPL-3.0-or-later

//! The players that a frame moves under FTEQW, as Quake moves its own (FTEBI-21.37, FTEBI-21.38).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_vm::convert::float_to_int;
use qs_bsp::ClipNode;

use super::fte_players::Spec;
use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, ledge, ledge_over, moved};
use crate::clients::ClientId;
use crate::collision::CONTENTS_WATER;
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

// spec FTEBI-21.37: a player goes down a step only from the ground, when it does not rise, and when
// it is not in the water to its waist
#[test]
fn a_player_in_the_air_goes_down_no_step() {
    /// What a step down to 18 below is, within a hundredth.
    const PIT: f32 = 18.01;
    let falls = |map: &MapSpec, velocity: &str, on_ground: bool| {
        let put = format!("setorigin(self, '110 0 24'); self.velocity = '{velocity}';");
        let spec = Spec {
            put: &put,
            settings: &[
                ("sv_gameplayfix_stepdown", "1"),
                ("sv_gravity", "0"),
                ("sv_friction", "0"),
                ("sv_waterfriction", "0"),
            ],
            ..Spec::default()
        };
        let run = &mut spec.on(map);
        run.world
            .set_float_field(P, "flags", if on_ground { 512.0 } else { 0.0 });
        let world = moved(run, UserCmd::default(), 1, TIC);
        let stands = float_to_int(world.float(P, "flags")) & 512 != 0;
        ((24.0 - world.vector(P, "origin")[2]).round(), stands)
    };
    let dry = ledge_over(PIT);
    assert_eq!(falls(&dry, "300 0 0", true), (18.0, true));
    assert_eq!(falls(&dry, "300 0 0", false), (0.0, false));
    assert_eq!(falls(&dry, "300 0 20", true), (-1.0, false));
    let mut wet = ledge_over(PIT);
    wet.leafs[1] = CONTENTS_WATER;
    let (sinks, stands) = falls(&wet, "300 0 0", true);
    assert!(sinks < 10.0 && !stands, "{sinks}");
    // What is down there is too steep to stand on.
    let mut steep = ledge_over(PIT);
    steep.planes[5] = plane([0.8, 0.0, 0.6], 116.0 * 0.8 + 10.0 * 0.6, 3);
    assert_eq!(falls(&steep, "300 0 0", true), (0.0, false));
}

/// A floor at 0 with a step of 16 up at x 100, and a wall at `wall` for the middle of a player.
fn stair_to_a_wall(wall: f32) -> MapSpec {
    let mut spec = stair(16.0);
    spec.planes.push(plane([1.0, 0.0, 0.0], wall, 0));
    spec.clipnodes[0].children[0] = 3;
    spec.clipnodes.push(ClipNode {
        planenum: 6,
        children: [CONTENTS_SOLID, 2],
    });
    spec
}

/// The player that runs at `velocity` from the ground at x `from` for a frame, without friction on
/// the ground or a pull down: where it is, how fast it goes, and whether it stands.
fn runs(
    map: &MapSpec,
    (from, velocity): (&str, &str),
    settings: &[(&str, &str)],
) -> ([f32; 3], [f32; 3], bool) {
    let put = format!("setorigin(self, '{from} 0 24'); self.velocity = '{velocity}';");
    let still = [("sv_gravity", "0"), ("sv_friction", "0")];
    let spec = Spec {
        put: &put,
        settings: &[&still, settings].concat(),
        ..Spec::default()
    };
    let run = &mut spec.on(map);
    run.world.set_float_field(P, "flags", 512.0);
    let world = moved(run, UserCmd::default(), 1, TIC);
    let stands = float_to_int(world.float(P, "flags")) & 512 != 0;
    (
        world.vector(P, "origin"),
        world.vector(P, "velocity"),
        stands,
    )
}

// spec FTEBI-21.37: a player that gets no further from the height of a step stays where it slid to,
// and one that does stands on the step, slowed by a wall that it looks at
#[test]
fn a_wall_behind_a_step_slows_a_player() {
    let run = ("80", "300 100 0");
    let (place, speed, stands) = runs(&stair(100.0), run, &[]);
    assert!(place[0] < 84.1 && place[2] < 24.1 && !stands, "{place:?}");
    assert!((speed[1] - 100.0).abs() < 0.1, "{speed:?}");

    let map = stair_to_a_wall(88.0);
    let (place, speed, stands) = runs(&map, run, &[]);
    assert!(place[0] > 87.0 && place[2] > 39.9 && stands, "{place:?}");
    // It looks straight at the wall.
    assert!((speed[1] - 50.0).abs() < 0.1, "{speed:?}");
    let (_, speed, _) = runs(&map, run, &[("sv_wallfriction", "0")]);
    assert!((speed[1] - 100.0).abs() < 0.1, "{speed:?}");
}

// spec FTEBI-21.37: a player that goes slower than a thirty-second of a unit a second goes up no
// step
#[test]
fn a_player_that_hardly_moves_goes_up_no_step() {
    let goes_up = |velocity: &str| {
        let (place, _, _) = runs(&stair(16.0), ("83.9995", velocity), &[]);
        place[2] > 30.0
    };
    assert!(!goes_up("0.02 0 0"));
    assert!(goes_up("0.03125 0 0"));
    assert!(goes_up("0.02 0.03125 0"));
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
