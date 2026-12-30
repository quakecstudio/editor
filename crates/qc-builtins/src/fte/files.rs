// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, QC_PathRequiresSandbox, QC_FixFileName, PF_fopen, PF_fgets, PF_fresizebuffer_internal, PF_fwrite_internal, PF_fread_internal, PF_fseek64, PF_fsize64
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_GetFileExtension
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_GetCleanPath, VFS_GETS

//! The files a program has open (FTEBI-11).

use qc_vm::Machine;
use qc_vm::convert::int_to_float;

use super::buffers::number_of;
use super::system::Host;

/// `FIRST_QC_FILE_INDEX`, the first handle, and `MAX_QC_FILES`.
const FIRST_HANDLE: f32 = 1000.0;
const MOST_OPEN: usize = 256;
/// The most text `fgets` gives, less its ending 0.
const LONGEST_LINE: usize = 4096 - 1;
/// The most text `buf_loadfile` takes for one line.
const LONGEST_BUFFER_LINE: usize = 8192 - 1;
/// The longest file a program may write. FTE's grow until the computer has no memory.
const LONGEST_FILE: usize = 1 << 28;
/// How a 0 is written in a text: in two bytes, as Java does.
const NUL: [u8; 2] = [0xc0, 0x80];
/// Where a program's files are.
const DATA: &[u8] = b"data/";
const FILE_URI: &[u8] = b"file:";

/// The names that a program's name for a file stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    /// Where the file is read and written.
    pub path: Vec<u8>,
    /// Where it is read when `path` has none.
    pub fallback: Option<Vec<u8>>,
}

/// `QC_PathRequiresSandbox`: whether a file may have a player's passwords.
#[must_use]
pub fn is_private(name: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    let file = name.rsplit(|byte| matches!(byte, b'/' | b'\\')).next();
    let is_config = file.is_some_and(|file| file.ends_with(b".cfg"));
    (!name.contains(&b'/') || name.starts_with(b"configs/")) && is_config
}

impl Names {
    /// `QC_FixFileName`; `None` for a name that is refused (FTEBI-11.1).
    #[must_use]
    pub fn of(name: &[u8]) -> Option<Self> {
        if name.starts_with(FILE_URI) {
            return Some(Self {
                path: name.to_vec(),
                fallback: None,
            });
        }
        let climbs = name.windows(2).any(|pair| pair == b"..");
        if name.is_empty()
            || name.starts_with(b"/")
            || name.iter().any(|byte| matches!(byte, b':' | b'\\'))
            || climbs
        {
            return None;
        }
        if name.starts_with(DATA) {
            return Some(Self {
                path: name.to_vec(),
                fallback: None,
            });
        }
        Some(Self {
            path: [DATA, name].concat(),
            fallback: (!is_private(name)).then(|| name.to_vec()),
        })
    }
}

/// `FS_GetCleanPath`: `name` with `/` between its folders, `None` for one that is not a file of the
/// game's.
#[must_use]
pub fn clean_path(name: &[u8]) -> Option<Vec<u8>> {
    if name.is_empty() || name.contains(&b':') || matches!(name.first(), Some(b'/' | b'\\')) {
        return None;
    }
    let mut parts = name
        .split(|byte| matches!(byte, b'/' | b'\\'))
        .filter(|part| !part.is_empty());
    let is_refused = parts.clone().any(|part| {
        let start = part.iter().find(|byte| **byte != b' ');
        matches!(start, None | Some(b'.'))
    });
    if is_refused {
        return None;
    }
    let mut path = parts.next()?.to_vec();
    for part in parts {
        path.push(b'/');
        path.extend_from_slice(part);
    }
    if matches!(name.last(), Some(b'/' | b'\\')) {
        path.push(b'/');
    }
    Some(path)
}

/// `fopen`'s modes that open a file, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Append,
    Write,
    /// `FRIK_FILE_INVALID`: an empty file that is nowhere.
    Empty,
    /// `FRIK_FILE_READNL`: `fgets` gives the whole file.
    ReadWhole,
    /// `FRIK_FILE_MMAP_READ`: the file is in the program's memory.
    Memory,
    /// `FRIK_FILE_MMAP_RW`: as `Memory`, and written back when it is closed.
    SharedMemory,
}

