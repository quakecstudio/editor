// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::collections::BTreeMap;
use std::rc::Rc;

use qc_builtins::info::{InfoString, MAX_INFO_STRING};
use qs_sim::quakeworld_client::NetAdr;

use qs_sim::protocol::quakeworld::{
    PROTOCOL_VERSION, SVC_DOWNLOAD, SVC_MODELLIST, SVC_SERVERDATA, SVC_SOUNDLIST, SVC_STUFFTEXT,
};
use qs_sim::{FileRefused, Files, MemoryFiles, ServerFiles};

use super::super::tests::{AnyModel, MAP_CHECK, Msg, NoRand, QPORT, commands, list, packet, qw};
use super::DownloadType;
use crate::client::quakeworld::Stage;
use crate::client::{Client, Event, MissionPacks, ParseError};
use crate::models::{ModelInfo, Models};

/// The install the tests' clients read: every file there, `AnyModel`'s models, but those
/// `absent` names, and `files` read as given.
#[derive(Default)]
pub(in crate::client::quakeworld) struct Disk {
    pub(in crate::client::quakeworld) absent: Vec<&'static str>,
    pub(in crate::client::quakeworld) files: BTreeMap<String, Vec<u8>>,
}

impl Models for Disk {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        if self.absent.contains(&name) {
            return None;
        }
        AnyModel.describe(name)
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        if self.absent.contains(&name) {
            return None;
        }
        Some(self.files.get(name).cloned().unwrap_or_default())
    }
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

/// Reads `msg` as one packet with `disk` the install.
pub(in crate::client::quakeworld) fn read_with(
    client: &mut Client,
    disk: &mut Disk,
    msg: Msg,
) -> Result<Vec<Event>, ParseError> {
    let packet = packet(client, msg);
    client.frame(0.0, &[packet], disk, &mut NoRand)
}

/// A client writing to `files` under the base directory `base`.
fn client_on(files: Rc<dyn ServerFiles>) -> Client {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    client.set_files(Files::new(files), "base");
    client
}

/// `svc_serverdata` for slot 0 naming the game directory `gamedir`.
pub(in crate::client::quakeworld) fn serverdata_in(gamedir: &str) -> Msg {
    let mut msg = Msg::default()
        .byte(SVC_SERVERDATA)
        .long(PROTOCOL_VERSION)
        .long(1)
        .string(gamedir)
        .byte(0)
        .string("The Room");
    for var in 0..10_u8 {
        msg = msg.float(f32::from(var));
    }
    msg
}

/// A chunk of a download: its size, percent and bytes.
fn chunk(bytes: &[u8], percent: u8) -> Msg {
    let mut msg = Msg::default()
        .byte(SVC_DOWNLOAD)
        .short(i16::try_from(bytes.len()).unwrap())
        .byte(percent);
    msg.0.extend(bytes);
    msg
}

/// What the events printed, each print a line.
pub(in crate::client::quakeworld) fn printed(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Print(text) => Some(String::from_utf8_lossy(text).into_owned()),
            _ => None,
        })
        .collect()
}

// spec QW-24.2: a file not on the search path is asked for, written under its name to the
// first `.` and `.tmp`, and the list goes on from the next entry once it is whole
// spec QW-24.3: `Sound_NextDownload` checks each sound under `sound/` before the model list
// spec QW-24.4: each chunk is written and the next asked for with `nextdl`; the last renames
// the file to its own name
#[test]
fn a_missing_sound_is_downloaded_before_the_model_list() {
    let memory = Rc::new(MemoryFiles::default());
    let mut client = client_on(memory.clone());
    let mut disk = Disk {
        absent: vec!["sound/a.wav"],
        ..Disk::default()
    };
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    let events = read_with(
        &mut client,
        &mut disk,
        list(SVC_SOUNDLIST, 0, &["a.wav", "b.wav"], 0),
    )
    .unwrap();
    assert_eq!(
        printed(&events),
        ["Checking sounds...\n", "Downloading sound/a.wav...\n"]
    );
    assert_eq!(commands(&events), ["download sound/a.wav"]);
    assert_eq!(qw(&client).download.tempname, "sound/a.tmp");
    let events = read_with(&mut client, &mut disk, chunk(b"RIFF", 50)).unwrap();
    assert_eq!(commands(&events), ["nextdl"]);
    assert!(memory.has_dir("base/qw/sound"));
    assert_eq!(memory.file("base/qw/sound/a.tmp").unwrap(), b"RIFF");
    assert_eq!(client.download_progress(), Some(("sound/a.wav", 50)));
    disk.absent.clear();
    let events = read_with(&mut client, &mut disk, chunk(b"data", 100)).unwrap();
    assert_eq!(memory.file("base/qw/sound/a.wav").unwrap(), b"RIFFdata");
    assert_eq!(memory.file("base/qw/sound/a.tmp"), None);
    assert_eq!(client.download_progress(), None);
    assert_eq!(commands(&events), ["modellist 1 0"]);
}

