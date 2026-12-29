// SPDX-License-Identifier: GPL-3.0-or-later

//! The values a command's parameter is offered from the workspace (L-119): the project's files
//! and maps, the open map's entities, the classnames the project's code defines, its symbols,
//! and the textures the open map can use. The line and the palette list them while the
//! parameter is asked for; a command names which source each parameter takes
//! ([`qs_commands::Command::SOURCES`]).

use std::path::{Path, PathBuf};

use qs_commands::params::{Offer, ValueSource};
use qs_map_edit::MapProject;
use qs_map_edit::backup::BACKUP_FOLDER;
use qs_map_edit::textures::TextureSources;

use crate::tree::{NameOrder, tree};
use crate::{HasWorkbench, Workbench};

/// The ending of a map's file.
const MAP_ENDING: &str = "map";

/// The endings of the files a project lists besides those it compiles (L-160): QuakeC and its
/// project files, maps and their entity files, scenario tests, configs and notes.
const PROJECT_ENDINGS: [&str; 12] = [
    "qc", "qh", "src", "toml", "map", "ent", "def", "fgd", "scenario", "cfg", "txt", "md",
];

/// The folder of the project's root a build and Play write into, which is not listed.
const BUILD_FOLDER: &str = "build";

/// Whether `path` ends in one of `endings`, in any case.
fn ends_in(path: &Path, endings: &[&str]) -> bool {
    path.extension().is_some_and(|ending| {
        endings
            .iter()
            .any(|wanted| ending.eq_ignore_ascii_case(wanted))
    })
}

impl<L: crate::Loader> Workbench<L> {
    /// Every `.map` file under the open project's root, in path order; none with no project.
    #[must_use]
    pub fn project_maps(&self) -> Vec<PathBuf> {
        self.files_under_root(&[MAP_ENDING])
    }

    /// Every file under the open project's root that ends in one of `endings`, in path order,
    /// but those of its build folder and of the map editor's backup folders (L-164); none with
    /// no project.
    fn files_under_root(&self, endings: &[&str]) -> Vec<PathBuf> {
        let Some(root) = self.root() else {
            return Vec::new();
        };
        let build = root.join(BUILD_FOLDER);
        let mut found = Vec::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            // As `map.game_files` walks a folder: a link is not followed, so the walk ends,
            // and a folder named with a leading `.`, such as `.git`, is passed over.
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name();
                let hidden = name.to_string_lossy().starts_with('.');
                let skipped = hidden || path == build || name == BACKUP_FOLDER;
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !skipped => dirs.push(path),
                    Ok(kind) if kind.is_file() && ends_in(&path, endings) => found.push(path),
                    Ok(_) | Err(_) => {}
                }
            }
        }
        found.sort();
        found
    }

    /// Reads again which of the project's files it does not compile are listed (L-160): its
    /// maps, tests, project files and other text files, under its root.
    pub(crate) fn find_project_files(&mut self) {
        self.files.uncompiled = self.files_under_root(&PROJECT_ENDINGS);
    }

    /// Every file of the open project, by name without regard to case, as the tree lists them
    /// (L-174): the sources it compiles, and its maps, tests, project files and other text files
    /// under its root (L-160).
    #[must_use]
    pub fn listed_files(&self) -> Vec<PathBuf> {
        let mut files = self.files_in_path_order();
        files.sort_by_cached_key(|path| NameOrder::of_path(path));
        files
    }

    /// The files [`Self::listed_files`] lists, in path order.
    fn files_in_path_order(&self) -> Vec<PathBuf> {
        let mut files = self.host.files();
        files.extend(self.files.uncompiled.iter().cloned());
        files.sort();
        files.dedup();
        files
    }

    /// Builds the project's tree again when its files are not the ones it was built from, so an
    /// edit that changes no file list, as most keys do, does not sort them again.
    pub(crate) fn refresh_tree(&mut self) {
        let Some(root) = &self.root else {
            return;
        };
        let files = self.files_in_path_order();
        if files != self.files.listed {
            let mut listed = files.clone();
            listed.sort_by_cached_key(|path| NameOrder::of_path(path));
            self.files.tree = tree(&listed, root);
            self.files.listed = files;
        }
    }
}

