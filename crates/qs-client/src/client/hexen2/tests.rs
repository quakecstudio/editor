// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's client messages (H2-18), each written as uHexen2's server writes it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::float_cmp_const,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are exact"
)]

use super::{BE_ON, Hexen2, Intro, StreamKind, StringLine};
use crate::client::demo::{DemoHold, DemoPace, Playback};
use crate::client::lights::DLight;
use crate::client::scene::IT_INVISIBILITY;
use crate::client::temp_entities::{
    TE_EXPLOSION, TE_GUNSHOT, TE_KNIGHTSPIKE, TE_LAVASPLASH, TE_LIGHTNING1, TE_SPIKE,
    TE_SUPERSPIKE, TE_TELEPORT, TE_WIZSPIKE,
};
use crate::client::{
    BarTexts, Client, Event, MissionPacks, ModelIndex, ParseError, SoundRef, stat,
};
use crate::console::KeyDest;
use crate::hud::{Anchor, Hexen2Screen, HudItem, Placed, Showing};
use crate::light::tests::{MapSpec, UNSET, bsp, samples};
use crate::message::{
    SVC_CENTERPRINT, SVC_CLIENTDATA, SVC_INTERMISSION, SVC_LIGHTSTYLE, SVC_PRINT, SVC_SERVERINFO,
    SVC_SETANGLE, SVC_SETPAUSE, SVC_SIGNONNUM, SVC_SOUND, SVC_SPAWNBASELINE, SVC_SPAWNSTATIC,
    SVC_SPAWNSTATICSOUND, SVC_STOPSOUND, SVC_STUFFTEXT, SVC_TEMP_ENTITY, SVC_UPDATENAME,
    SVC_UPDATESTAT, SVC_VERSION,
};
use crate::models::{ModelInfo, Models, Random};
use crate::particles::hexen2::{Hexen2ParticleError, Hexen2ParticleType};
use crate::scene::{ParticleShade, ParticleSprite, SceneParticle};
use crate::view::{Dialect, Footing};
use qc_builtins::hexen2_effects::EffectParams;
use qc_edict::SoundEntity;
use qs_sim::keys::K_ESCAPE;
use qs_sim::protocol::hexen2::{
    SVC_CLEAR_EDICTS, SVC_CLEAR_VIEW_FLAGS, SVC_END_EFFECT, SVC_MIDI_NAME, SVC_MOD_NAME,
    SVC_PARTICLE_EXPLOSION, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4, SVC_PLAQUE,
    SVC_RAINEFFECT, SVC_REFERENCE, SVC_SET_VIEW_FLAGS, SVC_SET_VIEW_TINT, SVC_SETANGLE_INTERPOLATE,
    SVC_SKYBOX, SVC_SOUND_UPDATE_POS, SVC_START_EFFECT, SVC_TOGGLE_STATBAR, SVC_UPDATE_INV,
    SVC_UPDATE_KINGOFHILL, SVC_UPDATECLASS,
};
use qs_sim::{BarCommand, Message, Overflow};
use qs_units::{Axis, Vec3};
use qs_vfs::{Hexen2Edition, MissionPack};

/// Every model is there, a brush model.
struct AnyModel;

impl Models for AnyModel {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// `svc_finale`, `svc_sellscreen` and `svc_cutscene`, which Hexen II's client cannot read.
const SVC_FINALE: i32 = 31;
const SVC_SELLSCREEN: i32 = 33;
const SVC_CUTSCENE: i32 = 35;
/// The serverinfo's models: the world and three things.
const MODELS: [&str; 4] = [
    "maps/demo1.bsp",
    "models/a.mdl",
    "models/b.mdl",
    "models/c.mdl",
];

fn one(build: impl FnOnce(&mut Message)) -> Vec<u8> {
    let mut m = Message::new(65536, Overflow::Fatal);
    build(&mut m);
    m.take()
}

/// A serverinfo of `protocol` for `maxclients` and `gametype`, with `MODELS` and one sound,
/// the king of the hill after the game type when it is given.
fn serverinfo(protocol: i32, maxclients: i32, gametype: i32, king: Option<i32>) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_SERVERINFO);
        m.write_long(protocol);
        m.write_byte(maxclients);
        m.write_byte(gametype);
        if let Some(king) = king {
            m.write_short(king);
        }
        m.write_string(b"Blackmarsh");
        for model in MODELS {
            m.write_string(model.as_bytes());
        }
        m.write_byte(0);
        m.write_string(b"misc/a.wav");
        m.write_byte(0);
    })
}

/// The time a message is read at: one frame past the last message's time, which no
/// `svc_time` moves from 0, so each frame's lerp takes the time back to it.
const FRAME: f32 = 0.1;

/// One frame of [`FRAME`] reading `bytes`.
fn read(c: &mut Client, bytes: Vec<u8>) -> Result<Vec<Event>, ParseError> {
    c.frame(FRAME, &[bytes], &mut AnyModel, &mut NoRand)
}

/// A client of the registered game that has read a coop serverinfo for two clients.
fn connected() -> Client {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    c
}

fn h2(c: &Client) -> &Hexen2 {
    c.game_state().hexen2().unwrap()
}

fn prints(events: &[Event]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Print(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// An entity update: `bits` with `U_MOREBITS` and `U_MOREBITS2` set as they need, the entity
/// as a byte, or a short with `U_LONGENTITY`, then `fields`.
fn update(bits: i32, entity: i32, fields: impl FnOnce(&mut Message)) -> Vec<u8> {
    let mut bits = bits;
    if bits & !0xffff != 0 {
        bits |= 1 << 15;
    }
    if bits & !0x7f != 0 {
        bits |= 1;
    }
    one(|m| {
        m.write_byte(0x80 | (bits & 0x7f));
        if bits & 1 != 0 {
            m.write_byte((bits >> 8) & 0xff);
        }
        if bits & (1 << 15) != 0 {
            m.write_byte((bits >> 16) & 0xff);
        }
        if bits & (1 << 14) == 0 {
            m.write_byte(entity);
        } else {
            m.write_short(entity);
        }
        fields(m);
    })
}

/// `svc_spawnbaseline` for `entity` as `SV_CreateBaseline` writes it (H2-13.2): model `model`,
/// frame 2, colormap 0, skin 1, then the scale, draw flags and absolute light, and the origin.
fn baseline(entity: i32, model: i32, looks: [i32; 3], origin: [f32; 3]) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_SPAWNBASELINE);
        m.write_short(entity);
        m.write_short(model);
        m.write_byte(2);
        m.write_byte(0);
        m.write_byte(1);
        for look in looks {
            m.write_byte(look);
        }
        for o in origin {
            m.write_coord(o);
            m.write_angle(0.0);
        }
    })
}

// spec H2-18.1: a string reads a byte 255 as text; svc_version takes 18 to 20 and prints it,
// and refuses any other; svc_finale, svc_sellscreen and svc_cutscene are illegible; the stat
// bar's toggle reads nothing and the mod's name and skybox are read and dropped
#[test]
fn hexen2_reads_its_own_commands() {
    let mut c = connected();
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_PRINT);
            m.write_bytes(b"a\xffb\0");
            m.write_byte(SVC_VERSION);
            m.write_long(20);
            m.write_byte(SVC_TOGGLE_STATBAR);
            m.write_byte(SVC_MOD_NAME);
            m.write_string(b"music");
            m.write_byte(SVC_SKYBOX);
            m.write_string(b"sky");
            m.write_byte(SVC_PRINT);
            m.write_string(b"z");
        }),
    )
    .unwrap();
    assert_eq!(
        prints(&events),
        [
            b"a\xffb".to_vec(),
            b"Server using protocol 20\n".to_vec(),
            b"z".to_vec()
        ]
    );
    assert_eq!(h2(&c).protocol(), 20);
    let refused = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_VERSION);
            m.write_long(15);
        }),
    );
    assert_eq!(refused, Err(ParseError::ServerProtocol(15)));
    for cmd in [SVC_FINALE, SVC_SELLSCREEN, SVC_CUTSCENE, 56] {
        let mut c = connected();
        assert_eq!(
            read(&mut c, one(|m| m.write_byte(cmd))),
            Err(ParseError::Illegible(cmd))
        );
    }
}

// spec FTEBI-26.4: a client of FTE's server reads FTE's own message of a sound
#[test]
fn hexen2_reads_ftes_sound() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent).on_fteqw_server();
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    let message = [55, 8, 5, 0, 9, 1, 8, 0, 16, 0, 24, 0];
    let events = read(&mut c, one(|m| m.write_bytes(&message))).unwrap();
    let heard = events.iter().find_map(|event| match event {
        Event::Sound(start) => Some((start.entity.get(), start.channel, start.origin)),
        _ => None,
    });
    assert_eq!(heard, Some((5, 9, Vec3::new(1.0, 2.0, 3.0))));
}

// spec FTENET-7.4: FTE's temporary entities and effects in a Hexen II game
#[test]
fn hexen2_shows_ftes_effects() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent).on_fteqw_server();
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    let place = [8, 0, 16, 0, 24, 0];
    // A gunshot of 7 bytes, in Quake's form.
    let gunshot = [&[91, 7, 0x80, 2][..], &place].concat();
    // An effect that has no name here.
    let effect = [&[82, 5, 0][..], &place].concat();
    for (message, particles) in [(gunshot, 20), (effect, 20 + 15)] {
        read(&mut c, one(|m| m.write_bytes(&message))).unwrap();
        assert_eq!(c.scene().particles.len(), particles);
    }
}

