// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the file a name means, and starting to read it.

use std::io;
use std::path::{Component, Path, PathBuf};

use qc_lexer::{Code, Dialect};
use qc_preproc::{FileRules, FileStart, Loader, include_dir_name, join_paths, normalize};

use super::cursor::Cursor;
use super::{Builder, GraphFile, GraphIndex, PRJ_MAX_DEPTH, PRJ_MAX_FILES, Via, dir_of, text};

/// A file a word may mean: its name, which only FTEQCC gives a file (PRJ-6.7), and its path.
type Candidate = (Option<String>, PathBuf);

/// An include directory: under FTEQCC its name, which a file found in it is named by
/// (PRJ-6.7), and its path.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct IncludeDir {
    pub(super) name: Option<String>,
    pub(super) path: PathBuf,
}

impl IncludeDir {
    /// The directory `dir` the module is given, whose source is in `root_dir`.
    pub(super) fn given(dir: &Path, root_dir: &Path, dialect: Dialect) -> Self {
        if dialect == Dialect::Fteqcc {
            Self {
                name: Some(text(&include_dir_name(dir.as_os_str().as_encoded_bytes()))),
                path: normalize(&root_dir.join(dir)),
            }
        } else {
            Self {
                name: None,
                path: normalize(dir),
            }
        }
    }
}

/// What `#pragma once` marks (PRJ-5.9): under FTEQCC the name of the file being compiled, which
/// `QCC_FindBestInclude` compares with the name it finds (`if (!strcmp(onced->name, fullname))`,
/// PRJ-6.8); under the other dialects the file.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) enum Marked {
    Name(String),
    Path(PathBuf),
}

impl Marked {
    /// The mark of the file at `path` named `name`: its name when it has one.
    pub(super) fn of(name: Option<&String>, path: &Path) -> Self {
        name.map_or_else(|| Self::Path(path.to_path_buf()), |n| Self::Name(n.clone()))
    }
}

/// Whether FTEQCC's `QCC_JoinPaths` takes `word` as it is: it starts with `/` or `\`.
fn absolute(word: &str) -> bool {
    word.starts_with(['/', '\\'])
}

