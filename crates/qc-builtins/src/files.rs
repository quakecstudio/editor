// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, QC_FixFileName, PF_fopen, PF_fgets, PF_fputs, PF_fclose, PF_frikfile_shutdown, PF_whichpack

//! vkQuake's file builtins (BUILTIN-18.52 to BUILTIN-18.54): a program reads the game's files, and
//! writes files of its own in the folder `data` of the game's folder.

use qc_vm::convert::float_to_int;

use crate::STRINGTEMP_TEXT;
use crate::system::System;

/// `QC_FILE_BASE`, the handle of the first open file.
const QC_FILE_BASE: usize = 1;

/// How `fopen` opens a file: its `mode` argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 0: read.
    Read,
    /// 1: append, which vkQuake opens with `w+b`, emptying the file.
    Append,
    /// 2: write.
    Write,
}

impl Mode {
    /// The mode `fopen`'s `(int)` mode names, or `None` for an unsupported one.
    #[must_use]
    pub const fn from_number(number: i32) -> Option<Self> {
        match number {
            0 => Some(Self::Read),
            1 => Some(Self::Append),
            2 => Some(Self::Write),
            _ => None,
        }
    }
}

/// One open file, `struct qcfile_s`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    path: Vec<u8>,
    mode: Mode,
    /// Reading: the bytes the file had when it was opened. Writing: the bytes written so far,
    /// which the file holds once it is closed.
    data: Vec<u8>,
    /// How many bytes were read.
    offset: usize,
}

/// The files that a program of vkQuake's has open, `qcfiles`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files(Vec<Option<Open>>);

