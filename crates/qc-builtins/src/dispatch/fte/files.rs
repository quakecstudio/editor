// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fopen, PF_fclose, PF_fclose_i, PF_fgets, PF_fputs, PF_fwrite, PF_fwrite_internal, PF_fread, PF_fread_internal, PF_fseek64, PF_fseek32, PF_fsize64, PF_fsize32, PF_fcopy, PF_frename, PF_fremove, PF_fexists, PF_rmtree, PF_whichpack, PF_buf_loadfile, PF_buf_writefile

//! The builtins that read and write files (FTEBI-11).

use qc_types::Slot;
use qc_vm::convert::{float_to_int, int_to_float};

use super::memory::Span;
use super::{Call, Outcome};
use crate::dispatch::parms::{PARM3, PARM4};
use crate::error::BuiltinError;
use crate::fte::buffers::Place;
use crate::fte::files::{Bytes, Line, Mode, Names, NoFile, OpenFile, clean_path, lines};
use crate::fte::search::PackageName;
use crate::fte::{FteError, Function};
use crate::printf::convert::general;

/// `WP_FULLPATH`.
const FULL_PATH: i32 = 2;
const HALF: u32 = 32;

/// How many bits a program gives and gets a size in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wide {
    Int,
    Int64,
}

/// What FTE gives for a file that it cannot rename or remove. Its source says "random, but whatever".
const NOT_CHANGED: f32 = -5.0;

/// What a file builtin gives when the file is not there or cannot be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// The name is refused, or the file to copy is not there.
    Name,
    /// The copy cannot be written.
    Output,
    /// The file cannot be renamed or removed.
    Change,
}

impl Failure {
    const fn number(self) -> f32 {
        match self {
            Self::Name => -1.0,
            Self::Output => -2.0,
            Self::Change => NOT_CHANGED,
        }
    }
}

