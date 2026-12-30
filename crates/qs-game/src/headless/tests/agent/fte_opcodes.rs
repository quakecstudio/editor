// SPDX-License-Identifier: GPL-3.0-or-later

//! A program built for FTEQW, played by the host with FTE's opcodes and with its game's own.

use qc_progs::OpcodeSet;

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

fn spec(opcodes: OpcodeSet) -> HostSpec {
    HostSpec {
        setup: SETUP,
        pragma: "#pragma target fte\n",
        opcodes,
        ..HostSpec::QUAKE
    }
}

// spec FTEVM-1.1: a program with whole numbers, a pointer, an array and a `switch` plays when the
// host runs FTE's opcodes
#[test]
fn a_program_built_for_fteqw_plays_with_ftes_opcodes() {
    let host = Host::of(spec(OpcodeSet::Fteqw));
    let read = ["whole", "pointed", "element", "chosen"].map(|name| host.float(name));
    assert_eq!(read, [1.0, 114.0, 21.0, 110.0]);
}

// spec FTEVM-1.1: the same program stops with `Bad opcode` when the host runs id's
#[test]
fn a_program_built_for_fteqw_stops_with_ids_opcodes() {
    let spec = spec(OpcodeSet::Game);
    let install = Install::new(spec);
    let refused = install.args(spec).first_map(Startup::Bare).map(drop);
    assert_eq!(
        refused.unwrap_err().to_string(),
        "a spawn function failed: Bad opcode 105, in worldspawn"
    );
}
