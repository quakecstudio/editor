// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages that a program under FTE writes, and who is sent them (FTEBI-24).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qs_bsp::Node;

use super::P;
use super::engine::two_rooms;
use super::fte_messages::{ALL, FIRST, NONE, SECOND, Setup, TIC, calling, who};
use crate::fixtures::{MapSpec, plane};
use crate::protocol::ProtocolVersion;
use crate::world::quakeworld::tests::{
    REPLY_FRAMES, checked_models, first, frames, quake_world_progs_with, second, settled_on,
    sign_on,
};
use crate::{ClientId, LoadOptions, Skill, UserCmd};

/// What the programs write with, beside what the harness declares.
const WRITING: &str = "void(vector where, float set) multicast = #82;\n\
    void(float to, float f) WriteFloat = #0;\nvoid(float to, __double d) WriteDouble = #0;\n\
    void(float to, __int64 n) WriteInt64 = #0;\nvoid(float to, __uint64 n) WriteUInt64 = #0;\n\
    void(float to, int n) WriteInt = #0;\n\
    void(float to, string s, ...) WriteUnterminatedString = #0;\n\
    void(float to, string name) WritePicture = #0;\n\
    .float dimension_see;\nfloat dimension_send;\n";

/// A text that no other message has.
const MARK: &[u8] = b"a mark\0";

/// A game whose program writes with `calls`.
fn writing(calls: &str) -> Setup<'_> {
    Setup {
        more: WRITING,
        ..calling(calls)
    }
}

/// Who gets a marked message that `multicast` sends from `place` to `set`, on `map`, where the
/// first player is at x = -2000 and the second at x = 2000.
fn cast(map: MapSpec, place: &str, set: i32, settings: &[(&str, &str)]) -> [bool; 2] {
    let calls = format!(
        "setorigin(first, '-2000 0 100'); setorigin(second, '2000 0 100'); msg_entity = second; \
         WriteString(4, \"a mark\"); multicast('{place}', {set}); multicast('0 0 0', 3);"
    );
    let setup = Setup {
        map: Some(map),
        settings,
        ..writing(&calls)
    };
    who(&setup.sent(), MARK)
}

// spec FTEBI-24.2: a place is seen by the players whose eyes the map lets see it, and by all when
// it is in the solid or the map has no visibility
// spec FTEBI-24.5: with sv_nopvs all see it; in a game that is not QuakeWorld's all hear it
// spec FTEBI-24.6: who gets the message is the second parameter
#[test]
fn a_message_goes_to_who_may_see_its_place() {
    // Each room sees itself alone.
    let rooms = || two_rooms([1, 2]);
    for set in [2, 5] {
        assert_eq!(cast(rooms(), "-100 0 0", set, &[]), FIRST);
        assert_eq!(cast(rooms(), "100 0 0", set, &[]), SECOND);
        let all = [("sv_nopvs", "1")];
        assert_eq!(cast(rooms(), "100 0 0", set, &all), ALL);
    }
    for set in [0, 1, 3, 4, 8] {
        assert_eq!(cast(rooms(), "100 0 0", set, &[]), ALL, "{set}");
    }
    for set in [6, 7, 9, 10] {
        assert_eq!(cast(rooms(), "-100 0 0", set, &[]), SECOND, "{set}");
    }
    assert_eq!(cast(super::ledge(), "0 0 -100", 2, &[]), ALL, "the solid");
    let blind = MapSpec {
        visibility: Vec::new(),
        visofs: vec![-1; 3],
        ..rooms()
    };
    assert_eq!(cast(blind, "100 0 0", 2, &[]), ALL, "no visibility");
}

