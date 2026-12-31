// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test"
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use qc_engines::{Bound, Bsp2, MapFormat, MapLimit, Measure, Past};
use qc_progs::Engine;
use qc_project::FsLoader;
use qs_bsp::LumpId;
use qs_bsp::write::BspCounts;
use qs_commands::{Registry, Session};
use qs_map_edit::testing::level_bsp;
use qs_map_edit::{MAP_ISSUES, MAP_OPEN, MAP_SET_KEY, MapIssues, Written};
use serde_json::{Value, json};

use super::{
    BUDGET_NEAR_SHARE, BudgetLine, EngineBudget, LineBound, LumpSource, MAP_BUDGET,
    MAP_BUDGET_FOUND, MapBudget, Measured, Ranked, SpawnUse, Spawned, Standing, Styles, Unmeasured,
    Used, room,
};
use crate::map::compile::MAP_COMPILE;
use crate::map::compile::tests::Context;
use crate::preview::{Preview, PreviewConfig};
use crate::tools::CHOOSE_MODULE;
use crate::vm_run::tests::system_defs;
use crate::{Config, OPEN_PROJECT, Workbench, register, register_preview};
use qs_sim::Skill;

/// A program whose `info_thing` takes an edict and precaches a model and a sound, and whose
/// world sets light styles 0 and 5.
const CODE: &str = r#"
string(string s) precache_model = #20;
string(string s) precache_sound = #19;
void(float style, string value) lightstyle = #35;
void() worldspawn = { precache_model("progs/player.mdl"); lightstyle(0, "m"); lightstyle(5, "a"); };
void() info_thing = { precache_model("progs/thing.mdl"); precache_sound("thing.wav"); };
void() info_other = { precache_sound("other.wav"); };
.float style;
void() info_style = { lightstyle(self.style, "m"); };
"#;

/// The world's entity, a sealed box with a player start inside.
const WORLD: &str = "{\n\"classname\" \"worldspawn\"\n\
    {\n( -64 -64 -16 ) ( -64 -63 -16 ) ( -64 -64 -15 ) wall 0 0 0 1 1\n\
    ( 64 64 16 ) ( 64 64 17 ) ( 64 65 16 ) wall 0 0 0 1 1\n\
    ( -64 -64 -16 ) ( -64 -64 -15 ) ( -63 -64 -16 ) wall 0 0 0 1 1\n\
    ( 64 64 16 ) ( 65 64 16 ) ( 64 64 17 ) wall 0 0 0 1 1\n\
    ( -64 -64 -16 ) ( -63 -64 -16 ) ( -64 -63 -16 ) wall 0 0 0 1 1\n\
    ( 64 64 16 ) ( 64 65 16 ) ( 65 64 16 ) wall 0 0 0 1 1\n}\n}\n";

/// A project file of `target`.
fn manifest(target: &str) -> String {
    format!(
        "[project]\ndialect = \"vanilla\"\ntarget = \"{target}\"\n\n\
         [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n"
    )
}

/// What a test project holds.
struct ProjectSpec<'a> {
    name: &'a str,
    /// The target, `None` for no project file (id's engine).
    target: Option<&'a str>,
    /// The entities after the world.
    entities: String,
    /// Whether a project is opened.
    project: Opened,
}

/// Whether a test opens the project.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Project,
    MapOnly,
}

impl Default for ProjectSpec<'_> {
    fn default() -> Self {
        Self {
            name: "budget",
            target: Some("quakespasm"),
            entities: entity("info_thing", ""),
            project: Opened::Project,
        }
    }
}

fn entity(classname: &str, extra: &str) -> String {
    format!("{{\n\"classname\" \"{classname}\"\n\"origin\" \"0 0 0\"\n{extra}}}\n")
}

/// `count` entities of `classname`.
fn entities(classname: &str, count: usize) -> String {
    let mut text = String::new();
    for _ in 0..count {
        _ = write!(text, "{}", entity(classname, ""));
    }
    text
}

