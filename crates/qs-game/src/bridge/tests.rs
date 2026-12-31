// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{GenericFilePath, Stream, ToFsName as _};

use qs_bridge::{Answer, Capabilities, Host, HostInfo, Id, read_frame, write_frame};
use serde_json::{Value, json};

use qs_client::{Client, Models};

use super::Bridge;
use crate::game::Game;
use crate::game::tests::game_with;

struct Fake;

impl Host for Fake {
    fn info(&self) -> HostInfo {
        HostInfo {
            name: "fake".to_owned(),
            version: "0".to_owned(),
            engine: "test".to_owned(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::of(["pause"])
    }

    fn call(&mut self, _id: &Id, _method: &str, _params: &Value) -> Answer {
        Answer::Now(Ok(json!({})))
    }

    fn shutdown(&mut self) {}
}

/// The tests' sockets so far, for a name of each test's own.
static SOCKETS: AtomicUsize = AtomicUsize::new(0);

/// A socket or named pipe name of this test's own (BRIDGE-1.1).
fn socket_path() -> PathBuf {
    let name = format!(
        "quakec-engine-{}-{}",
        std::process::id(),
        SOCKETS.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    }
}

/// A bridge listening at a path of its own, and a client connected to it.
fn connected() -> (Bridge, Stream) {
    let path = socket_path();
    let at = path.clone();
    let host = std::thread::spawn(move || Bridge::listen(&at).unwrap());
    let client = loop {
        let name = path.as_os_str().to_fs_name::<GenericFilePath>().unwrap();
        if let Ok(stream) = Stream::connect(name) {
            break stream;
        }
        std::thread::yield_now();
    };
    (host.join().unwrap(), client)
}

/// The IDE's end of a connection, reading every frame the host sends on a thread of its own as
/// the bridge client does: a Windows named pipe holds 512 bytes, so a host's write that no one
/// reads waits for ever, and a test that wrote and then read on one thread would hang once an
/// answer outgrew the pipe.
struct Ide {
    stream: Arc<Stream>,
    frames: Receiver<Value>,
}

impl Ide {
    fn reading(stream: Stream) -> Self {
        let stream = Arc::new(stream);
        let (sender, frames) = channel();
        let read = Arc::clone(&stream);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(&*read);
            while let Ok(Some(content)) = read_frame(&mut reader) {
                if sender
                    .send(serde_json::from_slice(&content).unwrap())
                    .is_err()
                {
                    break;
                }
            }
        });
        Self { stream, frames }
    }

    fn write(&self, content: &[u8]) {
        write_frame(&mut &*self.stream, content).unwrap();
    }

    fn send(&self, value: &Value) {
        self.write(value.to_string().as_bytes());
    }

    fn receive(&self) -> Value {
        self.frames.recv().unwrap()
    }
}

/// A bridge listening at a path of its own, and the IDE connected to it.
fn pair() -> (Bridge, Ide) {
    let (bridge, stream) = connected();
    (bridge, Ide::reading(stream))
}

// spec BRIDGE-1.1: the host serves one client; a second connection is closed at once
#[test]
fn a_second_client_is_turned_away() {
    let path = socket_path();
    let at = path.clone();
    let host = std::thread::spawn(move || Bridge::listen(&at).unwrap());
    let connect = || loop {
        let name = path.as_os_str().to_fs_name::<GenericFilePath>().unwrap();
        if let Ok(stream) = Stream::connect(name) {
            break stream;
        }
        std::thread::yield_now();
    };
    let first = connect();
    let _bridge = host.join().unwrap();
    let second = connect();
    assert!(
        read_frame(&mut BufReader::new(&second)).unwrap().is_none(),
        "closed"
    );
    drop(first);
}

/// Answers the next thing the client sent.
fn settle(bridge: &mut Bridge) {
    bridge.handle_next(&mut Fake);
}

// spec BRIDGE-1.2, BRIDGE-2.2: a framed initialize is answered in a frame; events are sent
// only after it
#[test]
fn a_client_initializes_and_then_hears_events() {
    let (mut bridge, client) = pair();
    bridge.event("console/line", json!({ "text": "before", "level": "info" }));
    client.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": { "protocolVersion": "3.0", "client": { "name": "t" } } }));
    settle(&mut bridge);
    let answer = client.receive();
    assert_eq!(answer["id"], 1);
    assert_eq!(answer["result"]["capabilities"]["pause"], true);
    bridge.event("console/line", json!({ "text": "after", "level": "info" }));
    let line = client.receive();
    assert_eq!(line["method"], "console/line");
    assert_eq!(
        line["params"]["text"], "after",
        "the event before initialize was not sent"
    );
}

