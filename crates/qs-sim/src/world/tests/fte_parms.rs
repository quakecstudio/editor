// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client carries to the next level under FTEQW (FTEBI-50).

use qc_progs::{OpcodeSet, Progs, ReadOptions};
use qc_types::Slot;

use super::{Running, compile_for_fteqw, ledge, player_from, running_from};
use crate::{EngineProfile, LoadOptions};

fn options() -> LoadOptions {
    LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        ..LoadOptions::default()
    }
}

/// The program of a player that `put` makes, with `more` before it.
fn program(put: &str, more: &str) -> Vec<u8> {
    compile_for_fteqw(&format!(
        "{more}void() PutClientInServer = {{ self.solid = 3; self.movetype = 3; {put} }};\n"
    ))
}

/// The same player on the level after the one that `run` plays.
fn next_level(run: &mut Running) -> Running {
    let parsed = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let carried = run.world.save_spawn_parms(&parsed).unwrap();
    let options = LoadOptions {
        carried: Some(carried),
        ..options()
    };
    player_from(&ledge(), run.progs.clone(), options)
}

// spec FTEBI-50.1: the last parm and the text go along, and a text of no program's own stays
// spec FTEBI-50.2: a new client has what SetNewParms gives
// spec FTEBI-50.3: SetChangeParms finds what the client came with
#[test]
fn a_client_carries_64_parms_and_a_text() {
    let more = "float parm64; string parm_string;\n\
        void() SetNewParms = { parm1 = 5; parm64 = 6; parm_string = \"new\"; };\n\
        void() SetChangeParms = { parm64 = parm64 + self.health; parm_string = \"changed\"; };\n\
        void() StartFrame = { parm1 = 0; parm64 = 0; parm_string = \"\"; };\n";
    let put = "self.health = parm64; self.armorvalue = parm1; \
        if (parm_string == \"new\") self.frags = 1; if (parm_string == \"changed\") self.frags = 2;";
    let mut first = player_from(&ledge(), program(put, more), options());
    first.frames(5, 0.1).unwrap();
    let next = next_level(&mut first);
    let seen =
        |run: &Running| ["health", "armorvalue", "frags"].map(|name| run.world.float(1, name));
    assert_eq!(seen(&first), [6.0, 5.0, 1.0]);
    assert_eq!(seen(&next), [12.0, 5.0, 2.0]);
}

// spec FTEBI-50.2: the globals as they are without SetNewParms
// spec FTEBI-50.3: what the client came with goes on without SetChangeParms
#[test]
fn a_program_without_the_functions_keeps_the_parms() {
    let progs = program("self.health = parm1;", "");
    let mut first = running_from(&ledge(), progs, "", Vec::new(), options());
    first.set_raw_global("SetNewParms", 0);
    first.set_raw_global("SetChangeParms", 0);
    first.world.set_global("parm1", Slot::from_f32(3.0));
    first.connect();
    first.world.set_global("parm1", Slot::from_f32(4.0));
    let next = next_level(&mut first);
    assert_eq!(first.world.float(1, "health"), 3.0);
    assert_eq!(next.world.float(1, "health"), 3.0);
}

// spec FTEBI-50.4: the player comes back with its own fields, and no spawn function runs
#[test]
fn a_program_may_keep_its_players() {
    let more = ".float stats_restored;\n\
        void() SetChangeParms = { parm1 = 7; };\n\
        void(float since) ClientReEnter = { self.ammo_nails = since; self.armorvalue = parm1; \
        self.frags = self.stats_restored; };\n";
    let put = "self.ammo_shells = self.ammo_shells + 25; self.health = 50;";
    let mut first = player_from(&ledge(), program(put, more), options());
    first.frames(5, 0.1).unwrap();
    let next = next_level(&mut first);
    let float = |name| next.world.float(1, name);
    assert_eq!(float("ammo_shells"), 25.0, "PutClientInServer ran once");
    assert_eq!(float("health"), 50.0);
    assert_eq!(float("frags"), 1.0);
    assert_eq!(float("armorvalue"), 7.0);
    assert!(float("ammo_nails") < 0.0, "the last level ran longer");
}