/// A session with the project of `spec` and its map open.
fn open_session(spec: &ProjectSpec<'_>) -> (Session<Context>, PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("qs-wb-budget-{}-{}", spec.name, std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::write(dir.join("defs.qc"), system_defs()).unwrap();
    std::fs::write(dir.join("world.qc"), CODE).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\ndefs.qc\nworld.qc\n").unwrap();
    if let Some(target) = spec.target {
        std::fs::write(dir.join("quakec.toml"), manifest(target)).unwrap();
    }
    let map = dir.join("maps/test.map");
    std::fs::write(&map, format!("{WORLD}{}", spec.entities)).unwrap();
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let context = Context::new(
        Workbench::new(FsLoader, Config::default()),
        Preview::new(PreviewConfig {
            host: None,
            app: Path::new("/nowhere/app").to_path_buf(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    );
    let mut session = Session::new(context, registry);
    if spec.project == Opened::Project {
        session
            .execute(OPEN_PROJECT, json!({ "path": dir }))
            .unwrap();
    }
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    (session, dir)
}

fn budget(session: &mut Session<Context>) -> MapBudget {
    let found: Option<MapBudget> =
        serde_json::from_value(session.execute(MAP_BUDGET, json!({})).unwrap()).unwrap();
    found.unwrap()
}

fn line(budget: &EngineBudget, limit: MapLimit) -> &BudgetLine {
    budget
        .lines
        .iter()
        .find(|line| line.limit == limit)
        .unwrap()
}

fn count(line: &BudgetLine) -> usize {
    match line.used {
        Used::Count { count, .. } => count,
        Used::AtLeast { .. } => panic!("{:?} ran out of room", line.limit),
        Used::NotMeasured { ref why } => panic!("{:?} not measured: {why}", line.limit),
    }
}

fn issue_messages(session: &mut Session<Context>) -> Vec<String> {
    let found: MapIssues =
        serde_json::from_value(session.execute(MAP_ISSUES, json!({})).unwrap()).unwrap();
    found
        .issues
        .into_iter()
        .map(|issue| issue.message)
        .collect()
}

/// What a map measures as: every lump and spawn count `count`, in `format`.
fn measured(count: usize, format: MapFormat) -> Measured {
    let lumps = BspCounts {
        models: count,
        entities: count,
        entity_text: count,
        planes: count,
        nodes: count,
        clipnodes: count,
        leafs: count,
        visleafs: count,
        vertexes: count,
        faces: count,
        marksurfaces: count,
        texinfo: count,
        edges: count,
        surfedges: count,
        textures: count,
        lighting: count,
        visibility: count,
        face_extent: count,
        fitz_face_extent: count,
    };
    let at = Some(SpawnUse::Counted(count, Skill::Easy));
    Measured {
        lumps: Ok((lumps, LumpSource::Bsp)),
        format,
        spawned: Ok(Spawned {
            edicts: at,
            models: at,
            sounds: at,
            styles: Styles {
                set: at,
                highest: at,
            },
            ran_out: None,
        }),
    }
}

// spec BUDGET-1.1: map.budget is in the registry, reads nothing it changes, needs an open map
// and refuses a parameter
#[test]
fn the_command_needs_a_map() {
    let (mut session, _dir) = open_session(&ProjectSpec::default());
    assert!(session.execute(MAP_BUDGET, json!({ "skill": 1 })).is_err());
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut bare = Session::new(Workbench::new(FsLoader, Config::default()), registry);
    let error = bare.execute(MAP_BUDGET, json!({})).unwrap_err();
    assert!(error.to_string().contains("map"), "{error}");
}

// spec BUDGET-1.2: the target's budget, then id's; with no project id's alone, and the spawn
// counts not measured (BUDGET-2.5)
#[test]
fn the_target_then_ids() {
    let (mut session, _dir) = open_session(&ProjectSpec::default());
    let found = budget(&mut session);
    let names: Vec<Engine> = found.engines.iter().map(|e| e.engine).collect();
    assert_eq!(names, [Engine::QuakeSpasm, Engine::Vanilla]);
    assert_eq!(found.engines[0].bsp2, Bsp2::Reads);
    assert_eq!(found.engines[1].bsp2, Bsp2::DoesNotRead);
    assert_eq!(found.engines[0].lines.len(), MapLimit::ALL.len());
    let (mut alone, _dir) = open_session(&ProjectSpec {
        name: "alone",
        project: Opened::MapOnly,
        ..ProjectSpec::default()
    });
    let found = budget(&mut alone);
    assert_eq!(found.engines.len(), 1);
    assert_eq!(found.engines[0].engine, Engine::Vanilla);
    let edicts = line(&found.engines[0], MapLimit::Edicts);
    assert!(matches!(edicts.used, Used::NotMeasured { .. }));
    assert_eq!(edicts.standing, Standing::Unknown);
    // A target of id's engine answers once.
    let (mut quake, _dir) = open_session(&ProjectSpec {
        name: "quake",
        target: Some("quake"),
        ..ProjectSpec::default()
    });
    assert_eq!(budget(&mut quake).engines.len(), 1);
}

// spec BUDGET-2.1, BUDGET-2.2: before a compile the lumps are not measured and there is no
// format; after one they are the report's, but for lighting and visibility, and the format is
// the compile's
#[test]
fn the_lumps_come_from_the_compile() {
    let (mut session, _dir) = open_session(&ProjectSpec::default());
    let before = budget(&mut session);
    assert_eq!(before.format, None);
    let clipnodes = line(&before.engines[0], MapLimit::Clipnodes);
    assert!(matches!(&clipnodes.used, Used::NotMeasured { why } if why.contains("compiled")));
    session.execute(MAP_COMPILE, json!({})).unwrap();
    let after = budget(&mut session);
    assert_eq!(after.format, Some(Written::Bsp29));
    for engine in &after.engines {
        assert!(count(line(engine, MapLimit::Faces)) > 0);
        assert_eq!(count(line(engine, MapLimit::Models)), 1);
        assert!(count(line(engine, MapLimit::FaceExtent)) > 0);
        let lit = line(engine, MapLimit::Lighting);
        assert!(matches!(&lit.used, Used::NotMeasured { why } if why.contains("lights")));
    }
}

// spec BUDGET-2.3: the spawn counts edicts, precaches after entry 0 and light styles set, the
// most of the skills with the first skill that has it
#[test]
fn the_spawn_counts() {
    // One info_thing is not on easy (256): easy has one edict and one model fewer.
    let text = format!(
        "{}{}{}",
        entity("info_thing", "\"spawnflags\" \"256\"\n"),
        entity("info_thing", ""),
        entity("info_other", "")
    );
    let (mut session, _dir) = open_session(&ProjectSpec {
        name: "skills",
        entities: text,
        ..ProjectSpec::default()
    });
    let found = budget(&mut session);
    let target = &found.engines[0];
    let edicts = line(target, MapLimit::Edicts);
    // The world, one client slot and three entities.
    assert_eq!(
        edicts.used,
        Used::Count {
            count: 5,
            skill: Some(Skill::Normal)
        }
    );
    // The world model, player.mdl and thing.mdl.
    assert_eq!(count(line(target, MapLimit::ModelPrecaches)), 3);
    assert_eq!(count(line(target, MapLimit::SoundPrecaches)), 2);
    assert_eq!(
        line(target, MapLimit::SoundPrecaches).used,
        Used::Count {
            count: 2,
            skill: Some(Skill::Easy)
        }
    );
    // Styles 0 and 5 set: two styles.
    assert_eq!(count(line(target, MapLimit::LightStyles)), 2);
}

// spec BUDGET-2.4: a map of 601 edicts is spawned and counted: past id's 600 and inside
// QuakeSpasm's 8192, and id's past joins map.issues only for an id target
#[test]
fn six_hundred_and_one_edicts() {
    // The world and one client slot take edicts 0 and 1.
    let (mut session, _dir) = open_session(&ProjectSpec {
        name: "601",
        entities: entities("info_thing", 599),
        ..ProjectSpec::default()
    });
    let found = budget(&mut session);
    let quakespasm = line(&found.engines[0], MapLimit::Edicts);
    let vanilla = line(&found.engines[1], MapLimit::Edicts);
    assert_eq!(count(quakespasm), 601);
    assert_eq!(quakespasm.standing, Standing::Within);
    assert_eq!(vanilla.standing, Standing::Past);
    assert!(matches!(
        vanilla.bound,
        LineBound::At {
            most: 600,
            past: Past::Refused,
            ..
        }
    ));
    // The worst comes first.
    assert_eq!(found.engines[1].lines[0].limit, MapLimit::Edicts);
    let (mut id, _dir) = open_session(&ProjectSpec {
        name: "601-id",
        target: Some("quake"),
        entities: entities("info_thing", 599),
        ..ProjectSpec::default()
    });
    budget(&mut id);
    let messages = issue_messages(&mut id);
    assert!(
        messages
            .iter()
            .any(|m| m == "601 edicts is past Vanilla's limit of 600: Vanilla refuses it"),
        "{messages:?}"
    );
}

// spec BUDGET-2.4: the spawn's room is one past the largest bound of the engines answered for,
// id's when none has one
#[test]
fn the_spawn_has_room() {
    let roomy = room(&[Engine::QuakeSpasm, Engine::Vanilla]);
    assert_eq!(roomy.edicts.get(), 8193);
    let precaches = roomy.precaches.unwrap();
    assert_eq!((precaches.models, precaches.sounds), (4097, 2049));
    let kex = room(&[Engine::Kex, Engine::Vanilla]);
    assert_eq!(kex.edicts.get(), 601);
    assert_eq!(kex.precaches.unwrap().models, 257);
}

// spec BUDGET-2.5: a program that does not build leaves the spawn counts not measured
#[test]
fn a_program_that_does_not_build() {
    let (mut session, dir) = open_session(&ProjectSpec {
        name: "broken",
        ..ProjectSpec::default()
    });
    std::fs::write(dir.join("world.qc"), "void() worldspawn = {").unwrap();
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("maps/test.map") }))
        .unwrap();
    let found = budget(&mut session);
    let edicts = line(&found.engines[0], MapLimit::Edicts);
    assert!(
        matches!(edicts.used, Used::NotMeasured { .. }),
        "{edicts:?}"
    );
}

