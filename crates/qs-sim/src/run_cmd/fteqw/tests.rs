// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Progs, ReadOptions};

use super::*;
use crate::UserCmd;
use crate::physics::MoveType;
use crate::world::quakeworld::tests::{first, sign_on};
use crate::world::tests::fte_players::{BY_COMMANDS, Spec};
use crate::world::tests::fte_quakeworld_players::{program, world_of};
use crate::world::tests::{P, Running, ledge, moved};

const ID: ClientId = ClientId::FIRST;
/// How long the tests' commands are.
const TIC: f64 = 0.05;

/// The fields that a test sets and reads, which Quake's program has for other things.
const FIELDS: &str =
    ".vector movement, gravitydir, pos1, pos2;\n.float pmove_flags, hasted, maxspeed, gravity;\n";

fn entered(spec: Spec<'_>) -> Running {
    let more = format!("{FIELDS}{}", spec.more);
    Spec {
        more: &more,
        ..spec
    }
    .on(&ledge())
}

fn with_call<T>(run: &mut Running, body: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> T) -> T {
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.with_call(&progs, body)
}

/// A QuakeWorld world of `more` with `settings`, and what `body` finds in it once a player is there.
fn in_quakeworld<T>(
    more: &str,
    settings: &[(&str, &str)],
    body: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> T,
) -> T {
    let bytes = program(more);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_of(&progs, settings);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    world.with_call(&progs, body)
}

