// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTEQW's server tells its clients of the entities (FTENET-2 to FTENET-4), and of their
//! players (FTENET-5, FTENET-6).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a message that is not there fails its test"
)]

use std::collections::BTreeMap;

use qc_builtins::fte::extensions::Logic;
use qc_edict::EdictNumber;
use qc_progs::{Progs, ReadOptions};
use qc_types::Slot;

use super::ToldEntities;
use crate::clients::ClientId;
use crate::fixtures::MapSpec;
use crate::fteqw::deltas::SentEntities;
use crate::fteqw::sent::{GROWS_FROM_ORIGIN, SentEntity, SolidSize};
use crate::fteqw::stats::ToldStats;
use crate::reading::Reader;
use crate::server::ServerCall;
use crate::world::tests::Running;
use crate::world::tests::engine::two_rooms;
use crate::world::tests::fte_messages::Told;
use crate::world::tests::hexen2::{hexen2_ledge, hexen2_with};
use crate::world::tests::{entity, ledge};
use crate::{EngineProfile, LoadOptions, UserCmd};

const TIC: f64 = 0.05;
const BOTH: [bool; 2] = [true; 2];
const NEITHER: [bool; 2] = [false; 2];
const FIRST: [bool; 2] = [true, false];
const SECOND: [bool; 2] = [false, true];

/// The fields of FTE's that the programs here use, and the entity that they are about.
const FIELDS: &str = "entity thing;\n\
    void(entity e, string key, string value) forceinfokey = #0;\n\
    string(entity e, string key) infokey = #80;\n\
    .entity clientcamera, view2, nodrawtoclient, drawonlytoclient, viewmodelforclient, tag_entity;\n\
    .float dimension_seen, dimension_ghost, dimension_ghost_alpha, pflags, pvsflags, modelflags;\n\
    .float scale, alpha, abslight, glow_size, light_lev, clientcolors, items2, Version;\n\
    .float SendFlags;\n\
    .vector colormod, color, gravitydir;\n\
    .float(entity viewer, vector flags) SendEntity;\n\
    .float() customizeentityforclient;\n\
    float() is_first = { return other == first; };\n\
    void(entity e, vector flags, optional entity to) setsendneeded = #0;\n\
    void(float number, float kind, .__variant field) clientstat = #232;\n\
    void(float number, float kind, string name) globalstat = #233;\n\
    void(float number, float kind, __variant *place) pointerstat = #0;\n\
    void() worldspawn = { precache_model(\"progs/gib1.mdl\"); };\n";

/// The number of the thing, after the two players.
const THING: usize = 3;

/// A game of two players and a thing at their side, which the program changes in `calls`.
fn game(map: &MapSpec, calls: &str, settings: &[(&str, &str)]) -> Told {
    game_with(map, calls, FIELDS, settings)
}

/// [`game`], the rest of the program `more`.
fn game_with(map: &MapSpec, calls: &str, more: &str, settings: &[(&str, &str)]) -> Told {
    let calls = format!(
        "first.movetype = second.movetype = 0; first.dimension_see = second.dimension_see = 1; \
         setorigin(first, '-100 0 0'); setorigin(second, '100 0 0'); \
         first.modelindex = second.modelindex = 2; \
         first.model = second.model = \"progs/player.mdl\"; \
         thing = spawn(); thing.dimension_seen = 1; thing.modelindex = 2; \
         thing.model = \"progs/player.mdl\"; setorigin(thing, '-100 0 50'); {calls}"
    );
    let mut told = Told::on(map, &calls, more, settings);
    told.go();
    told
}

/// Does `body` on the server of `told`.
fn on_server<T>(told: &mut Told, body: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> T) -> T {
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    told.run.world.with_call(&progs, body)
}

fn player(n: usize) -> ClientId {
    ClientId::new(n).unwrap()
}

/// What each player is told of the entities when nothing is known to them yet.
fn shown(told: &mut Told) -> [BTreeMap<EdictNumber, SentEntity>; 2] {
    on_server(told, |call| {
        call.start_snapshots();
        [0, 1].map(|n| {
            call.viewing(player(n)).entities = ToldEntities::default();
            let bytes = call.entities_message(player(n)).unwrap();
            let protocol = call.server.messages.protocol;
            let mut reader = Reader::new(&bytes).with_protocol(protocol);
            assert_eq!(reader.byte(), 86);
            let mut known = SentEntities::default();
            known.read(&mut reader).unwrap();
            known.entities
        })
    })
}

