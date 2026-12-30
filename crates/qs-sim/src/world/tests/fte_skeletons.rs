// SPDX-License-Identifier: GPL-3.0-or-later

//! The skeletons that a program under FTEQW makes (FTEBI-44), where ours does what FTE's server
//! leaves to chance. What the two do alike is in `docs/spec/vectors/fte-server/skeletons.qc`.

use qc_progs::OpcodeSet;

use super::{Running, compile_for_fteqw, ledge, running_from};
use crate::{EngineProfile, LoadOptions};

const TIC: f64 = 0.05;
const MODEL: &str = "models/bones.iqm";

const BUILTINS: &str = "void(string s, ...) print = #339;\n\
    string(float n) ftos = #26;\n\
    string(vector v) vtos = #27;\n\
    string(string name) precache_model = #20;\n\
    void(entity e, string name) setmodel = #3;\n\
    float(float index, optional float kind) skel_create = #0;\n\
    float(float skel) skel_get_numbones = #0;\n\
    vector(float skel, float bone) skel_get_bonerel = #0;\n\
    void(float skel, float bone, vector place, optional vector x, optional vector y, \
    optional vector z) skel_set_bone = #0;\n\
    void(float skel, float first, float last, vector place, optional vector x, \
    optional vector y, optional vector z) skel_premul_bones = #0;\n\
    void(float skel) skel_delete = #0;\n\
    entity thing;\n\
    float skel;\n";

/// What a program prints that does `start` as the level starts and `later` in each frame after.
fn printed(start: &str, later: &str) -> String {
    let source = format!(
        "{BUILTINS}void() worldspawn = {{ precache_model(\"{MODEL}\"); thing = spawn(); \
         setmodel(thing, \"{MODEL}\"); skel = skel_create(thing.modelindex); {start} }};\n\
         void() StartFrame = {{ {later} }};\n"
    );
    let bones = include_bytes!("../../../../../docs/spec/vectors/fte-server/models/bones.iqm");
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        ..LoadOptions::default()
    };
    let files = vec![(MODEL.to_owned(), bones.to_vec())];
    let mut run: Running = running_from(&ledge(), compile_for_fteqw(&source), "", files, options);
    run.world.server.console_out.clear();
    run.frames(1, TIC).unwrap();
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

// spec FTEBI-44.2: the number of a skeleton is taken again, but not in the frame that ended it
#[test]
fn a_skeletons_number_is_taken_again() {
    let start = "skel_delete(skel); skel = skel_create(thing.modelindex); skel_delete(skel - 1);";
    let later = "print(ftos(skel), \" \", ftos(skel_create(thing.modelindex)), \" \", \
                 ftos(skel_create(thing.modelindex)));";
    assert_eq!(printed(start, later), "2 1 3");
    let later = "skel_delete(skel); print(ftos(skel_get_numbones(skel)));";
    assert_eq!(printed("", later), "0");
}

// spec FTEBI-44.7: without a first and a last bone, all of them are turned
#[test]
fn every_bone_is_turned() {
    let later = "skel_set_bone(skel, 1, '1 0 0', '1 0 0', '0 -1 0', '0 0 1'); \
                 skel_set_bone(skel, 3, '3 0 0', '1 0 0', '0 -1 0', '0 0 1'); \
                 skel_premul_bones(skel, 0, 0, '0 0 5', '1 0 0', '0 -1 0', '0 0 1'); \
                 print(vtos(skel_get_bonerel(skel, 1)), vtos(skel_get_bonerel(skel, 3)));";
    let said = printed("", later);
    let numbers: Vec<f32> = said
        .replace('\'', " ")
        .split_whitespace()
        .filter_map(|number| number.parse().ok())
        .collect();
    assert_eq!(numbers, [1.0, 0.0, 5.0, 3.0, 0.0, 5.0], "{said}");
}
