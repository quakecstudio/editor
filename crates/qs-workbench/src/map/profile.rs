// SPDX-License-Identifier: GPL-3.0-or-later

//! Compile profiles (P6-20, MAP-28): named lists of tasks that compile the open map with our
//! tools or others and start the game on it, as TrenchBroom's compile profiles run a map's
//! tools and launch an engine. A task's paths are written with expressions, `${MAP_DIR}` and
//! the others of [`Variable`], expanded for the open map when the profile runs.
//!
//! Two profiles are built in, [`FULL_PROFILE`] and `FAST_PROFILE`; a project adds its own in
//! `PROFILES_FILE` at its root, a TOML file of `[[profile]]` tables, each a `name` and its
//! `tasks`. A project's profile of a built-in's name replaces it.

use qs_units::Seconds;
use std::path::{Path, PathBuf};
use std::time::Instant;

use qs_bsp::{Bsp, BspLoader};
use qs_commands::{Command, NoParams, Outcome, Precondition};
use qs_map_edit::textures::light_palette;
use qs_map_light::{
    CONTENT_EXTENSION, Extras, Finish, LIGHTS_RAD, Light, LightError, RAD_EXTENSION, RadFile,
    RadFiles, Sampling, Sidecars, TEXINFO_EXTENSION,
};
use qs_map_vis::{Mode, Tool, Vis, VisError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::preview::game_options::GameOptions;
use crate::preview::{GameStart, HasPreview, PreviewError};
use crate::{Workbench, WorkbenchError};
use qs_map_edit::{MapGame as _, MapReport};

/// The id of `map.profiles`.
pub const MAP_PROFILES: &str = "map.profiles";
/// The id of `map.run_profile`.
pub const MAP_RUN_PROFILE: &str = "map.run_profile";
/// The id of `map.choose_profile`.
pub const MAP_CHOOSE_PROFILE: &str = "map.choose_profile";
/// The file at a project's root that holds its compile profiles.
pub(crate) const PROFILES_FILE: &str = "compile-profiles.toml";
/// The built-in profile that compiles with vis and full light, then plays.
pub const FULL_PROFILE: &str = "Full";
/// The built-in profile that compiles with fast vis and fast light, then plays.
pub(crate) const FAST_PROFILE: &str = "Fast";

/// How much work vis does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VisSpeed {
    /// The portal flow, vis's default.
    #[default]
    Full,
    /// `vis -fast`.
    Fast,
}

/// How many samples light takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightSpeed {
    /// `light -extra`: four samples a luxel.
    #[default]
    Full,
    /// One sample a luxel, light's default.
    Fast,
}

/// One task of a compile profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "task", rename_all = "snake_case", deny_unknown_fields)]
pub enum Task {
    /// qs-map-bsp: the map as it is in the editor, saved or not, to `${BSP}`, with its portal
    /// and leak files beside it, as `map.compile` writes them.
    Bsp,
    /// qs-map-vis: `${BSP}` given its visibility from the portal file beside it.
    Vis {
        /// How much work vis does.
        #[serde(default)]
        speed: VisSpeed,
    },
    /// qs-map-light: `${BSP}` lit, with a `.lit` beside it when a light is coloured.
    Light {
        /// How many samples it takes.
        #[serde(default)]
        speed: LightSpeed,
    },
    /// A program run in `${MAP_DIR}` with these arguments, each expanded; a status other than
    /// success stops the profile. It reads the map's file as last saved.
    Tool {
        /// The program: a path, or a name found on the `PATH`.
        program: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
    },
    /// A file copied, each path expanded; the folders of `to` are made.
    Copy {
        /// The file copied.
        from: String,
        /// Where to.
        to: String,
    },
    /// `${BSP}`, and the `.lit` beside it when there is one, copied into the project's build,
    /// and the game started on the map.
    Launch,
    /// A file renamed or moved, each path expanded and a relative one taken from `${MAP_DIR}`;
    /// the folders of `to` are made, and a file there is replaced (TrenchBroom's Rename File,
    /// P7-08).
    Rename {
        /// The file.
        from: String,
        /// Its new path.
        to: String,
    },
    /// Files deleted: the path expanded, a relative one taken from `${MAP_DIR}`, its file name
    /// matching with `*` for any run of characters and `?` for any one (TrenchBroom's Delete
    /// Files, P7-08). None matching is no error.
    Delete {
        /// The file, or files by a pattern in its name.
        target: String,
    },
}