impl Mode {
    /// The mode of a program's number.
    #[must_use]
    pub const fn from_parm(number: i32) -> Option<Self> {
        Some(match number {
            // 7 is what FTE itself keeps for a file that it has not read yet.
            0 | 7 => Self::Read,
            1 => Self::Append,
            2 => Self::Write,
            3 => Self::Empty,
            4 => Self::ReadWhole,
            5 => Self::Memory,
            6 => Self::SharedMemory,
            _ => return None,
        })
    }
}

/// Where the bytes of an open file are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bytes {
    /// With the engine. There may be more of them than the file has.
    Ours(Vec<u8>),
    /// In the program's memory, `size` of them.
    Program { address: i32, size: usize },
}

impl Bytes {
    const fn size(&self) -> usize {
        match self {
            Self::Ours(bytes) => bytes.len(),
            Self::Program { size, .. } => *size,
        }
    }
}

/// One open file, `pf_fopen_files_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFile {
    /// Where it is written.
    pub name: Vec<u8>,
    pub mode: Mode,
    pub bytes: Bytes,
    /// How many of the bytes are the file's.
    pub len: usize,
    /// Where the next byte is read or written.
    pub at: usize,
}

/// Where in the program's memory `fwrite` puts what it was given, and how much of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    pub address: i32,
    pub size: usize,
}

/// What `fgets` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    End,
    Text(Vec<u8>),
    /// The address of a file that is in the program's memory.
    Address(i32),
}

impl OpenFile {
    /// A file with `bytes`, read and written from its start.
    #[must_use]
    pub const fn new(name: Vec<u8>, mode: Mode, bytes: Bytes) -> Self {
        Self {
            name,
            mode,
            len: bytes.size(),
            bytes,
            at: 0,
        }
    }

    /// Writes a file that was changed. One that cannot be written is lost, as `COM_WriteFile` has it.
    pub fn store(&self, memory: &Machine, host: &Host) {
        let bytes = match (self.mode, &self.bytes) {
            (Mode::Append | Mode::Write, Bytes::Ours(bytes)) => {
                bytes.get(..self.len).map(<[u8]>::to_vec)
            }
            (Mode::SharedMemory, Bytes::Program { address, .. }) => {
                memory.read_memory(address.cast_unsigned(), self.len)
            }
            _ => None,
        };
        if let Some((name, bytes)) = clean_path(&self.name).zip(bytes) {
            _ = host.system().write(&name, &bytes);
        }
    }

    /// Whether closing it writes it.
    pub const fn is_written(&self) -> bool {
        matches!(self.mode, Mode::Append | Mode::Write | Mode::SharedMemory)
    }

    /// The bytes from the reader on, for a file that the engine has.
    fn rest(&self) -> &[u8] {
        match &self.bytes {
            Bytes::Ours(bytes) => bytes.get(self.at..self.len).unwrap_or_default(),
            Bytes::Program { .. } => &[],
        }
    }

    /// `PF_fgets` (FTEBI-11.4).
    pub fn line(&mut self) -> Line {
        if let Bytes::Program { address, .. } = self.bytes {
            return Line::Address(address);
        }
        if self.at >= self.len {
            return Line::End;
        }
        if self.mode == Mode::ReadWhole {
            let text = self.rest().split(|byte| *byte == 0).next();
            return Line::Text(text.unwrap_or_default().to_vec());
        }
        let mut line = Vec::new();
        let mut read = 0_usize;
        for byte in self.rest() {
            // The byte that finds no room is read too, and lost.
            read = read.saturating_add(1);
            match byte {
                b'\n' => break,
                b'\r' => {}
                0 if line.len().saturating_add(1) >= LONGEST_LINE => break,
                0 => line.extend(NUL),
                _ if line.len() == LONGEST_LINE => break,
                _ => line.push(*byte),
            }
        }
        self.at = self.at.saturating_add(read);
        Line::Text(line)
    }

    /// `PF_fread_internal`: up to `size` bytes, `None` for a file that is not open to read.
    pub fn read(&mut self, size: usize) -> Option<Vec<u8>> {
        if self.mode != Mode::Read {
            return None;
        }
        let rest = self.rest();
        let bytes = rest.get(..size).unwrap_or(rest).to_vec();
        self.at = self.at.saturating_add(bytes.len());
        Some(bytes)
    }

    /// `PF_fresizebuffer_internal`: makes room for `len` bytes where the file can have more.
    fn make_room(&mut self, len: usize) {
        if let (Mode::Append | Mode::Write, Bytes::Ours(bytes)) = (self.mode, &mut self.bytes)
            && len <= LONGEST_FILE
            && bytes.len() < len
        {
            bytes.resize(len, 0);
        }
    }