// spec H2-18.2: the serverinfo reads the king of the hill after a deathmatch's game type
// under a protocol above 18, sets the clients and loads the precaches
#[test]
fn hexen2_serverinfo_reads_the_king_of_the_hill() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let events = read(&mut c, serverinfo(19, 2, 1, Some(5))).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::NewMap { .. })));
    assert_eq!(h2(&c).king_of_hill(), 5);
    assert_eq!(c.level.maxclients, 2);
    assert_eq!(h2(&c).class(1), Some(0));
    assert_eq!(c.level.name, b"Blackmarsh");
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    read(&mut c, serverinfo(18, 1, 1, None)).unwrap();
    assert_eq!(c.level.name, b"Blackmarsh", "protocol 18 sends no king");
    assert_eq!(h2(&c).king_of_hill(), 0);
}

// spec H2-18.2: a protocol not 18 to 20, or a count of clients outside 1 to 16, is printed
// and the rest of the serverinfo not read, with no error; the clear keeps the king of the hill
#[test]
fn hexen2_serverinfo_prints_what_it_refuses() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_SERVERINFO);
            m.write_long(15);
        }),
    )
    .unwrap();
    assert_eq!(
        prints(&events),
        [b"\nServer returned version 15, not 19 or 20\n".to_vec()]
    );
    for maxclients in [0, 17] {
        let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
        let events = read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_SERVERINFO);
                m.write_long(19);
                m.write_byte(maxclients);
            }),
        )
        .unwrap();
        assert_eq!(
            prints(&events),
            [format!("Bad maxclients ({maxclients}) from server\n").into_bytes()]
        );
    }
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_UPDATE_KINGOFHILL);
            m.write_short(8);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).king_of_hill(), 7);
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    assert_eq!(h2(&c).king_of_hill(), 7, "the clear keeps it");
}

// spec H2-18.2: each precache list holds 511 names; the 512th is printed as too many and the
// serverinfo read no further
#[test]
fn hexen2_serverinfo_holds_511_models() {
    let names = |n: usize| {
        (0..n)
            .map(|i| format!("models/m{i}.mdl"))
            .collect::<Vec<_>>()
    };
    let info = |models: &[String]| {
        one(|m| {
            m.write_byte(SVC_SERVERINFO);
            m.write_long(19);
            m.write_byte(1);
            m.write_byte(0);
            m.write_string(b"L");
            for model in models {
                m.write_string(model.as_bytes());
            }
            m.write_byte(0);
            m.write_byte(0);
        })
    };
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let events = read(&mut c, info(&names(511))).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::NewMap { .. })));
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let mut bytes = info(&names(512));
    // What follows the 512th name is not read, so it may not be there.
    bytes.truncate(bytes.len() - 2);
    let events = read(&mut c, bytes).unwrap();
    assert_eq!(
        prints(&events).last(),
        Some(&b"Server sent too many model precaches\n".to_vec())
    );
    assert!(!events.iter().any(|e| matches!(e, Event::NewMap { .. })));
}

// spec H2-18.3: an update reads U_MOREBITS2's byte, the model as a short, the colour shade,
// U_SKIN's skin and draw flags and U_SCALE's scale and absolute light; a field without its
// bit comes from the baseline when frame 0 does not hold the entity
#[test]
fn hexen2_update_reads_ravens_fields() {
    let mut c = connected();
    read(&mut c, baseline(5, 1, [50, 3, 9], [10.0, 20.0, 30.0])).unwrap();
    let bits = (1 << 10) | (1 << 19) | (1 << 16) | (1 << 18);
    read(
        &mut c,
        update(bits, 5, |m| {
            m.write_short(2);
            m.write_byte(6);
            m.write_byte(4);
            m.write_byte(7);
            m.write_byte(80);
            m.write_byte(100);
        }),
    )
    .unwrap();
    let ent = &c.entities[5];
    assert_eq!((ent.model, ent.skin, ent.frame), (2, 4, 2));
    assert_eq!(ent.msg_origins[0], Vec3::new(10.0, 20.0, 30.0));
    let slot = *h2(&c).entity(5).unwrap();
    assert_eq!(
        (
            slot.looks.colorshade,
            slot.looks.drawflags,
            slot.looks.scale,
            slot.looks.abslight
        ),
        (6, 7, 80, 100)
    );
    assert_eq!(slot.flags & BE_ON, BE_ON);
    read(&mut c, update(0, 5, |_| {})).unwrap();
    let slot = *h2(&c).entity(5).unwrap();
    assert_eq!(
        (slot.looks.scale, slot.looks.drawflags, slot.looks.abslight),
        (50, 3, 9),
        "the baseline's looks"
    );
}

// spec H2-18.3: a player's entity with colour shade 0 takes its player's colours, and with
// any other the global colormap; a model at 512 is refused
#[test]
fn hexen2_update_colours_players_and_refuses_models() {
    let mut c = connected();
    read(&mut c, update(1 << 19, 1, |m| m.write_byte(0))).unwrap();
    assert_eq!(c.entities[1].colormap, 1);
    read(&mut c, update(1 << 19, 1, |m| m.write_byte(3))).unwrap();
    assert_eq!(c.entities[1].colormap, 0);
    assert_eq!(h2(&c).entity(1).unwrap().looks.colorshade, 3);
    read(&mut c, update(1 << 19, 3, |m| m.write_byte(0))).unwrap();
    assert_eq!(c.entities[3].colormap, 0, "not a player's slot");
    assert_eq!(
        read(&mut c, update(1 << 10, 2, |m| m.write_short(512))),
        Err(ParseError::BadModel(512))
    );
}

/// Every model random-synced (`SYNCTYPE_RAND`).
struct SyncedModels;

impl Models for SyncedModels {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo {
            random_sync: true,
            ..ModelInfo::brush()
        })
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// `rand ()` always `0x13fff`, whose low 15 bits are `0x3fff`.
struct HalfRand;

impl Random for HalfRand {
    fn rand(&mut self) -> i32 {
        0x13fff
    }
}

// spec H2-18.3: a new model of random sync starts at `(rand () & 0x7fff) / (float)0x7fff`, and
// the same model again keeps its sync
#[test]
fn hexen2_update_syncs_a_new_model() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    c.frame(
        FRAME,
        &[serverinfo(19, 2, 0, None)],
        &mut SyncedModels,
        &mut HalfRand,
    )
    .unwrap();
    let model = |c: &mut Client, n: i32| {
        c.frame(
            FRAME,
            &[update(1 << 10, 5, |m| m.write_short(n))],
            &mut SyncedModels,
            &mut HalfRand,
        )
        .unwrap();
    };
    model(&mut c, 1);
    assert!((c.entities[5].syncbase - 16383.0 / 32767.0).abs() < 1e-6);
    c.entities[5].syncbase = 0.0;
    model(&mut c, 1);
    assert_eq!(c.entities[5].syncbase, 0.0, "the same model");
}

// spec H2-18.3: U_NOLERP forces the link
#[test]
fn hexen2_update_nolerp_forces_the_link() {
    let mut c = connected();
    read(&mut c, update(0, 2, |_| {})).unwrap();
    read(&mut c, update(0, 2, |_| {})).unwrap();
    assert!(!c.entities[2].forcelink, "seen last message");
    read(&mut c, update(1 << 5, 2, |_| {})).unwrap();
    assert!(c.entities[2].forcelink);
}

// spec H2-18.3: U_CLEAR_ENT zeroes the entity, its baseline and BE_ON
#[test]
fn hexen2_update_clears_the_entity() {
    let mut c = connected();
    read(&mut c, baseline(5, 1, [50, 3, 9], [10.0, 20.0, 30.0])).unwrap();
    read(&mut c, update(1 << 11, 5, |_| {})).unwrap();
    let slot = *h2(&c).entity(5).unwrap();
    assert_eq!(slot.flags & BE_ON, 0);
    assert_eq!(slot.baseline.scale, 0);
    assert_eq!(c.entities[5].baseline.origin, Vec3::ZERO);
    assert_eq!(c.entities[5].msg_origins[0], Vec3::ZERO);
}

// spec H2-18.4: the client data reads each field only with its bit and keeps the rest; the
// items become the stale 3, flashing bits 0 and 1 once; the weapon is a short and the ideal
// roll a char
#[test]
fn hexen2_clientdata_keeps_what_is_not_sent() {
    let mut c = connected();
    let bits = 1 | (1 << 8) | (1 << 13) | (1 << 14);
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            m.write_short(bits);
            m.write_byte(30);
            m.write_byte(0xfb);
            m.write_byte(77);
            m.write_short(300);
        }),
    )
    .unwrap();
    assert_eq!(c.player.viewheight, 30.0);
    assert_eq!(h2(&c).idealroll(), -5.0);
    assert_eq!(c.player.stats[stat::WEAPON], 300);
    assert_eq!(c.player.stats[stat::ARMOR], 77);
    assert_eq!(c.player.items, 3);
    let flashed = c.player.item_gettime;
    assert_eq!(&flashed[..3], [FRAME, FRAME, 0.0]);
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            m.write_short(0);
        }),
    )
    .unwrap();
    assert_eq!(c.player.viewheight, 30.0, "not sent, kept");
    assert_eq!(c.player.stats[stat::WEAPON], 300);
    assert_eq!(c.player.item_gettime, flashed, "the items flash once");
    assert_eq!(c.player.onground, Footing::InAir);
    assert!(!c.player.inwater);
    // SU_PUNCH2, SU_VELOCITY3, SU_ONGROUND and SU_INWATER.
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            m.write_short((1 << 3) | (1 << 7) | (1 << 10) | (1 << 11));
            m.write_byte(0xfe);
            m.write_byte(3);
        }),
    )
    .unwrap();
    assert_eq!(c.player.punchangle, [0.0, -2.0, 0.0]);
    assert_eq!(c.player.mvelocity[0], Vec3::new(0.0, 0.0, 48.0));
    assert_eq!(c.player.onground, Footing::OnGround);
    assert!(c.player.inwater);
    // SU_VELOCITY2 alone.
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            m.write_short(1 << 6);
            m.write_byte(2);
        }),
    )
    .unwrap();
    assert_eq!(c.player.mvelocity[0], Vec3::new(0.0, 32.0, 48.0));
}

