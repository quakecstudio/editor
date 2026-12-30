// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client's program has its client play and show, and what it asks about it.

use std::rc::Rc;

use qc_edict::EdictNumber;
use qs_units::Vec3;

use super::{Client, Spec};
use crate::fteqw::client_program::{
    Beam, BeamKind, Burst, ClientDevices, ClientSound, Cube, Devices, Effect, EffectText, Fall,
    Flash, LightStyle, ModelEffect, Packet, PlainParticles, PlainTrail, QueuedAudio, Scatter,
    Spread, Stain, Trail, Weather, WeatherKind,
};

/// The builtins that these tests call, and a program that does something for each `GameCommand`.
const EFFECTS: &str = "
.vector velocity;
void(entity e, float chan, string s, float vol, float atten, optional float pitch, optional float flags, optional float offset) sound = #8;
void(float style, string value, optional vector rgb) lightstyle = #35;
void(vector org, vector dir, float colour, float count) particle = #48;
void(vector pos, string s, float vol, float atten) ambientsound = #74;
vector(vector org) getlight = #92;
void(string s, optional float chan, optional float vol) localsound = #177;
void(vector org, vector dmin, vector dmax, float colour, float effect, float count) particle2 = #215;
void(vector org, vector box, float colour, float effect, float count) particle3 = #216;
void(vector org, float radius, float colour, float effect, float count) particle4 = #217;
void(vector org) te_lightningblood = #219;
void(vector org, optional float count) te_bloodqw = #239;
float(string name) particleeffectnum = #335;
void(float effect, entity e, vector start, vector end) trailparticles = #336;
void(entity e, float effect, vector start, vector end) trailparticles_dp = #336;
void(float effect, vector org, optional vector dir, optional float count) pointparticles = #337;
string(float effect, float body) particleeffectquery = #0;
void(vector org, string m, float first, float frames, float rate) effect = #404;
void(vector org, vector dir, float count) te_blood = #405;
void(vector mins, vector maxs, float speed, float count) te_bloodshower = #406;
void(vector org, vector rgb) te_explosionrgb = #407;
void(vector mins, vector maxs, vector vel, float count, float colour, float gravity, float jitter) te_particlecube = #408;
void(vector mins, vector maxs, vector vel, float count, float colour) te_particlerain = #409;
void(vector mins, vector maxs, vector vel, float count, float colour) te_particlesnow = #410;
void(vector org, vector vel, float count) te_spark = #411;
void(vector org) te_gunshotquad = #412;
void(vector org) te_spikequad = #413;
void(vector org) te_superspikequad = #414;
void(vector org) te_explosionquad = #415;
void(vector org) te_smallflash = #416;
void(vector org, float radius, float seconds, vector rgb) te_customflash = #417;
void(vector org, optional float count) te_gunshot = #418;
void(vector org) te_spike = #419;
void(vector org) te_superspike = #420;
void(vector org) te_explosion = #421;
void(vector org) te_tarexplosion = #422;
void(vector org) te_wizspike = #423;
void(vector org) te_knightspike = #424;
void(vector org) te_lavasplash = #425;
void(vector org) te_teleport = #426;
void(vector org, float first, float count) te_explosion2 = #427;
void(entity e, vector start, vector end) te_lightning1 = #428;
void(entity e, vector start, vector end) te_lightning2 = #429;
void(entity e, vector start, vector end) te_lightning3 = #430;
void(entity e, vector start, vector end) te_beam = #431;
void(vector org) te_plasmaburn = #433;
void(vector org, vector vel, float count) te_flamejet = #457;
void(vector org, string s, float vol, float atten, optional float pitch) pointsound = #483;
void(float effect, entity e, vector a, vector b, vector va, vector vb, float count, optional float flags) boxparticles = #502;
float(entity e, float chan) getsoundtime = #533;
float(string s) soundlength = #534;
float(entity e, float chan, string s, float vol, float atten, optional float pitch, optional float flags, optional float offset) soundupdate = #0;
void(entity e, float chan) stopsound = #0;
float(entity e, float chan) getchannellevel = #0;
float(int hz, int channels, int type, void *data, int frames) queueaudio = #0;
float() getqueuedaudiotime = #0;
void*(int size) memalloc = #0;
string(float style, __out vector rgb) getlightstyle = #0;
vector(float style) getlightstylergb = #0;
";