// spec ENGT-5.7, BUDGET-1.3, BUDGET-3.1: for every engine and every limit with a bound, a map at
// the bound
// is not past it and one above it is, and the issue names the limit and the engine
#[test]
fn each_limit_at_and_above_its_bound() {
    for engine in Engine::ALL {
        for limit in MapLimit::ALL {
            let Bound::At(fact) = Bound::of(engine, limit, MapFormat::Bsp29) else {
                continue;
            };
            let at = (measured(fact.most, MapFormat::Bsp29)).engine_budget(engine);
            let at_line = line(&at, limit);
            assert_ne!(at_line.standing, Standing::Past, "{engine:?} {limit:?}");
            assert_eq!(at_line.standing, Standing::Near, "{engine:?} {limit:?}");
            let above = (measured(fact.most + 1, MapFormat::Bsp29)).engine_budget(engine);
            assert_eq!(
                line(&above, limit).standing,
                Standing::Past,
                "{engine:?} {limit:?}"
            );
            let said = above.issues(None);
            let wanted = format!(
                "{} {} is past {}'s limit of {}",
                fact.most + 1,
                limit.name(),
                engine.name(),
                fact.most
            );
            assert!(
                said.iter().any(|m| m.starts_with(&wanted)),
                "{wanted}: {said:?}"
            );
        }
    }
}