impl NoFile {
    /// What `builtin` prints for it.
    fn message(self, builtin: &str) -> String {
        match self {
            Self::OutOfRange => format!("{builtin}: File out of range\n"),
            Self::Closed => format!("{builtin}: File is not open\n"),
        }
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn files(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Fopen => self.fopen(),
            Function::Fclose => self.fclose(),
            Function::Fgets => self.fgets(),
            Function::Fputs => self.fputs(),
            Function::Fwrite => self.fwrite(),
            Function::Fread => self.fread(),
            Function::Fseek32 => self.fseek(Wide::Int),
            Function::Fseek64 => self.fseek(Wide::Int64),
            Function::Fsize32 => self.fsize(Wide::Int),
            Function::Fsize64 => self.fsize(Wide::Int64),
            Function::Fcopy => self.fcopy(),
            Function::Frename => self.frename(),
            Function::Fremove => self.fremove(),
            // FTEBI-11.8: FTE compares a depth that starts at 2 with 1.
            Function::Fexists => self.return_float(0.0),
            Function::Rmtree => self.rmtree(),
            Function::Whichpack => self.whichpack(),
            Function::BufLoadfile => self.buf_loadfile(),
            Function::BufWritefile => self.buf_writefile(),
            _ => return None,
        })
    }

    /// The bytes of the file that `names` stands for, and the name it has.
    fn read_named(&mut self, names: &Names) -> Option<(Vec<u8>, Vec<u8>)> {
        let system = self.engine.host.system();
        [Some(&names.path), names.fallback.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|name| Some((name.clone(), system.read(&clean_path(name)?)?)))
    }

    /// Whether another file can be opened; says so when not.
    pub(super) fn has_file_room(&mut self, name: &[u8]) -> bool {
        let has_room = self.engine.fte.files.has_room();
        if !has_room {
            self.engine
                .print([b"qcfopen(\"", name, b"\"): too many files open\n"].concat());
        }
        has_room
    }

    fn fopen(&mut self) -> Outcome {
        let name = self.string(0)?;
        let mode = self.whole_or(1, -1)?;
        let size = self.whole_or(2, 0)?;
        self.engine.print_for_developer(
            [
                b"qcfopen(\"",
                &*name,
                b"\", ",
                mode.to_string().as_bytes(),
                b") called\n",
            ]
            .concat(),
        );
        if !self.has_file_room(&name) {
            return self.return_float(-1.0);
        }
        let is_address = [&b"tcp://"[..], b"tls://", b"ws:", b"wss:"]
            .iter()
            .any(|scheme| name.starts_with(scheme));
        // FTEBI-11.13: no program of ours opens a connection.
        if mode < 0 && is_address {
            return self.return_float(-1.0);
        }
        let Some(names) = Names::of(&name) else {
            self.engine
                .print([b"qcfopen(\"", &*name, b"\"): Access denied\n"].concat());
            return self.return_float(-1.0);
        };
        let file = match Mode::from_parm(mode) {
            Some(mode) => self.open_file(&names, mode, size),
            None => None,
        };
        match file {
            Some(file) => {
                let handle = self.engine.fte.files.open(file);
                self.return_float(handle)
            }
            None => self.return_float(-1.0),
        }
    }

    fn open_file(&mut self, names: &Names, mode: Mode, size: i32) -> Option<OpenFile> {
        let new = |mode| OpenFile::new(names.path.clone(), mode, Bytes::Ours(Vec::new()));
        match mode {
            Mode::Read | Mode::ReadWhole => {
                let (name, bytes) = self.read_named(names)?;
                Some(OpenFile::new(name, mode, Bytes::Ours(bytes)))
            }
            Mode::Append => {
                // The fallback is not looked at, so appending never copies a file.
                let own = Names {
                    path: names.path.clone(),
                    fallback: None,
                };
                let Some((name, bytes)) = self.read_named(&own) else {
                    return Some(new(Mode::Write));
                };
                let mut file = OpenFile::new(name, mode, Bytes::Ours(bytes));
                file.at = file.len;
                Some(file)
            }
            Mode::Write | Mode::Empty => Some(new(mode)),
            Mode::Memory | Mode::SharedMemory => {
                let bytes = match self.read_named(names) {
                    Some((_, bytes)) => bytes,
                    None if mode == Mode::SharedMemory => Vec::new(),
                    None => return None,
                };
                let size = usize::try_from(size).ok()?.max(bytes.len());
                let address = self.allocate(i32::try_from(size).ok()?)?.cast_signed();
                let machine = self.context.machine();
                machine.write_memory(address.cast_unsigned(), &bytes)?;
                let bytes = Bytes::Program { address, size };
                Some(OpenFile::new(names.path.clone(), mode, bytes))
            }
        }
    }

    /// The file whose handle is parameter 0; says why there is none.
    fn open_file_of(&mut self, builtin: &str) -> Result<Option<&mut OpenFile>, BuiltinError> {
        let handle = self.float(0)?;
        if let Err(none) = self.engine.fte.files.get(handle) {
            self.engine.print(none.message(builtin));
            return Ok(None);
        }
        Ok(self.engine.fte.files.get(handle).ok())
    }

    /// `%g` of a handle, in the messages that have it.
    fn out_of_range(&mut self, builtin: &str, handle: f32) {
        let handle = general(f64::from(handle));
        self.engine
            .print(format!("{builtin}: File out of range ({handle})\n"));
    }

    fn fclose(&mut self) -> Outcome {
        let handle = self.float(0)?;
        match self.engine.fte.files.close(handle) {
            Ok(file) => self.finish(&file),
            Err(NoFile::OutOfRange) => self.out_of_range("PF_fclose", handle),
            Err(none @ NoFile::Closed) => self.engine.print(none.message("PF_fclose")),
        }
        Ok(())
    }

    /// `PF_fclose_i`: writes a file that was changed, and frees the program's memory.
    fn finish(&mut self, file: &OpenFile) {
        let host = self.engine.host.clone();
        file.store(self.context.machine_view(), &host);
        if let Bytes::Program { address, .. } = file.bytes {
            // The program may have freed it.
            _ = self.context.machine().free(address.cast_unsigned());
        }
    }

    fn fgets(&mut self) -> Outcome {
        let handle = self.float(0)?;
        self.return_int(0)?;
        let line = self.engine.fte.files.get(handle).map(OpenFile::line);
        match line {
            Ok(Line::End) => Ok(()),
            Ok(Line::Text(text)) => self.return_string(text),
            Ok(Line::Address(address)) => self.return_int(address),
            Err(NoFile::OutOfRange) => {
                self.out_of_range("PF_fgets", handle);
                Ok(())
            }
            Err(none @ NoFile::Closed) => {
                self.engine.print(none.message("PF_fgets"));
                Ok(())
            }
        }
    }

    /// `PF_fwrite_internal`: how much of `given` the file `handle` took.
    pub(super) fn write_open(&mut self, handle: f32, given: &[u8]) -> usize {
        let written = self
            .engine
            .fte
            .files
            .get(handle)
            .map(|file| file.write(given));
        match written {
            Ok((size, store)) => {
                if let (Some(store), Some(given)) = (store, given.get(..size)) {
                    let machine = self.context.machine();
                    machine.write_memory(store.address.cast_unsigned(), given);
                }
                size
            }
            Err(none) => {
                self.engine.print(none.message("PF_fwrite"));
                0
            }
        }
    }

    fn fputs(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let text = self.var_string(1)?;
        self.write_open(handle, &text);
        Ok(())
    }

    /// The bytes that parameters 1 to 3 name: a pointer, a size and an offset. `None` when the size
    /// is below 0.
    fn given_span(&mut self) -> Result<Option<Span>, BuiltinError> {
        let (pointer, size) = (self.int(1)?, self.int(2)?);
        let offset = if self.argc() > PARM3 {
            self.int(PARM3)?
        } else {
            0
        };
        let size = usize::try_from(size).ok();
        Ok(size.map(|size| Span {
            pointer,
            offset,
            size,
        }))
    }

    fn fwrite(&mut self) -> Outcome {
        let handle = self.float(0)?;
        let bytes = self.given_span()?.and_then(|span| self.read_span(span));
        let Some(bytes) = bytes else {
            return self.refuse(FteError::Refused("PF_fwrite: invalid ptr / size\n"));
        };
        let size = self.write_open(handle, &bytes);
        self.return_size(size)
    }

    fn fread(&mut self) -> Outcome {
        let span = self.given_span()?;
        let room = span.filter(|span| self.make_room(*span).is_some());
        let Some(span) = room else {
            return self.refuse(FteError::Refused("PF_fread: invalid ptr / size\n"));
        };
        let read = match self.open_file_of("PF_fread")? {
            Some(file) => file.read(span.size),
            None => return self.return_int(0),
        };
        let Some(bytes) = read else {
            self.engine.print("PF_fread: File not opened for reading\n");
            return self.return_int(0);
        };
        self.write_span(span.pointer, span.offset, &bytes);
        self.return_size(bytes.len())
    }

    fn return_size(&mut self, size: usize) -> Outcome {
        self.return_int(i32::try_from(size).unwrap_or(i32::MAX))
    }

    /// Parameter 1 as a size, `None` when it is below 0 or the program gave none.
    fn given_size(&mut self, wide: Wide) -> Result<Option<usize>, BuiltinError> {
        if self.argc() <= 1 {
            return Ok(None);
        }
        let size = match wide {
            Wide::Int => i64::from(self.int(1)?),
            Wide::Int64 => {
                let [low, high, _] = self.slots(1)?;
                (i64::from(high.as_i32()) << HALF) | i64::from(low.bits())
            }
        };
        Ok(usize::try_from(size).ok())
    }

    fn return_wide(&mut self, wide: Wide, value: Option<usize>) -> Outcome {
        let value = value.map_or(-1, |value| i64::try_from(value).unwrap_or(i64::MAX));
        let [a, b, c, d, e, f, g, h] = value.to_le_bytes();
        let low = i32::from_le_bytes([a, b, c, d]);
        match wide {
            Wide::Int => self.return_int(low),
            Wide::Int64 => {
                let high = Slot::from_i32(i32::from_le_bytes([e, f, g, h]));
                self.return_slots([Slot::from_i32(low), high, Slot::ZERO])
            }
        }
    }

    fn fseek(&mut self, wide: Wide) -> Outcome {
        let to = self.given_size(wide)?;
        let was = self.open_file_of("PF_fseek")?.map(|file| {
            let was = file.at;
            file.at = to.unwrap_or(was);
            was
        });
        self.return_wide(wide, was)
    }

    fn fsize(&mut self, wide: Wide) -> Outcome {
        let to = self.given_size(wide)?;
        let was = self.open_file_of("PF_fsize")?.map(|file| {
            let was = file.len;
            if let Some(len) = to {
                file.resize(len);
            }
            was
        });
        self.return_wide(wide, was)
    }

    /// Parameters 0 and 1 as names of files.
    fn two_names(&mut self) -> Result<Option<(Names, Names)>, BuiltinError> {
        let (from, to) = (self.string(0)?, self.string(1)?);
        Ok(Names::of(&from).zip(Names::of(&to)))
    }

    fn return_done(&mut self, done: Result<(), Failure>) -> Outcome {
        self.return_float(done.map_or_else(Failure::number, |()| 0.0))
    }

    fn fcopy(&mut self) -> Outcome {
        let done = match self.two_names()? {
            Some((from, to)) => match self.read_named(&from) {
                Some((_, bytes)) => {
                    // FTEBI-11.6: FTE writes the copy over the file it read.
                    let system = self.engine.host.system();
                    let written = clean_path(&to.path).map(|name| system.write(&name, &bytes));
                    match written {
                        Some(Ok(())) => Ok(()),
                        Some(Err(_)) | None => Err(Failure::Output),
                    }
                }
                None => Err(Failure::Name),
            },
            None => Err(Failure::Name),
        };
        self.return_done(done)
    }

    fn frename(&mut self) -> Outcome {
        let done = match self.two_names()? {
            Some((from, to)) => {
                let system = self.engine.host.system();
                clean_path(&from.path)
                    .zip(clean_path(&to.path))
                    .and_then(|(from, to)| system.rename(&from, &to).ok())
                    .ok_or(Failure::Change)
            }
            None => Err(Failure::Name),
        };
        self.return_done(done)
    }

    fn fremove(&mut self) -> Outcome {
        let name = self.string(0)?;
        let done = match Names::of(&name) {
            Some(names) => {
                let system = self.engine.host.system();
                clean_path(&names.path)
                    .and_then(|name| system.remove(&name).ok())
                    .ok_or(Failure::Change)
            }
            None => Err(Failure::Name),
        };
        self.return_done(done)
    }

    fn rmtree(&mut self) -> Outcome {
        let name = self.string(0)?;
        self.engine.print(
            [
                b"rmtree(\"",
                &*name,
                b"\"): rmtree is not implemented at this time\n",
            ]
            .concat(),
        );
        Ok(())
    }

    fn whichpack(&mut self) -> Outcome {
        let name = self.string(0)?;
        let names = if self.whole_or(1, 0)? & FULL_PATH == 0 {
            PackageName::File
        } else {
            PackageName::Full
        };
        let system = self.engine.host.system();
        match clean_path(&name).and_then(|name| system.find(&name)) {
            Some(file) => {
                let package = names.of(&file.package).unwrap_or_default().to_vec();
                self.return_string(package)
            }
            None => self.return_int(0),
        }
    }

    fn buf_loadfile(&mut self) -> Outcome {
        let (name, handle) = (self.string(0)?, self.float(1)?);
        self.return_float(0.0)?;
        if self.engine.fte.buffers.get(handle).is_none() {
            return Ok(());
        }
        let Some(names) = Names::of(&name) else {
            self.engine
                .print([b"qcfopen: Access denied: ", &*name, b"\n"].concat());
            return Ok(());
        };
        let Some((_, bytes)) = self.read_named(&names) else {
            return Ok(());
        };
        if let Some(buffer) = self.engine.fte.buffers.get_mut(handle) {
            for line in lines(&bytes) {
                buffer.add(line, Place::End);
            }
        }
        self.return_float(1.0)
    }

    fn buf_writefile(&mut self) -> Outcome {
        let (file, handle) = (self.float(0)?, self.float(1)?);
        self.return_float(0.0)?;
        let from = self.whole_or(2, 0)?;
        let count = if self.argc() >= PARM4 {
            Some(self.float(PARM3)?)
        } else {
            None
        };
        let state = &mut self.engine.fte;
        let (Some(buffer), Ok(_)) = (state.buffers.get(handle), state.files.get(file)) else {
            return Ok(());
        };
        let used = i32::try_from(buffer.entries().len()).unwrap_or(i32::MAX);
        // Without a count FTE takes as many off the end as it skips at the start.
        let end = match count {
            Some(count) => float_to_int(int_to_float(from) + count),
            None => used.saturating_sub(from),
        };
        let place = |at: i32| usize::try_from(at.clamp(0, used)).unwrap_or(0);
        let chosen = buffer.entries().get(place(from)..place(end));
        let mut text = Vec::new();
        for line in chosen.unwrap_or_default().iter().flatten() {
            text.extend_from_slice(line);
            text.push(b'\n');
        }
        if !text.is_empty() {
            self.write_open(file, &text);
        }
        self.return_float(1.0)
    }
}
