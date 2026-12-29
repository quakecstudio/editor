// SPDX-License-Identifier: GPL-3.0-or-later

//! `model.budget` (L-97, BUDGET-4): how much of the target engine's model limits an alias model
//! uses, and of id's: its vertices, triangles, frames, poses, skins and skin height against each
//! engine's bound (ENGT-5.12), with the share, the standing and the release the bound was read
//! at; and the issue a model past or near a bound gives. `model.import` answers the same for the
//! model it makes.

use std::path::{Path, PathBuf};

use qc_engines::{Engine, ModelBound, ModelLimit, ModelLimitFact, Past, SkinWidthCheck};
use qs_commands::{Access, Command, Outcome};
use qs_mdl::mdl::{IdLimits, Mdl, MdlFrameEntry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::map::budget::{LineBound, Ranked, Standing};
use crate::models::ModelError;
use crate::{HasWorkbench, Loader, Workbench};

/// The id of `model.budget`.
pub(crate) const MODEL_BUDGET: &str = "model.budget";
/// A share as a percentage.
const PERCENT: f64 = 100.0;
/// The bits of a skin width that make it no multiple of 4 (MDL-1.4).
const SKIN_WIDTH_UNALIGNED: i32 = 3;

/// The parameters of `model.budget`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelBudgetParams {
    /// The `.mdl` file.
    pub path: PathBuf,
}

/// One model limit of one engine (BUDGET-4.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelBudgetLine {
    /// The limit.
    pub limit: ModelLimit,
    /// Its name in words.
    pub name: String,
    /// What the model uses.
    pub used: usize,
    /// The engine's bound (ENGT-5.12).
    pub bound: LineBound,
    /// What the model uses over the bound, when there is one.
    pub share: Option<f64>,
    /// Where it stands (BUDGET-1.3).
    pub standing: Standing,
}

/// One engine's lines (BUDGET-4.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EngineModelBudget {
    /// The engine.
    pub engine: Engine,
    /// Its name.
    pub name: String,
    /// The release its bounds were read at (ENGT-1.6); none for id's, read from its source.
    pub release: Option<String>,
    /// A line for each limit, worst first (BUDGET-1.4).
    pub lines: Vec<ModelBudgetLine>,
}

/// What `model.budget` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelBudget {
    /// The target engine's lines, then id's when the target is another (BUDGET-1.2).
    pub engines: Vec<EngineModelBudget>,
    /// Each line past or near its bound, as an issue (BUDGET-4.3).
    pub issues: Vec<String>,
}

/// What a model uses of each model limit (BUDGET-4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measured {
    vertices: usize,
    triangles: usize,
    frames: usize,
    poses: usize,
    skins: usize,
    skin_height: usize,
}

impl Measured {
    /// What `mdl` uses: its header's vertices, triangles, frames, skins and skin height, and its
    /// poses, each frame of a frame group one.
    fn of(mdl: &Mdl<'_>) -> Self {
        let count = |value: i32| usize::try_from(value).unwrap_or_default();
        let poses = mdl
            .frames
            .iter()
            .map(|entry| match entry {
                MdlFrameEntry::Single(_) => 1,
                MdlFrameEntry::Group { frames, .. } => frames.len(),
            })
            .sum();
        Self {
            vertices: count(mdl.header.numverts),
            triangles: count(mdl.header.numtris),
            frames: count(mdl.header.numframes),
            poses,
            skins: count(mdl.header.numskins),
            skin_height: count(mdl.header.skinheight),
        }
    }

    /// What it uses of `limit`.
    const fn of_limit(self, limit: ModelLimit) -> usize {
        match limit {
            ModelLimit::Vertices => self.vertices,
            ModelLimit::Triangles => self.triangles,
            ModelLimit::Frames => self.frames,
            ModelLimit::Poses => self.poses,
            ModelLimit::Skins => self.skins,
            ModelLimit::SkinHeight => self.skin_height,
        }
    }
}

impl From<ModelBound> for LineBound {
    fn from(bound: ModelBound) -> Self {
        match bound {
            ModelBound::At(ModelLimitFact {
                most,
                past,
                source,
                path,
                limit: _,
            }) => Self::At {
                most,
                past,
                source: source.to_owned(),
                path: path.to_owned(),
            },
            ModelBound::Unlimited => Self::Unlimited,
            ModelBound::Unknown => Self::Unknown,
        }
    }
}

impl ModelBudgetLine {
    /// The line of `limit` for `engine`, the model using `used` (BUDGET-4.1).
    fn of(engine: Engine, limit: ModelLimit, used: usize) -> Self {
        let bound = engine.model_bound(limit);
        let (share, standing) = match bound {
            ModelBound::At(fact) => {
                let (share, standing) = Standing::of(used, fact.most);
                (Some(share), standing)
            }
            ModelBound::Unlimited => (None, Standing::Within),
            ModelBound::Unknown => (None, Standing::Unknown),
        };
        Self {
            limit,
            name: limit.name().to_owned(),
            used,
            bound: bound.into(),
            share,
            standing,
        }
    }