/// `QC_FixFileName`: the path `name` is read or written at, `data/` and the name, and the name
/// itself when it may also be read there; `None` for a refused name (empty, holding `:` or
/// `\`, starting with `/`, or holding `..`).
fn fix_file_name(name: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    if name.is_empty()
        || name.contains(&b':')
        || name.contains(&b'\\')
        || name.first() == Some(&b'/')
        || name.windows(2).any(|pair| pair == b"..")
    {
        return None;
    }
    let starts = |prefix: &[u8]| {
        name.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    let extension = file_extension(name);
    let config = (!name.contains(&b'/') || !starts(b"configs/"))
        && extension.eq_ignore_ascii_case(b"cfg")
        && !starts(b"particles/")
        && !starts(b"huds/")
        && !starts(b"models/");
    let mut path = b"data/".to_vec();
    path.extend_from_slice(name);
    Some((path, (!config).then(|| name.to_vec())))
}

/// `COM_FileGetExtension`: the bytes after the last `.` that has a byte after it, searching
/// back from the last byte; empty for a name under two bytes, with no such `.`, or whose
/// extension holds a `/` or `\`.
fn file_extension(name: &[u8]) -> &[u8] {
    if name.len() < 2 {
        return &[];
    }
    let mut src = name.len().saturating_sub(1);
    while src != 0 && name.get(src.saturating_sub(1)) != Some(&b'.') {
        src = src.saturating_sub(1);
    }
    let extension = name.get(src..).unwrap_or_default();
    if src == 0 || extension.contains(&b'/') || extension.contains(&b'\\') {
        return &[];
    }
    extension
}

impl Files {
    /// `PF_fopen`: the handle, from 1, of `name` opened in `mode`. It is -1 for a name that is
    /// refused, a file to read that is not there, a file that cannot be written, and a mode that
    /// vkQuake does not have. Writing and appending empty the file at `data/<name>` at once.
    pub fn open(&mut self, system: &dyn System, name: &[u8], mode: i32) -> f32 {
        let opened = fix_file_name(name).zip(Mode::from_number(mode));
        let opened = opened.and_then(|((path, fallback), mode)| {
            let data = match mode {
                Mode::Read => system
                    .read(&path)
                    .or_else(|| system.read(fallback.as_deref()?))?,
                Mode::Append | Mode::Write => {
                    system.write(&path, &[]).ok()?;
                    Vec::new()
                }
            };
            Some(Open {
                path,
                mode,
                data,
                offset: 0,
            })
        });
        let Some(open) = opened else {
            return -1.0;
        };
        let free = self.0.iter().position(Option::is_none);
        let index = free.unwrap_or(self.0.len());
        match self.0.get_mut(index) {
            Some(slot) => *slot = Some(open),
            None => self.0.push(Some(open)),
        }
        let handle = index.saturating_add(QC_FILE_BASE);
        f32::from(u16::try_from(handle).unwrap_or(u16::MAX))
    }

    /// The open file of handle `handle`, C's `size_t` of the float less `QC_FILE_BASE`.
    fn slot(&mut self, handle: f32) -> Option<&mut Open> {
        let index = handle_index(handle, self.0.len())?;
        self.0.get_mut(index)?.as_mut()
    }

    /// `PF_fgets`: the next line of a file open to read, without its line feed or the carriage
    /// return before one, cut to 1023 bytes; `None` at the end, or for a handle that is not a
    /// file open to read.
    pub fn gets(&mut self, handle: f32) -> Option<Vec<u8>> {
        let open = self.slot(handle).filter(|open| open.mode == Mode::Read)?;
        let rest = open.data.get(open.offset..).unwrap_or_default();
        if rest.is_empty() {
            return None;
        }
        let line_end = rest.iter().position(|&b| b == b'\n');
        let consumed = line_end.map_or(rest.len(), |at| at.saturating_add(1));
        let mut line = rest
            .get(..line_end.unwrap_or(rest.len()))
            .unwrap_or_default()
            .to_vec();
        // `if (s == end) s--` keeps writing the last byte, which the terminator then overwrites,
        // so a longer line keeps its first 1023 bytes.
        line.truncate(STRINGTEMP_TEXT);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        open.offset = open.offset.saturating_add(consumed);
        Some(line)
    }

    /// `PF_fputs`: `text` added to a file open to write or append, held in its buffer until
    /// it is closed; nothing for any other handle.
    pub fn puts(&mut self, handle: f32, text: &[u8]) {
        if let Some(open) = self.slot(handle).filter(|open| open.mode != Mode::Read) {
            open.data.extend_from_slice(text);
        }
    }

    /// `PF_fclose`: closes the handle's file, and a written one then has its text. Nothing happens
    /// for a handle that is not open.
    pub fn close(&mut self, system: &dyn System, handle: f32) {
        let index = handle_index(handle, self.0.len());
        let open = index.and_then(|index| self.0.get_mut(index)?.take());
        if let Some(open) = open {
            open.store(system);
        }
    }

    /// `PF_frikfile_shutdown`: closes every file, as the program ends.
    pub fn close_all(&mut self, system: &dyn System) {
        for open in core::mem::take(&mut self.0).into_iter().flatten() {
            open.store(system);
        }
    }
}

impl Open {
    /// Writes the text that a program put in the file. One that cannot be written is lost, as
    /// `fclose`'s result is not looked at.
    fn store(&self, system: &dyn System) {
        match self.mode {
            Mode::Read => {}
            Mode::Append | Mode::Write => {
                let _written = system.write(&self.path, &self.data);
            }
        }
    }
}

/// `PF_whichpack`: the game folder that has the file `name`, as it is or in a pack; `None` when none
/// has it.
pub(crate) fn which_pack(system: &dyn System, name: &[u8]) -> Option<Vec<u8>> {
    let package = system.find(name)?.package;
    let folder = package.split(|byte| *byte == b'/').next();
    folder.map(<[u8]>::to_vec)
}

/// `(size_t)(handle - QC_FILE_BASE)` of the float, when it is below `len`: the float less 1
/// truncated toward zero, so from -1 to 0 exclusive it is 0; a NaN or a value at -1 or below
/// is no index (C's conversion of it is undefined, and none of its results is below `len` on
/// x86-64).
fn handle_index(handle: f32, len: usize) -> Option<usize> {
    let index = handle - 1.0;
    // A NaN or a value at -1 or below has no slot.
    if index.is_nan() || index <= -1.0 {
        return None;
    }
    // `float_to_int` truncates toward zero; a value past an int's range is no slot either.
    usize::try_from(float_to_int(index))
        .ok()
        .filter(|&n| n < len)
}

#[cfg(test)]
mod tests;
