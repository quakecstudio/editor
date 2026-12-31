// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or panic is a failed test, and the sizes are small"
)]

use qc_engines::{ModelLimit, Past};
use qc_progs::Engine;
use qc_project::FsLoader;
use qs_mdl::mdl::{IdLimits, Mdl};

use super::{EngineModelBudget, ModelBudget, ModelBudgetLine};
use crate::map::budget::{LineBound, Standing};
use crate::models::ModelError;
use crate::{Config, Workbench};

/// An alias model to build: the ordinary case is three vertices, one triangle, one frame and
/// one 4 by 2 skin.
struct ModelSpec {
    vertices: usize,
    triangles: usize,
    frames: usize,
    /// The frames of one frame group after the single frames, none when 0.
    group: usize,
    skins: usize,
    skin_width: usize,
    skin_height: usize,
}

impl Default for ModelSpec {
    fn default() -> Self {
        Self {
            vertices: 3,
            triangles: 1,
            frames: 1,
            group: 0,
            skins: 1,
            skin_width: 4,
            skin_height: 2,
        }
    }
}

/// Appends `value` as a little-endian 32-bit integer.
fn int(out: &mut Vec<u8>, value: usize) {
    out.extend_from_slice(&i32::try_from(value).unwrap().to_le_bytes());
}

