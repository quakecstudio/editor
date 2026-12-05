// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::PathBuf;

use qs_client::{Client, Event, MissionPacks};
use qs_render::{Palette, Pics, Play};
use qs_sim::{FileRefused, ServerFiles};

use super::{CTIME, DiskFiles, RemoteShot};

/// A directory removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("quakec-rsshot-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

// spec QW-18.2: `Sys_mkdir` leaves a directory already there, and `Sys_FileTime` finds a file
// that opens; spec QW-18.3: `fopen (..., "wb")` empties the file, each chunk is added to its end,
// and a file in no directory cannot be created
#[test]
fn snaps_are_written_on_the_disk() {
    let dir = Dir::new("disk");
    let snap = dir.path("snap");
    DiskFiles.make_dir(&snap);
    DiskFiles.make_dir(&snap);
    let file = dir.path("snap/1-00.pcx");
    assert!(!DiskFiles.exists(&file));
    assert_eq!(DiskFiles.create(&file), Ok(()));
    assert!(DiskFiles.exists(&file));
    DiskFiles.append(&file, b"ab");
    DiskFiles.append(&file, b"c");
    assert_eq!(std::fs::read(&file).unwrap(), b"abc");
    assert_eq!(DiskFiles.create(&file), Ok(()));
    assert_eq!(std::fs::read(&file).unwrap(), b"");
    let nowhere = dir.path("missing/1-00.pcx");
    assert_eq!(DiskFiles.create(&nowhere), Err(FileRefused));
    DiskFiles.append(&nowhere, b"x");
    assert!(!DiskFiles.exists(&nowhere));
}

// spec QW-18.4: `snap` takes nothing when the client may not answer, here a Quake client,
// which has no `ca_onserver`; the request is spent either way
// spec QW-18.7: a `snap` waits for the next frame drawn
#[test]
fn a_snap_waits_for_a_client_that_can_answer() {
    let mut client = Client::new(MissionPacks::Standard);
    let play = Play::new(Palette::read(&[0; 768]).unwrap(), Pics::new(), b"");
    let mut shot = RemoteShot::Idle;
    let mut drawn = false;
    assert!(
        shot.take(&mut client, &play, b"player", || {
            drawn = true;
            None
        })
        .is_empty()
    );
    shot.ask_for(&[Event::Print(b"x".to_vec())]);
    assert!(!shot.is_asked());
    shot.ask_for(&[Event::RemoteScreenshot]);
    assert!(shot.is_asked());
    assert!(
        shot.take(&mut client, &play, b"player", || {
            drawn = true;
            None
        })
        .is_empty()
    );
    assert!(!drawn, "no frame read");
    assert_eq!(shot, RemoteShot::Idle);
}

// spec QW-18.7: the date is `ctime`'s, a day of the month under 10 padded with a space
#[test]
fn the_date_is_written_as_ctime_writes_it() {
    let date = jiff::civil::datetime(2026, 12, 4, 13, 8, 0, 0);
    assert_eq!(date.strftime(CTIME).to_string(), "Fri Dec  4 13:08:00 2026");
    let date = jiff::civil::datetime(2026, 12, 25, 9, 5, 7, 0);
    assert_eq!(date.strftime(CTIME).to_string(), "Fri Dec 25 09:05:07 2026");
}
