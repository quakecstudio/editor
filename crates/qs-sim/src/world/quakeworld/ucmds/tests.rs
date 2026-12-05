// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test; sizes are small"
)]

use std::collections::BTreeSet;
use std::rc::Rc;

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs, ReadOptions};
use qc_vm::convert::double_to_float;

use super::super::tests::{
    PRINT_EXTRA, REPLY_FRAMES, checked_models, datagram, first, frames, link,
    quake_world_progs_with, second, settled, settled_with, sign_on,
};
use crate::builtins::SimCall;
use crate::clients::{ClientId, ClientSlot, Download, Phase, Role};
use crate::world::{LoadOptions, World};

/// A progs whose `ClientKill` counts its runs in the player's `frags`.
fn progs_bytes() -> Vec<u8> {
    quake_world_progs_with(
        "",
        "void() ClientKill = { self.frags = self.frags + 1; };\n",
    )
}

fn third() -> ClientId {
    ClientId::new(2).unwrap()
}

/// What client `id`'s user command `text` adds to the reliable message of each of `ids`.
fn heard(
    world: &mut World,
    progs: &Progs<'_>,
    id: ClientId,
    text: &str,
    ids: &[ClientId],
) -> Vec<usize> {
    for &other in ids {
        if let Some(link) = world.link_mut(other) {
            link.netchan.message.clear();
        }
    }
    world
        .execute_user_command(progs, id, text.as_bytes())
        .unwrap();
    ids.iter()
        .map(|&other| {
            world
                .builtins
                .messages
                .clients
                .get(other)
                .and_then(ClientSlot::quake_world)
                .and_then(|state| state.connection.link())
                .map_or(0, |link| link.netchan.message.len())
        })
        .collect()
}

/// A print of `text` to a client, `svc_print`, its level and the text with its NUL.
fn print(text: &str) -> usize {
    text.len() + PRINT_EXTRA
}

/// The empty print a user command's redirect sends when it ends (QW-13.2).
const REDIRECT: usize = PRINT_EXTRA;

/// A world of `slots` slots with players `a`, `b` and so on signed on with `userinfo`
/// each, a spectator for one with `\spectator\1`.
fn signed_on(progs: &Progs<'_>, userinfo: &[&str]) -> World {
    let slots = i32::try_from(userinfo.len()).unwrap();
    let mut world = settled(progs, slots);
    for (n, info) in userinfo.iter().enumerate() {
        sign_on(&mut world, progs, ClientId::new(n).unwrap(), info);
    }
    world
}

fn role(world: &World, id: ClientId) -> Role {
    world
        .builtins
        .messages
        .clients
        .get(id)
        .and_then(ClientSlot::quake_world)
        .unwrap()
        .role
}

// spec QW-13.10: `drop` ends the redirect, tells everyone a player dropped, and drops the
// client, whose own prints then go nowhere; a spectator's drop is told to no one
#[test]
fn drop_tells_everyone_and_drops_the_client() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\b"]);
    let dropped = print("a dropped\n");
    assert_eq!(
        heard(&mut world, &progs, first(), "drop", &[first(), second()]),
        // The redirect, the broadcast and `svc_disconnect`.
        [REDIRECT + dropped + 1, dropped]
    );
    let phase = world
        .builtins
        .messages
        .clients
        .get(first())
        .and_then(ClientSlot::quake_world)
        .and_then(|state| state.connection.phase());
    assert!(matches!(phase, Some(Phase::Zombie { .. })));

    let mut world = signed_on(&progs, &["\\name\\s\\spectator\\1", "\\name\\b"]);
    assert_eq!(role(&world, first()), Role::Spectator);
    assert_eq!(
        heard(&mut world, &progs, first(), "drop", &[first(), second()]),
        [REDIRECT + 1, 0]
    );
}