impl<L: Loader> Builder<'_, L> {
    /// The file FTEQCC opens for the name `name`: the one of that name in the directory it is
    /// run in, the source's (PRJ-6.8).
    pub(super) fn open_path(&self, name: &str) -> PathBuf {
        normalize(&self.root_dir.join(name))
    }

    /// The name and the file of `word` found beside the file at `base`, named `base_name`
    /// under FTEQCC (PRJ-6.7, PRJ-6.8), or under the other dialects in `base`'s directory with
    /// no name (PRJ-5.2).
    fn beside(&self, word: &str, base_name: Option<&String>, base: &Path) -> Candidate {
        match base_name {
            Some(base_name) => {
                let name = text(&join_paths(word.as_bytes(), base_name.as_bytes()));
                let path = self.open_path(&name);
                (Some(name), path)
            }
            None => (None, normalize(&dir_of(base).join(word))),
        }
    }

    /// The name and the file of `word` found in the include directory `dir` (PRJ-6.7): under
    /// FTEQCC the word after the directory's name, the file in the directory's path, or the
    /// word alone and its file when `QCC_JoinPaths` takes it as it is.
    fn in_dir(&self, word: &str, dir: &IncludeDir) -> Candidate {
        match &dir.name {
            Some(_) if absolute(word) => (Some(word.to_owned()), self.open_path(word)),
            Some(dir_name) => {
                let name = text(&join_paths(word.as_bytes(), dir_name.as_bytes()));
                (Some(name), normalize(&dir.path.join(word)))
            }
            None => (None, normalize(&dir.path.join(word))),
        }
    }

    /// The components of `path` that the name `name` spells, as the directories holding them
    /// spell them, joined with `/`, when one differs from the name's (PRJ-7.2). The
    /// directory the name was resolved against is not compared.
    fn stored_spelling(&mut self, name: &Path, path: &Path) -> Option<String> {
        let spelt = normalize(name)
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count();
        let components: Vec<Component<'_>> = path.components().collect();
        let first = components.len().saturating_sub(spelt);
        let mut prefix: PathBuf = components.iter().take(first).collect();
        let mut differs = false;
        let mut stored = Vec::new();
        for component in components.iter().skip(first) {
            prefix.push(component);
            let name = component.as_os_str();
            let on_disk = self
                .loader
                .stored_name(&prefix)
                .unwrap_or_else(|| name.to_os_string());
            differs |= on_disk != name;
            stored.push(on_disk.to_string_lossy().into_owned());
        }
        differs.then(|| stored.join("/"))
    }

    /// Finds `word` (PRJ-5.2) and starts reading it. Under FTEQCC an `#include` or an
    /// `#includelist` entry is found beside the file being compiled, not the file it is in
    /// (PRJ-5.11, FTEF-14.40); under GMQCC an `#include` is found beside the file it is in and
    /// then beside the file being compiled (PRJ-5.12). Each candidate is named as PRJ-6.7 says,
    /// and under FTEQCC is the file of its name (PRJ-6.8).
    pub(super) fn bring_in(&mut self, word: &str, line: u32, via: Via) {
        let Some(cursor) = self.stack.last() else {
            return;
        };
        let from = cursor.path.clone();
        let parent = cursor.entry;
        let candidates = self.candidates(cursor, word, via);
        let Some((name, path, bytes)) = self.open_first(&candidates, &from, line, via) else {
            return;
        };
        // PRJ-7.4: under DOS's rules the name opens the stored one on every host.
        if self.files == FileRules::Host
            && let Some(stored) = self.stored_spelling(Path::new(word), &path)
        {
            let message = format!("{word} differs in case from the file it opens, {stored}");
            self.report(Code::W0402, message, &from, line);
        }
        if self.once.contains(&Marked::of(name.as_ref(), &path)) {
            return;
        }
        if self.stack.len() >= PRJ_MAX_DEPTH {
            let message = format!("files nested too deeply to read {}", path.display());
            self.report(Code::E0408, message, &from, line);
            return;
        }
        if self.graph.files.len() >= PRJ_MAX_FILES {
            let message = "too many files in the project graph".to_owned();
            self.report(Code::E0407, message, &from, line);
            self.stack.clear();
            return;
        }
        let entry = self.graph.files.len();
        self.graph.files.push(GraphFile {
            path: path.clone(),
            name: name.clone(),
            via,
            parent: parent.map(GraphIndex::new),
        });
        let mut cursor = if self.dialect.has_fteqcc_extensions() {
            let start = if via == Via::Include {
                FileStart::Included
            } else {
                FileStart::Compiled
            };
            Cursor::fteqcc(path, name, bytes, Some(entry), start)
        } else {
            Cursor::vanilla(path, name, bytes, Some(entry))
        };
        // `QCC_Include(fullname, newunit)`: only a file read as a new unit is compiled.
        if via == Via::Include
            && let Some(including) = self.stack.last()
        {
            cursor.unit.clone_from(&including.unit);
            cursor.unit_name.clone_from(&including.unit_name);
        }
        self.stack.push(cursor);
    }

    /// Every file `word` of the file `cursor` may mean, each once, in the order they are tried.
    fn candidates(&self, cursor: &Cursor, word: &str, via: Via) -> Vec<Candidate> {
        let here = (cursor.name.as_ref(), cursor.path.as_path());
        let unit = (cursor.unit_name.as_ref(), cursor.unit.as_path());
        let beside: Vec<(Option<&String>, &Path)> = match (self.dialect, via) {
            (Dialect::Gmqcc, Via::Include) => vec![here, unit],
            (Dialect::Fteqcc, Via::Include | Via::IncludeList) => vec![unit],
            (Dialect::Vanilla, _)
            | (Dialect::Fteqcc, Via::Root | Via::Listed)
            | (Dialect::Gmqcc, Via::Root | Via::Listed | Via::IncludeList) => vec![here],
        };
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut add = |(name, path): Candidate| {
            if !candidates.iter().any(|(_, known)| *known == path) {
                candidates.push((name, path));
            }
        };
        for (base_name, base) in beside {
            add(self.beside(word, base_name, base));
        }
        // `QCC_FindBestInclude` tries every include directory; an absolute word is the same file
        // in each, which is tried once.
        for dir in &self.include_dirs {
            add(self.in_dir(word, dir));
        }
        candidates
    }

    /// The name, the path and the bytes of the first of `candidates` that opens. When none does,
    /// that is reported at `line` of the file `from`, and the build goes on without it.
    fn open_first(
        &mut self,
        candidates: &[Candidate],
        from: &Path,
        line: u32,
        via: Via,
    ) -> Option<(Option<String>, PathBuf, Vec<u8>)> {
        let mut first_error: Option<io::Error> = None;
        for (name, candidate) in candidates {
            match self.files.open(self.loader, candidate) {
                Ok((path, bytes)) => return Some((name.clone(), path, bytes)),
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        let shown = candidates.first().map_or_default(|(_, path)| path.clone());
        let reason = first_error.map_or_else(String::new, |e| e.to_string());
        self.graph.unread.insert(shown.clone(), reason.clone());
        let (code, what) = if via == Via::Include {
            (Code::E0111, "cannot include")
        } else {
            (Code::E0402, "Error opening")
        };
        let message = format!("{what} {}: {reason}", shown.display());
        self.report(code, message, from, line);
        None
    }
}
