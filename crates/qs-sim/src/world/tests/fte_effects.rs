// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTE are shown: effects (FTEBI-27), the program's own
//! (FTEBI-28) and pictures (FTEBI-29).

use qc_progs::{Engine, Game, GameProfile};

use super::engine::two_rooms;
use super::fte_messages::{ALL, FIRST, NONE, SECOND, Setup, TIC, calling, holds, who};
use super::fte_sounds::{at, played_by, sent_in_quake_world};
use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, entity};
use crate::ClientId;
use crate::clients::SlotKind;
use crate::protocol::ProtocolVersion;

/// The parts of a message as one.
fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

const EFFECTS: &str = "void(vector where, optional float count) te_gunshot = #0;\n\
    void(vector where, optional float count) te_bloodqw = #0;\n\
    void(vector where) te_lightningblood = #0;\n\
    void(vector where, vector way, float count) te_blood = #0;\n\
    void(vector where) te_explosion = #0;\n\
    void(vector where, float color, float length) te_explosion2 = #0;\n\
    void(vector where, vector speed, float count) te_flamejet = #0;\n\
    void(entity owner, vector start, vector end) te_lightning1 = #0;\n\
    void(entity owner, vector start, vector end) te_beam = #0;\n\
    void(entity who) te_muzzleflash = #0;\n\
    void(vector where, vector speed, float count) te_spark = #0;\n\
    void(vector where, float radius, float lifetime, vector color) te_customflash = #0;\n\
    void(vector mins, vector maxs, vector speed, float count, float color, float falls, \
    float jitter) te_particlecube = #0;\n\
    void(vector where, vector color) te_explosionrgb = #0;\n\
    void(vector mins, vector maxs, vector speed, float count, float color) te_particlerain = #0;\n\
    void(vector mins, vector maxs, vector speed, float count, float color) te_particlesnow = #0;\n\
    void(vector mins, vector maxs, float speed, float count) te_bloodshower = #0;\n\
    void(vector where, string name, float first, float last, float rate) effect = #0;\n\
    void(vector where, vector way, float color, float count) particle = #48;\n\
    void(vector where, vector slow, vector fast, float color, float kind, float count) \
    particle2 = #0;\n\
    void(vector where, vector size, float color, float kind, float count) particle3 = #0;\n\
    void(vector where, float radius, float color, float kind, float count) particle4 = #0;\n\
    void(vector where, float radius, float color, float count) particleexplosion = #0;\n\
    void() dowhiteflash = #0;\n\
    void(vector where, float set) multicast = #82;\n\
    void(float effect, entity e, vector start, vector end) trailparticles = #0;\n\
    void(float effect, vector where, optional vector speed, optional float count) \
    pointparticles = #0;\n\
    string(string name) precache_model = #20;\n\
    void() worldspawn = { precache_model(\"progs/a.spr\"); };\n";

/// The game whose program has `more` and does `calls`.
fn with<'a>(more: &'a str, calls: &'a str) -> Setup<'a> {
    Setup {
        more,
        ..calling(calls)
    }
}

/// What stops the program when it does `calls`.
fn refused(more: &str, calls: &str) -> String {
    let mut told = with(more, calls).played();
    told.run.world.set_float_field(P, "ammo_cells", 1.0);
    told.run.frames(1, TIC).unwrap_err().to_string()
}

/// Who is sent `bytes` when a program does `call`.
fn shown(call: &str, bytes: &[u8]) -> [bool; 2] {
    who(&with(EFFECTS, call).sent(), bytes)
}

