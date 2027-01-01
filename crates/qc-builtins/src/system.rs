// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's files, as a program's builtins reach them (BUILTIN-18.52, FTEBI-11, FTEBI-12).
//!
//! A host gives the builtins a [`System`], such as a game's folder on the disk. A program run with
//! no host has a [`MemorySystem`].

use core::cell::RefCell;
use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::moment::Zone;

/// The folder that Quake's own files are in.
const QUAKE_FOLDER: &[u8] = b"id1";

/// The host's side of the builtins that read and write files.
///
/// Names are paths in the game, with `/` between folders.
pub trait System {
    /// Every file and folder of the game, in the order that the engine searches them. A file that
    /// an earlier one hides is here too.
    fn files(&self) -> Vec<GameFile>;

    /// The bytes of the first file of this name.
    fn read(&self, name: &[u8]) -> Option<Vec<u8>>;

    /// The first file of this name.
    fn find(&self, name: &[u8]) -> Option<GameFile> {
        let mut files = self.files().into_iter();
        files.find(|file| file.name.eq_ignore_ascii_case(name))
    }

    /// The bytes of `file`, wherever it is.
    fn read_listed(&self, file: &GameFile) -> Option<Vec<u8>>;

    /// The files of a folder or a pack that the engine does not search.
    fn other_package(&self, _package: &[u8]) -> Vec<GameFile> {
        Vec::new()
    }

    /// Writes a file of the game's folder, whole.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it cannot be written.
    fn write(&self, name: &[u8], bytes: &[u8]) -> Result<(), Refused>;

    /// Removes a file of the game's folder.
    ///
    /// # Errors
    ///
    /// [`Refused`] when there is none.
    fn remove(&self, name: &[u8]) -> Result<(), Refused>;

    /// Gives a file of the game's folder a new name.
    ///
    /// # Errors
    ///
    /// [`Refused`] when there is none.
    fn rename(&self, from: &[u8], to: &[u8]) -> Result<(), Refused>;

    /// From now on the host remembers what each change takes away, for a debugger that runs a
    /// frame again from its start. A host whose files a copy of the engine copies does nothing.
    fn remember_changes(&self) {}

    /// The files are as they were when the host began to remember, which it goes on with.
    fn undo_changes(&self) {}

    /// The changes stay, and the host remembers no more.
    fn keep_changes(&self) {}

    /// The time, in seconds since 1970.
    fn now(&self) -> i64 {
        0
    }

    /// `Sys_Milliseconds`: how long the host has run, which starts again at 0 after 49 days.
    fn milliseconds(&self) -> u32 {
        0
    }

    /// How the player's place tells the time at `time`, in seconds since 1970.
    fn zone(&self, _time: i64) -> Zone {
        Zone::default()
    }
}

/// The host has no such file, or cannot write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// What holds a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// A folder on the disk.
    Folder,
    /// A pack.
    Pack,
}

/// One file of the game's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameFile {
    /// Its path. A folder's ends in `/`.
    pub name: Vec<u8>,
    /// Where it is: a game folder, such as `id1`, or a pack in one, such as `id1/pak0.pak`.
    pub package: Vec<u8>,
    pub holder: Holder,
    pub size: u32,
    /// When it was written, in seconds since 1970. A pack does not say.
    pub modified: Option<i64>,
}

/// The [`System`] of a program.
#[derive(Clone)]
pub enum Host {
    /// A folder of the program's own. A copy of the engine has a copy of it.
    Memory(MemorySystem),
    /// What the host gave. A copy of the engine has the same one.
    Given(Rc<dyn System>),
}

impl Host {
    /// The system to ask.
    #[must_use]
    pub fn system(&self) -> &dyn System {
        match self {
            Self::Memory(system) => system,
            Self::Given(system) => &**system,
        }
    }

    /// The system of a copy of the engine that tries what would happen: it reads the same files,
    /// and what it writes is lost.
    #[must_use]
    pub fn to_try(&self) -> Self {
        match self {
            Self::Memory(system) => Self::Memory(system.clone()),
            Self::Given(system) => Self::Given(Rc::new(Tried(Rc::clone(system)))),
        }
    }
}

/// A [`System`] whose files nothing changes.
struct Tried(Rc<dyn System>);

impl System for Tried {
    fn files(&self) -> Vec<GameFile> {
        self.0.files()
    }

