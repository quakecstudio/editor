// SPDX-License-Identifier: GPL-3.0-or-later

//! The project's files as the tree the Project panel draws.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The project's files.
#[derive(Debug, Default)]
pub(crate) struct ProjectFiles {
    /// They as a tree, for the Project panel.
    pub(crate) tree: Vec<TreeEntry>,
    /// The files, in path order, that the tree was built from.
    pub(crate) listed: Vec<PathBuf>,
    /// The project's files it does not compile that its tree lists (L-160), found when it
    /// opens or its files come back from a checkpoint or a branch.
    pub(crate) uncompiled: Vec<PathBuf>,
}

/// What a row of the file tree is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A directory, whose entries follow it one level deeper.
    Directory,
    /// A file the project reads, with its path as the project graph names it.
    File(PathBuf),
}

/// One row of the file tree, in the order the tree is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    /// How deep it is: 0 for an entry of the project directory itself.
    pub depth: usize,
    /// The directory's or the file's name.
    pub name: String,
    /// Whether it is a directory or a file.
    pub kind: EntryKind,
}

/// Where a name sorts among others: without regard to case, then by its bytes, as Finder and
/// Zed sort (L-174).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct NameOrder(String, String);

impl NameOrder {
    /// The order of `name`.
    pub(crate) fn of(name: &str) -> Self {
        Self(name.to_lowercase(), name.to_owned())
    }

    /// The order of `path`, name by name.
    pub(crate) fn of_path(path: &Path) -> Vec<Self> {
        path.components()
            .map(|component| Self::of(&component.as_os_str().to_string_lossy()))
            .collect()
    }
}

/// A directory of the tree as it is built: its subdirectories and its files, by name.
#[derive(Default)]
struct Node {
    directories: BTreeMap<String, Node>,
    files: BTreeMap<String, PathBuf>,
}

impl Node {
    /// Adds `path`, whose components below the tree's root are `names`.
    fn insert(&mut self, names: &[String], path: PathBuf) {
        match names {
            [] => {}
            [name] => {
                self.files.insert(name.clone(), path);
            }
            [directory, rest @ ..] => self
                .directories
                .entry(directory.clone())
                .or_default()
                .insert(rest, path),
        }
    }

    /// Appends this directory's rows at `depth` to `out`: its directories, each followed by
    /// its own rows, then its files, each group by name without regard to case, as Finder and
    /// Zed list them (L-174).
    fn flatten(self, depth: usize, out: &mut Vec<TreeEntry>) {
        let mut directories: Vec<(String, Self)> = self.directories.into_iter().collect();
        directories.sort_by_cached_key(|(name, _)| NameOrder::of(name));
        let mut files: Vec<(String, PathBuf)> = self.files.into_iter().collect();
        files.sort_by_cached_key(|(name, _)| NameOrder::of(name));
        for (name, node) in directories {
            out.push(TreeEntry {
                depth,
                name,
                kind: EntryKind::Directory,
            });
            node.flatten(depth.saturating_add(1), out);
        }
        for (name, path) in files {
            out.push(TreeEntry {
                depth,
                name,
                kind: EntryKind::File(path),
            });
        }
    }
}

/// `files` as a tree under `root`, as [`Workbench::tree`](crate::Workbench::tree) lists it.
pub(crate) fn tree(files: &[PathBuf], root: &Path) -> Vec<TreeEntry> {
    let mut top = Node::default();
    for path in files {
        let below = path.strip_prefix(root).unwrap_or(path);
        let names: Vec<String> = below
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        top.insert(&names, path.clone());
    }
    let mut out = Vec::new();
    top.flatten(0, &mut out);
    out
}
