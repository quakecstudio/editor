// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/quakefs.c, FS_Init, FS_AddGameDirectory, FS_LoadPackFile, check_known_paks, CheckRegistered, FS_Gamedir, FS_OpenFile
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_edict.c, PR_GetProgFilename

//! Hexen II's search path (H2-8): `data1`, the mission pack's `portals`, then a `-game`
//! directory, each directory above its own paks, and the install checked against Raven's
//! releases by its paks' file counts and directory CRCs.

use core::fmt;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

use qs_pak::{Header, PAK_HEADER_SIZE, PAK_MAX_FILES, Pak, PakError};

use crate::host::{components, resolve};
use crate::{
    Archive, Directory, Element, EntryKind, FS_POP_PATH, FS_POP_SIZE, FS_POP_TABLE, HostFs, Rules,
    Vfs, VfsError, com_check_parm, value,
};

/// Hexen II's base game directory, where id's engine has `id1` (H2-8.1).
pub const H2_GAMENAME: &str = "data1";

/// The mission pack's directory, Portal of Praevus (H2-8.8).
pub const H2_MISSION_PACK: &str = "portals";

/// HexenWorld's directory, which the `hexen2` build never adds (H2-8.9, H2-8.10).
pub const H2_HEXENWORLD: &str = "hw";

/// The paks `FS_AddGameDirectory` tries, `pak0.pak` to `pak9.pak` (H2-8.2).
const PAK_NUMBERS: core::ops::Range<u8> = 0..10;

/// The options that ask for the mission pack (H2-8.8).
const MISSION_PACK_OPTIONS: [&str; 3] = ["-portals", "-missionpack", "-h2mp"];

/// The server's program file with no `maplist.txt` entry, `def_progname` (H2-2.4).
const DEFAULT_PROGS: &str = "progs.dat";

/// The file naming each map's program file (H2-2.4).
const MAPLIST: &str = "maplist.txt";

/// `PR_GetProgFilename`'s line buffer, `char build[256]`: `fgets` reads one byte less (H2-2.4).
const MAPLIST_LINE: usize = 255;

/// `finalprogname[MAX_QPATH]`, which `q_strlcpy` fills to one byte less (H2-2.4).
const PROGS_NAME_MAX: usize = 63;

/// `atoi`'s base.
const DECIMAL: i64 = 10;

/// What `FS_Gamedir` refuses in a directory's name (H2-8.9).
const PATH_PARTS: [&str; 4] = ["..", "/", "\\", ":"];

/// Whether Hexen II's search path holds the mission pack, uHexen2's `GAME_PORTALS` (H2-8.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MissionPack {
    /// No `portals` directory with the mission pack's pak was added.
    #[default]
    Absent,
    /// `portals` was added and holds Portal of Praevus's pak.
    Present,
}

/// Which edition of Hexen II an install holds (H2-8.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hexen2Edition {
    /// Raven's full game, 1.11: `registered` is 1.
    Registered,
    /// The Matrox m3D bundle, "Continent of Blackmarsh": `oem` is 1.
    Oem,
    /// The demo.
    Demo,
}

impl Hexen2Edition {
    /// The text of the settings `registered` and `oem` the engine leaves for HexenC, `"0"`
    /// unless the edition sets it (H2-8.7).
    #[must_use]
    pub const fn cvars(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::Registered => [("registered", "1"), ("oem", "0")],
            Self::Oem => [("registered", "0"), ("oem", "1")],
            Self::Demo => [("registered", "0"), ("oem", "0")],
        }
    }
}

/// Why Hexen II's search path could not be built: uHexen2's `Sys_Error` messages (H2-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hexen2Error {
    /// `-basedir` with an empty value (H2-8.1).
    BadBasedir,
    /// A pak with a negative `dirlen` or `dirofs` (H2-8.3).
    InvalidPackfile {
        /// The pak's path.
        path: String,
        /// Its `dirlen`.
        dirlen: i32,
        /// Its `dirofs`.
        dirofs: i32,
    },
    /// A pak whose directory could not be read whole (H2-8.3).
    ErrorReading {
        /// The pak's path.
        path: String,
    },
    /// Paks of releases that do not go together (H2-8.6).
    MixedData,
    /// The demo before 1.11 (H2-8.6).
    OldDemo,
    /// A CD or OEM pak before 1.11 (H2-8.6).
    OldRetail,
    /// No registered, OEM or demo game (H2-8.7).
    NotFound,
    /// The registered game without Quake's `gfx/pop.lmp` table (H2-8.7).
    Unverified,
    /// A modified game, or `-game`, without the registered game (H2-8.7, H2-8.9).
    ModifiedNotRegistered,
    /// The mission pack without the registered game (H2-8.8).
    MissionPackNotRegistered,
    /// No mission pack pak in `portals` (H2-8.8).
    MissingMissionPack,
    /// A `-game` value that is not a single directory name (H2-8.9).
    NotSingleDirectory,
}

