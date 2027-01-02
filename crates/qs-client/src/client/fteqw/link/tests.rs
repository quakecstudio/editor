// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client of FTE's server makes of the entities that it is told of. The messages themselves
//! are pinned in `entities.rs`.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_edict::EdictNumber;
use qs_sim::protocol::fteqw::EntityState;
use qs_sim::{ToldEntities, Viewer};
use qs_units::Vec3;

use crate::client::fteqw::entities::UpdateError;
use crate::client::fteqw::tests::{QUAKE, hear, in_a_level, late_name};
use crate::client::player::stat;
use crate::client::{CLIENT_SIGNONS, Client, ParseError};
use crate::fitz_tests::{NoRandom, TestModels, datagram, msg, serverinfo};
use crate::scene::{DynamicLight, EntitySlot};
use crate::{Event, MissionPacks, ModelIndex};

const MODEL: u16 = 2;
const STAT_PAST_THE_ENGINES: usize = 32;
/// The time between two messages, in seconds.
const TICK: f32 = 0.0625;
const SIGNON: i32 = 25;
const STATIC_ENTITY: i32 = 21;
const FLOAT_STAT: i32 = 79;
const TEXT_STAT: i32 = 78;
const UPDATE_STAT: i32 = 3;

pub(in crate::client) fn entity(number: usize, model: u16, origin: [f32; 3]) -> EntityState {
    EntityState {
        entity: EdictNumber::new(number),
        model,
        origin: origin.into(),
        ..EntityState::default()
    }
}

/// What the server tells a client, that knows nothing yet, of `entities` at `time`.
pub(in crate::client) fn told(time: f32, entities: &[EntityState]) -> Vec<u8> {
    let mut message = msg(QUAKE);
    let entities = entities.to_vec();
    ToldEntities::default().tell(&mut message, Viewer::default(), time, entities, |_| false);
    message.take()
}

/// A client whose signon is over but for the first entities.
fn joining() -> Client {
    let mut client = in_a_level();
    let mut signon = msg(QUAKE);
    for stage in 1..CLIENT_SIGNONS {
        signon.write_byte(SIGNON);
        signon.write_byte(stage);
    }
    hear(&mut client, signon.take()).unwrap();
    client
}

/// A frame in which the client hears where the entities are at `time`.
fn see(client: &mut Client, frametime: f32, time: f32, entities: &[EntityState]) {
    let packets = [datagram(QUAKE, time, &[]), told(time, entities)];
    client
        .frame(frametime, &packets, &mut TestModels, &mut NoRandom)
        .unwrap();
}

/// A frame in which nothing comes.
fn wait(client: &mut Client, frametime: f32) {
    client
        .frame(frametime, &[], &mut TestModels, &mut NoRandom)
        .unwrap();
}

// spec FTENET-9.1: an entity is halfway when half the time between two messages has gone by
#[test]
fn an_entity_moves_between_two_messages() {
    let mut client = joining();
    let still = [entity(2, MODEL, [0.0; 3])];
    see(&mut client, 0.0, 1.0, &still);
    for step in 1..8_u8 {
        see(
            &mut client,
            TICK,
            f32::from(step).mul_add(TICK, 1.0),
            &still,
        );
    }
    see(
        &mut client,
        TICK,
        1.5,
        &[entity(2, MODEL, [16.0, 0.0, 0.0])],
    );
    wait(&mut client, TICK / 2.0);
    let scene = client.scene();
    assert_eq!(scene.entities.len(), 1);
    let drawn = &scene.entities[0];
    assert_eq!(
        (drawn.entity.get(), drawn.model.get()),
        (2, usize::from(MODEL))
    );
    assert!((drawn.origin.x() - 8.0).abs() < 0.01, "{:?}", drawn.origin);
    let sent = client.sent_entities();
    assert_eq!(sent.len(), 1, "an agent is told where the message has it");
    assert!((sent[0].origin.x() - 16.0).abs() < 0.01);
    see(&mut client, TICK, 1.5625, &[]);
    assert!(client.scene().entities.is_empty(), "it is gone");
}