// spec FTEBI-21.40: nothing is left of the commands of a client that was in the slot before
#[test]
fn a_new_client_has_no_commands() {
    let mut run = entered(Spec {
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    moved(&mut run, UserCmd::default(), 3, TIC);
    with_call(&mut run, |call| {
        assert!(call.commands(ID).last.sequence > 2);
        call.server.builtins.engine_mut().clock += 1.0;
        call.forget_commands(ID);
        let ran = call.milliseconds();
        assert_eq!(
            call.commands(ID),
            Commands {
                ran,
                ..Commands::default()
            }
        );
        assert!(ran > 1000);
    });
}

// spec FTEBI-21.40: of a packet that comes while the game is paused the impulse is kept, and one
// of a client that is not in the game moves nobody
#[test]
fn a_packet_waits() {
    in_quakeworld("", &[], |call| {
        let impulse = |call: &mut ServerCall<'_, '_, '_>, impulse| {
            call.set_float(P, "impulse", 3.0);
            let cmd = MoveCmd {
                impulse,
                ..MoveCmd::default()
            };
            (call.take_packet(first(), cmd), call.float(P, "impulse"))
        };
        assert_eq!(impulse(call, 7).0, Turn::Now);
        call.server.paused = true;
        assert_eq!(impulse(call, 7), (Turn::Waits, 7.0));
        assert_eq!(impulse(call, 0), (Turn::Waits, 3.0));
    });
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    world_of(&progs, &[]).with_call(&progs, |call| {
        let turn = call.take_packet(first(), MoveCmd::default());
        assert_eq!(turn, Turn::Waits);
    });
}

// spec FTEBI-21.44: `PlayerPostThink` runs once for a packet, whoever moves the player
#[test]
fn a_packet_ends_once() {
    const COUNTS: &str = "void() PlayerPostThink = { self.frags = self.frags + 1; };\n";
    for own in ["", "void() SV_PlayerPhysics = { };\n"] {
        let by_commands = [("sv_nqplayerphysics", "0")];
        let more = format!("{COUNTS}{own}");
        let (frags, buttons) = in_quakeworld(&more, &by_commands, |call| {
            call.set_float(P, "frags", 0.0);
            let cmd = MoveCmd {
                msec: 20,
                buttons: 1,
                ..MoveCmd::default()
            };
            call.client_move(first(), [cmd; 3], 0).unwrap();
            let buttons = call.last_command(first()).buttons;
            (call.float(P, "frags"), buttons)
        });
        assert_eq!((frags, buttons), (1.0, 0), "{own}");
    }
}

// spec FTEBI-21.58: entering ends with a command of no time, which looks where the player does
#[test]
fn a_player_enters_with_a_command() {
    let run = entered(Spec {
        put: "self.v_angle = '10 90 0';",
        pre: "self.frags = self.frags + 1;",
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    assert_eq!(run.world.float(P, "frags"), 1.0);
    let [pitch, yaw, _] = run.world.vector(P, "v_angle");
    assert!((pitch - 10.0).abs() < 0.01 && (yaw - 90.0).abs() < 0.01);
}

// spec FTEBI-21.45: a command that goes on is as long as it is since the last one ran
#[test]
fn a_silent_players_command_is_as_long_as_it_waited() {
    in_quakeworld(
        "void() PlayerPreThink = { self.frags = frametime; };",
        &[],
        |call| {
            let cmd = MoveCmd {
                msec: 10,
                ..MoveCmd::default()
            };
            call.client_move(first(), [cmd; 3], 0).unwrap();
            call.server.builtins.engine_mut().clock += 0.03;
            call.server.frames.now += 0.03;
            call.run_idle_player(first()).unwrap();
            let lasted = call.float(P, "frags");
            assert!((lasted - 0.03).abs() < 0.0011, "{lasted}");
        },
    );
}

// spec FTEBI-21.44: what a command does before `PlayerPreThink`: `movement` is its moves, the speed
// is bounded and the model looks as the player does
#[test]
fn a_command_is_told_before_it_moves() {
    let mut run = entered(Spec {
        pre: "self.movedir = self.movement; self.pos1 = self.velocity; self.pos2 = self.angles;",
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    let cmd = UserCmd {
        angles: [30.0, 90.0, 0.0],
        forward: 100.0,
        side: -40.0,
        up: 20.0,
        ..UserCmd::default()
    };
    with_call(&mut run, |call| {
        call.set_vector(P, "velocity", Vec3::new(20000.0, 0.0, 0.0));
    });
    moved(&mut run, cmd, 1, TIC);
    let [moves, speed, angles] = with_call(&mut run, |call| {
        ["movedir", "pos1", "pos2"].map(|name| call.progs_vector(P, name).get())
    });
    assert_eq!(moves, [100.0, -40.0, 20.0]);
    assert_eq!(speed, [10000.0, 0.0, 0.0]);
    let [pitch, yaw, _] = angles;
    assert!((pitch - -10.0).abs() < 0.02, "{pitch}");
    assert!((yaw - 90.0).abs() < 0.01, "{yaw}");
}

// spec FTEBI-21.44: the model of a dead player, and of one that does not move, does not turn; that
// of one that moves in six directions turns all the way
#[test]
fn a_model_looks_as_its_player_does() {
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        let mut faces = |health, movetype: MoveType| {
            call.set_float(P, "health", health);
            call.set_float(P, "movetype", movetype.to_float());
            call.set_angles(P, "v_angle", [30.0, 90.0, 20.0]);
            call.set_angles(P, "angles", [1.0, 2.0, 3.0]);
            call.face_as_it_moves(P);
            call.angles(P, "angles")
        };
        assert_eq!(faces(0.0, MoveType::Walk), [1.0, 2.0, 3.0]);
        assert_eq!(faces(-5.0, MoveType::Walk), [1.0, 2.0, 3.0]);
        assert_eq!(faces(100.0, MoveType::None), [1.0, 2.0, 3.0]);
        let [pitch, yaw, _] = faces(1.0, MoveType::Walk);
        assert_eq!([pitch, yaw], [-10.0, 90.0]);
        assert_eq!(faces(100.0, MoveType::SixDegrees), [-30.0, 90.0, 20.0]);
    });
}

// spec FTEBI-21.43: the time of the frames is what a player's think is by
#[test]
fn the_frames_have_their_own_time() {
    in_quakeworld("", &[], |call| {
        call.server.frames.ran_to = 3.5;
        assert_eq!(call.physics_time(), 3.5);
    });
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        call.server.builtins.engine_mut().clock = 7.25;
        assert_eq!(call.physics_time(), 7.25);
    });
}

// spec FTEBI-21.61: a level with an entity further out than 4096 has places of any size
#[test]
fn a_wide_level_has_its_own_coordinates() {
    let mut run = entered(Spec {
        settings: &[("sv_bigcoords", "")],
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        let mut at = |out: f32| {
            call.set_vector(P, "origin", Vec3::new(0.0, out, 0.0));
            call.level_settings().coordinates
        };
        assert_eq!(at(FARTHEST), Coordinates::Eighths);
        assert_eq!(at(-FARTHEST), Coordinates::Eighths);
        assert_eq!(at(FARTHEST + 1.0), Coordinates::Any);
        assert_eq!(at(-FARTHEST - 1.0), Coordinates::Any);
    });
}

/// A player of a program that moves it itself by `moves`, whom `cmd` comes to.
fn by_its_program(moves: &str, body: impl FnOnce(&mut ServerCall<'_, '_, '_>)) {
    let mut run = entered(Spec {
        more: &format!("void() SV_RunClientCommand = {{ {moves} }};\n"),
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        call.server.clients.get_mut(ID).unwrap().set_angle = None;
        body(call);
    });
}

// spec FTEBI-21.43: a program that runs the commands has the impulse, where the player looks
// unless it turns it, and the model of one that lives
#[test]
fn a_program_runs_a_command() {
    let cmd = MoveCmd {
        angles: [0.0, 90.0, 0.0],
        impulse: 9,
        ..MoveCmd::default()
    };
    by_its_program("", |call| {
        call.set_float(P, "impulse", 3.0);
        let silent = MoveCmd { impulse: 0, ..cmd };
        assert!(call.run_programs_command(ID, silent).unwrap());
        assert_eq!(call.float(P, "impulse"), 3.0);
        assert!(call.run_programs_command(ID, cmd).unwrap());
        assert_eq!(call.float(P, "impulse"), 9.0);
        assert_eq!(call.angles(P, "v_angle"), [0.0, 90.0, 0.0]);
        assert_eq!(call.angles(P, "angles")[1], 90.0);
        let slot = call.server.clients.get(ID).unwrap();
        assert_eq!(slot.set_angle, None, "it looks where its client does");
        // The program turns it.
        call.set_float(P, "fixangle", 1.0);
        let other = MoveCmd {
            angles: [0.0, 180.0, 0.0],
            ..cmd
        };
        call.run_programs_command(ID, other).unwrap();
        assert_eq!(call.angles(P, "v_angle"), [0.0, 90.0, 0.0]);
    });
    for (health, yaw) in [(1.0, 90.0), (0.0, 45.0), (-1.0, 45.0)] {
        by_its_program("", |call| {
            call.set_float(P, "health", health);
            call.set_angles(P, "angles", [0.0, 45.0, 0.0]);
            call.run_programs_command(ID, cmd).unwrap();
            assert_eq!(call.angles(P, "angles")[1], yaw, "{health}");
        });
    }
}

// spec FTEBI-21.43: a client is told to look where the program turned its player, unless the
// program sends that itself with `fixangle`
#[test]
fn a_program_turns_a_player() {
    let told = |moves: &str| {
        let mut told = None;
        by_its_program(moves, |call| {
            call.run_programs_command(ID, MoveCmd::default()).unwrap();
            told = call.server.clients.get(ID).unwrap().set_angle;
        });
        told
    };
    assert_eq!(told("self.v_angle = '0 90 0';"), Some([0.0, 90.0, 0.0]));
    assert_eq!(told("self.v_angle = '0 90 0'; self.fixangle = 1;"), None);
    assert_eq!(told(""), None);
}

/// What a player has when `before_move` is done: its speed up, its flags and its `teleport_time`.
/// It had the speed 30, `flags` and the time `teleport`, in a game at 10 seconds whose program does
/// `pre`. The flags that the program saw are the last.
fn before(pre: &str, flags: i32, teleport: f32) -> (f32, i32, f32, i32) {
    let mut run = entered(Spec {
        pre: &format!("self.frags = self.flags; {pre}"),
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        call.server.builtins.engine_mut().clock = 10.0;
        call.set_vector(P, "velocity", Vec3::new(0.0, 0.0, 30.0));
        call.set_flags(P, flags);
        call.set_float(P, "teleport_time", teleport);
        call.before_move(P).unwrap();
        (
            call.vector(P, "velocity").z(),
            call.flags(P),
            call.float(P, "teleport_time"),
            float_to_int(call.float(P, "frags")),
        )
    })
}

// spec FTEBI-21.44: what a program of Quake's does to a player that jumps or leaves the water is
// taken back, because the move does it too
#[test]
fn a_programs_jump_is_taken_back() {
    const READY: i32 = FL_JUMP_RELEASED | FL_ONGROUND;
    let jumps = format!(
        "if (self.flags & {FL_JUMP_RELEASED}) self.flags = self.flags - {FL_JUMP_RELEASED}; \
         self.velocity_z = self.velocity_z + 270;"
    );
    assert_eq!(before(&jumps, READY, 0.0), (30.0, FL_ONGROUND, 0.0, READY));
    // It did not stand, or had the button down before, so this is no jump of the program's.
    assert_eq!(before(&jumps, FL_JUMP_RELEASED, 0.0).0, 300.0);
    assert_eq!(before(&jumps, FL_ONGROUND, 0.0).0, 300.0);
    let rises = "self.velocity_z = self.velocity_z + 270;";
    assert_eq!(before(rises, READY, 0.0).0, 300.0);
}

// spec FTEBI-21.44: a player whose `teleport_time` is to come jumps out of the water
#[test]
fn a_player_jumps_out_of_the_water() {
    let leaves = "self.velocity_z = 225;";
    let (speed, flags, teleport, seen) = before(leaves, FL_ONGROUND, 12.0);
    assert_eq!((speed, teleport), (30.0, 12.0));
    assert_eq!((seen, flags), (FL_ONGROUND | FL_WATERJUMP, FL_ONGROUND));
    for teleport in [10.0, 8.0] {
        let (speed, _, after, seen) = before(leaves, FL_ONGROUND, teleport);
        assert_eq!((speed, after, seen), (225.0, teleport, FL_ONGROUND));
    }
    assert_eq!(before("self.velocity_z = 226;", 0, 12.0).0, 226.0);
    // The program says when the jump ends, which only counts for its speed.
    let begins = "self.velocity_z = 225; self.teleport_time = 11;";
    let (speed, _, teleport, _) = before(begins, 0, 0.0);
    assert_eq!((speed, teleport), (30.0, 0.0));
}

// spec FTEBI-21.44: a bot of the program's moves as `PlayerPreThink` says, where it looks
#[test]
fn a_bot_moves_by_its_fields() {
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        call.set_angles(P, "v_angle", [10.0, -90.0, 0.0]);
        call.set_progs_vector(P, "movement", Vec3::new(100.0, -20.0, 5.0));
        let cmd = MoveCmd {
            msec: 20,
            ..MoveCmd::default()
        };
        assert_eq!(call.bots_own(ID, cmd), cmd);
        call.server.clients.get_mut(ID).unwrap().kind = SlotKind::Bot;
        let own = call.bots_own(ID, cmd);
        assert_eq!((own.msec, own.moves), (20, [100, -20, 5]));
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(own.angles[0], 10.0) && near(own.angles[1], -90.0));
    });
}