    /// `PF_fwrite_internal`: writes `given`, or says where the caller must put how much of it.
    /// Returns how much was written.
    pub fn write(&mut self, given: &[u8]) -> (usize, Option<Store>) {
        match self.mode {
            Mode::Read | Mode::Empty | Mode::ReadWhole | Mode::Memory => return (0, None),
            Mode::Append | Mode::Write | Mode::SharedMemory => {}
        }
        self.make_room(self.at.saturating_add(given.len()));
        let at = self.at;
        let size = given.len().min(self.bytes.size().saturating_sub(at));
        let end = at.saturating_add(size);
        let store = match &mut self.bytes {
            Bytes::Ours(bytes) => {
                if let (Some(room), Some(given)) = (bytes.get_mut(at..end), given.get(..size)) {
                    room.copy_from_slice(given);
                }
                None
            }
            Bytes::Program { address, .. } => i32::try_from(at).ok().map(|at| Store {
                address: address.wrapping_add(at),
                size,
            }),
        };
        if size > 0 {
            self.len = self.len.max(end);
            self.at = end;
        }
        (size, store)
    }

    /// `PF_fsize64` with a size: the file has the first `len` bytes, and zeros after its last.
    pub fn resize(&mut self, len: usize) {
        self.make_room(len);
        self.len = self.bytes.size().min(len);
    }
}

/// The files a program has open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files(Vec<Option<OpenFile>>);

impl Files {
    /// Whether one more file can be opened.
    #[must_use]
    pub fn has_room(&self) -> bool {
        self.0.iter().flatten().count() < MOST_OPEN
    }

    /// The handle of `file`, which is open from now on.
    pub fn open(&mut self, file: OpenFile) -> f32 {
        let free = self.0.iter().position(Option::is_none);
        let number = free.unwrap_or(self.0.len());
        match self.0.get_mut(number) {
            Some(slot) => *slot = Some(file),
            None => self.0.push(Some(file)),
        }
        int_to_float(i32::try_from(number).unwrap_or(i32::MAX)) + FIRST_HANDLE
    }

    /// The file `handle`.
    ///
    /// # Errors
    ///
    /// [`NoFile`] when there is none.
    pub fn get(&mut self, handle: f32) -> Result<&mut OpenFile, NoFile> {
        let slot = self.slot(handle)?;
        slot.as_mut().ok_or(NoFile::Closed)
    }

    /// Takes the file `handle` from the open ones.
    ///
    /// # Errors
    ///
    /// As [`Self::get`].
    pub fn close(&mut self, handle: f32) -> Result<OpenFile, NoFile> {
        self.slot(handle)?.take().ok_or(NoFile::Closed)
    }

    /// Takes every file that is open.
    pub fn close_all(&mut self) -> Vec<OpenFile> {
        core::mem::take(&mut self.0).into_iter().flatten().collect()
    }

    fn slot(&mut self, handle: f32) -> Result<&mut Option<OpenFile>, NoFile> {
        let number = number_of(handle, FIRST_HANDLE)
            .filter(|number| *number < MOST_OPEN)
            .ok_or(NoFile::OutOfRange)?;
        self.0.get_mut(number).ok_or(NoFile::Closed)
    }
}

/// Why a handle is no file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFile {
    OutOfRange,
    Closed,
}