/// The entity `n` as each player is told of it.
fn sent(told: &mut Told, n: usize) -> [Option<SentEntity>; 2] {
    shown(told).map(|mut known| known.remove(&EdictNumber::new(n)))
}

/// Which players are told of the thing that `calls` change, in a map of two rooms that each see
/// themselves alone. The first player and the thing are in one, and the second is in the other.
fn sees_with(calls: &str, settings: &[(&str, &str)]) -> [bool; 2] {
    let mut told = game(&two_rooms([1, 2]), calls, settings);
    sent(&mut told, THING).map(|thing| thing.is_some())
}

fn sees(calls: &str) -> [bool; 2] {
    sees_with(calls, &[])
}

/// The thing that `calls` change, as each player is told of it.
fn thing(calls: &str) -> [SentEntity; 2] {
    let mut told = game(&ledge(), calls, &[("sv_nopvs", "1")]);
    sent(&mut told, THING).map(Option::unwrap)
}

// spec FTENET-2.1: every entity in use that passes the checks is told of, and no other is
// spec FTENET-1.8: one message has everything
#[test]
fn a_client_is_told_of_every_entity_in_use() {
    let calls = "for (float i = 0; i < 400; i++) { entity e = spawn(); e.modelindex = 2; \
                 e.model = \"progs/player.mdl\"; e.dimension_seen = 1; e.frame = 9; \
                 setorigin(e, '-100 0 50'); if (i == 7) remove(e); }";
    let mut told = game(&ledge(), calls, &[]);
    for known in shown(&mut told) {
        assert_eq!(known.values().filter(|sent| sent.frame == 9).count(), 399);
        assert!(!known.contains_key(&EdictNumber::WORLD));
    }
}

// spec FTENET-2.2: a client sees with its own eyes and those that the program gives it
#[test]
fn a_client_sees_with_each_of_its_eyes() {
    assert_eq!(sees(""), FIRST);
    assert_eq!(sees_with("", &[("sv_nopvs", "1")]), BOTH);
    assert_eq!(sees("second.view2 = first;"), BOTH);
    assert_eq!(sees("second.clientcamera = first;"), BOTH);
    // The first player's eyes have gone to the other room.
    assert_eq!(sees("first.clientcamera = second;"), NEITHER);
    assert_eq!(sees("second.view2 = thing;"), BOTH);
}

// spec FTENET-2.3: a program hides an entity from a client
#[test]
fn a_program_hides_an_entity_from_a_client() {
    let all = [("sv_nopvs", "1")];
    for (calls, seen) in [
        ("thing.nodrawtoclient = first;", SECOND),
        ("thing.drawonlytoclient = first;", FIRST),
        ("thing.customizeentityforclient = is_first;", FIRST),
        ("thing.dimension_seen = 2;", NEITHER),
        ("thing.dimension_seen = 2; thing.dimension_ghost = 1;", BOTH),
        (
            "thing.dimension_seen = 2; second.dimension_see = 3;",
            SECOND,
        ),
        ("thing.viewmodelforclient = second;", SECOND),
    ] {
        assert_eq!(sees_with(calls, &all), seen, "{calls}");
    }
    assert_eq!(sees("thing.viewmodelforclient = second;"), SECOND);
}

// spec FTENET-2.4: a muzzle flash is taken from the entity, and every client is told of it
#[test]
fn a_flash_is_for_one_frame() {
    let mut told = game(&ledge(), "", &[]);
    told.run.world.set_float_field(THING, "effects", 2.0 + 8.0);
    let flashes = sent(&mut told, THING).map(|thing| thing.unwrap().effects);
    assert_eq!(flashes, [2 + 8; 2]);
    assert_eq!(told.run.world.float(THING, "effects"), 8.0);
    let later = sent(&mut told, THING).map(|thing| thing.unwrap().effects);
    assert_eq!(later, [8; 2]);
}

// spec FTENET-2.5: an entity with no model is told of for its light or its volume
#[test]
fn an_entity_with_no_model_is_told_of_for_what_it_does() {
    assert_eq!(sees("thing.modelindex = 0;"), NEITHER);
    assert_eq!(sees("thing.modelindex = 0; thing.pflags = 128;"), FIRST);
    assert_eq!(sees("thing.modelindex = 0; thing.skin = -1;"), FIRST);
}

