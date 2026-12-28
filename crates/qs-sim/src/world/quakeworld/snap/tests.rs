// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::rc::Rc;

use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{
    PRINT_EXTRA, checked_models, first, link, quake_world_progs, second, settled_with, sign_on,
};
use super::super::{FileRefused, Files, MemoryFiles, ServerFiles};
use crate::World;
use crate::clients::{ClientId, ClientSlot, QuakeWorldClient};
use crate::messages::PRINT_HIGH;
use crate::protocol::quakeworld::{CLC_UPLOAD, SVC_STUFFTEXT};
use crate::world::{ClientCommand, LoadOptions};

/// The second client's userinfo: a player.
const PLAYER_B: &str = "\\name\\b";
/// The second client's userinfo: a spectator.
const SPECTATOR_B: &str = "\\name\\b\\spectator\\1";

/// A world of two players, `a` and the second signed on with `userinfo`, writing its
/// screenshots to `files`.
fn world_with(progs: &Progs<'_>, files: Rc<dyn ServerFiles>, userinfo: &str) -> World {
    let options = LoadOptions {
        files: Files::new(files),
        ..LoadOptions::default()
    };
    let mut world = settled_with(progs, 2, checked_models(), options);
    sign_on(&mut world, progs, first(), "\\name\\a");
    sign_on(&mut world, progs, second(), userinfo);
    for id in [first(), second()] {
        world.link_mut(id).unwrap().netchan.message.clear();
    }
    drop(world.take_console_output());
    world
}

/// The lines `text` prints run on the host's console.
fn run(world: &mut World, progs: &Progs<'_>, text: &str) -> Vec<String> {
    world.console(text);
    world.console("\n");
    world.execute_console(progs);
    printed(world)
}

/// The lines the world printed on the host's console since the last call.
fn printed(world: &mut World) -> Vec<String> {
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

fn state(world: &World, id: ClientId) -> &QuakeWorldClient {
    world
        .server
        .clients
        .get(id)
        .and_then(ClientSlot::quake_world)
        .unwrap()
}

/// `svc_stufftext` and `text` with its NUL.
fn stuffed(text: &[u8]) -> Vec<u8> {
    let mut bytes = vec![SVC_STUFFTEXT];
    bytes.extend_from_slice(text);
    bytes.push(0);
    bytes
}

/// `clc_upload` of `data` with `percent`.
fn upload(data: &[u8], percent: u8) -> Vec<u8> {
    let mut msg = vec![CLC_UPLOAD];
    msg.extend_from_slice(&u16::try_from(data.len()).unwrap().to_le_bytes());
    msg.push(percent);
    msg.extend_from_slice(data);
    msg
}

/// Client `id`'s reliable message, then emptied.
fn reliable(world: &mut World, id: ClientId) -> Vec<u8> {
    let data = link(world, id).netchan.message.data().to_vec();
    world.link_mut(id).unwrap().netchan.message.clear();
    data
}

// spec QW-18.2: `snap` takes one userid; the client in use with it is stuffed `cmd snap` and
// its upload named the first of `<gamedirfile>/snap/<uid>-00.pcx` to `-99` not there, the two
// directories made; with all 100 there or no such client, nothing is asked
#[test]
fn snap_asks_the_client_for_the_next_free_file() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let mut world = world_with(&progs, files.clone(), PLAYER_B);
    let uid = state(&world, first()).userid;
    assert_eq!(run(&mut world, &progs, "snap"), ["Usage:  snap <userid>"]);
    assert_eq!(
        run(&mut world, &progs, "snap 1 2"),
        ["Usage:  snap <userid>"]
    );
    assert_eq!(run(&mut world, &progs, "snap 99"), ["userid not found"]);
    assert!(reliable(&mut world, first()).is_empty());

    assert_eq!(files.create(&format!("qw/snap/{uid}-00.pcx")), Ok(()));
    assert_eq!(
        run(&mut world, &progs, &format!("snap {uid}")),
        [format!("Requesting snap from user {uid}...")]
    );
    assert!(files.has_dir("qw") && files.has_dir("qw/snap"));
    assert_eq!(
        state(&world, first()).uploadfn.as_deref(),
        Some(format!("qw/snap/{uid}-01.pcx").as_str())
    );
    assert_eq!(reliable(&mut world, first()), stuffed(b"cmd snap"));
    assert!(reliable(&mut world, second()).is_empty());

    for i in 0..100 {
        assert_eq!(files.create(&format!("qw/snap/{uid}-{i:02}.pcx")), Ok(()));
    }
    assert_eq!(
        run(&mut world, &progs, &format!("snap {uid}")),
        ["Snap: Couldn't create a file, clean some out."]
    );
    assert!(reliable(&mut world, first()).is_empty());
}