// spec BUDGET-1.3: the share and standing: near from BUDGET_NEAR_SHARE, within below, within
// with no share where the engine sets no bound, unknown for KEX
#[test]
fn shares_and_standings() {
    let near = (measured(540, MapFormat::Bsp29)).engine_budget(Engine::Vanilla);
    let edicts = line(&near, MapLimit::Edicts);
    assert_eq!(edicts.share, Some(0.9));
    assert!(edicts.share.unwrap() >= BUDGET_NEAR_SHARE);
    assert_eq!(edicts.standing, Standing::Near);
    let within = (measured(539, MapFormat::Bsp29)).engine_budget(Engine::Vanilla);
    assert_eq!(line(&within, MapLimit::Edicts).standing, Standing::Within);
    let unlimited = (measured(70000, MapFormat::Bsp29)).engine_budget(Engine::DarkPlaces);
    let clipnodes = line(&unlimited, MapLimit::Clipnodes);
    assert_eq!(
        (clipnodes.share, clipnodes.standing),
        (None, Standing::Within)
    );
    let kex = (measured(1, MapFormat::Bsp29)).engine_budget(Engine::Kex);
    assert!(kex.lines.iter().all(|l| l.standing == Standing::Unknown));
    assert!(kex.lines.iter().all(|l| l.bound == LineBound::Unknown));
    // Near is an issue too.
    let said = near.issues(None);
    assert!(
        said.contains(&"540 edicts is 90% of Vanilla's limit of 600".to_owned()),
        "{said:?}"
    );
}

