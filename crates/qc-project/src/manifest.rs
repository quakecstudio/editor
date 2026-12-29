// SPDX-License-Identifier: GPL-3.0-or-later

//! `quakec.toml` (PRJ-2).

use std::fmt;
use std::num::NonZeroU8;
use std::path::{Component, Path};

use qc_progs::Game;
use serde::{Deserialize, Deserializer};

use crate::{Define, Dialect, ModuleKind, Target};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectTable {
    pub(crate) name: Option<String>,
    #[serde(rename = "mod")]
    pub(crate) mod_name: Option<String>,
    pub(crate) base: Option<String>,
    pub(crate) dialect: Option<Dialect>,
    pub(crate) target: Option<Target>,
    pub(crate) title: Option<String>,
    #[serde(default, deserialize_with = "game")]
    pub(crate) game: Option<Game>,
    pub(crate) default_module: Option<String>,
}

/// A project's or a module's `game` (PRJ-2.24, PRJ-2.21): `quake`, `quakeworld` or `hexen2`, any other value
/// refused as an unknown variant is.
fn game<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Game>, D::Error> {
    let name = String::deserialize(deserializer)?;
    Game::named(&name)
        .map(Some)
        .ok_or_else(|| serde::de::Error::unknown_variant(&name, &Game::NAMES))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModuleTable {
    pub(crate) kind: ModuleKind,
    pub(crate) src: String,
    pub(crate) name: Option<String>,
    pub(crate) dialect: Option<Dialect>,
    pub(crate) target: Option<Target>,
    pub(crate) output: Option<String>,
    #[serde(default, deserialize_with = "game")]
    pub(crate) game: Option<Game>,
    #[serde(default)]
    pub(crate) defines: Vec<String>,
    #[serde(default)]
    pub(crate) include_dirs: Vec<String>,
    #[serde(default)]
    pub(crate) fixed: Vec<String>,
    #[serde(default)]
    pub(crate) options: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskTable {
    pub(crate) name: String,
    pub(crate) command: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionTable {
    pub(crate) label: String,
    pub(crate) impulse: Option<i64>,
    pub(crate) command: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    #[serde(default)]
    pub(crate) project: ProjectTable,
    #[serde(default, rename = "module")]
    pub(crate) modules: Vec<ModuleTable>,
    #[serde(default, rename = "task")]
    pub(crate) tasks: Vec<TaskTable>,
    #[serde(default, rename = "action")]
    pub(crate) actions: Vec<toml::Spanned<ActionTable>>,
}

/// The bytes QSS reads a `bindlist.lst` line into, its ending NUL among them: `char
/// line[1024]` and `fgets(line, sizeof(line), file)` in `M_Keys_Populate` (PRJ-2.16).
const QSS_LINE_BUFFER: usize = 1024;
/// The bytes a written `bindlist.lst` line adds to its command and label: two pairs of
/// quotes, the space between them and the newline (PRJ-2.16).
const LINE_FRAME: usize = 6;
/// The command that marks a separator in a `bindlist.lst` (PRJ-2.16).
const SEPARATOR: &str = "-";

/// An impulse a key sends, 1 to 255: the client sends `in_impulse` as one byte, and 0 is none
/// (PRJ-2.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Impulse(NonZeroU8);

impl Impulse {
    /// The impulse `value`, when it is one a key can send.
    #[must_use]
    pub fn new(value: i64) -> Option<Self> {
        u8::try_from(value).ok().and_then(NonZeroU8::new).map(Self)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }
}

/// What a key bound to one of the mod's actions does (PRJ-2.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Sends this impulse: the command `impulse <n>`.
    Impulse(Impulse),
    /// Runs this console command.
    Command(String),
}

impl Binding {
    /// The console command a key bound to it runs.
    #[must_use]
    pub fn command(&self) -> String {
        match self {
            Self::Impulse(impulse) => format!("impulse {}", impulse.get()),
            Self::Command(command) => command.clone(),
        }
    }
}

/// One of the mod's actions a player binds a key to in the engine's key setup menu
/// (PRJ-2.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// What the menu calls it.
    pub label: String,
    /// What the key does.
    pub binding: Binding,
    /// The 1-based line of `quakec.toml` its `[[action]]` table starts on.
    pub line: usize,
}

/// Why an `[[action]]` table is refused (PRJ-2.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionFault {
    /// It has neither an `impulse` nor a `command`.
    NoBinding,
    /// It has both an `impulse` and a `command`.
    TwoBindings,
    /// Its `impulse` is not 1 to 255.
    ImpulseRange(i64),
    /// Its `label` or `command` is empty.
    Empty,
    /// Its `label` or `command` holds a `"` or a control character, a line break or a NUL
    /// among them, which a quoted token on one line of a C string cannot.
    Unquotable,
    /// Its `command` is `-`, which marks a separator.
    Separator,
    /// Its line would not fit QSS's 1024-byte line.
    TooLong,
}