// spec FTEBI-21.49: how the engine moves a player, by its `movetype`
#[test]
fn a_movetype_says_how_a_player_moves() {
    let of = |settings: &[(&str, &str)], own: Option<ClientId>, kinds: &[(f32, MoveType, Kind)]| {
        let mut run = entered(Spec {
            settings,
            ..Spec::default()
        });
        with_call(&mut run, |call| {
            for (health, movetype, kind) in kinds {
                call.set_float(P, "health", *health);
                call.set_float(P, "movetype", movetype.to_float());
                assert_eq!(call.kind_of(own, P), *kind, "{movetype:?} {health}");
            }
        });
    };
    let usual = [
        (100.0, MoveType::Walk, Kind::Normal),
        (100.0, MoveType::None, Kind::Still),
        (100.0, MoveType::Fly, Kind::Fly),
        (100.0, MoveType::FlyWorldOnly, Kind::Fly),
        (100.0, MoveType::WallWalk, Kind::WallWalk),
        (100.0, MoveType::SixDegrees, Kind::SixDegrees),
    ];
    let commands = ("sv_nqplayerphysics", "0");
    of(&[commands], Some(ID), &usual);
    of(
        &[commands],
        Some(ID),
        &[
            (0.0, MoveType::Walk, Kind::Dead),
            (-1.0, MoveType::Walk, Kind::Dead),
            (1.0, MoveType::Walk, Kind::Normal),
            (100.0, MoveType::Noclip, Kind::Spectator),
        ],
    );
    of(&[commands], None, &usual);
    of(
        &[commands],
        None,
        &[
            (0.0, MoveType::Walk, Kind::Normal),
            (100.0, MoveType::Noclip, Kind::OldSpectator),
        ],
    );
    // The frames move the players, and the client is told so or not.
    let walks = [(100.0, MoveType::Walk, Kind::Still)];
    of(&[("sv_nqplayerphysics", "1")], Some(ID), &walks);
    of(&[("sv_nqplayerphysics", "2")], Some(ID), &usual);
    let broken = [commands, ("sv_brokenmovetypes", "1")];
    let broken_kinds = [
        (100.0, MoveType::Fly, Kind::Normal),
        (0.0, MoveType::Fly, Kind::Dead),
    ];
    of(&broken, Some(ID), &broken_kinds);
    of(&broken, None, &broken_kinds);
}

