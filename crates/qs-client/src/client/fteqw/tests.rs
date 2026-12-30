// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client of FTEQW's server makes of its messages. The messages themselves are pinned in
//! qs-sim.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed unwrap or index is a failed test, and the numbers are exact fractions"
)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_progs::Game;
use qs_sim::client_program::{
    Beam, BeamKind, Burst, ClientFrame, ClothesColor, Effect, Event as ProgramEvent, Flash,
    LightStyle, ModelEffect, MoveRules, Pace as MovePace, Packet, Part, PlainParticles, PlainTrail,
    Scatter, SentEntity, SentShape, Spread, Stain, Stats, Trail,
};
use qs_sim::fteqw_network::{MessageReader, ProgramRead, Recorded, SolidSize, Spot};
use qs_sim::protocol::Protocol;
use qs_sim::reading::Reader;
use qs_units::{Axis, Vec3};

use super::{FteqwSettings, Pace, ServerClock, Shower};
use crate::client::{
    Client, ClientLimits, Demo, DemoRecorder, DemoTrack, Event, MissionPacks, ParseError,
};
use crate::fitz_tests::{NoRandom, datagram, msg, serverinfo};
use crate::models::{ModelInfo, ModelKind, Models, ProgramStart};
use crate::scene::Scene;

const MODEL: u16 = 2;
const SPRITE: &str = "progs/s_explod.spr";
const FRAMES: usize = 6;

/// The map and an alias model that the fixtures name; `progs/u.mdl` is missing.
struct Some3;

impl Models for Some3 {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        let kind = match name {
            "maps/test.bsp" | "*1" => ModelKind::Brush,
            "progs/t.mdl" | "progs/late.mdl" => ModelKind::Alias { frames: Vec::new() },
            SPRITE => ModelKind::Sprite { frames: FRAMES },
            _ => return None,
        };
        Some(ModelInfo {
            kind,
            ..ModelInfo::brush()
        })
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// What FTEQW's server says of `entities` at `time`.
pub(in crate::client) fn told(time: f32, entities: &[SentEntity]) -> Vec<u8> {
    let mut server = MessageReader::default();
    server.entities.time = time;
    for sent in entities {
        server.entities.entities.insert(sent.entity, sent.clone());
    }
    let messages = server.recorded(Recorded {
        game: Game::Quake,
        protocol: Protocol::NETQUAKE,
        statics: &[],
        stats: &Stats::default(),
        styles: &BTreeMap::new(),
    });
    messages.concat()
}

pub(in crate::client) fn entity(number: usize, model: u16, origin: [f32; 3]) -> SentEntity {
    SentEntity {
        entity: EdictNumber::new(number),
        model,
        origin: origin.into(),
        ..SentEntity::default()
    }
}

/// A client of Quake's protocol that is in the level.
struct Player {
    client: Client,
    said: Vec<Event>,
}

impl Player {
    fn new() -> Self {
        let client = Client::with_limits(MissionPacks::Standard, ClientLimits::default());
        let mut player = Self {
            client: client.of_fteqw(FteqwSettings::default()),
            said: Vec::new(),
        };
        let mut signon = msg(Protocol::NETQUAKE);
        for stage in 1..=3 {
            signon.write_byte(25);
            signon.write_byte(stage);
        }
        player.hear(0.0, &[serverinfo(Protocol::NETQUAKE), signon.take()]);
        player
    }

    fn try_hear(&mut self, frametime: f32, packets: &[Vec<u8>]) -> Result<(), ParseError> {
        let events = self
            .client
            .frame(frametime, packets, &mut Some3, &mut NoRandom)?;
        self.said.extend(events);
        Ok(())
    }

    fn hear(&mut self, frametime: f32, packets: &[Vec<u8>]) {
        self.try_hear(frametime, packets).unwrap();
    }

    /// Hears where the entities are at `time`, `frametime` after the last frame.
    fn see(&mut self, frametime: f32, time: f32, entities: &[SentEntity]) {
        let clock = datagram(Protocol::NETQUAKE, time, &[]);
        self.hear(frametime, &[clock, told(time, entities)]);
    }

    fn show(&mut self, effect: Effect) {
        let shower = Shower::Server;
        self.client
            .show_effect(shower, effect, &mut NoRandom, &mut self.said);
    }

    fn scene(&mut self) -> Scene {
        self.client.scene()
    }