// spec FTEBI-27.1, FTEBI-27.3, FTEBI-27.6: the temporary entities of a Quake game
#[test]
fn the_temporary_entities_of_quake() {
    let place = at([8, 16, 24]);
    let end = at([32, 40, 48]);
    let speed = at([1, 2, 3]);
    for (call, message) in [
        ("te_gunshot('8 16 24');", joined(&[&[23, 2], &place])),
        ("te_gunshot('8 16 24', 5);", joined(&[&[23, 21, 5], &place])),
        ("te_explosion('8 16 24');", joined(&[&[23, 3], &place])),
        (
            "te_explosion2('8 16 24', 250, 9);",
            joined(&[&[23, 12], &place, &[250, 5]]),
        ),
        (
            "te_flamejet('8 16 24', '1 2 3', 300);",
            joined(&[&[23, 74], &place, &speed, &[255]]),
        ),
        (
            "te_lightning1(second, '8 16 24', '32 40 48');",
            joined(&[&[23, 5, 2, 0], &place, &end]),
        ),
        (
            "te_beam(second, '8 16 24', '32 40 48');",
            joined(&[&[23, 13, 2, 0], &place, &end]),
        ),
        (
            "te_spark('8 16 24', '1 -2 300', 7);",
            joined(&[&[23, 51], &place, &[1, 254, 127, 7]]),
        ),
        (
            "te_customflash('8 16 24', 80, 0.5, '1 0.5 0');",
            joined(&[&[23, 73], &place, &[9, 127, 255, 127, 0]]),
        ),
        (
            "te_particlecube('8 16 24', '32 40 48', '1 2 3', 300, 9, 1, 2);",
            joined(&[&[23, 54], &place, &end, &speed, &[44, 1, 9, 1, 16, 0]]),
        ),
        (
            "te_explosionrgb('8 16 24', '1 0 0.5');",
            joined(&[&[23, 53], &place, &[255, 0, 127]]),
        ),
        (
            "te_particlerain('8 16 24', '32 40 48', '1 2 3', 70000, 9);",
            joined(&[&[23, 55], &place, &end, &speed, &[255, 255, 9]]),
        ),
        (
            "te_particlesnow('8 16 24', '32 40 48', '1 2 3', 2, 9);",
            joined(&[&[23, 56], &place, &end, &speed, &[2, 0, 9]]),
        ),
        (
            "te_bloodshower('8 16 24', '32 40 48', 2, 9);",
            joined(&[&[23, 52], &place, &end, &[16, 0, 9, 0]]),
        ),
    ] {
        assert_eq!(shown(call, &message), ALL, "{call}");
    }
}

// spec FTEBI-27.1: the effects that are only a place, each by its number
// spec FTENET-7.2: the numbers
#[test]
fn the_effects_at_a_place() {
    let place = at([8, 16, 24]);
    for (name, number) in [
        ("te_spike", 0),
        ("te_superspike", 1),
        ("te_tarexplosion", 4),
        ("te_wizspike", 7),
        ("te_knightspike", 8),
        ("te_lavasplash", 10),
        ("te_teleport", 11),
        ("te_gunshotquad", 57),
        ("te_spikequad", 58),
        ("te_superspikequad", 59),
        ("te_explosionquad", 70),
        ("te_smallflash", 72),
        ("te_plasmaburn", 75),
    ] {
        let more = format!("void(vector where) {name} = #0;\n");
        let sent = with(&more, &format!("{name}('8 16 24');")).sent();
        let message = joined(&[&[23, number], &place]);
        assert_eq!(who(&sent, &message), ALL, "{name}");
    }
    for (name, number) in [("te_lightning2", 6), ("te_lightning3", 9)] {
        let more = format!("void(entity owner, vector start, vector end) {name} = #0;\n");
        let sent = with(&more, &format!("{name}(second, '8 16 24', '32 40 48');")).sent();
        let message = joined(&[&[23, number, 2, 0], &place, &at([32, 40, 48])]);
        assert_eq!(who(&sent, &message), ALL, "{name}");
    }
}

