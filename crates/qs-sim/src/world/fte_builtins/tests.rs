// SPDX-License-Identifier: GPL-3.0-or-later

//! The builtins of a program that FTEQW runs, called by a compiled program in a level.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Engine, Progs};

use crate::LoadOptions;
use crate::rerelease::BuiltinTable;
use crate::world::tests::{Running, compile, compile_for_fteqw, ledge, quake_on, running_from};

/// A level whose program is `source`, on `engine`, with `files` and `settings`.
fn level(
    engine: Engine,
    source: &str,
    files: &[(&str, &str)],
    settings: &[(&str, &str)],
) -> Running {
    let program = match engine {
        Engine::Fteqw => compile_for_fteqw(source),
        _ => compile(source),
    };
    let files = files
        .iter()
        .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()));
    let options = LoadOptions {
        profile: quake_on(engine),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    };
    running_from(&ledge(), program, "", files.collect(), options)
}

/// The world's `worldspawn` with the statements `body`, after the definitions `defs`.
fn worldspawn(defs: &str, body: &str) -> String {
    format!("{defs}\nvoid() worldspawn = {{ {body} }};\n")
}

fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

/// Runs one frame, in which `main` runs, and gives what the console has then.
fn frame(run: &mut Running) -> String {
    run.world.server.console_out.clear();
    run.frames(1, 0.1).unwrap();
    console(run)
}

/// The definitions and frame function of a program whose `StartFrame` does `body`.
fn each_frame(defs: &str, body: &str) -> String {
    format!("{defs}\nvoid() StartFrame = {{ if (!marker) marker = spawn(); {body} }};\n")
}

const PRINT: &str = "void(entity e) eprint = #31;\nstring(float f) ftos = #26;\n";

// spec FTEBI-1.4: a builtin declared as `#0` is found by its name, and is the same builtin as the one
// with the number
// spec FTEVM-15.8: the functions that are builtin 0 take their builtins as the program loads
#[test]
fn a_builtin_is_found_by_its_name() {
    let source = each_frame(
        "void(entity e) eprint = #0;\n__variant*(int size) memalloc = #0;\n",
        "local float *kept = memalloc(8); kept[1] = 5; marker.count = kept[1]; \
         eprint(marker);",
    );
    let printed = frame(&mut level(Engine::Fteqw, &source, &[], &[]));
    assert!(printed.starts_with("\nEDICT 2:\n"), "{printed}");
    assert!(printed.contains("count            5.0\n"), "{printed}");
}

// spec FTEBI-1.4: a name that FTE does not have is told to a developer as the program loads
// spec FTEBI-1.5: a call of it ends the program with FTE's message
#[test]
fn a_name_that_fte_lacks_ends_the_program_when_called() {
    let source = each_frame("void() nothing_known = #0;\n", "nothing_known();");
    let mut run = level(Engine::Fteqw, &source, &[], &[("developer", "1")]);
    assert!(console(&run).contains("Unknown ssqc builtin: nothing_known\n"));
    let error = run.frames(1, 0.1).unwrap_err();
    let message = "Builtin 0:nothing_known not implemented.\nMod is not compatible.";
    assert!(error.to_string().contains(message), "{error}");
    let quiet = level(Engine::Fteqw, &source, &[], &[]);
    assert!(!console(&quiet).contains("nothing_known"));
}

// spec FTEBI-1.5: a call of a number with no builtin prints which builtins ask for the number
#[test]
fn a_number_with_no_builtin_lists_the_ones_that_ask_for_it() {
    let source = each_frame("void() which = #532;\n", "which();");
    let mut run = level(Engine::Fteqw, &source, &[], &[]);
    run.world.server.console_out.clear();
    let error = run.frames(1, 0.1).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Builtin 532:which not implemented.")
    );
    assert_eq!(
        console(&run),
        "\nMod forgot to ensure support for builtin 532:which\n\
         Please consult the extensionlist_ssqc command.\n\
         Possible builtins:\nprecache_vwep_model\nlog\n\n"
    );
}

// Not a statement: a builtin of FTE's that this project does not have yet is named in the error.
#[test]
fn a_builtin_not_ported_yet_is_named() {
    let source = each_frame(
        "entity(entity e, .float f, float v) search = #98;\n",
        "search(world, count, 1);",
    );
    let error = level(Engine::Fteqw, &source, &[], &[])
        .frames(1, 0.1)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("builtin 98, findfloat, is one of FTEQW's"),
        "{error}"
    );
}