// spec FTENET-2.6: what an entity's fields say of how far it is told of
#[test]
fn an_entity_says_how_far_it_is_told_of() {
    assert_eq!(sees("thing.effects = 8192;"), BOTH);
    assert_eq!(sees("thing.pvsflags = 1;"), FIRST);
    assert_eq!(sees("thing.pvsflags = 3;"), BOTH);
    assert_eq!(sees("thing.tag_entity = second;"), SECOND);
    let held = "entity hand = spawn(); setorigin(hand, '100 0 0'); thing.tag_entity = hand;";
    assert_eq!(sees(held), SECOND);
}

// spec FTENET-2.7: a server that is asked to leaves out what is behind a wall
#[test]
fn a_wall_hides_an_entity_when_the_server_looks() {
    // The thing is in the pit, where only the second player can look.
    let seen = |calls: &str, settings: &[(&str, &str)]| {
        let calls = format!(
            "first.view_ofs = second.view_ofs = '0 0 22'; setorigin(second, '130 0 10'); \
             setsize(thing, '-1 -1 -1', '1 1 1'); setorigin(thing, '110 0 -20'); {calls}"
        );
        let mut told = game(&ledge(), &calls, settings);
        sent(&mut told, THING).map(|thing| thing.is_some())
    };
    let culls = [("sv_cullentities_trace", "1")];
    assert_eq!(seen("", &[]), BOTH);
    assert_eq!(seen("", &culls), SECOND);
    assert_eq!(seen("thing.effects = 8;", &culls), BOTH);
    assert_eq!(seen("thing.pvsflags = 3;", &culls), BOTH);
    // This one is for the players alone.
    let players = [("sv_cullplayers_trace", "1")];
    assert_eq!(seen("", &players), BOTH);
    let calls = "setsize(second, '-1 -1 -1', '1 1 1'); setorigin(second, '110 0 -20');";
    let mut told = game(&ledge(), calls, &players);
    assert_eq!(sent(&mut told, 2).map(|other| other.is_some()), SECOND);
}

// spec FTENET-2.8: a client that wants no gibs is not told of them
#[test]
fn a_client_may_do_without_gibs() {
    let gib = "forceinfokey(first, \"nogib\", \"1\"); setorigin(second, '-100 0 0'); \
               thing.modelindex = 3; thing.model = \"progs/gib1.mdl\";";
    assert_eq!(sees(gib), SECOND);
    let other = "forceinfokey(first, \"nogib\", \"1\");";
    assert_eq!(sees(other), FIRST);
}

// spec FTENET-3.1: some fields are sent as small whole numbers
#[test]
fn fields_are_sent_as_whole_numbers() {
    let [plain, _] = thing("");
    assert_eq!((plain.scale, plain.opacity, plain.tint), (16, 255, [32; 3]));
    let [seen, _] = thing(
        "thing.scale = 2; thing.alpha = 0.5; thing.colormod = '2 1 0'; \
         thing.glow_size = 8; thing.color = '1 0 0.5'; thing.light_lev = 200; thing.frame = 4; \
         thing.angles = '0 90 0';",
    );
    assert_eq!((seen.scale, seen.opacity), (32, 127));
    assert_eq!((seen.tint, seen.glow_size), ([64, 32, 0], 2));
    assert_eq!((seen.light, seen.frame), ([1024, 0, 512, 200], 4));
    assert_eq!(seen.angles, [0.0, 90.0, 0.0]);
    let own_light = |draw_flags: u8| {
        let calls = format!("thing.abslight = 0.5; thing.drawflags = {draw_flags};");
        let more = format!("{FIELDS}.float drawflags;\n");
        let mut told = game_with(&ledge(), &calls, &more, &[]);
        sent(&mut told, THING)[0].as_ref().unwrap().own_light
    };
    assert_eq!([5, 6, 7].map(own_light), [0, 127, 127]);
    let [huge, _] = thing("thing.scale = 100; thing.alpha = 5;");
    assert_eq!((huge.scale, huge.opacity), (255, 254));
}

