// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTEQW hear (FTEBI-26) and are shown (FTEBI-27 to
//! FTEBI-29).

use super::fte_messages::{ALL, FIRST, NONE, SECOND, Told, who};
use super::ledge;

const SOUNDS: &str = "string(string name) precache_sound = #19;\n\
    void(entity e, float channel, string name, float volume, float fades, optional float pitch, \
    optional float flags, optional float offset) sound = #8;\n\
    void(vector where, string name, float volume, float fades, optional float pitch) \
    pointsound = #483;\n\
    void(entity e, float channel) stopsound = #0;\n\
    void(entity e, string name) ex_localsound = #0;\n\
    void(vector where, string name, float volume, float fades) ambientsound = #74;\n\
    void() worldspawn = { precache_sound(\"misc/a.wav\"); precache_sound(\"misc/b.wav\"); \
    ambientsound('8 16 24', \"misc/b.wav\", 0.5, 3); \
    ambientsound('8 16 24', \"misc/none.wav\", 0.5, 3); };\n";

const PLACED: &str = "setsize(second, '-16 -16 -24', '16 16 32'); second.origin = '8 16 20'; \
    second.velocity = '1 -2 0';";

/// Who is sent `bytes` when a program does `calls`, and what the console says.
fn sound(calls: &str, bytes: &[u8]) -> ([bool; 2], String) {
    let calls = format!("{PLACED}{calls}");
    let more = format!("void(entity e, vector mins, vector maxs) setsize = #4;\n{SOUNDS}");
    let mut told = Told::on(&ledge(), &calls, &more, &[("developer", "1")]);
    let sent = told.go();
    (who(&sent, bytes), told.printed())
}