// spec FTEBI-24.2: a player whose eyes are in the solid is sent what happens at any place
#[test]
fn eyes_in_the_solid_see_every_place() {
    // The rooms, with the solid from x = -1000 on.
    let map = || {
        let mut map = two_rooms([1, 2]);
        map.planes.push(plane([1.0, 0.0, 0.0], -1000.0, 0));
        let far = Node {
            planenum: 1,
            children: [-2, -1],
            ..map.nodes[0]
        };
        map.nodes[0].children = [-3, 1];
        map.nodes.push(far);
        map
    };
    let sent = |x: i32| {
        let calls = format!(
            "setorigin(first, '{x} 0 100'); setorigin(second, '2000 0 100'); \
             WriteString(4, \"a mark\"); multicast('100 0 0', 2);"
        );
        let setup = Setup {
            map: Some(map()),
            ..writing(&calls)
        };
        who(&setup.sent(), MARK)
    };
    assert_eq!(sent(-500), SECOND);
    assert_eq!(sent(-2000), ALL);
}

// spec FTEBI-24.6: a number that is no set of players ends the run, but not without a message
#[test]
fn a_set_of_players_that_does_not_exist_is_an_error() {
    let error = |calls| {
        let mut told = writing(calls).played();
        told.run.world.set_float_field(P, "ammo_cells", 1.0);
        told.run.frames(1, TIC).err().map(|error| error.to_string())
    };
    let said = error("WriteByte(4, 1); multicast('0 0 0', 11);").unwrap();
    assert!(said.contains("SV_Multicast: bad to:11"), "{said}");
    assert_eq!(error("multicast('0 0 0', 11);"), None);
}

// spec FTEBI-24.6: `sv_csqcdebug` puts the length after the first byte of a client program's message
#[test]
fn a_message_to_the_client_program_has_its_length_for_a_developer() {
    for (kind, sized) in [(83, 90), (23, 91)] {
        let calls =
            format!("WriteByte(4, {kind}); WriteString(4, \"a mark\"); multicast('0 0 0', 3);");
        let plain = [&[kind], MARK].concat();
        assert_eq!(who(&writing(&calls).sent(), &plain), ALL, "{kind}");
        let setup = Setup {
            settings: &[("sv_csqcdebug", "1")],
            ..writing(&calls)
        };
        let whole = [&[sized, 7, 0], MARK].concat();
        assert_eq!(who(&setup.sent(), &whole), ALL, "{kind}");
    }
}

// spec FTEBI-24.6: a message of kind 8 is for the players there are, and for each that comes later
#[test]
fn a_kept_message_is_for_those_who_come_later_too() {
    let calls = "WriteString(4, \"a mark\"); multicast('0 0 0', 8);";
    let mut told = Setup {
        empty_slots: 1,
        ..writing(calls)
    }
    .played();
    assert_eq!(who(&told.go(), MARK), ALL);
    told.run.connect();
    told.run.frames(2, TIC).unwrap();
    assert_eq!(who(&told.sent(), MARK), NONE, "they have it");
    let third = ClientId::new(2).unwrap();
    let late = told.run.world.take_messages(third).packets.concat();
    assert!(late.windows(MARK.len()).any(|window| window == MARK));
}

// spec FTEBI-24.4: a player is sent what is in a dimension that it sees
#[test]
fn a_message_is_for_the_dimensions_that_see_it() {
    let reached = |sent: i32| {
        let calls = format!(
            "first.dimension_see = 1; second.dimension_see = 6; dimension_send = {sent}; \
             WriteString(4, \"a mark\"); multicast('0 0 0', 0); dimension_send = 0;"
        );
        who(&writing(&calls).sent(), MARK)
    };
    assert_eq!(reached(1), FIRST);
    assert_eq!(reached(4), SECOND);
    assert_eq!(reached(3), ALL);
    assert_eq!(reached(8), NONE);
    assert_eq!(reached(0), ALL);
}

// spec FTEBI-24.8: where each of the `Write` builtins writes
// spec FTEBI-24.9: `pr_nonetaccess` stops them all
#[test]
fn a_program_writes_to_whom_it_says() {
    let reached = |to: i32, about: &str, settings: &[(&str, &str)]| {
        let calls = format!("msg_entity = {about}; WriteString({to}, \"a mark\");");
        let setup = Setup {
            settings,
            ..writing(&calls)
        };
        who(&setup.sent(), MARK)
    };
    assert_eq!(reached(0, "first", &[]), ALL);
    assert_eq!(reached(1, "second", &[]), SECOND);
    assert_eq!(reached(1, "world", &[]), NONE);
    assert_eq!(reached(2, "first", &[]), ALL);
    assert_eq!(reached(4, "first", &[]), NONE, "no multicast");
    let settings = [("pr_nonetaccess", "1")];
    for to in 0..=2 {
        assert_eq!(reached(to, "first", &settings), NONE, "{to}");
    }
}