impl Task {
    /// Its name, as a profiles file writes it.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Bsp => "bsp",
            Self::Vis { .. } => "vis",
            Self::Light { .. } => "light",
            Self::Tool { .. } => "tool",
            Self::Copy { .. } => "copy",
            Self::Launch => "launch",
            Self::Rename { .. } => "rename",
            Self::Delete { .. } => "delete",
        }
    }

    /// Runs this task for the map `expansions` describes, each file it writes added to
    /// `written`; what compiling found, for a `bsp` task.
    fn run_task<C: HasPreview>(
        &self,
        context: &mut C,
        expansions: &Expansions,
        written: &mut Vec<PathBuf>,
    ) -> Result<Option<MapReport>, TaskError> {
        let bsp = expansions.bsp();
        let read = |path: &Path| qs_paths::read_regular_file(path).map_err(io(path));
        let mut write = |path: &Path, bytes: &[u8]| {
            std::fs::write(path, bytes).map_err(io(path))?;
            written.push(path.to_path_buf());
            Ok::<(), TaskError>(())
        };
        let expand = |text: &str| expansions.expand(text).map_err(TaskError::Expand);
        match self {
            Task::Bsp => {
                let (workbench, preview) = context.workbench_and_preview();
                let game = preview.game_base_path(workbench.played_game());
                let (compiled, report, _) = workbench
                    .compile_map(game.as_deref(), None)
                    .map_err(TaskError::Workbench)?;
                write(&bsp, &compiled.bsp)?;
                for (extension, bytes) in [
                    ("prt", compiled.portal_file.as_ref()),
                    ("pts", compiled.leak_file.as_ref()),
                ] {
                    let file = bsp.with_extension(extension);
                    match bytes {
                        Some(bytes) => write(&file, bytes)?,
                        // A file of an earlier compile would be read as this one's.
                        None => remove_stale(&file)?,
                    }
                }
                // What light reads beside the BSP (QBSP-15.54, QBSP-15.55), as ericw-tools' qbsp
                // writes it; the id dialect has none, and an earlier compile's would be read as
                // this one's.
                for (extension, bytes) in Sidecars::new(compiled.surfaces, compiled.leaves).files()
                {
                    let file = bsp.with_extension(extension);
                    match bytes {
                        Some(bytes) => write(&file, &bytes)?,
                        None => remove_stale(&file)?,
                    }
                }
                Ok(Some(report))
            }
            Task::Vis { speed } => {
                let portals = bsp.with_extension("prt");
                let prt = std::fs::read_to_string(&portals).map_err(io(&portals))?;
                let mode = match speed {
                    VisSpeed::Full => Mode::default(),
                    VisSpeed::Fast => Mode::Fast,
                };
                let played = context.workbench_and_preview().0.played_game();
                let seen = Vis::new(mode)
                    .flowing_as(Tool::EricwTools)
                    .for_game(played.maps())
                    .run(&read(&bsp)?, &prt)
                    .map_err(TaskError::Vis)?;
                write(&bsp, &seen)?;
                Ok(None)
            }
            Task::Light { speed } => light(context, &bsp, *speed, written).map(|()| None),
            Task::Tool { program, args } => {
                let program = expand(program)?;
                let args = args
                    .iter()
                    .map(|arg| expand(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let output = std::process::Command::new(&program)
                    .args(&args)
                    .current_dir(expansions.map_dir())
                    .output()
                    .map_err(io(Path::new(&program)))?;
                if output.status.success() {
                    Ok(None)
                } else {
                    Err(TaskError::Tool {
                        status: output.status,
                        said: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                        program,
                    })
                }
            }
            Task::Copy { from, to } => {
                let (from, to) = (PathBuf::from(expand(from)?), PathBuf::from(expand(to)?));
                if let Some(folder) = to.parent() {
                    std::fs::create_dir_all(folder).map_err(io(folder))?;
                }
                std::fs::copy(&from, &to).map_err(|error| TaskError::Copy {
                    from: from.clone(),
                    to: to.clone(),
                    error,
                })?;
                written.push(to);
                Ok(None)
            }
            Task::Rename { from, to } => {
                let in_map_dir = |path: String| expansions.map_dir().join(path);
                let (from, to) = (in_map_dir(expand(from)?), in_map_dir(expand(to)?));
                if let Some(folder) = to.parent() {
                    std::fs::create_dir_all(folder).map_err(io(folder))?;
                }
                std::fs::rename(&from, &to).map_err(|error| TaskError::Rename {
                    from: from.clone(),
                    to: to.clone(),
                    error,
                })?;
                written.retain(|file| *file != from);
                written.push(to);
                Ok(None)
            }
            Task::Delete { target } => {
                let target = expansions.map_dir().join(expand(target)?);
                let (Some(folder), Some(pattern)) = (target.parent(), target.file_name()) else {
                    return Ok(None);
                };
                let pattern = NamePattern(pattern.to_string_lossy().into_owned());
                let Ok(entries) = std::fs::read_dir(folder) else {
                    return Ok(None);
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() && pattern.matches(&entry.file_name().to_string_lossy()) {
                        std::fs::remove_file(&path).map_err(io(&path))?;
                    }
                }
                Ok(None)
            }
            Task::Launch => {
                let name = expansions.value(Variable::MapName).unwrap_or_default();
                let (workbench, preview) = context.workbench_and_preview();
                let built = preview
                    .checked_build(workbench)
                    .map_err(TaskError::Preview)?;
                let (project, mod_name) = (&built.project, &built.mod_name);
                let maps = project.join("build").join(mod_name).join("maps");
                std::fs::create_dir_all(&maps).map_err(io(&maps))?;
                // A name with a dot of its own keeps it: `e1m1.v2` is `e1m1.v2.bsp`.
                write(&maps.join(format!("{name}.bsp")), &read(&bsp)?)?;
                let colour = bsp.with_extension("lit");
                let target = maps.join(format!("{name}.lit"));
                if colour.exists() {
                    write(&target, &read(&colour)?)?;
                } else {
                    remove_stale(&target)?;
                }
                // An `.ent` of an earlier compile would people this one with its entities.
                remove_stale(&maps.join(format!("{name}.ent")))?;
                preview
                    .play_built(
                        built,
                        Some(name),
                        GameStart::Running,
                        GameOptions::default(),
                    )
                    .map_err(TaskError::Preview)?;
                Ok(None)
            }
        }
    }
}

/// A file name with `*` for any run of characters and `?` for any one, as TrenchBroom's Delete
/// Files reads one (P7-08).
#[derive(Clone, Debug, PartialEq, Eq)]
struct NamePattern(String);

impl NamePattern {
    /// Whether `name` is one this pattern names.
    fn matches(&self, name: &str) -> bool {
        let pattern: Vec<char> = self.0.chars().collect();
        let name: Vec<char> = name.chars().collect();
        // The places in the pattern reached so far, from each of which the rest may match.
        let mut reached = vec![false; pattern.len().saturating_add(1)];
        if let Some(first) = reached.first_mut() {
            *first = true;
        }
        close_stars(&pattern, &mut reached);
        for c in name {
            let mut next = vec![false; reached.len()];
            for (place, p) in pattern.iter().enumerate() {
                if !reached.get(place).copied().unwrap_or_default() {
                    continue;
                }
                let after = place.saturating_add(1);
                match p {
                    '*' => {
                        if let Some(stay) = next.get_mut(place) {
                            *stay = true;
                        }
                    }
                    '?' => set(&mut next, after),
                    p if *p == c => set(&mut next, after),
                    _ => {}
                }
            }
            close_stars(&pattern, &mut next);
            reached = next;
        }
        reached.last().copied().unwrap_or_default()
    }
}

/// Marks `place` reached.
fn set(reached: &mut [bool], place: usize) {
    if let Some(r) = reached.get_mut(place) {
        *r = true;
    }
}

/// Marks every place after a `*` reached wherever the `*` is: a star may match nothing.
fn close_stars(pattern: &[char], reached: &mut [bool]) {
    for (place, p) in pattern.iter().enumerate() {
        if *p == '*' && reached.get(place).copied().unwrap_or_default() {
            set(reached, place.saturating_add(1));
        }
    }
}

/// A compile profile: its name and its tasks, run in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Its name.
    pub name: String,
    /// What it does.
    pub tasks: Vec<Task>,
}