// spec FTEBI-21.49: a player's own fields say how fast it goes and how it falls, `hasted` times
// the top speed
#[test]
fn a_player_has_its_own_pace() {
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        assert_eq!(call.pace(ID), (1.0, 320.0));
        for (name, value) in [("gravity", 0.5), ("maxspeed", 200.0), ("hasted", 3.0)] {
            call.set_progs_field(P, name, Slot::from_f32(value));
        }
        assert_eq!(call.pace(ID), (0.5, 600.0));
    });
}

/// What a player that ends its move with the angles `moved.angles` looks along.
fn looks(settings: &[(&str, &str)], (movetype, gravity): (MoveType, Vec3), pitch: f32) -> [f32; 3] {
    let mut run = entered(Spec {
        settings,
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        call.set_float(P, "movetype", movetype.to_float());
        call.set_progs_vector(P, "gravitydir", gravity);
        let moved = Moved {
            angles: [pitch, 20.0, 0.0],
            ..at_rest(call)
        };
        call.leave_player(ID, MoveCmd::default(), &moved).unwrap();
        call.angles(P, "v_angle")
    })
}

/// A move that went nowhere.
fn at_rest(call: &mut ServerCall<'_, '_, '_>) -> Moved {
    call.fte_player_move(ID, MoveCmd::default()).unwrap()
}