// spec FTEBI-24.1: a bot is in the game, and is sent nothing
#[test]
fn a_bot_is_sent_nothing() {
    let more = format!("{WRITING}entity bot;\n");
    let setup = Setup {
        more: &more,
        empty_slots: 1,
        ..calling(
            "bot = nextent(second); print(bot.netname); msg_entity = bot; \
             WriteString(1, \"a mark\"); WriteString(4, \"a mark\"); multicast('0 0 0', 3);",
        )
    };
    let mut told = setup.played();
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    let bot = told.run.world.add_bot(&progs, Skill::Normal, None);
    let bot = bot.unwrap().unwrap();
    told.run.frames(1, TIC).unwrap();
    told.sent();
    told.printed();
    assert_eq!(who(&told.go(), MARK), ALL);
    assert_ne!(told.printed(), "", "the bot is in the game");
    let sent = told.run.world.take_messages(bot).packets;
    assert!(sent.concat().is_empty());
}

// spec FTEBI-24.8: a level's start writes for each player that comes in, which no one may later
#[test]
fn a_program_writes_for_those_who_come_in() {
    let more = format!("{WRITING}void() worldspawn = {{ WriteString(3, \"a mark\"); }};\n");
    let setup = Setup {
        more: &more,
        ..Setup::default()
    };
    let mut told = setup.loaded();
    told.enter();
    assert_eq!(who(&told.sent(), MARK), ALL);
}

// spec FTEBI-24.8: a destination that is not there now, or at all, is refused
#[test]
fn a_program_does_not_write_anywhere_else() {
    for (to, says) in [
        (3, "MSG_INIT can only be written in spawn functions"),
        (5, "MSG_CSQC outside of SendEntity method"),
        (6, "WriteDest: bad destination"),
        (-1, "WriteDest: bad destination"),
    ] {
        let calls = format!("WriteByte({to}, 1);");
        let mut told = writing(&calls).played();
        told.run.world.set_float_field(P, "ammo_cells", 1.0);
        let ended = told.run.frames(1, TIC).err();
        let said = format!("{}{ended:?}", told.printed());
        assert!(said.contains(says), "{to}: {said}");
    }
}

// spec FTEBI-24.10: the parts that id's messages do not have
#[test]
fn the_parts_of_a_message() {
    for (calls, bytes) in [
        ("WriteFloat(2, 1.5);", &[0, 0, 0xc0, 0x3f][..]),
        ("WriteDouble(2, 1.0);", &[0, 0, 0, 0, 0, 0, 0xf0, 0x3f]),
        ("WriteInt(2, 70000i);", &[0x70, 0x11, 1, 0]),
        ("WriteLong(2, 70000);", &[0x70, 0x11, 1, 0]),
        ("WriteInt64(2, -2);", &[3]),
        ("WriteUInt64(2, 128);", &[0x80, 0x80]),
        ("WriteAngle(2, 90);", &[64]),
        ("WriteUnterminatedString(2, \"ab\", \"c\");", b"abc"),
        ("WritePicture(2, \"gfx/pic\");", b"gfx/pic\0\0\0"),
        ("WriteEntity(2, second);", &[2, 0]),
    ] {
        let calls = format!("WriteString(2, \"<\"); {calls} WriteString(2, \">\");");
        let whole = [b"<\0", bytes, b">\0"].concat();
        assert_eq!(who(&writing(&calls).sent(), &whole), ALL, "{calls}");
    }
}