// spec QW-18.2: `snapall` asks every connected or spawned player, not a spectator
#[test]
fn snapall_asks_every_player() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), SPECTATOR_B);
    let uid = state(&world, first()).userid;
    assert_eq!(
        run(&mut world, &progs, "snapall"),
        [format!("Requesting snap from user {uid}...")]
    );
    assert_eq!(reliable(&mut world, first()), stuffed(b"cmd snap"));
    assert!(reliable(&mut world, second()).is_empty(), "a spectator");

    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), PLAYER_B);
    assert_eq!(run(&mut world, &progs, "snapall").len(), 2);
}

// spec QW-18.3: an upload asked for creates its file on the first chunk, writes each chunk,
// stuffs `nextul` until the chunk of 100 percent, which closes it; the file name stays, and the
// next upload empties the file again
// spec QW-11.6: `clc_upload` reads its size, percent and bytes
#[test]
fn an_upload_is_written_to_the_file_snap_named() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let mut world = world_with(&progs, files.clone(), PLAYER_B);
    let uid = state(&world, first()).userid;
    run(&mut world, &progs, &format!("snap {uid}"));
    drop(reliable(&mut world, first()));
    let path = format!("qw/snap/{uid}-00.pcx");

    world
        .execute_client_message(&progs, first(), &upload(&[1, 2, 3], 50))
        .unwrap();
    assert_eq!(
        printed(&mut world),
        [format!("Receiving {path} from {uid}...")]
    );
    assert_eq!(files.file(&path).unwrap(), [1, 2, 3]);
    assert_eq!(reliable(&mut world, first()), stuffed(b"nextul\n"));
    assert_eq!(
        state(&world, first()).upload.as_deref(),
        Some(path.as_str())
    );

    world
        .execute_client_message(&progs, first(), &upload(&[4, 5], 100))
        .unwrap();
    assert_eq!(printed(&mut world), [format!("{path} upload completed.")]);
    assert_eq!(files.file(&path).unwrap(), [1, 2, 3, 4, 5]);
    assert!(reliable(&mut world, first()).is_empty());
    assert_eq!(state(&world, first()).upload, None);
    assert_eq!(
        state(&world, first()).uploadfn.as_deref(),
        Some(path.as_str())
    );

    // `uploadfn` stays: the next upload opens the same file again.
    world
        .execute_client_message(&progs, first(), &upload(&[9], 100))
        .unwrap();
    assert_eq!(files.file(&path).unwrap(), [9]);

    // spec QW-18.3: bytes past the end of the message are not there to write; a negative size
    // writes and passes over nothing
    world
        .execute_client_message(&progs, first(), &[CLC_UPLOAD, 10, 0, 50, 7, 8])
        .unwrap();
    world
        .execute_client_message(&progs, first(), &[CLC_UPLOAD, 0xff, 0xff, 50])
        .unwrap();
    assert_eq!(
        files.file(&path).unwrap(),
        [7, 8],
        "made again after the last closed it"
    );
    assert_eq!(
        reliable(&mut world, first()),
        [stuffed(b"nextul\n"), stuffed(b"nextul\n")].concat()
    );

    // spec QW-18.3: `Con_DPrintf ("UPLOAD: %d received\n", size)` with `developer` set
    world
        .server
        .builtins
        .engine_mut()
        .cvars
        .set("developer", "1");
    drop(printed(&mut world));
    world
        .execute_client_message(&progs, first(), &upload(&[7, 7], 100))
        .unwrap();
    assert!(printed(&mut world).contains(&"UPLOAD: 2 received".to_owned()));
}

/// Files that cannot be created.
struct ReadOnly;

impl ServerFiles for ReadOnly {
    fn exists(&self, _path: &str) -> bool {
        false
    }
    fn make_dir(&self, _path: &str) {}
    fn create(&self, _path: &str) -> Result<(), FileRefused> {
        Err(FileRefused)
    }
    fn append(&self, _path: &str, _bytes: &[u8]) {}
    fn rename(&self, _from: &str, _to: &str) -> Result<(), FileRefused> {
        Err(FileRefused)
    }
}

