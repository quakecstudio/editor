// SPDX-License-Identifier: GPL-3.0-or-later

//! [`GameFolder`]: the files on the disk that a game's programs read and write (BUILTIN-18.52,
//! FTEBI-53.8).

use core::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::civil::{Time, date};
use jiff::tz::TimeZone;
use qc_builtins::moment::Zone;
use qc_builtins::system::{GameFile, Holder, Refused, System};
use qs_vfs::zip::Written;
use qs_vfs::{Element, FileRef, LoadedFile, Location, StdFs, Vfs};

/// The files of a game, as its programs reach them. They write only in the game's own folder, the
/// last one of the search path, and no name leads out of it.
pub struct GameFolder {
    files: Rc<Vfs<StdFs>>,
    /// The folder that new files are written in.
    root: PathBuf,
    /// The files changed since the host began to remember, each with the bytes that it had then,
    /// `None` for a file that was not there.
    changed: RefCell<Option<Before>>,
    /// When the host began.
    started: Instant,
}

/// Files, each with the bytes that it had before it was changed.
type Before = BTreeMap<PathBuf, Option<Vec<u8>>>;

impl GameFolder {
    /// The game on the search path `files`.
    #[must_use]
    pub fn new(files: Rc<Vfs<StdFs>>) -> Self {
        Self {
            root: files.game_path(),
            files,
            changed: RefCell::new(None),
            started: Instant::now(),
        }
    }

    /// Keeps what the file `path` has before it is changed, while the host remembers.
    fn will_change(&self, path: &Path) {
        if let Some(changed) = &mut *self.changed.borrow_mut()
            && !changed.contains_key(path)
        {
            changed.insert(path.to_owned(), fs::read(path).ok());
        }
    }

    /// Where the file `name` of the game's folder is.
    fn own_path(&self, name: &[u8]) -> Result<PathBuf, Refused> {
        let name = core::str::from_utf8(name).map_err(|_| Refused)?;
        // Windows drops the dots and the spaces that a name ends in.
        let leads_on = |part: &str| {
            part.trim_matches(['.', ' ']).is_empty() || part.contains([':', '\\', '\0'])
        };
        if name.split('/').any(leads_on) {
            return Err(Refused);
        }
        Ok(self.root.join(name))
    }

    /// The files of `path`, a search path.
    fn listed(path: &Vfs<StdFs>) -> Vec<(GameFile, FileRef)> {
        let listed = path.files_and_folders().into_iter();
        let listed = listed.filter_map(|file| Some((Self::described(path, &file)?, file)));
        listed.collect()
    }

    fn described(path: &Vfs<StdFs>, file: &FileRef) -> Option<GameFile> {
        let (holder, size, modified) = match (file.location(), path.elements().get(file.element())?)
        {
            (Location::Entry(number), Element::Archive(archive)) => (
                Holder::Pack,
                archive.size_of(*number)?,
                archive.written(*number).and_then(seconds),
            ),
            (Location::Loose(place), _) => {
                let about = fs::metadata(place).ok()?;
                let modified = about.modified().ok();
                (Holder::Folder, about.len(), modified.map(since_1970))
            }
            (Location::Entry(_), Element::Directory(_)) => return None,
        };
        (!file.name().is_empty()).then(|| GameFile {
            name: file.name().to_vec(),
            package: path.package_of(file).as_bytes().to_vec(),
            holder,
            size: u32::try_from(size).unwrap_or(u32::MAX),
            modified,
        })
    }
}