impl fmt::Display for Hexen2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadBasedir => f.write_str("Bad argument to -basedir"),
            Self::InvalidPackfile {
                path,
                dirlen,
                dirofs,
            } => write!(
                f,
                "Invalid packfile {path} (dirlen: {dirlen}, dirofs: {dirofs})"
            ),
            Self::ErrorReading { path } => write!(f, "Error reading {path}"),
            Self::MixedData => {
                f.write_str("Bad Hexen II installation: mixed data from incompatible versions")
            }
            Self::OldDemo => f.write_str("Old version of Hexen II demo isn't supported"),
            Self::OldRetail => {
                f.write_str("You must patch your installation with Raven's 1.11 update")
            }
            Self::NotFound => f.write_str("Unable to find a proper Hexen II installation"),
            Self::Unverified => f.write_str("Unable to verify retail version data."),
            Self::ModifiedNotRegistered => {
                f.write_str("You must have the full version of Hexen II to play modified games")
            }
            Self::MissionPackNotRegistered => {
                f.write_str("Portal of Praevus requires registered version of Hexen II")
            }
            Self::MissingMissionPack => f.write_str("Missing or invalid mission pack installation"),
            Self::NotSingleDirectory => {
                f.write_str("gamedir should be a single directory name, not a path")
            }
        }
    }
}

/// A pak's flag, uHexen2's `GAME_` bits (H2-8.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Release {
    Registered0,
    Registered1,
    Oem2,
    Portals,
    Demo,
    Oem0,
    OldDemo,
    OldCdrom0,
    OldCdrom1,
    OldOem0,
    OldOem2,
    Modified,
}

/// One of Raven's paks: its number, directory, file count and directory CRC (H2-8.5).
pub(crate) struct KnownPak {
    number: u8,
    dir: &'static str,
    pub(crate) files: usize,
    pub(crate) crc: u16,
    pub(crate) release: Release,
}

impl KnownPak {
    const fn new(number: u8, dir: &'static str, files: usize, crc: u16, release: Release) -> Self {
        Self {
            number,
            dir,
            files,
            crc,
            release,
        }
    }
}

/// `pakdata`, `demo_pakdata`, `oem0_pakdata` and `old_pakdata`, but HexenWorld's, which the
/// `hexen2` build never checks in `hw` (H2-8.5, H2-8.10).
pub(crate) const KNOWN_PAKS: [KnownPak; 11] = [
    KnownPak::new(0, H2_GAMENAME, 696, 34289, Release::Registered0),
    KnownPak::new(1, H2_GAMENAME, 523, 2995, Release::Registered1),
    KnownPak::new(2, H2_GAMENAME, 183, 4807, Release::Oem2),
    KnownPak::new(3, H2_MISSION_PACK, 245, 1478, Release::Portals),
    KnownPak::new(0, H2_GAMENAME, 797, 22780, Release::Demo),
    KnownPak::new(0, H2_GAMENAME, 697, 9787, Release::Oem0),
    KnownPak::new(0, H2_GAMENAME, 701, 20870, Release::OldDemo),
    KnownPak::new(0, H2_GAMENAME, 697, 53062, Release::OldCdrom0),
    KnownPak::new(0, H2_GAMENAME, 697, 43990, Release::OldOem0),
    KnownPak::new(1, H2_GAMENAME, 525, 47762, Release::OldCdrom1),
    KnownPak::new(2, H2_GAMENAME, 183, 43596, Release::OldOem2),
];

/// Whether a directory's paks are checked against Raven's (`base_fs`, H2-8.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Checked {
    /// `data1` and `portals`.
    Base,
    /// A `-game` directory, whose paks are all modified.
    Later,
}

/// The flags the paks set (`gameflags`).
#[derive(Debug, Default)]
struct Flags(BTreeSet<Release>);

impl Flags {
    fn has(&self, release: Release) -> bool {
        self.0.contains(&release)
    }

    fn any(&self, releases: &[Release]) -> bool {
        releases.iter().any(|release| self.has(*release))
    }

    fn registered(&self) -> bool {
        self.has(Release::Registered0) && self.has(Release::Registered1)
    }

    fn oem(&self) -> bool {
        self.has(Release::Oem0) && self.has(Release::Oem2)
    }