// spec QW-13.16: `svc_updatepl` writes three of the four bytes it asks room for
// spec QW-13.10: `pings` sends the client every spawned client's ping, `svc_updateping`, the
// slot and a short, and its loss, `svc_updatepl`, the slot and a byte
#[test]
fn pings_sends_each_spawned_clients_ping_and_loss() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\b"]);
    assert_eq!(
        heard(&mut world, &progs, first(), "pings", &[first()]),
        [REDIRECT + 2 * (4 + 3)]
    );
    // A client not spawned is left out.
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    super::super::tests::connect(&mut world, &progs, second(), "\\name\\b");
    assert_eq!(
        heard(&mut world, &progs, first(), "pings", &[first()]),
        [REDIRECT + 4 + 3]
    );
}

// spec QW-13.10: `rate` alone prints the client's rate rounded; with a rate, keeps it to 500
// to 10000, prints it and sets it
#[test]
fn rate_prints_and_sets_the_clients_rate() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a"]);
    let id = first();
    assert_eq!(
        heard(&mut world, &progs, id, "rate", &[id]),
        [print("Current rate is 2500\n") + REDIRECT]
    );
    for (asked, set) in [("100", 500), ("20000", 10000), ("3000", 3000)] {
        assert_eq!(
            heard(&mut world, &progs, id, &format!("rate {asked}"), &[id]),
            [print(&format!("Net rate set to {set}\n")) + REDIRECT]
        );
        assert_eq!(
            link(&world, id).netchan.rate,
            double_to_float(1.0 / f64::from(set))
        );
    }
    assert_eq!(
        heard(&mut world, &progs, id, "rate", &[id]),
        [print("Current rate is 3000\n") + REDIRECT]
    );
    // Three words are not a rate.
    assert_eq!(
        heard(&mut world, &progs, id, "rate 1 2", &[id]),
        [print("Current rate is 3000\n") + REDIRECT]
    );
}

// spec QW-13.10: `kill` runs `ClientKill` for a living player and tells a dead one it cannot
#[test]
fn kill_runs_client_kill_unless_dead() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a"]);
    let id = first();
    let killed = |world: &mut World| {
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins).float(id.edict(), "frags")
    };
    let set_health = |world: &mut World, health: f32| {
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins).set_float(
            id.edict(),
            "health",
            health,
        );
    };
    set_health(&mut world, 0.0);
    assert_eq!(
        heard(&mut world, &progs, id, "kill", &[id]),
        [print("Can't suicide -- allready dead!\n") + REDIRECT]
    );
    assert_eq!(killed(&mut world), 0.0);
    set_health(&mut world, 1.0);
    assert_eq!(heard(&mut world, &progs, id, "kill", &[id]), [REDIRECT]);
    assert_eq!(killed(&mut world), 1.0);
}

// spec QW-13.10: `pause` toggles the pause with the message chosen before the toggle, so the
// first says "unpaused"; with `pausable` 0, or from a spectator, it is refused
#[test]
fn pause_toggles_with_ids_message() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\s\\spectator\\1"]);
    let (a, s) = (first(), second());
    let setpause = 2;
    let unpaused = print("a unpaused the game\n") + setpause;
    assert_eq!(
        heard(&mut world, &progs, a, "pause", &[a, s]),
        [REDIRECT + unpaused, unpaused]
    );
    assert!(world.builtins.paused);
    let paused = print("a paused the game\n") + setpause;
    assert_eq!(
        heard(&mut world, &progs, a, "pause", &[a, s]),
        [REDIRECT + paused, paused]
    );
    assert!(!world.builtins.paused);
    assert_eq!(
        heard(&mut world, &progs, s, "pause", &[a, s]),
        [0, print("Spectators can not pause.\n") + REDIRECT]
    );
    assert!(world.cvar_set(&progs, "pausable", "0").unwrap());
    assert_eq!(
        heard(&mut world, &progs, a, "pause", &[a, s]),
        [print("Pause not allowed.\n") + REDIRECT, 0]
    );
    assert!(!world.builtins.paused);
}

