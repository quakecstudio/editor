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
use std::path::Path;
use std::time::Instant;

use qs_bsp::{Bsp, BspLoader};
use qs_commands::{Command, NoParams, Outcome, Precondition};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::preview::HasPreview;
use crate::{Workbench, WorkbenchError};
use qs_map_edit::{MapGame as _, MapReport};

mod expand;
mod task;

pub(crate) use expand::Expansions;
pub use expand::{ExpandError, Variable};
use task::Written;
pub use task::{LightSpeed, Task, VisSpeed};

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
        let mut written = Written::default();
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
            report.written = written.still_there();
        }
        Ok(Outcome::outside_history(run))
    }
}

#[cfg(test)]
mod tests;
