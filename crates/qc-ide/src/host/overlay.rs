// SPDX-License-Identifier: GPL-3.0-or-later

//! The text of the files that the editor has open, which is read in place of the disk's.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use qc_project::{Loader, ProjectError, normalize};

use super::AnalysisHost;
use super::module::Origin;
use super::open::Keep;

/// A loader that reads an open file's text before the disk.
pub(super) struct OverlayLoader<'a, L> {
    pub(super) overlays: &'a HashMap<PathBuf, Vec<u8>>,
    pub(super) inner: &'a mut L,
}

impl<L: Loader> Loader for OverlayLoader<'_, L> {
    fn load(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        match self.overlays.get(&normalize(path)) {
            Some(text) => Ok(text.clone()),
            None => self.inner.load(path),
        }
    }

    fn stored_name(&mut self, path: &Path) -> Option<std::ffi::OsString> {
        self.inner.stored_name(path)
    }

    fn file_names(&mut self, dir: &Path) -> Vec<std::ffi::OsString> {
        self.inner.file_names(dir)
    }
}

impl<L: Loader> AnalysisHost<L> {
    /// Sets the text of the open file `path`, which replaces its text on disk. Editing a
    /// project file or a `progs.src`, or a line of a QuakeC file that may be a directive
    /// (PRJ-5.1), such as an `#include`, reads the project again, so the module's file graph
    /// follows the text being typed.
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::reload`], when `path` is a project file whose new text does not
    /// open.
    pub fn set_overlay(&mut self, path: &Path, text: &[u8]) -> Result<(), ProjectError> {
        let path = normalize(path);
        let before = self.overlays.insert(path.clone(), text.to_vec());
        if self.shapes_project(&path) {
            return self.reload();
        }
        let before = before.or_else(|| self.loader.load(&path).ok());
        let Some(before) = before else {
            // A file with no text until now may be one a module names, which could not be read
            // when the project was (PRJ-4.5): read the project again, so the module compiles it.
            self.read_again(Keep::OnError)?;
            // A project that does not open as it stands was not read again: the file is then
            // analysed on its own, as any file no module holds.
            if !self.modules.iter().any(|m| m.file_id(&path).is_some()) {
                self.add_orphan(path);
            }
            return Ok(());
        };
        if directive_lines(&before) != directive_lines(text) {
            return self.read_again(Keep::OnError);
        }
        let mut found = false;
        for module in &mut self.modules {
            if let Some(file) = module.file_id(&path) {
                module.set_text(file, text.to_vec());
                found = true;
            }
        }
        if !found {
            self.add_orphan(path);
        }
        Ok(())
    }

    /// Forgets the open text of `path`: the file is read from disk again, and a file no module
    /// compiles is no longer analysed.
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::reload`], when `path` is a project file whose text on disk does not
    /// open.
    pub fn remove_overlay(&mut self, path: &Path) -> Result<(), ProjectError> {
        let path = normalize(path);
        if self.overlays.remove(&path).is_none() {
            return Ok(());
        }
        self.modules
            .retain(|m| !(m.origin == Origin::Unlisted && m.files.first() == Some(&path)));
        if self.shapes_project(&path) {
            return self.reload();
        }
        let text = self.loader.load(&path).unwrap_or_default();
        // The open text the modules still hold, now the overlay is gone.
        let open = self.text(&path);
        if open.is_some_and(|open| directive_lines(&open) != directive_lines(&text)) {
            return self.read_again(Keep::OnError);
        }
        for module in &mut self.modules {
            if let Some(file) = module.file_id(&path) {
                module.set_text(file, text.clone());
            }
        }
        Ok(())
    }

    /// The current text of `path`: its open text, else its text in a module, else what the
    /// loader reads; `None` when none of them has it.
    pub fn text(&mut self, path: &Path) -> Option<Vec<u8>> {
        let path = normalize(path);
        if let Some(text) = self.overlays.get(&path) {
            return Some(text.clone());
        }
        for module in &self.modules {
            if let Some(file) = module.file_id(&path) {
                return Some(module.db.file_text(file).to_vec());
            }
        }
        self.loader.load(&path).ok()
    }
}

/// Whether editing `path` changes the project's modules or their files: a `quakec.toml` or a
/// `.src` file (PRJ-1.1, PRJ-4).
pub(super) fn is_project_file(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "quakec.toml")
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("src"))
}

/// The endings of the files that may hold QuakeC: sources, and the headers and included
/// files a source names.
const QUAKEC_ENDINGS: [&str; 4] = ["qc", "qh", "h", "inc"];

/// Whether `path` may hold QuakeC, by its ending: only such a file is analysed on its own
/// when no module compiles it (QC-12.5).
pub(super) fn may_be_quakec(path: &Path) -> bool {
    path.extension().is_some_and(|ending| {
        QUAKEC_ENDINGS
            .iter()
            .any(|quakec| ending.eq_ignore_ascii_case(quakec))
    })
}

/// The UTF-8 byte order mark a file may start with, which the graph skips (PRJ-5.1).
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The lines of `text` that may choose a module's files (PRJ-5.1, PRJ-5.3): each logical line,
/// a `\` at a line's end joining the next, whose first byte that is not white space is `#`,
/// after a byte order mark at the start; and every line between an `#includelist` and its
/// `#endlist`, each a list of files. An `#include`, a list's entries and the `#ifdef` and
/// `#define` lines that choose between them are all among them.
pub(crate) fn directive_lines(text: &[u8]) -> Vec<Vec<u8>> {
    let text = text.strip_prefix(UTF8_BOM).unwrap_or(text);
    let mut lines = Vec::new();
    let mut logical: Vec<u8> = Vec::new();
    let mut in_list = false;
    for raw in text.split(|&b| b == b'\n') {
        let raw = raw.trim_ascii_end();
        if let Some(head) = raw.strip_suffix(b"\\") {
            logical.extend_from_slice(head);
            continue;
        }
        logical.extend_from_slice(raw);
        let line = core::mem::take(&mut logical);
        let word = line.trim_ascii_start();
        if word.starts_with(b"#includelist") {
            in_list = true;
        } else if word.starts_with(b"#endlist") {
            in_list = false;
        }
        if in_list || word.first() == Some(&b'#') {
            lines.push(line);
        }
    }
    lines.push(logical);
    lines
}