// spec FTEBI-27.9: Hexen II's rain in another game falls from the top, at a speed of its own
#[test]
fn the_rain_of_hexen2_in_quake() {
    let more = "void(vector a, vector b, vector s, vector d, float c, float n) rain_go = #0;\n";
    let call = "rain_go('8 16 24', '32 40 48', '0 0 0', '1 2 3', 9, 300);";
    let mut told = with(more, call).played();
    let mut rng = told.run.world.server.builtins.engine().rng;
    let [sent, _] = told.go();
    let start = joined(&[&[23, 55], &at([8, 16, 48]), &at([32, 40, 48])]);
    let found = sent.windows(start.len()).position(|part| part == start);
    let rest = &sent[found.unwrap() + start.len()..];
    let parts = [0, 2, 4].map(|n| f32::from(i16::from_le_bytes([rest[n], rest[n + 1]])) / 8.0);
    assert_eq!(parts[..2], [1.0, 2.0]);
    // The frame draws numbers of its own before the program runs.
    let speeds = [(); 4].map(|()| {
        let drawn = u16::try_from(rng.next_rand()).unwrap();
        -(f32::from(drawn) / 32767.0 * 700.0 + 256.0)
    });
    let is_drawn = |speed: &f32| (speed - parts[2]).abs() < 0.125;
    assert!(speeds.iter().any(is_drawn), "{parts:?} of {speeds:?}");
    assert_eq!(rest[6..9], [44, 1, 9]);
}

// spec FTEBI-27.4: Quake's blood is particles
// spec FTEBI-27.5: `particle` has id's message
// spec FTEBI-27.9: Hexen II's particles
#[test]
fn particles() {
    let place = at([8, 16, 24]);
    for (call, message) in [
        (
            "te_bloodqw('8 16 24', 2);",
            joined(&[&[18], &place, &[0, 0, 0, 40, 73]]),
        ),
        (
            "te_bloodqw('8 16 24', 20);",
            joined(&[&[18], &place, &[0, 0, 0, 254, 73]]),
        ),
        (
            "te_lightningblood('8 16 24');",
            joined(&[&[18], &place, &[0, 0, 0, 20, 225]]),
        ),
        (
            "te_blood('8 16 24', '1 -1 100', 9);",
            joined(&[&[18], &place, &[16, 240, 127, 9, 73]]),
        ),
        (
            "particle('8 16 24', '0 0 1', 300, 300);",
            joined(&[&[18], &place, &[0, 0, 16, 255, 44]]),
        ),
        (
            "particle2('8 16 24', '1 1 1', '2 2 2', 256, 3, 9);",
            joined(&[
                &[63],
                &place,
                &[0, 0, 0x80, 0x3f].repeat(3),
                &[0, 0, 0, 0x40].repeat(3),
                &[0, 1, 9, 3],
            ]),
        ),
        (
            "particle3('8 16 24', '1 2 3', 256, 3, 9);",
            joined(&[&[64], &place, &[1, 2, 3, 0, 1, 9, 3]]),
        ),
        (
            "particle4('8 16 24', 300, 256, 3, 9);",
            joined(&[&[65], &place, &[255, 0, 1, 9, 3]]),
        ),
        (
            "particleexplosion('8 16 24', 10, 256, 9);",
            joined(&[&[65], &place, &[10, 0, 1, 9, 255]]),
        ),
        ("dowhiteflash();", b"\x09wf\n\0".to_vec()),
    ] {
        assert_eq!(shown(call, &message), ALL, "{call}");
    }
}

// spec FTEBI-27.2: who is shown an effect, and that it may be lost
#[test]
fn an_effect_reaches_those_near_it() {
    let rooms = |call: &str, bytes: &[u8]| {
        let calls =
            format!("setorigin(first, '-2000 0 100'); setorigin(second, '2000 0 100'); {call}");
        let setup = Setup {
            map: Some(two_rooms([1, 2])),
            ..with(EFFECTS, &calls)
        };
        who(&setup.sent(), bytes)
    };
    // Each room sees itself alone, and hears everything.
    assert_eq!(rooms("te_explosion('2000 0 100');", &[23, 3]), ALL);
    let spark = "te_spark('2000 0 100', '0 0 0', 7);";
    assert_eq!(rooms(spark, &[23, 51]), SECOND);
    // An effect in a box is where its middle is.
    for (call, kind) in [
        (
            "te_particlecube('1900 0 50', '2100 0 150', '0 0 0', 7, 9, 1, 2);",
            54,
        ),
        ("te_bloodshower('1900 0 50', '2100 0 150', 7, 9);", 52),
    ] {
        assert_eq!(rooms(call, &[23, kind]), SECOND, "{call}");
    }
    let calls = "float n; for (n = 0; n < 255; n++) WriteLong(4, 7); multicast('0 0 0', 0); \
                 te_explosion('8 16 24');";
    let full = Setup {
        protocol: ProtocolVersion::NetQuake,
        ..with(EFFECTS, calls)
    };
    assert_eq!(who(&full.sent(), &[23, 3]), NONE);
}