// spec BRIDGE-1.4: content that is not JSON is answered with -32700 and a null id, and the
// session goes on
#[test]
fn an_unreadable_message_is_answered_and_the_session_goes_on() {
    let (mut bridge, client) = pair();
    client.write(b"{not json");
    settle(&mut bridge);
    let answer = client.receive();
    assert_eq!(answer["error"]["code"], -32700);
    assert_eq!(answer["id"], Value::Null);
    assert!(bridge.is_open());
}

// spec BRIDGE-1.1: the host's bridge closes when the client's connection closes
#[test]
fn the_bridge_closes_with_the_client() {
    let (mut bridge, client) = connected();
    drop(client);
    settle(&mut bridge);
    assert!(!bridge.is_open());
    assert!(!bridge.poll(&mut Fake));
}

// spec BRIDGE-2.25: initialize with another major closes the connection
#[test]
fn another_major_closes_the_bridge() {
    let (mut bridge, client) = pair();
    client.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": { "protocolVersion": "9.0", "client": { "name": "t" } } }));
    settle(&mut bridge);
    assert_eq!(client.receive()["error"]["code"], -32001);
    assert!(!bridge.is_open());
}

// No spec statement: L-171: while the player's client signs on to a running level, the
// client's initialize waits, up to SIGNON_ROUNDS rounds, so Play answers once the game can be
// seen; a paused game, a game with no level, or a session already initialized waits for nothing
#[test]
fn initialize_waits_for_the_players_client_to_sign_on() {
    use qs_client::{Client, MissionPacks};

    use super::{SIGNON_ROUNDS, Signon};
    use crate::game::tests::game_with;

    let (mut game, _) = game_with("");
    let signing = Client::new(MissionPacks::Standard);
    assert_eq!(Signon::of(&game, &signing), Signon::Going);
    let (mut bridge, _client) = pair();
    // While it holds, the host keeps running until the client asks it to stop.
    assert!(bridge.serve(&mut game, &signing).unwrap());
    for _ in 1..SIGNON_ROUNDS {
        assert!(bridge.holds(Signon::of(&game, &signing)));
    }
    assert!(
        !bridge.holds(Signon::Going),
        "a client that never signs on is answered"
    );
    assert!(!bridge.holds(Signon::Done));
    let (mut held, _client) = pair();
    let (mut stopping, _) = game_with("");
    Host::shutdown(&mut stopping);
    assert!(
        !held.serve(&mut stopping, &signing).unwrap(),
        "a stop asked for while it holds ends the host"
    );
    game.start_paused();
    assert_eq!(
        Signon::of(&game, &signing),
        Signon::Done,
        "a paused game cannot sign on"
    );
    let (mut stopped, _) = game_with("");
    stopped.shut_down_server();
    assert_eq!(Signon::of(&stopped, &signing), Signon::Done);
    let (mut initialized, client) = pair();
    client.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": { "protocolVersion": "3.0", "client": { "name": "t" } } }));
    settle(&mut initialized);
    assert!(!initialized.holds(Signon::Going), "only initialize waits");
}

/// One host frame at 1/72 of a second.
const FRAME: f64 = 1.0 / 72.0;
/// The frames of one of the client's 5-second resends, `CL_CheckForResend`'s, at [`FRAME`].
const RESEND_FRAMES: usize = 5 * 72;

/// A QuakeWorld game on the floor and the player's client, through id's handshake and not yet
/// signed on.
fn quake_world_connected() -> (Game, Client) {
    use qs_client::MissionPacks;
    use qs_sim::{LoadOptions, World};

    use crate::game::Reporting;
    use crate::game::tests::{floor, quake_world_progs};
    use crate::seats::Loopback;

    let bytes = quake_world_progs();
    let progs = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    let map = floor(b"{\n\"classname\" \"worldspawn\"\n}\n");
    let checksum2 = map.map_checksums().checksum2;
    let files: qs_sim::ModelFiles = std::rc::Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    });
    let options = LoadOptions {
        profile: qc_progs::GameProfile::own(qc_progs::Game::QuakeWorld),
        ..LoadOptions::default()
    };
    let mut world = World::load(&progs, "test", &map, files, options).unwrap();
    world.settle(&progs).unwrap();
    let mut client = Client::quake_world(
        MissionPacks::Standard,
        checksum2,
        qs_sim::NetAdr::local_client(0).1,
    );
    let handshake = Loopback::FIRST
        .handshake(&mut world, &progs, &mut client)
        .unwrap();
    let mut game = Game::new(world, bytes.clone(), Reporting::Bridge);
    Loopback::FIRST.answer(game.world_mut(), &handshake);
    (game, client)
}