/// The coordinates of a message: eighths, in two bytes each.
fn at(place: [i16; 3]) -> Vec<u8> {
    let part = |part: i16| (part * 8).to_le_bytes();
    place.into_iter().flat_map(part).collect()
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// spec FTEBI-26.2: an entity's sound is in the middle of its box
// spec FTEBI-26.4: what a sound's message has
// spec FTEBI-26.5: `sound`'s pitch, flags and offset
// spec FTEBI-26.6: a sound at a place is the world's, and one with no number stops another
#[test]
fn a_sounds_message_has_what_is_not_ordinary() {
    let middle = at([8, 16, 24]);
    for (call, message) in [
        (
            "sound(second, 3, \"misc/a.wav\", 1, 1);",
            joined(&[&[6, 0, 19, 0, 1], &middle]),
        ),
        (
            "sound(second, 3, \"misc/a.wav\", 0.5, 2);",
            joined(&[&[6, 3, 127, 128, 19, 0, 1], &middle]),
        ),
        (
            "sound(second, 9, \"misc/b.wav\", 1, 1);",
            joined(&[&[6, 8, 2, 0, 9, 2], &middle]),
        ),
        (
            "sound(second, 3, \"misc/a.wav\", 1, 1, 150);",
            joined(&[&[6, 128, 150, 19, 0, 1], &middle]),
        ),
        // Bits above the first eight are a number of their own: that it does not come from a side.
        (
            "sound(second, 3, \"misc/a.wav\", 1, 1, 100, 4);",
            joined(&[&[6, 4, 4, 19, 0, 1], &middle]),
        ),
        // The velocity's bit is the lowest of those.
        (
            "sound(second, 3, \"misc/a.wav\", 1, 1, 100, 512);",
            joined(&[&[6, 4, 1, 8, 0, 0xf0, 0xff, 0, 0, 19, 0, 1], &middle]),
        ),
        (
            "sound(second, 3, \"misc/a.wav\", 1, 1, 100, 0, 2.7);",
            joined(&[&[6, 64, 0xd0, 7, 19, 0, 1], &middle]),
        ),
        (
            "pointsound('8 16 24', \"misc/a.wav\", 1, 1, 50);",
            joined(&[&[6, 128, 50, 0, 0, 1], &middle]),
        ),
        (
            "stopsound(second, 3);",
            joined(&[&[6, 3, 1, 0, 19, 0, 0], &middle]),
        ),
    ] {
        assert_eq!(sound(call, &message).0, ALL, "{call}");
    }
}

// spec FTEBI-26.1: numbers that a sound cannot have
#[test]
fn a_sound_out_of_range_is_not_heard() {
    let said = |call: &str| sound(call, b"\x06");
    let (_, out) = said("sound(second, 300, \"misc/a.wav\", 1, 1);");
    assert!(out.contains("SV_StartSound: channel = 300"), "{out}");
    let (_, out) = said("sound(second, 0, \"misc/a.wav\", 1, 5);");
    assert!(
        out.contains("SV_StartSound: attenuation = 5.000000"),
        "{out}"
    );
    let (_, out) = said("pointsound('0 0 0', \"misc/a.wav\", -1, 1);");
    assert!(out.contains("SV_StartSound: volume = -255"), "{out}");
    assert_eq!(said("sound(second, 0, \"\", 1, 1);").1, "");
}

// spec FTEBI-26.3: a sound that asks for one client is for `msg_entity`; one that fades reaches the
// dimension of its entity
// spec FTEBI-26.7: a sound for one client at full volume, wherever it is
#[test]
fn a_sound_for_one_client() {
    let call = "msg_entity = first; sound(second, 3, \"misc/a.wav\", 1, 1, 100, 256);";
    let bytes = joined(&[&[6, 0, 19, 0, 1], &at([8, 16, 24])]);
    assert_eq!(sound(call, &bytes).0, FIRST);
    let bytes = joined(&[&[6, 2 | 4, 4 | 32, 0, 16, 0, 1], &at([8, 16, 20])]);
    let (sent, _) = sound("ex_localsound(second, \"misc/a.wav\");", &bytes);
    assert_eq!(sent, SECOND);
    let (_, out) = sound("ex_localsound(world, \"misc/a.wav\");", b"\x06");
    assert_eq!(out, "tried to localsound to a non-client\n");
}

// spec FTEBI-26.8: a client is told of the ambient sounds as it enters
#[test]
fn an_ambient_sound_is_told_to_those_who_enter() {
    let calls = "";
    let mut told = Told::raw(&ledge(), calls, SOUNDS);
    let said = told.printed();
    assert!(said.contains("no precache: misc/none.wav\n"), "{said}");
    let bytes = joined(&[&[29], &at([8, 16, 24]), &[2, 127, 192]]);
    assert_eq!(who(&told.sent(), &bytes), ALL);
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
    void(float effect, entity e, vector start, vector end) trailparticles = #0;\n\
    void(float effect, vector where, optional vector speed, optional float count) \
    pointparticles = #0;\n\
    string(string name) precache_model = #20;\n\
    float(string name) getmodelindex = #200;\n\
    void() worldspawn = { precache_model(\"progs/a.spr\"); };\n";

/// Who is sent `bytes` when a program does `call`.
fn shown(call: &str, bytes: &[u8]) -> [bool; 2] {
    who(&Told::on(&ledge(), call, EFFECTS, &[]).go(), bytes)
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

// spec FTEBI-27.4: Quake's blood is particles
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
    let mut told = Told::on(
        &ledge(),
        "second.effects = 8; te_muzzleflash(second); print(ftos(second.effects));",
        EFFECTS,
        &[],
    );
    told.go();
    assert_eq!(told.printed(), "10");
}

// spec FTEBI-27.8: a sprite's frames, with two bytes for a number that needs them
// spec FTEBI-27.10: a client's own effects, by their numbers
#[test]
fn a_clients_own_effects() {
    let place = at([8, 16, 24]);
    let end = at([32, 40, 48]);
    let mut asked = Told::on(
        &ledge(),
        "print(ftos(getmodelindex(\"progs/a.spr\")));",
        EFFECTS,
        &[],
    );
    asked.go();
    let model = asked.printed().parse().unwrap();
    let trail = joined(&[&[80, 2, 0, 5, 0], &place, &end]);
    for (call, message) in [
        (
            "effect('8 16 24', \"progs/a.spr\", 1, 6, 10);",
            joined(&[&[74], &place, &[model, 1, 6, 10]]),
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
    ] {
        assert_eq!(shown(call, &message), ALL, "{call}");
    }
    let swapped = EFFECTS.replace(
        "void(float effect, entity e, vector start",
        "void(entity e, float effect, vector start",
    );
    let calls = "trailparticles(second, 5, '8 16 24', '32 40 48');";
    let sent = Told::on(&ledge(), calls, &swapped, &[]).go();
    assert_eq!(who(&sent, &trail), ALL);
    let calls = "trailparticles(0, second, '8 16 24', '32 40 48'); pointparticles(0, '8 16 24');";
    assert_eq!(shown(calls, &place), NONE);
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
    let mut told = Told::raw(&ledge(), calls, CUSTOM);
    let said = told.printed();
    assert!(said.contains("0123\n"), "{said}");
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
    told.go();
    let said = told.printed();
    assert!(
        said.contains("Registration can only be done in spawn functions"),
        "{said}"
    );
}

// spec FTEBI-28.3: an effect has the parameters that its style says
// spec FTEBI-28.4: one that stays is told by its entity, and goes away without a place
#[test]
fn a_programs_effects_are_shown() {
    let place = at([8, 16, 24]);
    let end = at([32, 40, 48]);
    let speed = at([1, 2, 3]);
    let shown = |call: &str| {
        let mut told = Told::on(&ledge(), call, CUSTOM, &[]);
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
        let mut told = Told::on(&ledge(), call, PICTURES, &[]);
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
    let (_, said) = shown("hidepic(\"a\", world);", b"\x46a\0");
    assert!(said.contains("PF_HidePic: not a client"), "{said}");
}
