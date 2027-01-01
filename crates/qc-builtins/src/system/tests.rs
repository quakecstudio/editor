// SPDX-License-Identifier: GPL-3.0-or-later

use std::rc::Rc;

use super::{GameFile, Holder, Host, MemorySystem, Refused, System};
use crate::moment::Zone;

const ZONE: i32 = 3600;
const NOW: i64 = 1_000_000_000;
const RUNNING: u32 = 2500;

/// A host of one file, which has things that a folder in memory has not.
pub(crate) struct Given(pub(crate) MemorySystem);

impl System for Given {
    fn files(&self) -> Vec<GameFile> {
        self.0.files()
    }

    fn read(&self, name: &[u8]) -> Option<Vec<u8>> {
        self.0.read(name)
    }

    fn read_listed(&self, file: &GameFile) -> Option<Vec<u8>> {
        self.0.read_listed(file)
    }

    fn other_package(&self, _package: &[u8]) -> Vec<GameFile> {
        self.0.files()
    }

    fn write(&self, name: &[u8], bytes: &[u8]) -> Result<(), Refused> {
        self.0.write(name, bytes)
    }

    fn remove(&self, name: &[u8]) -> Result<(), Refused> {
        self.0.remove(name)
    }

    fn rename(&self, from: &[u8], to: &[u8]) -> Result<(), Refused> {
        self.0.rename(from, to)
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn milliseconds(&self) -> u32 {
        RUNNING
    }

    fn zone(&self, _time: i64) -> Zone {
        Zone {
            ahead: ZONE,
            ..Zone::default()
        }
    }
}

fn memory() -> MemorySystem {
    MemorySystem::new(b"mod", &[("maps/a.txt", b"text")])
}

fn listed(name: &[u8], size: u32) -> GameFile {
    GameFile {
        name: name.to_vec(),
        package: b"mod".to_vec(),
        holder: Holder::Folder,
        size,
        modified: None,
    }
}

// spec FTEBI-12.3: a folder in memory lists its folders and its files, and changes them
#[test]
fn a_folder_in_memory_has_its_files() {
    let game = memory();
    let file = listed(b"maps/a.txt", 4);
    assert_eq!(game.files(), [listed(b"maps/", 0), file.clone()]);
    assert_eq!(game.find(b"MAPS/A.TXT"), Some(file.clone()));
    assert_eq!(game.read(b"MAPS/A.TXT").as_deref(), Some(&b"text"[..]));
    assert_eq!(game.read_listed(&file).as_deref(), Some(&b"text"[..]));
    assert_eq!(game.read_listed(&listed(b"none", 0)), None);
    assert_eq!(game.other_package(b"mod"), []);
    assert_eq!(game.zone(0), Zone::default());
    assert_eq!((game.now(), game.milliseconds()), (0, 0), "it has no clock");

    assert_eq!(game.rename(b"none", b"b"), Err(Refused));
    assert_eq!(game.rename(b"maps/a.txt", b"b"), Ok(()));
    assert_eq!(game.read(b"b").as_deref(), Some(&b"text"[..]));
    assert_eq!(game.remove(b"b"), Ok(()));
    assert_eq!(game.remove(b"b"), Err(Refused));
    assert_eq!(game.files(), []);
}

// spec NAV-3.6: what a copy of the engine tries reads the same files and changes none
#[test]
fn a_copy_to_try_reads_and_writes_nothing() {
    let file = listed(b"maps/a.txt", 4);
    let given = Host::Given(Rc::new(Given(memory())));
    let own = Host::Memory(memory());
    for host in [given, own] {
        let (copy, before) = (host.to_try(), host.system().files());
        let tried = copy.system();
        assert_eq!(tried.files(), before);
        assert_eq!(tried.find(b"maps/a.txt"), Some(file.clone()));
        assert_eq!(tried.read(b"maps/a.txt").as_deref(), Some(&b"text"[..]));
        assert_eq!(tried.read_listed(&file).as_deref(), Some(&b"text"[..]));
        let others = |system: &dyn System| (system.other_package(b"mod"), system.zone(0));
        assert_eq!(others(tried), others(host.system()));
        let clocks = |system: &dyn System| (system.now(), system.milliseconds());
        assert_eq!(clocks(tried), clocks(host.system()));
        for change in [
            tried.write(b"new", b""),
            tried.rename(b"maps/a.txt", b"b"),
            tried.remove(b"b"),
        ] {
            assert_eq!(change, Ok(()));
        }
        assert_eq!(host.system().files(), before);
    }
}

// spec BUILTIN-18.52: two hosts are the same when they are one, or have the same files in memory
#[test]
fn hosts_are_compared() {
    let given = Host::Given(Rc::new(Given(memory())));
    let own = Host::Memory(memory());
    assert_eq!(given, given.clone());
    assert_eq!(own, own.clone());
    assert_ne!(given, Host::Given(Rc::new(Given(memory()))));
    assert_ne!(own, Host::default());
    assert_ne!(own, given);
    assert_eq!(format!("{given:?}"), "Given");
    assert!(format!("{own:?}").starts_with("Memory(MemorySystem"));
}