// spec FTEBI-21.56: a player that walks looks up and down no further than `minpitch` and
// `maxpitch`, which are -70 and 80
#[test]
fn a_walking_player_looks_so_far() {
    const WALKS: (MoveType, Vec3) = (MoveType::Walk, Vec3::ZERO);
    let own = [("minpitch", "-20"), ("maxpitch", "30")];
    for (settings, pitch, wanted) in [
        (&[][..], 85.0, 80.0),
        (&[], 79.0, 79.0),
        (&[], -85.0, -70.0),
        (&[], -69.0, -69.0),
        (&own, 85.0, 30.0),
        (&own, -85.0, -20.0),
    ] {
        assert_eq!(looks(settings, WALKS, pitch), [wanted, 20.0, 0.0]);
    }
    let flies = (MoveType::Fly, Vec3::ZERO);
    assert_eq!(looks(&[], flies, 85.0), [85.0, 20.0, 0.0]);
    let on_a_wall = (MoveType::Walk, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(looks(&[], on_a_wall, 85.0), [85.0, 20.0, 0.0]);
}

// spec FTEBI-21.56: a player whose feet are on a wall leans a third of the way off it to where it
// looks, and one on the floor has the angles of any player
#[test]
fn a_model_leans_off_its_wall() {
    const LOOKS: [f32; 3] = [0.0, 30.0, 0.0];
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        assert_eq!(call.angles_on_wall(LOOKS, Vec3::ZERO), None);
        assert_eq!(call.angles_on_wall(LOOKS, DOWN), None);
        let wall = Vec3::new(0.0, 1.0, 0.0);
        let [pitch, yaw, roll] = call.angles_on_wall(LOOKS, wall).unwrap();
        // It looks 30 degrees into the wall: 0.866 along it and 0.5 into it.
        let leans = (VIEW_SHARE * 0.5).atan2(1.0 - VIEW_SHARE * (1.0 - 0.866));
        assert!((f64::from(yaw) - leans.to_degrees()).abs() < 0.01, "{yaw}");
        assert!(pitch.abs() < 0.01, "{pitch}");
        // Its right hand points down, as its feet are to its left.
        assert!((roll - 90.0).abs() < 0.01, "{roll}");
    });
}

