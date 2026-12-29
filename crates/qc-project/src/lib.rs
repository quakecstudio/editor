// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeC projects.
//!
//! A project is a set of modules (server, client and menu QuakeC), each a separate program
//! with its own `progs.src`, dialect, target engine and output path. A project is declared in
//! `quakec.toml`, or opened bare from a directory or a `progs.src` (PRJ-1, PRJ-2). Each
//! module's file graph is the ordered list of files it compiles (PRJ-6), read from its
//! `progs.src` in id's list form or FTEQCC's source form (PRJ-4) by following the
//! directives that decide which files are read (PRJ-5).
//!
//! Written from `docs/spec/project-file.md` and QC-23 of `docs/spec/language.md`, not ported.

mod dialect;
mod graph;
mod manifest;
mod module;
mod open;
mod options;
mod project;
mod stating;

#[cfg(test)]
mod tests;

pub use dialect::{Dialect, Target};
pub use module::{Module, ModuleKind};
pub use open::{Opening, enclosing, open, open_dir, open_file};
pub use project::{Project, ProjectError};

#[cfg(test)]
pub(crate) use graph::PRJ_MAX_DEPTH;
pub use graph::{
    Define, Diagnostic, FileGraph, Form, GraphFile, GraphIndex, MissingSource, ModuleRules,
    PRJ_MAX_FILES, Via, build_graph,
};
pub use manifest::{Action, ActionFault, Binding, Impulse, ManifestError, Task, tasks};
pub use qc_lexer::Code;
pub use qc_preproc::{FileRules, FsLoader, Loader, MemoryLoader, normalize};
pub use stating::StatingError;

/// The project file's name (PRJ-1.1).
pub const PRJ_MANIFEST: &str = "quakec.toml";