// spec H2-18.5: a static entity reads the baseline's fields and draws as them; the 257th is
// refused
#[test]
fn hexen2_statics_read_the_baseline() {
    let spawn = || {
        one(|m| {
            m.write_byte(SVC_SPAWNSTATIC);
            m.write_short(3);
            m.write_byte(1);
            m.write_byte(0);
            m.write_byte(2);
            m.write_byte(120);
            m.write_byte(4);
            m.write_byte(200);
            for o in [8.0, 16.0, 24.0] {
                m.write_coord(o);
                m.write_angle(90.0);
            }
        })
    };
    let mut c = connected();
    read(&mut c, spawn()).unwrap();
    let ent = &c.statics[0];
    assert_eq!((ent.model, ent.frame, ent.skin), (3, 1, 2));
    assert_eq!(ent.origin, Vec3::new(8.0, 16.0, 24.0));
    assert_eq!(ent.angles, [90.0; 3]);
    let looks = h2(&c).static_looks(0).unwrap();
    assert_eq!(
        (looks.scale, looks.drawflags, looks.abslight),
        (120, 4, 200)
    );
    for _ in 1..256 {
        read(&mut c, spawn()).unwrap();
    }
    assert_eq!(read(&mut c, spawn()), Err(ParseError::TooManyStatics));
}

// spec H2-18.6: SND_OVERFLOW adds 256 to the sound; SND_OVERFLOW2 plays nothing; an entity
// above 600 is refused; svc_sound_update_pos moves the sound on the entity's channel
#[test]
fn hexen2_sounds_overflow() {
    let mut c = connected();
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_SOUND);
            m.write_byte(4);
            m.write_short((3 << 3) | 2);
            m.write_byte(10);
            for o in [1.0, 2.0, 3.0] {
                m.write_coord(o);
            }
            m.write_byte(SVC_SOUND);
            m.write_byte(8);
            m.write_short(3 << 3);
            m.write_byte(10);
            m.write_byte(SVC_SOUND_UPDATE_POS);
            m.write_short((4 << 3) | 1);
            for o in [5.0, 6.0, 7.0] {
                m.write_coord(o);
            }
        }),
    )
    .unwrap();
    let sounds: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Sound(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(sounds.len(), 1);
    assert_eq!(sounds[0].sound, SoundRef::Index(266));
    assert_eq!(sounds[0].channel, 2);
    assert_eq!(sounds[0].origin, Vec3::new(1.0, 2.0, 3.0));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::SoundPosition { channel: 1, origin, .. } if *origin == Vec3::new(5.0, 6.0, 7.0)
    )));
    let sound = |mask: i32, entity: i32| {
        one(|m| {
            m.write_byte(SVC_SOUND);
            m.write_byte(mask);
            if mask & 1 != 0 {
                m.write_byte(51);
            }
            if mask & 2 != 0 {
                m.write_byte(128);
            }
            m.write_short(entity << 3);
            m.write_byte(10);
            for _ in 0..3 {
                m.write_coord(0.0);
            }
        })
    };
    let start = |events: Vec<Event>| match events.as_slice() {
        [Event::Sound(s)] => s.clone(),
        other => panic!("{other:?}"),
    };
    let plain = start(read(&mut c, sound(0, 600)).unwrap());
    assert_eq!(plain.sound, SoundRef::Index(10), "no overflow bit, no 256");
    assert_eq!(plain.entity, SoundEntity::new(600));
    assert_eq!((plain.volume, plain.attenuation), (1.0, 1.0));
    let loud = start(read(&mut c, sound(3, 1)).unwrap());
    assert!((loud.volume - 0.2).abs() < 1e-6, "{}", loud.volume);
    assert_eq!(loud.attenuation, 2.0);
    assert_eq!(
        read(&mut c, sound(0, 601)),
        Err(ParseError::SoundEntity(601))
    );
    let moved = |entity: i32| {
        one(|m| {
            m.write_byte(SVC_SOUND_UPDATE_POS);
            m.write_short((entity << 3) | 7);
            for _ in 0..3 {
                m.write_coord(0.0);
            }
        })
    };
    assert_eq!(
        read(&mut c, moved(600)).unwrap(),
        [Event::SoundPosition {
            entity: SoundEntity::new(600),
            channel: 7,
            origin: Vec3::ZERO
        }]
    );
    assert_eq!(read(&mut c, moved(601)), Err(ParseError::SoundEntity(601)));
}

// spec H2-18.6: a static sound's number is a byte under protocol 18 and a short above it
#[test]
fn hexen2_static_sounds_follow_the_protocol() {
    let static_sound = |protocol: i32| {
        let mut c = connected();
        let events = read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_VERSION);
                m.write_long(protocol);
                m.write_byte(SVC_SPAWNSTATICSOUND);
                for o in [0.0; 3] {
                    m.write_coord(o);
                }
                if protocol == 18 {
                    m.write_byte(44);
                } else {
                    m.write_short(300);
                }
                m.write_byte(255);
                m.write_byte(64);
            }),
        );
        events.unwrap().into_iter().find_map(|e| match e {
            Event::StaticSound { sound, volume, .. } => Some((sound, volume)),
            _ => None,
        })
    };
    assert_eq!(static_sound(19), Some((300, 255)));
    assert_eq!(static_sound(18), Some((44, 255)));
}

fn reference(frame: i32, sequence: i32) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_REFERENCE);
        m.write_byte(frame);
        m.write_byte(sequence);
    })
}

// spec H2-18.7: a new sequence merges the frame built since the last into frame 0, less the
// removed entities; each entity of frame 0 is on; an update reads its missing fields from
// frame 0's entry
#[test]
fn hexen2_frames_merge_on_a_new_sequence() {
    let mut c = connected();
    for n in 2..=3 {
        read(&mut c, baseline(n, 1, [0, 0, 0], [0.0; 3])).unwrap();
    }
    read(&mut c, reference(1, 1)).unwrap();
    read(
        &mut c,
        update((1 << 10) | (1 << 1), 2, |m| {
            m.write_short(2);
            m.write_coord(100.0);
        }),
    )
    .unwrap();
    read(&mut c, update(1 << 10, 3, |m| m.write_short(3))).unwrap();
    read(&mut c, reference(2, 2)).unwrap();
    assert_eq!(h2(&c).base_entities(), [(2, 2), (3, 3)]);
    read(&mut c, update(0, 2, |_| {})).unwrap();
    assert_eq!(
        c.entities[2].msg_origins[0][Axis::X],
        100.0,
        "frame 0's entry, not the baseline"
    );
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLEAR_EDICTS);
            m.write_byte(1);
            m.write_short(3);
        }),
    )
    .unwrap();
    read(&mut c, reference(3, 3)).unwrap();
    assert_eq!(h2(&c).base_entities(), [(2, 2)], "3 removed");
    assert_eq!(h2(&c).entity(2).unwrap().flags & BE_ON, BE_ON);
    assert_eq!(h2(&c).entity(3).unwrap().flags & BE_ON, 0);
}

// spec H2-18.7: a second reference of the same sequence builds nothing more; an entity frame
// 1 does not hold is merged from frame 0, as U_CLEAR_ENT left it there
#[test]
fn hexen2_frames_merge_frame_0s_entries() {
    let mut c = connected();
    read(&mut c, baseline(3, 1, [0, 0, 0], [0.0; 3])).unwrap();
    read(&mut c, reference(1, 1)).unwrap();
    read(&mut c, update(1 << 10, 3, |m| m.write_short(3))).unwrap();
    read(&mut c, reference(2, 2)).unwrap();
    assert_eq!(h2(&c).base_entities(), [(3, 3)]);
    read(&mut c, reference(3, 2)).unwrap();
    read(&mut c, update(1 << 11, 3, |_| {})).unwrap();
    read(&mut c, update(1 << 10, 4, |m| m.write_short(4))).unwrap();
    read(&mut c, reference(4, 3)).unwrap();
    assert_eq!(
        h2(&c).base_entities(),
        [(3, 0)],
        "frame 0's cleared entry; 4 came while nothing was built"
    );
}

// spec H2-18.7: frame 1 keeps at most 150 updates; an update moves the signon from 3 to 4
#[test]
fn hexen2_frames_hold_150_states() {
    let mut c = connected();
    c.signon = 3;
    read(&mut c, reference(1, 1)).unwrap();
    for n in 1..=151 {
        read(&mut c, update(1 << 14, n, |_| {})).unwrap();
    }
    assert_eq!(c.signon, 4);
    assert_eq!(
        h2(&c).deltas.frames[1].count,
        150,
        "the 151st is not counted"
    );
    read(&mut c, reference(2, 2)).unwrap();
    let base = h2(&c).base_entities();
    assert_eq!(base.len(), 150);
    assert_eq!(base.last(), Some(&(150, 0)));
}

// spec H2-18.7: a reference turns off each entity frame 0 does not hold, and a cleared
// entity is off at once
#[test]
fn hexen2_references_turn_entities_off() {
    let mut c = connected();
    read(&mut c, update(1 << 10, 5, |m| m.write_short(1))).unwrap();
    read(&mut c, update(1 << 10, 6, |m| m.write_short(1))).unwrap();
    assert_eq!(h2(&c).entity(5).unwrap().flags & BE_ON, BE_ON);
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_CLEAR_EDICTS);
            m.write_byte(1);
            m.write_short(6);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).entity(6).unwrap().flags & BE_ON, 0);
    assert_eq!(h2(&c).entity(5).unwrap().flags & BE_ON, BE_ON);
    read(&mut c, reference(1, 1)).unwrap();
    assert_eq!(h2(&c).entity(5).unwrap().flags & BE_ON, 0);
}

