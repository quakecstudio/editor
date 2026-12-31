// SPDX-License-Identifier: GPL-3.0-or-later

//! One measurement per row of the memory table in `docs/perf-budgets.md` (TEST-13).
//!
//! `cargo xtask bench` runs this program once for each row, so what one operation leaves behind, or
//! is the first to fill, changes no other's count. The names here must match the table; an xtask
//! test checks that they do.

#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "bench code: a setup that fails is a failed measurement, and counts stay small"
)]

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use clap::Parser as _;
use eframe::egui;
use serde_json::json;

#[path = "memory/agent.rs"]
mod agent;
#[path = "shared/app.rs"]
mod app;
#[path = "memory/heap.rs"]
mod heap;
#[path = "shared/id1.rs"]
mod id1;
#[path = "memory/language_server.rs"]
mod language_server;
#[path = "shared/maps.rs"]
mod maps;

use heap::{Held, Rounds, counted, soaked};
use id1::Id1;
use qs_game::{BenchGame, Drawn};
use qs_map_edit::MAP_BRUSH_MOVE;
use qs_map_edit::testing::MapContext;
use qs_render::GpuHeld;
use quakec_studio::App;

#[global_allocator]
static HEAP: peak_alloc::PeakAlloc = peak_alloc::PeakAlloc;

/// Measures the memory of one operation of `docs/perf-budgets.md`'s memory table.
#[derive(clap::Parser, Debug)]
struct Args {
    /// The row to measure.
    #[arg(long)]
    measure: String,
    /// The rounds of a soak, in place of the row's own.
    #[arg(long)]
    rounds: Option<u32>,
    /// Keep something of each round of a soak, which must then fail its row.
    #[arg(long)]
    leaking: bool,
    /// Where the bytes counted are written, as JSON.
    #[arg(long)]
    out: PathBuf,
    /// Given by `cargo bench` to every benchmark.
    #[arg(long, hide = true)]
    bench: bool,
}

/// The bytes a kept round holds, where it holds nothing of its own.
pub(crate) const KEPT_BYTES: usize = 4096;

/// How one row is measured.
enum Measure {
    /// One operation's peak.
    Peak(fn() -> Held),
    /// A soak, of this many rounds when it is given no other number.
    Soak(u32, fn(u32, Rounds) -> Held),
}

/// Every measurement by its row's name.
const MEASUREMENTS: [(&str, Measure); 11] = [
    ("peak_open_project", Measure::Peak(peak_open_project)),
    ("peak_loaded_e1m1", Measure::Peak(|| peak_loaded(&E1M1))),
    ("peak_loaded_mg1", Measure::Peak(|| peak_loaded(&MG1))),
    (
        "peak_full_compile_e1m1",
        Measure::Peak(peak_full_compile_e1m1),
    ),
    ("soak_reload", Measure::Soak(1000, soak_reload)),
    ("soak_map_change", Measure::Soak(100, soak_map_change)),
    ("soak_open_project", Measure::Soak(200, soak_open_project)),
    ("soak_type_undo", Measure::Soak(1000, soak_type_undo)),
    (
        "soak_language_server",
        Measure::Soak(1000, soak_language_server),
    ),
    ("soak_agent_session", Measure::Soak(200, agent::soak)),
    ("soak_map_edit", Measure::Soak(100, soak_map_edit)),
];

/// The 50,000-line project opened in the app with no window, a file of it shown, and checked.
fn peak_open_project() -> Held {
    let (dir, file) = app::project();
    counted(|| {
        let ctx = egui::Context::default();
        let mut app = app::opened(&ctx, &dir, &file);
        app.shell_mut()
            .execute("project.check", json!({}))
            .expect("the project checks");
        (ctx, app)
    })
}

/// A map the preview host's game loads.
struct Level {
    /// The variable naming the game root.
    root: &'static str,
    /// The mod directory, if any.
    game: Option<&'static str>,
    map: &'static str,
}

const E1M1: Level = Level {
    root: "QS_BENCH_GAME",
    game: None,
    map: "e1m1",
};
const MG1: Level = Level {
    root: "QS_BENCH_RERELEASE",
    game: Some("mg1"),
    map: "hub",
};

/// A second of server frames.
const SECOND: u32 = 72;

/// The preview host's game with `level` loaded and a second of its frames run, with nothing drawn.
fn peak_loaded(level: &Level) -> Held {
    let root = std::env::var_os(level.root).unwrap_or_else(|| {
        panic!(
            "{} is not set: name a game root for {}",
            level.root, level.map
        )
    });
    let mut args = qs_game::Args::parse_from(["quakec-engine", level.map]);
    args.basedir = Some(PathBuf::from(root));
    args.game = level.game.into_iter().map(str::to_owned).collect();
    counted(|| {
        let mut game = BenchGame::load(&args, Drawn::No).expect("the level loads");
        game.frames(SECOND).expect("the game runs");
        game
    })
}