// spec QW-24.4: a size of -1 is "File not found." and the list goes on
#[test]
fn a_file_the_server_has_not_is_passed_over() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk {
        absent: vec!["sound/a.wav"],
        ..Disk::default()
    };
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    read_with(
        &mut client,
        &mut disk,
        list(SVC_SOUNDLIST, 0, &["a.wav"], 0),
    )
    .unwrap();
    let events = read_with(
        &mut client,
        &mut disk,
        Msg::default().byte(SVC_DOWNLOAD).short(-1).byte(0),
    )
    .unwrap();
    assert_eq!(printed(&events), ["File not found.\n"]);
    assert_eq!(commands(&events), ["modellist 1 0"]);
}

// spec QW-24.4: a file that cannot be created skips the chunk's bytes, prints "Failed to open"
// with the temporary name and goes on; a size below -1 is refused
#[test]
fn a_download_that_cannot_be_written_is_passed_over() {
    let mut client = client_on(Rc::new(ReadOnly));
    let mut disk = Disk {
        absent: vec!["sound/a.wav"],
        ..Disk::default()
    };
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    read_with(
        &mut client,
        &mut disk,
        list(SVC_SOUNDLIST, 0, &["a.wav"], 0),
    )
    .unwrap();
    let events = read_with(&mut client, &mut disk, chunk(b"RIFF", 50)).unwrap();
    assert_eq!(printed(&events), ["Failed to open sound/a.tmp\n"]);
    assert_eq!(commands(&events), ["modellist 1 0"]);
    let below = Msg::default().byte(SVC_DOWNLOAD).short(-2).byte(0);
    assert_eq!(
        read_with(&mut client, &mut disk, below),
        Err(ParseError::BadMessage)
    );
}

// spec QW-24.2: a name with `..` is refused and counted as there
#[test]
fn a_path_with_dots_is_never_downloaded() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk {
        absent: vec!["sound/../a.wav"],
        ..Disk::default()
    };
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    let events = read_with(
        &mut client,
        &mut disk,
        list(SVC_SOUNDLIST, 0, &["../a.wav"], 0),
    )
    .unwrap();
    assert!(printed(&events).contains(&"Refusing to download a path with ..\n".to_owned()));
    assert_eq!(commands(&events), ["modellist 1 0"]);
}

// spec QW-24.3: `Model_NextDownload` passes over a brush model's `*n`, and a model that cannot
// be loaded prints the client pack to get and disconnects
#[test]
fn a_model_that_cannot_be_loaded_disconnects() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk::default();
    read_with(&mut client, &mut disk, serverdata_in("fortress")).unwrap();
    read_with(&mut client, &mut disk, list(SVC_SOUNDLIST, 0, &[], 0)).unwrap();
    disk.absent = vec!["*1"];
    let events = read_with(
        &mut client,
        &mut disk,
        list(SVC_MODELLIST, 0, &["maps/a.bsp", "*1"], 0),
    )
    .unwrap();
    assert_eq!(
        printed(&events),
        [
            "Checking models...\n",
            "\nThe required model file '*1' could not be found or downloaded.\n\n",
            "You may need to download or purchase a fortress client pack in order to play on \
             this server.\n\n",
        ]
    );
    assert_eq!(qw(&client).connection.stage, Stage::Disconnected);
    // spec CLIENT-12.4: the model is kept for the host until the client next connects
    assert_eq!(client.missing_model(), Some("*1"));
    client
        .begin_server_connect(NetAdr::SERVER, InfoString::new(MAX_INFO_STRING))
        .unwrap();
    assert_eq!(client.missing_model(), None);
}

// spec QW-24.1: `CL_Disconnect` closes the file being downloaded, and `changing` and
// `reconnect` do nothing while one is
#[test]
fn a_download_holds_off_the_level_change() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk {
        absent: vec!["sound/a.wav"],
        ..Disk::default()
    };
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    read_with(
        &mut client,
        &mut disk,
        list(SVC_SOUNDLIST, 0, &["a.wav"], 0),
    )
    .unwrap();
    read_with(&mut client, &mut disk, chunk(b"RI", 10)).unwrap();
    let stuffed = Msg::default()
        .byte(SVC_STUFFTEXT)
        .string("changing\nreconnect\n");
    let events = read_with(&mut client, &mut disk, stuffed).unwrap();
    assert!(printed(&events).is_empty());
    assert_eq!(qw(&client).connection.stage, Stage::OnServer);
    let mut events = Vec::new();
    client.disconnect_quake_world(&mut events);
    assert_eq!(client.download_progress(), None);
}