// spec H2-18.8: names keep 31 bytes, a class is a byte, a slot past the clients is refused;
// the king of the hill is the short less 1; a light style keeps 63 bytes; a stat at 32 is
// refused
#[test]
fn hexen2_scores_and_styles() {
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_UPDATENAME);
            m.write_byte(1);
            m.write_string(&[b'n'; 40]);
            m.write_byte(SVC_UPDATECLASS);
            m.write_byte(1);
            m.write_byte(4);
            m.write_byte(SVC_LIGHTSTYLE);
            m.write_byte(3);
            m.write_string(&[b'm'; 70]);
            m.write_byte(SVC_UPDATE_KINGOFHILL);
            m.write_short(4);
        }),
    )
    .unwrap();
    assert_eq!(c.level.scores[1].name, [b'n'; 31]);
    assert_eq!(h2(&c).class(1), Some(4));
    assert_eq!(c.level.lightstyles[3], [b'm'; 63]);
    assert_eq!(h2(&c).king_of_hill(), 3);
    let slot = one(|m| {
        m.write_byte(SVC_UPDATECLASS);
        m.write_byte(2);
        m.write_byte(1);
    });
    assert_eq!(read(&mut c, slot), Err(ParseError::Scoreboard(2)));
    let stat = |n: i32| {
        one(|m| {
            m.write_byte(SVC_UPDATESTAT);
            m.write_byte(n);
            m.write_long(9);
        })
    };
    read(&mut c, stat(31)).unwrap();
    assert_eq!(c.player.stats[31], 9);
    assert_eq!(read(&mut c, stat(32)), Err(ParseError::Stat(32)));
}

// spec H2-18.1: the pause, the signon stage and the stop of a sound are Quake's
#[test]
fn hexen2_pauses_signs_on_and_stops_sounds() {
    let mut c = connected();
    let byte = |cmd: i32, b: i32| {
        one(|m| {
            m.write_byte(cmd);
            m.write_byte(b);
        })
    };
    let events = read(&mut c, byte(SVC_SETPAUSE, 2)).unwrap();
    assert_eq!(events, [Event::Pause(true)]);
    let events = read(&mut c, byte(SVC_SETPAUSE, 0)).unwrap();
    assert_eq!(events, [Event::Pause(false)]);
    let events = read(&mut c, byte(SVC_SIGNONNUM, 1)).unwrap();
    assert_eq!(events, [Event::Signon(1)]);
    assert_eq!(
        read(&mut c, byte(SVC_SIGNONNUM, 1)),
        Err(ParseError::Signon(1, 1))
    );
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_STOPSOUND);
            m.write_short((9 << 3) | 5);
        }),
    )
    .unwrap();
    assert_eq!(
        events,
        [Event::StopSound {
            entity: SoundEntity::new(9),
            channel: 5
        }]
    );
}

// spec H2-18.9: svc_setangle_interpolate moves an eighth of the way, standardising as
// written: an angle of 200 stays 200, so the view turns from it the short way to 220
#[test]
fn hexen2_interpolates_the_view_angles() {
    let interpolate = |from: [f32; 3], to: [f32; 3]| {
        let mut c = connected();
        c.player.viewangles = from;
        read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_SETANGLE_INTERPOLATE);
                for a in to {
                    m.write_angle(a);
                }
            }),
        )
        .unwrap();
        c.player.viewangles
    };
    assert_eq!(
        interpolate([0.0, -90.0, 200.0], [90.0, 0.0, 0.0]),
        [11.25, -78.75, 220.0]
    );
    assert_eq!(interpolate([720.0, 0.0, 0.0], [0.0; 3]), [0.0; 3]);
    // The delta of exactly 180 is kept and of exactly -180 too; 540 loses one turn to 180.
    assert_eq!(
        interpolate([0.0, 180.0, 540.0], [180.0, 0.0, 180.0]),
        [22.5, 157.5, 180.0]
    );
    // 270 stays 270, so the turn to 0 is the long way round; a delta past 180 turns back.
    // 200 arrives as 142/256 of a turn, 199.6875; from 10 the delta is past 180, so the view
    // turns back the short way.
    let [x, _, _] = interpolate([10.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
    assert_eq!(x, 10.0 - 170.3125 / 8.0);
    let [x, y, z] = interpolate([270.0, 0.0, -800.0], [0.0, 200.0, 0.0]);
    assert_eq!(x, 281.25);
    assert!((y + 20.039_062).abs() < 1e-4, "{y}");
    assert!((z + 70.0).abs() < 1e-4, "{z}");
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_SETANGLE);
            for a in [10.0, 20.0, 30.0] {
                m.write_angle(a);
            }
        }),
    )
    .unwrap();
    assert!(
        (c.player.viewangles[0] - 9.843_75).abs() < 1e-4,
        "Quake's setangle"
    );
}

// spec H2-18.9: the view's draw flags are set and cleared and its tint set; the plaque shows
// line idx - 1, and 0 none; the music is named; an intermission sets its screen, the bundle's
// first being 9, and a number with no screen is refused
#[test]
fn hexen2_view_plaque_music_and_intermission() {
    let mut c = connected();
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_SET_VIEW_FLAGS);
            m.write_byte(128 | 5);
            m.write_byte(SVC_CLEAR_VIEW_FLAGS);
            m.write_byte(4);
            m.write_byte(SVC_SET_VIEW_TINT);
            m.write_byte(9);
            m.write_byte(SVC_PLAQUE);
            m.write_short(3);
            m.write_byte(SVC_MIDI_NAME);
            m.write_string(b"casa1");
            m.write_byte(SVC_INTERMISSION);
            m.write_byte(2);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).view_looks(), (128 | 1, 9));
    // spec H2-22.5: the view model is drawn with the view's draw flags and tint; H2-25.9
    // replaces their light style.
    let looks = c.scene().weapon_looks.unwrap();
    assert_eq!(
        (looks.drawflags, looks.colorshade, looks.scale),
        (128, 9, 0)
    );
    assert_eq!(h2(&c).plaque(), Some(StringLine::new(2)));
    assert_eq!(h2(&c).midi_name(), b"casa1");
    assert!(events.contains(&Event::Music(b"casa1".to_vec())));
    let screen = h2(&c).intermission().unwrap();
    assert_eq!(
        (screen.message_index.index(), screen.pic),
        (396, "gfx/egypt.lmp")
    );
    assert_eq!(c.level.intermission, 2);
    assert_eq!(c.level.completed_time, FRAME);
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_PLAQUE);
            m.write_short(0);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).plaque(), None);
    let finale = |n: i32| {
        one(|m| {
            m.write_byte(SVC_INTERMISSION);
            m.write_byte(n);
        })
    };
    // INTERMISSION_PRINT_TOP 8, _TOPMOST 16, _WHITE 32 and _DELAY 64.
    for (n, flags, lasting, next) in [
        (5, 0, 0, 0),
        (6, 104, 15, 7),
        (7, 104, 15, 8),
        (8, 112, 0, 0),
        (9, 32, 0, 0),
    ] {
        read(&mut c, finale(n)).unwrap();
        let screen = h2(&c).intermission().unwrap();
        assert_eq!(
            (screen.flags, screen.lasting_time, screen.next),
            (flags, lasting, next),
            "intermission {n}"
        );
    }
    assert_eq!(read(&mut c, finale(13)), Err(ParseError::Intermission(13)));
    assert_eq!(read(&mut c, finale(0)), Err(ParseError::Intermission(0)));
    let mut oem = Client::hexen2(Hexen2Edition::Oem, MissionPack::Absent);
    read(&mut oem, serverinfo(19, 1, 0, None)).unwrap();
    read(&mut oem, finale(1)).unwrap();
    assert_eq!(oem.level.intermission, 9);
    assert_eq!(h2(&oem).intermission().unwrap().message_index.index(), 391);
    // H2-18.2: a client for the same server is Hexen II's of the same edition.
    let again = oem.for_same_server();
    assert_eq!(
        again.game_state().hexen2().unwrap().edition(),
        Hexen2Edition::Oem
    );
    assert!(
        Client::new(oem.game())
            .for_same_server()
            .game_state()
            .hexen2()
            .is_none()
    );
}

// spec H2-27.6: the menu's intermission 12 needs no server: message 561 on gfx/end-3.lmp,
// INTERMISSION_NOT_CONNECTED and INTERMISSION_NO_MENUS, its time from the host's clock; a key
// going down but Escape ends it, and it hides the menus; Quake's client has none
#[test]
fn the_menus_intermission_runs_on_the_hosts_clock() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Present);
    assert!(!c.menus_hidden());
    assert!(!c.key_starts_mission(b'a'));
    c.set_realtime(5.25);
    assert!(c.start_menu_intermission());
    assert_eq!(c.intermission(), 12);
    assert_eq!(c.completed_time(), 5.25);
    let screen = h2(&c).intermission().unwrap();
    assert_eq!(
        (
            screen.message_index.index(),
            screen.pic,
            screen.flags,
            screen.lasting_time,
            screen.next
        ),
        (561, "gfx/end-3.lmp", 3, 0, 0)
    );
    assert!(c.menus_hidden());
    assert!(c.key_starts_mission(b'a'));
    assert!(!c.key_starts_mission(K_ESCAPE), "Escape goes to the menu");
    let mut quake = Client::new(c.game());
    quake.set_realtime(5.25);
    assert!(!quake.start_menu_intermission());
    assert_eq!(quake.intermission(), 0);
    assert!(!quake.key_starts_mission(b'a'));
    // A server's intermission 12 is the same screen, `CL_SetupIntermission`'s case 12.
    let mut served = connected();
    read(
        &mut served,
        one(|m| {
            m.write_byte(SVC_INTERMISSION);
            m.write_byte(12);
        }),
    )
    .unwrap();
    assert!(served.menus_hidden());
}

