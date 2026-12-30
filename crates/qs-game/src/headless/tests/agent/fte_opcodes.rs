// SPDX-License-Identifier: GPL-3.0-or-later

//! A program built for FTEQW, played by the host with FTE's opcodes and builtins and with its game's
//! own opcodes.

use qc_progs::{Definitions, Game, OpcodeSet};

use super::{Host, HostSpec, Install, player_fields, progs};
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

/// A program that calls FTE's builtins, two of them by name.
const BUILTINS: &str = "\
float(string name, float mode, optional float size) fopen = #110;
void(float file) fclose = #111;
void(float file, string text, ...) fputs = #113;
string(string text) strtoupper = #0;
string(string name) cvar_string = #448;
.string upper, folder;
void() setup = {
    float file = fopen(\"kept.txt\", 1);
    fputs(file, strtoupper(\"written\"));
    fclose(file);
    self.upper = strtoupper(\"shown\");
    self.folder = cvar_string(\"fs_game\");
};
";

// spec FTEBI-53.3, FTEBI-53.8: the preview host plays a program for FTEQW with FTE's builtins, tells it
// where its game is, and writes its files in the game's folder
#[test]
fn a_program_built_for_fteqw_has_ftes_builtins() {
    let spec = HostSpec {
        setup: BUILTINS,
        ..spec(OpcodeSet::Fteqw)
    };
    let host = Host::of(spec);
    let read = ["upper", "folder"].map(|name| host.text(name));
    assert_eq!(read, ["SHOWN", "fte"]);
    let written = std::fs::read(host._install.0.join("fte/data/kept.txt")).unwrap();
    assert_eq!(written, b"WRITTEN");
}

// spec FTEBI-53.6: when the first commands choose another program, the level is read again with it
#[test]
fn a_startup_file_chooses_the_program() {
    let spec = spec(OpcodeSet::Fteqw);
    let install = Install::new(spec);
    let id1 = install.0.join("id1");
    std::fs::rename(id1.join("progs.dat"), id1.join("mine.dat")).unwrap();
    std::fs::write(
        id1.join("progs.dat"),
        progs(Definitions::Quake, HostSpec::QUAKE.setup, ""),
    )
    .unwrap();
    std::fs::write(id1.join("quake.rc"), "set pr_ssqc_progs mine\n").unwrap();
    let whole = |startup| {
        let loaded = install.args(spec).first_map(startup).unwrap();
        player_fields(&loaded.game)
            .iter()
            .any(|field| field.name == "whole")
    };
    assert!(!whole(Startup::Bare), "the file did not run");
    assert!(whole(Startup::Script));
}

// spec FTEBI-53.10: the program's header tells the game, whatever the command line names, and a
// level of that game loads; id's opcodes keep what the command line names
#[test]
fn the_program_tells_the_game() {
    let quakeworld = |opcodes| HostSpec {
        game: Game::QuakeWorld,
        ..spec(opcodes)
    };
    let told = |opcodes| {
        let install = Install::new(quakeworld(opcodes));
        let mut args = install.args(quakeworld(opcodes));
        args.definition = Game::Quake;
        let args = args.of_its_program();
        (args.definition.name(), args, install)
    };
    let (name, args, _install) = told(OpcodeSet::Fteqw);
    assert_eq!(name, Game::QuakeWorld.name());
    let loaded = args.first_map(Startup::Bare).unwrap();
    let fields = player_fields(&loaded.game);
    assert!(fields.iter().any(|field| field.name == "whole"));
    let (name, ..) = told(OpcodeSet::Game);
    assert_eq!(name, Game::Quake.name());
}

// spec FTEBI-53.10: with no program to read, the game is the one the user named
#[test]
fn a_missing_program_leaves_the_game_that_was_named() {
    let spec = spec(OpcodeSet::Fteqw);
    let install = Install::new(spec);
    std::fs::remove_file(install.0.join("id1/progs.dat")).unwrap();
    let mut args = install.args(spec);
    args.definition = Game::Hexen2;
    assert_eq!(args.of_its_program().definition.name(), Game::Hexen2.name());
}