// spec QW-24.6: a game directory not the client's writes the configuration first and runs its
// `config.cfg` when there is one; the same one, without case, does neither
#[test]
fn a_new_game_directory_runs_its_configuration() {
    let memory = Rc::new(MemoryFiles::default());
    assert_eq!(memory.create("base/fortress/config.cfg"), Ok(()));
    let mut client = client_on(memory);
    let mut disk = Disk::default();
    let events = read_with(&mut client, &mut disk, serverdata_in("fortress")).unwrap();
    assert!(events.contains(&Event::WriteConfiguration));
    let stuffed: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::StuffText(text) => Some(String::from_utf8_lossy(text).into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(
        stuffed,
        [
            "cl_warncmd 0\n",
            "exec config.cfg\n",
            "exec frontend.cfg\n",
            "cl_warncmd 1\n"
        ]
    );
    assert_eq!(qw(&client).gamedir.path, "base/fortress");
    let events = read_with(&mut client, &mut disk, serverdata_in("FORTRESS")).unwrap();
    assert!(!events.contains(&Event::WriteConfiguration));
}

// spec QW-24.6: `id1` and `qw` change the game directory's name but not `com_gamedir`, and a
// name with a path is refused
#[test]
fn the_base_game_directories_keep_com_gamedir() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk::default();
    read_with(&mut client, &mut disk, serverdata_in("fortress")).unwrap();
    let events = read_with(&mut client, &mut disk, serverdata_in("id1")).unwrap();
    assert!(events.contains(&Event::WriteConfiguration));
    assert_eq!(qw(&client).gamedir.file, "id1");
    assert_eq!(qw(&client).gamedir.path, "base/fortress");
    let events = read_with(&mut client, &mut disk, serverdata_in("a/b")).unwrap();
    assert!(
        printed(&events).contains(&"Gamedir should be a single filename, not a path\n".to_owned())
    );
    assert_eq!(qw(&client).gamedir.file, "id1");
}

// spec QW-24.5: `download` wants a connection and one word; it opens the file under the game
// directory itself and asks for it
#[test]
fn the_download_command_fetches_one_file() {
    let memory = Rc::new(MemoryFiles::default());
    let mut client = client_on(memory.clone());
    qw_mut(&mut client).connection.stage = Stage::Disconnected;
    assert_eq!(
        printed(&client.download_file(&[b"download".to_vec(), b"a.txt".to_vec()])),
        ["Must be connected.\n"]
    );
    qw_mut(&mut client).connection.stage = Stage::OnServer;
    assert_eq!(
        printed(&client.download_file(&[b"download".to_vec()])),
        ["Usage: download <datafile>\n"]
    );
    assert!(
        client
            .download_file(&[b"download".to_vec(), b"maps/a.txt".to_vec()])
            .is_empty()
    );
    assert!(memory.has_dir("base/qw/maps"));
    assert_eq!(memory.file("base/qw/maps/a.txt").unwrap(), b"");
    assert_eq!(qw(&client).download.kind, DownloadType::Single);
    let mut disk = Disk::default();
    read_with(&mut client, &mut disk, chunk(b"hi", 100)).unwrap();
    assert_eq!(memory.file("base/qw/maps/a.txt").unwrap(), b"hi");
    assert_eq!(qw(&client).download.kind, DownloadType::Single);
}

// spec QW-24.3: with no download under way the next is "Unknown download type." under
// `developer`
#[test]
fn a_stray_chunk_with_no_list_names_no_type() {
    let mut client = client_on(Rc::new(MemoryFiles::default()));
    let mut disk = Disk::default();
    read_with(&mut client, &mut disk, serverdata_in("qw")).unwrap();
    qw_mut(&mut client).download.kind = DownloadType::None;
    let events = read_with(
        &mut client,
        &mut disk,
        Msg::default().byte(SVC_DOWNLOAD).short(-1).byte(0),
    )
    .unwrap();
    assert_eq!(printed(&events), ["File not found.\n"]);
    client.settings.screen.developer = 1.0;
    let events = read_with(
        &mut client,
        &mut disk,
        Msg::default().byte(SVC_DOWNLOAD).short(-1).byte(0),
    )
    .unwrap();
    assert_eq!(
        printed(&events),
        ["File not found.\n", "Unknown download type.\n"]
    );
}

fn qw_mut(client: &mut Client) -> &mut super::QuakeWorld {
    client.qw_mut().unwrap()
}