// spec FTEBI-27.7: what shows nothing, and the flash of a gun
#[test]
fn an_effect_of_nothing_is_not_sent() {
    for call in [
        "te_spark('8 16 24', '0 0 0', 0);",
        "te_customflash('8 16 24', 0, 1, '1 1 1');",
        "te_customflash('8 16 24', 8, 0.001, '1 1 1');",
        "te_particlecube('0 0 0', '8 8 8', '0 0 0', 0, 9, 1, 2);",
        "te_particlerain('0 0 0', '8 8 8', '0 0 0', 0, 9);",
    ] {
        for kind in [51, 73, 54, 55] {
            assert_eq!(shown(call, &[23, kind]), NONE, "{call}");
        }
    }
    // One is enough, and so is the shortest time.
    let place = at([0, 0, 0]);
    for (call, message) in [
        (
            "te_spark('0 0 0', '0 0 0', 1);",
            joined(&[&[23, 51], &place, &[0, 0, 0, 1]]),
        ),
        (
            "te_customflash('0 0 0', 1, 0.00390625, '1 1 1');",
            joined(&[&[23, 73], &place, &[0, 0, 255, 255, 255]]),
        ),
        (
            "te_particlecube('0 0 0', '0 0 0', '0 0 0', 1, 9, 0, 0);",
            joined(&[&[23, 54], &place.repeat(3), &[1, 0, 9, 0, 0, 0]]),
        ),
        (
            "te_particlesnow('0 0 0', '0 0 0', '0 0 0', 1, 9);",
            joined(&[&[23, 56], &place.repeat(3), &[1, 0, 9]]),
        ),
    ] {
        assert_eq!(shown(call, &message), ALL, "{call}");
    }
    let calls = "second.effects = 8; te_muzzleflash(second); te_muzzleflash(second); \
                 print(ftos(second.effects));";
    assert_eq!(with(EFFECTS, calls).printed(), "10");
}

// spec FTEBI-27.8: a sprite's frames, with two bytes for a number that needs them
// spec FTEBI-27.10: a client's own effects, by their numbers
#[test]
fn a_clients_own_effects() {
    let place = at([8, 16, 24]);
    let end = at([32, 40, 48]);
    let asked = with(EFFECTS, "print(ftos(getmodelindex(\"progs/a.spr\")));");
    let model = asked.printed().parse().unwrap();
    let trail = joined(&[&[80, 2, 0, 5, 0], &place, &end]);
    for (call, message) in [
        (
            "effect('8 16 24', \"progs/a.spr\", 1, 6, 10);",
            joined(&[&[74], &place, &[model, 1, 6, 10]]),
        ),
        (
            "effect('8 16 24', \"progs/a.spr\", 255, 6, 10);",
            joined(&[&[74], &place, &[model, 255, 6, 10]]),
        ),
        (
            "effect('8 16 24', \"progs/a.spr\", 256, 6, 10);",
            joined(&[&[75], &place, &[model, 0, 0, 1, 6, 10]]),
        ),
        (
            "trailparticles(5, second, '8 16 24', '32 40 48');",
            trail.clone(),
        ),
        (
            "pointparticles(5, '8 16 24');",
            joined(&[&[82, 5, 0], &place]),
        ),
        (
            "pointparticles(5, '8 16 24', '32 40 48', 3);",
            joined(&[&[81, 5, 0], &place, &end, &[3, 0]]),
        ),
        (
            "pointparticles(5, '8 16 24', '32 40 48');",
            joined(&[&[81, 5, 0], &place, &end, &[1, 0]]),
        ),
        (
            "pointparticles(5, '8 16 24', '0 0 0', 3);",
            joined(&[&[81, 5, 0], &place, &at([0, 0, 0]), &[3, 0]]),
        ),
    ] {
        assert_eq!(shown(call, &message), ALL, "{call}");
    }
    let swapped = EFFECTS.replace(
        "void(float effect, entity e, vector start",
        "void(entity e, float effect, vector start",
    );
    let calls = "trailparticles(second, 5, '8 16 24', '32 40 48');";
    let sent = with(&swapped, calls).sent();
    assert_eq!(who(&sent, &trail), ALL);
    let calls = "trailparticles(0, second, '8 16 24', '32 40 48'); pointparticles(0, '8 16 24');";
    assert_eq!(shown(calls, &place), NONE);
}