// spec QW-13.10: `msg` alone prints the print level; with a level sets it and says so at
// PRINT_HIGH, which a level above 2 no longer lets through
#[test]
fn msg_prints_and_sets_the_print_level() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a"]);
    let id = first();
    assert_eq!(
        heard(&mut world, &progs, id, "msg", &[id]),
        [print("Current msg level is 0\n") + REDIRECT]
    );
    assert_eq!(
        heard(&mut world, &progs, id, "msg 1", &[id]),
        [print("Msg level set to 1\n") + REDIRECT]
    );
    assert_eq!(heard(&mut world, &progs, id, "msg 3", &[id]), [REDIRECT]);
    let level = world
        .builtins
        .messages
        .clients
        .get(id)
        .and_then(ClientSlot::quake_world)
        .unwrap()
        .message_level;
    assert_eq!(level, 3);
}

// spec QW-13.10: `serverinfo` prints the serverinfo as `Info_Print` does, each key padded to
// 20 bytes
#[test]
fn serverinfo_prints_the_serverinfo() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a"]);
    let id = first();
    let info = world
        .builtins
        .mock
        .engine()
        .cvars
        .info()
        .table(InfoTable::Server)
        .as_bytes()
        .to_vec();
    let words: Vec<&[u8]> = info[1..].split(|&b| b == b'\\').collect();
    assert!(words.len() >= 2 && words.len().is_multiple_of(2));
    let printed: usize = words
        .chunks(2)
        .map(|pair| pair[0].len().max(20) + pair[1].len() + 1)
        .sum();
    assert_eq!(
        heard(&mut world, &progs, id, "serverinfo", &[id]),
        [printed + PRINT_EXTRA]
    );
}

// spec QW-18.8: `snap` does nothing with no upload asked for
#[test]
fn snap_does_nothing_without_an_upload() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\b"]);
    assert_eq!(
        heard(&mut world, &progs, first(), "snap", &[first(), second()]),
        [REDIRECT, 0]
    );
}

// spec QW-13.11: `say` sends the words after the speaker's name to every spawned client, a
// quoted text without its quotes
#[test]
fn say_reaches_every_spawned_client() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 3);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\b");
    super::super::tests::connect(&mut world, &progs, third(), "\\name\\c");
    let ids = [first(), second(), third()];
    let said = print("a: hello  there\n");
    assert_eq!(
        heard(&mut world, &progs, first(), "say hello  there", &ids),
        [said + REDIRECT, said, 0]
    );
    let quoted = print("a: hi there\n");
    assert_eq!(
        heard(&mut world, &progs, first(), "say \"hi there\"", &ids),
        [quoted + REDIRECT, quoted, 0]
    );
    // `say` alone says nothing.
    assert_eq!(
        heard(&mut world, &progs, first(), "say", &ids),
        [REDIRECT, 0, 0]
    );
}

// spec QW-13.11: the fifth message within four seconds locks the speaker out for ten, and the
// next is told how long is left; a paused server checks neither
#[test]
fn say_floods_lock_the_speaker_out() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\b"]);
    let ids = [first(), second()];
    let said = print("a: x\n");
    for _ in 0..4 {
        assert_eq!(
            heard(&mut world, &progs, first(), "say x", &ids),
            [said + REDIRECT, said]
        );
    }
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [
            print("FloodProt: You can't talk for 10 seconds.\n") + REDIRECT,
            0
        ]
    );
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [print("You can't talk for 10 more seconds\n") + REDIRECT, 0]
    );
    world.builtins.paused = true;
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [said + REDIRECT, said]
    );
    world.builtins.paused = false;
    // Four seconds on, the lock still has six to run.
    frames(&mut world, &progs, 4 * 72 + 1);
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [print("You can't talk for 5 more seconds\n") + REDIRECT, 0]
    );
    // Past it, the messages said at the start are more than four seconds old.
    frames(&mut world, &progs, 6 * 72 + 1);
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [said + REDIRECT, said]
    );
}