    fn printed(&self) -> String {
        let texts = self.said.iter().filter_map(|event| match event {
            Event::Print(text) => Some(String::from_utf8_lossy(text)),
            _ => None,
        });
        texts.collect()
    }
}

fn burst(name: &str) -> Burst {
    Burst {
        choices: vec![(name.as_bytes().to_vec(), 1.0)],
        place: Vec3::ZERO,
        direction: None,
        plain: None,
    }
}

// spec FTENET-9.1: an entity is halfway when half the time between two messages has gone by
#[test]
fn an_entity_moves_between_two_messages() {
    let mut player = Player::new();
    let still = [entity(2, MODEL, [0.0; 3])];
    player.see(0.0, 1.0, &still);
    for step in 1..8_u8 {
        player.see(0.0625, f32::from(step).mul_add(0.0625, 1.0), &still);
    }
    player.see(0.0625, 1.5, &[entity(2, MODEL, [16.0, 0.0, 0.0])]);
    player.hear(0.03125, &[]);
    let scene = player.scene();
    let [drawn] = &*scene.drawn else {
        return assert_eq!(scene.drawn.len(), 1);
    };
    assert_eq!(drawn.model_name, "progs/t.mdl");
    assert_eq!(drawn.origin, Vec3::new(8.0, 0.0, 0.0));
    let sent = player.client.sent_entities();
    assert_eq!(sent.len(), 1, "an agent is told where the message has it");
    assert!(sent.iter().all(|sent| sent.origin.x() == 16.0));
    let program = player.client.fteqw_entities().unwrap();
    let place = |sent: &SentEntity| sent.shifted.origin;
    assert_eq!(
        program.first().map(place),
        Some(Vec3::new(8.0, 0.0, 0.0)),
        "a client's program finds it where it is shown"
    );
    player.see(0.0625, 1.5625, &[]);
    assert!(player.scene().drawn.is_empty(), "it is gone");
}

// spec FTENET-11.7: the map's own parts are drawn as those of the other games are
#[test]
fn a_part_of_the_map_is_drawn_with_the_map() {
    let mut player = Player::new();
    let mut names = msg(Protocol::NETQUAKE);
    names.write_byte(77);
    names.write_short(4);
    names.write_string(b"*1");
    player.hear(0.0, &[names.take()]);
    let door = SentEntity {
        frame: 1,
        opacity: 127,
        ..entity(3, 4, [32.0, 0.0, 0.0])
    };
    player.see(0.0, 1.0, &[door]);
    let scene = player.scene();
    assert!(scene.drawn.is_empty());
    let door = scene.entities.iter().find(|part| part.model.get() == 4);
    let door = door.unwrap();
    assert_eq!((door.entity.get(), door.frame), (3, 1));
    assert_eq!(door.origin, Vec3::new(32.0, 0.0, 0.0));
    assert!((door.alpha.decode() - 0.5).abs() < 0.01);
}

// spec FTENET-10.1: an entity that the client's program draws itself is not drawn
#[test]
fn an_entity_is_left_to_the_clients_program() {
    let mut player = Player::new();
    player.client.leave_to_program(vec![EdictNumber::new(2)]);
    let both = [entity(2, MODEL, [0.0; 3]), entity(3, MODEL, [0.0; 3])];
    player.see(0.0, 1.0, &both);
    let keys: Vec<_> = player.scene().drawn.iter().map(|drawn| drawn.key).collect();
    assert_eq!(keys, [3]);
}

// spec FTENET-11.8: the game goes on without a model, and stops without its map
#[test]
fn only_the_map_has_to_be_there() {
    let player = Player::new();
    assert!(
        player
            .printed()
            .contains("^&C0Unable to load progs/u.mdl\n")
    );
    struct Nothing;
    impl Models for Nothing {
        fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
            None
        }

        fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
            None
        }
    }
    let client = Client::with_limits(MissionPacks::Standard, ClientLimits::default());
    let mut client = client.of_fteqw(FteqwSettings::default());
    let packets = [serverinfo(Protocol::NETQUAKE)];
    let error = client.frame(0.0, &packets, &mut Nothing, &mut NoRandom);
    assert_eq!(
        error,
        Err(ParseError::ModelNotFound("maps/test.bsp".to_owned()))
    );
}

// spec FTENET-7.8: a model or a sound gets its number in the middle of a game
#[test]
fn a_model_is_named_later() {
    let mut player = Player::new();
    let mut names = msg(Protocol::NETQUAKE);
    for (number, name) in [
        (9, "progs/late.mdl"),
        (0x8000 | 3, "late.wav"),
        (0x4000 | 1, "te_teleport"),
    ] {
        names.write_byte(77);
        names.write_short(number);
        names.write_string(name.as_bytes());
    }
    player.said.clear();
    player.hear(0.0, &[names.take()]);
    assert_eq!(
        player.said,
        [
            Event::PrecacheModel {
                number: 9,
                name: "progs/late.mdl".to_owned()
            },
            Event::PrecacheSound {
                number: 3,
                name: "late.wav".to_owned()
            },
            Event::PrecacheEffect {
                number: 1,
                name: b"te_teleport".to_vec()
            },
        ]
    );
    player.see(0.0, 1.0, &[entity(2, 9, [0.0; 3])]);
    let scene = player.scene();
    assert!(
        scene
            .drawn
            .iter()
            .any(|drawn| drawn.model_name == "progs/late.mdl")
    );
}

