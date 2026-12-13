// SPDX-License-Identifier: GPL-3.0-or-later

//! Writing each module's `game` into `quakec.toml` (PRJ-2.21, L-182): the answer to the
//! question the editor asks when a project opens whose modules' games are only guessed.

use std::fmt;
use std::path::{Component, Path};

use qc_progs::Game;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value, value};

use crate::{Dialect, Project};

/// Why a project's games could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatingError {
    /// A game was given for a module the project does not have.
    UnknownModule {
        /// The name given.
        name: String,
        /// The project's modules.
        modules: Vec<String>,
    },
    /// The project file's text does not parse, or its `[[module]]` tables are not the
    /// project's modules.
    Manifest(String),
}

impl fmt::Display for StatingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownModule { name, modules } => write!(
                f,
                "\"{name}\" is not a module of the project; its modules are {}",
                modules.join(", ")
            ),
            Self::Manifest(message) => write!(f, "quakec.toml: {message}"),
        }
    }
}

impl std::error::Error for StatingError {}

impl Project {
    /// The text of `quakec.toml` with each module named in `games` stating its game
    /// (PRJ-2.21): `text`, the project file's current text, with a `game` key set in each of
    /// those `[[module]]` tables and the rest kept as written; for a bare project (`text`
    /// `None`), a new project file declaring its modules as the bare project found them
    /// (PRJ-1.2), by the same names and in its dialect, so it opens as the same project. With
    /// `dialect`, the file states it as the project's dialect too (PRJ-2.17), the answer to the
    /// question that asks for it (PRJ-1.8).
    ///
    /// # Errors
    ///
    /// [`StatingError::UnknownModule`] for a module the project does not have, and
    /// [`StatingError::Manifest`] when `text` does not parse or does not declare one
    /// `[[module]]` table for each of the project's modules.
    pub fn stating_games(
        &self,
        text: Option<&str>,
        games: &[(String, Game)],
        dialect: Option<Dialect>,
    ) -> Result<String, StatingError> {
        let mut chosen: Vec<Option<Game>> = vec![None; self.modules.len()];
        for (name, game) in games {
            let at = self
                .modules
                .iter()
                .position(|module| module.name == *name)
                .ok_or_else(|| StatingError::UnknownModule {
                    name: name.clone(),
                    modules: self.modules.iter().map(|m| m.name.clone()).collect(),
                })?;
            if let Some(slot) = chosen.get_mut(at) {
                *slot = Some(*game);
            }
        }
        match text {
            Some(text) => self.edited(text, &chosen, dialect),
            None => Ok(self.bare_manifest(&chosen, dialect)),
        }
    }

    /// `text` with `chosen[i]` set as the `game` of the `i`-th `[[module]]` table, and `dialect`
    /// as the project's, with each module's own `dialect`, which would override it, removed.
    fn edited(
        &self,
        text: &str,
        chosen: &[Option<Game>],
        dialect: Option<Dialect>,
    ) -> Result<String, StatingError> {
        let mut doc: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| StatingError::Manifest(error.to_string()))?;
        let wrong = || {
            StatingError::Manifest(format!(
                "it declares other modules than the project's {}",
                self.modules.len()
            ))
        };
        let tables = doc.get_mut("module").ok_or_else(wrong)?;
        match tables {
            Item::ArrayOfTables(tables) if tables.len() == chosen.len() => {
                for (table, game) in tables.iter_mut().zip(chosen) {
                    if let Some(game) = game {
                        table.insert("game", value(game.name()));
                    }
                    if dialect.is_some() {
                        table.remove("dialect");
                    }
                }
            }
            Item::Value(Value::Array(tables)) if tables.len() == chosen.len() => {
                for (table, game) in tables.iter_mut().zip(chosen) {
                    let Value::InlineTable(table) = table else {
                        return Err(wrong());
                    };
                    if let Some(game) = game {
                        table.insert("game", game.name().into());
                    }
                    if dialect.is_some() {
                        table.remove("dialect");
                    }
                }
            }
            Item::None | Item::Value(_) | Item::Table(_) | Item::ArrayOfTables(_) => {
                return Err(wrong());
            }
        }
        if let Some(dialect) = dialect {
            match doc
                .entry("project")
                .or_insert_with(|| Item::Table(Table::new()))
            {
                Item::Table(project) => {
                    project.insert("dialect", value(dialect.as_str()));
                }
                Item::Value(Value::InlineTable(project)) => {
                    project.insert("dialect", dialect.as_str().into());
                }
                Item::None | Item::Value(_) | Item::ArrayOfTables(_) => {
                    return Err(StatingError::Manifest(
                        "[project] is not a table".to_owned(),
                    ));
                }
            }
        }
        Ok(doc.to_string())
    }

    /// A project file declaring this bare project's modules, each with its game in `chosen`, in
    /// `dialect`, else the dialect it was read in, stated when it is given or not vanilla.
    fn bare_manifest(&self, chosen: &[Option<Game>], dialect: Option<Dialect>) -> String {
        let mut doc = DocumentMut::new();
        let stated = dialect.or_else(|| {
            self.modules
                .first()
                .map(|module| module.dialect)
                .filter(|dialect| *dialect != Dialect::Vanilla)
        });
        if let Some(dialect) = stated {
            let mut project = Table::new();
            project.insert("dialect", value(dialect.as_str()));
            doc.insert("project", Item::Table(project));
        }
        let mut tables = ArrayOfTables::new();
        for (module, game) in self.modules.iter().zip(chosen) {
            let src = module.src.strip_prefix(&self.root).unwrap_or(&module.src);
            let src: Vec<String> = src
                .components()
                .filter_map(|part| match part {
                    Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                    Component::Prefix(_)
                    | Component::RootDir
                    | Component::CurDir
                    | Component::ParentDir => None,
                })
                .collect();
            // PRJ-2.23: a module whose PRJ-1.4 name another took is named by its full path;
            // the file states its source's path within the project instead, numbered when that
            // too is taken, so the file opens anywhere and its names stay apart.
            let name = if Path::new(&module.name) == module.src {
                let relative = src.join("/");
                let taken = |name: &str| self.modules.iter().any(|other| other.name == name);
                (1_usize..)
                    .map(|n| match n {
                        1 => relative.clone(),
                        n => format!("{relative}-{n}"),
                    })
                    .find(|name| !taken(name))
                    .unwrap_or(relative)
            } else {
                module.name.clone()
            };
            let mut table = Table::new();
            table.insert("name", value(name));
            table.insert("kind", value(module.kind.as_str()));
            table.insert("src", value(src.join("/")));
            if let Some(game) = game {
                table.insert("game", value(game.name()));
            }
            tables.push(table);
        }
        doc.insert("module", Item::ArrayOfTables(tables));
        doc.to_string()
    }
}