// spec FTEBI-21.44: a jump out of the water leaves the time of its end in `teleport_time`, and one
// that is over leaves nothing in Quake
// spec FTEBI-21.53: with `pm_autobunny` the program sees the button come up
#[test]
fn a_move_leaves_its_jump() {
    let left_by = |settings: &[(&str, &str)], waterjumptime, oldbuttons, flags| {
        let mut run = entered(Spec {
            settings,
            ..Spec::default()
        });
        with_call(&mut run, |call| {
            call.server.builtins.engine_mut().clock = 10.0;
            call.set_float(P, "teleport_time", 3.0);
            call.set_flags(P, flags);
            let moved = Moved {
                waterjumptime,
                oldbuttons,
                ..at_rest(call)
            };
            call.leave_player(ID, MoveCmd::default(), &moved).unwrap();
            let is_up = call.flags(P) & FL_JUMP_RELEASED != 0;
            (call.float(P, "teleport_time"), is_up)
        })
    };
    let left = |settings, jump, buttons| left_by(settings, jump, buttons, 0);
    assert_eq!(left(&[], 0.0, BUTTON_JUMP), (3.0, false));
    assert_eq!(left(&[], 1.5, 0), (11.5, false));
    let bunny = [("pm_autobunny", "1")];
    assert_eq!(left(&bunny, 0.0, BUTTON_JUMP), (3.0, true));
    assert_eq!(left(&bunny, 0.0, 0), (3.0, false));
    let was_up = left_by(&bunny, 0.0, BUTTON_JUMP, FL_JUMP_RELEASED);
    assert_eq!(was_up, (3.0, true));
    in_quakeworld("", &[], |call| {
        call.set_float(P, "teleport_time", 3.0);
        let moved = at_rest(call);
        call.leave_player(first(), MoveCmd::default(), &moved)
            .unwrap();
        assert_eq!(call.float(P, "teleport_time"), 0.0);
    });
}

// spec FTEBI-21.44: a player that jumps out of the water has the flag for it before the program
// thinks
#[test]
fn a_program_is_told_of_a_jump_out_of_the_water() {
    for before in [0, FL_WATERJUMP] {
        let mut run = entered(Spec {
            pre: "self.frags = self.flags;",
            ..Spec::default()
        });
        with_call(&mut run, |call| {
            call.server.builtins.engine_mut().clock = 10.0;
            call.set_float(P, "teleport_time", 12.0);
            call.set_flags(P, before);
            call.before_move(P).unwrap();
            let seen = float_to_int(call.float(P, "frags"));
            assert_eq!(seen & FL_WATERJUMP, FL_WATERJUMP, "{before}");
        });
    }
}