// spec FTEBI-27.8: two bytes for the number of a model past 255 too
#[test]
fn a_sprite_of_a_late_number() {
    let place = at([8, 16, 24]);
    let calls = "float n; string s; while (n < 256) { s = strcat(\"progs/\", ftos(n), \".spr\"); \
                 precache_model(s); n = getmodelindex(s); \
                 if (n >= 255) effect('8 16 24', s, 1, 6, 10); }";
    let sent = with(EFFECTS, calls).sent();
    for message in [
        joined(&[&[74], &place, &[255, 1, 6, 10]]),
        joined(&[&[75], &place, &[0, 1, 1, 0, 6, 10]]),
    ] {
        assert_eq!(who(&sent, &message), ALL, "{message:?}");
    }
}

// spec FTEBI-27.9: a sound that moves is not in FTE, which says so to a developer
#[test]
fn a_sound_that_moves_is_not_there() {
    let setup = Setup {
        settings: &[("developer", "1")],
        ..with(
            "void(entity e) updatesoundpos = #0;\n",
            "updatesoundpos(second);",
        )
    };
    let said = setup.printed();
    let expected = "FTE-H2 FIXME: updatesoundpos not implemented\n";
    assert!(said.contains(expected), "{said}");
}

const CUSTOM: &str = "float(float style, string name, ...) RegisterTempEnt = #0;\n\
    void(float kind, ...) CustomTempEnt = #0;\n\
    float plain, beam, kept, glow;\n\
    void() worldspawn = { plain = RegisterTempEnt(1, \"plain\"); \
    beam = RegisterTempEnt(1 + 32 + 128, \"beam\"); kept = RegisterTempEnt(64, \"kept\"); \
    glow = RegisterTempEnt(2 + 4 + 8 + 16, \"glow\", '1 2 3', 4, '1 0.5 0', 80, 2, '1 1 1'); \
    print(ftos(RegisterTempEnt(1, \"plain\")), ftos(beam), ftos(kept), ftos(glow), \"\\n\"); };\n";

// spec FTEBI-28.1, FTEBI-28.2: each client learns the program's effects as it enters
#[test]
fn a_program_makes_effects_of_its_own() {
    let calls = "print(ftos(RegisterTempEnt(1, \"late\")));";
    let mut told = with(CUSTOM, calls).loaded();
    let said = told.printed();
    assert!(said.contains("0123\n"), "{said}");
    told.enter();
    let sent = told.sent();
    for message in [
        joined(&[&[67, 255, 0, 1], b"plain\0"]),
        joined(&[&[67, 255, 1, 161], b"beam\0"]),
        joined(&[
            &[67, 255, 3, 30],
            b"glow\0",
            &[1, 2, 3, 4, 255, 127, 0, 20, 32, 64, 64, 64],
        ]),
    ] {
        assert_eq!(who(&sent, &message), ALL, "{message:?}");
    }
    let said = refused(CUSTOM, calls);
    assert!(
        said.contains("Registration can only be done in spawn functions"),
        "{said}"
    );
}