// spec FTENET-3.2: a player is sent as it moves, with what its last command asked for to others
#[test]
fn a_player_is_sent_as_it_moves() {
    let settings = [("sv_nqplayerphysics", "0"), ("sv_nopvs", "1")];
    let mut told = game(
        &ledge(),
        "first.movetype = 3; setorigin(first, '-100 0 24');",
        &settings,
    );
    let ahead = UserCmd {
        forward: 100.0,
        buttons: 2,
        ..UserCmd::default()
    };
    told.run.world.set_command(ClientId::FIRST, ahead);
    told.run.frames(1, TIC).unwrap();
    let [own, others] = sent(&mut told, 1).map(Option::unwrap);
    assert_eq!((own.movement, others.movement), ([0; 3], [100, 0, 0]));
    for sent in [own, others] {
        assert_eq!(sent.movetype & 0x4f, 0x43);
        assert_ne!(sent.velocity, [0; 3]);
    }
    let [_, still] = sent(&mut told, 2).map(Option::unwrap);
    assert_eq!((still.movetype, still.velocity), (0, [0; 3]));
}

// spec FTENET-3.3: how solid an entity is to the moves of a client's player
#[test]
fn an_entity_is_as_solid_as_a_client_has_to_know() {
    let solid = |calls: &str| {
        let calls = format!("setsize(thing, '-16 -16 -24', '16 16 32'); {calls}");
        thing(&calls).map(|sent| sent.solid)
    };
    let size = solid("thing.solid = 2;");
    assert!(size[0] != SolidSize::NOT && size[0] != SolidSize::MODEL);
    assert_eq!(size, solid("thing.solid = 3;"));
    assert_eq!(
        solid("thing.solid = 2; thing.owner = first;"),
        [SolidSize::NOT, size[1]]
    );
    assert_eq!(solid("thing.solid = 4;"), [SolidSize::MODEL; 2]);
    assert_eq!(solid("thing.solid = 1;"), [SolidSize::NOT; 2]);
    assert_eq!(
        solid("thing.solid = 2; thing.skin = -1;"),
        [SolidSize::MODEL; 2]
    );
    assert_eq!(
        solid("thing.solid = 1; thing.modelindex = 0; thing.skin = -1;"),
        size
    );
}

// spec FTENET-3.4: the model's flags go with the effects, and a re-release's lights are others
#[test]
fn the_effects_have_the_flags_of_the_model() {
    let [sent, _] = thing("thing.effects = 8; thing.modelflags = 3;");
    assert_eq!(sent.effects, 8 | 3 << 24);
    let mut told = game(&ledge(), "thing.effects = 16 + 32 + 64;", &[]);
    on_server(&mut told, |call| {
        call.server.builtins.engine_mut().fte.logic = Logic::Rerelease;
    });
    let [sent, _] = sent_effects(&mut told);
    assert_eq!(sent, 64 | 128);
}

fn sent_effects(told: &mut Told) -> [u32; 2] {
    sent(told, THING).map(|thing| thing.unwrap().effects)
}

// spec FTENET-3.5: a program with no `drawflags` has scaled models grow from their origins
#[test]
fn a_scaled_model_grows_from_its_origin() {
    assert_eq!(thing("")[0].draw_flags, GROWS_FROM_ORIGIN);
}

// spec FTENET-3.6: what only a ghost of is seen is thinner
#[test]
fn a_ghost_is_thinner() {
    let ghost = "thing.dimension_ghost = 2; second.dimension_see = 2;";
    assert_eq!(thing(ghost).map(|sent| sent.opacity), [255, 127]);
    let faint = format!("{ghost} thing.dimension_ghost_alpha = 0.25; thing.alpha = 0.8;");
    assert_eq!(thing(&faint).map(|sent| sent.opacity), [203, 50]);
    // One that sees the thing itself too sees no ghost.
    let both = "thing.dimension_ghost = 2; second.dimension_see = 3;";
    assert_eq!(thing(both).map(|sent| sent.opacity), [255, 255]);
}

// spec FTENET-3.8: a static entity is told to each client once, and is free on the server
#[test]
fn a_static_entity_is_told_once() {
    let mut told = game(&ledge(), "thing.frame = 9; makestatic(thing);", &[]);
    assert!(
        shown(&mut told)
            .iter()
            .all(|known| !known.contains_key(&EdictNumber::new(THING)))
    );
    on_server(&mut told, |call| {
        assert_eq!([0, 1].map(|n| call.viewing(player(n)).statics), [1, 1]);
        // As for one that comes in later.
        call.viewing(player(1)).statics = 0;
    });
    told.sent();
    told.run.frames(1, TIC).unwrap();
    let has_static = told.sent().map(|bytes| {
        let protocol = on_server(&mut told, |call| call.server.messages.protocol);
        (0..bytes.len()).any(|at| {
            let mut reader = Reader::new(&bytes[at..]).with_protocol(protocol);
            reader.byte() == 21 && reader.whole_entity().is_ok_and(|sent| sent.frame == 9)
        })
    });
    assert_eq!(has_static, SECOND);
}