// spec H2-18.10: svc_update_inv's test byte says which bytes of the masks follow; each field
// is read in order, a puzzle piece kept to 9 bytes, and the objectives only above protocol 18
#[test]
fn hexen2_reads_the_inventory() {
    let inventory = |protocol: i32| {
        let mut c = connected();
        let events = read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_VERSION);
                m.write_long(protocol);
                m.write_byte(SVC_UPDATE_INV);
                m.write_byte(1 | 2 | 32 | 64);
                m.write_byte(1);
                m.write_byte(2);
                m.write_byte(8);
                m.write_byte(0x40);
                m.write_short(150);
                m.write_long(123_456);
                m.write_string(b"keyofthelibrary");
                if protocol > 18 {
                    m.write_long(16);
                }
                m.write_byte(SVC_PRINT);
                m.write_string(b"after");
            }),
        )
        .unwrap();
        assert_eq!(prints(&events).last(), Some(&b"after".to_vec()));
        c
    };
    let c = inventory(19);
    let state = h2(&c);
    assert_eq!(state.inventory("health"), Some(150.0));
    assert_eq!(state.inventory("experience"), Some(123_456.0));
    assert_eq!(state.puzzle_pieces()[0], b"keyofthel");
    assert_eq!(state.info_masks(), [16, 0]);
    let c = inventory(18);
    assert_eq!(h2(&c).info_masks(), [0, 0]);
}

// spec H2-18.10: an effect is read by its type's shape into its slot, the smoke's frame only
// above protocol 18; the end frees the slot; a type no case names is refused
#[test]
fn hexen2_reads_effects() {
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_START_EFFECT);
            m.write_byte(3);
            m.write_byte(3);
            for o in [1.0, 2.0, 3.0] {
                m.write_coord(o);
            }
            m.write_float(250.0);
        }),
    )
    .unwrap();
    let effect = h2(&c).effect(3).unwrap();
    assert_eq!(effect.kind, 3);
    assert_eq!(
        effect.params,
        Some(EffectParams::Quake {
            origin: [1.0, 2.0, 3.0],
            radius: 250.0
        })
    );
    let smoke = |protocol: i32| {
        let mut c = connected();
        read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_VERSION);
                m.write_long(protocol);
                m.write_byte(SVC_START_EFFECT);
                m.write_byte(0);
                m.write_byte(4);
                for _ in 0..3 {
                    m.write_coord(0.0);
                }
                for f in [1.0, 2.0, 3.0, 0.5] {
                    m.write_float(f);
                }
                if protocol > 18 {
                    m.write_float(2.0);
                }
                m.write_byte(SVC_PRINT);
                m.write_string(b"after");
            }),
        )
        .unwrap();
        h2(&c).effect(0).unwrap().params
    };
    assert!(matches!(
        smoke(19),
        Some(EffectParams::Smoke { frame, .. }) if frame == 2.0
    ));
    assert!(matches!(
        smoke(18),
        Some(EffectParams::Smoke { frame, .. }) if frame == 0.0
    ));
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_END_EFFECT);
            m.write_byte(3);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).effect(3).unwrap().kind, 0);
    let bad = one(|m| {
        m.write_byte(SVC_START_EFFECT);
        m.write_byte(1);
        m.write_byte(63);
    });
    assert_eq!(read(&mut c, bad), Err(ParseError::Effect(63)));
}

// spec H2-18.11: svc_particle2 to 4, the rain and the coloured explosion are read in their
// layouts
// spec H2-19.3: each runs its effect with the type the server names
#[test]
fn hexen2_reads_particle_requests() {
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_PARTICLE2);
            for v in [1.0, 2.0, 3.0] {
                m.write_coord(v);
            }
            for f in [-1.0, -2.0, -3.0, 4.0, 5.0, 6.0] {
                m.write_float(f);
            }
            m.write_short(300);
            m.write_byte(20);
            m.write_byte(7);
            m.write_byte(SVC_PARTICLE3);
            for v in [0.0; 3] {
                m.write_coord(v);
            }
            for b in [8, 9, 10] {
                m.write_byte(b);
            }
            m.write_short(11);
            m.write_byte(12);
            m.write_byte(13);
            m.write_byte(SVC_PARTICLE4);
            for v in [0.0; 3] {
                m.write_coord(v);
            }
            m.write_byte(40);
            m.write_short(14);
            m.write_byte(15);
            m.write_byte(16);
            m.write_byte(SVC_RAINEFFECT);
            for v in [0.0, 0.0, 0.0, 64.0, 64.0, 8.0] {
                m.write_coord(v);
            }
            m.write_angle(45.0);
            m.write_angle(-90.0);
            m.write_short(17);
            m.write_short(18);
            m.write_byte(SVC_PARTICLE_EXPLOSION);
            for v in [0.0; 3] {
                m.write_coord(v);
            }
            for s in [19, 20, 21] {
                m.write_short(s);
            }
        }),
    )
    .unwrap();
    let particles = h2(&c).particles().active();
    let of = |kind: Hexen2ParticleType| particles.iter().filter(|p| p.kind == kind).count();
    assert_eq!(particles.len(), 20 + 12 + 15 + 18 + 21);
    assert_eq!(of(Hexen2ParticleType::Blob), 20, "svc_particle2's effect 7");
    assert_eq!(
        of(Hexen2ParticleType::Fireball),
        12,
        "svc_particle3's effect 13"
    );
    assert_eq!(
        of(Hexen2ParticleType::Test),
        15,
        "svc_particle4's effect 16"
    );
    assert_eq!(of(Hexen2ParticleType::Rain), 18);
    assert_eq!(of(Hexen2ParticleType::ColoredExplode), 10);
    assert_eq!(of(Hexen2ParticleType::ColoredExplode2), 11);
    let blob = particles[0];
    assert_eq!(blob.color, 300.0);
    // `org + ((rand() & 8) - 4)` at dmin; the clock, back at the message's time 0, has not
    // moved.
    assert_eq!(blob.origin, Vec3::new(-3.0, -2.0, -1.0));
    assert_eq!(blob.velocity, Vec3::new(-1.0, -2.0, -3.0));
    let rain = particles
        .iter()
        .find(|p| p.kind == Hexen2ParticleType::Rain)
        .unwrap();
    assert_eq!(
        (rain.color, rain.velocity),
        (17.0, Vec3::new(45.0, -90.0, -256.0))
    );
    let explosion = particles.last().unwrap();
    assert_eq!(explosion.color, 19.0);
    read(&mut c, Vec::new()).unwrap();
    assert_eq!(h2(&c).particles().active().len(), 86, "they live on");
}

// spec H2-19.4: an explosion of radius 0 stops the client as C's `% 0` would
// spec H2-19.6: rain in a box under a unit across does too
#[test]
fn hexen2_particle_effects_that_divide_by_zero_fail() {
    let mut c = connected();
    let rain = one(|m| {
        m.write_byte(SVC_RAINEFFECT);
        for v in [0.0, 0.0, 0.0, 0.5, 64.0, 8.0] {
            m.write_coord(v);
        }
        m.write_angle(0.0);
        m.write_angle(0.0);
        m.write_short(1);
        m.write_short(1);
    });
    assert_eq!(
        read(&mut c, rain),
        Err(ParseError::Particle(Hexen2ParticleError::EmptyBox))
    );
    let mut c = connected();
    let explosion = one(|m| {
        m.write_byte(SVC_PARTICLE_EXPLOSION);
        for v in [0.0; 3] {
            m.write_coord(v);
        }
        for s in [1, 0, 1] {
            m.write_short(s);
        }
    });
    assert_eq!(
        read(&mut c, explosion),
        Err(ParseError::Particle(Hexen2ParticleError::ZeroRadius))
    );
}

fn stream(kind: i32, entity: i32, flags: i32, source: [f32; 3]) -> Vec<u8> {
    lasting_stream(kind, entity, flags, source, 20)
}

/// A stream of `kind` lasting `duration` twentieths of a second.
fn lasting_stream(kind: i32, entity: i32, flags: i32, source: [f32; 3], duration: i32) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_TEMP_ENTITY);
        m.write_byte(kind);
        m.write_short(entity);
        m.write_byte(flags);
        m.write_byte(duration);
        if kind == 29 {
            m.write_byte(3);
        }
        for v in source {
            m.write_coord(v);
        }
        for v in [0.0, 0.0, 64.0] {
            m.write_coord(v);
        }
    })
}

// spec H2-18.12: Quake's temporary entities run as Quake's, the wizard's spike with no
// sound; lightning is read and dropped; a stream is kept by its entity and tag with its
// duration, a colour beam's skin and an attached one's offset; any other type is refused
#[test]
fn hexen2_reads_temporary_entities_and_streams() {
    let mut c = connected();
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_TEMP_ENTITY);
            m.write_byte(TE_SPIKE);
            for _ in 0..3 {
                m.write_coord(0.0);
            }
            m.write_byte(SVC_TEMP_ENTITY);
            m.write_byte(TE_WIZSPIKE);
            for _ in 0..3 {
                m.write_coord(0.0);
            }
            m.write_byte(SVC_TEMP_ENTITY);
            m.write_byte(TE_LIGHTNING1);
            m.write_short(1);
            for _ in 0..6 {
                m.write_coord(0.0);
            }
        }),
    )
    .unwrap();
    let sounds = events
        .iter()
        .filter(|e| matches!(e, Event::Sound(_)))
        .count();
    assert_eq!(sounds, 1, "the spike's, not the wizard's");
    let placed = update((1 << 10) | (1 << 1), 2, |m| {
        m.write_short(1);
        m.write_coord(40.0);
    });
    read(&mut c, placed).unwrap();
    assert_eq!(c.entities[2].origin[Axis::X], 40.0);
    read(&mut c, stream(29, 2, 16 | 2, [50.0, 0.0, 0.0])).unwrap();
    let streams = h2(&c).streams();
    assert_eq!(streams[0].kind, Some(StreamKind::ColorBeam));
    assert_eq!(streams[0].entity.number(), 2);
    assert_eq!((streams[0].tag, streams[0].skin), (2, 3));
    assert_eq!(streams[0].offset, Vec3::new(10.0, 0.0, 0.0));
    assert!((streams[0].end_time - (FRAME + 1.0)).abs() < 1e-6);
    read(&mut c, stream(25, 2, 2, [0.0; 3])).unwrap();
    let streams = h2(&c).streams();
    assert_eq!(
        streams[0].kind,
        Some(StreamKind::Chain),
        "same entity and tag"
    );
    assert_eq!(
        read(&mut c, stream(4, 0, 0, [0.0; 3])),
        Err(ParseError::TempEntity(4))
    );
}