// spec QW-18.3: a file that cannot be created is said on the console, `stopul` stuffed and the
// upload forgotten, so the next chunk is denied
#[test]
fn an_upload_that_cannot_be_written_is_stopped() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(ReadOnly), PLAYER_B);
    let uid = state(&world, first()).userid;
    run(&mut world, &progs, &format!("snap {uid}"));
    drop(reliable(&mut world, first()));
    world
        .execute_client_message(&progs, first(), &upload(&[1], 50))
        .unwrap();
    assert_eq!(
        printed(&mut world),
        [format!("Can't create qw/snap/{uid}-00.pcx")]
    );
    assert_eq!(reliable(&mut world, first()), stuffed(b"stopul"));
    assert_eq!(state(&world, first()).uploadfn, None);
    world
        .execute_client_message(&progs, first(), &upload(&[1], 50))
        .unwrap();
    let mut denied = vec![8, u8::try_from(PRINT_HIGH).unwrap()];
    denied.extend_from_slice(b"Upload denied\n\0");
    denied.extend_from_slice(&stuffed(b"stopul"));
    assert_eq!(reliable(&mut world, first()), denied);
}

// spec QW-18.8: a client's `snap` with an upload asked for forgets it and tells everyone it
// refused, its open file left as it is; with none it does nothing; a drop closes both
#[test]
fn a_client_may_refuse_a_snap() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let files = Rc::new(MemoryFiles::default());
    let mut world = world_with(&progs, files, PLAYER_B);
    let uid = state(&world, first()).userid;
    run(&mut world, &progs, &format!("snap {uid}"));
    world
        .execute_client_message(&progs, first(), &upload(&[1], 50))
        .unwrap();
    drop(reliable(&mut world, first()));
    world
        .execute_user_command(&progs, first(), b"snap")
        .unwrap();
    let refused = b"a refused remote screenshot\n";
    let heard = reliable(&mut world, second());
    assert_eq!(heard.len(), refused.len() + PRINT_EXTRA);
    assert!(heard.windows(refused.len()).any(|w| w == refused));
    assert_eq!(state(&world, first()).uploadfn, None);
    assert!(state(&world, first()).upload.is_some(), "left open");

    world
        .execute_user_command(&progs, first(), b"snap")
        .unwrap();
    assert!(reliable(&mut world, second()).is_empty());

    run(&mut world, &progs, &format!("snap {uid}"));
    world
        .execute_user_command(&progs, first(), b"drop")
        .unwrap();
    let dropped = state(&world, first());
    assert_eq!(
        (dropped.uploadfn.as_ref(), dropped.upload.as_ref()),
        (None, None)
    );
    assert!(dropped.download.is_none());
}

/// What the first client's console forwarded to the server since the last call.
fn forwarded(world: &mut World) -> Vec<Vec<u8>> {
    let slot = world.server.clients.get_mut(first()).unwrap();
    core::mem::take(&mut slot.commands)
}

// spec QW-18.1: the client's `scr_allowsnap` is 1 and not archived; `nextul`, `stopul` and
// `cmd snap` in any case are the client's, while `snap` on the host's console is the
// operator's
#[test]
fn the_clients_snap_commands_are_its_own() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_with(&progs, Rc::new(MemoryFiles::default()), PLAYER_B);
    assert_eq!(world.setting("scr_allowsnap"), Some(1.0));
    run(&mut world, &progs, "scr_allowsnap 0");
    assert!(!world.archived_settings().contains("scr_allowsnap"));
    drop(world.take_client_commands());
    let printed = run(&mut world, &progs, "nextul; stopul; cmd snap; CMD SNAP");
    assert!(printed.is_empty(), "{printed:?}");
    assert_eq!(
        world.take_client_commands(),
        [
            ClientCommand::NextUpload,
            ClientCommand::StopUpload,
            ClientCommand::RemoteScreenshot,
            ClientCommand::RemoteScreenshot,
        ]
    );
    assert!(
        world.take_client_text(first()).is_empty(),
        "nothing forwarded"
    );
    assert_eq!(run(&mut world, &progs, "snap"), ["Usage:  snap <userid>"]);
    assert!(world.take_client_commands().is_empty());
    run(&mut world, &progs, "cmd snapshot");
    assert_eq!(forwarded(&mut world), [b"snapshot".to_vec()]);
}