/// A client that has one sound playing, and one effect.
struct Playing;

impl Devices for Playing {
    fn sound_length(&self, name: &[u8]) -> f32 {
        if name == b"a.wav" { 2.5 } else { 0.0 }
    }

    fn sound_time(&self, entity: EdictNumber, channel: i32) -> Option<f32> {
        (entity == EdictNumber::WORLD && channel == 3).then_some(0.75)
    }

    fn sound_level(&self, entity: EdictNumber, channel: i32) -> Option<f32> {
        self.sound_time(entity, channel).map(|_| 0.25)
    }

    fn queued_audio(&self) -> f32 {
        1.5
    }

    fn light_at(&self, point: Vec3) -> Vec3 {
        point * 2.0
    }

    fn effect_text(&self, name: &[u8], text: EffectText) -> Option<Vec<u8>> {
        let is_known = name == b"known";
        is_known.then(|| match text {
            EffectText::Name => b"cfg.known".to_vec(),
            EffectText::Script => b"count 1".to_vec(),
        })
    }
}

fn started(body: &str, spec: Spec<'_>) -> Client {
    let source = format!("{EFFECTS}void() CSQC_WorldLoaded = {{ {body} }};");
    Spec {
        source: &source,
        devices: ClientDevices::new(Rc::new(Playing)),
        ..spec
    }
    .start()
}

/// What a program asks for that does `body`, and what it prints.
fn asked_with(body: &str, spec: Spec<'_>) -> (Vec<Effect>, String) {
    let mut client = started(body, spec);
    (client.program.take_asked().effects, client.printed())
}

fn asked(body: &str) -> Vec<Effect> {
    asked_with(body, Spec::default()).0
}

fn printed(body: &str) -> String {
    asked_with(body, Spec::default()).1
}

fn sound(name: &str) -> ClientSound {
    ClientSound::at(Vec3::ZERO, name.as_bytes())
}

fn choices(named: &[(&str, f32)]) -> Vec<(Vec<u8>, f32)> {
    let owned = |(name, count): &(&str, f32)| (name.as_bytes().to_vec(), *count);
    named.iter().map(owned).collect()
}

const PLACE: Vec3 = Vec3::new(1.0, 2.0, 3.0);

fn burst(named: &[(&str, f32)], plain: Option<(i32, i32)>) -> Effect {
    Effect::Burst(Burst {
        choices: choices(named),
        place: PLACE,
        direction: None,
        plain: plain.map(|(color, count)| PlainParticles { color, count }),
    })
}