// spec FTEBI-21.48: the last place that was free is that of `oldorigin`, for a program of Quake's
// spec FTEBI-21.35: a move begins off the ladder, and keeps the other bits of `pmove_flags`
#[test]
fn a_move_begins_with_what_its_player_has() {
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        let free = Vec3::new(1.0, 2.0, 3.0);
        call.set_vector(P, "oldorigin", free);
        assert_eq!(call.safe_place(P), Some(free));
        call.set_progs_field(P, "pmove_flags", Slot::from_f32(7.0));
        at_rest(call);
        assert_eq!(call.progs_float(P, "pmove_flags"), 5.0);
    });
    in_quakeworld("", &[], |call| assert_eq!(call.safe_place(P), None));
}

/// Two things that count their touches. The first does `DOES` to who touches it.
const TOUCHES: &str = "
.float touches;
void() its = { self.touches = self.touches + 1; self.frags = other.velocity_x; DOES };
void() mine = { self.touches = self.touches + 1; };
";

/// How fast the player goes when it met `things` at 400, began at 500 and comes to go at 50.
fn touches(
    call: &mut ServerCall<'_, '_, '_>,
    things: &[usize],
    touched: &mut BTreeSet<usize>,
) -> f32 {
    let own = (P, &b"mine"[..]);
    for (ent, function) in things.iter().map(|ent| (*ent, &b"its"[..])).chain([own]) {
        let touch = call.function_named(function);
        call.set_entity_raw(ent, "touch", touch);
        call.set_progs_field(ent, "touches", Slot::ZERO);
    }
    let met = things.iter().map(|ent| Met {
        ent: *ent,
        touches: true,
        velocity: Vec3::new(400.0, 0.0, 0.0),
    });
    let moved = Moved {
        velocity: Vec3::new(50.0, 0.0, 0.0),
        met: met.collect(),
        ..at_rest(call)
    };
    call.set_vector(P, "velocity", Vec3::new(500.0, 0.0, 0.0));
    call.touch_what_it_met(P, &moved, touched).unwrap();
    call.vector(P, "velocity").x()
}

/// A program of [`TOUCHES`] with one thing more in its level.
fn touching(does: &str) -> String {
    format!(
        "{}\nentity() spawn2 = #14;\n",
        TOUCHES.replace("DOES", does)
    )
}

// spec FTEBI-21.44: what a player met is touched once a command, at the speed that they met, and
// the player is touched by it; its speed is then that of its move, unless a touch changed it
#[test]
fn what_a_move_met_is_touched() {
    let after = |does: &str, things: &[usize], before: &[usize]| {
        let more = touching(does);
        let mut run = entered(Spec {
            more: &more,
            put: "self.owner = spawn2();",
            ..Spec::default()
        });
        with_call(&mut run, |call| {
            let speed = touches(call, things, &mut before.iter().copied().collect());
            let of = |ent, name| call.progs_float(ent, name);
            let met_at = of(P + 1, "frags");
            (speed, met_at, [of(P + 1, "touches"), of(P, "touches")])
        })
    };
    const THING: usize = P + 1;
    assert_eq!(after("", &[THING], &[]), (50.0, 400.0, [1.0, 1.0]));
    assert_eq!(after("", &[THING, THING], &[]), (50.0, 400.0, [1.0, 1.0]));
    assert_eq!(after("", &[THING], &[THING]), (50.0, 0.0, [0.0, 0.0]));
    let throws = "other.velocity = '7 0 0';";
    assert_eq!(after(throws, &[THING], &[]), (7.0, 400.0, [1.0, 1.0]));
    // One that is gone does not touch the player.
    let goes = "remove(self);";
    assert_eq!(after(goes, &[THING], &[]).2[1], 0.0);
}