// spec FTENET-5.1: a stat keeps its fraction, and the latest of both protocols stands
#[test]
fn a_stat_is_the_latest_of_both_protocols() {
    let mut player = Player::new();
    let mut stats = msg(Protocol::NETQUAKE);
    stats.write_byte(79);
    stats.write_byte(0);
    stats.write_float(24.5);
    stats.write_byte(78);
    stats.write_byte(40);
    stats.write_string(b"goal");
    stats.write_byte(3);
    stats.write_byte(100);
    stats.write_long(7);
    player.hear(0.0, &[stats.take()]);
    let known = player.client.fteqw_stats().unwrap();
    assert_eq!((known.number(0), known.whole(0)), (24.5, 24));
    assert_eq!((known.text(40), known.whole(100)), (&b"goal"[..], 7));
    assert_eq!(player.client.player.stats.first(), Some(&24));
    // The health of Quake's own message is 100.
    player.see(0.0, 1.0, &[]);
    assert_eq!(player.client.fteqw_stats().unwrap().number(0), 100.0);
}

// spec FTENET-7.9: the server's pictures are on the screen until it takes them away
#[test]
fn the_servers_pictures_change() {
    let mut player = Player::new();
    let mut show = msg(Protocol::NETQUAKE);
    show.write_byte(69);
    show.write_byte(0);
    show.write_string(b"slot");
    show.write_string(b"gfx/a.lmp");
    show.write_short(8);
    show.write_short(16);
    player.hear(0.0, &[show.take()]);
    let pictures: Vec<_> = player.client.server_pictures().cloned().collect();
    let [picture] = &*pictures else {
        return assert_eq!(pictures.len(), 1);
    };
    assert_eq!(picture.name, b"gfx/a.lmp");
    let spot = Spot {
        zone: 0,
        x: 8,
        y: 16,
    };
    assert_eq!(picture.spot, spot);
    let mut hide = msg(Protocol::NETQUAKE);
    hide.write_byte(70);
    hide.write_string(b"slot");
    player.hear(0.0, &[hide.take()]);
    assert_eq!(player.client.server_pictures().count(), 0);
}

// spec FTENET-11.1: an effect is the particles of its name, or the plain ones when there are none
// of that name
#[test]
fn an_effect_is_found_by_its_name() {
    let count = |burst: Burst| {
        let mut player = Player::new();
        player.show(Effect::Burst(burst));
        player.scene().particles.len()
    };
    assert!(count(burst("TE_Explosion")) > 0, "in any case of letters");
    assert_eq!(count(burst("te_qwblood")), 20);
    assert_eq!(count(burst("te_lightningblood")), 50);
    assert!(count(burst("te_explosion2_10_4")) > 0);
    assert_eq!(count(burst("te_explosion2_10_400")), 0);
    assert_eq!(count(burst("fx_unknown")), 0);
    let plain = Some(PlainParticles {
        color: 73,
        count: 12,
    });
    let unknown = Burst {
        plain,
        ..burst("fx_unknown")
    };
    assert_eq!(count(unknown), 12);
    let second = Burst {
        choices: vec![
            (b"fx_unknown".to_vec(), 1.0),
            (b"te_qwgunshot".to_vec(), 2.0),
        ],
        ..burst("")
    };
    assert_eq!(count(second), 40, "the first that there is");
}

// spec FTENET-11.2: what one trail leaves of its way, the next one of the same entity goes on from
#[test]
fn a_trail_goes_on_where_the_last_one_ended() {
    let trail = |entity: usize, from: f32, to: f32| {
        Effect::Trail(Trail {
            effect: b"tr_rocket".to_vec(),
            start: Vec3::new(from, 0.0, 0.0),
            end: Vec3::new(to, 0.0, 0.0),
            seconds: 0.1,
            entity: EdictNumber::new(entity),
            plain: PlainTrail::Nothing,
        })
    };
    let count = |entity: usize| {
        let mut player = Player::new();
        for step in [0.0, 2.0, 4.0] {
            player.show(trail(entity, step, step + 2.0));
        }
        player.scene().particles.len()
    };
    assert_eq!(count(5), 2, "6 units with one to every 3");
    assert_eq!(count(0), 0, "nobody's trails are each their own");
}

