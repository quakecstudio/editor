// SPDX-License-Identifier: GPL-3.0-or-later

//! The pictures of an FTE program, which the host's player sees (FTEBI-29).

use qc_progs::Engine;

use super::{Headless, HostSpec, Install, Pass};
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

// spec FTEBI-29.3: the host reads a picture when the program names it
#[test]
fn a_picture_is_read_when_it_is_named() {
    let spec = HostSpec {
        setup: PICTURES,
        pragma: "#pragma target fte\n",
        engine: Some(Engine::Fteqw),
        ..HostSpec::QUAKE
    };
    let install = Install::new(spec);
    std::fs::create_dir_all(install.0.join("id1/gfx")).unwrap();
    std::fs::write(install.0.join("id1/gfx/late.lmp"), point()).unwrap();
    let args = install.args(spec);
    let mut world = Headless::new(args.first_map(Startup::Script).unwrap(), None);
    world.seat_players(Vec::new(), ClientLink::Connected);
    let mut realtime = 0.0;
    let mut offscreen = None;
    // A picture is added only when it is not there.
    let lacks = |world: &Headless, name: &str| {
        let mut play = world.level.play.clone();
        play.add_picture(name, &|file| file.ends_with(".lmp").then(point))
    };
    assert!(lacks(&world, "gfx/late.lmp"));
    for _ in 0..72 {
        realtime += FRAME;
        let pass = args.host_frame(&mut world, &mut offscreen, realtime);
        assert_eq!(pass, Pass::Ran);
    }
    assert!(!lacks(&world, "gfx/late.lmp"));
    assert!(lacks(&world, "gfx/none.lmp"));
}