// spec FTEBI-21.44: what a touch does to the speed of the player lasts to the next touch
#[test]
fn a_touch_has_the_speed_that_another_left() {
    let more = touching("other.velocity = '7 0 0';");
    let mut run = entered(Spec {
        more: &more,
        put: "self.owner = spawn2(); self.owner = spawn2();",
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        let things = [P + 1, P + 2];
        assert_eq!(touches(call, &things, &mut BTreeSet::new()), 7.0);
        let met_at = things.map(|ent| call.progs_float(ent, "frags"));
        assert_eq!(met_at, [400.0, 7.0]);
    });
}

// spec FTEBI-21.44: a program of QuakeWorld's has the speed at the end of the move
#[test]
fn a_quakeworld_touch_has_the_speed_after() {
    let more = touching("");
    in_quakeworld(&more, &[], |call| {
        let speed = touches(call, &[P + 1], &mut BTreeSet::new());
        assert_eq!((speed, call.progs_float(P + 1, "frags")), (50.0, 50.0));
    });
}

// spec FTEBI-21.50: with `sv_pushplayers` a player pushes another that it runs into
#[test]
fn a_player_pushes_another() {
    let pushed = |strength: &str, other: usize| {
        let settings = [("sv_pushplayers", strength)];
        let mut run = entered(Spec {
            settings: &settings,
            more: "entity() spawn2 = #14;",
            put: "self.owner = spawn2();",
            ..Spec::default()
        });
        with_call(&mut run, |call| {
            call.set_vector(P, "origin", Vec3::new(20.0, 0.0, 0.0));
            call.set_vector(P, "velocity", Vec3::new(1.0, -1.0, 0.0));
            // What goes at the player need not be one, but what is pushed must be.
            let from = P + 1;
            call.set_vector(from, "origin", Vec3::new(20.0, -30.0, 0.0));
            call.set_vector(from, "velocity", Vec3::new(300.0, 400.0, 0.0));
            let (pusher, other) = if other == P { (from, P) } else { (P, from) };
            call.shove(pusher, other);
            call.vector(other, "velocity").get()
        })
    };
    assert_eq!(pushed("100", P), [1.0, 79.0, 0.0]);
    assert_eq!(pushed("0", P), [1.0, -1.0, 0.0]);
    assert_eq!(pushed("100", P + 1), [300.0, 400.0, 0.0]);
}

// spec FTEBI-21.46: `runstandardplayerphysics` takes its time from a jump out of the water
#[test]
fn a_programs_move_goes_on_with_a_jump() {
    let mut run = entered(Spec {
        more: "float input_timelength; void() begins = { input_timelength = 0.05; };",
        settings: &BY_COMMANDS,
        ..Spec::default()
    });
    with_call(&mut run, |call| {
        call.server.builtins.engine_mut().clock = 10.0;
        call.set_float(P, "teleport_time", 12.0);
        let raised = call.vector(P, "origin") + Vec3::new(0.0, 0.0, 40.0);
        call.set_vector(P, "origin", raised);
        call.set_vector(P, "velocity", Vec3::new(0.0, 0.0, 300.0));
        let begins = call.function_named(b"begins");
        call.run(begins).unwrap();
        let player = call.value_of(P);
        call.vm.set_parm(PARM0, Slot::from_i32(player));
        call.runclientphys().unwrap();
        // The clock stands still, and 50 milliseconds of the jump are over.
        let ends = call.float(P, "teleport_time");
        assert!((ends - 11.95).abs() < 0.001, "{ends}");
    });
}

// spec FTEBI-21.44: a program without `PlayerPostThink` has none to run
#[test]
fn a_program_may_have_no_think_after_a_move() {
    let mut run = entered(Spec::default());
    with_call(&mut run, |call| {
        call.set_global("PlayerPostThink", Slot::ZERO);
        call.post_run_cmd(ID, Role::Player).unwrap();
    });
}