// spec FTEBI-24.14: a part that is not whole goes to the nearest step
#[test]
fn a_place_goes_to_the_nearest_eighth() {
    let calls = "WriteString(2, \"<\"); WriteCoord(2, 10.1); WriteCoord(2, -10.1); \
                 WriteAngle(2, 269.99); WriteString(2, \">\");";
    let setup = Setup {
        protocol: ProtocolVersion::NetQuake,
        ..writing(calls)
    };
    let whole = [b"<\0", &[81, 0, 175, 255, 192][..], b">\0"].concat();
    assert_eq!(who(&setup.sent(), &whole), ALL);
}

// spec NET-6.2: a coordinate has the size that the server's protocol gives it
#[test]
fn a_place_has_the_protocols_size() {
    let setup = Setup {
        protocol: ProtocolVersion::Rmq,
        ..writing("WriteString(2, \"<\"); WriteCoord(2, 2.5); WriteString(2, \">\");")
    };
    // RMQ's are sixteenths in four bytes.
    assert_eq!(who(&setup.sent(), b"<\0\x28\0\0\0>\0"), ALL);
}

// spec FTEBI-24.8: what does not fit in the buffer that everyone shares ends the game
#[test]
fn too_much_for_everyone_is_an_error() {
    let ended = |longs: u16| {
        let calls = format!("float n; for (n = 0; n < {longs}; n++) WriteLong(2, 7);");
        let setup = Setup {
            protocol: ProtocolVersion::NetQuake,
            ..writing(&calls)
        };
        let mut told = setup.played();
        told.run.world.set_float_field(P, "ammo_cells", 1.0);
        told.run.frames(1, TIC).err().map(|error| error.to_string())
    };
    assert_eq!(ended(100), None);
    let said = ended(20000).unwrap();
    assert!(said.contains("SZ_GetSpace: overflow"), "{said}");
}

// spec FTEBI-24.11: the range is of the number before it goes to the nearest step
#[test]
fn a_coordinate_just_inside_the_range_has_no_warning() {
    let setup = |calls| Setup {
        protocol: ProtocolVersion::NetQuake,
        settings: &[("developer", "1")],
        ..writing(calls)
    };
    assert_eq!(setup("WriteCoord(2, 4095.95);").printed(), "");
    assert_ne!(setup("WriteCoord(2, 4096);").printed(), "");
}

// spec FTEBI-24.11: a developer reads of a number that does not fit
#[test]
fn a_number_that_does_not_fit_is_cut() {
    let calls = "WriteByte(2, 300); WriteChar(2, 200); WriteShort(2, -40000); \
                 WriteCoord(2, 5000); WriteCoord(2, -5000); WriteByte(2, 255); \
                 WriteChar(2, -128); WriteChar(2, 383);";
    let setup = |settings| Setup {
        protocol: ProtocolVersion::NetQuake,
        settings,
        ..writing(calls)
    };
    let mut told = setup(&[("developer", "1")]).played();
    let sent = told.go();
    assert_eq!(
        told.printed(),
        "Write*: value 300 is outside of the required 0 to 255 range, truncating to 44\n\
         Write*: value 200 is outside of the required -128 to 127 range, truncating to -56\n\
         Write*: value -40000 is outside of the required -32768 to 32767 range, truncating to \
         25536\n\
         WriteCoord: value 5000 is outside of the required -4096 to 4095.875 range\n\
         WriteCoord: value -5000 is outside of the required 4096 to 4095.875 range\n\
         Write*: value 383 is outside of the required -128 to 127 range, truncating to 127\n"
    );
    assert_eq!(who(&sent, &[44, 200, 0xc0, 0x63]), ALL);
    assert_eq!(setup(&[]).printed(), "");
}

// spec FTEBI-24.12: the builtins that write to one client, and to everyone, name no destination
#[test]
fn the_builtins_of_quaketest_name_no_destination() {
    let declared = "void(entity e, string s) one_text = #0:swritestring;\n\
                    void(string s) all_text = #0:bwritestring;\n";
    let more = format!("{WRITING}{declared}");
    let sent = |calls| Setup {
        more: &more,
        ..calling(calls)
    };
    assert_eq!(
        who(&sent("one_text(second, \"a mark\");").sent(), MARK),
        SECOND
    );
    assert_eq!(who(&sent("all_text(\"a mark\");").sent(), MARK), ALL);
}

