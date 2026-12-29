// SPDX-License-Identifier: GPL-3.0-or-later

//! The tasks of a compile profile: what each is, and what running it does.

use std::path::{Path, PathBuf};

use qs_map_edit::textures::light_palette;
use qs_map_edit::{MapGame as _, MapReport};
use qs_map_light::{
    CONTENT_EXTENSION, Extras, Finish, LIGHTS_RAD, Light, LightError, RAD_EXTENSION, RadFile,
    RadFiles, Sampling, Sidecars, TEXINFO_EXTENSION,
};
use qs_map_vis::{Mode, Tool, Vis, VisError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::expand::{ExpandError, Expansions, Variable};
use crate::WorkbenchError;
use crate::preview::game_options::GameOptions;
use crate::preview::{GameStart, HasPreview, PreviewError};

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
    pub(super) fn run_task<C: HasPreview>(
        &self,
        context: &mut C,
        expansions: &Expansions,
        written: &mut Written,
    ) -> Result<Option<MapReport>, TaskError> {
        let bsp = expansions.bsp();
        let expand = |text: &str| expansions.expand(text).map_err(TaskError::Expand);
        let in_map_dir = |text: &str| Ok(expansions.map_dir().join(expand(text)?));
        match self {
            Self::Bsp => return Self::compile(context, &bsp, written).map(Some),
            Self::Vis { speed } => Self::vis(context, &bsp, *speed, written)?,
            Self::Light { speed } => Self::light(context, &bsp, *speed, written)?,
            Self::Tool { program, args } => {
                let program = expand(program)?;
                let args: Result<Vec<_>, _> = args.iter().map(|arg| expand(arg)).collect();
                run_tool(program, &args?, &expansions.map_dir())?;
            }
            Self::Copy { from, to } => {
                let (from, to) = (PathBuf::from(expand(from)?), PathBuf::from(expand(to)?));
                make_folder_of(&to)?;
                std::fs::copy(&from, &to).map_err(|error| TaskError::Copy {
                    from,
                    to: to.clone(),
                    error,
                })?;
                written.0.push(to);
            }
            Self::Rename { from, to } => {
                let (from, to) = (in_map_dir(from)?, in_map_dir(to)?);
                make_folder_of(&to)?;
                std::fs::rename(&from, &to).map_err(|error| TaskError::Rename {
                    from: from.clone(),
                    to: to.clone(),
                    error,
                })?;
                written.0.retain(|file| *file != from);
                written.0.push(to);
            }
            Self::Delete { target } => delete(&in_map_dir(target)?)?,
            Self::Launch => {
                let name = expansions.value(Variable::MapName).unwrap_or_default();
                Self::launch(context, &bsp, name, written)?;
            }
        }
        Ok(None)
    }

    /// The bsp task: the open map compiled to `bsp`, with the files beside it that vis, light and the
    /// map view read.
    fn compile<C: HasPreview>(
        context: &mut C,
        bsp: &Path,
        written: &mut Written,
    ) -> Result<MapReport, TaskError> {
        let (workbench, preview) = context.workbench_and_preview();
        let game = preview.game_base_path(workbench.played_game());
        let (compiled, report, _) = workbench
            .compile_map(game.as_deref(), None)
            .map_err(TaskError::Workbench)?;
        written.write(bsp, &compiled.bsp)?;
        written.write_or_remove(&bsp.with_extension("prt"), compiled.portal_file.as_deref())?;
        written.write_or_remove(&bsp.with_extension("pts"), compiled.leak_file.as_deref())?;
        // What light reads beside the BSP (QBSP-15.54, QBSP-15.55), as ericw-tools' qbsp writes it;
        // the id dialect has none.
        for (extension, bytes) in Sidecars::new(compiled.surfaces, compiled.leaves).files() {
            written.write_or_remove(&bsp.with_extension(extension), bytes.as_deref())?;
        }
        Ok(report)
    }

    /// The vis task: what each leaf of `bsp` sees, worked out in place from the portals beside it.
    fn vis<C: HasPreview>(
        context: &mut C,
        bsp: &Path,
        speed: VisSpeed,
        written: &mut Written,
    ) -> Result<(), TaskError> {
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
            .run(&read(bsp)?, &prt)
            .map_err(TaskError::Vis)?;
        written.write(bsp, &seen)
    }

    /// The light task of the map whose BSP is at `bsp`, at `speed`: the BSP lit in place and its
    /// `.lit` written beside it, or taken away when the light has no colour; each file written
    /// added to `written`.
    fn light<C: HasPreview>(
        context: &mut C,
        bsp: &Path,
        speed: LightSpeed,
        written: &mut Written,
    ) -> Result<(), TaskError> {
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
        written.write(bsp, &lit.bsp)?;
        // What a debug option writes, beside the BSP (LIGHT-21.4, LIGHT-22).
        for file in &lit.debug_files {
            written.write(&file.kind.path_beside(bsp), &file.bytes)?;
        }
        // A `.lit` from an earlier compile would colour this one wrongly (BSP-18.2).
        written.write_or_remove(&bsp.with_extension("lit"), lit.lit.as_deref())
    }

    /// The launch task: the project built and the game started on `bsp`, copied into the mod's folder
    /// as the map `name`.
    fn launch<C: HasPreview>(
        context: &mut C,
        bsp: &Path,
        name: String,
        written: &mut Written,
    ) -> Result<(), TaskError> {
        let (workbench, preview) = context.workbench_and_preview();
        let built = preview
            .checked_build(workbench)
            .map_err(TaskError::Preview)?;
        let (project, mod_name) = (&built.project, &built.mod_name);
        let maps = project.join("build").join(mod_name).join("maps");
        std::fs::create_dir_all(&maps).map_err(io(&maps))?;
        // A name with a dot of its own keeps it: `e1m1.v2` is `e1m1.v2.bsp`.
        written.write(&maps.join(format!("{name}.bsp")), &read(bsp)?)?;
        let colour = bsp.with_extension("lit");
        let colour = colour.exists().then(|| read(&colour)).transpose()?;
        written.write_or_remove(&maps.join(format!("{name}.lit")), colour.as_deref())?;
        // An `.ent` of an earlier compile would people this one with its entities.
        remove_stale(&maps.join(format!("{name}.ent")))?;
        preview
            .play_built(
                built,
                Some(name),
                GameStart::Running,
                GameOptions::default(),
            )
            .map_err(TaskError::Preview)
    }
}

