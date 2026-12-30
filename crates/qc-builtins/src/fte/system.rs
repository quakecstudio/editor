// SPDX-License-Identifier: GPL-3.0-or-later

//! What a program's builtins reach outside the engine: the game's files.

use core::cell::RefCell;
use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::moment::Zone;

/// The host's side of the builtins that read and write files (FTEBI-11, FTEBI-12).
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

    /// The time of the day, in seconds since 1970.
    fn now(&self) -> i64 {
        0
    }

    /// How many milliseconds a clock that only goes forward has counted.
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

/// The [`System`] of a program, or none.
#[derive(Clone, Default)]
pub struct Host(Option<Rc<dyn System>>);

impl Host {
    #[must_use]
    pub fn new(system: Rc<dyn System>) -> Self {
        Self(Some(system))
    }

    /// The system to ask. Without one there are no files, and none can be written.
    #[must_use]
    pub fn system(&self) -> &dyn System {
        self.0.as_deref().unwrap_or(&Nothing)
    }
}

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Host")
    }
}

impl PartialEq for Host {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(ours), Some(theirs)) => Rc::ptr_eq(ours, theirs),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
    }
}

impl Eq for Host {}

/// No files at all.
struct Nothing;

impl System for Nothing {
    fn files(&self) -> Vec<GameFile> {
        Vec::new()
    }

    fn read(&self, _name: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn read_listed(&self, _file: &GameFile) -> Option<Vec<u8>> {
        None
    }

    fn write(&self, _name: &[u8], _bytes: &[u8]) -> Result<(), Refused> {
        Err(Refused)
    }

    fn remove(&self, _name: &[u8]) -> Result<(), Refused> {
        Err(Refused)
    }

    fn rename(&self, _from: &[u8], _to: &[u8]) -> Result<(), Refused> {
        Err(Refused)
    }
}

/// A game folder in memory.
#[derive(Debug, Default)]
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