// spec FTENET-3.9: the way that an entity falls is a pitch and a yaw, 0 and 0 for down
#[test]
fn the_way_down_is_sent_as_two_angles() {
    let way = |way: &str| thing(&format!("thing.gravitydir = '{way}';"))[0].gravity;
    assert_eq!(way("0 0 -1"), [0, 0]);
    assert_eq!(way("0 1 0"), [64, 64]);
    assert_eq!(way("0 0 1")[0], 128);
}

/// A `SendEntity` that writes the flags of its call. A thing with frags is not for the player.
const TELLS: &str = "float(entity viewer, vector flags) tells = { WriteByte(5, flags_x); \
    WriteByte(5, flags_y); WriteByte(5, flags_z); return !self.frags; };\n";

/// A thing that tells of itself, which `calls` change, and a first player whose program has
/// started.
fn telling(calls: &str, settings: &[(&str, &str)]) -> Told {
    let calls = format!(
        "if (thing) {{ {calls} return 1; }} thing = spawn(); thing.SendEntity = tells; \
         setorigin(thing, '0 0 50'); first.dimension_see = second.dimension_see = 1; \
         thing.dimension_seen = 1;"
    );
    let more = format!("{FIELDS}{TELLS}");
    let mut told = Told::on(&ledge(), &calls, &more, settings);
    told.go();
    told.run.world.client_command(ClientId::FIRST, "enablecsqc");
    told.run.frames(1, TIC).unwrap();
    told
}

/// Changes the field `name` of the thing.
fn set(told: &mut Told, name: &'static str, value: f32) {
    on_server(told, |call| call.set_extra(THING, name, value));
}

/// The message to each player's own program of a frame in which it is told of `seen`.
fn programs(told: &mut Told, seen: &[usize]) -> [Vec<u8>; 2] {
    on_server(told, |call| {
        call.start_snapshots();
        let bytes = [0, 1].map(|n| call.program_entities_message(player(n), seen).unwrap());
        call.clear_send_flags();
        bytes
    })
}

/// The part of the first player's message of a frame that is about the thing.
fn told_of(told: &mut Told) -> Vec<u8> {
    let [first, _] = programs(told, &[THING]);
    first
}

const NOTHING: [u8; 0] = [];

// spec FTENET-4.1: only a client whose program has started is told by the server's program
// spec FTENET-4.3: the message has the entity's number and what was written, and ends with 0
// spec FTENET-4.4: the first time all the flags are given
#[test]
fn a_program_tells_a_program() {
    let mut told = telling("", &[]);
    // The frame has told the first player, whose program now starts again.
    assert_eq!(programs(&mut told, &[THING]), [NOTHING; 2]);
    told.run.world.client_command(ClientId::FIRST, "enablecsqc");
    told.sent();
    told.run.frames(1, TIC).unwrap();
    let whole: &[u8] = &[76, 3, 0, 255, 255, 255, 0, 0];
    let has = told
        .sent()
        .map(|bytes| bytes.windows(whole.len()).any(|part| part == whole));
    assert_eq!(has, FIRST);
    // The client does not see the entity any more.
    assert_eq!(programs(&mut told, &[]), [vec![76, 3, 0x80, 0, 0], vec![]]);
    assert_eq!(programs(&mut told, &[]), [NOTHING; 2]);
    told.run
        .world
        .client_command(ClientId::FIRST, "disablecsqc");
    told.run.frames(1, TIC).unwrap();
    assert_eq!(programs(&mut told, &[THING]), [NOTHING; 2]);
}

// spec FTENET-4.2: the entity is told again for its `SendFlags`, which are then 0, and whole for
// another `Version`
#[test]
fn an_entity_is_told_again_when_the_program_says_so() {
    let mut told = telling("", &[]);
    set(&mut told, "SendFlags", 5.0);
    assert_eq!(told_of(&mut told), [76, 3, 0, 5, 0, 0, 0, 0]);
    assert_eq!(told_of(&mut told), NOTHING);
    // Another version is seen at the end of a frame that has flags, and is told in the next.
    set(&mut told, "SendFlags", 1.0);
    set(&mut told, "Version", 3.0);
    assert_eq!(told_of(&mut told), [76, 3, 0, 1, 0, 0, 0, 0]);
    assert_eq!(told_of(&mut told), [76, 3, 0, 255, 255, 255, 0, 0]);
    assert_eq!(told_of(&mut told), NOTHING);
}