impl Profile {
    /// The profiles every project has.
    #[must_use]
    pub(crate) fn built_in() -> Vec<Self> {
        vec![
            Self {
                name: FULL_PROFILE.to_owned(),
                tasks: vec![
                    Task::Bsp,
                    Task::Vis {
                        speed: VisSpeed::Full,
                    },
                    Task::Light {
                        speed: LightSpeed::Full,
                    },
                    Task::Launch,
                ],
            },
            Self {
                name: FAST_PROFILE.to_owned(),
                tasks: vec![
                    Task::Bsp,
                    Task::Vis {
                        speed: VisSpeed::Fast,
                    },
                    Task::Light {
                        speed: LightSpeed::Fast,
                    },
                    Task::Launch,
                ],
            },
        ]
    }
}

/// The profiles file as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfilesFile {
    #[serde(default)]
    profile: Vec<Profile>,
}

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
    fn map_dir(&self) -> PathBuf {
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

/// Why a task stopped its profile.
#[derive(Debug)]
pub(crate) enum TaskError {
    /// Compiling, lighting or reading the map failed.
    Workbench(WorkbenchError),
    /// Building the project or starting the game failed.
    Preview(PreviewError),
    /// Vis stopped.
    Vis(VisError),
    /// Light stopped.
    Light(LightError),
    /// A path's expression could not be expanded.
    Expand(ExpandError),
    /// A file could not be read, written, copied or removed, or a program not started.
    Io {
        /// The file or program.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A file could not be copied.
    Copy {
        /// The file copied.
        from: PathBuf,
        /// Where to.
        to: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A file could not be renamed.
    Rename {
        /// The file renamed.
        from: PathBuf,
        /// Its new name.
        to: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// A program ended with a status other than success.
    Tool {
        /// The program.
        program: String,
        /// Its status.
        status: std::process::ExitStatus,
        /// What it wrote to its standard error.
        said: String,
    },
}

impl std::fmt::Display for TaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Workbench(error) => error.fmt(f),
            Self::Preview(error) => error.fmt(f),
            Self::Vis(error) => error.fmt(f),
            Self::Light(error) => error.fmt(f),
            Self::Expand(error) => error.fmt(f),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Rename { from, to, error } => {
                write!(
                    f,
                    "cannot rename {} to {}: {error}",
                    from.display(),
                    to.display()
                )
            }
            Self::Copy { from, to, error } => {
                write!(
                    f,
                    "cannot copy {} to {}: {error}",
                    from.display(),
                    to.display()
                )
            }
            Self::Tool {
                program,
                status,
                said,
            } => write!(f, "{program}: {status}: {said}"),
        }
    }
}

impl std::error::Error for TaskError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Workbench(error) => Some(error),
            Self::Preview(error) => Some(error),
            Self::Vis(error) => Some(error),
            Self::Light(error) => Some(error),
            Self::Expand(error) => Some(error),
            Self::Io { error, .. } | Self::Copy { error, .. } | Self::Rename { error, .. } => {
                Some(error)
            }
            Self::Tool { .. } => None,
        }
    }
}