// spec FTENET-11.3: a beam is a row of models, starts where its player is, and ends
#[test]
fn a_beam_follows_the_player_that_has_it() {
    let mut player = Player::new();
    let beam = |entity: usize| {
        Effect::Beam(Beam {
            kind: BeamKind::Lightning2,
            entity: EdictNumber::new(entity),
            start: Vec3::ZERO,
            end: Vec3::new(90.0, 0.0, 0.0),
        })
    };
    let bolts = |player: &mut Player| {
        let scene = player.scene();
        let bolts = scene.drawn.iter();
        let bolts = bolts.filter(|drawn| drawn.model_name == "progs/bolt2.mdl");
        bolts.map(|drawn| drawn.origin[Axis::X]).collect::<Vec<_>>()
    };
    player.see(0.0, 1.0, &[entity(1, MODEL, [30.0, 0.0, 0.0])]);
    player.show(beam(7));
    player.hear(0.0, &[]);
    assert_eq!(bolts(&mut player), [0.0, 30.0, 60.0]);
    player.show(beam(7));
    player.hear(0.0, &[]);
    assert_eq!(bolts(&mut player).len(), 3, "in the place of the last one");
    player.see(0.25, 1.25, &[entity(1, MODEL, [30.0, 0.0, 0.0])]);
    player.see(0.25, 1.5, &[entity(1, MODEL, [30.0, 0.0, 0.0])]);
    assert!(bolts(&mut player).is_empty());
    player.show(beam(1));
    player.hear(0.0, &[]);
    assert_eq!(bolts(&mut player), [30.0, 60.0], "from the player's own");
}

// spec FTENET-11.5: a model that an effect shows runs through its frames once
#[test]
fn a_model_is_shown_once() {
    let mut player = Player::new();
    let mut names = msg(Protocol::NETQUAKE);
    names.write_byte(77);
    names.write_short(5);
    names.write_string(SPRITE.as_bytes());
    player.hear(0.0, &[names.take()]);
    player.show(Effect::Model(ModelEffect {
        name: SPRITE.as_bytes().to_vec(),
        place: Vec3::ZERO,
        first_frame: 0,
        frames: 0,
        rate: 10.0,
    }));
    let mut shown = Vec::new();
    for step in 1..=10_u8 {
        let time = f32::from(step) * 0.125;
        player.see(0.125, time, &[]);
        let scene = player.scene();
        shown.push(scene.drawn.first().map(|drawn| drawn.scale));
    }
    assert_eq!(shown.first(), Some(&Some(1.0)));
    assert!(
        shown.iter().flatten().any(|scale| *scale < 1.0),
        "it shrinks at its end: {shown:?}"
    );
    assert_eq!(shown.last(), Some(&None));
}

// spec FTENET-11.4: a light loses some of each colour as time goes by
#[test]
fn a_light_fades_by_its_colours() {
    let mut player = Player::new();
    player.see(0.0, 1.0, &[]);
    player.see(0.0625, 1.0625, &[]);
    player.show(Effect::Flash(Flash {
        place: Vec3::ZERO,
        radius: 100.0,
        seconds: 1.0,
        decay: 0.0,
        color: Vec3::splat(1.0),
        fade: Vec3::new(2.0, 0.0, 0.0),
    }));
    player.see(0.0625, 1.125, &[]);
    let scene = player.scene();
    let colors: Vec<_> = scene.lights.iter().map(|light| light.color).collect();
    assert_eq!(colors, [[0.875, 1.0, 1.0]]);
    let mut player = Player::new();
    player.show(Effect::Burst(burst("te_muzzleflash")));
    player.hear(0.0, &[]);
    let scene = player.scene();
    assert_eq!((scene.lights.len(), scene.particles.len()), (1, 0));
}

// spec FTENET-11.6: weather, boxes of particles and marks show nothing
#[test]
fn some_effects_show_nothing() {
    let mut player = Player::new();
    player.show(Effect::Scatter(Scatter {
        place: Vec3::ZERO,
        spread: Spread::Radius(8.0),
        color: 1,
        kind: 0,
        count: 20,
    }));
    player.show(Effect::Stain(Stain {
        place: Vec3::ZERO,
        color: [1, 2, 3],
        radius: 40.0,
    }));
    let scene = player.scene();
    assert_eq!((scene.particles.len(), scene.drawn.len()), (0, 0));
}

