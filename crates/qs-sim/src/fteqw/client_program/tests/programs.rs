// SPDX-License-Identifier: GPL-3.0-or-later

//! The programs that run beside a client's own.

use super::{Beside, Client, DEFS, Spec, compile_texts};
use crate::fteqw::client_program::ProgramError;

/// What a program needs to add another.
const ADDS: &str = "float(string name) addprogs = #202;
__variant(float program, string name) externvalue = #203;
";

fn addon(source: &str) -> Vec<u8> {
    let files = [("a.qc", format!("{DEFS}{ADDS}{source}"))];
    compile_texts(&files, qc_sema::Dialect::Fteqcc).0
}

/// Says when it is started, by the name `name`.
fn starting(name: &str) -> String {
    format!(
        "void(float before) init = {{ print(sprintf(\"{name} init %g\\n\", before)); }};
void(float before) initents = {{ print(sprintf(\"{name} ents %g\\n\", before)); }};
"
    )
}

fn start(
    source: &str,
    beside: Beside,
    files: &[(&'static str, &[u8])],
) -> Result<Client, ProgramError> {
    let files = files.iter().map(|(name, bytes)| (*name, bytes.to_vec()));
    Spec {
        source: &format!("{ADDS}{source}"),
        beside,
        files: files.collect(),
        settings: &[("developer", "1")],
        ..Spec::default()
    }
    .try_start()
}

// spec CSM-6.8: `csaddon.dat` runs beside the client's program, and each program's `init` runs
// before any `initents`, with the number of the program before it
#[test]
fn a_client_may_have_an_addon() {
    let added = addon(&starting("addon"));
    let own = starting("own");
    let files = [("csaddon.dat", &*added)];
    let with = start(&own, Beside::Addon, &files).unwrap().printed();
    assert_eq!(
        with,
        "own init -1\naddon init 0\nown ents -1\naddon ents 0\n"
    );
    let without = start(&own, Beside::Nothing, &files).unwrap().printed();
    assert_eq!(without, "own init -1\nown ents -1\n");
    let missing = start(&own, Beside::Addon, &[]).unwrap().printed();
    assert_eq!(missing, format!("unable to find csaddon.dat.\n{without}"));
}

// spec FTEBI-52.3: a client's program adds a file again each time, and says nothing of one that is
// not there
// spec FTEBI-52.4: a client adds a program with any checksum
// spec CSM-6.8: a program that is added in `init` is started too
#[test]
fn a_client_program_adds_others() {
    let mut added = addon(&format!("var float held = 1;\n{}", starting("added")));
    added[super::CRC_AT].copy_from_slice(&12_i32.to_le_bytes());
    let source = "float first, second;
void(float before) init = {
    first = addprogs(\"more.dat\");
    second = addprogs(\"more.dat\");
    print(sprintf(\"%g %g %g\\n\", first, second, addprogs(\"none.dat\")));
    float *held = externvalue(first, \"&held\");
    *held = 5;
    print(sprintf(\"%g %g\\n\", externvalue(first, \"held\"), externvalue(second, \"held\")));
};
";
    let mut client = start(source, Beside::Nothing, &[("more.dat", &*added)]).unwrap();
    assert_eq!(
        client.printed(),
        "1 2 -1\n5 1\nadded init 0\nadded init 1\nadded ents 0\nadded ents 1\n"
    );
}

// spec FTEVM-24.4: a client's program may bring a field while the programs start, and not later
#[test]
fn a_late_program_of_a_client_brings_no_field() {
    let added = addon(".float t_new; string held = \"held\"; void() use = { self.t_new = 1; };");
    let adds = "float n = addprogs(\"more.dat\"); print(sprintf(\"%g\\n\", n));";
    let files = [("more.dat", &*added)];
    let early = format!("void() init = {{ {adds} }};");
    assert_eq!(
        start(&early, Beside::Nothing, &files).unwrap().printed(),
        "1\n"
    );
    let late = format!("void() CSQC_WorldLoaded = {{ {adds} }};");
    assert!(start(&late, Beside::Nothing, &files).is_err());
}