// spec QW-23.8: the flood check takes the counts `floodprot` sets and tells `floodprotmsg`'s
// message; `floodprot` with no messages counted checks nothing
#[test]
fn say_floods_follow_floodprot() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\a", "\\name\\b"]);
    let ids = [first(), second()];
    let said = print("a: x\n");
    world.console("floodprot 2 4 3\nfloodprotmsg \"hush\"\n");
    world.execute_console(&progs);
    for _ in 0..2 {
        assert_eq!(
            heard(&mut world, &progs, first(), "say x", &ids),
            [said + REDIRECT, said]
        );
    }
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [print("FloodProt: hush\n") + REDIRECT, 0]
    );
    assert_eq!(
        heard(&mut world, &progs, first(), "say x", &ids),
        [print("You can't talk for 3 more seconds\n") + REDIRECT, 0]
    );
    world.builtins.quakeworld.floodprot.messages = 0;
    for _ in 0..12 {
        assert_eq!(
            heard(&mut world, &progs, first(), "say x", &ids),
            [said + REDIRECT, said]
        );
    }
}

// spec QW-13.11: `say_team` reaches the players of the speaker's userinfo team; a
// spectator's goes to the spectators, and with `sv_spectalk` 0 so does its `say`
#[test]
fn say_team_reaches_the_team() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(
        &progs,
        &[
            "\\name\\a\\team\\red",
            "\\name\\b\\team\\blue",
            "\\name\\s\\spectator\\1\\team\\red",
        ],
    );
    let ids = [first(), second(), third()];
    let said = print("(a): x\n");
    assert_eq!(
        heard(&mut world, &progs, first(), "say_team x", &ids),
        [said + REDIRECT, 0, 0]
    );
    heard(&mut world, &progs, second(), "setinfo team red", &ids);
    assert_eq!(
        heard(&mut world, &progs, first(), "say_team x", &ids),
        [said + REDIRECT, said, 0]
    );
    let spec = print("[SPEC] s: x\n");
    assert_eq!(
        heard(&mut world, &progs, third(), "say_team x", &ids),
        [0, 0, spec + REDIRECT]
    );
    let open = print("s: x\n");
    assert_eq!(
        heard(&mut world, &progs, third(), "say x", &ids),
        [open, open, open + REDIRECT]
    );
    assert!(world.cvar_set(&progs, "sv_spectalk", "0").unwrap());
    assert_eq!(
        heard(&mut world, &progs, third(), "say x", &ids),
        [0, 0, spec + REDIRECT]
    );
}

/// A world of one player `a` whose game has a file of 1000 bytes at `progs/big.mdl`, `maps/
/// loose.bsp` and `maps/packed.bsp`, the last in a pack, and an empty `sound/empty.wav`.
fn download_world(progs: &Progs<'_>) -> World {
    let models = checked_models();
    let files: crate::ModelFiles = Rc::new(move |name: &str| match name {
        "progs/big.mdl" | "maps/loose.bsp" | "maps/packed.bsp" => Some(vec![0; 1000]),
        "sound/empty.wav" => Some(Vec::new()),
        _ => models(name),
    });
    let options = LoadOptions {
        packed_files: BTreeSet::from(["maps/packed.bsp".to_owned()]),
        ..LoadOptions::default()
    };
    let mut world = settled_with(progs, 1, files, options);
    sign_on(&mut world, progs, first(), "\\name\\a");
    world
}

fn download_of(world: &World) -> Option<Download> {
    world
        .builtins
        .messages
        .clients
        .get(first())
        .and_then(ClientSlot::quake_world)
        .and_then(|state| state.download.clone())
}

/// `svc_download`'s command, short and percent.
const DOWNLOAD: usize = 4;

