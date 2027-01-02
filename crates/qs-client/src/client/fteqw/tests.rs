// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_mdl::animated::AnimatedModel;
use qs_sim::protocol::Protocol;
use qs_units::Vec3;

use crate::client::player::stat;
use crate::entity::Entity;
use crate::fitz_tests::{NoRandom, TestModels, msg, serverinfo};
use crate::{Client, Event, MissionPacks, ModelInfo, Models, ParseError, StyleRates};

pub(super) const QUAKE: Protocol = Protocol::NETQUAKE;
const LIGHT_STYLE: i32 = 12;
const COLORED_STYLE: i32 = 57;
const LATE_NAME: i32 = 77;
const SOUND: i32 = 6;

/// A client in a level of FTE's server, whose models are 1 to 3 and sounds 1 and 2.
pub(super) fn in_a_level() -> Client {
    let mut client = Client::new(MissionPacks::Standard).on_fteqw_server();
    hear(&mut client, serverinfo(QUAKE)).unwrap();
    client
}

pub(super) fn hear(client: &mut Client, packet: Vec<u8>) -> Result<Vec<Event>, ParseError> {
    client.frame(0.0, &[packet], &mut TestModels, &mut NoRandom)
}

/// A message of the bytes `bytes` and a text.
fn message(bytes: &[i32], text: &[u8]) -> Vec<u8> {
    let mut message = msg(QUAKE);
    for byte in bytes {
        message.write_byte(*byte);
    }
    message.write_string(text);
    message.take()
}

pub(super) fn late_name(code: i32, name: &str) -> Vec<u8> {
    let mut message = msg(QUAKE);
    message.write_byte(LATE_NAME);
    message.write_short(code);
    message.write_string(name.as_bytes());
    message.take()
}

// spec FTEBI-32.2: a style has the colours that its bits say
// spec FTEBI-32.8: a style of id's message, or without a text, is white
#[test]
fn a_style_has_a_color() {
    let mut client = in_a_level();
    for (bytes, text, color) in [
        (
            &[COLORED_STYLE, 3, 5][..],
            &b"abc"[..],
            Some([1.0, 0.0, 1.0]),
        ),
        (&[LIGHT_STYLE, 3], b"m", None),
        // 0.5, 1 and -1.
        (
            &[COLORED_STYLE, 3, 0x87, 0, 2, 0, 4, 0, 0xfc],
            b"m",
            Some([0.5, 1.0, -1.0]),
        ),
        // Green alone.
        (&[COLORED_STYLE, 3, 0x82, 0, 2], b"m", Some([0.0, 0.5, 0.0])),
        (&[COLORED_STYLE, 3, 7], b"m", None),
        (&[COLORED_STYLE, 3, 1], b"", None),
    ] {
        hear(&mut client, message(bytes, text)).unwrap();
        let wanted: Vec<(usize, Vec3)> = color.iter().map(|color| (3, (*color).into())).collect();
        let scene = client.scene();
        assert_eq!(scene.style_colors, wanted, "{bytes:?}");
        assert_eq!(scene.lightstyles.get(3).map(Vec::as_slice), Some(text));
        assert_eq!(scene.style_rates, StyleRates::Fteqw);
    }
}

// spec FTEBI-32.2, FTEBI-32.8: a style past id's 64, and a text that is cut
#[test]
fn a_client_has_room_for_every_style() {
    let mut client = in_a_level();
    hear(&mut client, message(&[COLORED_STYLE, 44, 0x47, 1], b"abc")).unwrap();
    assert_eq!(client.lightstyles().get(300).unwrap(), b"abc");
    hear(&mut client, message(&[LIGHT_STYLE, 200], &[b'm'; 70])).unwrap();
    assert_eq!(client.lightstyles().get(200).unwrap(), &[b'm'; 63]);
}

// spec FTEBI-30.9: a name that is added takes its place in the client's list
#[test]
fn a_late_name_has_its_number() {
    let mut client = in_a_level();
    let events = hear(&mut client, late_name(6, "progs/t.mdl")).unwrap();
    assert_eq!(events, [Event::PrecacheModel]);
    assert_eq!(client.model_names().get(6).unwrap(), "progs/t.mdl");
    assert_eq!(client.model_names().get(5).unwrap(), "");
    let events = hear(&mut client, late_name(-0x8000 + 9, "late.wav")).unwrap();
    let sound = Event::PrecacheSound {
        index: 9,
        name: "late.wav".to_owned(),
    };
    assert_eq!(events, [sound]);
    assert_eq!(hear(&mut client, late_name(0x4001, "smoke")).unwrap(), []);

    // The model that was there is after the others, where its name still finds it.
    hear(&mut client, late_name(3, "progs/t.mdl")).unwrap();
    assert_eq!(client.model_names().get(3).unwrap(), "progs/t.mdl");
    assert_eq!(client.model_names().last().unwrap(), "progs/u.mdl");
    // One that is not in the game leaves its place empty.
    hear(&mut client, late_name(7, "progs/none.mdl")).unwrap();
    assert_eq!(client.model_names().get(7).unwrap(), "");
}

