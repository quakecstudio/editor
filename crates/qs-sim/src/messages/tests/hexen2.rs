// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages a Hexen II server writes where they are not Quake's (H2-13).

#![expect(
    clippy::expect_used,
    reason = "test code: a missing message is a failed test"
)]

use qc_builtins::hexen2_strings::HostStrings;
use qs_vfs::{GameEdition, Hexen2Edition, MissionPack};

use super::Reader;
use crate::ClientId;
use crate::LoadOptions;
use crate::world::tests::hexen2::{FIRST, hexen2_ledge, hexen2_with};
use crate::world::tests::{Running, entity, ledge, running_with};

/// `PROGS_V112_CRC`.
const H2_PROGS_V112_CRC: i32 = 26905;

/// Hexen II's `svc_updateclass`.
const SVC_UPDATECLASS: u8 = 37;

/// A Hexen II world of `source` and `entities`, loaded with `options`, its client connected.
fn connected(source: &str, entities: &str, options: LoadOptions) -> Running {
    let mut run = hexen2_with(&hexen2_ledge(), source, entities, Vec::new(), options);
    run.connect();
    run
}

/// The serverinfo `run`'s client was sent, read up to the level name: the version line, the
/// protocol, maxclients, the game type and the king of the hill when there is one.
fn serverinfo_head(r: &mut Reader<'_>) -> (String, i32, u8, u8, Option<i16>) {
    assert_eq!(r.byte(), 8, "svc_print");
    let print = r.string();
    assert_eq!(r.byte(), 11, "svc_serverinfo");
    let protocol = r.long();
    let maxclients = r.byte();
    let game = r.byte();
    let king = (game == 1).then(|| r.short());
    (print, protocol, maxclients, game, king)
}

/// The options of a Hexen II host with `settings` and `strings.txt` holding two lines.
fn hexen2_host(settings: &[(&str, &str)]) -> LoadOptions {
    LoadOptions {
        host_strings: HostStrings::parse(b"First level\nSecond level\n").unwrap(),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    }
}

// spec H2-13.5: the serverinfo: version 1.29, protocol 19, maxclients, the game type, the
// level's line of strings.txt, the models and sounds, the CD track twice and the MIDI name,
// the view entity and signon 1
// spec H2-13.4: an entity's MIDI and CD keys, in any case, set the music
#[test]
fn hexen2_serverinfo_names_the_level_and_its_music() {
    let source = "void() worldspawn = { self.message = 2; self.netname = \"Fallback\"; };\n\
        void() music = { };\n";
    let keys = "\"midi\" \"casa1\"\n\"Cd\" \"300\"\n";
    let mut run = connected(source, &entity("music", "0 0 0", keys), hexen2_host(&[]));
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    let (print, protocol, maxclients, game, king) = serverinfo_head(&mut r);
    assert!(
        print.starts_with("\x02\nVERSION 1.29 SERVER ("),
        "{print:?}"
    );
    assert_eq!((protocol, maxclients, game, king), (19, 1, 0, None));
    assert_eq!(r.string(), "Second level");
    assert_eq!(r.string(), "maps/test.bsp");
    while r.byte() != 0 {}
    while r.byte() != 0 {}
    // `(byte)atoi("300")` is 44.
    assert_eq!((r.byte(), r.byte(), r.byte()), (32, 44, 44), "svc_cdtrack");
    assert_eq!(r.byte(), 36, "svc_midi_name");
    assert_eq!(r.string(), "casa1");
    assert_eq!(r.byte(), 5, "svc_setview");
    assert_eq!(r.short(), 1);
    assert_eq!((r.byte(), r.byte()), (25, 1));
    // The keys are no fields: the entity is spawned without a complaint.
    assert_eq!(run.world.float(FIRST, "frags"), 0.0);
}

// spec H2-13.5: an index outside 1 to the strings' count names the world's netname; the game
// type reads coop and deathmatch truncated, and a deathmatch carries the king of the hill, 0
#[test]
fn hexen2_serverinfo_falls_back_to_the_netname() {
    for (message, settings, game, king) in [
        ("3", &[][..], 0, None),
        ("0", &[("deathmatch", "1")][..], 1, Some(0)),
        (
            "0.9",
            &[("deathmatch", "1"), ("coop", "0.5")][..],
            1,
            Some(0),
        ),
    ] {
        let source = format!(
            "void() worldspawn = {{ self.message = {message}; self.netname = \"Fallback\"; }};\n"
        );
        let mut run = connected(&source, "", hexen2_host(settings));
        let packets = run.packets();
        let mut r = Reader::new(&packets[0]);
        let (_, _, _, kind, kept) = serverinfo_head(&mut r);
        assert_eq!((kind, kept), (game, king), "{message} {settings:?}");
        assert_eq!(r.string(), "Fallback", "{message}");
    }
}

/// The reliable bytes `run`'s client was sent since the last read, every packet joined.
fn sent(run: &mut Running) -> Vec<u8> {
    run.world.take_messages(ClientId::FIRST).packets.concat()
}