// spec QW-13.12: a file is sent 768 bytes a chunk, the first at `download` and each next at
// `nextdl`, and closed once all of it went; its name is lowercased after the checks
#[test]
fn download_sends_a_file_in_chunks() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = download_world(&progs);
    let id = first();
    assert_eq!(
        heard(&mut world, &progs, id, "download progs/big.mdl", &[id]),
        [DOWNLOAD + 768 + REDIRECT]
    );
    assert_eq!(
        download_of(&world),
        Some(Download {
            file: vec![0; 1000],
            count: 768
        })
    );
    assert_eq!(
        heard(&mut world, &progs, id, "nextdl", &[id]),
        [DOWNLOAD + 232 + REDIRECT]
    );
    assert_eq!(download_of(&world), None);
    assert_eq!(heard(&mut world, &progs, id, "nextdl", &[id]), [REDIRECT]);
    // An empty file is one chunk of nothing.
    assert_eq!(
        heard(&mut world, &progs, id, "download sound/empty.wav", &[id]),
        [DOWNLOAD + REDIRECT]
    );
    assert_eq!(download_of(&world), None);
    // Lowercased: the checks see the name as sent.
    assert!(
        world
            .cvar_set(&progs, "allow_download_models", "0")
            .unwrap()
    );
    assert_eq!(
        heard(&mut world, &progs, id, "download PROGS/BIG.MDL", &[id]),
        [DOWNLOAD + 768 + REDIRECT]
    );
    // A refusal leaves the download being sent open; a new download closes it.
    assert_eq!(
        heard(&mut world, &progs, id, "download progs/big.mdl", &[id]),
        [DOWNLOAD + REDIRECT]
    );
    assert!(download_of(&world).is_some());
    assert_eq!(
        heard(&mut world, &progs, id, "download sound/none.wav", &[id]),
        [DOWNLOAD + REDIRECT]
    );
    assert_eq!(download_of(&world), None);
}

// spec QW-13.12: a name with `..`, starting with `.` or `/`, outside a directory, of a kind
// its setting refuses, missing, or a map found in a pack is refused with `svc_download` -1;
// `allow_download_maps` 0 refuses only the name `maps/`
#[test]
fn download_refuses_what_its_checks_refuse() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = download_world(&progs);
    let id = first();
    let refused = [DOWNLOAD + REDIRECT];
    for name in [
        "",
        "big.mdl",
        "progs/../big.mdl",
        ".progs/big.mdl",
        "/progs/big.mdl",
        "progs/none.mdl",
        "maps/packed.bsp",
    ] {
        assert_eq!(
            heard(&mut world, &progs, id, &format!("download {name}"), &[id]),
            refused,
            "{name}"
        );
        assert_eq!(download_of(&world), None, "{name}");
    }
    assert!(world.cvar_set(&progs, "allow_download_maps", "0").unwrap());
    assert_eq!(
        heard(&mut world, &progs, id, "download maps/loose.bsp", &[id]),
        [DOWNLOAD + 768 + REDIRECT]
    );
    for (setting, name) in [
        ("allow_download_models", "progs/big.mdl"),
        ("allow_download_sounds", "sound/empty.wav"),
        ("allow_download_skins", "skins/base.pcx"),
        ("allow_download", "maps/loose.bsp"),
    ] {
        assert!(world.cvar_set(&progs, setting, "0").unwrap());
        assert_eq!(
            heard(&mut world, &progs, id, &format!("download {name}"), &[id]),
            refused,
            "{setting}"
        );
    }
}

/// The entity value of `world`'s field `name` of edict `ent`, and of edict `of`.
fn goal(world: &mut World, progs: &Progs<'_>, ent: usize, of: usize) -> (i32, i32) {
    let call = SimCall::frame(&mut world.machine, progs, &mut world.builtins);
    (call.entity_raw(ent, "goalentity"), call.value_of(of))
}