// spec FTENET-4.3: for a developer the message has the length of each part, and an entity stays
// when it says so
#[test]
fn a_developer_is_told_the_length_of_a_part() {
    let mut told = telling("thing.pvsflags = 128;", &[("sv_csqcdebug", "1")]);
    set(&mut told, "SendFlags", 5.0);
    assert_eq!(told_of(&mut told), [92, 3, 0, 3, 0, 5, 0, 0, 0, 0]);
    told.go();
    assert_eq!(programs(&mut told, &[]), [NOTHING; 2]);
}

// spec FTENET-4.4: a client loses an entity whose `SendEntity` returns 0, and never gets a new one
#[test]
fn an_entity_may_refuse_a_client() {
    let mut told = telling("", &[]);
    told.run.world.set_float_field(THING, "frags", 1.0);
    set(&mut told, "SendFlags", 5.0);
    assert_eq!(told_of(&mut told), [76, 3, 0x80, 0, 0]);
    set(&mut told, "SendFlags", 5.0);
    assert_eq!(told_of(&mut told), NOTHING);
}

// spec FTENET-4.5: `setsendneeded` adds flags for one client or for all
#[test]
fn flags_may_be_for_one_client() {
    let flags = |to: &str| {
        let calls = format!("setsendneeded(thing, '1 2 3'{to});");
        let mut told = telling(&calls, &[]);
        told.run.world.client_command(player(1), "enablecsqc");
        told.run.frames(1, TIC).unwrap();
        told.sent();
        let part: &[u8] = &[76, 3, 0, 1, 2, 3, 0, 0];
        told.go()
            .map(|bytes| bytes.windows(part.len()).any(|bytes| bytes == part))
    };
    assert_eq!(flags(""), BOTH);
    assert_eq!(flags(", second"), SECOND);
}

/// A number or a text that a client is told of.
#[derive(Clone, Debug, PartialEq)]
enum Stat {
    Whole(i32),
    Float(f32),
    Text(Vec<u8>),
}

/// What `message` says of a client's numbers.
fn stats_in(message: &[u8]) -> BTreeMap<u8, Stat> {
    let mut reader = Reader::new(message);
    let mut stats = BTreeMap::new();
    while !reader.done() {
        let kind = reader.byte();
        let number = reader.byte_u8();
        let stat = match kind {
            3 => Stat::Whole(reader.long()),
            78 => Stat::Text(reader.string()),
            79 => Stat::Float(reader.float()),
            other => panic!("{other} is no stat"),
        };
        stats.insert(number, stat);
    }
    stats
}

/// The numbers of the first player, when `is_new` as told to one that knows none.
fn stats(told: &mut Told, is_new: bool) -> BTreeMap<u8, Stat> {
    let bytes = on_server(told, |call| {
        if is_new {
            call.viewing(ClientId::FIRST).stats = ToldStats::default();
        }
        call.stats_message(ClientId::FIRST).unwrap()
    });
    stats_in(&bytes)
}

// spec FTENET-5.1: what has changed is told, a number with a fraction as a float and any other as a
// whole one
#[test]
fn a_client_is_told_of_the_numbers_that_change() {
    for (settings, broken) in [
        (&[][..], Stat::Float(12.5)),
        (&[("dpcompat_stats", "1")][..], Stat::Whole(12)),
    ] {
        let mut told = game(&ledge(), "", settings);
        stats(&mut told, true);
        assert_eq!(stats(&mut told, false), BTreeMap::new());
        told.run.world.set_float_field(1, "health", 12.5);
        told.run.world.set_float_field(1, "ammo_shells", 7.0);
        let now = BTreeMap::from([(0, broken), (6, Stat::Whole(7))]);
        assert_eq!(stats(&mut told, false), now);
    }
}