/// The [`TaskError::Io`] of `error` on `path`.
fn io(path: &Path) -> impl FnOnce(std::io::Error) -> TaskError + '_ {
    move |error| TaskError::Io {
        path: path.to_path_buf(),
        error,
    }
}

/// How one task of a profile ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum TaskResult {
    /// It did what it says.
    Done,
    /// It stopped the profile.
    Failed {
        /// Why, as the person reads it.
        message: String,
    },
}

/// One task run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TaskRun {
    /// The task.
    pub task: Task,
    /// How long it took, in seconds.
    pub seconds: Seconds,
    /// How it ended.
    #[serde(flatten)]
    pub result: TaskResult,
}

/// What `map.run_profile` did: each task run, in order, up to and including one that failed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileRun {
    /// The profile's name.
    pub profile: String,
    /// The tasks run.
    pub tasks: Vec<TaskRun>,
    /// How long the whole profile took, in seconds.
    pub seconds: Seconds,
    /// What compiling the map found, when a `bsp` task ran.
    pub report: Option<MapReport>,
}

impl ProfileRun {
    /// Whether every task was done.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.tasks
            .iter()
            .all(|task| task.result == TaskResult::Done)
    }
}

impl<L: crate::Loader> Workbench<L> {
    /// The built-in profiles, then the project's, a project's of a built-in's name in its
    /// place.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::ProfilesRead`] when the project's profiles file cannot be read, and
    /// [`WorkbenchError::ProfilesParse`] when it is not a profiles file.
    pub fn profiles(&self) -> Result<Vec<Profile>, WorkbenchError> {
        let mut profiles = Profile::built_in();
        let Some(root) = self.root() else {
            return Ok(profiles);
        };
        let path = root.join(PROFILES_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(profiles),
            Err(error) => return Err(WorkbenchError::ProfilesRead { path, error }),
        };
        let file: ProfilesFile =
            toml::from_str(&text).map_err(|error| WorkbenchError::ProfilesParse {
                path: path.clone(),
                error,
            })?;
        for profile in file.profile {
            match profiles.iter_mut().find(|known| known.name == profile.name) {
                Some(known) => *known = profile,
                None => profiles.push(profile),
            }
        }
        Ok(profiles)
    }

