// SPDX-License-Identifier: GPL-3.0-or-later

//! A program built for FTEQW, played by the host with FTE's opcodes and with its game's own.

use qc_progs::{Engine, Game};

use super::{Host, HostSpec, Install};
use crate::load::Startup;

/// A program that sets the player up with whole numbers, a pointer, an array and a `switch`.
const SETUP: &str = "\
.float whole, pointed, element, chosen;
int counted[4];
float(int which) choose = {
    switch (which) {
    case 1: return 10;
    case 3 .. 5: return 40;
    default: return 70;
    }
};
void() setup = {
    int i;
    for (i = 0; i < 4; i++)
        counted[i] = i * 7;
    int *at = &counted[1];
    at[1] += 100;
    self.whole = i / (int)3;
    self.pointed = *(at + 1);
    self.element = counted[3];
    self.chosen = choose(4) + choose(2);
};
";

fn spec(engine: Engine) -> HostSpec {
    HostSpec {
        setup: SETUP,
        pragma: "#pragma target fte\n",
        engine: Some(engine),
        ..HostSpec::QUAKE
    }
}

// spec FTEVM-1.1, ENGT-3.16: a program of each game with whole numbers, a pointer, an array and a
// `switch` plays when the host plays that game as FTEQW
#[test]
fn a_program_built_for_fteqw_plays_with_ftes_opcodes() {
    for (game, pragma) in [
        (Game::Quake, "#pragma target fte\n"),
        (Game::QuakeWorld, "#pragma target fte\n"),
        (Game::Hexen2, "#pragma target fteh2\n"),
    ] {
        let host = Host::of(HostSpec {
            game,
            pragma,
            ..spec(Engine::Fteqw)
        });
        let read = ["whole", "pointed", "element", "chosen"].map(|name| host.float(name));
        assert_eq!(read, [1.0, 114.0, 21.0, 110.0], "{game:?}");
    }
}

// spec FTEVM-1.1: the same program stops with `Bad opcode` when the host plays it as id's engine
#[test]
fn a_program_built_for_fteqw_stops_with_ids_opcodes() {
    let spec = spec(Engine::Vanilla);
    let install = Install::new(spec);
    let refused = install.args(spec).first_map(Startup::Bare).map(drop);
    assert_eq!(
        refused.unwrap_err().to_string(),
        "a spawn function failed: Bad opcode 105, in worldspawn"
    );
}