/// A context that answers the sources from its workbench and its open map.
pub trait WorkspaceSources: HasWorkbench {
    /// The values of `source` now; none when there is nothing to draw them from: no project
    /// open for its files, maps, classnames and symbols, no map open for its entities and
    /// textures.
    fn source_values(&mut self, source: ValueSource) -> Vec<Offer> {
        match source {
            ValueSource::ProjectFiles => self.project_file_offers(),
            ValueSource::Maps => self.map_offers(),
            ValueSource::Entities => self.entity_offers(),
            ValueSource::Classnames => self.classname_offers(),
            ValueSource::Symbols => self.symbol_offers(),
            ValueSource::Textures => self.texture_offers(),
        }
    }

    /// The files the project compiles, each as the project graph names it, the name the
    /// commands take, shown by its path from the root.
    fn project_file_offers(&mut self) -> Vec<Offer> {
        let workbench = self.workbench();
        let Some(root) = workbench.root().map(Path::to_path_buf) else {
            return Vec::new();
        };
        workbench
            .project_files()
            .iter()
            .map(|path| Offer::shown_as(path.display().to_string(), relative(&root, path)))
            .collect()
    }

    /// Every `.map` file under the project's root, in path order, shown by its path from the
    /// root.
    fn map_offers(&mut self) -> Vec<Offer> {
        let workbench = self.workbench();
        let Some(root) = workbench.root().map(Path::to_path_buf) else {
            return Vec::new();
        };
        workbench
            .project_maps()
            .iter()
            .map(|path| Offer::shown_as(path.display().to_string(), relative(&root, path)))
            .collect()
    }

    /// The open map's entities, by number, each with its classname.
    fn entity_offers(&mut self) -> Vec<Offer> {
        let Some(document) = self.map_store().map() else {
            return Vec::new();
        };
        document
            .file()
            .entities
            .iter()
            .enumerate()
            .map(|(index, entity)| {
                let classname = entity.classname();
                let note = classname.map(|name| String::from_utf8_lossy(name).into_owned());
                Offer::noted(index.to_string(), note)
            })
            .collect()
    }

    /// The classnames the project's server code defines, by name.
    fn classname_offers(&mut self) -> Vec<Offer> {
        self.workbench()
            .entity_classes()
            .unwrap_or_default()
            .into_iter()
            .map(|class| Offer::plain(class.name))
            .collect()
    }

    /// The project's symbols, by name, each once, with its file.
    fn symbol_offers(&mut self) -> Vec<Offer> {
        let workbench = self.workbench();
        let root = workbench.root().map(Path::to_path_buf);
        let mut offers: Vec<Offer> = Vec::new();
        let mut named = std::collections::BTreeSet::new();
        for symbol in workbench.project_symbols() {
            if !named.insert(symbol.name.clone()) {
                continue;
            }
            let file = &symbol.range.path;
            let note = root
                .as_deref()
                .map_or_else(|| file.display().to_string(), |root| relative(root, file));
            offers.push(Offer::noted(symbol.name.clone(), Some(note)));
        }
        offers
    }

    /// The textures the open map can use, as `map.list_textures` lists them.
    fn texture_offers(&mut self) -> Vec<Offer> {
        let game = self.game_folders();
        let root = self.map_project().project_root();
        let Some(document) = self.map_store().map() else {
            return Vec::new();
        };
        TextureSources::load(
            document,
            root.as_deref(),
            (game.base.as_deref(), game.maps),
            game.chosen.as_deref(),
        )
        .listing(document)
        .textures
        .into_iter()
        .map(|texture| Offer::plain(texture.name))
        .collect()
    }
}

impl<C: HasWorkbench + ?Sized> WorkspaceSources for C {}

/// `path` from `root`, with `/` between its parts; the whole path when it is not under it.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests;