// spec FTENET-7.6: the host is told of a sound by its name, and an agent hears it
#[test]
fn a_sound_is_the_hosts_to_play() {
    let mut player = Player::new();
    let mut sound = msg(Protocol::NETQUAKE);
    // `svcfte_soundextended`: no parts, entity 2's channel 1, sound 1, at 8 0 0.
    sound.write_byte(6);
    sound.write_byte(0);
    sound.write_short(2 << 3 | 1);
    sound.write_byte(1);
    for part in [8.0, 0.0, 0.0] {
        sound.write_coord(part);
    }
    player.hear(0.0, &[sound.take()]);
    let heard = player.said.iter().any(|event| {
        matches!(event, Event::Effect(Shower::Server, effect)
            if matches!(&**effect, Effect::Sound(sound) if sound.name == b"a.wav"))
    });
    assert!(heard);
    let (heard, _) = player.client.sounds_since(0);
    assert!(heard.iter().any(|sound| sound.name.contains("a.wav")));
}

/// A file in memory that a recorder writes and the test reads.
#[derive(Clone, Default)]
struct File(Rc<RefCell<Vec<u8>>>);

impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// spec FTENET-12.1, FTENET-12.2: a demo that starts in the middle of a level has all that the
// client knew then, with the fraction of a stat
#[test]
fn a_demo_started_later_has_the_entities() {
    let mut recorder = DemoRecorder::new();
    let client = Client::with_limits(MissionPacks::Standard, ClientLimits::default());
    let mut client = client.of_fteqw(FteqwSettings::default());
    let mut signon = msg(Protocol::NETQUAKE);
    signon.write_byte(25);
    signon.write_byte(1);
    let mut stats = msg(Protocol::NETQUAKE);
    stats.write_byte(79);
    stats.write_byte(50);
    stats.write_float(1.5);
    let mut style = Vec::new();
    let hear = |client: &mut Client, recorder: &mut DemoRecorder, packets: &[Vec<u8>]| {
        client
            .frame_recorded(0.0625, packets, recorder, &mut Some3, &mut NoRandom)
            .unwrap();
    };
    let mut start = serverinfo(Protocol::NETQUAKE);
    start.extend(signon.take());
    hear(&mut client, &mut recorder, &[start]);
    let still = [
        entity(2, MODEL, [16.0, 0.0, 0.0]),
        entity(9, MODEL, [0.0; 3]),
    ];
    hear(
        &mut client,
        &mut recorder,
        &[stats.take(), told(1.0, &still)],
    );
    let colored = Effect::LightStyle(LightStyle {
        number: 3,
        pattern: b"az".to_vec(),
        color: Vec3::new(1.0, 0.5, 0.0),
    });
    client.show_effect(Shower::Server, colored, &mut NoRandom, &mut style);
    let file = File::default();
    recorder
        .record(Box::new(file.clone()), DemoTrack::None, Some(&client))
        .unwrap();
    let moved = [entity(2, MODEL, [32.0, 0.0, 0.0])];
    let datagram = datagram(Protocol::NETQUAKE, 1.0625, &[]);
    hear(
        &mut client,
        &mut recorder,
        &[datagram, told(1.0625, &moved)],
    );
    recorder.stop([0.0; 3]).unwrap();

    let mut demo = Demo::open(file.0.borrow().clone()).unwrap();
    let playing = Client::with_limits(MissionPacks::Standard, ClientLimits::default());
    let mut playing = playing.of_fteqw(FteqwSettings::default());
    let mut knew = Vec::new();
    while let Ok(Some(message)) = demo.next_message() {
        let packet = [message.data.to_vec()];
        playing
            .frame(0.0625, &packet, &mut Some3, &mut NoRandom)
            .unwrap();
        let sent = playing.sent_entities();
        let numbers: Vec<_> = sent.iter().map(|sent| sent.number).collect();
        if !numbers.is_empty() && knew.last() != Some(&numbers) {
            knew.push(numbers);
        }
    }
    assert_eq!(playing.fteqw_stats().unwrap().number(50), 1.5);
    assert_eq!(playing.lightstyles().get(3).unwrap(), b"az");
    assert_eq!(knew, [vec![2, 9], vec![2]]);
}

// spec FTENET-11.9: the clock goes from one message's time to the next in the time between them
#[test]
fn the_clock_goes_between_two_messages() {
    let mut clock = ServerClock::default();
    clock.hear(1.0);
    clock.hear(1.0625);
    clock.now = 0.03125;
    clock.advance(0.03125, Pace::Between);
    assert_eq!(clock.shown, 1.031_25);
    clock.now = 1.0;
    clock.advance(1.0, Pace::Between);
    assert_eq!(clock.shown, 1.0625, "no further than the latest");
}