/// `time` in seconds since 1970.
fn since_1970(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

/// When a file of a pack was written. A clock on the wall is taken for one of this place.
fn seconds(written: Written) -> Option<i64> {
    match written {
        Written::At(time) => Some(time),
        Written::OnTheWall {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } => {
            let part = |value: u8| i8::try_from(value).ok();
            let year = i16::try_from(year).ok()?;
            let first = date(year, 1, 1);
            let day = first
                .with()
                .month(part(month)?)
                .day(part(day)?)
                .build()
                .ok()?;
            let clock = Time::new(part(hour)?, part(minute)?, part(second)?, 0).ok()?;
            let zone = TimeZone::system();
            let time = zone.to_timestamp(day.to_datetime(clock)).ok()?;
            Some(time.as_second())
        }
    }
}

impl System for GameFolder {
    fn files(&self) -> Vec<GameFile> {
        let listed = Self::listed(&self.files).into_iter();
        listed.map(|(file, _)| file).collect()
    }

    fn read(&self, name: &[u8]) -> Option<Vec<u8>> {
        let file = self.files.load(name).ok()?;
        file.map(LoadedFile::into_bytes)
    }

    fn find(&self, name: &[u8]) -> Option<GameFile> {
        Self::described(&self.files, &self.files.find(name)?)
    }

    fn read_listed(&self, file: &GameFile) -> Option<Vec<u8>> {
        let read = |path: &Vfs<StdFs>| {
            let mut listed = Self::listed(path).into_iter();
            let (_, found) = listed.find(|(had, _)| {
                had.name == file.name && had.package == file.package && had.holder == file.holder
            })?;
            path.read(&found).ok()
        };
        read(&self.files).or_else(|| {
            let package = core::str::from_utf8(&file.package).ok()?;
            read(&self.files.other_package(package)?)
        })
    }

    fn other_package(&self, package: &[u8]) -> Vec<GameFile> {
        let name = core::str::from_utf8(package).ok();
        let other = name.and_then(|name| self.files.other_package(name));
        let listed = other.as_ref().map_or_default(Self::listed);
        let files = listed.into_iter().map(|(file, _)| GameFile {
            package: package.to_vec(),
            ..file
        });
        files.collect()
    }

    fn write(&self, name: &[u8], bytes: &[u8]) -> Result<(), Refused> {
        let path = self.own_path(name)?;
        self.will_change(&path);
        let folder = path.parent().unwrap_or(&self.root);
        let written = fs::create_dir_all(folder).and_then(|()| fs::write(&path, bytes));
        written.map_err(|_| Refused)
    }

    fn remove(&self, name: &[u8]) -> Result<(), Refused> {
        let path = self.own_path(name)?;
        self.will_change(&path);
        fs::remove_file(&path).map_err(|_| Refused)
    }

    fn rename(&self, from: &[u8], to: &[u8]) -> Result<(), Refused> {
        let (from, to) = (self.own_path(from)?, self.own_path(to)?);
        if !from.exists() {
            return Err(Refused);
        }
        self.will_change(&from);
        self.will_change(&to);
        // FTEBI-11.6: `FS_Rename2` makes the folder of the new name first.
        let folder = to.parent().unwrap_or(&self.root);
        let renamed = fs::create_dir_all(folder).and_then(|()| fs::rename(&from, &to));
        renamed.map_err(|_| Refused)
    }

    fn remember_changes(&self) {
        self.changed.replace(Some(Before::new()));
    }

    fn undo_changes(&self) {
        let changed = self.changed.replace(None);
        let Some(changed) = changed else {
            return;
        };
        for (path, bytes) in changed {
            let undone = match bytes {
                Some(bytes) => fs::write(&path, bytes),
                None if path.exists() => fs::remove_file(&path),
                None => Ok(()),
            };
            if let Err(error) = undone {
                tracing::warn!(path = %path.display(), %error, "a file was not put back");
            }
        }
        self.remember_changes();
    }

    fn keep_changes(&self) {
        self.changed.replace(None);
    }

    fn now(&self) -> i64 {
        since_1970(SystemTime::now())
    }

    fn milliseconds(&self) -> u32 {
        // `unsigned int Sys_Milliseconds`.
        let milliseconds = self.started.elapsed().as_millis() & u128::from(u32::MAX);
        u32::try_from(milliseconds).unwrap_or(0)
    }

    fn zone(&self, time: i64) -> Zone {
        let Ok(time) = Timestamp::from_second(time) else {
            return Zone::default();
        };
        let zone = TimeZone::system();
        let info = zone.to_offset_info(time);
        Zone {
            ahead: info.offset().seconds(),
            name: info.abbreviation().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests;