// spec FTEBI-24.12: each of them has its part
#[test]
fn each_builtin_of_quaketest_has_its_part() {
    const PARTS: [(&str, &str, &str); 8] = [
        ("byte", "float", "1"),
        ("char", "float", "2"),
        ("short", "float", "3"),
        ("long", "float", "4"),
        ("coord", "float", "5"),
        ("angle", "float", "90"),
        ("string", "string", "\"ab\""),
        ("entity", "entity", "second"),
    ];
    let bytes = [1, 2, 3, 0, 4, 0, 0, 0, 40, 0, 64, b'a', b'b', 0, 2, 0];
    for (kind, before, to, who_is_sent) in [
        ("swrite", "entity e, ", "second, ", SECOND),
        ("bwrite", "", "", ALL),
    ] {
        let declared =
            PARTS.map(|(part, takes, _)| format!("void({before}{takes} v) {kind}{part} = #0;\n"));
        let more = [WRITING, &declared.concat()].concat();
        let calls = PARTS.map(|(part, _, value)| format!("{kind}{part}({to}{value}); "));
        let calls = calls.concat();
        let setup = Setup {
            more: &more,
            protocol: ProtocolVersion::NetQuake,
            ..calling(&calls)
        };
        assert_eq!(who(&setup.sent(), &bytes), who_is_sent, "{kind}");
    }
}

// spec FTEBI-24.9: none of the builtins writes while `pr_nonetaccess` is set
#[test]
fn no_builtin_writes_without_access() {
    let sent = |calls: &str| {
        let setup = Setup {
            settings: &[("pr_nonetaccess", "1")],
            ..writing(calls)
        };
        setup.sent()
    };
    let nothing = sent("");
    for call in [
        "WriteByte(2, 1);",
        "WriteChar(2, 1);",
        "WriteShort(2, 1);",
        "WriteLong(2, 1);",
        "WriteAngle(2, 1);",
        "WriteCoord(2, 1);",
        "WriteString(2, \"a\");",
        "WriteEntity(2, second);",
        "WriteFloat(2, 1);",
    ] {
        assert!(sent(call) == nothing, "{call}");
    }
}

// spec FTEBI-24.7: what may be lost is dropped when there is no room for it
// spec FTEBI-2.3: what may be lost has the size of its protocol, and a message that may not be lost
// has room for more
#[test]
fn what_may_be_lost_is_lost_when_it_does_not_fit() {
    let fill = |to: i32| {
        format!(
            "float n; for (n = 0; n < 400; n++) WriteLong({to}, 7); WriteString({to}, \"a mark\");"
        )
    };
    let sent = |calls: &str| {
        let setup = Setup {
            protocol: ProtocolVersion::NetQuake,
            ..writing(calls)
        };
        who(&setup.sent(), MARK)
    };
    assert_eq!(sent(&fill(0)), NONE);
    assert_eq!(sent(&fill(2)), ALL);
    assert_eq!(sent(&format!("{} multicast('0 0 0', 0);", fill(4))), NONE);
    assert_eq!(sent(&format!("{} multicast('0 0 0', 3);", fill(4))), ALL);
}

// spec FTEBI-2.3: what is for those who come in later has room for more than id's signon has
#[test]
fn a_long_message_waits_for_those_who_come_in() {
    let more = format!(
        "{WRITING}void() worldspawn = {{ float n; for (n = 0; n < 2500; n++) WriteLong(3, 7); \
         WriteString(3, \"a mark\"); }};\n"
    );
    let setup = Setup {
        more: &more,
        protocol: ProtocolVersion::NetQuake,
        ..Setup::default()
    };
    let mut told = setup.loaded();
    told.enter();
    assert_eq!(who(&told.sent(), MARK), ALL);
}

// spec FTEBI-24.13: what is written between two frames goes with the next
#[test]
fn what_is_written_between_frames_is_sent() {
    let more = format!("{WRITING}void() ClientKill = {{ WriteString(0, \"a mark\"); }};\n");
    let setup = Setup {
        more: &more,
        ..Setup::default()
    };
    let mut told = setup.played();
    told.run.world.client_command(ClientId::FIRST, "kill");
    told.run
        .world
        .set_command(ClientId::FIRST, UserCmd::default());
    told.run.frames(1, TIC).unwrap();
    assert_eq!(who(&told.sent(), MARK), ALL);
}