// spec FTEBI-28.2: once for each effect, however often the program makes it
#[test]
fn an_effect_made_often_is_told_once() {
    let more = "float(float style, string name, ...) RegisterTempEnt = #0;\n\
        void() worldspawn = { local float n; n = 0; \
        while (n < 5000) { RegisterTempEnt(0, \"often\"); n = n + 1; } \
        RegisterTempEnt(1, \"often\"); };\n";
    let mut told = with(more, "").loaded();
    told.enter();
    for sent in told.sent() {
        let times = |bytes: &[u8]| sent.windows(bytes.len()).filter(|at| *at == bytes).count();
        assert_eq!(times(b"often\0"), 1);
        assert_eq!(times(&joined(&[&[67, 255, 0, 1], b"often\0"])), 1);
    }
}

// spec FTEBI-28.2: and before the effect is shown, by which the client reads what shows it
#[test]
fn an_effect_is_told_before_it_is_shown() {
    let mut told = with(
        CUSTOM,
        "CustomTempEnt(beam, '8 16 24', '32 40 48', 7, '1 2 3');",
    )
    .loaded();
    told.run.connect();
    told.run.connect();
    let looks = joined(&[&[67, 255, 1, 161], b"beam\0"]);
    let shown = joined(&[&[67, 1], &at([8, 16, 24])]);
    for sent in told.go() {
        let place = |bytes: &[u8]| sent.windows(bytes.len()).position(|at| at == bytes);
        let (looks, shown) = (place(&looks).unwrap(), place(&shown).unwrap());
        assert!(looks < shown, "{looks} {shown}");
    }
}

// spec FTEBI-28.1: a developer's program goes on, and the effect has no number
#[test]
fn an_effect_made_late_has_no_number() {
    let calls = "print(\"number \", ftos(RegisterTempEnt(1, \"late\")), \"\\n\");";
    let mut told = Setup {
        settings: &[("developer", "1")],
        ..with(CUSTOM, calls)
    }
    .played();
    told.go();
    let said = told.printed();
    assert!(said.contains("number -1\n"), "{said}");
}

// spec FTEBI-28.1: a level has up to 255 effects
// spec FTEBI-28.3: and none of a higher number is shown
#[test]
fn a_level_has_so_many_effects() {
    let more = "float(float style, string name, ...) RegisterTempEnt = #0;\n\
        void(float kind, ...) CustomTempEnt = #0;\n\
        void() worldspawn = { local float n, last; n = 0; \
        while (n < 255) { last = RegisterTempEnt(0, ftos(n)); n = n + 1; } \
        print(ftos(last), \" \", ftos(RegisterTempEnt(0, \"more\")), \"\\n\"); };\n";
    let mut told = with(
        more,
        "CustomTempEnt(254, '8 16 24'); CustomTempEnt(255, '8 16 24');",
    )
    .loaded();
    let said = told.printed();
    assert!(said.contains("Too many custom effects\n254 -1\n"), "{said}");
    told.enter();
    let sent = told.go();
    let place = at([8, 16, 24]);
    assert_eq!(who(&sent, &joined(&[&[67, 254], &place])), ALL);
    assert_eq!(who(&sent, &joined(&[&[67, 255], &place])), NONE);
}

// spec FTEBI-28.3: an effect has the parameters that its style says
// spec FTEBI-28.4: one that stays is told by its entity, and goes away without a place
#[test]
fn a_programs_effects_are_shown() {
    let place = at([8, 16, 24]);
    let end = at([32, 40, 48]);
    let speed = at([1, 2, 3]);
    let shown = |call: &str| {
        let mut told = with(CUSTOM, call).played();
        let sent = told.go();
        (sent, told.printed())
    };
    for (call, message) in [
        (
            "CustomTempEnt(plain, '8 16 24', 7);",
            joined(&[&[67, 0], &place, &[7]]),
        ),
        (
            "CustomTempEnt(beam, '8 16 24', '32 40 48', 7, '1 2 3');",
            joined(&[&[67, 1], &place, &end, &[7], &speed]),
        ),
        (
            "CustomTempEnt(kept, second, '8 16 24');",
            joined(&[&[67, 2, 2, 0], &place]),
        ),
        ("CustomTempEnt(kept, second);", vec![67, 2, 2, 128]),
        // The direction is the number of a normal: 5 is straight up.
        (
            "CustomTempEnt(glow, '8 16 24', '0 0 9');",
            joined(&[&[67, 3], &place, &[5]]),
        ),
        // No direction is the first of the normals.
        (
            "CustomTempEnt(glow, '8 16 24', '0 0 0');",
            joined(&[&[67, 3], &place, &[0]]),
        ),
    ] {
        let (sent, said) = shown(call);
        assert_eq!(who(&sent, &message), ALL, "{call}");
        assert_eq!(said, "", "{call}");
    }
    let (_, said) = shown("CustomTempEnt(plain, '8 16 24');");
    assert!(said.contains("bad number of arguments"), "{said}");
}