// Not a statement: the re-release's builtins do what they do on QuakeSpasm (RRE-4.2), and
// `getsoundtime`, which FTE's server ignores, gives 0.
#[test]
fn the_rereleases_builtins_are_answered() {
    let source = each_frame(
        "void(string s) ex_bprint = #0;\nvoid(entity e, string s) ex_centerprint = #0;\n\
         float() ex_finaleFinished = #0;\nfloat(entity e, vector v) ex_walkpathtogoal = #0;\n\
         float(entity e, float channel) getsoundtime = #533;\n",
        "ex_bprint(\"hello\\n\"); marker.count = 5 + ex_finaleFinished() \
         + ex_walkpathtogoal(marker, '0 0 0') + getsoundtime(marker, 1); eprint(marker);",
    )
    .replace(
        "void() StartFrame",
        "void(entity e) eprint = #31;\nvoid() StartFrame",
    );
    let printed = frame(&mut level(Engine::Fteqw, &source, &[], &[]));
    assert!(printed.contains("count            5.0\n"), "{printed}");
}

// spec FTEVM-20.1: two results of `ftos` that a program keeps are two strings, where id's engine has
// one buffer for both
#[test]
fn two_texts_a_program_keeps_are_two_strings() {
    let source = worldspawn(
        &format!("{PRINT}string first, second;"),
        "first = ftos(1); second = ftos(2); world.message = first; world.model = second; \
         eprint(world);",
    );
    let fteqw = console(&level(Engine::Fteqw, &source, &[], &[]));
    assert!(fteqw.contains("message        1\n"), "{fteqw}");
    assert!(fteqw.contains("model          2\n"), "{fteqw}");
    let ids = console(&level(Engine::Vanilla, &source, &[], &[]));
    assert!(ids.contains("message        2\n"), "{ids}");
}

// spec FTEVM-20.2: a string that the program has forgotten is freed, and one that it keeps is not
#[test]
fn only_kept_strings_stay() {
    let source = each_frame(
        &format!("{PRINT}string kept; float made;"),
        "local float i; if (!kept) kept = ftos(12345); \
         for (i = 0; i < 600; i = i + 1) { ftos(i); made = made + 1; } \
         marker.message = kept; marker.count = made; eprint(marker);",
    );
    let mut run = level(Engine::Fteqw, &source, &[], &[]);
    let mut printed = String::new();
    for _ in 0..20 {
        printed = frame(&mut run);
    }
    assert!(printed.contains("message        12345\n"), "{printed}");
}

// spec BUILTIN-3.4: a console message of a builtin of id's is on the game's console, on id's engine
// and on FTEQW
#[test]
fn a_builtins_message_is_on_the_console() {
    let source = worldspawn(
        "",
        "ambientsound('0 0 0', \"none.wav\", 1, 1); sprint(world, \"hi\");",
    );
    for engine in [Engine::Vanilla, Engine::Fteqw] {
        let printed = console(&level(engine, &source, &[], &[]));
        assert!(
            printed.contains("no precache: none.wav\ntried to sprint to a non-client\n"),
            "{engine:?}: {printed}"
        );
    }
}

// spec BUILTIN-16.1: what `error` prints is on the console though the program ends
#[test]
fn a_programs_error_is_on_the_console() {
    let source = each_frame(
        "void(string s) error = #10;\n",
        "self = world; error(\"oops\");",
    );
    let mut run = level(Engine::Vanilla, &source, &[], &[]);
    run.world.server.console_out.clear();
    let _error = run.frames(1, 0.1).unwrap_err();
    let printed = console(&run);
    let wanted = "======SERVER ERROR in StartFrame:\noops\n\nEDICT 0:\n";
    assert!(printed.starts_with(wanted), "{printed}");
}

// spec FTEBI-1.7: `fte_bimap.txt` gives builtins numbers, and says which names FTE does not have
#[test]
fn a_file_of_the_game_changes_the_numbers() {
    let source = worldspawn("void(entity e) shown = #400;", "shown(world);");
    let files = [("fte_bimap.txt", "400 eprint // ours\n5 \"nothing_known\"\n")];
    let printed = console(&level(Engine::Fteqw, &source, &files, &[]));
    assert!(printed.contains("\nEDICT 0:\n"), "{printed}");
    let failed = "Failed to map builtin nothing_known to 5 specified in fte_bimap.txt\n";
    assert!(printed.contains(failed), "{printed}");
}