// spec FTENET-11.10: a clock that goes by itself is drawn to the times of the messages, and never
// goes back while it is between them
#[test]
fn a_drifting_clock_stays_near_the_messages() {
    let mut clock = ServerClock::default();
    let mut last = 0.0;
    for step in 1..200_u8 {
        let time = f32::from(step) * 0.0625;
        clock.hear(time);
        for _ in 0..4 {
            clock.advance(0.015_625, Pace::Drifting);
            assert!(clock.shown >= last, "{} after {last}", clock.shown);
            assert!(clock.shown <= time);
            last = clock.shown;
        }
        assert!(clock.shown > time - 0.5);
    }
}

/// What the client's program is shown.
fn frame_of(player: &Player) -> ClientFrame {
    let mut frame = ClientFrame::default();
    player.client.show_to_program(&mut frame);
    frame
}

// spec FTENET-13.1: a program sees the clocks, and no entities before the server has told of any
#[test]
fn a_program_sees_the_clocks() {
    let mut player = Player::new();
    assert!(frame_of(&player).entities.is_none());
    player.see(0.1, 1.0, &[entity(2, MODEL, [8.0; 3])]);
    player.see(0.1, 1.5, &[entity(2, MODEL, [16.0; 3])]);
    let frame = frame_of(&player);
    assert_eq!(frame.message_times, Some([1.0, 1.5]));
    assert_eq!(frame.server_time, frame.entities_at);
    assert!(frame.now > 0.0 && frame.time > frame.last_time);
    let sent = frame.entities.unwrap();
    assert_eq!(sent.first().unwrap().origin, Vec3::splat(16.0));
    assert_eq!(frame.entity_room, 3);
}

// spec FTENET-13.2: a program sees each player as the scoreboard has it, and one with -999 or -99
// frags only watches
#[test]
fn a_program_sees_the_players() {
    /// Where a serverinfo has the most players.
    const MOST_AT: usize = 5;
    let mut player = Player::new();
    let mut level = serverinfo(Protocol::NETQUAKE);
    level[MOST_AT] = 3;
    player.hear(0.0, &[level]);
    let mut names = msg(Protocol::NETQUAKE);
    for (slot, name, frags) in [(0, "ranger", 5), (1, "ghost", -99), (2, "", -999)] {
        names.write_byte(13);
        names.write_byte(slot);
        names.write_string(name.as_bytes());
        names.write_byte(14);
        names.write_byte(slot);
        names.write_short(frags);
    }
    names.write_byte(17);
    names.write_byte(0);
    names.write_byte(0x4d);
    player.hear(0.5, &[names.take()]);
    let mut frame = frame_of(&player);
    let [ranger, ghost, nobody, ..] = &*frame.players else {
        return assert_eq!(frame.players.len(), 3);
    };
    assert_eq!((&*ranger.name, ranger.frags), (b"ranger".as_slice(), 5));
    let clothes = [ranger.shirt, ranger.trousers];
    assert_eq!(clothes, [4, 13].map(ClothesColor::Row));
    let parts = [ranger, ghost, nobody].map(|player| player.part);
    assert_eq!(parts, [Part::Playing, Part::Watching, Part::Playing]);
    assert_eq!(ghost.userid, 1);
    let entered = ranger.entered_at;
    assert_eq!(entered, frame.now);
    // The time that a player came in stays as the game goes on.
    player.hear(0.5, &[]);
    player.client.show_to_program(&mut frame);
    assert_eq!(frame.players.first().unwrap().entered_at, entered);
    assert!(frame.now > entered);
}

// spec FTENET-13.3: the player stays its own when the view is from another entity
#[test]
fn a_program_sees_its_own_player() {
    let mut player = Player::new();
    let own = SentEntity {
        movetype: 3,
        velocity: [80, 0, -8],
        ..entity(1, MODEL, [32.0, 0.0, 0.0])
    };
    for view in [1, 7] {
        let mut setview = msg(Protocol::NETQUAKE);
        setview.write_byte(5);
        setview.write_short(view);
        player.hear(0.1, &[setview.take()]);
        player.see(0.1, 1.0, std::slice::from_ref(&own));
        let frame = frame_of(&player);
        let [seat] = &*frame.seats else {
            return assert_eq!(frame.seats.len(), 1);
        };
        assert_eq!((seat.player, seat.view_entity), (0, view));
        assert_eq!(seat.origin, Vec3::new(32.0, 0.0, 0.0));
        assert_eq!(seat.sent_velocity, Vec3::new(10.0, 0.0, -1.0));
    }
}