// spec FTENET-5.2: the engine's own numbers are the player's fields
// spec FTENET-5.3: a client is told the rules of its moves
#[test]
fn the_engine_tells_a_player_of_itself() {
    let calls = "first.items = 5; first.items2 = 3; first.view_ofs = '0 0 22'; \
                 first.view2 = thing; first.weaponmodel = \"progs/gib1.mdl\";";
    let mut told = game(
        &ledge(),
        calls,
        &[("sv_gravity", "750"), ("sv_friction", "2.5")],
    );
    let known = stats(&mut told, true);
    for (number, value) in [
        (0, Stat::Whole(100)),
        (2, Stat::Whole(3)),
        (15, Stat::Whole(5 | 3 << 23)),
        (16, Stat::Whole(22)),
        (20, Stat::Whole(3)),
        (238, Stat::Float(2.5)),
        (242, Stat::Whole(750)),
    ] {
        assert_eq!(known.get(&number), Some(&value), "{number}");
    }
}

// spec FTENET-5.4: a program's own numbers come from a field, a global or its memory
#[test]
fn a_program_adds_numbers_of_its_own() {
    let calls = "first.netname = \"a name\"; first.velocity = '0 0 0'; first.dmg = 1.5; \
                 kept = 7i; clientstat(40, 2, dmg); clientstat(40, 1, netname); \
                 clientstat(41, 3, view_ofs); globalstat(44, 8, \"kept\"); \
                 pointerstat(45, 8, &kept); clientstat(46, 4, view2); first.view2 = second; \
                 first.view_ofs = '1.5 2 3'; clientstat(47, 2, frags); clientstat(47, 2, dmg);";
    let more = format!("{FIELDS}int kept;\n");
    let mut told = Told::on(&ledge(), calls, &more, &[]);
    told.go();
    // A text is one of its own.
    let mut told_all = on_server(&mut told, |call| {
        call.viewing(ClientId::FIRST).stats = ToldStats::default();
        call.stats_message(ClientId::FIRST).unwrap()
    });
    let text = b"\x4e\x28a name\0";
    let at = told_all.windows(text.len()).position(|part| part == text);
    told_all.drain(at.unwrap()..at.unwrap() + text.len());
    let known = stats_in(&told_all);
    for (number, value) in [
        (40, Stat::Float(1.5)),
        (41, Stat::Float(1.5)),
        (42, Stat::Whole(2)),
        (43, Stat::Whole(3)),
        (44, Stat::Whole(7)),
        (45, Stat::Whole(7)),
        (46, Stat::Whole(2)),
        (47, Stat::Float(1.5)),
    ] {
        assert_eq!(known.get(&number), Some(&value), "{number}");
    }
}

// spec FTENET-5.4: there are 256 of them at most
#[test]
fn there_are_not_more_than_256_numbers() {
    let printed = |count: i32| {
        let calls = format!("for (float i = 0; i < {count}; i++) clientstat(i, 2, dmg);");
        let mut told = Told::on(&ledge(), &calls, FIELDS, &[]);
        told.go();
        told.printed()
    };
    assert_eq!(printed(256), "");
    assert_eq!(printed(257), "Too many stat types\n");
}

// spec FTENET-6.2: the clients follow what the program changes of its players
#[test]
fn a_player_follows_its_fields() {
    let calls = "first.clientcolors = 18; second.netname = \"Grunt\"; \
                 if (first.frags) bprint(infokey(first, \"topcolor\"), infokey(first, \
                 \"bottomcolor\"), infokey(second, \"name\"), \"\\n\"); first.frags = 1;";
    let mut told = Told::on(&ledge(), calls, FIELDS, &[]);
    told.go();
    told.printed();
    let sent = told.go();
    let line = b"12Grunt\n";
    let has = sent.map(|bytes| bytes.windows(line.len()).any(|part| part == line));
    assert_eq!(has, BOTH);
    on_server(&mut told, |call| {
        assert_eq!(call.viewing(ClientId::FIRST).through, None);
        let second = Slot::from_i32(call.value_of(2));
        call.set_extra_slot(1, "clientcamera", second);
    });
    told.sent();
    told.run.frames(1, TIC).unwrap();
    let has = told
        .sent()
        .map(|bytes| bytes.windows(3).any(|part| part == [5, 2, 0]));
    assert_eq!(has, FIRST);
    let through = on_server(&mut told, |call| call.viewing(ClientId::FIRST).through);
    assert_eq!(through, Some(2));
}

/// The first entity of a Hexen II level with one player under FTE.
const HEXEN2_THING: usize = 2;