// spec FTEBI-2.2, FTEBI-30.9: the lists have room for FTE's numbers, and a number past them is said
#[test]
fn a_number_past_the_list_is_said() {
    let mut client = in_a_level();
    for (code, said) in [
        (0, "svc_precache: model index 0 outside range 1...16384\n"),
        (
            -0x8000 + 4096,
            "svc_precache: sound index 4096 outside range 1...4096\n",
        ),
    ] {
        let events = hear(&mut client, late_name(code, "x")).unwrap();
        assert_eq!(events, [Event::Print(said.into())]);
    }
    let last = hear(&mut client, late_name(0x3fff, "progs/t.mdl")).unwrap();
    assert_eq!(last, [Event::PrecacheModel]);
}

// spec FTEBI-30.9: another engine's server has neither message
#[test]
fn another_server_says_nothing_of_this() {
    let mut client = Client::new(MissionPacks::Standard);
    hear(&mut client, serverinfo(QUAKE)).unwrap();
    for (packet, cmd) in [
        (message(&[COLORED_STYLE, 3, 7], b"m"), COLORED_STYLE),
        (late_name(4, "progs/t.mdl"), LATE_NAME),
    ] {
        assert_eq!(
            hear(&mut client, packet),
            Err(ParseError::Illegible(cmd)),
            "{cmd}"
        );
    }
    assert_eq!(
        hear(&mut client, message(&[LIGHT_STYLE, 64], b"m")),
        Err(ParseError::LightStyle(64))
    );
    let mut client = in_a_level();
    assert_eq!(hear(&mut client, vec![99]), Err(ParseError::Illegible(99)));
}

// spec FTEBI-30.9: a demo that is recorded later begins with what the server told, as it is now
#[test]
fn a_demo_has_what_the_server_told() {
    let mut client = in_a_level();
    hear(&mut client, message(&[COLORED_STYLE, 3, 5], b"abc")).unwrap();
    hear(&mut client, message(&[COLORED_STYLE, 4, 5], b"old")).unwrap();
    hear(&mut client, message(&[LIGHT_STYLE, 4], b"new")).unwrap();
    hear(&mut client, message(&[LIGHT_STYLE, 200], b"m")).unwrap();
    hear(&mut client, late_name(6, "progs/t.mdl")).unwrap();
    let state = client.demo_state();

    let mut player = client.for_same_server();
    hear(&mut player, serverinfo(QUAKE)).unwrap();
    hear(&mut player, state).unwrap();
    assert_eq!(player.scene().style_colors, client.scene().style_colors);
    assert_eq!(player.scene().style_colors.len(), 1);
    assert_eq!(player.lightstyles(), client.lightstyles());
    assert_eq!(player.lightstyles().get(200).unwrap(), b"m");
    assert_eq!(player.model_names(), client.model_names());

    // The next level has none of it.
    hear(&mut client, serverinfo(QUAKE)).unwrap();
    assert_eq!(client.scene().style_colors, []);
    assert!(client.fteqw_messages().is_empty());
}

// spec FTEBI-30.9: a name that the client has read in the list already changes nothing
#[test]
fn a_name_that_is_there_is_not_added_again() {
    let mut client = in_a_level();
    let names = client.model_names().to_vec();
    assert_eq!(names.get(2).map(String::as_str), Some("progs/t.mdl"));
    assert_eq!(hear(&mut client, late_name(2, "progs/t.mdl")).unwrap(), []);
    assert_eq!(client.model_names(), names);
}

// spec FTEBI-30.9: an agent hears a late sound by its name
#[test]
fn a_late_sound_is_heard() {
    let mut client = in_a_level();
    hear(&mut client, late_name(-0x8000 + 9, "late.wav")).unwrap();
    let mut start = msg(QUAKE);
    for byte in [SOUND, 0] {
        start.write_byte(byte);
    }
    start.write_short(1 << 3);
    start.write_byte(9);
    for _ in 0..3 {
        start.write_coord(0.0);
    }
    hear(&mut client, start.take()).unwrap();
    let (heard, _) = client.sounds_since(0);
    let names: Vec<&str> = heard.iter().map(|sound| sound.name.as_str()).collect();
    assert_eq!(names, ["late.wav"]);
}