    /// The profile `map.run_profile` runs when given none: the one chosen, else
    /// [`FULL_PROFILE`].
    #[must_use]
    pub fn chosen_profile(&self) -> &str {
        self.map_work.profile.as_deref().unwrap_or(FULL_PROFILE)
    }
}

/// The light task of the map whose BSP is at `bsp`, at `speed`: the BSP lit in place and its
/// `.lit` written beside it, or taken away when the light has no colour; each file written
/// added to `written`.
fn light<C: HasPreview>(
    context: &mut C,
    bsp: &Path,
    speed: LightSpeed,
    written: &mut Vec<PathBuf>,
) -> Result<(), TaskError> {
    let read = |path: &Path| qs_paths::read_regular_file(path).map_err(io(path));
    let mut write = |path: &Path, bytes: &[u8]| {
        std::fs::write(path, bytes).map_err(io(path))?;
        written.push(path.to_path_buf());
        Ok::<(), TaskError>(())
    };
    // The fast light is the quick one, without dirt and bounce (MAP-13, LIGHT-8.8); the full
    // light is the final one (MAP-14).
    let (sampling, finish) = match speed {
        LightSpeed::Full => (Sampling::Extra, Finish::Final),
        LightSpeed::Fast => (Sampling::Fast, Finish::Quick),
    };
    // What qbsp wrote beside the BSP for light: each texinfo's flags and each leaf's contents
    // (LIGHT-9.8, LIGHT-9.9).
    let beside = |extension: &str| std::fs::read(bsp.with_extension(extension)).ok();
    let (texinfo, content) = (beside(TEXINFO_EXTENSION), beside(CONTENT_EXTENSION));
    let sidecars = Sidecars::read(texinfo.as_deref(), content.as_deref())
        .map_err(|file| TaskError::Light(LightError::Sidecar(file)))?;
    // The game's palette colours what glass and a projected texture give (LIGHT-11.6).
    let (workbench, preview) = context.workbench_and_preview();
    let played = workbench.played_game();
    let palette = light_palette(
        workbench.root(),
        (preview.game_base_path(played).as_deref(), played.maps()),
    );
    // The surface lights files (LIGHT-16.6): `lights.rad` from the map's directory, which
    // stands for the directory ericw-tools' light runs in, unless the map's own is that name,
    // then the map's own, then the file `-radlights` or the worldspawn names, from the map's
    // directory when its name is not absolute.
    let light = Light::new(sampling)
        .with_finish(finish)
        .for_game(played.maps());
    let bytes = read(bsp)?;
    let own = bsp.with_extension(RAD_EXTENSION);
    let directory = bsp.parent().unwrap_or_else(|| Path::new(""));
    let shared = directory.join(LIGHTS_RAD);
    let lights = (own != shared)
        .then(|| std::fs::read(&shared).ok())
        .flatten();
    let map = std::fs::read(&own).ok();
    let name = light.radlights(&bytes).map_err(TaskError::Light)?;
    let named = name
        .as_deref()
        .map(|name| (name, std::fs::read(directory.join(name)).ok()));
    let extras = Extras {
        palette: palette.as_deref(),
        rad: RadFiles {
            lights: lights.as_deref(),
            map: map.as_deref(),
            named: named.as_ref().map(|(name, text)| RadFile {
                name,
                text: text.as_deref(),
            }),
        },
        ..sidecars.extras()
    };
    let lit = light.run_with(&bytes, extras).map_err(TaskError::Light)?;
    write(bsp, &lit.bsp)?;
    // What a debug option writes, beside the BSP (LIGHT-21.4, LIGHT-22).
    for file in &lit.debug_files {
        write(&file.kind.path_beside(bsp), &file.bytes)?;
    }
    let colour = bsp.with_extension("lit");
    match &lit.lit {
        Some(bytes) => write(&colour, bytes)?,
        // A `.lit` from an earlier compile would colour this one wrongly (BSP-18.2).
        None => remove_stale(&colour)?,
    }
    Ok(())
}

/// Removes `file` when it is there.
fn remove_stale(file: &Path) -> Result<(), TaskError> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io(file)(error)),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// `map.profiles`.
pub(crate) struct MapProfiles;

