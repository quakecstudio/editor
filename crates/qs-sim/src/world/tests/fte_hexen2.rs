// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's builtins under FTEQW (FTEBI-40), and the ones for a database (FTEBI-41).

use std::rc::Rc;

use qc_builtins::fte::system::{Host, MemorySystem, System};

use super::fte_players::Spec;
use super::hexen2::{H2_BUILTINS, hexen2_ledge};
use super::{P, Running, compile_hexen2, entity, ledge, running_from};
use crate::{ClientId, EngineProfile, LoadOptions, WorldError};

const TIC: f64 = 0.05;

const BUILTINS: &str = "void(string s, ...) print = #339;\n\
    string(float n) getstring = #0;\n\
    void(float to, float line) plaque_draw = #0;\n\
    void(entity e, float class) setclass = #0;\n\
    string(entity e, string key) infokey = #80;\n\
    string(float n) ftos = #26;\n\
    float(float kind, ...) starteffect = #0;\n\
    float(string host, string user, string pass, string base, string driver) sqlconnect = #0;\n\
    void(float server) sqldisconnect = #0;\n\
    float(float server, void() answered, float kind, string query) sqlopenquery = #0;\n\
    void(float server, float query) sqlclosequery = #0;\n\
    string(float server, float query, float row, float column) sqlreadfield = #0;\n\
    float(float server, float query, float row, float column) sqlreadfloat = #0;\n\
    int(float server, float query, float row, float column, __variant *to, int size) \
    sqlreadblob = #0;\n\
    string(float server, __variant *from, int size) sqlescapeblob = #0;\n\
    string(float server, float query) sqlerror = #0;\n\
    string(float server, string text) sqlescape = #0;\n\
    string(float server) sqlversion = #0;\n\
    .float playerclass;\n\
    void() answered = {};\n";

/// The lines of the tests' `strings.txt`. The last is no line.
const STRINGS: &[u8] = b"The first\r\nUp^down@left\n\nno line";

/// A game whose player has entered and whose program does `calls` in the next frame.
fn after(calls: &str) -> Result<Running, WorldError> {
    let system: Rc<dyn System> = Rc::new(MemorySystem::new(b"mod", &[("strings.txt", STRINGS)]));
    let options = LoadOptions {
        system: Host::new(system),
        ..LoadOptions::default()
    };
    let spec = Spec {
        more: BUILTINS,
        pre: &format!("if (!self.frags) return; self.frags = 0; {calls}"),
        ..Spec::default()
    };
    let mut run = spec.with(&ledge(), options);
    run.world.set_float_field(P, "frags", 1.0);
    run.frames(1, TIC)?;
    Ok(run)
}