// spec H2-18.12: the temporary entities run Hexen II's particles: the spikes and the gunshot
// R_RunParticleEffect with counts 10, 20, 20, 30 and 20 whatever their colour, the explosion
// 1024 with Quake's light and sound, the lava and teleport splashes theirs
#[test]
fn hexen2_temporary_entities_run_hexen2_particles() {
    let count = |kind: i32| {
        let mut c = connected();
        let events = read(
            &mut c,
            one(|m| {
                m.write_byte(SVC_TEMP_ENTITY);
                m.write_byte(kind);
                for _ in 0..3 {
                    m.write_coord(0.0);
                }
            }),
        )
        .unwrap();
        let particles = h2(&c).particles().active();
        let colors = particles.iter().map(|p| p.color).fold(0.0_f32, f32::max);
        (
            particles.len(),
            colors,
            events.len(),
            c.lights.slots[0].radius,
        )
    };
    assert_eq!(count(TE_SPIKE), (10, 284.0, 1, 0.0));
    assert_eq!(count(TE_SUPERSPIKE), (20, 284.0, 1, 0.0));
    assert_eq!(count(TE_GUNSHOT), (20, 284.0, 0, 0.0));
    assert_eq!(count(TE_WIZSPIKE), (30, 284.0, 0, 0.0));
    assert_eq!(count(TE_KNIGHTSPIKE), (20, 284.0, 0, 0.0));
    assert_eq!(count(TE_EXPLOSION), (1024, 416.0, 1, 350.0));
    assert_eq!(count(TE_LAVASPLASH), (1024, 224.0, 0, 0.0));
    assert_eq!(count(TE_TELEPORT), (8 * 8 * 14, 7.0, 0, 0.0));
}

// spec H2-19.12: the scene's particles, newest first: a colour to 255 the palette's, 256 to
// 511 the translucent table's less 256, past 511 masked; a snowflake's size kept
#[test]
fn hexen2_scene_particles() {
    let mut h = Hexen2::new(Hexen2Edition::Registered, MissionPack::Absent);
    let mut rand = NoRand;
    h.particles.run_effect2(
        &mut rand,
        (0.0, Vec3::ZERO),
        (Vec3::ZERO, Vec3::ZERO),
        (7, 0, 1),
    );
    h.particles.run_effect2(
        &mut rand,
        (0.0, Vec3::ZERO),
        (Vec3::ZERO, Vec3::ZERO),
        (300, 0, 1),
    );
    h.particles.run_effect2(
        &mut rand,
        (0.0, Vec3::ZERO),
        (Vec3::ZERO, Vec3::ZERO),
        (513, 0, 1),
    );
    h.particles
        .snow(
            &mut rand,
            (0.0, Vec3::ZERO, Vec3::new(8.0, 8.0, 8.0)),
            (Default::default(), Vec3::ZERO),
            1,
            &|_| -1,
        )
        .unwrap();
    let scene = h.scene_particles();
    let looks: Vec<_> = scene.iter().map(|p| (p.color, p.shade, p.sprite)).collect();
    assert_eq!(
        looks,
        [
            (18, ParticleShade::Translucent, ParticleSprite::Flake(69)),
            (1, ParticleShade::Palette, ParticleSprite::Dot),
            (44, ParticleShade::Translucent, ParticleSprite::Dot),
            (7, ParticleShade::Palette, ParticleSprite::Dot),
        ]
    );
    assert_eq!(
        scene[1],
        SceneParticle {
            origin: Vec3::new(-4.0, -4.0, -4.0),
            color: 1,
            shade: ParticleShade::Palette,
            sprite: ParticleSprite::Dot,
        }
    );
}

// spec H2-18.12: an unused stream is entity 0 with tag 0; with every stream alive and none
// matching, a new one is printed as an overflow
#[test]
fn hexen2_streams_overflow() {
    let mut c = connected();
    read(&mut c, stream(25, 0, 0, [0.0; 3])).unwrap();
    assert_eq!(h2(&c).streams()[0].kind, Some(StreamKind::Chain));
    for n in 1..32 {
        read(&mut c, stream(25, n, 0, [0.0; 3])).unwrap();
    }
    assert!(h2(&c).streams().iter().all(|s| s.kind.is_some()));
    let events = read(&mut c, stream(25, 40, 0, [0.0; 3])).unwrap();
    assert_eq!(prints(&events), [b"stream list overflow\n".to_vec()]);
}

// spec H2-18.12: a stream ended before cl.time is taken for a new one, the first such; one
// ending at cl.time is still alive
#[test]
fn hexen2_streams_reuse_ended_ones() {
    let mut c = connected();
    for n in 0..32 {
        read(&mut c, lasting_stream(25, n, 0, [0.0; 3], 0)).unwrap();
    }
    let events = read(&mut c, stream(28, 40, 0, [0.0; 3])).unwrap();
    assert_eq!(
        prints(&events),
        [b"stream list overflow\n".to_vec()],
        "each ends at this frame's time"
    );
    c.clock.time = 5.0;
    read(&mut c, stream(28, 40, 0, [0.0; 3])).unwrap();
    let streams = h2(&c).streams();
    assert_eq!(streams[0].kind, Some(StreamKind::Lightning));
    assert_eq!(streams[0].entity.number(), 40);
    assert_eq!(streams[1].kind, Some(StreamKind::Chain));
}

// spec H2-18.12: each of the stream types 24 to 32 is its own stream; the attached flag alone
// keeps the offset
#[test]
fn hexen2_reads_each_stream_type() {
    let kinds = [
        (24, StreamKind::LightningSmall),
        (25, StreamKind::Chain),
        (26, StreamKind::Sunstaff1),
        (27, StreamKind::Sunstaff2),
        (28, StreamKind::Lightning),
        (29, StreamKind::ColorBeam),
        (30, StreamKind::IceChunks),
        (31, StreamKind::Gaze),
        (32, StreamKind::Famine),
    ];
    for (te, kind) in kinds {
        let mut c = connected();
        read(&mut c, stream(te, 1, 15, [8.0, 0.0, 0.0])).unwrap();
        let first = h2(&c).streams()[0];
        assert_eq!(first.kind, Some(kind), "{te}");
        assert_eq!(
            (first.tag, first.offset),
            (15, Vec3::ZERO),
            "{te}: not attached"
        );
    }
}

// spec H2-22.9: each slot wears its class's skin, drawn from its own class's texels when the
// game has the class, 4 without the mission pack and 5 with it, else the first's; class 0
// wears none
#[test]
fn hexen2_slots_wear_their_class_skins() {
    use crate::scene::{ClassSkin, Wearing};
    let classes = vec![0, 1, 4, 5, 6];
    let wearing = |pack| {
        let mut h = Hexen2::new(Hexen2Edition::Registered, pack);
        h.classes.clone_from(&classes);
        h.wearing()
    };
    let skin = |class, texels| Some(ClassSkin { class, texels });
    assert_eq!(
        wearing(MissionPack::Absent),
        Wearing::Classes(vec![None, skin(1, 1), skin(4, 4), skin(5, 1), skin(6, 1)])
    );
    assert_eq!(
        wearing(MissionPack::Present),
        Wearing::Classes(vec![None, skin(1, 1), skin(4, 4), skin(5, 5), skin(6, 1)])
    );
}

// spec H2-23.4: an svc_update_inv that sends a count runs SB_InvChanged, whose forced
// Inv_Update sets cl.v.inventory and sends clc_inv_select with the next move, once.
#[test]
fn hexen2_inventory_counts_choose_the_selection() {
    let mut c = connected();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_UPDATE_INV);
            // The second byte of sc1: bit 10, cnt_torch.
            m.write_byte(2);
            m.write_byte(0x04);
            m.write_byte(3);
        }),
    )
    .unwrap();
    assert_eq!(h2(&c).inventory("cnt_torch"), Some(3.0));
    assert_eq!(h2(&c).inventory("inventory"), Some(1.0));
    let mut cmd = qs_sim::UserCmd::default();
    c.select_into(&mut cmd);
    assert_eq!(cmd.inventory, Some(1));
    let mut next = qs_sim::UserCmd::default();
    c.select_into(&mut next);
    assert_eq!(next.inventory, None, "sent once");
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_UPDATE_INV);
            m.write_byte(1);
            m.write_byte(0x01);
            m.write_short(90);
        }),
    )
    .unwrap();
    c.select_into(&mut next);
    assert_eq!(next.inventory, None, "health alone is no inventory change");
}

/// The light `c` measures over a one-face map lit `sample` everywhere, its view model 10 units
/// above the face.
fn measured(c: &mut Client, sample: u8) -> u8 {
    let lighting = samples(&[sample]);
    let map = bsp(&MapSpec::default(), &lighting);
    c.drawn.view_model_origin = Some(Vec3::from(VIEW_MODEL));
    c.measure_light_level(&map, UNSET);
    c.drawn.light_level
}