const PICTURES: &str = "void(string slot, string name, float x, float y, float zone, \
    optional entity who) showpic = #104;\n\
    void(string slot, optional entity who) hidepic = #105;\n\
    void(string slot, float x, float y, float zone, optional entity who) movepic = #106;\n\
    void(string slot, string name, optional entity who) changepic = #107;\n";

// spec FTEBI-29.1: a picture is shown, moved, changed and hidden by its slot
// spec FTEBI-29.2: for all, or for the last parameter
#[test]
fn pictures_on_the_screen() {
    let shown = |call: &str, bytes: &[u8]| {
        let mut told = with(PICTURES, call).played();
        let sent = told.go();
        (who(&sent, bytes), told.printed())
    };
    for (call, bytes, sent) in [
        (
            "showpic(\"a\", \"gfx/b\", 1, 2, 0);",
            b"\x45\0a\0gfx/b\0\x01\0\x02\0".as_slice(),
            ALL,
        ),
        (
            "showpic(\"a\", \"gfx/b\", 0, 0, 4, second);",
            b"\x45\x04a\0gfx/b\0\x40\x1f\x40\x1f",
            SECOND,
        ),
        ("hidepic(\"a\");", b"\x46a\0", ALL),
        ("hidepic(\"a\", first);", b"\x46a\0", FIRST),
        ("movepic(\"a\", 1, 2, 3);", b"\x47a\0\x03\x01\0\x02\0", ALL),
        (
            "changepic(\"a\", \"gfx/c\", second);",
            b"\x48a\0gfx/c\0",
            SECOND,
        ),
    ] {
        assert_eq!(shown(call, bytes), (sent, String::new()), "{call}");
    }
    let said = refused(PICTURES, "hidepic(\"a\", world);");
    assert!(said.contains("PF_HidePic: not a client"), "{said}");
}

// spec FTEBI-29.2: a bot has no screen, and neither has a slot that no client is in
#[test]
fn a_picture_is_for_a_client_with_a_screen() {
    let mut told = Setup {
        empty_slots: 1,
        ..with(PICTURES, "hidepic(\"a\");")
    }
    .played();
    let [_, second, empty] = [0, 1, 2].map(|n| ClientId::new(n).unwrap());
    let clients = &mut told.run.world.server.clients;
    clients.get_mut(second).unwrap().kind = SlotKind::Bot;
    assert_eq!(who(&told.go(), b"\x46a\0"), FIRST);
    for id in [second, empty] {
        let slot = told.run.world.server.clients.get(id).unwrap();
        assert!(!holds(slot.message.bytes(), b"\x46a\0"), "{id:?}");
    }
}

