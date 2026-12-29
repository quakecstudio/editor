// SPDX-License-Identifier: GPL-3.0-or-later

//! The variables a task's paths are written with, and their values for the open map.

use std::path::{Path, PathBuf};

/// A name a task's path may use, written `${NAME}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variable {
    /// `${MAP}`: the map's file.
    Map,
    /// `${MAP_DIR}`: the folder it is in.
    MapDir,
    /// `${MAP_NAME}`: its name without the extension.
    MapName,
    /// `${BSP}`: `${MAP_DIR}/${MAP_NAME}.bsp`.
    Bsp,
    /// `${PROJECT}`: the project's root.
    Project,
    /// `${GAME}`: the game's base folder, as the preview host finds it.
    Game,
}

impl Variable {
    /// Every variable.
    pub const ALL: [Self; 6] = [
        Self::Map,
        Self::MapDir,
        Self::MapName,
        Self::Bsp,
        Self::Project,
        Self::Game,
    ];

    /// Its name, as written between `${` and `}`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Map => "MAP",
            Self::MapDir => "MAP_DIR",
            Self::MapName => "MAP_NAME",
            Self::Bsp => "BSP",
            Self::Project => "PROJECT",
            Self::Game => "GAME",
        }
    }
}

/// The values of the [`Variable`]s for one map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expansions {
    map: PathBuf,
    project: Option<PathBuf>,
    game: Option<PathBuf>,
}

impl Expansions {
    /// The values for the map at `map`, in the project at `project` and the game at `game`.
    #[must_use]
    pub(crate) const fn new(map: PathBuf, project: Option<PathBuf>, game: Option<PathBuf>) -> Self {
        Self { map, project, game }
    }

    /// The folder the map is in.
    pub(super) fn map_dir(&self) -> PathBuf {
        self.map.parent().map_or_default(Path::to_path_buf)
    }

    /// The BSP the map compiles to.
    #[must_use]
    pub(crate) fn bsp(&self) -> PathBuf {
        self.map.with_extension("bsp")
    }

    /// The value of `variable`; `None` for a project or a game there is none of.
    #[must_use]
    pub(crate) fn value(&self, variable: Variable) -> Option<String> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        match variable {
            Variable::Map => Some(text(&self.map)),
            Variable::MapDir => Some(text(&self.map_dir())),
            Variable::MapName => Some(
                self.map
                    .file_stem()
                    .map_or_default(|stem| stem.to_string_lossy().into_owned()),
            ),
            Variable::Bsp => Some(text(&self.bsp())),
            Variable::Project => self.project.as_deref().map(text),
            Variable::Game => self.game.as_deref().map(text),
        }
    }

    /// `text` with each `${NAME}` replaced by its variable's value.
    ///
    /// # Errors
    ///
    /// [`ExpandError`] for a name no variable has, a variable with no value, or a `${` with no
    /// `}`.
    pub(crate) fn expand(&self, text: &str) -> Result<String, ExpandError> {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("${") {
            out.push_str(rest.get(..start).unwrap_or_default());
            let after = rest.get(start.saturating_add(2)..).unwrap_or_default();
            let end = after.find('}').ok_or_else(|| ExpandError::Unclosed {
                text: text.to_owned(),
            })?;
            let name = after.get(..end).unwrap_or_default();
            let variable = Variable::ALL
                .into_iter()
                .find(|variable| variable.name() == name)
                .ok_or_else(|| ExpandError::Unknown {
                    name: name.to_owned(),
                })?;
            let value = self.value(variable).ok_or_else(|| ExpandError::NoValue {
                name: name.to_owned(),
            })?;
            out.push_str(&value);
            rest = after.get(end.saturating_add(1)..).unwrap_or_default();
        }
        out.push_str(rest);
        Ok(out)
    }
}

/// Why a task's path could not be expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExpandError {
    /// `${NAME}` names no variable.
    Unknown {
        /// The name.
        name: String,
    },
    /// The variable has no value: no project is open, or no game was found.
    NoValue {
        /// The name.
        name: String,
    },
    /// A `${` with no `}` after it.
    Unclosed {
        /// The text.
        text: String,
    },
}

impl std::fmt::Display for ExpandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { name } => write!(f, "no variable is called ${{{name}}}"),
            Self::NoValue { name } => write!(f, "${{{name}}} has no value here"),
            Self::Unclosed { text } => write!(f, "a ${{ has no }} in {text:?}"),
        }
    }
}

impl std::error::Error for ExpandError {}