/// Whether `bytes` hold `svc_updateclass` for slot 0 with `class`.
fn updates_class(bytes: &[u8], class: u8) -> bool {
    bytes.windows(3).any(|w| w == [SVC_UPDATECLASS, 0, class])
}

// spec H2-13.6: the client sends its class before its colours; the spawn message lists each
// slot's class after its name; the spawned player's edict has its slot's class
#[test]
fn hexen2_clients_bring_their_class() {
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "3")]));
    let all = sent(&mut run);
    assert!(updates_class(&all, 3), "{all:?}");
    // The spawn message's svc_updatename for slot 0, then its class.
    let name = all
        .windows(2)
        .position(|w| w == [13, 0])
        .expect("svc_updatename");
    let end = name + 2 + all[name + 2..].iter().position(|&b| b == 0).unwrap();
    assert_eq!(all[end + 1..end + 4], [SVC_UPDATECLASS, 0, 3]);
    assert_eq!(run.world.float(1, "playerclass"), 3.0);
}

// spec H2-13.6: playerclass from a client: a class from 0 to 5; the Demoness needs the mission
// pack and progs 1.12; a client with a class keeps its edict's; ClassChangeWeapon runs and
// svc_updateclass goes to every client; with no argument the local class is printed
#[test]
fn hexen2_playerclass_changes_the_class() {
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "0")]));
    run.world.take_console_output();
    sent(&mut run);
    let say = |run: &mut Running, text: &str| -> (Vec<u8>, Vec<u8>) {
        run.world.client_command(ClientId::FIRST, text);
        run.frames(1, 0.1).unwrap();
        (sent(run), run.world.take_console_output().concat())
    };
    let frags = run.world.float(1, "frags");
    for refused in ["playerclass 6", "playerclass -1"] {
        let (_, console) = say(&mut run, refused);
        assert_eq!(console, b"Invalid player class.", "{refused}");
        assert_eq!(run.world.float(1, "frags"), frags, "{refused}");
    }
    let (_, console) = say(&mut run, "playerclass 5");
    assert_eq!(
        console,
        b"That class is only available in the mission pack."
    );
    let (bytes, _) = say(&mut run, "playerclass 4.7");
    assert!(updates_class(&bytes, 4), "{bytes:?}");
    assert_eq!(run.world.float(1, "playerclass"), 4.7);
    assert_eq!(run.world.float(1, "frags"), frags + 1.0);
    // A class already held keeps the edict's.
    let (bytes, _) = say(&mut run, "playerclass 2");
    assert!(updates_class(&bytes, 4), "{bytes:?}");
    let (_, console) = say(&mut run, "playerclass");
    assert_eq!(console, b"\"playerclass\" is 0 (\"unknown\")");
    let options = LoadOptions {
        edition: GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Present,
        },
        ..hexen2_host(&[("_cl_playerclass", "2")])
    };
    let mut run = connected(source, "", options);
    run.world.take_console_output();
    let (_, console) = say(&mut run, "playerclass 5");
    assert_eq!(console, b"progs.dat in use doesn't support that class.");
    let (_, console) = say(&mut run, "playerclass");
    assert_eq!(console, b"\"playerclass\" is 2 (\"Crusader\")");
}

// spec H2-13.6: one argument is the class, quotes and all removed; a client with a class keeps
// its edict's when that is not 0, else its own; only Hexen II's clients have the command
#[test]
fn hexen2_playerclass_prefers_the_edict() {
    // The edict's class trails the client's by one change.
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; \
        self.playerclass = self.frags - 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "0")]));
    sent(&mut run);
    let mut say = |text: &str| -> Vec<u8> {
        run.world.client_command(ClientId::FIRST, text);
        run.frames(1, 0.1).unwrap();
        sent(&mut run)
    };
    assert!(updates_class(&say("playerclass \"1\""), 1));
    // The edict's 0, the client's 1.
    assert!(updates_class(&say("playerclass 2"), 1));
    // The edict's 1, the client's 1.
    assert!(updates_class(&say("playerclass 3"), 1));
    // The edict's 2, the client's 1.
    assert!(updates_class(&say("playerclass 4"), 2));
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = running_with(&ledge(), source, "", Vec::new(), LoadOptions::default());
    run.connect();
    run.world.client_command(ClientId::FIRST, "playerclass 3");
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(1, "frags"), 0.0);
}

// spec H2-13.6: the Demoness is refused only while the server is active with another progs;
// progs 1.12's CRC takes her
#[test]
fn hexen2_demoness_needs_progs_112() {
    let source = "void() ClassChangeWeapon = { };\n";
    let options = LoadOptions {
        edition: GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Present,
        },
        ..hexen2_host(&[("_cl_playerclass", "0")])
    };
    let mut run = connected(source, "", options);
    sent(&mut run);
    run.world.builtins.messages.crc = H2_PROGS_V112_CRC;
    run.world.client_command(ClientId::FIRST, "playerclass 5");
    run.frames(1, 0.1).unwrap();
    assert!(updates_class(&sent(&mut run), 5));
}
