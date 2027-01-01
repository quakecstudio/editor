// SPDX-License-Identifier: GPL-3.0-or-later

//! The pictures of an FTE program, which the host's player sees (FTEBI-29).

use qc_progs::Engine;

use super::{Headless, HostSpec, Install, Pass};
use crate::args::Args;
use crate::load::{ClientLink, Startup};
use crate::window::FRAME;

/// A program that shows two pictures once the player is in the game.
const PICTURES: &str = "\
entity() spawn = #14;
void(string slot, string name, float x, float y, float zone) showpic = #104;
void() show = {
    showpic(\"a\", \"gfx/late.lmp\", 8, 8, 0);
    showpic(\"b\", \"gfx/none.lmp\", 8, 8, 0);
};
void() setup = {
    entity thing = spawn();
    thing.think = show;
    thing.nextthink = time + 0.5;
};
";

/// A picture of one point.
fn point() -> Vec<u8> {
    [&1_i32.to_le_bytes()[..], &1_i32.to_le_bytes(), &[2]].concat()
}

/// Plays [`PICTURES`] with `show` done as `when` says: the game's folder, and how the host is
/// started there.
fn shows(when: &'static str) -> (Install, Args) {
    let spec = HostSpec {
        setup: when,
        pragma: "#pragma target fte\n",
        engine: Some(Engine::Fteqw),
        ..HostSpec::QUAKE
    };
    let install = Install::new(spec);
    std::fs::create_dir_all(install.0.join("id1/gfx")).unwrap();
    std::fs::write(install.0.join("id1/gfx/late.lmp"), point()).unwrap();
    let args = install.args(spec);
    (install, args)
}

fn started(args: &Args) -> Headless {
    let mut world = Headless::new(args.first_map(Startup::Script).unwrap(), None);
    world.seat_players(Vec::new(), ClientLink::Connected);
    world
}

fn pictures(world: &Headless) -> usize {
    world.level.play.assets().pics.len()
}

// spec FTEBI-29.3: the host reads a picture when the program shows it
#[test]
fn a_picture_is_read_when_it_is_shown() {
    let (_install, args) = shows(PICTURES);
    let mut world = started(&args);
    let before = pictures(&world);
    let mut realtime = 0.0;
    for _ in 0..72 {
        realtime += FRAME;
        let pass = args.host_frame(&mut world, &mut None, realtime);
        assert_eq!(pass, Pass::Ran);
    }
    // The other one has no file.
    assert_eq!(pictures(&world), before + 1);

    // spec AGPLAY-3.6: a checkpoint may bring its player back to a level that was loaded again
    let mut again = started(&args);
    assert_eq!(pictures(&again), before);
    again.level.client = world.level.client.clone();
    again.answer_play(None);
    assert_eq!(pictures(&again), before + 1);
}

/// A program that shows a picture as the player comes in.
const AT_ONCE: &str = "\
void(string slot, string name, float x, float y, float zone) showpic = #104;
void() setup = { showpic(\"a\", \"gfx/late.lmp\", 8, 8, 0); };
";

// spec FTEBI-29.3: and when it is shown as the level starts
#[test]
fn a_picture_of_a_levels_start_is_read() {
    let (_none, args) = shows("void() setup = {};\n");
    let without = pictures(&started(&args));
    let (_install, args) = shows(AT_ONCE);
    let mut world = started(&args);
    for frame in [FRAME, 2.0 * FRAME] {
        args.host_frame(&mut world, &mut None, frame);
    }
    assert_eq!(pictures(&world), without + 1);
}