/// LibreQuake's lq-e1m1 through the extended qbsp, full vis and full light.
fn peak_full_compile_e1m1() -> Held {
    let (map, wad) = (maps::e1m1_map(), maps::e1m1_wad());
    counted(|| maps::full_compile(&map, &wad))
}

/// The variable naming LibreQuake's game root, which `cargo xtask bench` fetches into the asset
/// cache and sets.
const LIBREQUAKE_DIR: &str = "QS_BENCH_LIBREQUAKE";

/// A LibreQuake game drawn offscreen, started by the words `line` after its game root.
fn librequake(line: &[&str]) -> BenchGame {
    let root = std::env::var_os(LIBREQUAKE_DIR).unwrap_or_else(|| {
        panic!("{LIBREQUAKE_DIR} is not set: run the benchmarks through cargo xtask bench")
    });
    let mut args = qs_game::Args::parse_from([&["quakec-engine"], line].concat());
    args.basedir = Some(PathBuf::from(root));
    BenchGame::load(&args, Drawn::Offscreen).expect("the level loads and is drawn offscreen")
}

/// Holds the renderer to the texture views, buffers and bind groups it held on the same map in the
/// rounds up to [`heap::WARM`]: the GPU's memory is not in the heap.
struct GpuSteady {
    round: u32,
    /// What it held last on each map in those rounds.
    warm: HashMap<String, Option<GpuHeld>>,
}

impl GpuSteady {
    fn new() -> Self {
        Self {
            round: 0,
            warm: HashMap::new(),
        }
    }

    /// Checks `game` after a round that drew it.
    fn check(&mut self, game: &BenchGame) {
        self.round = self.round.saturating_add(1);
        let held = game.gpu_held().expect("the device is not lost");
        let counted = held.is_some_and(|held| held.texture_views > 0 && held.buffers > 0);
        assert!(counted, "wgpu counts nothing without its counters feature");
        let map = game.map();
        if self.round <= heap::WARM {
            game.settle().expect("the device is not lost");
            self.warm.insert(map.to_owned(), held);
        } else {
            let (round, warm) = (self.round, self.warm.get(map));
            assert_eq!(
                Some(&held),
                warm,
                "the renderer changed by round {round} on {map}"
            );
        }
    }
}

/// id 1.01's QuakeC on LibreQuake's start map: each round makes [`Id1`]'s edit or takes it back,
/// compiles, reloads the progs in the running game, and runs and draws a frame.
fn soak_reload(rounds: u32, freed: Rounds) -> Held {
    let progs = std::env::temp_dir().join(format!("qs-bench-reload-{}.dat", std::process::id()));
    let mut id1 = Id1::open();
    let mut game = librequake(&["start"]);
    let mut kept = Vec::new();
    let mut gpu = GpuSteady::new();
    let held = soaked(rounds, || {
        let compiled = id1.edit_and_compile();
        fs::write(&progs, &compiled).expect("the progs is written");
        freed.keep(&mut kept, || compiled);
        game.reload(&progs).expect("the progs reloads");
        game.frames(1).expect("the game runs");
        game.draw().expect("the frame is drawn");
        gpu.check(&game);
    });
    let _removed = fs::remove_file(&progs);
    held
}

/// The maps [`soak_map_change`] goes between.
const MAPS: [&str; 2] = ["start", "lq_e0m1"];

/// Deathmatch with four bots: each round changes to the other of two maps, runs a second of server
/// frames there and draws one.
fn soak_map_change(rounds: u32, freed: Rounds) -> Held {
    let [first, second] = MAPS;
    let mut game = librequake(&[first, "--listen", "5", "--bots", "4"]);
    let mut gpu = GpuSteady::new();
    let mut kept = Vec::new();
    soaked(rounds, || {
        // The count is of a level that has just begun: what one holds later depends on what its bots
        // have seen.
        game.frames(SECOND).expect("the game runs");
        let next = if game.map() == first { second } else { first };
        game.change_level(next);
        game.frames(1).expect("the level changes");
        assert_eq!(game.map(), next, "the level changed");
        freed.keep(&mut kept, || vec![1_u8; KEPT_BYTES]);
        game.draw().expect("the frame is drawn");
        gpu.check(&game);
    })
}