// spec BUDGET-1.4: past first, then near, within and unknown, each by share, largest first
#[test]
fn the_worst_comes_first() {
    let mut measured = measured(100, MapFormat::Bsp29);
    if let Ok((lumps, _)) = &mut measured.lumps {
        lumps.clipnodes = 32700;
        lumps.faces = 70000;
        lumps.entities = 1000;
    }
    measured.spawned = Err(Unmeasured::Spawn("no project".to_owned()));
    let budget = measured.engine_budget(Engine::Vanilla);
    let order: Vec<MapLimit> = budget.lines.iter().take(3).map(|l| l.limit).collect();
    assert_eq!(
        order,
        [MapLimit::Faces, MapLimit::Clipnodes, MapLimit::Entities]
    );
    let standings: Vec<Standing> = budget.lines.iter().map(|l| l.standing).collect();
    let mut sorted = standings.clone();
    sorted.sort();
    assert_eq!(standings, sorted);
    assert_eq!(budget.lines.last().unwrap().standing, Standing::Unknown);
    let mut lines = budget.lines.clone();
    lines.reverse();
    BudgetLine::worst_first(&mut lines);
    assert_eq!(lines, budget.lines);
}

// spec BUDGET-3.2: a map past 32767 clipnodes, compiled as BSP2, is offered BSP2 for an engine
// that reads it, and is an error naming the lump for one that does not
#[test]
fn past_bsp29_is_offered_bsp2() {
    let mut measured = measured(10, MapFormat::Bsp2);
    if let Ok((lumps, _)) = &mut measured.lumps {
        lumps.clipnodes = 40000;
    }
    let written = Written::Bsp2 {
        lump: Some(LumpId::Clipnodes),
    };
    let quakespasm = measured.engine_budget(Engine::QuakeSpasm);
    // QuakeSpasm's 32767 is BSP29's loader's: a BSP2 map is within.
    assert_eq!(
        line(&quakespasm, MapLimit::Clipnodes).standing,
        Standing::Within
    );
    let said = quakespasm.issues(Some(&written));
    assert_eq!(
        said,
        [
            "the clipnodes are too many for BSP29, so the map is compiled as BSP2, which \
          QuakeSpasm reads"
        ]
    );
    let vanilla = measured.engine_budget(Engine::Vanilla);
    let said = vanilla.issues(Some(&written));
    assert!(
        said.contains(
            &"40000 clipnodes is past Vanilla's limit of 32767: id's compiler cannot write it"
                .to_owned()
        )
    );
    assert!(
        said.contains(
            &"the clipnodes are too many for BSP29, so the map is compiled as BSP2, which Vanilla \
          does not read: it will not load"
                .to_owned()
        )
    );
    let kex = measured.engine_budget(Engine::Kex);
    let said = kex.issues(Some(&written));
    assert_eq!(
        said,
        [
            "the clipnodes are too many for BSP29, so the map is compiled as BSP2, and whether \
          KEX reads BSP2 is not known"
        ]
    );
    // A BSP opened as BSP2 names no lump.
    let opened = Written::Bsp2 { lump: None };
    assert_eq!(
        quakespasm.issues(Some(&opened)),
        ["the map is BSP2, which QuakeSpasm reads"]
    );
}