/// The files a profile's tasks wrote.
#[derive(Debug, Default)]
pub(super) struct Written(Vec<PathBuf>);

impl Written {
    /// Writes `bytes` to `path`.
    fn write(&mut self, path: &Path, bytes: &[u8]) -> Result<(), TaskError> {
        std::fs::write(path, bytes).map_err(io(path))?;
        self.0.push(path.to_path_buf());
        Ok(())
    }

    /// Writes `bytes` to `path`, or with none removes the file an earlier compile left there,
    /// which would be read as this one's.
    fn write_or_remove(&mut self, path: &Path, bytes: Option<&[u8]>) -> Result<(), TaskError> {
        match bytes {
            Some(bytes) => self.write(path, bytes),
            None => remove_stale(path),
        }
    }

    /// Each file once, and only those still there: a later task, or a tool the profile runs, may
    /// have deleted one.
    pub(super) fn still_there(self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for file in self.0 {
            if !files.contains(&file) && file.is_file() {
                files.push(file);
            }
        }
        files
    }
}

/// The bytes of the file at `path`.
fn read(path: &Path) -> Result<Vec<u8>, TaskError> {
    qs_paths::read_regular_file(path).map_err(io(path))
}

/// Makes the folder `file` is to be in.
fn make_folder_of(file: &Path) -> Result<(), TaskError> {
    match file.parent() {
        Some(folder) => std::fs::create_dir_all(folder).map_err(io(folder)),
        None => Ok(()),
    }
}

/// The tool task: `program` run with `args` in `folder`, which fails when the program does.
fn run_tool(program: String, args: &[String], folder: &Path) -> Result<(), TaskError> {
    let output = std::process::Command::new(&program)
        .args(args)
        .current_dir(folder)
        .output()
        .map_err(io(Path::new(&program)))?;
    if output.status.success() {
        return Ok(());
    }
    Err(TaskError::Tool {
        status: output.status,
        said: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        program,
    })
}

/// The delete task: each file whose name `target`'s matches, in its folder, removed.
fn delete(target: &Path) -> Result<(), TaskError> {
    let (Some(folder), Some(pattern)) = (target.parent(), target.file_name()) else {
        return Ok(());
    };
    let pattern = NamePattern(pattern.to_string_lossy().into_owned());
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && pattern.matches(&entry.file_name().to_string_lossy()) {
            std::fs::remove_file(&path).map_err(io(&path))?;
        }
    }
    Ok(())
}

/// A file name with `*` for any run of characters and `?` for any one, as TrenchBroom's Delete
/// Files reads one (P7-08).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NamePattern(pub(super) String);

impl NamePattern {
    /// Whether `name` is one this pattern names.
    pub(super) fn matches(&self, name: &str) -> bool {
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

/// Removes `file` when it is there.
fn remove_stale(file: &Path) -> Result<(), TaskError> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io(file)(error)),
        Ok(()) | Err(_) => Ok(()),
    }
}