impl fmt::Display for ActionFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBinding => f.write_str("it has neither an impulse nor a command"),
            Self::TwoBindings => f.write_str("it has both an impulse and a command"),
            Self::ImpulseRange(value) => write!(f, "impulse {value} is not 1 to 255"),
            Self::Empty => f.write_str("its label or command is empty"),
            Self::Unquotable => {
                f.write_str("its label or command holds a double quote or a control character")
            }
            Self::Separator => f.write_str("its command is \"-\", which marks a separator"),
            Self::TooLong => write!(
                f,
                "its line would be longer than the {} bytes QSS reads",
                QSS_LINE_BUFFER.saturating_sub(1)
            ),
        }
    }
}

impl Action {
    /// The action `table` declares, starting on `line`.
    fn of(table: ActionTable, line: usize) -> Result<Self, ManifestError> {
        let fault = |fault| ManifestError::BadAction { line, fault };
        let binding = match (table.impulse, table.command) {
            (None, None) => return Err(fault(ActionFault::NoBinding)),
            (Some(_), Some(_)) => return Err(fault(ActionFault::TwoBindings)),
            (Some(value), None) => Binding::Impulse(
                Impulse::new(value).ok_or_else(|| fault(ActionFault::ImpulseRange(value)))?,
            ),
            (None, Some(command)) => Binding::Command(command),
        };
        let command = binding.command();
        let label = table.label;
        if label.is_empty() || command.is_empty() {
            return Err(fault(ActionFault::Empty));
        }
        if [&label, &command]
            .iter()
            .any(|text| text.contains('"') || text.contains(char::is_control))
        {
            return Err(fault(ActionFault::Unquotable));
        }
        if command == SEPARATOR {
            return Err(fault(ActionFault::Separator));
        }
        let length = command
            .len()
            .saturating_add(label.len())
            .saturating_add(LINE_FRAME);
        if length >= QSS_LINE_BUFFER {
            return Err(fault(ActionFault::TooLong));
        }
        Ok(Self {
            label,
            binding,
            line,
        })
    }
}

/// A named command the project runs in its directory (PRJ-2.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// Its name, unique in the project.
    pub name: String,
    /// The command line the user's shell runs.
    pub command: String,
}

/// What [`parse`] reads: the `[project]` table, the modules, the tasks and the actions.
pub(crate) struct Parsed {
    pub(crate) project: ProjectTable,
    pub(crate) modules: Vec<CheckedModule>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) actions: Vec<Action>,
}

/// One module of the manifest, checked.
pub(crate) struct CheckedModule {
    pub(crate) name: String,
    pub(crate) kind: ModuleKind,
    pub(crate) src: String,
    pub(crate) dialect: Option<Dialect>,
    pub(crate) target: Option<Target>,
    pub(crate) output: Option<String>,
    pub(crate) game: Option<Game>,
    pub(crate) defines: Vec<Define>,
    pub(crate) include_dirs: Vec<String>,
    pub(crate) fixed: Vec<String>,
    pub(crate) options: Vec<String>,
}