// spec CSM-14.1: a sound is the program's own entity's, where the middle of a brush model is
// spec CSM-14.2: the pitch is in percent, and what is not given is 0
#[test]
fn a_program_plays_sounds() {
    let effects = asked(
        "
    entity e = spawn();
    e.origin = '10 0 0'; e.mins = '0 0 0'; e.maxs = '20 40 60'; e.velocity = '0 0 5';
    sound(e, 2, \"a.wav\", 0.5, 1);
    e.solid = 4;
    sound(e, 3, \"a.wav\", 1, 2, 150, 4, 0.25);
    pointsound('1 2 3', \"b.wav\", 0.5, 3, 50);
    sound(e, 2, \"\", 1, 1);
    ambientsound('1 2 3', \"c.wav\", 0.5, 3);
    localsound(\"d.wav\");
    localsound(\"d.wav\", 5, 0.5);",
    );
    let own = ClientSound {
        entity: EdictNumber::new(1),
        channel: 2,
        place: Some(Vec3::new(10.0, 0.0, 0.0)),
        velocity: Vec3::new(0.0, 0.0, 5.0),
        volume: 0.5,
        ..sound("a.wav")
    };
    let brush = ClientSound {
        channel: 3,
        place: Some(Vec3::new(20.0, 20.0, 30.0)),
        volume: 1.0,
        attenuation: 2.0,
        rate: 1.5,
        flags: 4,
        offset: 0.25,
        ..own.clone()
    };
    let there = ClientSound {
        place: Some(PLACE),
        volume: 0.5,
        attenuation: 3.0,
        rate: 0.5,
        ..sound("b.wav")
    };
    // spec CSM-14.4: a local sound is in the player's head, as loud wherever the player is
    let local = ClientSound {
        place: None,
        attenuation: 0.0,
        flags: 4 | 32 | 2048,
        ..sound("d.wav")
    };
    let louder = ClientSound {
        channel: 5,
        volume: 0.5,
        ..local.clone()
    };
    let always = Effect::StaticSound {
        place: PLACE,
        name: b"c.wav".to_vec(),
        volume: 0.5,
        attenuation: 3.0,
    };
    assert_eq!(
        effects,
        [
            Effect::Sound(own),
            Effect::Sound(brush),
            Effect::Sound(there),
            always,
            Effect::Sound(local),
            Effect::Sound(louder),
        ]
    );
}

// spec CSM-14.3: a sound that plays is changed, and one that does not is started; what the program
// asked for a moment ago counts as done
#[test]
fn a_program_follows_its_sounds() {
    let (effects, text) = asked_with(
        "
    print(sprintf(\"%g %g %g\\n\", soundlength(\"a.wav\"), soundlength(\"none.wav\"), getqueuedaudiotime()));
    print(sprintf(\"%g %g\\n\", getsoundtime(world, 3), getchannellevel(world, 3)));
    print(sprintf(\"%g %g\\n\", getsoundtime(world, 4), getchannellevel(world, 4)));
    print(sprintf(\"%g\\n\", soundupdate(world, 3, \"\", 0.5, 1)));
    print(sprintf(\"%g\\n\", soundupdate(world, 4, \"a.wav\", 0.5, 1, 0, 0, 0.5)));
    print(sprintf(\"%g\\n\", getsoundtime(world, 4)));
    print(sprintf(\"%g\\n\", soundupdate(world, 4, \"\", -1, 1)));
    print(sprintf(\"%g\\n\", getsoundtime(world, 4)));
    stopsound(world, 3);
    print(sprintf(\"%g\\n\", getsoundtime(world, 3)));
    print(sprintf(\"%g\\n\", soundupdate(world, 9, \"\", 1, 1)));",
        Spec::default(),
    );
    assert_eq!(
        text,
        "2.5 0 1.5\n0.75 0.25\n-1 -1\n1\n0\n0.5\n1\n-1\n-1\n0\n"
    );
    let kinds: Vec<_> = effects
        .iter()
        .map(|effect| match effect {
            Effect::ChangeSound(sound) => ("change", sound.channel),
            Effect::Sound(sound) => ("start", sound.channel),
            Effect::StopSound { channel, .. } => ("stop", *channel),
            _ => ("other", 0),
        })
        .collect();
    assert_eq!(
        kinds,
        [("change", 3), ("start", 4), ("change", 4), ("stop", 3)]
    );
}

// spec CSM-14.5: samples of one and two bytes are queued, and a bad call says so
#[test]
fn a_program_queues_its_own_samples() {
    let (effects, text) = asked_with(
        "
    int *data = memalloc(16i);
    *data = 0x0180ff00i;
    print(sprintf(\"%g\", queueaudio(8000i, 1i, 8i, data, 4i)));
    print(sprintf(\" %g\", queueaudio(8000i, 2i, -8i, data, 2i)));
    print(sprintf(\" %g\", queueaudio(8000i, 2i, -16i, data, 1i)));
    print(sprintf(\" %g\", queueaudio(0i, 1i, 8i, data, 4i)));
    print(sprintf(\" %g\", queueaudio(8000i, 3i, 8i, data, 4i)));
    print(sprintf(\" %g\", queueaudio(8000i, 1i, 8i, data, 0i)));
    print(sprintf(\" %g\", queueaudio(8000i, 1i, 16i, data, 1i)));
    print(sprintf(\" %g\", queueaudio(8000i, 1i, 8i, data, 0x7fffffffi)));",
        Spec::default(),
    );
    assert_eq!(text, "1 1 1 -1 -1 -1 -2 -1");
    let audio = |channels, samples: &[i16]| {
        Effect::Audio(QueuedAudio {
            rate: 8000,
            channels,
            samples: samples.to_vec(),
        })
    };
    assert_eq!(
        effects,
        [
            audio(1, &[-0x8000, 0x7f00, 0, -0x7f00]),
            audio(2, &[0, -0x100, -0x8000, 0x100]),
            audio(2, &[-0x100, 0x180]),
        ]
    );
}

// spec CSM-15.1: the server's effects have its numbers, and the program's own are below 0
// spec CSM-15.2: an effect's text is what the client has, and none for an unknown number
// spec CSM-15.3: an effect at a point has a direction and a count, and no number shows nothing
#[test]
fn a_program_names_particle_effects() {
    let spec = Spec {
        effects: &["", "server"],
        ..Spec::default()
    };
    let (effects, text) = asked_with(
        "
    print(sprintf(\"%g %g \", particleeffectnum(\"server\"), particleeffectnum(\"known\")));
    print(sprintf(\"%g %g\\n\", particleeffectnum(\"own\"), particleeffectnum(\"known\")));
    print(sprintf(\"%s|%s\", particleeffectquery(-1, 0), particleeffectquery(-1, 1)));
    print(sprintf(\"|%s|%s\\n\", particleeffectquery(-2, 0), particleeffectquery(77, 0)));
    pointparticles(1, '1 2 3');
    pointparticles(-2, '1 2 3', '4 5 6', 7);
    pointparticles(0, '1 2 3');
    pointparticles(2, '1 2 3');
    pointparticles(-9, '1 2 3');",
        spec,
    );
    assert_eq!(text, "1 -1 -2 -1\ncfg.known|count 1||\n");
    let shown = |name, count, direction| {
        Effect::Burst(Burst {
            choices: choices(&[(name, count)]),
            place: PLACE,
            direction: Some(direction),
            plain: None,
        })
    };
    assert_eq!(
        effects,
        [
            shown("server", 1.0, Vec3::ZERO),
            shown("own", 7.0, Vec3::new(4.0, 5.0, 6.0)),
        ]
    );
}

// spec CSM-15.1: an effect that the server names later has its number from then on, and the
// program has room for 1023 of its own
#[test]
fn effects_are_named_while_the_program_runs() {
    let source = format!(
        "{EFFECTS}
    float(string cmd) CSQC_ConsoleCommand = {{ return 0; }};
    void(string cmd) GameCommand = {{
        print(sprintf(\"%g \", particleeffectnum(\"late\")));
        for (float i = 0; i < 1022; i++) particleeffectnum(sprintf(\"e%g\", i));
        print(sprintf(\"%g\\n\", particleeffectnum(\"more\")));
    }};"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    assert_eq!(client.command(), "-1 0\n");
    client.program.learn_effect(0, b"nothing");
    client.program.learn_effect(2, b"late");
    // The server's list ends at its first empty name.
    assert_eq!(client.command(), "-1 0\n");
    client.program.learn_effect(1, b"first");
    assert_eq!(client.command(), "2 0\n");
}

// spec CSM-15.4: the entity and the effect of a trail may come in either order
// spec CSM-15.5: particles in a box fall, or go from corner to corner as a trail
#[test]
fn a_program_shows_trails_and_boxes() {
    let settings = [("developer", "1")];
    let spec = Spec {
        effects: &["", "smoke"],
        settings: &settings,
        ..Spec::default()
    };
    let (effects, text) = asked_with(
        "
    entity e = spawn();
    trailparticles(1, e, '0 0 0', '1 2 3');
    trailparticles_dp(e, 1, '0 0 0', '1 2 3');
    trailparticles(5, e, '0 0 0', '1 2 3');
    boxparticles(1, e, '0 0 0', '1 2 3', '0 0 1', '0 0 2', 20);
    boxparticles(1, e, '0 0 0', '1 2 3', '0 0 1', '0 0 2', 20, 128);
    boxparticles(5, e, '0 0 0', '1 2 3', '0 0 1', '0 0 2', 20, 128);
    boxparticles(5, e, '0 0 0', '1 2 3', '0 0 1', '0 0 2', 20, 3);
    boxparticles(5, e, '0 0 0', '1 2 3', '0 0 1', '0 0 2', 20, 3);",
        spec,
    );
    assert_eq!(text, "PF_cs_boxparticles: flags & 3 is not supported\n");
    let trail = Trail {
        effect: b"smoke".to_vec(),
        start: Vec3::ZERO,
        end: PLACE,
        seconds: 0.05,
        entity: EdictNumber::new(1),
        plain: PlainTrail::Nothing,
    };
    let across = Trail {
        seconds: 1.0,
        entity: EdictNumber::WORLD,
        ..trail.clone()
    };
    let cube = Cube {
        effect: Some(b"smoke".to_vec()),
        corners: [Vec3::ZERO, PLACE],
        velocities: [Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 2.0)],
        count: 20.0,
        color: 0,
        fall: Fall::Falls,
        jitter: 0.0,
    };
    let unknown = Cube {
        effect: None,
        ..cube
    };
    assert_eq!(
        effects,
        [
            Effect::Trail(trail.clone()),
            Effect::Trail(trail),
            Effect::Cube(cube),
            Effect::Trail(across),
            Effect::Cube(unknown.clone()),
            Effect::Cube(unknown),
        ]
    );
}

// spec CSM-15.6: `particle` takes its count from the colour; Hexen II's particles are spread in
// three ways; `effect` shows a model that the game has
#[test]
fn a_program_shows_particles_without_a_name() {
    let spec = Spec {
        files: vec![("progs/s.spr", vec![1])],
        ..Spec::default()
    };
    let (effects, text) = asked_with(
        "
    particle('1 2 3', '4 5 6', 7, 99);
    particle2('1 2 3', '0 0 0', '4 5 6', 7, 8, 9);
    particle3('1 2 3', '4 5 6', 7, 8, 9);
    particle4('1 2 3', 4, 7, 8, 9);
    te_particlecube('0 0 0', '1 2 3', '4 5 6', 7, 8, 0, 9);
    te_particlecube('0 0 0', '1 2 3', '4 5 6', 7, 8, 1, 9);
    te_bloodshower('0 0 0', '1 2 3', 50, 7);
    te_particlerain('0 0 0', '1 2 3', '4 5 6', 7, 8);
    te_particlesnow('0 0 0', '1 2 3', '4 5 6', 7, 8);
    effect('1 2 3', \"progs/s.spr\", 2, 5, 10);
    effect('1 2 3', \"progs/none.spr\", 2, 5, 10);",
        spec,
    );
    assert_eq!(text, "PF_cl_effect: Couldn't load model progs/none.spr\n");
    let far = Vec3::new(4.0, 5.0, 6.0);
    let scatter = |spread| {
        Effect::Scatter(Scatter {
            place: PLACE,
            spread,
            color: 7,
            kind: 8,
            count: 9,
        })
    };
    let cube = Cube {
        effect: None,
        corners: [Vec3::ZERO, PLACE],
        velocities: [far; 2],
        count: 7.0,
        color: 8,
        fall: Fall::Floats,
        jitter: 9.0,
    };
    let falls = Cube {
        fall: Fall::Falls,
        ..cube.clone()
    };
    let shower = Cube {
        effect: Some(b"te_bloodshower".to_vec()),
        velocities: [Vec3::new(0.0, 0.0, -50.0); 2],
        color: 0,
        jitter: 0.0,
        ..cube
    };
    let weather = |kind| {
        Effect::Weather(Weather {
            kind,
            corners: [Vec3::ZERO, PLACE],
            velocity: far,
            count: 7.0,
            color: 8,
        })
    };
    assert_eq!(
        effects,
        [
            Effect::Burst(Burst {
                choices: Vec::new(),
                place: PLACE,
                direction: Some(far),
                plain: Some(PlainParticles { color: 7, count: 7 }),
            }),
            scatter(Spread::Between([Vec3::ZERO, far])),
            scatter(Spread::Box(far)),
            scatter(Spread::Radius(4.0)),
            Effect::Cube(cube),
            Effect::Cube(falls),
            Effect::Cube(shower),
            weather(WeatherKind::Rain),
            weather(WeatherKind::Snow),
            Effect::Model(ModelEffect {
                name: b"progs/s.spr".to_vec(),
                place: PLACE,
                first_frame: 2,
                frames: 5,
                rate: 10.0,
            }),
        ]
    );
}

// spec CSM-15.7: each shot has the effects that stand in for one that the client does not have
#[test]
fn shots_name_what_stands_in_for_them() {
    let effects = asked(
        "
    te_gunshot('1 2 3');
    te_gunshot('1 2 3', 3);
    te_gunshotquad('1 2 3');
    te_bloodqw('1 2 3', 2);
    te_lightningblood('1 2 3');
    te_spike('1 2 3');
    te_spikequad('1 2 3');
    te_superspike('1 2 3');
    te_superspikequad('1 2 3');
    te_lavasplash('1 2 3');
    te_teleport('1 2 3');
    te_plasmaburn('1 2 3');",
    );
    let shot = ("TE_GUNSHOT", 1.0);
    let spike = [("TE_SPIKE", 1.0), ("TE_GUNSHOT", 10.0)];
    let strong = [
        ("TE_SUPERSPIKE", 1.0),
        ("TE_SPIKE", 2.0),
        ("TE_GUNSHOT", 20.0),
    ];
    let quad = |name, others: &[(&'static str, f32)]| [&[(name, 1.0)], others].concat();
    assert_eq!(
        effects,
        [
            burst(&[shot], Some((0, 20))),
            burst(&[("TE_GUNSHOT", 3.0)], Some((0, 60))),
            burst(&quad("te_gunshotquad", &[shot]), Some((0, 20))),
            burst(&[("TE_QWBLOOD", 2.0), ("TE_BLOOD", 2.0)], Some((73, 40))),
            burst(&[("TE_LIGHTNINGBLOOD", 1.0)], Some((225, 50))),
            burst(&spike, Some((0, 10))),
            burst(&quad("te_spikequad", &spike), Some((0, 10))),
            burst(&strong, Some((0, 20))),
            burst(&quad("te_superspikequad", &strong), Some((0, 20))),
            burst(&[("TE_LAVASPLASH", 1.0)], None),
            burst(&[("TE_TELEPORT", 1.0)], None),
            burst(&[("te_plasmaburn", 1.0)], Some((15, 50))),
        ]
    );
}

// spec CSM-15.7: blood and sparks fly the way that the program says; a beam is the entity's
#[test]
fn sprays_and_beams_go_where_the_program_says() {
    let effects = asked(
        "
    te_blood('1 2 3', '4 5 6', 2);
    te_spark('1 2 3', '4 5 6', 7);
    entity e = spawn();
    te_lightning1(e, '0 0 0', '1 2 3');
    te_lightning2(e, '0 0 0', '1 2 3');
    te_lightning3(e, '0 0 0', '1 2 3');
    te_beam(world, '0 0 0', '1 2 3');",
    );
    let spray = |named: &[(&str, f32)], plain| {
        Effect::Burst(Burst {
            choices: choices(named),
            place: PLACE,
            direction: Some(Vec3::new(4.0, 5.0, 6.0)),
            plain,
        })
    };
    let blood = PlainParticles {
        color: 73,
        count: 40,
    };
    let beam = |kind, entity| {
        Effect::Beam(Beam {
            kind,
            entity: EdictNumber::new(entity),
            start: Vec3::ZERO,
            end: PLACE,
        })
    };
    assert_eq!(
        effects,
        [
            spray(&[("TE_BLOOD", 2.0), ("TE_QWBLOOD", 2.0)], Some(blood)),
            spray(&[("TE_SPARK", 7.0)], None),
            beam(BeamKind::Lightning1, 1),
            beam(BeamKind::Lightning2, 1),
            beam(BeamKind::Lightning3, 1),
            beam(BeamKind::Grapple, 0),
        ]
    );
}

// spec CSM-15.8: an explosion is particles, a mark on the walls, a light and a sound
#[test]
fn explosions_flash_and_sound() {
    let boom = || Effect::Sound(ClientSound::at(PLACE, b"weapons/r_exp3.wav"));
    let scorch = || {
        Effect::Stain(Stain {
            place: PLACE,
            color: [-1; 3],
            radius: 100.0,
        })
    };
    let plain = Some((107, 1024));
    let flash = Flash {
        place: PLACE,
        radius: 350.0,
        seconds: 1.0,
        decay: 300.0,
        color: Vec3::new(0.2, 0.155, 0.05),
        fade: Vec3::new(0.196, 0.23, 0.12),
    };
    assert_eq!(
        asked("te_explosion('1 2 3'); te_explosionquad('1 2 3');"),
        [
            burst(&[("TE_EXPLOSION", 1.0)], plain),
            scorch(),
            Effect::Flash(flash),
            boom(),
            burst(&[("te_explosionquad", 1.0), ("TE_EXPLOSION", 1.0)], plain),
            scorch(),
            Effect::Flash(flash),
            boom(),
        ]
    );
    let short = Flash {
        seconds: 0.5,
        fade: Vec3::ZERO,
        ..flash
    };
    let colored = Flash {
        color: Vec3::new(1.0, 0.5, 0.0) * 0.4,
        ..short
    };
    let white = Flash {
        color: Vec3::splat(1.0),
        ..short
    };
    let ranged = [("TE_EXPLOSION2_16_8", 1.0), ("TE_EXPLOSION", 1.0)];
    assert_eq!(
        asked("te_explosionrgb('1 2 3', '1 0.5 0'); te_explosion2('1 2 3', 16, 8);"),
        [
            burst(&[("TE_EXPLOSION", 1.0)], plain),
            scorch(),
            Effect::Flash(colored),
            boom(),
            burst(&ranged, None),
            Effect::Flash(white),
            boom(),
        ]
    );
}

// spec CSM-15.8: the player's setting makes the light of explosions smaller, or takes it away
#[test]
fn the_light_of_explosions_is_the_players_choice() {
    let radius = |setting| {
        let settings = [("r_explosionlight", setting)];
        let spec = Spec {
            settings: &settings,
            ..Spec::default()
        };
        let (effects, _) = asked_with("te_explosion('1 2 3');", spec);
        effects.iter().find_map(|effect| match effect {
            Effect::Flash(flash) => Some(flash.radius),
            _ => None,
        })
    };
    assert_eq!(radius("0.5"), Some(250.0));
    assert_eq!(radius("9"), Some(350.0));
    assert_eq!(radius("0"), None);
}

// spec CSM-15.8: the other effects with a sound or a light
#[test]
fn other_effects_flash_or_sound() {
    let effects = asked(
        "
    te_tarexplosion('1 2 3');
    te_wizspike('1 2 3');
    te_knightspike('1 2 3');
    te_customflash('1 2 3', 100, 4, '1 0.5 0');
    te_smallflash('1 2 3');",
    );
    let hit = || Effect::Sound(ClientSound::at(PLACE, b"hknight/hit.wav"));
    assert_eq!(
        effects,
        [
            burst(&[("TE_TAREXPLOSION", 1.0)], None),
            Effect::Sound(ClientSound::at(PLACE, b"weapons/r_exp3.wav")),
            burst(&[("TE_WIZSPIKE", 1.0)], Some((20, 30))),
            hit(),
            burst(&[("TE_KNIGHTSPIKE", 1.0)], Some((226, 20))),
            hit(),
            Effect::Flash(Flash {
                place: PLACE,
                radius: 100.0,
                seconds: 4.0,
                decay: 25.0,
                color: Vec3::new(0.5, 0.25, 0.0),
                fade: Vec3::ZERO,
            }),
            Effect::Flash(Flash {
                place: PLACE,
                radius: 200.0,
                seconds: 0.2,
                decay: 1000.0,
                color: Vec3::splat(2.0),
                fade: Vec3::ZERO,
            }),
        ]
    );
}

// spec CSM-15.9: `te_flamejet` reads the server's message, whatever the program gives it
#[test]
fn a_flame_jet_is_read_from_the_message() {
    let source = format!(
        "{EFFECTS}float() CSQC_Parse_TempEntity = {{ te_flamejet('0 0 0', '0 0 0', 1); return 1; }};"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let mut message = Vec::new();
    for coordinate in [1_i16, 2, 3, 4, 5, 6] {
        message.extend((coordinate * 8).to_le_bytes());
    }
    message.push(9);
    let (done, at) = client.read(&message, Packet::TempEntity);
    assert!(done.unwrap());
    assert_eq!(at, message.len());
    assert_eq!(
        client.program.take_asked().effects,
        [Effect::Burst(Burst {
            choices: choices(&[("TE_FLAMEJET", 9.0)]),
            place: PLACE,
            direction: Some(Vec3::new(4.0, 5.0, 6.0)),
            plain: Some(PlainParticles {
                color: 232,
                count: 9,
            }),
        })]
    );
}

// spec CSM-16.1: a style is up to 63 letters and a colour, and one without letters is white
// spec CSM-16.2: the program reads the client's styles, and those that nobody has set are white
#[test]
fn a_program_sets_and_reads_light_styles() {
    let long = "z".repeat(70);
    let body = format!(
        "
    lightstyle(3, \"mz\", '1 0.5 0');
    lightstyle(5, \"\", '1 0.5 0');
    lightstyle(-1, \"a\");
    lightstyle(65536, \"a\");
    lightstyle(6, \"{long}\");
    vector c = '9 9 9';
    string s = getlightstyle(3, c); print(sprintf(\"%s %v\\n\", s, c));
    s = getlightstyle(4, c); print(sprintf(\"%s %v\\n\", s, c));
    s = getlightstyle(5, c); print(sprintf(\"%s %v\\n\", s, c));
    s = getlightstyle(7, c); print(sprintf(\"%s %v\\n\", s, c));"
    );
    let (effects, text) = asked_with(&body, Spec::default());
    assert_eq!(text, "mz 1 0.5 0\n 1 1 1\n 1 1 1\n 0 0 0\n");
    let style = |number, pattern: &str, color| {
        Effect::LightStyle(LightStyle {
            number,
            pattern: pattern.as_bytes().to_vec(),
            color,
        })
    };
    let white = Vec3::splat(1.0);
    assert_eq!(
        effects,
        [
            style(3, "mz", Vec3::new(1.0, 0.5, 0.0)),
            style(5, "", white),
            style(6, &"z".repeat(63), white),
        ]
    );
}

// spec CSM-16.2: what the server sets, the program reads
#[test]
fn a_program_reads_the_servers_styles() {
    let source = format!(
        "{EFFECTS}void(string cmd) GameCommand = {{
        vector c; string s = getlightstyle(2, c); print(sprintf(\"%s %v\\n\", s, c)); }};"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let style = LightStyle {
        number: 2,
        pattern: b"abc".to_vec(),
        color: Vec3::new(0.0, 1.0, 0.0),
    };
    assert_eq!(
        client.program.set_light_style(style.clone()),
        Some(style.clone())
    );
    let beyond = LightStyle {
        number: 65536,
        ..style
    };
    assert_eq!(client.program.set_light_style(beyond), None);
    assert_eq!(client.command(), "abc 0 1 0\n");
}

// spec CSM-16.3: a style's colour is as bright as its letter of now, which the player's settings
// change; the time of the test's client is 3
#[test]
fn a_styles_brightness_goes_by_its_letters() {
    let body = "
    lightstyle(0, \"abc\", '1 0.5 0');
    lightstyle(1, \"=0.5\");
    print(sprintf(\"%v|%v|\", getlightstylergb(0) * 256, getlightstylergb(1) * 256));
    print(sprintf(\"%v|%v\", getlightstylergb(9) * 256, getlightstylergb(-1) * 0));";
    let last = "|0 0 0";
    let shown = |settings: &[(&str, &str)]| {
        let spec = Spec {
            settings,
            ..Spec::default()
        };
        asked_with(body, spec).1
    };
    let refused = "PF_getlightstyle: stnum > MAX_LIGHTSTYLES";
    let expected = |values: &str| format!("{values}{refused}{last}");
    assert_eq!(
        shown(&[]).replace(refused, ""),
        expected("0 0 0|128 128 128|264 264 264").replace(refused, "")
    );
    assert!(shown(&[]).contains(refused));
    // 31 letters on is the second.
    let faster = shown(&[("r_lightstylespeed", "10.34"), ("r_lightstylescale", "2")]);
    assert!(faster.starts_with("44 22 0|256 256 256|"), "{faster}");
    assert!(faster.contains("528 528 528"), "{faster}");
    // Half way from the first to the second.
    let smooth = shown(&[
        ("r_lightstylespeed", "10.1666669"),
        ("r_lightstylesmooth", "1"),
    ]);
    assert!(smooth.starts_with("11 5.5 0|"), "{smooth}");
    let apart = shown(&[
        ("r_lightstylespeed", "10.1666669"),
        ("r_lightstylesmooth", "1"),
        ("r_lightstylesmooth_limit", "0"),
    ]);
    assert!(apart.starts_with("0 0 0|"), "{apart}");
}

// spec CSM-16.4: `getlight` gives what the client's map has there
#[test]
fn a_program_asks_for_the_light_of_a_place() {
    assert_eq!(
        printed("print(sprintf(\"%v\", getlight('1 2 3')));"),
        "2 4 6"
    );
}