/// Where [`measured`] places the view model.
const VIEW_MODEL: [f32; 3] = [40.0, 20.0, 10.0];

/// A dynamic light of `radius` at `origin` that lives until 1 second.
fn dlight(origin: [f32; 3], radius: f32) -> DLight {
    DLight {
        origin: Vec3::from(origin),
        radius,
        die: 1.0,
        ..DLight::default()
    }
}

// spec H2-17.8: the light at the view model, at least 24, each live dynamic light's reach
// added and the int sum truncated after each, kept within 0 and 128, is the move's light level
#[test]
fn hexen2_the_move_carries_the_light_at_the_view_model() {
    let mut c = connected();
    assert_eq!(measured(&mut c, 100), 100);
    assert_eq!(measured(&mut c, 10), 24, "always some light on the gun");
    let mut cmd = qs_sim::UserCmd::default();
    c.select_into(&mut cmd);
    assert_eq!(cmd.light_level, 24);

    // A light 10 units away reaches radius - 10; one beyond its radius adds nothing.
    c.lights.slots[0] = dlight([40.0, 20.0, 0.0], 15.5);
    c.lights.slots[1] = dlight([400.0, 20.0, 10.0], 15.5);
    assert_eq!(measured(&mut c, 100), 105);
    // The length is Q_sqrt's: 10.25 for 100, so 11.1 reaches 0.85 and 100.85 is 100, where
    // the exact root's 101.1 would be 101.
    c.lights.slots[0] = dlight([40.0, 20.0, 0.0], 11.1);
    c.lights.slots[1] = DLight::default();
    assert_eq!(measured(&mut c, 100), 100);
    // Each addition is truncated: 100 + 0.6 is 100, twice.
    c.lights.slots[0] = dlight(VIEW_MODEL, 0.6);
    c.lights.slots[1] = dlight(VIEW_MODEL, 0.6);
    assert_eq!(measured(&mut c, 100), 100);
    // A dark light takes away length + radius when that is negative, down to 0.
    c.lights.slots[0] = dlight([40.0, 20.0, 0.0], -50.0);
    c.lights.slots[1] = DLight::default();
    assert_eq!(measured(&mut c, 100), 60);
    c.lights.slots[0] = dlight(VIEW_MODEL, -500.0);
    assert_eq!(measured(&mut c, 100), 0);
    // A bright one stops at 128.
    c.lights.slots[0] = dlight(VIEW_MODEL, 500.0);
    assert_eq!(measured(&mut c, 100), 128);
    // A dead light, die < cl.time, and a light of no radius are skipped.
    c.clock.time = 2.0;
    assert_eq!(measured(&mut c, 100), 100);
    c.clock.time = 0.0;
    c.lights.slots[0] = dlight(VIEW_MODEL, 0.0);
    assert_eq!(measured(&mut c, 100), 100);

    // With no view model the level stays as it was.
    c.drawn.view_model_origin = None;
    let lighting = samples(&[50]);
    c.measure_light_level(&bsp(&MapSpec::default(), &lighting), UNSET);
    assert_eq!(c.drawn.light_level, 100);
}

// spec H2-17.8: Quake's client sends no light level
#[test]
fn quake_measures_no_light_level() {
    let mut c = Client::new(MissionPacks::Standard);
    assert_eq!(measured(&mut c, 100), 0);
    let mut cmd = qs_sim::UserCmd::default();
    c.select_into(&mut cmd);
    assert_eq!(cmd.light_level, 0);
}

/// A connected client whose `strings.txt` holds `lines` lines, each `line`.
fn with_strings(lines: usize, line: &[u8]) -> Client {
    let mut c = connected();
    c.hexen2_state_mut().unwrap().set_bar_texts(BarTexts {
        strings: vec![line.to_vec(); lines],
        ..BarTexts::default()
    });
    c
}

fn intermission(n: i32) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_INTERMISSION);
        m.write_byte(n);
    })
}

// spec H2-24.5: an intermission draws its picture over the screen, then its story, white
// and at the top for the finale's first screen, and once that has lasted its 15 seconds the
// next screen, 7, follows from the frame it lasted in.
#[test]
fn hexen2_intermission_draws_its_screen_and_chains_the_next() {
    let mut c = with_strings(600, b"ab");
    read(&mut c, intermission(6)).unwrap();
    let hud = c.hud([320, 200], KeyDest::Game);
    assert!(hud.bar.is_empty());
    assert_eq!(
        hud.overlay.first().map(|p| &p.item),
        Some(&HudItem::Backdrop {
            path: "gfx/end-1.lmp".to_owned()
        })
    );
    assert_eq!(hud.overlay.len(), 1, "the story waits 2.5 seconds");
    c.clock.time = c.level.completed_time + 3.0;
    let hud = c.hud([320, 200], KeyDest::Game);
    assert!(hud.overlay.contains(&Placed {
        anchor: Anchor::Centered,
        item: HudItem::Char {
            x: 152,
            y: 96,
            ch: b'a'
        },
    }));
    assert_eq!(c.level.intermission, 6);
    c.clock.time = c.level.completed_time + 18.0;
    assert!(c.hud([320, 200], KeyDest::Game).bar.is_empty());
    assert_eq!(c.level.intermission, 7);
    assert_eq!(c.level.completed_time, c.clock.time);
    assert_eq!(h2(&c).intermission().unwrap().pic, "gfx/end-2.lmp");
}

// spec H2-27.6: intermission 12's story counts the host's clock, `realtime -
// cl.completed_time`, not the client's, which stands with no server
#[test]
fn the_menus_intermission_story_counts_realtime() {
    let story = |c: &mut Client| {
        c.hud([320, 200], KeyDest::Game)
            .overlay
            .iter()
            .filter(|p| matches!(p.item, HudItem::HighChar { .. }))
            .count()
    };
    let mut c = with_strings(600, b"abcdefghij");
    c.set_realtime(100.0);
    assert!(c.start_menu_intermission());
    assert_eq!(story(&mut c), 0, "no time has passed");
    c.clock.time = c.level.completed_time + 30.0;
    assert_eq!(story(&mut c), 0, "the client's clock is not read");
    c.set_realtime(100.25);
    assert_eq!(story(&mut c), 5, "20 characters a second");
}

// spec H2-24.5: an intermission whose message is past `strings.txt`'s lines is the
// `Host_Error` the next frame returns.
#[test]
fn hexen2_intermission_past_the_strings_is_an_error() {
    let mut c = with_strings(10, b"ab");
    read(&mut c, intermission(1)).unwrap();
    assert!(c.hud([320, 200], KeyDest::Game).bar.is_empty());
    assert_eq!(
        read(&mut c, Vec::new()),
        Err(ParseError::IntermissionString {
            index: 395,
            count: 10
        })
    );
}

// spec H2-24.4: `+infoplaque` shows the objectives only while the keys go to the game, and
// `-infoplaque` hides them wherever the keys go.
#[test]
fn hexen2_objectives_follow_the_keys() {
    let mut c = connected();
    c.bar_command(BarCommand::ShowObjectives, KeyDest::Console);
    assert_eq!(h2(&c).bar().objectives(), Showing::Hidden);
    c.bar_command(BarCommand::ShowObjectives, KeyDest::Game);
    assert_eq!(h2(&c).bar().objectives(), Showing::Shown);
    c.bar_command(BarCommand::HideObjectives, KeyDest::Menu);
    assert_eq!(h2(&c).bar().objectives(), Showing::Hidden);
}

// spec H2-24.6: while the intro plays its prints are read and dropped, its centre print is a
// plaque at the bottom, and a new serverinfo keeps it playing
#[test]
fn hexen2_intro_drops_prints_and_plaques_the_centre_print() {
    let mut c = connected();
    c.hexen2_state_mut().unwrap().set_intro(Intro::Playing);
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_PRINT);
            m.write_string(b"hidden\n");
            m.write_byte(SVC_CENTERPRINT);
            m.write_string(b"hi");
        }),
    )
    .unwrap();
    assert!(prints(&events).is_empty());
    let hud = c.hud([320, 200], KeyDest::Game);
    assert_eq!(
        hud.center,
        Hexen2Screen { screen: [320, 200] }.bottom_plaque(b"hi")
    );
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    assert_eq!(h2(&c).intro(), Intro::Playing);
    c.hexen2_state_mut().unwrap().set_intro(Intro::Absent);
    let events = read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_PRINT);
            m.write_string(b"shown\n");
        }),
    )
    .unwrap();
    assert_eq!(prints(&events), [b"shown\n".to_vec()]);
}