/// Appends `value` as a little-endian float.
fn float(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

impl ModelSpec {
    /// The `.mdl` file's bytes (MDL-1 to MDL-5).
    fn bytes(&self) -> Vec<u8> {
        let width = self.skin_width;
        let mut out = b"IDPO".to_vec();
        int(&mut out, 6);
        for value in [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 22.0] {
            float(&mut out, value);
        }
        let numframes = self.frames + usize::from(self.group > 0);
        for value in [
            self.skins,
            width,
            self.skin_height,
            self.vertices,
            self.triangles,
            numframes,
            0,
            0,
        ] {
            int(&mut out, value);
        }
        float(&mut out, 1.0);
        for _ in 0..self.skins {
            int(&mut out, 0);
            out.resize(out.len() + width * self.skin_height, 1);
        }
        for _ in 0..self.vertices {
            for value in [0, 0, 0] {
                int(&mut out, value);
            }
        }
        for t in 0..self.triangles {
            int(&mut out, 1);
            for corner in 0..3 {
                int(&mut out, (t + corner) % self.vertices);
            }
        }
        let frame = |out: &mut Vec<u8>| {
            out.extend_from_slice(&[0, 0, 0, 0, 1, 1, 1, 0]);
            let mut name = b"f".to_vec();
            name.resize(16, 0);
            out.extend_from_slice(&name);
            for _ in 0..self.vertices {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        };
        for _ in 0..self.frames {
            int(&mut out, 0);
            frame(&mut out);
        }
        if self.group > 0 {
            int(&mut out, 1);
            int(&mut out, self.group);
            out.extend_from_slice(&[0, 0, 0, 0, 1, 1, 1, 0]);
            for i in 0..self.group {
                float(&mut out, 0.1 * f32::from(u8::try_from(i + 1).unwrap()));
            }
            for _ in 0..self.group {
                frame(&mut out);
            }
        }
        out
    }

    /// Its budget for `engines`.
    fn budget(&self, engines: &[Engine]) -> ModelBudget {
        let bytes = self.bytes();
        ModelBudget::of(
            &Mdl::read_with(&bytes, IdLimits::Unchecked).unwrap(),
            engines,
        )
    }

    /// Its line of `limit` for `engine`.
    fn line(&self, engine: Engine, limit: ModelLimit) -> ModelBudgetLine {
        let budget = self.budget(&[engine]);
        budget.engines[0]
            .lines
            .iter()
            .find(|line| line.limit == limit)
            .cloned()
            .unwrap()
    }
}

/// The most and what is done past it of a line's bound.
fn bound(line: &ModelBudgetLine) -> (usize, Past) {
    let LineBound::At { most, past, .. } = line.bound else {
        panic!("no bound: {:?}", line.bound);
    };
    (most, past)
}

/// The line of `limit` among `engine`'s.
fn line_of(engine: &EngineModelBudget, limit: ModelLimit) -> ModelBudgetLine {
    engine
        .lines
        .iter()
        .find(|line| line.limit == limit)
        .cloned()
        .unwrap()
}

// spec BUDGET-4.2: a model uses its header's vertices, triangles, frames, skins and skin height,
// and a pose for each single frame and each frame of a frame group
#[test]
fn a_model_uses_its_counts_and_its_poses() {
    let spec = ModelSpec {
        vertices: 7,
        triangles: 5,
        frames: 2,
        group: 3,
        skins: 2,
        skin_height: 6,
        ..ModelSpec::default()
    };
    let used: Vec<(ModelLimit, usize)> = ModelLimit::ALL
        .iter()
        .map(|&limit| (limit, spec.line(Engine::Vanilla, limit).used))
        .collect();
    assert_eq!(
        used,
        [
            (ModelLimit::Vertices, 7),
            (ModelLimit::Triangles, 5),
            (ModelLimit::Frames, 3),
            (ModelLimit::Poses, 5),
            (ModelLimit::Skins, 2),
            (ModelLimit::SkinHeight, 6),
        ]
    );
}

/// A model using `n` of `limit`, the rest the ordinary case.
fn using(limit: ModelLimit, n: usize) -> ModelSpec {
    let base = ModelSpec::default();
    match limit {
        ModelLimit::Vertices => ModelSpec {
            vertices: n,
            ..base
        },
        ModelLimit::Triangles => ModelSpec {
            triangles: n,
            ..base
        },
        ModelLimit::Frames | ModelLimit::Poses => ModelSpec { frames: n, ..base },
        ModelLimit::Skins => ModelSpec { skins: n, ..base },
        ModelLimit::SkinHeight => ModelSpec {
            skin_height: n,
            ..base
        },
    }
}

// spec BUDGET-4.1: each of id's model limits, one below its bound and at it, stands near, and
// one above it past; a small use stands within
// spec ENGT-5.11: id's are 1024 vertices and 32 skins, refused, 2048 triangles and 256 poses,
// undefined, and 480 texels of skin height, refused
#[test]
fn each_of_ids_model_limits_at_below_and_above() {
    for (limit, most, past) in [
        (ModelLimit::Vertices, 1024, Past::Refused),
        (ModelLimit::Triangles, 2048, Past::Undefined),
        (ModelLimit::Poses, 256, Past::Undefined),
        (ModelLimit::Skins, 32, Past::Refused),
        (ModelLimit::SkinHeight, 480, Past::Refused),
    ] {
        for (used, standing) in [
            (most - 1, Standing::Near),
            (most, Standing::Near),
            (most + 1, Standing::Past),
        ] {
            let line = using(limit, used).line(Engine::Vanilla, limit);
            assert_eq!(bound(&line), (most, past), "{limit:?}");
            assert_eq!((line.used, line.standing), (used, standing), "{limit:?}");
        }
        let small = using(limit, 1).line(Engine::Vanilla, limit);
        assert_eq!(small.standing, Standing::Within, "{limit:?}");
    }
}

// spec BUDGET-4.1: the target engine's bound, at, below and above, as id's are
// spec ENGT-5.13: QuakeSpasm takes 1024 poses, refusing more
#[test]
fn the_target_engines_bound_at_below_and_above() {
    for (used, standing) in [
        (1023, Standing::Near),
        (1024, Standing::Near),
        (1025, Standing::Past),
    ] {
        let line = using(ModelLimit::Poses, used).line(Engine::QuakeSpasm, ModelLimit::Poses);
        assert_eq!(bound(&line), (1024, Past::Refused));
        assert_eq!(line.standing, standing, "{used}");
    }
}

// spec BUDGET-4.1: a model of 2200 vertices is within QuakeSpasm's bound at the pinned commit,
// 2400, and past id's, and the line names the release the bound was read at
// spec ENGT-1.6: QuakeSpasm's limits were read at 0.97.0, two commits before its tag
// spec BUDGET-4.3: the target engine's issues come first, each naming the release
#[test]
fn a_model_of_2200_vertices_is_within_quakespasm_and_past_id() {
    let budget = ModelSpec {
        vertices: 2200,
        ..ModelSpec::default()
    }
    .budget(&[Engine::QuakeSpasm, Engine::Vanilla]);
    let [quakespasm, id] = budget.engines.as_slice() else {
        panic!("two engines");
    };
    assert_eq!(
        quakespasm.release.as_deref(),
        Some("0.97.0, two commits before its tag")
    );
    assert_eq!(id.release, None);
    let within = line_of(quakespasm, ModelLimit::Vertices);
    assert_eq!(bound(&within), (2400, Past::Refused));
    assert_ne!(within.standing, Standing::Past);
    assert_eq!(line_of(id, ModelLimit::Vertices).standing, Standing::Past);
    let id_name = Engine::Vanilla.name();
    assert_eq!(
        budget.issues,
        [
            "2200 vertices is 91% of QuakeSpasm's limit of 2400, read at QuakeSpasm 0.97.0, two \
             commits before its tag"
                .to_owned(),
            format!(
                "2200 vertices is past {id_name}'s limit of 1024, read at id's source: {id_name} \
                 refuses it"
            ),
        ]
    );
}

// spec BUDGET-4.3: an issue past a bound says what the engine does: refused, warned or undefined
#[test]
fn an_issue_says_what_the_engine_does_past_the_bound() {
    let issues = |spec: ModelSpec, engine| spec.budget(&[engine]).issues;
    let warned = issues(
        ModelSpec {
            vertices: 2100,
            ..ModelSpec::default()
        },
        Engine::Ironwail,
    );
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].ends_with(
            "Ironwail loads it, with a warning only under `developer` (or Ironwail's `map_checks`)"
        ),
        "{warned:?}"
    );
    assert!(
        warned[0].contains("Ironwail v0.8.2 and six commits after it"),
        "{warned:?}"
    );
    let undefined = issues(using(ModelLimit::Triangles, 2049), Engine::Vanilla);
    assert!(
        undefined[0].ends_with("which is undefined"),
        "{undefined:?}"
    );
    let refused = issues(using(ModelLimit::Skins, 33), Engine::Vanilla);
    assert!(refused[0].ends_with("refuses it"), "{refused:?}");
    assert!(issues(ModelSpec::default(), Engine::Vanilla).is_empty());
}