// spec FTENET-11.7: a part of the map is drawn as the other entities are, and the renderer draws
// it with the map
#[test]
fn a_part_of_the_map_is_drawn() {
    let mut client = joining();
    hear(&mut client, late_name(4, "maps/test.bsp")).unwrap();
    let door = EntityState {
        frame: 1,
        opacity: 127,
        ..entity(3, 4, [32.0, 0.0, 0.0])
    };
    see(&mut client, 0.0, 1.0, &[door]);
    let scene = client.scene();
    assert_eq!(scene.entities.len(), 1);
    let door = &scene.entities[0];
    assert_eq!((door.entity.get(), door.model.get(), door.frame), (3, 4, 1));
    assert_eq!(door.origin, Vec3::new(32.0, 0.0, 0.0));
    assert!((door.alpha.decode() - 0.5).abs() < 0.01);
}

// spec FTENET-5.1: a stat keeps its whole part, the latest message stands, and a text is not the
// engine's
#[test]
fn a_stat_is_the_latest_of_both_messages() {
    let mut client = joining();
    let mut stats = msg(QUAKE);
    stats.write_byte(FLOAT_STAT);
    stats.write_byte(0);
    stats.write_float(24.5);
    stats.write_byte(TEXT_STAT);
    stats.write_byte(40);
    stats.write_string(b"goal");
    stats.write_byte(FLOAT_STAT);
    stats.write_byte(1);
    stats.write_float(-2.5);
    stats.write_byte(UPDATE_STAT);
    stats.write_byte(1);
    stats.write_long(7);
    hear(&mut client, stats.take()).unwrap();
    assert_eq!(client.stats()[..2], [24, 7]);
    // Most of FTE's numbers are for a program alone.
    let mut wide = msg(QUAKE);
    wide.write_byte(UPDATE_STAT);
    wide.write_byte(i32::try_from(STAT_PAST_THE_ENGINES).unwrap());
    wide.write_long(9);
    let wide = wide.take();
    hear(&mut client, wide.clone()).unwrap();
    let state = client.demo_state();
    assert!(state.windows(wide.len()).any(|part| part == wide));
    let other = &mut Client::new(MissionPacks::Standard);
    hear(other, serverinfo(QUAKE)).unwrap();
    assert_eq!(hear(other, wide), Err(ParseError::Stat(32)));
    // The health of Quake's own message is 100.
    see(&mut client, 0.0, 1.0, &[]);
    assert_eq!(client.stats()[stat::HEALTH], 100);
}

fn lights(client: &mut Client) -> Vec<DynamicLight> {
    client.scene().lights
}

// spec FTENET-2.4: an entity that a message tells of with a muzzle flash lights what is in front
// of it, once
#[test]
fn an_entity_that_shoots_has_a_light() {
    let mut client = joining();
    let shooting = EntityState {
        effects: 2,
        ..entity(2, MODEL, [0.0; 3])
    };
    see(&mut client, 0.0, 1.0, &[entity(2, MODEL, [0.0; 3])]);
    see(&mut client, TICK, 1.0625, &[shooting]);
    let shown = lights(&mut client);
    assert_eq!(shown.len(), 1);
    let first = shown[0].origin;
    assert!(first.x() > 1.0 && first.y().abs() < 0.01, "{first:?}");
    see(&mut client, 1.0, 2.0, &[entity(2, MODEL, [0.0; 3])]);
    assert!(lights(&mut client).is_empty());
}

// spec FTENET-3.8: an entity that `makestatic` froze is drawn for the whole level, and is none of
// those that the server tells of
#[test]
fn a_static_entity_is_drawn() {
    let mut client = joining();
    let torch = entity(0, MODEL, [5.0, 6.0, 7.0]);
    hear(&mut client, still(&torch)).unwrap();
    for time in [1.0, 2.0] {
        see(&mut client, TICK, time, &[]);
        let scene = client.scene();
        assert!(scene.entities.is_empty());
        assert_eq!(scene.statics.len(), 1);
        let drawn = &scene.statics[0];
        assert_eq!(drawn.entity, EntitySlot::NONE);
        assert_eq!(drawn.model, ModelIndex::new(MODEL.into()));
        assert_eq!(drawn.origin, torch.origin);
    }
    hear(&mut client, serverinfo(QUAKE)).unwrap();
    assert!(
        client.scene().statics.is_empty(),
        "another level has others"
    );
}