/// A host frame of `game` and its QuakeWorld `client`, the client's models described by
/// `models`.
fn quake_world_frame(game: &mut Game, client: &mut Client, models: &mut dyn Models) {
    use crate::rand::Rand;
    use crate::seats::Loopback;

    game.frame(FRAME);
    let events = Loopback::FIRST
        .exchange(game.world_mut(), client, FRAME, (models, &mut Rand::new()))
        .unwrap();
    Loopback::FIRST.answer(game.world_mut(), &events);
}

// spec QW-14.2: the host's QuakeWorld client is signed on, `ca_active`, once it read the first
// frame after its signon; it signs on over the loopback within one of its 5-second resends, and
// the bridge's initialize then waits no longer (L-190)
#[test]
fn a_quake_world_client_signs_on_within_one_resend() {
    use super::Signon;
    use crate::game::tests::Brushes;

    let (mut game, mut client) = quake_world_connected();
    assert!(!client.signed_on(), "not before its frames");
    assert_eq!(Signon::of(&game, &client), Signon::Going);
    let mut frames = 0;
    while !client.signed_on() {
        assert!(frames < RESEND_FRAMES, "not signed on in {frames} frames");
        quake_world_frame(&mut game, &mut client, &mut Brushes);
        frames += 1;
    }
    assert_eq!(Signon::of(&game, &client), Signon::Done);
}

/// Every model a brush's but the player's, which is not found.
struct NoPlayer;

impl qs_client::Models for NoPlayer {
    fn describe(&mut self, name: &str) -> Option<qs_client::ModelInfo> {
        (name != "progs/player.mdl").then(qs_client::ModelInfo::brush)
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

// spec CLIENT-12.4: a QuakeWorld client that could not load a model of its server's list while
// the bridge's initialize waits for it stops the host with Quake's `client: Model <name> not
// found`; once the client has initialized, the host runs on
#[test]
fn a_quake_world_model_not_found_stops_the_host_as_quakes() {
    use crate::Error;

    let (mut game, mut client) = quake_world_connected();
    let mut frames = 0;
    while client.missing_model().is_none() {
        assert!(frames < RESEND_FRAMES, "the model was never looked for");
        quake_world_frame(&mut game, &mut client, &mut NoPlayer);
        frames += 1;
    }
    assert!(!client.signed_on());
    let (mut bridge, _client) = pair();
    let served = bridge.serve(&mut game, &client);
    assert!(
        matches!(&served, Err(Error::Load(message)) if message == "client: Model progs/player.mdl not found"),
        "{served:?}"
    );
    let (mut initialized, ide) = pair();
    ide.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": { "protocolVersion": "3.0", "client": { "name": "t" } } }));
    settle(&mut initialized);
    assert!(initialized.serve(&mut game, &client).unwrap());
}

// spec AGPLAY-2.1: `state` is answered once the player's client has read the frame's
// messages, with the digest read from it, and the bridge sends it as it is next served
#[test]
fn state_is_sent_once_the_client_has_read() {
    let (mut game, _session) = game_with("");
    let mut client = Client::new(qs_client::MissionPacks::Standard);
    let (mut bridge, ide) = pair();
    ide.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                 "params": { "protocolVersion": "3.0", "client": { "name": "t" } } }));
    bridge.handle_next(&mut game);
    assert_eq!(ide.receive()["id"], 1);
    ide.send(&json!({ "jsonrpc": "2.0", "id": 2, "method": "state", "params": { "radius": 64 } }));
    bridge.handle_next(&mut game);
    assert!(
        game.take_responses().is_empty(),
        "nothing is answered before the read"
    );
    game.answer_play(&mut client);
    assert!(bridge.serve(&mut game, &client).unwrap());
    let answer = ide.receive();
    assert_eq!(answer["id"], 2);
    assert_eq!(answer["result"]["level"]["map"], game.world().map());
}