impl<C: HasPreview + 'static> Command<C> for MapProfiles {
    const ID: &'static str = MAP_PROFILES;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the compile profiles: the built-in Full and Fast, then \
        the project's own from compile-profiles.toml, each its name and its tasks.";
    type Params = NoParams;
    type Output = Vec<Profile>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        _: NoParams,
    ) -> Result<Outcome<Vec<Profile>, C>, WorkbenchError> {
        Ok(Outcome::unchanged(context.workbench().profiles()?))
    }
}

/// The parameters of `map.run_profile` and `map.choose_profile`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunProfileParams {
    /// The profile's name, as `map.profiles` lists it; for `map.run_profile`, the one chosen
    /// when not given.
    #[serde(default)]
    pub profile: Option<String>,
}

/// `map.choose_profile`.
pub(crate) struct MapChooseProfile;

impl<C: HasPreview + 'static> Command<C> for MapChooseProfile {
    const ID: &'static str = MAP_CHOOSE_PROFILE;
    const SUMMARY: &'static str = "Chooses the compile profile map.run_profile runs when given \
        none; none given chooses Full again.";
    type Params = RunProfileParams;
    type Output = String;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: RunProfileParams,
    ) -> Result<Outcome<String, C>, WorkbenchError> {
        let workbench = context.workbench();
        if let Some(name) = &params.profile
            && !workbench
                .profiles()?
                .iter()
                .any(|profile| &profile.name == name)
        {
            return Err(WorkbenchError::UnknownProfile { name: name.clone() });
        }
        workbench.map_work.profile = params.profile;
        Ok(Outcome::outside_history(
            workbench.chosen_profile().to_owned(),
        ))
    }
}

/// `map.run_profile`.
pub(crate) struct MapRunProfile;

impl<C: HasPreview + 'static> Command<C> for MapRunProfile {
    const ID: &'static str = MAP_RUN_PROFILE;
    const SUMMARY: &'static str = "Runs a compile profile on the open map, the one chosen when \
        none is named: its tasks in order, each timed, stopping at the first that fails; \
        reports each task's time and result.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = RunProfileParams;
    type Output = ProfileRun;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: RunProfileParams,
    ) -> Result<Outcome<ProfileRun, C>, WorkbenchError> {
        let (workbench, preview) = context.workbench_and_preview();
        let name = params
            .profile
            .unwrap_or_else(|| workbench.chosen_profile().to_owned());
        let profile = workbench
            .profiles()?
            .into_iter()
            .find(|profile| profile.name == name)
            .ok_or(WorkbenchError::UnknownProfile { name })?;
        let map = workbench
            .map()
            .ok_or(WorkbenchError::NoMap)?
            .path()
            .to_path_buf();
        let expansions = Expansions::new(
            map,
            workbench.root().map(Path::to_path_buf),
            preview.game_base_path(workbench.played_game()),
        );
        let started = Instant::now();
        let mut written = Vec::new();
        let mut run = ProfileRun {
            profile: profile.name,
            tasks: Vec::new(),
            seconds: Seconds::default(),
            report: None,
        };
        for task in profile.tasks {
            let began = Instant::now();
            let result = match task.run_task(context, &expansions, &mut written) {
                Ok(report) => {
                    if report.is_some() {
                        run.report = report;
                    }
                    TaskResult::Done
                }
                Err(error) => TaskResult::Failed {
                    message: error.to_string(),
                },
            };
            let failed = result != TaskResult::Done;
            run.tasks.push(TaskRun {
                task,
                seconds: Seconds::new(began.elapsed().as_secs_f64()),
                result,
            });
            if failed {
                break;
            }
        }
        run.seconds = Seconds::new(started.elapsed().as_secs_f64());
        if let Some(report) = &mut run.report {
            // The BSP the profile left, which vis and light changed after the compile counted it.
            let maps = context.workbench_and_preview().0.played_game().maps();
            if let Ok(bytes) = std::fs::read(expansions.bsp())
                && let Ok(bsp) = Bsp::read_format(&bytes, BspLoader::default(), maps, &[])
            {
                report.lumps = bsp.counts();
            }
            // Each file once, and only those still there: a later task, or a tool the profile
            // runs, may have deleted one.
            let mut seen = Vec::new();
            written.retain(|file| {
                let first = !seen.contains(file);
                seen.push(file.clone());
                first && file.is_file()
            });
            report.written = written;
        }
        Ok(Outcome::outside_history(run))
    }
}

#[cfg(test)]
mod tests;