// spec BUDGET-4.1: an engine whose source sets no bound stands within, and KEX's is unknown
#[test]
fn no_bound_is_within_and_kexs_is_unknown() {
    let fte = ModelSpec::default().line(Engine::Fteqw, ModelLimit::Vertices);
    assert_eq!(
        (fte.bound, fte.standing),
        (LineBound::Unlimited, Standing::Within)
    );
    let kex = ModelSpec::default().line(Engine::Kex, ModelLimit::Vertices);
    assert_eq!(
        (kex.bound, kex.standing),
        (LineBound::Unknown, Standing::Unknown)
    );
}

// spec BUDGET-4.1: the lines are worst first, then the largest share, the limits' order among
// equals
#[test]
fn the_lines_are_worst_first() {
    let budget = ModelSpec {
        skins: 40,
        frames: 250,
        ..ModelSpec::default()
    }
    .budget(&[Engine::Vanilla]);
    let order: Vec<ModelLimit> = budget.engines[0]
        .lines
        .iter()
        .map(|line| line.limit)
        .collect();
    assert_eq!(order[..2], [ModelLimit::Skins, ModelLimit::Poses]);
    // id sets no bound on frames: within with no share, after every line with one.
    assert_eq!(order.last(), Some(&ModelLimit::Frames));
}

// spec BUDGET-4.2: DarkPlaces is held to the header's frames, a group counting once, and the
// QuakeSpasm lineage to the poses
#[test]
fn frames_and_poses_are_each_engines_own() {
    let grouped = ModelSpec {
        frames: 1,
        group: 4,
        ..ModelSpec::default()
    };
    let dp = grouped.line(Engine::DarkPlaces, ModelLimit::Frames);
    assert_eq!((dp.used, bound(&dp)), (2, (65535, Past::Refused)));
    let dp_poses = grouped.line(Engine::DarkPlaces, ModelLimit::Poses);
    assert_eq!((dp_poses.used, dp_poses.bound), (5, LineBound::Unlimited));
    let qs = grouped.line(Engine::QuakeSpasm, ModelLimit::Poses);
    assert_eq!((qs.used, bound(&qs)), (5, (1024, Past::Refused)));
}

// spec BUDGET-4.1: through the workbench, a file that cannot be read or is no alias model is an
// error; with no project the budget is id's alone
#[test]
fn the_workbench_reads_the_model_or_says_why_not() {
    let dir = std::env::temp_dir().join(format!("qs-model-budget-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut workbench = Workbench::new(FsLoader, Config::default());
    let missing = workbench.model_budget(&dir.join("none.mdl"));
    assert!(
        matches!(missing, Err(ModelError::Read { .. })),
        "{missing:?}"
    );
    std::fs::write(dir.join("bad.mdl"), b"not a model").unwrap();
    let bad = workbench.model_budget(&dir.join("bad.mdl"));
    assert!(matches!(bad, Err(ModelError::Model { .. })), "{bad:?}");
    std::fs::write(dir.join("ok.mdl"), ModelSpec::default().bytes()).unwrap();
    let budget = workbench.model_budget(&dir.join("ok.mdl")).unwrap();
    assert_eq!(budget.engines.len(), 1);
    assert_eq!(budget.engines[0].engine, Engine::Vanilla);
}

// spec BUDGET-4.5, MDL-1.12: a skin width no multiple of 4 is measured, and is an issue for
// each engine that refuses it, id's and QuakeWorld's, and for no other; a width that is one is
// no issue
#[test]
fn a_skin_width_no_multiple_of_4_is_refused_by_ids_clients() {
    let unaligned = |width: usize| -> Vec<String> {
        let spec = ModelSpec {
            skin_width: width,
            ..ModelSpec::default()
        };
        spec.budget(&[Engine::QuakeSpasm, Engine::Vanilla])
            .issues
            .into_iter()
            .filter(|issue| issue.contains("no multiple of 4"))
            .collect()
    };
    let found = unaligned(6);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(Engine::Vanilla.name()), "{found:?}");
    assert!(found[0].starts_with("a skin 6 wide"), "{found:?}");
    for width in [4, 8, 60] {
        assert_eq!(unaligned(width), Vec::<String>::new(), "{width}");
    }
    let quakespasm = ModelSpec {
        skin_width: 6,
        ..ModelSpec::default()
    }
    .budget(&[Engine::QuakeSpasm]);
    assert!(
        !quakespasm
            .issues
            .iter()
            .any(|issue| issue.contains("no multiple of 4")),
        "{quakespasm:?}"
    );
    let quakeworld = ModelSpec {
        skin_width: 6,
        ..ModelSpec::default()
    }
    .budget(&[Engine::QuakeWorld]);
    assert!(
        quakeworld.issues.iter().any(
            |issue| issue.contains(&format!("{} refuses the model", Engine::QuakeWorld.name()))
        ),
        "{quakeworld:?}"
    );
}