/// The lines that `VFS_GETS` reads from a file, each as a C string has it.
pub fn lines(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let room = rest.get(..LONGEST_BUFFER_LINE).unwrap_or(rest);
        let end = room.iter().position(|byte| *byte == b'\n');
        let line = room.get(..end.unwrap_or(room.len())).unwrap_or_default();
        let after = end.map_or(room.len(), |end| end.saturating_add(1));
        rest = rest.get(after..).unwrap_or_default();
        // At the end of the file a `\r` stays.
        let has_more = end.is_some() || room.len() == LONGEST_BUFFER_LINE;
        let line = match line {
            [text @ .., b'\r'] if has_more => text,
            _ => line,
        };
        let text = line.split(|byte| *byte == 0).next();
        found.push(text.unwrap_or_default().to_vec());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{
        Bytes, FIRST_HANDLE, Files, LONGEST_BUFFER_LINE, LONGEST_FILE, LONGEST_LINE, Line,
        MOST_OPEN, Mode, NoFile, OpenFile, clean_path, lines,
    };

    fn file(mode: Mode, bytes: &[u8]) -> OpenFile {
        OpenFile::new(b"data/a".to_vec(), mode, Bytes::Ours(bytes.to_vec()))
    }

    // spec FTEBI-11.3: 256 files at most, and a closed one's handle is given again
    #[test]
    fn handles_are_given_again() {
        let mut files = Files::default();
        for _ in 0..MOST_OPEN {
            assert!(files.has_room());
            files.open(file(Mode::Read, b""));
        }
        assert!(!files.has_room());
        let last = FIRST_HANDLE + 255.0;
        assert_eq!(files.close(last), Ok(file(Mode::Read, b"")));
        assert_eq!(files.get(last), Err(NoFile::Closed));
        assert_eq!(files.get(last + 1.0), Err(NoFile::OutOfRange));
        assert_eq!(files.get(FIRST_HANDLE - 1.0), Err(NoFile::OutOfRange));
        assert_eq!(files.open(file(Mode::Read, b"")).to_bits(), last.to_bits());
        assert_eq!(files.close_all().len(), MOST_OPEN);
        assert_eq!(files.get(last), Err(NoFile::Closed));
    }

    // spec FTEBI-11.4: a line's end, and the byte that finds no room
    #[test]
    fn a_long_line_loses_a_byte() {
        let text = [&vec![b'a'; LONGEST_LINE][..], b"bcd"].concat();
        let mut open = file(Mode::Read, &text);
        assert_eq!(open.line(), Line::Text(vec![b'a'; LONGEST_LINE]));
        assert_eq!(open.line(), Line::Text(b"cd".to_vec()));
        assert_eq!(open.line(), Line::End);
        // A 0 needs two bytes, so it ends a line one byte sooner.
        for (size, line) in [
            (LONGEST_LINE - 1, LONGEST_LINE - 1),
            (LONGEST_LINE - 2, LONGEST_LINE),
        ] {
            let text = [&vec![b'a'; size][..], b"\0b"].concat();
            let read = match file(Mode::Read, &text).line() {
                Line::Text(read) => read.len(),
                Line::End | Line::Address(_) => 0,
            };
            assert_eq!(read, line, "{size}");
        }
    }

    // spec FTEBI-11.9: a file does not grow past the most it may have
    #[test]
    fn a_file_has_a_largest_size() {
        let mut open = file(Mode::Write, b"");
        open.at = LONGEST_FILE;
        assert_eq!(open.write(b"a"), (0, None));
        assert_eq!((open.at, open.len), (LONGEST_FILE, 0));
        open.resize(LONGEST_FILE + 1);
        assert_eq!(open.len, 0);
        let mut read = file(Mode::Read, b"abc");
        read.resize(5);
        assert_eq!(read.len, 3);
        read.at = 7;
        assert_eq!(read.read(1), Some(Vec::new()));
    }

    // spec FTEBI-11.12: a line's `\r` goes, but not at the file's end; a long line is two
    #[test]
    fn a_buffers_lines() {
        let text = |parts: &[&[u8]]| parts.iter().map(|part| part.to_vec()).collect::<Vec<_>>();
        assert_eq!(lines(b""), text(&[]));
        assert_eq!(lines(b"a\r\n\nb\0c\nd\r"), text(&[b"a", b"", b"b", b"d\r"]));
        assert_eq!(lines(b"a\n"), text(&[b"a"]));
        let long = vec![b'a'; LONGEST_BUFFER_LINE + 1];
        let sizes: Vec<usize> = lines(&long).iter().map(Vec::len).collect();
        assert_eq!(sizes, [LONGEST_BUFFER_LINE, 1]);
    }

    // spec FTEBI-11.8: a path in the game, with one `/` between its folders
    #[test]
    fn a_path_is_cleaned() {
        let clean = |name: &[u8]| clean_path(name);
        assert_eq!(clean(b"a\\b//c"), Some(b"a/b/c".to_vec()));
        assert_eq!(clean(b"maps/"), Some(b"maps/".to_vec()));
        for refused in [
            &b""[..],
            b"/a",
            b"\\a",
            b"a:b",
            b"a/../b",
            b"./a",
            b"a/.b",
            b"a/ .b",
            b"a/ ",
        ] {
            assert_eq!(clean(refused), None, "{refused:?}");
        }
    }
}