fn printed(calls: &str) -> String {
    let run = after(calls).unwrap();
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

fn heard(calls: &str) -> Vec<u8> {
    let mut run = after(calls).unwrap();
    run.world.take_messages(ClientId::FIRST).packets.concat()
}

fn has(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

/// Whether the game ends with `text` in the error.
fn ends_with(calls: &str, text: &str) {
    let error = after(calls).err().unwrap().to_string();
    assert!(error.contains(text), "{error}");
}

/// The first entity of a level with one player.
const AFTER_THE_PLAYER: usize = 2;

// spec FTEBI-49.3: Hexen II's level has its first entity right after the players
// spec FTEBI-40.1: a program of Hexen II's has its engine's AdvanceFrame, whose range does not go
// down, where FTE's would step from 6 to 5
#[test]
fn hexen2s_programs_have_their_own_builtins() {
    let source = format!(
        "{H2_BUILTINS}float(float first, float last) AdvanceFrame = #63;\n\
         void() step = {{ self.frame = 5; self.frags = AdvanceFrame(6, 4); }};\n\
         void() ticker = {{ self.think = step; self.nextthink = time + 0.1; }};\n"
    );
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        ..LoadOptions::default()
    };
    let entities = entity("ticker", "0 0 0", "");
    let progs = compile_hexen2(&source);
    let mut run = running_from(&hexen2_ledge(), progs, &entities, Vec::new(), options);
    run.frames(3, 0.1).unwrap();
    assert_eq!(run.world.float(AFTER_THE_PLAYER, "frame"), 6.0);
}

// spec FTEBI-40.3: a client's class is in its field and its info string
#[test]
fn a_class_is_kept_in_the_field_and_the_info_string() {
    let text = printed(
        "setclass(self, 3); \
         print(\"<\", ftos(self.playerclass), infokey(self, \"cl_playerclass\"), \">\");",
    );
    assert!(text.contains("<33>"), "{text}");
}

// spec FTEBI-40.4: a plaque is a centre print of a line after /P, for one client or for all
#[test]
fn a_plaque_is_a_centre_print() {
    let shown = b"\x1a/PUp\ndown\nleft\0";
    assert!(has(&heard("msg_entity = self; plaque_draw(1, 2);"), shown));
    assert!(has(&heard("plaque_draw(2, 2);"), shown));
    let none = heard("plaque_draw(2, 0);");
    assert!(has(&none, b"\x1a\0") && !has(&none, b"/P"));
    // The third line is empty.
    assert!(!has(&heard("plaque_draw(2, 3);"), b"/P"));
}

// spec FTEBI-40.5: the lines are counted from 1, and what is after the last new line is none
#[test]
fn a_line_of_the_file_of_strings() {
    let lines = printed(
        "for (float i = 0; i < 5; i++) print(\"<\", getstring(i), \">\"); \
         print(\"<\", getstring(-1), \">\");",
    );
    let expected = "<BAD STRING><The first><Up\ndown\nleft><><BAD STRING><BAD STRING>";
    assert!(lines.contains(expected), "{lines}");
}

// spec FTEBI-40.6: an effect that Hexen II does not have ends the game
#[test]
fn an_effect_outside_hexen2s_ends_the_game() {
    after("starteffect(62, '0 0 0', '0 0 0', 1);").unwrap();
    for effect in [-1, 0, 63] {
        ends_with(
            &format!("starteffect({effect}, '0 0 0', '0 0 0', 1);"),
            "PF_h2starteffect: bad effect",
        );
    }
}

// spec FTEBI-40.7: a program shows, hides and turns over 64 objectives
#[test]
fn a_program_changes_the_objectives() {
    let program = "void(float number, float how) updateinfoplaque = #0;";
    for (calls, masks) in [
        (
            "updateinfoplaque(0, 1); updateinfoplaque(63, 1);",
            [1, 1 << 31],
        ),
        ("updateinfoplaque(1, 1); updateinfoplaque(1, 1);", [2, 0]),
        ("updateinfoplaque(1, 0); updateinfoplaque(1, 0);", [0, 0]),
        ("updateinfoplaque(1, 1); updateinfoplaque(1, 2);", [0, 0]),
        ("updateinfoplaque(1, 3);", [0, 0]),
        ("updateinfoplaque(64, 1); updateinfoplaque(-1, 1);", [0, 0]),
    ] {
        let spec = Spec {
            more: program,
            put: calls,
            ..Spec::default()
        };
        let run = spec.on(&ledge());
        let engine = run.world.server.builtins.engine();
        assert_eq!(engine.objectives.masks(), masks, "{calls}");
    }
}

// spec FTEBI-41.1: there is no database
#[test]
fn a_database_is_never_there() {
    let lines = printed(
        "print(ftos(sqlconnect(\"\", \"\", \"\", \"\", \"\")), \" \"); \
         print(ftos(sqlopenquery(0, answered, 0, \"select 1\")), \" \"); \
         print(ftos(sqlreadfloat(0, 0, 0, 0)), \" \"); int room; \
         if (sqlreadblob(0, 0, 0, 0, &room, 4i) == 0i) print(\"no bytes \"); \
         print(\"<\", sqlreadfield(0, 0, 0, 0), sqlerror(0, 0), sqlescape(0, \"it's\")); \
         print(sqlversion(0), \">\"); sqlclosequery(0, 0); sqldisconnect(0);",
    );
    assert!(lines.contains("-1 -1 0 no bytes <>"), "{lines}");
}

// spec FTEBI-41.1, FTEBI-41.2: bytes that are not the program's end the game
#[test]
fn a_database_reads_only_the_programs_bytes() {
    let blob = "PF_sqlreadblob: invalid dest";
    ends_with("sqlreadblob(0, 0, 0, 0, (int *)0i, 4i);", blob);
    ends_with("int room; sqlreadblob(0, 0, 0, 0, &room, -1i);", blob);
    ends_with(
        "sqlescapeblob(0, (int *)0i, 4i);",
        "PF_sqlescapeblob: invalid blob",
    );
}
