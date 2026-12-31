// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Running a program in the FTE oracle (`oracles/fte/fte.c`), as a process of its own.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use qc_trace::decode;

use super::{Outcome, Program, Refused};

/// What a warning's line starts with on the oracle's output.
const WARNING: &str = "warning ";

/// Why the oracle gave no trace.
#[derive(Debug)]
pub enum OracleError {
    /// The program could not be written for it.
    Program(Refused),
    /// A file could not be written or read, or the oracle not started.
    Io(PathBuf, io::Error),
    /// It refused the program or crashed, and said this.
    Failed(String),
    /// Its trace does not decode.
    Trace(qc_trace::TraceError),
}

impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Program(error) => error.fmt(f),
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Failed(text) => write!(f, "the FTE oracle gave no trace: {text}"),
            Self::Trace(error) => write!(f, "the FTE oracle's trace: {error}"),
        }
    }
}

impl std::error::Error for OracleError {}

/// The FTE oracle and the folder its files go in.
#[derive(Clone, Debug)]
pub struct Oracle {
    program: PathBuf,
    work: PathBuf,
}

impl Oracle {
    /// The oracle at `program`, whose files go in `work`, a folder that exists.
    ///
    /// # Errors
    ///
    /// [`OracleError::Io`] when there is no such program.
    pub fn new(program: &Path, work: &Path) -> Result<Self, OracleError> {
        Ok(Self {
            // It runs in `work`, where a relative path would name another file.
            program: program
                .canonicalize()
                .map_err(|error| OracleError::Io(program.to_owned(), error))?,
            work: work.to_owned(),
        })
    }

    /// Writes the lines of two runs of the program `name` that differ, ours and FTE's, beside its
    /// files.
    ///
    /// # Errors
    ///
    /// [`OracleError::Io`] when a file cannot be written.
    pub fn keep(&self, name: &str, ours: &Outcome, theirs: &Outcome) -> Result<(), OracleError> {
        for (extension, outcome) in [("ours.txt", ours), ("fte.txt", theirs)] {
            let path = self.work.join(name).with_extension(extension);
            std::fs::write(&path, outcome.lines().join("\n"))
                .map_err(|error| OracleError::Io(path, error))?;
        }
        Ok(())
    }

    /// Removes the files of the program `name`, whose runs agreed.
    ///
    /// # Errors
    ///
    /// [`OracleError::Io`] when one cannot be removed.
    pub fn forget(&self, name: &str) -> Result<(), OracleError> {
        for extension in ["dat", "init", "trace"] {
            let path = self.work.join(name).with_extension(extension);
            std::fs::remove_file(&path).map_err(|error| OracleError::Io(path, error))?;
        }
        Ok(())
    }

    /// Runs `program`, whose files are named after `name`.
    ///
    /// # Errors
    ///
    /// [`OracleError`] when there is no trace to read. An error of the run is in the trace.
    pub fn run(&self, name: &str, program: &Program) -> Result<Outcome, OracleError> {
        let path = |extension: &str| self.work.join(name).with_extension(extension);
        let io = |path: &Path| {
            let path = path.to_owned();
            move |error| OracleError::Io(path, error)
        };
        let (progs, init, trace) = (path("dat"), path("init"), path("trace"));
        let bytes = program.progs().map_err(OracleError::Program)?;
        std::fs::write(&progs, bytes).map_err(io(&progs))?;
        std::fs::write(&init, program.init()).map_err(io(&init))?;
        // FTE keeps the program's path in `char filename[128]`, so it gets the name alone.
        let output = Command::new(&self.program)
            .current_dir(&self.work)
            .args([&progs, &init, &trace].map(|path| path.file_name().unwrap_or_default()))
            .output()
            .map_err(io(&self.program))?;
        if !output.status.success() {
            let text = String::from_utf8_lossy(&output.stderr);
            return Err(OracleError::Failed(text.trim().to_owned()));
        }
        let bytes = std::fs::read(&trace).map_err(io(&trace))?;
        let warnings = output
            .stdout
            .split(|byte| *byte == b'\n')
            .filter_map(|line| line.strip_prefix(WARNING.as_bytes()))
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect();
        Ok(Outcome {
            trace: decode(&bytes).map_err(OracleError::Trace)?,
            warnings,
        })
    }
}