// spec ENGT-5.5, BUDGET-3.1: each past says what the engine does
#[test]
fn what_each_past_says() {
    let measured = measured(1_000_000, MapFormat::Bsp29);
    let said = measured.engine_budget(Engine::QuakeSpasm).issues(None);
    for end in [
        "QuakeSpasm refuses it",
        "QuakeSpasm loads it with a warning",
    ] {
        assert!(said.iter().any(|m| m.ends_with(end)), "{end}: {said:?}");
    }
    let said = measured.engine_budget(Engine::Vanilla).issues(None);
    for end in [
        "id's compiler cannot write it",
        "Vanilla writes past its array, which is undefined",
    ] {
        assert!(said.iter().any(|m| m.ends_with(end)), "{end}: {said:?}");
    }
}

// spec BUDGET-3.3: the issues join map.issues until the map changes
#[test]
fn the_issues_are_kept_while_the_map_is_the_same() {
    let (mut session, _dir) = open_session(&ProjectSpec {
        name: "kept",
        target: Some("quake"),
        entities: entities("info_thing", 545),
        ..ProjectSpec::default()
    });
    budget(&mut session);
    let near = |messages: &[String]| messages.iter().any(|m| m.contains("edicts is 91%"));
    assert!(
        near(&issue_messages(&mut session)),
        "{:?}",
        issue_messages(&mut session)
    );
    session
        .execute(
            MAP_SET_KEY,
            json!({ "entity": 1, "key": "origin", "value": "8 0 0" }),
        )
        .unwrap();
    assert!(!near(&issue_messages(&mut session)));
}

// spec ENGT-5.4: the spawn limits are the four of a spawn
#[test]
fn the_spawn_limits_are_measured_in_a_spawn() {
    let at = measured(3, MapFormat::Bsp29);
    for limit in MapLimit::ALL {
        let used = at.used(limit, Engine::QuakeSpasm);
        let skill = match used {
            Used::Count { skill, .. } => skill,
            Used::AtLeast { skill, .. } => Some(skill),
            Used::NotMeasured { .. } => None,
        };
        assert_eq!(
            skill.is_some(),
            limit.measured_by() == Measure::Spawn,
            "{limit:?}"
        );
    }
}

// spec BUDGET-2.4: a spawn that runs out of the room is past every bound: a map of 700
// edicts' worth with an id target is at least 602 edicts, past id's 600
#[test]
fn a_spawn_out_of_room_is_past() {
    let (mut session, _dir) = open_session(&ProjectSpec {
        name: "out-of-room",
        target: Some("quake"),
        entities: entities("info_thing", 700),
        ..ProjectSpec::default()
    });
    let found = budget(&mut session);
    let edicts = line(&found.engines[0], MapLimit::Edicts);
    assert!(
        matches!(edicts.used, Used::AtLeast { count: 602, .. }),
        "{edicts:?}"
    );
    assert_eq!(edicts.standing, Standing::Past);
    // The other limits of a skill that ran out are not counted on it; no skill counted them.
    let models = line(&found.engines[0], MapLimit::ModelPrecaches);
    assert!(
        matches!(&models.used, Used::NotMeasured { why } if why.contains("edicts")),
        "{models:?}"
    );
    let messages = issue_messages(&mut session);
    assert!(
        messages.contains(
            &"at least 602 edicts is past Vanilla's limit of 600: Vanilla refuses it".to_owned()
        ),
        "{messages:?}"
    );
}