// spec FTEBI-27.5: and has Quake's own particles
// spec FTEBI-27.1, FTEBI-27.3, FTEBI-27.4, FTEBI-27.7: QuakeWorld has numbers and messages of its own
#[test]
fn the_temporary_entities_of_quakeworld() {
    let place = at([8, 16, 24]);
    let more = "void(vector o) te_explosion = #421;\nvoid(vector o) te_lightningblood = #219;\n\
        void(vector o, float n) te_bloodqw = #239;\n\
        void(vector o, vector d, float n) te_blood = #405;\n\
        void(vector o) te_gunshot = #418;\nvoid(vector o, float n) te_gunshots = #418;\n\
        void(vector o, float r, float s, vector c) te_customflash = #417;\n\
        void(vector o, vector d, float c, float n) particle = #48;\n";
    for (call, message) in [
        (
            "te_blood('8 16 24', '0 0 1', 10);",
            joined(&[&[23, 12, 1], &place]),
        ),
        (
            "te_blood('8 16 24', '0 0 1', 30);",
            joined(&[&[23, 12, 2], &place]),
        ),
        ("te_explosion('8 16 24');", joined(&[&[23, 3], &place])),
        (
            "te_lightningblood('8 16 24');",
            joined(&[&[23, 13], &place]),
        ),
        ("te_bloodqw('8 16 24', 3);", joined(&[&[23, 12, 3], &place])),
        (
            "te_blood('8 16 24', '0 0 1', 9);",
            joined(&[&[23, 12, 1], &place]),
        ),
        (
            "te_blood('8 16 24', '0 0 1', 50);",
            joined(&[&[23, 12, 3], &place]),
        ),
        ("te_gunshots('8 16 24', 3);", joined(&[&[23, 2, 3], &place])),
        (
            "te_customflash('8 16 24', 8, 0.5, '1 0.5 0');",
            joined(&[&[23, 73], &place, &[1, 127, 255, 127, 0]]),
        ),
        (
            "particle('8 16 24', '0 0 1', 300, 300);",
            joined(&[&[18], &place, &[0, 0, 16, 255, 44]]),
        ),
    ] {
        let [sent, _] = sent_in_quake_world(more, call, "");
        assert!(holds(&sent, &message), "{call}: {sent:?}");
    }
}

// spec FTEBI-27.1: a temporary entity in Hexen II has FTE's number, and its length before it
// spec FTEBI-27.9: a Hexen II game keeps its own messages for its particles
#[test]
fn the_effects_of_hexen2() {
    let place = at([8, 16, 24]);
    let more = "void(vector o) te_explosion = #421;\n\
        void(vector o, vector slow, vector fast, float c, float e, float n) particle2 = #42;\n\
        void(vector o, vector size, float c, float e, float n) particle3 = #85;\n\
        void(vector o, float r, float c, float e, float n) particle4 = #86;\n\
        void(vector o, float c, float r, float n) particleexplosion = #81;\n\
        void(vector a, vector b, vector s, vector d, float c, float n) rain_go = #80;\n";
    for (call, message) in [
        (
            "te_explosion('8 16 24');",
            joined(&[&[91, 7, 128, 3], &place]),
        ),
        (
            "particle2('8 16 24', '1 1 1', '2 2 2', 256, 3, 9);",
            joined(&[
                &[34],
                &place,
                &[0, 0, 0x80, 0x3f].repeat(3),
                &[0, 0, 0, 0x40].repeat(3),
                &[0, 1, 9, 3],
            ]),
        ),
        (
            "particle3('8 16 24', '1 2 3', 256, 3, 9);",
            joined(&[&[38], &place, &[1, 2, 3, 0, 1, 9, 3]]),
        ),
        (
            "particle4('8 16 24', 7, 256, 3, 9);",
            joined(&[&[39], &place, &[7, 0, 1, 9, 3]]),
        ),
        (
            "particleexplosion('8 16 24', 10, 256, 9);",
            joined(&[&[45], &place, &[10, 0, 0, 1, 9, 0]]),
        ),
        (
            "rain_go('8 16 0', '64 64 24', '1 2 3', '0 0 0', 256, 9);",
            joined(&[&[21], &place, &at([1, 2, 3]), &[0, 0, 0, 1, 9, 0]]),
        ),
    ] {
        let source = format!(
            "{more}void() show = {{ {call} }};\n\
             void() thing = {{ self.think = show; self.nextthink = time + 1; }};\n"
        );
        let options = played_by(GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap());
        let thing = entity("thing", "0 0 0", "");
        let mut run = hexen2_with(&hexen2_ledge(), &source, &thing, Vec::new(), options);
        run.connect();
        run.frames(15, 0.1).unwrap();
        let sent = run.world.take_messages(ClientId::FIRST).packets.concat();
        assert!(holds(&sent, &message), "{call}");
    }
}