// spec FTENET-13.4: the rules of moving are the usual ones until the server has told its own
#[test]
fn a_program_sees_the_rules_of_moving() {
    const NUMBERS: [(i32, f32); 9] = [
        (238, 1.0),
        (239, 2.0),
        (242, 0.0),
        (243, 4.0),
        (244, 5.0),
        (245, 6.0),
        (246, 7.0),
        (248, 8.0),
        (249, 0.5),
    ];
    let mut player = Player::new();
    let before = frame_of(&player);
    assert_eq!(before.rules, MoveRules::default());
    assert_eq!(before.seats.first().unwrap().pace, MovePace::default());
    let mut stats = msg(Protocol::NETQUAKE);
    stats.write_byte(3);
    stats.write_byte(225);
    stats.write_long(1);
    for (number, value) in NUMBERS {
        stats.write_byte(79);
        stats.write_byte(number);
        stats.write_float(value);
    }
    player.hear(0.1, &[stats.take()]);
    let frame = frame_of(&player);
    let rules = MoveRules {
        gravity: 0.0,
        stop_speed: 4.0,
        spectator_speed: 6.0,
        accelerate: 7.0,
        water_accelerate: 8.0,
        friction: 1.0,
        water_friction: 2.0,
        ..MoveRules::default()
    };
    assert_eq!(frame.rules, rules);
    let pace = MovePace {
        top_speed: 5.0,
        gravity: 0.5,
    };
    assert_eq!(frame.seats.first().unwrap().pace, pace);
}

// spec FTENET-13.5: what the server says is solid is so for a program too, as a box or as its model
#[test]
fn a_program_sees_what_is_solid() {
    let mut player = Player::new();
    let solid = |number, model, solid| SentEntity {
        solid,
        ..entity(number, model, [64.0, 0.0, 0.0])
    };
    let size = SolidSize::new(0x8020_1810);
    let sent = [
        solid(3, MODEL, SolidSize::NOT),
        solid(4, 0, SolidSize::MODEL),
        solid(5, MODEL, SolidSize::MODEL),
        solid(6, 0, size),
    ];
    player.see(0.1, 1.0, &sent);
    let frame = frame_of(&player);
    let shapes = frame.solids.iter().map(|solid| (solid.entity, solid.shape));
    let expected = [
        (EdictNumber::new(5), SentShape::Model(MODEL.into())),
        (EdictNumber::new(6), SentShape::Box(size.bounds())),
    ];
    assert_eq!(shapes.collect::<Vec<_>>(), expected);
}

/// A program that notes what it hears, and either takes all of it or leaves it.
struct Listening {
    taking: Taking,
    heard: Vec<String>,
}

#[derive(Clone, Copy)]
enum Taking {
    All,
    Nothing,
}

impl Models for Listening {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        Some3.describe(name)
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }

    fn start_program(&mut self, client: &Client) -> ProgramStart {
        let names = client.level_names().unwrap();
        self.heard
            .push(format!("start {:?} {:?}", names.models, names.sounds));
        match self.taking {
            Taking::All => ProgramStart::Runs,
            Taking::Nothing => ProgramStart::Missing,
        }
    }

    fn program_reads(
        &mut self,
        client: &Client,
        message: &mut Reader<'_>,
        _packet: Packet,
    ) -> ProgramRead {
        let mut frame = ClientFrame::default();
        client.show_clocks_to_program(&mut frame);
        let read = message.byte();
        self.heard.push(format!("{read} {:?}", frame.message_times));
        ProgramRead::Taken
    }

    fn program_takes(&mut self, _client: &Client, event: ProgramEvent<'_>) -> bool {
        let text = |text: &[u8]| text.escape_ascii().to_string();
        self.heard.push(match event {
            ProgramEvent::Print { text: line, level } => format!("print {level} {}", text(line)),
            ProgramEvent::Centre { text: line, .. } => format!("centre {}", text(line)),
            ProgramEvent::Stuffed { line, .. } => format!("command {}", text(line)),
            ProgramEvent::Sound(sound) => {
                format!("sound {} {}", sound.entity.index(), text(sound.name))
            }
            ProgramEvent::Damage { saved, taken, .. } => format!("hit {saved} {taken}"),
            ProgramEvent::Angles { angles, .. } => format!("angles {angles:?}"),
            other => format!("{other:?}"),
        });
        match self.taking {
            Taking::All => true,
            Taking::Nothing => false,
        }
    }
}

/// Every kind of message that a program hears first.
fn all_kinds() -> Vec<u8> {
    let mut said = msg(Protocol::NETQUAKE);
    for text in [&b"\x02hello\n"[..], b"plain\n"] {
        said.write_byte(8);
        said.write_string(text);
    }
    said.write_byte(26);
    said.write_string(b"middle");
    said.write_byte(9);
    said.write_string(b"color 4\ncl_fullpitch 1\nunfinished");
    said.write_bytes(&[6, 0, 17, 0, 2, 0, 0, 0, 0, 0, 0]);
    said.write_bytes(&[19, 10, 20, 0, 0, 0, 0, 0, 0]);
    said.write_bytes(&[10, 0, 64, 0]);
    said.take()
}