    /// `FS_Init`'s checks after `data1` (H2-8.6, H2-8.7), up to `CheckRegistered`.
    fn edition(&self) -> Result<Hexen2Edition, Hexen2Error> {
        let demo = [Release::Demo, Release::OldDemo];
        let oem2 = [Release::Oem2, Release::OldOem2];
        let full_pak1 = [Release::Registered1, Release::OldCdrom1];
        let not_full = [
            Release::Demo,
            Release::OldDemo,
            Release::Oem0,
            Release::OldOem0,
            Release::Oem2,
            Release::OldOem2,
        ];
        let mixed = (self.has(Release::Registered0) && self.has(Release::OldCdrom1))
            || (self.has(Release::Registered1) && self.has(Release::OldCdrom0))
            // uHexen2 also tests an OEM pak2 with the full game here, `GAME_REGISTERED` or
            // `GAME_REGISTERED_OLD`; each has a full pak1, which the next test catches.
            || (self.any(&oem2) && self.any(&demo))
            || (self.any(&full_pak1) && self.any(&not_full));
        if mixed {
            return Err(Hexen2Error::MixedData);
        }
        if self.has(Release::OldDemo) {
            return Err(Hexen2Error::OldDemo);
        }
        let old = [
            Release::OldCdrom0,
            Release::OldCdrom1,
            Release::OldOem0,
            Release::OldOem2,
        ];
        if self.any(&old) {
            return Err(Hexen2Error::OldRetail);
        }
        if self.registered() {
            Ok(Hexen2Edition::Registered)
        } else if self.oem() {
            Ok(Hexen2Edition::Oem)
        } else if self.has(Release::Demo) {
            Ok(Hexen2Edition::Demo)
        } else {
            Err(Hexen2Error::NotFound)
        }
    }
}

impl<H: HostFs> Vfs<H> {
    /// Hexen II's search path for the command-line `args`: uHexen2's `FS_Init` in the
    /// `hexen2` build. `default_basedir` is the base directory with no `-basedir`.
    ///
    /// Implements H2-8.
    ///
    /// # Errors
    ///
    /// [`VfsError::Hexen2`] for each of uHexen2's errors, and [`VfsError::Archive`] for a pak
    /// that fails as PAK-2.6 or PAK-2.9 does (H2-8.3).
    pub fn hexen2<S: AsRef<str>>(
        host: H,
        args: &[S],
        default_basedir: &str,
    ) -> Result<Self, VfsError> {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        let basedir = match com_check_parm(&args, "-basedir").and_then(|i| value(&args, i)) {
            Some("") => return Err(Hexen2Error::BadBasedir.into()),
            Some(basedir) => basedir,
            None => default_basedir,
        };
        let basedir = basedir.trim_end_matches(['/', '\\']).to_owned();
        let mut vfs = Self {
            host,
            elements: Vec::new(),
            game_dir: String::new(),
            game_names: Vec::new(),
            basedir: PathBuf::from(&basedir),
            modified: false,
            proghack: false,
            registered: false,
            rules: Rules::Hexen2,
            edition: None,
            mission_pack: MissionPack::Absent,
        };
        let mut flags = Flags::default();
        vfs.fs_add_game_directory(&basedir, H2_GAMENAME, Checked::Base, &mut flags)?;
        let edition = flags.edition()?;
        let registered = edition == Hexen2Edition::Registered;
        if registered {
            vfs.check_registered()?;
        }
        if flags.has(Release::Modified) && !registered {
            return Err(Hexen2Error::ModifiedNotRegistered.into());
        }
        let game = com_check_parm(&args, "-game");
        let game_value = game.and_then(|index| value(&args, index));
        let mission_pack = MISSION_PACK_OPTIONS
            .iter()
            .any(|option| com_check_parm(&args, option).is_some())
            || game_value.is_some_and(|dir| dir.eq_ignore_ascii_case(H2_MISSION_PACK));
        if mission_pack {
            if !registered {
                return Err(Hexen2Error::MissionPackNotRegistered.into());
            }
            vfs.fs_add_game_directory(&basedir, H2_MISSION_PACK, Checked::Base, &mut flags)?;
            if !flags.has(Release::Portals) {
                return Err(Hexen2Error::MissingMissionPack.into());
            }
        }
        if game.is_some() && !registered {
            return Err(Hexen2Error::ModifiedNotRegistered.into());
        }
        if let Some(dir) = game_value {
            vfs.fs_gamedir(&basedir, dir, &mut flags)?;
        }
        vfs.registered = registered;
        vfs.modified = flags.has(Release::Modified);
        vfs.edition = Some(edition);
        if flags.has(Release::Portals) {
            vfs.mission_pack = MissionPack::Present;
        }
        Ok(vfs)
    }