// spec H2-18.1: a recorded frame and a demo's frame read Hexen II's messages as a live frame
// does
#[test]
fn hexen2_recorded_and_demo_frames_read_protocol_19() {
    use crate::client::{Demo, DemoPace, DemoRecorder};
    let mut recorded = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let mut recorder = DemoRecorder::new();
    recorded
        .frame_recorded(
            FRAME,
            &[serverinfo(19, 1, 0, None)],
            &mut recorder,
            &mut AnyModel,
            &mut NoRand,
        )
        .unwrap();
    assert_eq!(recorded.level.name, b"Blackmarsh");
    let message = serverinfo(19, 1, 0, None);
    let mut bytes = b"-1\n".to_vec();
    bytes.extend_from_slice(&i32::try_from(message.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&[0; 12]);
    bytes.extend_from_slice(&message);
    // A message of no length ends the demo.
    bytes.extend_from_slice(&[0; 16]);
    let mut demo = Demo::open(bytes).unwrap();
    let mut playing = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    playing
        .demo_frame(
            FRAME,
            &mut demo,
            DemoPace::Timed,
            &mut AnyModel,
            &mut NoRand,
        )
        .unwrap();
    assert_eq!(playing.level.name, b"Blackmarsh");
}

/// `svc_update_inv` with the first byte of sc1 `low` and its fourth `high`, each field's value
/// written by `fields` in their order: bit 0 `health` a short; bits 27 to 29 `movetype` and
/// `cameramode` bytes and `hasted` a float.
fn inventory(low: u8, high: u8, fields: impl FnOnce(&mut Message)) -> Vec<u8> {
    one(|m| {
        m.write_byte(SVC_UPDATE_INV);
        m.write_byte(i32::from(u8::from(low != 0) | (u8::from(high != 0) << 3)));
        if low != 0 {
            m.write_byte(i32::from(low));
        }
        if high != 0 {
            m.write_byte(i32::from(high));
        }
        fields(m);
    })
}

/// `health` alone.
fn health(value: i32) -> Vec<u8> {
    inventory(1, 0, |m| m.write_short(value))
}

/// The scene's view roll and weapon model.
fn view_roll_and_weapon(c: &mut Client) -> (f32, ModelIndex) {
    let scene = c.scene();
    (scene.view.angles[2], scene.view.weapon.model)
}

// spec H2-25.1: the view is a dead player's by svc_update_inv's health, not STAT_HEALTH
// spec H2-25.2: the weapon is hidden when dead, and shown while invisible
#[test]
fn hexen2_health_decides_the_dead_view() {
    let mut c = connected();
    c.player.stats[stat::WEAPON] = 1;
    c.player.stats[stat::HEALTH] = 0;
    read(&mut c, health(100)).unwrap();
    assert_eq!(view_roll_and_weapon(&mut c), (0.0, ModelIndex::new(1)));
    c.player.items = IT_INVISIBILITY;
    assert_eq!(
        view_roll_and_weapon(&mut c).1,
        ModelIndex::new(1),
        "invisible"
    );
    read(&mut c, health(0)).unwrap();
    c.player.stats[stat::HEALTH] = 100;
    c.drawn.view_model_origin = None;
    assert_eq!(view_roll_and_weapon(&mut c), (80.0, ModelIndex::NONE));
    // spec H2-17.8: the light is measured at the view model a dead player does not see
    assert!(
        c.drawn.view_model_origin.is_some(),
        "lit before it is hidden"
    );
}

// spec H2-25.4: the roll drifts toward the ideal roll on the player's own camera, and not on
// a remote one or through walls
#[test]
fn hexen2_the_roll_drifts_but_for_a_camera_or_noclip() {
    let rolled = |high: u8, fields: fn(&mut Message)| {
        let mut c = connected();
        read(&mut c, health(100)).unwrap();
        if high != 0 {
            read(&mut c, inventory(0, high, fields)).unwrap();
        }
        let mut idealroll = one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            // SU_IDEALROLL's char.
            m.write_short(1 << 8);
            m.write_byte(20);
        });
        idealroll.extend(health(100));
        read(&mut c, idealroll).unwrap();
        for _ in 0..3 {
            let _frame = c.scene();
        }
        c.player.viewangles[2]
    };
    assert!(rolled(0, |_| {}) > 0.0, "drifts");
    // Bit 28, cameramode, an entity byte.
    assert_eq!(rolled(0x10, |m| m.write_byte(7)), 0.0, "a remote camera");
    // Bit 27, movetype MOVETYPE_NOCLIP.
    assert_eq!(rolled(0x08, |m| m.write_byte(8)), 0.0, "noclip");
}

// spec H2-25.4: the pitch drifts on the player's own camera, not a remote one, and the roll
// does not drift while a demo plays; neither drifts in an intermission
#[test]
fn hexen2_the_drifts_hold_for_a_camera_a_demo_and_an_intermission() {
    let drifted = |camera: Option<i32>, set: fn(&mut Client)| {
        let mut c = connected();
        read(&mut c, health(100)).unwrap();
        if let Some(entity) = camera {
            // Bit 28, cameramode, an entity byte.
            read(&mut c, inventory(0, 0x10, |m| m.write_byte(entity))).unwrap();
        }
        let mut idealroll = one(|m| {
            m.write_byte(SVC_CLIENTDATA);
            // SU_IDEALROLL's char.
            m.write_short(1 << 8);
            m.write_byte(20);
        });
        idealroll.extend(health(100));
        read(&mut c, idealroll).unwrap();
        c.player.onground = Footing::OnGround;
        c.player.idealpitch = 20.0;
        set(&mut c);
        for _ in 0..3 {
            let _frame = c.scene();
        }
        (c.player.viewangles[0], c.player.viewangles[2])
    };
    let (pitch, roll) = drifted(None, |_| {});
    assert!(pitch > 0.0 && roll > 0.0, "both drift: {pitch} {roll}");
    assert_eq!(
        drifted(Some(0), |_| {}).0,
        pitch,
        "cameramode 0 is the player's own"
    );
    assert_eq!(drifted(Some(7), |_| {}), (0.0, 0.0), "a remote camera");
    let demo = drifted(None, |c| {
        c.playback = Some(Playback {
            mviewangles: [[0.0; 3]; 2],
            pace: DemoPace::Timed,
            hold: DemoHold::Running,
        });
    });
    assert_eq!(demo.1, 0.0, "no roll drift while a demo plays");
    assert_eq!(
        drifted(None, |c| c.level.intermission = 1),
        (0.0, 0.0),
        "an intermission"
    );
}

// spec VIEW-3.9: while paused the previous view stands, and the view moves again once the
// game runs
#[test]
fn hexen2_a_paused_view_stands() {
    let mut c = connected();
    read(&mut c, health(100)).unwrap();
    let before = c.scene().view;
    c.level.paused = true;
    let viewentity = c.level.viewentity;
    c.entities[viewentity].origin = Vec3::new(64.0, 0.0, 0.0);
    assert_eq!(c.scene().view, before, "paused");
    c.level.paused = false;
    assert_eq!(
        c.scene().view.origin[Axis::X],
        64.0 + 1.0 / 32.0,
        "running, nudged off the plane"
    );
}

// spec H2-25.12: the server's df and wf flash the view black and white
#[test]
fn hexen2_df_and_wf_flash_the_view() {
    let mut c = connected();
    let stuffed = |line: &[u8]| {
        one(|m| {
            m.write_byte(SVC_STUFFTEXT);
            m.write_string(line);
        })
    };
    let events = read(&mut c, stuffed(b"df\n")).unwrap();
    assert!(
        !events.iter().any(|e| matches!(e, Event::StuffText(_))),
        "run by the client, not handed on"
    );
    // 255, less the frame's fade of 100 a second, truncated.
    let faded = 244.0 / 255.0;
    assert_eq!(c.blend(), [0.0, 0.0, 0.0, faded]);
    read(&mut c, stuffed(b"wf\n")).unwrap();
    assert_eq!(c.blend(), [1.0, 1.0, 1.0, faded]);
}

// spec H2-25.14: no crosshair while a demo plays
#[test]
fn hexen2_no_crosshair_in_a_demo() {
    let mut c = connected();
    read(&mut c, health(100)).unwrap();
    let mut settings = c.settings.view;
    settings.crosshair.crosshair = 1.0;
    let _bounded = c.set_view_settings(settings);
    let shown = c.hud([640, 480], KeyDest::Game).crosshair;
    assert_eq!(shown, Some((settings.crosshair, Dialect::Hexen2)));
    c.playback = Some(Playback {
        mviewangles: [[0.0; 3]; 2],
        pace: DemoPace::Timed,
        hold: DemoHold::Running,
    });
    assert_eq!(c.hud([640, 480], KeyDest::Game).crosshair, None);
}

// spec H2-25.8: Hexen II draws no second view for lcd_x
#[test]
fn hexen2_has_no_second_view() {
    let mut c = connected();
    read(&mut c, health(100)).unwrap();
    let mut settings = c.settings.view;
    settings.lcd.x = 4.0;
    let _bounded = c.set_view_settings(settings);
    assert_eq!(c.scene().stereo, None);
}

// spec H2-25.9: the weapon's light style is the player's power mode or none, whatever the
// view flags set
#[test]
fn hexen2_the_weapon_takes_the_power_mode() {
    let mut c = connected();
    read(&mut c, baseline(1, 1, [0, 0, 0], [0.0; 3])).unwrap();
    read(
        &mut c,
        one(|m| {
            m.write_byte(SVC_SET_VIEW_FLAGS);
            m.write_byte(128 | 7);
        }),
    )
    .unwrap();
    c.level.viewentity = 1;
    let drawn = |c: &mut Client| c.scene().weapon_looks.unwrap().drawflags;
    assert_eq!(drawn(&mut c), 128, "no style");
    // U_SKIN's draw flags: MLS_POWERMODE on the player.
    read(
        &mut c,
        update(1 << 16, 1, |m| {
            m.write_byte(0);
            m.write_byte(2);
        }),
    )
    .unwrap();
    assert_eq!(drawn(&mut c), 128 | 2);
}

// spec FTEBI-30.9: a stream that runs keeps its model, whose place the server gives another
#[test]
fn a_running_stream_follows_its_model() {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent).on_fteqw_server();
    read(&mut c, serverinfo(19, 2, 0, None)).unwrap();
    read(&mut c, stream(29, 2, 2, [0.0; 3])).unwrap();
    let held = |c: &Client| h2(c).streams()[0].models[0];
    let before = held(&c);
    assert_eq!(c.model_name(before), Some("models/stclrbm.mdl"));
    let late = one(|m| {
        m.write_byte(77);
        m.write_short(i32::try_from(before.get()).unwrap());
        m.write_string(b"models/late.mdl");
    });
    read(&mut c, late).unwrap();
    assert_eq!(c.model_name(before), Some("models/late.mdl"));
    assert_eq!(c.model_name(held(&c)), Some("models/stclrbm.mdl"));
}