// spec FTEBI-9.1: a freed block is reported when it is freed again, and so is an address that is no
// block's, and the program goes on
#[test]
fn a_bad_pointer_is_reported_and_the_program_goes_on() {
    let defs = "__variant*(int size) memalloc = #384;\nvoid(__variant *p) memfree = #385;\n\
        __variant*(__variant *p, int size) memrealloc = #0;\nvoid(entity e) eprint = #31;\n";
    let body = "local float *kept = memalloc(8); kept[0] = 7; kept = memrealloc(kept, 200); \
        marker.count = kept[0]; memfree(kept); memfree(kept); memfree(0); \
        memfree((float*)4i); eprint(marker);";
    let printed = frame(&mut level(Engine::Fteqw, &each_frame(defs, body), &[], &[]));
    let double = "PR_memfree: pointer lacks marker - double-freed?\n";
    assert!(printed.starts_with(double), "{printed}");
    assert!(
        printed.contains("PF_memfree: pointer invalid - out of range ("),
        "{printed}"
    );
    assert!(printed.contains("count            7.0\n"), "{printed}");
}

// spec FTEBI-2.5: `dprint` prints for a developer only
#[test]
fn dprint_is_for_a_developer() {
    let source = worldspawn("void(string s) dprint = #25;", "dprint(\"here\\n\");");
    let printed = |settings: &[(&str, &str)]| {
        console(&level(Engine::Fteqw, &source, &[], settings)).contains("here\n")
    };
    assert!(!printed(&[]));
    assert!(printed(&[("developer", "1")]));
}

// spec FTEBI-9.1: too large a block ends the program, or for a developer gives address 0
// spec FTEBI-2.4: what an error of a builtin does
#[test]
fn too_large_a_block_is_an_error() {
    let source = each_frame(
        "__variant*(int size) memalloc = #384;\nvoid(entity e) eprint = #31;\n",
        "local float *none = memalloc(0x1000001i); marker.count = !none; eprint(marker);",
    );
    let error = level(Engine::Fteqw, &source, &[], &[])
        .frames(1, 0.1)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("PF_memalloc: failure (size 16777217)"),
        "{error}"
    );
    let printed = frame(&mut level(
        Engine::Fteqw,
        &source,
        &[],
        &[("developer", "1")],
    ));
    assert!(
        printed.contains("PF_memalloc: failure (size 16777217)\n"),
        "{printed}"
    );
    assert!(printed.contains("count            1.0\n"), "{printed}");
}

// spec WORLD-10.6: a block that the program allocated keeps its address and what is in it when the
// program is loaded again, a string in the block stays there, and the new program's builtins are found
// by name too
#[test]
fn allocated_memory_stays_when_the_program_is_loaded_again() {
    let source = |defs: &str| {
        each_frame(
            &format!(
                "{defs}__variant*(int size) memalloc = #0;\nvoid(entity e) eprint = #0;\n\
                 int *kept; string text;"
            ),
            // The block's second word is the text `1`, then `2`.
            "if (!kept) { kept = memalloc(8); kept[0] = 9i; text = (string)&kept[1]; } \
             kept[1] = 0x31i + reloaded; marker.message = text; marker.count = kept[0]; \
             eprint(marker);",
        )
    };
    let mut run = level(Engine::Fteqw, &source("int reloaded;\n"), &[], &[]);
    let printed = frame(&mut run);
    assert!(printed.contains("message        1\n"), "{printed}");
    let new = compile_for_fteqw(&source(
        "string more = \"more text\"; float another; int reloaded = 1i;\n",
    ));
    let old = core::mem::replace(&mut run.progs, new);
    let old = Progs::read(&old).unwrap();
    let new = Progs::read(&run.progs).unwrap();
    let _migration = run.world.reload(&old, &new, BuiltinTable::Id).unwrap();
    let printed = frame(&mut run);
    assert!(printed.contains("count            9.0\n"), "{printed}");
    assert!(printed.contains("message        2\n"), "{printed}");
}