    /// `FS_Gamedir (dir)` as `FS_Init` calls it, before the host is up (H2-8.9).
    fn fs_gamedir(&mut self, basedir: &str, dir: &str, flags: &mut Flags) -> Result<(), VfsError> {
        if dir.is_empty() || dir == "." || PATH_PARTS.iter().any(|part| dir.contains(part)) {
            return Err(Hexen2Error::NotSingleDirectory.into());
        }
        let reserved = [H2_GAMENAME, H2_MISSION_PACK, H2_HEXENWORLD];
        if reserved.iter().any(|name| dir.eq_ignore_ascii_case(name)) {
            return Ok(());
        }
        self.fs_add_game_directory(basedir, dir, Checked::Later, flags)
    }

    /// `FS_AddGameDirectory` for `<basedir>/<game>` (H2-8.2): `pak0.pak` to `pak9.pak`, each
    /// above the last, then the directory above them; each pak's flag goes into `flags`
    /// (H2-8.5). Names are matched as FS-3.7 says.
    fn fs_add_game_directory(
        &mut self,
        basedir: &str,
        game: &str,
        checked: Checked,
        flags: &mut Flags,
    ) -> Result<(), VfsError> {
        let name = format!("{basedir}/{game}");
        let root = if basedir.is_empty() {
            PathBuf::from("/")
        } else {
            PathBuf::from(basedir)
        };
        let directory = Directory {
            name: name.clone(),
            root,
            components: components(game).map(str::to_owned).collect(),
        };
        let resolved = directory.host_path(&self.host);
        self.game_dir.clone_from(&name);
        self.game_names.push(game.to_owned());
        if let Some(resolved) = resolved {
            for number in PAK_NUMBERS {
                let file = format!("pak{number}.pak");
                let Some(path) = resolve(&self.host, &resolved, &[&file], EntryKind::File) else {
                    continue;
                };
                let Some(archive) = self.fs_load_pack_file(&path, &format!("{name}/{file}"))?
                else {
                    continue;
                };
                flags.0.insert(match checked {
                    Checked::Base => known_release(number, game, &archive.pak),
                    Checked::Later => Release::Modified,
                });
                self.elements.insert(0, Element::Archive(archive));
            }
        }
        self.elements.insert(0, Element::Directory(directory));
        Ok(())
    }

    /// `FS_LoadPackFile` (H2-8.3): `None` for a file that cannot be opened or that uHexen2
    /// skips with a warning.
    fn fs_load_pack_file(&self, path: &Path, name: &str) -> Result<Option<Archive>, VfsError> {
        let Ok(mut file) = self.host.open(path) else {
            return Ok(None);
        };
        let mut head = [0_u8; PAK_HEADER_SIZE];
        if file.read_exact(&mut head).is_err() {
            return Ok(None);
        }
        let Ok(header) = Header::parse(&head) else {
            return Ok(None);
        };
        if header.dirlen < 0 || header.dirofs < 0 {
            return Err(Hexen2Error::InvalidPackfile {
                path: name.to_owned(),
                dirlen: header.dirlen,
                dirofs: header.dirofs,
            }
            .into());
        }
        let count = header.entry_count();
        if count == 0 || count > PAK_MAX_FILES {
            return Ok(None);
        }
        match Pak::read_from(&mut file) {
            Ok(pak) => Ok(Some(Archive {
                name: name.to_owned(),
                path: path.to_path_buf(),
                pak,
            })),
            Err(PakError::DirectoryOutOfBounds { .. } | PakError::Io(_)) => {
                Err(Hexen2Error::ErrorReading {
                    path: name.to_owned(),
                }
                .into())
            }
            Err(error) => Err(VfsError::Archive {
                path: name.to_owned(),
                error,
            }),
        }
    }

    /// `PR_GetProgFilename` (H2-2.4): the program file `maplist.txt` names for `map`, or
    /// `progs.dat` when the list is missing, comes from a game directory below `progs.dat`'s,
    /// does not read, or names no program for the map.
    #[must_use]
    pub fn hexen2_progs(&self, map: &str) -> String {
        let Some(list) = self.find(MAPLIST.as_bytes()) else {
            return DEFAULT_PROGS.to_owned();
        };
        let ids = self.path_ids();
        let id = |file: &crate::FileRef| ids.get(file.element()).copied();
        // `else if (FS_FileExists(def_progname, &id0) && id1 < id0)`.
        if let Some(progs) = self.find(DEFAULT_PROGS.as_bytes())
            && id(&list) < id(&progs)
        {
            return DEFAULT_PROGS.to_owned();
        }
        let Ok(bytes) = self.read(&list) else {
            return DEFAULT_PROGS.to_owned();
        };
        maplist_progs(&bytes, map).unwrap_or_else(|| DEFAULT_PROGS.to_owned())
    }