/// The app opens the 50,000-line project and a small one in turn, a project a round, each drawn.
fn soak_open_project(rounds: u32, freed: Rounds) -> Held {
    let (large, _) = app::project();
    let small = std::env::temp_dir().join(format!("qs-bench-small-{}", std::process::id()));
    fs::create_dir_all(&small).expect("the small project's folder is made");
    fs::write(small.join("progs.src"), "progs.dat\ndefs.qc\n").expect("progs.src writes");
    fs::write(small.join("defs.qc"), "entity self;\n").expect("the source writes");
    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, None).expect("the app starts");
    let mut projects = [&large, &small].into_iter().cycle();
    let mut kept = Vec::new();
    let held = soaked(rounds, || {
        freed.keep(&mut kept, || vec![1_u8; KEPT_BYTES]);
        let dir = projects.next().expect("a cycle never ends");
        app.shell_mut()
            .open_project(dir)
            .expect("the project opens");
        app::frame(&ctx, &mut app, Vec::new());
        checked(&mut app);
    });
    drop(app);
    fs::remove_dir_all(&small).expect("the small project is removed");
    held
}

/// Waits for `app`'s check after typing, on its own thread, and takes what it found.
fn checked(app: &mut App) {
    while app.shell().workbench().is_checking() {
        app.shell_mut()
            .execute("project.take_checked", json!({}))
            .expect("the check is taken");
        std::thread::yield_now();
    }
}

/// The line typed each round.
const TYPED_LINE: &str = "self.speed = self.speed * 0.7; // slow down";

/// A line typed in the 50,000-line project, the check after typing waited for and taken, then the
/// line undone and checked again.
fn soak_type_undo(rounds: u32, freed: Rounds) -> Held {
    let (dir, file) = app::project();
    let ctx = egui::Context::default();
    let mut app = app::opened(&ctx, &dir, &file);
    let length = |app: &App| {
        let open = app.shell().workbench().open().expect("the file is open");
        open.text().len()
    };
    let before = length(&app);
    let mut time = 0.0_f64;
    let mut kept = Vec::new();
    soaked(rounds, || {
        freed.keep(&mut kept, || vec![1_u8; KEPT_BYTES]);
        time += 1.0;
        let typed = vec![egui::Event::Text(TYPED_LINE.to_owned())];
        app::frame_at(&ctx, &mut app, typed, Some(time));
        app::frame_at(&ctx, &mut app, Vec::new(), Some(time + 0.4));
        assert_eq!(length(&app), before + TYPED_LINE.len(), "the line is typed");
        checked(&mut app);
        let undo = egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        app::frame_at(&ctx, &mut app, vec![undo], Some(time + 0.5));
        app::frame_at(&ctx, &mut app, Vec::new(), Some(time + 0.9));
        assert_eq!(length(&app), before, "the line is undone");
        checked(&mut app);
    })
}

/// The variable naming the source of LibreQuake's e2m5, its largest map, which `cargo xtask bench`
/// fetches into the asset cache and sets.
const LARGE_MAP_FILE: &str = "QS_BENCH_LARGE_MAP";

/// One brush of LibreQuake's e2m5 moved again and again: what each undo step keeps (ADR-0035).
fn soak_map_edit(rounds: u32, freed: Rounds) -> Held {
    let path = std::env::var_os(LARGE_MAP_FILE).unwrap_or_else(|| {
        panic!("{LARGE_MAP_FILE} is not set: run the benchmarks through cargo xtask bench")
    });
    let mut session = MapContext::opened(path.as_ref());
    let mut kept = Vec::new();
    let held = soaked(rounds, || {
        freed.keep(&mut kept, || {
            let map = session.context().map().expect("the map is open");
            map.file().clone()
        });
        let by = json!({ "entity": 0, "brushes": [0], "by": [16.0, 0.0, 0.0] });
        session
            .execute(MAP_BRUSH_MOVE, by)
            .expect("the brush moves");
    });
    let steps = u32::try_from(session.undo_depth()).expect("few steps");
    assert_eq!(steps, rounds, "each move can be undone");
    held
}

/// The language server on the 50,000-line project.
fn soak_language_server(rounds: u32, freed: Rounds) -> Held {
    language_server::soak(&app::project(), rounds, freed)
}

fn main() {
    let args = Args::parse();
    let (_, measure) = MEASUREMENTS
        .iter()
        .find(|(name, _)| *name == args.measure)
        .unwrap_or_else(|| panic!("no measurement is named {}", args.measure));
    let held = match measure {
        Measure::Peak(measure) => measure(),
        Measure::Soak(own, measure) => {
            let rounds = if args.leaking {
                Rounds::Kept
            } else {
                Rounds::Freed
            };
            measure(args.rounds.unwrap_or(*own), rounds)
        }
    };
    let text = serde_json::to_string(&held).expect("the count is JSON");
    fs::write(&args.out, text).expect("the count is written");
}