// spec FTEBI-39.7: a client reads the state of a portal, in bytes and in shorts, and what follows
#[test]
fn a_client_reads_the_state_of_a_portal() {
    for state in [&[62, 0xe1, 7, 0, 0][..], &[62, 0xe3, 44, 1, 0, 0, 0, 0]] {
        let mut client = in_a_level();
        let bytes = [state, &[LIGHT_STYLE, 3]].concat();
        hear(&mut client, message(&bytes, b"abc")).unwrap();
        assert_eq!(client.lightstyles().get(3).unwrap(), b"abc", "{state:?}");
    }
}

/// The models of [`TestModels`] without the one named.
struct Without(&'static str);

impl Models for Without {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        (name != self.0).then(|| TestModels.describe(name))?
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        TestModels.load(name)
    }
}

// spec FTEMDL-16.2: a client of FTE's tells of a model that is missing and goes on, and one that
// plays id's stops; no client goes on without the map
#[test]
fn a_model_that_is_missing() {
    let join = |client: Client, missing| {
        let mut client = client;
        client.frame(
            0.0,
            &[serverinfo(QUAKE)],
            &mut Without(missing),
            &mut NoRandom,
        )
    };
    let fteqw = || Client::new(MissionPacks::Standard).on_fteqw_server();
    let events = join(fteqw(), "progs/t.mdl").unwrap();
    let told = b"^&C0Unable to load progs/t.mdl\n".to_vec();
    assert!(events.contains(&Event::Print(told)), "{events:?}");
    let missing = |name: &str| Err(ParseError::ModelNotFound(name.to_owned()));
    assert_eq!(join(fteqw(), "maps/test.bsp"), missing("maps/test.bsp"));
    let quake = Client::new(MissionPacks::Standard);
    assert_eq!(join(quake, "progs/t.mdl"), missing("progs/t.mdl"));
}

/// A client whose models 1 and 2 have animations, and the entity that it looks from.
fn among_animations() -> Client {
    const LIFE: &[u8] =
        include_bytes!("../../../../../docs/spec/vectors/fte-server/models/life.mdl");
    let read = AnimatedModel::read("life.mdl", LIFE, &|_| None).unwrap();
    let info = ModelInfo::animated(read.model);
    let mut client = in_a_level();
    client.level.models = vec![None, Some(info.clone()), Some(info)];
    client.player.stats[stat::HEALTH] = 100;
    client.level.viewentity = 1;
    client.entities.resize(2, Entity::new());
    client.entities[1].model = 1;
    client
}

// spec FTEMDL-16.1: a weapon that the player changes to starts its animation
#[test]
fn another_weapon_starts_its_animation() {
    let mut client = among_animations();
    client.player.stats[stat::WEAPON] = 1;
    let shown = |client: &mut Client, time: f32| {
        client.clock.time = time;
        let [new, old, ..] = client.scene().weapon_animation.unwrap().regular.blends;
        [(new.animation, new.time), (old.animation, old.time)]
    };
    assert_eq!(shown(&mut client, 1.0), [(0, 0.0), (0, 0.0)]);
    assert_eq!(shown(&mut client, 21.0), [(0, 20.0), (0, 20.0)]);
    client.player.stats[stat::WEAPON] = 2;
    client.player.stats[stat::WEAPONFRAME] = 1;
    assert_eq!(shown(&mut client, 21.0), [(1, 0.0), (1, 0.0)]);
    assert_eq!(shown(&mut client, 22.0), [(1, 1.0), (1, 1.0)]);
}

// spec FTEMDL-16.1: an animation goes on while the entity has a muzzle flash
#[test]
fn a_muzzle_flash_leaves_the_animation() {
    let mut client = among_animations();
    client.player.stats[stat::WEAPON] = 1;
    let times = |client: &mut Client, time: f32| {
        client.clock.time = time;
        client.relink_effects(&mut NoRandom, 1, (Vec3::ZERO, Vec3::ZERO), 0);
        let entity = client.scene_entity(1).animation.unwrap().regular.blends[0].time;
        (
            entity,
            client.scene().weapon_animation.unwrap().regular.blends[0].time,
        )
    };
    assert_eq!(times(&mut client, 1.0), (0.0, 0.0));
    const EF_MUZZLEFLASH: i32 = 2;
    client.entities[1].effects = EF_MUZZLEFLASH;
    assert_eq!(times(&mut client, 1.5), (0.5, 0.5));
    assert_eq!(times(&mut client, 2.0), (1.0, 1.0));
}