fn spec_track(world: &World, id: ClientId) -> Option<ClientId> {
    world
        .builtins
        .messages
        .clients
        .get(id)
        .and_then(ClientSlot::quake_world)
        .and_then(|state| state.spec_track)
}

// spec QW-13.13: a spectator's `ptrack <n>` follows a spawned player, its `goalentity` the
// player's edict; any other `n` is refused and follows no one, as `ptrack` alone does; a
// player's `ptrack` does nothing
#[test]
fn ptrack_follows_a_spawned_player() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 3);
    sign_on(&mut world, &progs, first(), "\\name\\s\\spectator\\1");
    sign_on(&mut world, &progs, second(), "\\name\\a");
    super::super::tests::connect(&mut world, &progs, third(), "\\name\\c");
    let (s, a) = (first(), second());
    assert_eq!(heard(&mut world, &progs, s, "ptrack 1", &[s]), [REDIRECT]);
    assert_eq!(spec_track(&world, s), Some(a));
    let (field, player) = goal(&mut world, &progs, s.edict(), a.edict());
    assert_eq!(field, player);
    let invalid = [print("Invalid client to track\n") + REDIRECT];
    // Itself a spectator, a client not spawned, a free slot, and numbers past the slots.
    for n in ["0", "2", "5", "-1", "32"] {
        heard(&mut world, &progs, s, "ptrack 1", &[s]);
        assert_eq!(
            heard(&mut world, &progs, s, &format!("ptrack {n}"), &[s]),
            invalid,
            "{n}"
        );
        assert_eq!(spec_track(&world, s), None);
        assert_eq!(goal(&mut world, &progs, s.edict(), 0), (0, 0));
    }
    heard(&mut world, &progs, s, "ptrack 1", &[s]);
    assert_eq!(heard(&mut world, &progs, s, "ptrack", &[s]), [REDIRECT]);
    assert_eq!(spec_track(&world, s), None);
    // A player's is ignored.
    assert_eq!(heard(&mut world, &progs, a, "ptrack 0", &[a]), [REDIRECT]);
    assert_eq!(spec_track(&world, a), None);
    let (field, world_edict) = goal(&mut world, &progs, a.edict(), 0);
    assert_eq!(field, world_edict);
}

// spec QW-13.13: a tracking spectator is sent the tracked player's stats, the player though
// it could not see it, and the player's weapon frame
#[test]
fn a_tracking_spectator_sees_the_players_stats_and_weapon_frame() {
    let bytes = progs_bytes();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = signed_on(&progs, &["\\name\\s\\spectator\\1", "\\name\\a"]);
    let (s, a) = (first(), second());
    let set = |world: &mut World, field: &str, value: f32| {
        SimCall::frame(&mut world.machine, &progs, &mut world.builtins).set_float(
            a.edict(),
            field,
            value,
        );
    };
    set(&mut world, "health", 300.0);
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(link(&world, s).stats[0], 0, "its own health");
    let (untracked, _) = datagram(&mut world, &progs, s);
    set(&mut world, "weaponframe", 3.0);
    assert_eq!(datagram(&mut world, &progs, s).0, untracked);
    heard(&mut world, &progs, s, "ptrack 1", &[s]);
    frames(&mut world, &progs, REPLY_FRAMES);
    assert_eq!(link(&world, s).stats[0], 300, "the tracked player's health");
    let (tracked, _) = datagram(&mut world, &progs, s);
    set(&mut world, "weaponframe", 0.0);
    let (tracked_still, _) = datagram(&mut world, &progs, s);
    assert_eq!(tracked, tracked_still + 1);
    // The spectator, in no leaf, sees no player but the one it tracks: its `svc_playerinfo`
    // of 11 bytes, its model (the fixture's player has none), the time and a command of 2.
    assert_eq!(tracked_still, untracked + 11 + 1 + 1 + 2);
}
