// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_search_begin, PF_search_end, search_close, PF_search_getsize, PF_search_getfilename, PF_search_getfilesize, PF_search_getfilemtime, PF_search_getpackagename, PF_search_fopen, PF_fopen_search

//! The builtins that search for files (FTEBI-12).

use qc_vm::convert::int_to_float;

use super::{Call, Outcome};
use crate::dispatch::parms::PARM3;
use crate::error::BuiltinError;
use crate::fte::Function;
use crate::fte::files::{Bytes, Mode, OpenFile, is_private};
use crate::fte::search::{Flags, PackageName, Search};
use crate::moment::Moment;
use crate::system::GameFile;

/// Room enough for any time that a file was written.
const LONGEST_TIME: usize = 1024;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn searches(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::SearchBegin => self.search_begin(),
            Function::SearchEnd => self.search_end(),
            Function::SearchGetsize => self.search_getsize(),
            Function::SearchGetfilename => self.search_getfilename(),
            Function::SearchGetfilesize => self.search_getfilesize(),
            Function::SearchGetfilemtime => self.search_getfilemtime(),
            Function::SearchGetpackagename => self.search_getpackagename(),
            Function::SearchFopen => self.search_fopen(),
            _ => return None,
        })
    }

    fn search_begin(&mut self) -> Outcome {
        let pattern = self.string(0)?;
        let flags = Flags::from_parm(self.whole(1)?);
        let package = if self.argc() > PARM3 {
            Some(self.string(PARM3)?)
        } else {
            None
        };
        let system = self.engine.host.system();
        let search = Search::begin(system, &pattern, flags, package.as_deref());
        match search {
            Some(search) => {
                let handle = self.engine.fte.searches.open(search);
                self.return_float(int_to_float(i32::try_from(handle).unwrap_or(i32::MAX)))
            }
            None => {
                let message = [
                    b"PF_search_begin: bad search pattern \"",
                    &*pattern,
                    b"\"\n",
                ];
                self.engine.print(message.concat());
                self.return_float(-1.0)
            }
        }
    }

    fn search_end(&mut self) -> Outcome {
        let handle = self.whole(0)?;
        if self.engine.fte.searches.close(handle).is_none() {
            self.no_search("search_close", handle);
        }
        Ok(())
    }

    fn no_search(&mut self, builtin: &str, handle: i32) {
        self.engine
            .print(format!("{builtin}: Invalid search handle {handle}\n"));
    }

    fn search_getsize(&mut self) -> Outcome {
        let handle = self.whole(0)?;
        let search = self.engine.fte.searches.get(handle);
        let size = search.map(|search| search.found.len());
        if size.is_none() {
            self.no_search("PF_search_getsize", handle);
        }
        let size = i32::try_from(size.unwrap_or(0)).unwrap_or(i32::MAX);
        self.return_float(int_to_float(size))
    }

    /// The file that parameters 0 and 1 choose, a search and a number, and how the search names
    /// packages. The result is 0 until the caller gives another.
    fn found(&mut self, builtin: &str) -> Result<Option<(GameFile, PackageName)>, BuiltinError> {
        let (handle, number) = (self.whole(0)?, self.whole(1)?);
        self.return_int(0)?;
        let Some(search) = self.engine.fte.searches.get(handle) else {
            self.no_search(builtin, handle);
            return Ok(None);
        };
        let file = usize::try_from(number)
            .ok()
            .and_then(|number| search.found.get(number));
        Ok(file.map(|file| (file.clone(), search.names)))
    }

    fn search_getfilename(&mut self) -> Outcome {
        match self.found("PF_search_getfilename")? {
            Some((file, _)) => self.return_string(file.name),
            None => Ok(()),
        }
    }

    fn search_getfilesize(&mut self) -> Outcome {
        match self.found("PF_search_getfilesize")? {
            #[expect(
                clippy::cast_precision_loss,
                clippy::as_conversions,
                reason = "spec FTEBI-12.4: the size is a float"
            )]
            Some((file, _)) => self.return_float(file.size as f32),
            None => Ok(()),
        }
    }

    fn search_getfilemtime(&mut self) -> Outcome {
        let file = self.found("PF_search_getfilemtime")?;
        let time = file.and_then(|(file, _)| file.modified);
        // 0 is a time that is not known.
        let Some(time) = time.filter(|time| *time != 0) else {
            return Ok(());
        };
        let zone = self.engine.host.system().zone(time);
        self.return_string(Moment { time, zone }.strftime(b"%Y-%m-%d %H:%M:%S", LONGEST_TIME))
    }

    fn search_getpackagename(&mut self) -> Outcome {
        let file = self.found("PF_search_getpackagename")?;
        match file
            .as_ref()
            .and_then(|(file, names)| names.of(&file.package))
        {
            Some(package) => self.return_string(package.to_vec()),
            None => Ok(()),
        }
    }

    fn search_fopen(&mut self) -> Outcome {
        // FTE's message has the other builtin's name.
        let file = self.found("PF_search_getpackagename")?;
        self.return_float(-1.0)?;
        let Some((file, _)) = file else {
            return Ok(());
        };
        let name = &file.name;
        self.engine
            .print_for_developer([b"qcfopen(\"", &**name, b"\") called\n"].concat());
        if !self.has_file_room(name) {
            return Ok(());
        }
        if is_private(name) {
            self.engine
                .print([b"qcfopen(\"", &**name, b"\"): Access denied\n"].concat());
            return Ok(());
        }
        let Some(bytes) = self.engine.host.system().read_listed(&file) else {
            return Ok(());
        };
        let open = OpenFile::new(file.name, Mode::Read, Bytes::Ours(bytes));
        let handle = self.engine.fte.files.open(open);
        self.return_float(handle)
    }
}