    fn read(&self, name: &[u8]) -> Option<Vec<u8>> {
        self.0.read(name)
    }

    fn find(&self, name: &[u8]) -> Option<GameFile> {
        self.0.find(name)
    }

    fn read_listed(&self, file: &GameFile) -> Option<Vec<u8>> {
        self.0.read_listed(file)
    }

    fn other_package(&self, package: &[u8]) -> Vec<GameFile> {
        self.0.other_package(package)
    }

    fn write(&self, _name: &[u8], _bytes: &[u8]) -> Result<(), Refused> {
        Ok(())
    }

    fn remove(&self, _name: &[u8]) -> Result<(), Refused> {
        Ok(())
    }

    fn rename(&self, _from: &[u8], _to: &[u8]) -> Result<(), Refused> {
        Ok(())
    }

    fn now(&self) -> i64 {
        self.0.now()
    }

    fn milliseconds(&self) -> u32 {
        self.0.milliseconds()
    }

    fn zone(&self, time: i64) -> Zone {
        self.0.zone(time)
    }
}

impl Default for Host {
    /// Quake's folder with no files.
    fn default() -> Self {
        Self::Memory(MemorySystem::new(QUAKE_FOLDER, &[]))
    }
}

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory(system) => f.debug_tuple("Memory").field(system).finish(),
            Self::Given(_) => f.write_str("Given"),
        }
    }
}

impl PartialEq for Host {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Memory(ours), Self::Memory(theirs)) => ours == theirs,
            (Self::Given(ours), Self::Given(theirs)) => Rc::ptr_eq(ours, theirs),
            (Self::Memory(_), Self::Given(_)) | (Self::Given(_), Self::Memory(_)) => false,
        }
    }
}

/// A game folder in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemorySystem {
    folder: Vec<u8>,
    files: RefCell<BTreeMap<Vec<u8>, Vec<u8>>>,
}

impl MemorySystem {
    /// The folder `folder` with `files`, each a name and its bytes.
    #[must_use]
    pub fn new(folder: &[u8], files: &[(&str, &[u8])]) -> Self {
        let files = files
            .iter()
            .map(|(name, bytes)| (name.as_bytes().to_vec(), bytes.to_vec()));
        Self {
            folder: folder.to_vec(),
            files: RefCell::new(files.collect()),
        }
    }

    fn listed(&self, name: Vec<u8>, size: usize) -> GameFile {
        GameFile {
            name,
            package: self.folder.clone(),
            holder: Holder::Folder,
            size: u32::try_from(size).unwrap_or(u32::MAX),
            modified: None,
        }
    }
}

impl System for MemorySystem {
    fn files(&self) -> Vec<GameFile> {
        let files = self.files.borrow();
        let mut folders = BTreeSet::new();
        for name in files.keys() {
            for (at, _) in name.iter().enumerate().filter(|(_, byte)| **byte == b'/') {
                folders.extend(name.get(..=at).map(<[u8]>::to_vec));
            }
        }
        let folders = folders.into_iter().map(|name| self.listed(name, 0));
        let files = files
            .iter()
            .map(|(name, bytes)| self.listed(name.clone(), bytes.len()));
        folders.chain(files).collect()
    }

    fn read(&self, name: &[u8]) -> Option<Vec<u8>> {
        let files = self.files.borrow();
        let found = files
            .iter()
            .find(|(path, _)| path.eq_ignore_ascii_case(name));
        found.map(|(_, bytes)| bytes.clone())
    }

    fn read_listed(&self, file: &GameFile) -> Option<Vec<u8>> {
        self.files.borrow().get(&file.name).cloned()
    }

    fn write(&self, name: &[u8], bytes: &[u8]) -> Result<(), Refused> {
        self.files
            .borrow_mut()
            .insert(name.to_vec(), bytes.to_vec());
        Ok(())
    }

    fn remove(&self, name: &[u8]) -> Result<(), Refused> {
        let removed = self.files.borrow_mut().remove(name);
        removed.map(|_| ()).ok_or(Refused)
    }

    fn rename(&self, from: &[u8], to: &[u8]) -> Result<(), Refused> {
        let mut files = self.files.borrow_mut();
        let bytes = files.remove(from).ok_or(Refused)?;
        files.insert(to.to_vec(), bytes);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