    /// `CheckRegistered` (H2-8.7): `gfx/pop.lmp` holds Quake's table.
    fn check_registered(&self) -> Result<(), VfsError> {
        let pop = self.load(FS_POP_PATH.as_bytes())?;
        let check = pop
            .as_ref()
            .and_then(|pop| pop.bytes().get(..FS_POP_SIZE))
            .ok_or(Hexen2Error::Unverified)?;
        let matches = check
            .as_chunks::<2>()
            .0
            .iter()
            .zip(&FS_POP_TABLE)
            .all(|(pair, &want)| u16::from_be_bytes(*pair) == want);
        if matches {
            Ok(())
        } else {
            Err(Hexen2Error::Unverified.into())
        }
    }
}

/// `PR_GetProgFilename`'s reading of `maplist.txt` (H2-2.4): `fgets` lines of at most 255
/// bytes; the first a count, `atoi`, that must be above 0; then that many entries, each cut at
/// its first CR or LF with its tabs made spaces and its trailing spaces dropped, split at its
/// first space into a map name and, after the spaces, a program file. The first entry whose
/// name is `map` without case gives the file, cut to 63 bytes; `None` for none, or for a list
/// that ends early.
fn maplist_progs(bytes: &[u8], map: &str) -> Option<String> {
    let mut lines = FgetsLines {
        rest: bytes,
        size: MAPLIST_LINE,
    };
    let entries = atoi(lines.next()?);
    // A count of 0 or below lists nothing: `try_from` refuses one below 0.
    for _ in 0..usize::try_from(entries).ok()? {
        let line = lines.next()?;
        let line = line
            .iter()
            .position(|&b| b == b'\r' || b == b'\n')
            .map_or(line, |end| line.get(..end).unwrap_or(line));
        let line: Vec<u8> = line
            .iter()
            .map(|&b| if b == b'\t' { b' ' } else { b })
            .collect();
        // `while (--test > &build[0])`: the first byte is never dropped.
        let keep = line
            .iter()
            .rposition(|&b| b != b' ')
            .map_or(1, |last| last.saturating_add(1))
            .min(line.len());
        let line = line.get(..keep).unwrap_or_default();
        let Some(space) = line.iter().position(|&b| b == b' ') else {
            continue;
        };
        let (name, progs) = line.split_at(space);
        if !name.eq_ignore_ascii_case(map.as_bytes()) {
            continue;
        }
        // `while (*(++test) == ' ')`: only spaces are passed over.
        let progs = progs
            .get(progs.iter().position(|&b| b != b' ').unwrap_or(progs.len())..)
            .unwrap_or_default();
        let progs = progs.get(..PROGS_NAME_MAX).unwrap_or(progs);
        return Some(String::from_utf8_lossy(progs).into_owned());
    }
    None
}

/// C's `atoi`: leading white space, a sign, then digits, 0 for none.
fn atoi(text: &[u8]) -> i64 {
    let text = text.trim_ascii_start();
    let (sign, digits) = match text.split_first() {
        Some((b'-', rest)) => (-1, rest),
        Some((b'+', rest)) => (1, rest),
        _ => (1, text),
    };
    let value = digits
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0_i64, |n, &d| {
            n.saturating_mul(DECIMAL)
                .saturating_add(i64::from(d.wrapping_sub(b'0')))
        });
    value.saturating_mul(sign)
}

/// The lines `fgets` reads with a buffer of `size + 1`: each up to and with its newline, or
/// `size` bytes, whichever is first.
struct FgetsLines<'a> {
    rest: &'a [u8],
    size: usize,
}

impl<'a> Iterator for FgetsLines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let end = self
            .rest
            .iter()
            .take(self.size)
            .position(|&b| b == b'\n')
            .map_or(self.size, |at| at.saturating_add(1))
            .min(self.rest.len());
        let (line, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(line)
    }
}

/// `check_known_paks (paknum, numfiles, crc)` for pak `number` of directory `game` (H2-8.5).
fn known_release(number: u8, game: &str, pak: &Pak) -> Release {
    KNOWN_PAKS
        .iter()
        .find(|known| {
            known.number == number
                && known.dir == game
                && known.files == pak.entries().len()
                && known.crc == pak.directory_crc()
        })
        .map_or(Release::Modified, |known| known.release)
}

impl From<Hexen2Error> for VfsError {
    fn from(error: Hexen2Error) -> Self {
        Self::Hexen2(error)
    }
}