    /// Its issue among `engine`'s lines, naming the release the bound was read at, when it is
    /// past or near its bound (BUDGET-4.3).
    fn issue(&self, engine: &EngineModelBudget) -> Option<String> {
        let LineBound::At { most, past, .. } = &self.bound else {
            return None;
        };
        let read_at = engine.release.as_ref().map_or_else(
            || "id's source".to_owned(),
            |release| format!("{} {release}", engine.name),
        );
        match self.standing {
            Standing::Past => Some(format!(
                "{} {} is past {}'s limit of {most}, read at {read_at}: {}",
                self.used,
                self.name,
                engine.name,
                match past {
                    // The QuakeSpasm lineage's model warnings are `developer` ones, and
                    // Ironwail's also `map_checks` ones: no warning shows otherwise.
                    Past::Warned => format!(
                        "{} loads it, with a warning only under `developer` (or Ironwail's \
                         `map_checks`)",
                        engine.name
                    ),
                    Past::Refused | Past::Tools | Past::Undefined => {
                        past.consequence(engine.engine)
                    }
                }
            )),
            Standing::Near => Some(format!(
                "{} {} is {}% of {}'s limit of {most}, read at {read_at}",
                self.used,
                self.name,
                (self.share.unwrap_or(0.0) * PERCENT).floor(),
                engine.name
            )),
            Standing::Within | Standing::Unknown => None,
        }
    }
}

impl Ranked for ModelBudgetLine {
    type Limit = ModelLimit;

    fn standing(&self) -> Standing {
        self.standing
    }

    fn share(&self) -> Option<f64> {
        self.share
    }

    fn limit(&self) -> ModelLimit {
        self.limit
    }
}

impl ModelBudget {
    /// The budget of `mdl` for `engines` (BUDGET-4.1 to BUDGET-4.3).
    #[must_use]
    pub fn of(mdl: &Mdl<'_>, engines: &[Engine]) -> Self {
        let measured = Measured::of(mdl);
        let engines: Vec<EngineModelBudget> = engines
            .iter()
            .map(|&engine| {
                let mut lines: Vec<ModelBudgetLine> = ModelLimit::ALL
                    .iter()
                    .map(|&limit| ModelBudgetLine::of(engine, limit, measured.of_limit(limit)))
                    .collect();
                ModelBudgetLine::worst_first(&mut lines);
                EngineModelBudget {
                    engine,
                    name: engine.name().to_owned(),
                    release: engine.release().map(str::to_owned),
                    lines,
                }
            })
            .collect();
        let mut issues: Vec<String> = engines
            .iter()
            .flat_map(|engine| engine.lines.iter().filter_map(|line| line.issue(engine)))
            .collect();
        // BUDGET-4.5: a width no multiple of 4, for each engine that refuses it.
        let width = mdl.header.skinwidth;
        if width & SKIN_WIDTH_UNALIGNED != 0 {
            issues.extend(
                engines
                    .iter()
                    .filter(|engine| engine.engine.skin_width_check() == SkinWidthCheck::Refused)
                    .map(|engine| {
                        format!(
                            "a skin {width} wide is no multiple of 4: {} refuses the model \
                             (`Mod_LoadAliasModel: skinwidth not multiple of 4`)",
                            engine.name
                        )
                    }),
            );
        }
        Self { engines, issues }
    }
}

impl<L: Loader> Workbench<L> {
    /// The budget of the alias model at `path` for the project's target engine and id's
    /// (BUDGET-4.1); for id's alone with no target.
    ///
    /// # Errors
    ///
    /// [`ModelError::Read`] when the file cannot be read, [`ModelError::Model`] when it is no
    /// alias model.
    pub(crate) fn model_budget(&mut self, path: &Path) -> Result<ModelBudget, ModelError> {
        let bytes = qs_paths::read_regular_file(path).map_err(|error| ModelError::Read {
            path: path.to_path_buf(),
            error,
        })?;
        self.model_budget_of(&bytes, path)
    }

    /// The budget of the alias model `bytes`, the file at `path`, as [`Workbench::model_budget`]
    /// gives it; `model.import` gives it of the bytes it wrote (BUDGET-4.4).
    ///
    /// # Errors
    ///
    /// [`ModelError::Model`] when the bytes are no alias model.
    pub(crate) fn model_budget_of(
        &mut self,
        bytes: &[u8],
        path: &Path,
    ) -> Result<ModelBudget, ModelError> {
        // MDL-1.12: measured whatever id's own limits, which a line of its own judges.
        let mdl =
            Mdl::read_with(bytes, IdLimits::Unchecked).map_err(|error| ModelError::Model {
                path: path.to_path_buf(),
                error,
            })?;
        let target = self.engine().unwrap_or(Engine::Vanilla);
        let engines = if target == Engine::Vanilla {
            vec![target]
        } else {
            vec![target, Engine::Vanilla]
        };
        Ok(ModelBudget::of(&mdl, &engines))
    }
}

/// `model.budget`.
pub(crate) struct ModelBudgetCommand;

impl<C: HasWorkbench + 'static> Command<C> for ModelBudgetCommand {
    const ID: &'static str = MODEL_BUDGET;
    const ACCESS: Access = Access::Read;
    const SUMMARY: &'static str = "How much of the target engine's model limits an alias model \
        uses, and of id's. It covers its vertices, triangles, frames, skins and skin height. Each \
        has the engine's bound, what the engine does past it, the release the bound was read at, \
        the share and the standing. It gives an issue for each limit past or near its bound.";
    type Params = ModelBudgetParams;
    type Output = ModelBudget;
    type Error = ModelError;

    fn run(
        &self,
        context: &mut C,
        params: ModelBudgetParams,
    ) -> Result<Outcome<ModelBudget, C>, ModelError> {
        let budget = context.workbench().model_budget(&params.path)?;
        Ok(Outcome::outside_history(budget))
    }
}

#[cfg(test)]
mod tests;