// spec LIMIT-6.4, BUDGET-2.3, BUDGET-2.4: a light style past id's 64 is counted for an engine
// that has more, and past the room is past every bound
#[test]
fn light_styles_past_ids() {
    let style = entity("info_style", "\"style\" \"100\"\n");
    let (mut dp, _dir) = open_session(&ProjectSpec {
        name: "styles-dp",
        target: Some("dp"),
        entities: style.clone(),
        ..ProjectSpec::default()
    });
    let found = budget(&mut dp);
    let darkplaces = line(&found.engines[0], MapLimit::LightStyles);
    // Styles 0, 5 and 100 set, within DarkPlaces' 256.
    assert_eq!(count(darkplaces), 3);
    assert_eq!(darkplaces.standing, Standing::Within);
    // Id's 64 is passed by style 100: one more than the highest is counted.
    let vanilla = line(&found.engines[1], MapLimit::LightStyles);
    assert_eq!(count(vanilla), 101);
    assert_eq!(vanilla.standing, Standing::Past);
    let (mut qs, _dir) = open_session(&ProjectSpec {
        name: "styles-qs",
        target: Some("quakespasm"),
        entities: style,
        ..ProjectSpec::default()
    });
    let found = budget(&mut qs);
    let quakespasm = line(&found.engines[0], MapLimit::LightStyles);
    assert!(
        matches!(quakespasm.used, Used::AtLeast { count: 66, .. }),
        "{quakespasm:?}"
    );
    assert_eq!(quakespasm.standing, Standing::Past);
}

// spec BUDGET-3.3: a budget is of the target too: changing the target drops its issues
#[test]
fn a_new_target_drops_the_issues() {
    let (mut session, dir) = open_session(&ProjectSpec {
        name: "retarget",
        target: Some("quake"),
        entities: entities("info_thing", 545),
        ..ProjectSpec::default()
    });
    budget(&mut session);
    let near = |messages: &[String]| messages.iter().any(|m| m.contains("edicts is 91%"));
    assert!(near(&issue_messages(&mut session)));
    std::fs::write(dir.join("quakec.toml"), manifest("quakespasm")).unwrap();
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("maps/test.map") }))
        .unwrap();
    assert!(!near(&issue_messages(&mut session)));
    let found: Option<MapBudget> =
        serde_json::from_value(session.execute(MAP_BUDGET_FOUND, json!({})).unwrap()).unwrap();
    assert!(found.is_none(), "a budget of another target is not found");
}