/// A Hexen II level with a thing at the side of its one player, whom the program changes in `player`
/// and the thing in `thing`.
fn hexen2(player: &str, thing: &str) -> Running {
    let source = format!(
        "void(float index, float mode) updateInfoPlaque = #100;\n\
         void(entity e, float class) setclass = #66;\n\
         void() worldspawn = {{ precache_model(\"models/m1.mdl\"); \
         precache_model(\"models/m2.mdl\"); }};\n\
         .float pflags;\n\
         void() prop = {{ self.modelindex = 2; self.model = \"models/m1.mdl\"; {thing} \
         setorigin(self, self.origin); }};\n\
         void() PutClientInServer = {{ self.health = 100; self.modelindex = 2; \
         self.model = \"models/m1.mdl\"; {player} }};\n"
    );
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        ..LoadOptions::default()
    };
    let entities = entity("prop", "0 0 60", "");
    let mut run = hexen2_with(&hexen2_ledge(), &source, &entities, Vec::new(), options);
    run.connect();
    run.frames(1, TIC).unwrap();
    run
}

/// Entity `n` of a Hexen II level, as its player is told of it, with its model's name.
fn hexen2_sent(run: &mut Running, n: usize) -> Option<(SentEntity, String)> {
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.with_call(&progs, |call| {
        call.start_snapshots();
        call.viewing(ClientId::FIRST).entities = ToldEntities::default();
        let bytes = call.entities_message(ClientId::FIRST).unwrap();
        let protocol = call.server.messages.protocol;
        let mut reader = Reader::new(&bytes).with_protocol(protocol);
        assert_eq!(reader.byte(), 86);
        let mut known = SentEntities::default();
        known.read(&mut reader).unwrap();
        let sent = known.entities.remove(&EdictNumber::new(n))?;
        let model = call.model_name(i32::from(sent.model)).unwrap_or_default();
        Some((sent, model))
    })
}

// spec FTENET-3.7: Hexen II's entities have a model for each class, and its own effects
#[test]
fn hexen2s_entities_are_sent_as_it_shows_them() {
    let thing = |player: &str, thing: &str| {
        hexen2_sent(&mut hexen2(player, thing), HEXEN2_THING)
            .map(|(sent, model)| (sent.effects, model))
    };
    let of_class = "self.flags = 2097152;";
    let first = Some((0, "models/m1.mdl".to_owned()));
    assert_eq!(thing("setclass(self, 2);", ""), first);
    assert_eq!(thing("", of_class), first);
    let second = Some((0, "models/m2.mdl".to_owned()));
    assert_eq!(thing("setclass(self, 2);", of_class), second);
    // The model goes and the light stays, for one that is told of for its light.
    let lit = "self.pflags = 128; self.frame = 3; self.effects = 128 + 8;";
    assert_eq!(thing("", lit), Some((0, String::new())));
    let red = "self.effects = 8; self.items = 1048576;";
    assert_eq!(thing("", red).unwrap().0, 128);
    let blue = "self.effects = 8; self.items = 4194304;";
    assert_eq!(thing("", blue).unwrap().0, 64);
    assert_eq!(thing("", "self.effects = 8;").unwrap().0, 8);

    let player = |calls: &str| {
        hexen2_sent(&mut hexen2(calls, ""), 1).map(|(sent, model)| (sent.effects, model))
    };
    let shown = player("self.effects = 32 + 4;");
    assert_eq!(shown, Some((4, "models/m1.mdl".to_owned())));
    assert_eq!(player("self.effects = 16 + 4;"), Some((4, String::new())));
}

// spec FTENET-5.5: a Hexen II client is told of its player's fields and of the objectives
#[test]
fn a_hexen2_client_is_told_of_its_players_fields() {
    let calls = "self.intelligence = 12; self.bluemana = 40; updateInfoPlaque(1, 1); \
                 updateInfoPlaque(33, 1);";
    let mut run = hexen2(calls, "");
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let bytes = run.world.with_call(&progs, |call| {
        call.viewing(ClientId::FIRST).stats = ToldStats::default();
        call.stats_message(ClientId::FIRST).unwrap()
    });
    let known = stats_in(&bytes);
    for (number, value) in [(33, 12), (37, 40), (83, 2), (84, 2)] {
        assert_eq!(known.get(&number), Some(&Stat::Whole(value)), "{number}");
    }
}