/// Which of two players of a QuakeWorld game is sent the marked message, or the sound of a third
/// thing, of `call`. Each is in a room that sees itself alone. The first is at x = -24 with its eyes
/// 100 above, and the second far away at x = 5000.
fn cast_in_quake_world(call: &str) -> [bool; 2] {
    let more = format!(
        "void(entity e, vector o) setorigin = #2;\nentity(entity e) nextent = #47;\n\
         string(string s) precache_sound = #19;\n\
         void(entity e, float c, string s, float v, float a) sound = #8;\n\
         void(float to, string s) WriteString = #58;\n\
         void(string name, string value) cvar_set = #72;\n\
         void(vector where, float set) multicast = #82;\nentity() spawn = #14;\n\
         void() StartFrame = {{ local entity first, second, e; first = nextent(world); \
         second = nextent(first); if (!first.frags) return; first.frags = 0; \
         setorigin(first, '-24 0 0'); first.view_ofs = '0 0 100'; setorigin(second, '5000 0 0'); \
         {call} }};"
    );
    let bytes = quake_world_progs_with("precache_sound(\"misc/a.wav\");", &more);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        ..LoadOptions::default()
    };
    let map = two_rooms([1, 2]);
    let mut world = settled_on(&map, &progs, 2, checked_models(), options);
    for id in [first(), second()] {
        sign_on(&mut world, &progs, id, "\\name\\a");
    }
    for id in [first(), second()] {
        drop(world.take_messages(id));
    }
    world.set_float_field(P, "frags", 1.0);
    frames(&mut world, &progs, REPLY_FRAMES);
    let sent = [first(), second()].map(|id| world.take_messages(id).packets.concat());
    let sound = [&[1][..], &(1000_i16 * 8).to_le_bytes(), &[0, 0]].concat();
    let [marked, sounded] = [MARK, &sound].map(|bytes| who(&sent, bytes));
    [0, 1].map(|n| marked[n] || sounded[n])
}

// spec FTEBI-24.3: a client nearer than 1024 units hears what it cannot see
// spec FTEBI-24.5: in a game of QuakeWorld's a place may be too far away to hear
// spec FTEBI-26.3: a sound is measured from the player, and a message from its eyes
#[test]
fn a_player_near_by_hears_through_a_wall() {
    let message = |x: i32, set: i32| {
        cast_in_quake_world(&format!(
            "WriteString(4, \"a mark\"); multicast('{x} 0 100', {set});"
        ))
    };
    assert_eq!(message(1000, 1), ALL);
    assert_eq!(message(1001, 1), SECOND);
    assert_eq!(message(1000, 2), SECOND, "it is not seen");
    let sound = |x: i32, height: i32| {
        cast_in_quake_world(&format!(
            "e = spawn(); setorigin(e, '{x} 0 {height}'); sound(e, 3, \"misc/a.wav\", 1, 1);"
        ))
    };
    assert_eq!(sound(1000, 0), ALL);
    let call = "WriteString(4, \"a mark\"); multicast('1000 0 0', 1);";
    assert_eq!(cast_in_quake_world(call), SECOND);
}

// spec FTEBI-26.3: what is sent to all, wherever the sound is
#[test]
fn a_sound_reaches_all_in_some_cases() {
    let heard = |call: &str| {
        cast_in_quake_world(&format!("e = spawn(); setorigin(e, '1000 0 500'); {call}"))
    };
    let plain = "sound(e, 3, \"misc/a.wav\", 1, 1);";
    assert_eq!(heard(plain), SECOND);
    assert_eq!(heard(&format!("cvar_set(\"sv_phs\", \"0\"); {plain}")), ALL);
    assert_eq!(heard("sound(e, 3, \"misc/a.wav\", 1, 0);"), ALL);
    assert_eq!(heard("sound(e, 11, \"misc/a.wav\", 1, 1);"), ALL);
}