// spec BUDGET-1.2, BUDGET-2.3, BUDGET-3.3, FIRE-5.3: the budget is the played module's, its spawn
// and its engine; choosing another module drops the budget and the issues of the one before
#[test]
fn the_budget_is_the_played_modules() {
    let (mut session, dir) = open_session(&ProjectSpec {
        name: "played",
        ..ProjectSpec::default()
    });
    let module = |name: &str, target: &str| {
        format!(
            "[[module]]\nname = \"{name}\"\nkind = \"ssqc\"\ntarget = \"{target}\"\n\
             src = \"{name}/progs.src\"\noutput = \"build/{name}/progs.dat\"\n"
        )
    };
    let more = CODE.replace(
        "void() info_thing = {",
        "entity() spawn = #14;\nvoid() info_thing = { spawn();",
    );
    for (name, code) in [("base", CODE), ("hard", more.as_str())] {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        std::fs::write(dir.join(name).join("world.qc"), code).unwrap();
        std::fs::write(
            dir.join(name).join("progs.src"),
            "progs.dat\n../defs.qc\nworld.qc\n",
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("quakec.toml"),
        format!(
            "[project]\ndialect = \"vanilla\"\n\n{}{}",
            module("base", "vkquake"),
            module("hard", "quake")
        ),
    )
    .unwrap();
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("maps/test.map") }))
        .unwrap();
    let measured = |found: &MapBudget| {
        let engines: Vec<Engine> = found.engines.iter().map(|budget| budget.engine).collect();
        (engines, count(line(&found.engines[0], MapLimit::Edicts)))
    };
    let (engines, base) = measured(&budget(&mut session));
    assert_eq!(engines, [Engine::VkQuake, Engine::Vanilla]);
    session
        .execute(CHOOSE_MODULE, json!({ "module": "hard" }))
        .unwrap();
    let found: Option<MapBudget> =
        serde_json::from_value(session.execute(MAP_BUDGET_FOUND, json!({})).unwrap()).unwrap();
    assert!(found.is_none(), "a budget of another module is not found");
    let (engines, hard) = measured(&budget(&mut session));
    assert_eq!(engines, [Engine::Vanilla]);
    assert_eq!(hard, base + 1, "the entity the module's info_thing spawns");
}

// spec BUDGET-1.1: with answer later, map.budget answers null and map.budget_found gives the
// budget once its spawns are done, the same as one made at once
#[test]
fn a_budget_made_later() {
    let (mut session, _dir) = open_session(&ProjectSpec {
        name: "later",
        ..ProjectSpec::default()
    });
    let now = budget(&mut session);
    let started = session
        .execute(MAP_BUDGET, json!({ "answer": "later" }))
        .unwrap();
    assert_eq!(started, Value::Null);
    let later = loop {
        let found: Option<MapBudget> =
            serde_json::from_value(session.execute(MAP_BUDGET_FOUND, json!({})).unwrap()).unwrap();
        if let Some(found) = found {
            break found;
        }
        std::thread::yield_now();
    };
    assert_eq!(later, now);
}

// spec BUDGET-2.1: a map opened from a BSP counts the entities the editor holds
#[test]
fn a_bsp_counts_the_entities_held() {
    let dir = std::env::temp_dir().join(format!("qs-wb-budget-bspfile-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level.bsp");
    std::fs::write(&path, level_bsp(&["wall"])).unwrap();
    let (mut session, _project) = open_session(&ProjectSpec {
        name: "bsp",
        project: Opened::MapOnly,
        ..ProjectSpec::default()
    });
    session.execute(MAP_OPEN, json!({ "path": path })).unwrap();
    let before = count(line(&budget(&mut session).engines[0], MapLimit::Entities));
    session
        .execute(
            "map.place_entity",
            json!({ "classname": "info_null", "origin": [0.0, 0.0, 0.0] }),
        )
        .unwrap();
    let after = count(line(&budget(&mut session).engines[0], MapLimit::Entities));
    assert_eq!(after, before + 1);
}

// spec BUDGET-2.2: a BSP measured with no program has the counts of its own lumps and its own
// format for each engine asked, and nothing a spawn would measure
#[test]
fn a_bsp_is_measured_from_its_lumps() {
    let bytes = level_bsp(&["wall"]);
    let bsp = qs_bsp::Bsp::read(&bytes, qs_bsp::BspLoader::default()).unwrap();
    let found = MapBudget::of_bsp(&bsp, &Engine::ALL);
    let engines: Vec<Engine> = found.engines.iter().map(|e| e.engine).collect();
    assert_eq!(engines, Engine::ALL);
    assert_eq!(found.format, Some(Written::Bsp29));
    let counts = bsp.counts();
    for engine in &found.engines {
        assert_eq!(count(line(engine, MapLimit::Faces)), counts.faces);
        assert_eq!(count(line(engine, MapLimit::Entities)), counts.entities);
        let edicts = line(engine, MapLimit::Edicts);
        assert!(matches!(edicts.used, Used::NotMeasured { .. }));
    }
}
