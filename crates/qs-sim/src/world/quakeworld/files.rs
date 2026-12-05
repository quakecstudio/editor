// SPDX-License-Identifier: GPL-3.0-or-later

//! The files QuakeWorld's server writes (`docs/spec/quakeworld.md`, QW-18, QW-20): remote
//! screenshots, the console log and the frag log, on the host's disk or in memory.

use core::cell::RefCell;
use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The host's files the server writes (QW-18.2, QW-18.3, QW-20), by paths relative to the
/// working directory as id's server opens them: remote screenshots and the logs.
pub trait ServerFiles {
    /// `Sys_FileTime (path) != -1`: whether a file is there.
    fn exists(&self, path: &str) -> bool;
    /// `Sys_mkdir (path)`: the directory made, nothing when it is there or cannot be.
    fn make_dir(&self, path: &str);
    /// `fopen (path, "wb")`: the file created empty, or emptied.
    ///
    /// # Errors
    ///
    /// [`FileRefused`] when it cannot be.
    fn create(&self, path: &str) -> Result<(), FileRefused>;
    /// `fwrite`: `bytes` added to the end of the file `create` opened.
    fn append(&self, path: &str, bytes: &[u8]);
    /// `rename (from, to)`: the file moved to its new name.
    ///
    /// # Errors
    ///
    /// [`FileRefused`] when it cannot be.
    fn rename(&self, from: &str, to: &str) -> Result<(), FileRefused>;
}

/// A file the host could not create or move: `fopen` returned `NULL` or `rename` failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileRefused;

impl fmt::Display for FileRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the file could not be created or moved")
    }
}

impl core::error::Error for FileRefused {}

/// The files a world's server writes to: the host's, or by default kept in memory for the
/// run.
#[derive(Clone)]
pub struct Files(pub(crate) Rc<dyn ServerFiles>);

impl Files {
    /// The server's files written to `files`.
    #[must_use]
    pub fn new(files: Rc<dyn ServerFiles>) -> Self {
        Self(files)
    }

    /// The host's files themselves.
    #[must_use]
    pub fn host(&self) -> &dyn ServerFiles {
        &*self.0
    }
}

impl Default for Files {
    fn default() -> Self {
        Self(Rc::new(MemoryFiles::default()))
    }
}

impl fmt::Debug for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Files")
    }
}

impl PartialEq for Files {
    /// The same files: one host's.
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The server's files kept in memory, a file by its path, for a host with no disk to write
/// them to.
#[derive(Debug, Default)]
pub struct MemoryFiles {
    dirs: RefCell<BTreeSet<String>>,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
}

impl MemoryFiles {
    /// The file at `path`, `None` when there is none.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.files.borrow().get(path).cloned()
    }

    /// Whether `make_dir` made `path`.
    #[must_use]
    pub fn has_dir(&self, path: &str) -> bool {
        self.dirs.borrow().contains(path)
    }
}

impl ServerFiles for MemoryFiles {
    fn exists(&self, path: &str) -> bool {
        self.files.borrow().contains_key(path) || self.dirs.borrow().contains(path)
    }

    fn make_dir(&self, path: &str) {
        self.dirs.borrow_mut().insert(path.to_owned());
    }

    fn create(&self, path: &str) -> Result<(), FileRefused> {
        self.files.borrow_mut().insert(path.to_owned(), Vec::new());
        Ok(())
    }

    fn append(&self, path: &str, bytes: &[u8]) {
        if let Some(file) = self.files.borrow_mut().get_mut(path) {
            file.extend_from_slice(bytes);
        }
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), FileRefused> {
        let mut files = self.files.borrow_mut();
        let file = files.remove(from).ok_or(FileRefused)?;
        files.insert(to.to_owned(), file);
        Ok(())
    }
}
