// SPDX-License-Identifier: GPL-3.0-or-later

//! An archive on the search path: a PAK, a zip, or one of them inside another.

use std::io::{self, Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qs_pak::{Pak, PakError};

use crate::zip::{Index, Written, ZipError};
use crate::{HostFs, VfsError};

/// Which file of an archive, in the archive's order, the first 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntryNumber(usize);

impl EntryNumber {
    pub(crate) const fn new(number: usize) -> Self {
        Self(number)
    }
}

/// An archive on the search path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    name: String,
    path: PathBuf,
    contents: Contents,
    /// Each file's name on the search path, in the archive's order.
    names: Vec<Vec<u8>>,
    /// The archive's own bytes, when it is inside another one. The rest are on the disk.
    bytes: Option<Arc<[u8]>>,
}

/// What an archive's file is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Contents {
    Pak(Pak),
    Zip(Index),
}

impl Archive {
    /// The PAK at `path`, whose files have the names that it gives them.
    pub(crate) fn pak_on_disk(name: &str, path: &Path, pak: Pak) -> Self {
        let names = pak.entries().iter().map(|entry| entry.name().to_vec());
        Self {
            name: name.to_owned(),
            path: path.to_path_buf(),
            names: names.collect(),
            contents: Contents::Pak(pak),
            bytes: None,
        }
    }

    /// An archive of FTE's: at `path`, or `bytes` from the archive at `path`.
    pub(crate) const fn new(
        name: String,
        path: PathBuf,
        contents: Contents,
        names: Vec<Vec<u8>>,
        bytes: Option<Arc<[u8]>>,
    ) -> Self {
        Self {
            name,
            path,
            contents,
            names,
            bytes,
        }
    }

    /// The archive's path as the engine names it, such as `./id1/pak0.pak`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The files the archive holds, `pack->numfiles` (PAK-2), as `path` prints it.
    #[must_use]
    pub const fn file_count(&self) -> usize {
        self.names.len()
    }

    /// The name of each file on the search path, in the archive's order. A file that cannot be
    /// read has an empty one.
    #[must_use]
    pub fn names(&self) -> &[Vec<u8>] {
        &self.names
    }

    /// The archive's host path. One that is inside another has the other's.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The loaded PAK, or `None` for a zip.
    #[must_use]
    pub const fn pak(&self) -> Option<&Pak> {
        match &self.contents {
            Contents::Pak(pak) => Some(pak),
            Contents::Zip(_) => None,
        }
    }

    /// How many bytes the file `number` has.
    #[must_use]
    pub fn size_of(&self, number: EntryNumber) -> Option<u64> {
        match &self.contents {
            Contents::Pak(pak) => u64::try_from(pak.entries().get(number.0)?.filelen).ok(),
            Contents::Zip(zip) => Some(zip.members().get(number.0)?.size()),
        }
    }

    /// When the file `number` was written. A PAK does not say.
    #[must_use]
    pub fn written(&self, number: EntryNumber) -> Option<Written> {
        match &self.contents {
            Contents::Pak(_) => None,
            Contents::Zip(zip) => Some(zip.members().get(number.0)?.written()),
        }
    }

    /// Whether the file `number` is a link: its bytes are another file's name (FS-9.4).
    pub(crate) fn is_link(&self, number: EntryNumber) -> bool {
        match &self.contents {
            Contents::Pak(_) => false,
            Contents::Zip(zip) => zip.members().get(number.0).is_some_and(|m| m.is_link()),
        }
    }

    /// The bytes of the file `number`.
    pub(crate) fn read_entry<H: HostFs>(
        &self,
        host: &H,
        number: EntryNumber,
    ) -> Result<Vec<u8>, VfsError> {
        if let Some(bytes) = &self.bytes {
            return self.read_from(&mut Cursor::new(bytes), number);
        }
        let mut file = host.open(&self.path).map_err(|error| self.failed(&error))?;
        self.read_from(&mut file, number)
    }

    fn read_from<R: Read + Seek>(
        &self,
        source: &mut R,
        number: EntryNumber,
    ) -> Result<Vec<u8>, VfsError> {
        let missing = || self.failed(&io::ErrorKind::NotFound.into());
        match &self.contents {
            Contents::Pak(pak) => {
                let entry = pak.entries().get(number.0).ok_or_else(missing)?;
                pak.read_entry(source, entry)
                    .map_err(|error| VfsError::Archive {
                        path: self.name.clone(),
                        error,
                    })
            }
            Contents::Zip(zip) => {
                let member = zip.members().get(number.0).ok_or_else(missing)?;
                member.read(source).map_err(|error| VfsError::Zip {
                    path: self.name.clone(),
                    error,
                })
            }
        }
    }

    /// The archive's file could not be read at all.
    fn failed(&self, error: &io::Error) -> VfsError {
        let path = self.name.clone();
        match &self.contents {
            Contents::Pak(_) => VfsError::Archive {
                path,
                error: PakError::Io(error.kind()),
            },
            Contents::Zip(_) => VfsError::Zip {
                path,
                error: ZipError::Io {
                    kind: error.kind(),
                    message: error.to_string(),
                },
            },
        }
    }
}