/// What is wrong with a `quakec.toml` (PRJ-2.1 to PRJ-2.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestError {
    /// The file is not TOML of the manifest's shape (PRJ-2.1): TOML's own message, at its
    /// 1-based line.
    Toml {
        /// The line.
        line: usize,
        /// TOML's message.
        message: String,
    },
    /// No `[[module]]` is declared (PRJ-2.1).
    NoModule,
    /// The mod name is not one directory name (PRJ-2.3).
    BadModName(String),
    /// The base is not one directory name, or is `id1` or the mod's own (PRJ-2.13).
    BadBase(String),
    /// Two modules have this name (PRJ-2.4).
    DuplicateModule(String),
    /// `default_module` names no module of the project (PRJ-2.22): the name, and the modules'.
    UnknownDefaultModule {
        /// The name given.
        name: String,
        /// The project's modules, in the order declared.
        modules: Vec<String>,
    },
    /// The module's `src` has a root (PRJ-2.5).
    RootedSrc(String),
    /// The module's `output` has a root or leaves the project (PRJ-2.5).
    OutputOutside(String),
    /// The module's include directory has a root (PRJ-2.5).
    RootedIncludeDir {
        /// The module.
        module: String,
        /// The directory.
        dir: String,
    },
    /// The module's `defines` entry is not `NAME` or `NAME=VALUE` (PRJ-2.6).
    BadDefine {
        /// The module.
        module: String,
        /// The entry.
        entry: String,
    },
    /// The module's `fixed` entry is not a QuakeC name (PRJ-5.19).
    BadFixed {
        /// The module.
        module: String,
        /// The entry.
        entry: String,
    },
    /// The module's `options` entry chooses the files, the output or the tool, which the
    /// module's `src` and `output` say (PRJ-2.18).
    BadOption {
        /// The module.
        module: String,
        /// The option.
        option: String,
    },
    /// Two tasks have this name, or a task's name is empty (PRJ-2.10).
    BadTaskName(String),
    /// The title is blank or holds a control character, a line break or a NUL among them
    /// (PRJ-2.15).
    BadTitle(String),
    /// The `[[action]]` table on this 1-based line is refused (PRJ-2.16).
    BadAction {
        /// The line its table starts on.
        line: usize,
        /// Why.
        fault: ActionFault,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Toml { line, message } => write!(f, "line {line}: {message}"),
            Self::NoModule => f.write_str("no [[module]] is declared"),
            Self::BadModName(name) => {
                write!(f, "mod name {name:?} is not a single directory name")
            }
            Self::BadBase(name) => write!(
                f,
                "base {name:?} is not a single directory name other than {GAME_NAME} and the mod's"
            ),
            Self::DuplicateModule(name) => write!(f, "module name {name:?} is used twice"),
            Self::UnknownDefaultModule { name, modules } => write!(
                f,
                "default_module {name:?} is not a module of the project; its modules are {}",
                modules.join(", ")
            ),
            Self::RootedSrc(module) => write!(f, "module {module}: src must be a relative path"),
            Self::OutputOutside(module) => write!(
                f,
                "module {module}: output must be a relative path inside the project"
            ),
            Self::RootedIncludeDir { module, dir } => write!(
                f,
                "module {module}: include directory {dir:?} must be a relative path"
            ),
            Self::BadDefine { module, entry } => {
                write!(f, "module {module}: {entry:?} is not NAME or NAME=VALUE")
            }
            Self::BadFixed { module, entry } => {
                write!(f, "module {module}: fixed {entry:?} is not a name")
            }
            Self::BadOption { module, option } => write!(
                f,
                "module {module}: option {option:?} chooses the files or the output, which src \
                 and output give"
            ),
            Self::BadTaskName(name) if name.is_empty() => f.write_str("a task has no name"),
            Self::BadTaskName(name) => write!(f, "task name {name:?} is used twice"),
            Self::BadTitle(title) => {
                write!(f, "title {title:?} is blank or holds a control character")
            }
            Self::BadAction { line, fault } => write!(f, "line {line}: [[action]]: {fault}"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// The tasks of the project file `text` (PRJ-2.10), the whole file checked.
///
/// # Errors
///
/// The file is not a valid project file (PRJ-2.1 to PRJ-2.10).
pub fn tasks(text: &str) -> Result<Vec<Task>, ManifestError> {
    parse(text).map(|parsed| parsed.tasks)
}

/// Parses and checks `quakec.toml` (PRJ-2.1 to PRJ-2.6).
pub(crate) fn parse(text: &str) -> Result<Parsed, ManifestError> {
    let manifest: Manifest = toml::from_str(text).map_err(|e| ManifestError::Toml {
        line: e.span().map_or(1, |span| line_at(text, span.start)),
        message: e.message().to_owned(),
    })?;
    manifest.check()?;
    let mut modules: Vec<CheckedModule> = Vec::new();
    for table in manifest.modules {
        let module = CheckedModule::of(table, &modules)?;
        modules.push(module);
    }
    if let Some(name) = &manifest.project.default_module
        && !modules.iter().any(|module| module.name == *name)
    {
        return Err(ManifestError::UnknownDefaultModule {
            name: name.clone(),
            modules: modules.into_iter().map(|module| module.name).collect(),
        });
    }
    let mut tasks: Vec<Task> = Vec::new();
    for task in manifest.tasks {
        if task.name.is_empty() || tasks.iter().any(|t| t.name == task.name) {
            return Err(ManifestError::BadTaskName(task.name));
        }
        tasks.push(Task {
            name: task.name,
            command: task.command,
        });
    }
    let mut actions = Vec::new();
    for table in manifest.actions {
        let line = line_at(text, table.span().start);
        actions.push(Action::of(table.into_inner(), line)?);
    }
    Ok(Parsed {
        project: manifest.project,
        modules,
        tasks,
        actions,
    })
}

/// The number of the line of `text` that holds the byte `start`.
fn line_at(text: &str, start: usize) -> usize {
    let before = text.get(..start).unwrap_or_default();
    before
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        .saturating_add(1)
}

impl Manifest {
    /// Checks the `[project]` table, and that there is a module.
    fn check(&self) -> Result<(), ManifestError> {
        if let Some(title) = &self.project.title
            && (title.trim().is_empty() || title.contains(char::is_control))
        {
            return Err(ManifestError::BadTitle(title.clone()));
        }
        if self.modules.is_empty() {
            return Err(ManifestError::NoModule);
        }
        if let Some(name) = &self.project.mod_name
            && !valid_mod_name(name)
        {
            return Err(ManifestError::BadModName(name.clone()));
        }
        if let Some(base) = &self.project.base
            && !valid_base(base, self.project.mod_name.as_deref())
        {
            return Err(ManifestError::BadBase(base.clone()));
        }
        Ok(())
    }
}

impl CheckedModule {
    /// The module `table` declares, checked, after the modules `earlier` of the file.
    fn of(table: ModuleTable, earlier: &[Self]) -> Result<Self, ManifestError> {
        let name = table.name.unwrap_or_else(|| table.kind.as_str().to_owned());
        if earlier.iter().any(|m| m.name == name) {
            return Err(ManifestError::DuplicateModule(name));
        }
        if rooted(Path::new(&table.src)) {
            return Err(ManifestError::RootedSrc(name));
        }
        if let Some(output) = &table.output {
            let path = Path::new(output);
            let escapes = path.components().any(|c| c == Component::ParentDir);
            if rooted(path) || escapes {
                return Err(ManifestError::OutputOutside(name));
            }
        }
        if let Some(dir) = table.include_dirs.iter().find(|d| rooted(Path::new(d))) {
            return Err(ManifestError::RootedIncludeDir {
                module: name,
                dir: dir.clone(),
            });
        }
        let mut defines = Vec::new();
        for entry in &table.defines {
            let Some(define) = Define::parse(entry) else {
                return Err(ManifestError::BadDefine {
                    module: name,
                    entry: entry.clone(),
                });
            };
            defines.push(define);
        }
        if let Some(entry) = table
            .fixed
            .iter()
            .find(|entry| entry.contains('=') || Define::parse(entry).is_none())
        {
            return Err(ManifestError::BadFixed {
                module: name,
                entry: entry.clone(),
            });
        }
        Ok(Self {
            name,
            kind: table.kind,
            src: table.src,
            dialect: table.dialect,
            target: table.target,
            output: table.output,
            game: table.game,
            defines,
            include_dirs: table.include_dirs,
            fixed: table.fixed,
            options: table.options,
        })
    }
}

/// Whether `path` has a root (`/x`) or, on Windows, a drive (`C:`) (PRJ-2.5).
fn rooted(path: &Path) -> bool {
    path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_)))
}

/// The game's own directory, which every game is played over and no base names (PRJ-2.13):
/// id's `GAMENAME`.
const GAME_NAME: &str = "id1";

/// Whether `base` is a single directory name that is neither the game's own nor the mod's
/// `mod_name`, when it is known, in any letter case (PRJ-2.13).
pub(crate) fn valid_base(base: &str, mod_name: Option<&str>) -> bool {
    valid_mod_name(base)
        && !base.eq_ignore_ascii_case(GAME_NAME)
        && !mod_name.is_some_and(|name| base.eq_ignore_ascii_case(name))
}

/// Whether `name` is a single directory name (PRJ-2.3).
pub(crate) fn valid_mod_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}