/// The message of an entity that stays as it is.
fn still(entity: &EntityState) -> Vec<u8> {
    // The whole entity of an update is what follows its kind, its time, what has all forgotten and
    // its number.
    const BEFORE: usize = 9;
    const END: usize = 2;
    let numbered = EntityState {
        entity: EdictNumber::new(1),
        ..entity.clone()
    };
    let whole = told(0.0, &[numbered]);
    let parts = whole[BEFORE..whole.len().strict_sub(END)].to_vec();
    let mut message = msg(QUAKE);
    message.write_byte(STATIC_ENTITY);
    message.write_bytes(&parts);
    message.take()
}

// spec FTENET-7.5: a packet for the program ends the game, and one with its length is skipped and
// said
#[test]
fn a_packet_for_a_program_is_not_read() {
    let mut client = joining();
    let sized = vec![90, 3, 0, 1, 2, 3, 3, 1, 7, 0, 0, 0];
    let events = hear(&mut client, sized).unwrap();
    let said = Event::Print(b"Unable to parse gamecode packet\n".to_vec());
    assert_eq!(events, [said]);
    assert_eq!(client.stats()[1], 7, "what follows it is read");
    assert_eq!(
        hear(&mut client, vec![83, 1]),
        Err(ParseError::Illegible(83))
    );
}

// spec FTENET-7.10: a message that ends too early ends the game
#[test]
fn a_cut_message_is_an_error() {
    let cut = Err(ParseError::Entities(UpdateError::PastTheEnd));
    let whole = told(1.0, &[entity(2, MODEL, [16.0, 0.0, 0.0])]);
    for length in [3, whole.len() - 1] {
        assert_eq!(
            hear(&mut joining(), whole[..length].to_vec()),
            cut,
            "{length}"
        );
    }
    let whole = still(&entity(0, MODEL, [16.0, 0.0, 0.0]));
    let short = whole[..whole.len() - 1].to_vec();
    assert_eq!(hear(&mut joining(), short), cut);
}

// spec FTENET-12.1, FTENET-12.2: a demo that starts in the middle of a level has all that the
// client knew then, with the fraction of a stat
#[test]
fn a_demo_started_later_has_the_entities() {
    let mut client = joining();
    let mut stats = msg(QUAKE);
    stats.write_byte(FLOAT_STAT);
    stats.write_byte(20);
    stats.write_float(1.5);
    let stat = stats.take();
    hear(&mut client, stat.clone()).unwrap();
    let torch = still(&entity(0, MODEL, [5.0, 6.0, 7.0]));
    hear(&mut client, torch.clone()).unwrap();
    let known = [
        entity(2, MODEL, [16.0, 0.0, 0.0]),
        entity(9, MODEL, [0.0; 3]),
    ];
    see(&mut client, TICK, 1.0, &known);
    let state = client.demo_state();
    for message in [&stat, &torch] {
        let has = state.windows(message.len()).any(|part| part == message);
        assert!(has, "{message:?}");
    }

    let mut playing = Client::new(MissionPacks::Standard).on_fteqw_server();
    hear(&mut playing, serverinfo(QUAKE)).unwrap();
    hear(&mut playing, state).unwrap();
    wait(&mut playing, TICK);
    assert_eq!(playing.sent_entities(), client.sent_entities());
    assert_eq!(playing.stats()[20], 1);
    let scene = playing.scene();
    assert_eq!((scene.entities.len(), scene.statics.len()), (2, 1));
    see(
        &mut playing,
        TICK,
        1.0625,
        &[entity(2, MODEL, [32.0, 0.0, 0.0])],
    );
    assert_eq!(playing.sent_entities().len(), 1);
}