fn listen(player: &mut Player, taking: Taking, packets: &[Vec<u8>]) -> (Vec<String>, Vec<Event>) {
    let mut listening = Listening {
        taking,
        heard: Vec::new(),
    };
    let client = &mut player.client;
    let events = client.frame(0.0, packets, &mut listening, &mut NoRandom);
    (listening.heard, events.unwrap())
}

// spec FTENET-14.1: the program hears each message before the client does what it says
// spec FTENET-14.2: chat has a level of its own
// spec FTENET-14.3: a command is heard when its line has ended, and FTE's own are not
#[test]
fn a_program_hears_the_messages_first() {
    let mut player = Player::new();
    let (heard, events) = listen(&mut player, Taking::Nothing, &[all_kinds()]);
    assert_eq!(
        heard,
        [
            "print 3 \\x01hello\\n",
            "print 2 plain\\n",
            "centre middle",
            "sound 2 b.wav",
            "hit 10 20",
            "angles [0.0, 90.0, 0.0]",
            "command color 4",
        ]
    );
    let stuffed = events.iter().filter_map(|event| match event {
        Event::StuffText(line) => Some(line.as_slice()),
        _ => None,
    });
    let stuffed: Vec<_> = stuffed.collect();
    assert_eq!(
        stuffed,
        [&b"color 4\n"[..], b"cl_fullpitch 1\n", b"unfinished\n"]
    );
    assert!(events.contains(&Event::Print(b"\x02hello\n".to_vec())));
    assert!(events.contains(&Event::CenterPrint(b"middle".to_vec())));
    let sounds = |event: &Event| matches!(event, Event::Effect(_, effect) if matches!(**effect, Effect::Sound(_)));
    assert!(events.iter().any(sounds));
    assert_eq!(player.client.player.viewangles, [0.0, 90.0, 0.0]);
}

// spec FTENET-14.1: the client does nothing about what the program takes
// spec FTENET-14.4: but the face of the status bar shows the hit
#[test]
fn a_program_takes_the_messages() {
    let mut player = Player::new();
    let before = player.client.view.clone();
    let (_, events) = listen(&mut player, Taking::All, &[all_kinds()]);
    let left = events.iter().map(|event| match event {
        Event::StuffText(line) => line.as_slice(),
        _ => b"",
    });
    let left: Vec<_> = left.collect();
    // The commands that the program never hears of are the client's.
    assert_eq!(left, [&b"cl_fullpitch 1\n"[..], b"unfinished\n"]);
    assert_eq!(player.client.player.viewangles, [0.0; 3]);
    let after = &player.client.view;
    assert!(after.faceanimtime > before.faceanimtime);
    assert_eq!(after.shifts, before.shifts);
    assert_eq!(after.dmg_time, before.dmg_time);
}

// spec FTENET-14.5: the program hears of a player when the colours come
#[test]
fn a_program_hears_of_a_player() {
    let mut player = Player::new();
    let mut named = msg(Protocol::NETQUAKE);
    named.write_bytes(&[13, 0]);
    named.write_string(b"Ranger");
    named.write_bytes(&[14, 0, 3, 0]);
    let (heard, _) = listen(&mut player, Taking::Nothing, &[named.take()]);
    assert!(heard.is_empty(), "{heard:?}");
    let (heard, _) = listen(&mut player, Taking::Nothing, &[vec![17, 0, 0x4c]]);
    assert_eq!(heard, ["PlayerChanged(0)"]);
}

// spec FTENET-14.6: the program sees the times of the messages before the one that it reads
#[test]
fn a_program_sees_the_clocks_as_it_reads() {
    let mut player = Player::new();
    player.see(0.0, 1.0, &[]);
    let packets = [told(2.0, &[]), vec![83, 9]];
    let (heard, _) = listen(&mut player, Taking::All, &packets);
    assert_eq!(heard, ["9 Some([1.0, 2.0])"]);
}

// spec FTENET-14.7: the program starts with the names of the level, and the server is told whether
// it runs
#[test]
fn the_server_is_told_whether_a_program_runs() {
    let replies = [
        (Taking::All, &b"enablecsqc"[..]),
        (Taking::Nothing, b"disablecsqc"),
    ];
    for (taking, reply) in replies {
        let mut player = Player::new();
        let (heard, events) = listen(&mut player, taking, &[serverinfo(Protocol::NETQUAKE)]);
        let names = player.client.level_names().unwrap();
        assert!(!names.models.is_empty());
        assert_eq!(
            heard,
            [format!("start {:?} {:?}", names.models, names.sounds)]
        );
        assert!(events.contains(&Event::ServerCommand(reply.to_vec())));
    }
}
