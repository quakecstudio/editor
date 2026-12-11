// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask oracles engine [--game quake|quakeworld|hexen2] <script> <trace>
//! [--expect <jsonl>] [-- <engine word>...]`: id's server on a script (P3-23, `oracles/README.md`
//! "The engine oracle"), id's QuakeWorld server, qwsv (L-93, "The QuakeWorld server oracle"), or
//! uHexen2's (L-91, "The Hexen II server oracle"). The oracle
//! runs the script twice; the two traces must be the same bytes, and `qc-trace`'s strict decoder
//! must read them, every record after the header a frame or a string (TRACE-4.11). QuakeWorld's
//! also writes the frame each client's signon command reached the server in, beside the trace
//! with the extension `signon`, and the two runs' must agree too.
//!
//! With `--expect`, the trace's canonical form must equal the one recorded there, which proves
//! the run the same on another system: the canonical form numbers each engine string value by
//! when its first string record comes, from `0xffff_0000` up, wherever it appears, since those
//! values are offsets into the oracle's memory and differ from one build to the next
//! (TRACE-7.3). Every other value is as the trace has it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{self, Path, PathBuf};
use std::process::Command;

use clap::ValueEnum;
use qs_install::link_dir;

use qc_trace::{Changes, FieldChange, GlobalChange, Record, Trace};

use super::{Oracles, sha256};

/// Which of id's servers runs the script.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum Game {
    /// WinQuake's server, `engine-oracle`.
    #[default]
    Quake,
    /// QuakeWorld's server, qwsv, `qwsv-oracle`.
    #[value(name = "quakeworld")]
    QuakeWorld,
    /// uHexen2's server, `hexen2-oracle`, playing the listen game.
    #[value(name = "hexen2")]
    Hexen2,
}

impl Game {
    /// The oracle program that runs this game's server.
    fn program<'p>(self, oracles: &'p Oracles<'_>) -> &'p Path {
        match self {
            Self::Quake => &oracles.engine,
            Self::QuakeWorld => &oracles.qwsv,
            Self::Hexen2 => &oracles.hexen2,
        }
    }

    /// The game whose progs this server runs.
    pub(crate) const fn progs_game(self) -> qc_progs::Game {
        match self {
            Self::Quake => qc_progs::Game::Quake,
            Self::QuakeWorld => qc_progs::Game::QuakeWorld,
            Self::Hexen2 => qc_progs::Game::Hexen2,
        }
    }

    /// The oracle's server, as a report names it: id's, id's `qwsv` or uHexen2's.
    pub(crate) const fn server_name(self) -> &'static str {
        match self {
            Self::Quake => "id's server",
            Self::QuakeWorld => "id's qwsv",
            Self::Hexen2 => "uHexen2's server",
        }
    }

    /// Where the run whose trace is `trace` writes its signon schedule: QuakeWorld's only.
    pub(crate) fn signon(self, trace: &Path) -> Option<PathBuf> {
        match self {
            Self::Quake | Self::Hexen2 => None,
            Self::QuakeWorld => Some(trace.with_extension("signon")),
        }
    }

    /// The folder this game's server starts in and the engine words it is given, from the
    /// words the run was asked for.
    ///
    /// WinQuake's server runs where xtask does, with the words as they are. QuakeWorld's reads
    /// `id1` and `qw` from one base folder (`COM_InitFilesystem`, `QW/client/common.c`), in
    /// buffers of `MAX_OSPATH` bytes that a long path overflows, so it runs in a folder under
    /// the oracles' work folder, one for each base folder, whose `id1` links to the one under `-basedir` and whose `qw`
    /// links to id's QuakeWorld QuakeC, compiled `qwprogs.dat` and all, in the asset cache
    /// `assets` (`cargo xtask corpus fetch quakeworld`), with `-basedir .`.
    ///
    /// uHexen2's server writes a level's state into the game folder (`.gip` files), so it runs
    /// in a folder of its own under the oracles' work folder, one for each base folder, whose
    /// `data1`, and `portals` when the install has the mission pack, hold copies of the files of
    /// the ones under `-basedir`, subfolders and all, never links, and none of their `.gip` files, without `-basedir`, so the base and user folders are both that folder
    /// (`FS_Init`) and nothing it writes reaches the install. The `.gip`
    /// files a run left are removed before the next.
    pub(crate) fn launch(
        self,
        oracles: &Oracles<'_>,
        engine: &[String],
        assets: Option<&Path>,
    ) -> Result<Launch, String> {
        match self {
            Self::Quake => Ok(Launch {
                dir: None,
                words: engine.to_vec(),
            }),
            Self::QuakeWorld => {
                let mut words = engine.to_vec();
                let base = words
                    .iter()
                    .position(|word| word == BASEDIR)
                    .and_then(|at| at.checked_add(1))
                    .and_then(|at| words.get_mut(at))
                    .ok_or("QuakeWorld's server needs -basedir <dir>, whose id1 holds the game")?;
                let id1 = Path::new(base.as_str()).join("id1");
                ".".clone_into(base);
                let qw = assets
                    .ok_or("no asset cache: set QS_TEST_ASSETS")?
                    .join("codebase")
                    .join("quakeworld");
                if !qw.join(QUAKE_WORLD_PROGS).is_file() {
                    return Err(format!(
                        "{}: no {QUAKE_WORLD_PROGS}; run `cargo xtask corpus fetch quakeworld`",
                        qw.display()
                    ));
                }
                // A folder of its own for each base folder, so runs on different games at
                // once never repoint each other's `id1`.
                let dir = oracles.work.join(format!(
                    "qwsv-root-{}",
                    sha256::hex_digest(id1.as_os_str().as_encoded_bytes())
                ));
                for (target, name) in [(&id1, "id1"), (&qw, "qw")] {
                    link_dir(target, &dir.join(name))
                        .map_err(|e| format!("{}: {e}", target.display()))?;
                }
                Ok(Launch {
                    dir: Some(dir),
                    words,
                })
            }
            Self::Hexen2 => {
                let mut words = engine.to_vec();
                let at = words
                    .iter()
                    .position(|word| word == BASEDIR)
                    .filter(|at| at.checked_add(1).is_some_and(|next| next < words.len()))
                    .ok_or("Hexen II's server needs -basedir <dir>, whose data1 holds the game")?;
                let base: Vec<String> = words.drain(at..at.saturating_add(2)).collect();
                let data1 = Path::new(base.last().map_or("", String::as_str)).join(HEXEN2_GAME);
                let dir = oracles.work.join(format!(
                    "hexen2-root-{}",
                    sha256::hex_digest(data1.as_os_str().as_encoded_bytes())
                ));
                copy_game(&data1, &dir.join(HEXEN2_GAME))?;
                // The mission pack's folder, which `-portals` reads (`FS_Init`), when the
                // install has it.
                let portals = data1.with_file_name(HEXEN2_MISSION_PACK);
                if portals.is_dir() {
                    copy_game(&portals, &dir.join(HEXEN2_MISSION_PACK))?;
                }
                Ok(Launch {
                    dir: Some(dir),
                    words,
                })
            }
        }
    }
}

/// Hexen II's game folder (`engine/h2shared/quakefs.c`, FS_Init: `FS_AddGameDirectory ("data1",
/// true)`).
const HEXEN2_GAME: &str = "data1";

/// Hexen II's mission pack's game folder (`FS_Init`: `FS_AddGameDirectory ("portals", true)`).
const HEXEN2_MISSION_PACK: &str = "portals";

/// The extension of the level states uHexen2's server writes (`SaveGamestate`).
const LEVEL_STATE: &str = "gip";

/// Copies every file of the folder `from` to `to`, its subfolders' too, but for its level
/// states, unless a copy of the same size is there, and removes the level states `to` holds.
fn copy_game(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let is_state = |path: &Path| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(LEVEL_STATE))
    };
    for entry in fs::read_dir(to).map_err(|e| format!("{}: {e}", to.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_file() && is_state(&path) {
            fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        let copy = to.join(name);
        if path.is_dir() {
            copy_game(&path, &copy)?;
            continue;
        }
        if !path.is_file() || is_state(&path) {
            continue;
        }
        let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
        if size(&copy) != size(&path) {
            fs::copy(&path, &copy).map_err(|e| format!("{}: {e}", copy.display()))?;
        }
    }
    Ok(())
}

/// The engine word that names the base folder.
const BASEDIR: &str = "-basedir";

/// The program QuakeWorld's server loads from `qw` (`QW/server/pr_edict.c`, PR_LoadProgs:
/// `COM_LoadHunkFile ("qwprogs.dat")`).
const QUAKE_WORLD_PROGS: &str = "qwprogs.dat";

/// Where a server oracle starts, and the engine words it is given.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Launch {
    /// The folder it starts in, or `None` for xtask's own.
    pub(crate) dir: Option<PathBuf>,
    /// Its engine words.
    pub(crate) words: Vec<String>,
}

/// Runs `script` through `game`'s server oracle twice, writing the trace to `trace`, and checks
/// the runs agree and the trace reads; returns whether it passed.
/// `engine` is the engine's command line, `-basedir <dir>` and the like, and `assets` the asset
/// cache QuakeWorld's server reads `qwprogs.dat` from.
pub(super) fn check(
    oracles: &Oracles<'_>,
    game: Game,
    script: &Path,
    trace: &Path,
    expect: Option<&Path>,
    engine: &[String],
    assets: Option<&Path>,
) -> Result<bool, String> {
    // The second run's trace keeps an extension, so its signon schedule has a name of its own.
    let again = trace.with_extension("again.trace");
    for out in [trace, again.as_path()] {
        run_once(oracles, game, script, out, engine, assets)?;
    }
    if let (Some(first), Some(second)) = (game.signon(trace), game.signon(&again)) {
        let (first, second) = (read(&first)?, read(&second)?);
        if first != second {
            println!(
                "FAIL  engine {}: two runs gave different signon schedules, {}",
                script.display(),
                first_line_difference(&first, &second)
            );
            return Ok(false);
        }
    }
    let first = read(trace)?;
    let second = read(&again)?;
    let decoded = qc_trace::decode(&first).map_err(|e| format!("{}: {e:?}", trace.display()))?;
    let frames = summary(&decoded.records)?;
    if first != second {
        println!(
            "FAIL  engine {}: two runs gave different traces ({} and {} bytes)",
            script.display(),
            first.len(),
            second.len()
        );
        return Ok(false);
    }
    if let Some(expected) = expect {
        let text =
            fs::read_to_string(expected).map_err(|e| format!("{}: {e}", expected.display()))?;
        let recorded =
            qc_trace::from_json(&text).map_err(|e| format!("{}: {e:?}", expected.display()))?;
        let ours = canonical(&decoded)?;
        if let (Some(written), Some(kept)) = (game.signon(trace), game.signon(expected)) {
            let (written, recorded) = (read(&written)?, read(&kept)?);
            if written != recorded {
                println!(
                    "FAIL  engine {}: the signon schedule differs from {}, {}",
                    script.display(),
                    kept.display(),
                    first_line_difference(&written, &recorded)
                );
                return Ok(false);
            }
        }
        if ours != recorded {
            let at = first_difference(&ours, &recorded);
            println!(
                "FAIL  engine {}: the trace differs from {} at record {at}: {}",
                script.display(),
                expected.display(),
                describe(ours.records.get(at), recorded.records.get(at))
            );
            return Ok(false);
        }
    }
    println!(
        "ok    engine {}: {frames} frames, {} bytes, the same on two runs{}",
        script.display(),
        first.len(),
        if expect.is_some() {
            " and as recorded"
        } else {
            ""
        }
    );
    Ok(true)
}

/// Where two texts first differ: the line, numbered from 1, and each text's line there, or
/// `(end)` past its last.
fn first_line_difference(ours: &[u8], theirs: &[u8]) -> String {
    let (ours, theirs) = (
        String::from_utf8_lossy(ours),
        String::from_utf8_lossy(theirs),
    );
    let (mut a, mut b) = (ours.split('\n'), theirs.split('\n'));
    let mut line = 1_usize;
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => line = line.saturating_add(1),
            (None, None) => return "the same lines".to_owned(),
            (x, y) => {
                let end = "(end)";
                return format!(
                    "line {line}: `{}` against `{}`",
                    x.unwrap_or(end),
                    y.unwrap_or(end)
                );
            }
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs `script` through `game`'s server oracle once, writing the trace to `out`, and
/// QuakeWorld's signon schedule beside it.
pub(super) fn run_once(
    oracles: &Oracles<'_>,
    game: Game,
    script: &Path,
    out: &Path,
    engine: &[String],
    assets: Option<&Path>,
) -> Result<(), String> {
    let program = game.program(oracles);
    let launch = game.launch(oracles, engine, assets)?;
    let absolute =
        |path: &Path| path::absolute(path).map_err(|e| format!("{}: {e}", path.display()));
    let out = absolute(out)?;
    let mut command = Command::new(program);
    command.arg(absolute(script)?).arg(&out);
    if let Some(signon) = game.signon(&out) {
        command.arg(signon);
    }
    if let Some(dir) = &launch.dir {
        command.current_dir(dir);
    }
    let output = oracles
        .exec
        .output(command.args(&launch.words))
        .map_err(|e| format!("{}: {e}", program.display()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} {} stopped with {}: {}",
            program.display(),
            script.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Writes the canonical JSON form of the trace at `trace` to `out`, for `--expect`, and
/// QuakeWorld's signon schedule beside it.
pub(super) fn record(game: Game, trace: &Path, out: &Path) -> Result<(), String> {
    if let (Some(from), Some(to)) = (game.signon(trace), game.signon(out)) {
        fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let bytes = fs::read(trace).map_err(|e| format!("{}: {e}", trace.display()))?;
    let decoded = qc_trace::decode(&bytes).map_err(|e| format!("{}: {e:?}", trace.display()))?;
    fs::write(out, qc_trace::to_json(&canonical(&decoded)?))
        .map_err(|e| format!("{}: {e}", out.display()))
}

/// The first value [`canonical`] gives an engine string value.
const FIRST_CANONICAL_STRING: u32 = 0xffff_0000;

/// `trace` with every engine string value numbered by when its first string record comes,
/// from [`FIRST_CANONICAL_STRING`], in its string records and wherever a change set holds it.
pub(super) fn canonical(trace: &Trace) -> Result<Trace, String> {
    let mut numbers: BTreeMap<u32, u32> = BTreeMap::new();
    for record in &trace.records {
        if let Record::String { value, .. } = record
            && !numbers.contains_key(value)
        {
            let next = u32::try_from(numbers.len())
                .ok()
                .and_then(|n| FIRST_CANONICAL_STRING.checked_add(n))
                .ok_or("more engine strings than the canonical form numbers")?;
            numbers.insert(*value, next);
        }
    }
    let renumber = |bits: u32| numbers.get(&bits).copied().unwrap_or(bits);
    let changes = |changes: &Changes| -> Result<Changes, String> {
        let globals = changes
            .globals()
            .iter()
            .map(|g| GlobalChange {
                slot: g.slot,
                bits: renumber(g.bits),
            })
            .collect();
        let fields = changes
            .fields()
            .iter()
            .map(|f| FieldChange {
                edict: f.edict,
                field: f.field,
                bits: renumber(f.bits),
            })
            .collect();
        Changes::new(globals, fields).map_err(|e| format!("{e:?}"))
    };
    let mut records = Vec::with_capacity(trace.records.len());
    for record in &trace.records {
        records.push(match record {
            Record::String { value, text } => Record::String {
                value: renumber(*value),
                text: text.clone(),
            },
            Record::Frame { frame, changes: c } => Record::Frame {
                frame: *frame,
                changes: changes(c)?,
            },
            Record::Error {
                function,
                statement,
                message,
                changes: c,
            } => Record::Error {
                function: *function,
                statement: *statement,
                message: message.clone(),
                changes: changes(c)?,
            },
            other @ (Record::Run { .. } | Record::Step(_) | Record::Exit { .. }) => other.clone(),
        });
    }
    Ok(Trace {
        header: trace.header,
        records,
    })
}

/// The index of the first record where `a` and `b` differ, or the shorter's length.
fn first_difference(a: &Trace, b: &Trace) -> usize {
    a.records
        .iter()
        .zip(&b.records)
        .position(|(x, y)| x != y)
        .unwrap_or_else(|| a.records.len().min(b.records.len()))
}

/// What differs between our record and the recorded one: for two frames, the first slots
/// whose values differ, each as `<slot>: <ours> recorded <theirs>` (`-` for no change);
/// otherwise both records' JSON.
fn describe(ours: Option<&Record>, recorded: Option<&Record>) -> String {
    const SHOWN: usize = 8;
    let (Some(Record::Frame { changes: a, .. }), Some(Record::Frame { changes: b, .. })) =
        (ours, recorded)
    else {
        let json = |record: Option<&Record>| {
            record.map_or_else(|| "no record".to_owned(), qc_trace::Record::to_json)
        };
        return format!(
            "ours {} recorded {}",
            json(ours).trim_end(),
            json(recorded).trim_end()
        );
    };
    let slots = |changes: &Changes| -> BTreeMap<String, u32> {
        let mut slots = BTreeMap::new();
        for g in changes.globals() {
            slots.insert(format!("global {}", g.slot), g.bits);
        }
        for f in changes.fields() {
            slots.insert(format!("edict {} field {}", f.edict, f.field), f.bits);
        }
        slots
    };
    let (a, b) = (slots(a), slots(b));
    let bits = |value: Option<&u32>| value.map_or_else(|| "-".to_owned(), |v| format!("{v:08x}"));
    let mut shown = Vec::new();
    // Each key once, in order.
    let mut keys = std::collections::BTreeSet::new();
    keys.extend(a.keys());
    keys.extend(b.keys());
    for key in keys {
        if a.get(key) != b.get(key) {
            shown.push(format!(
                "{key}: {} recorded {}",
                bits(a.get(key)),
                bits(b.get(key))
            ));
        }
    }
    let more = shown.len().saturating_sub(SHOWN);
    shown.truncate(SHOWN);
    if more > 0 {
        shown.push(format!("and {more} more"));
    }
    shown.join(", ")
}

/// The number of server frames, or why the records are not an engine trace's: frames and
/// strings only, frame 0 the loaded state (TRACE-4.12) and then the server frames numbered
/// from 1 in order (TRACE-4.11).
pub(crate) fn summary(records: &[Record]) -> Result<u32, String> {
    let mut last: Option<u32> = None;
    for (at, record) in records.iter().enumerate() {
        match record {
            Record::Frame { frame, .. } => {
                let next = last.map_or(0, |n| n.saturating_add(1));
                if *frame != next {
                    return Err(format!("frame {frame} where frame {next} was due"));
                }
                last = Some(next);
            }
            Record::String { .. } => {}
            Record::Error { .. } if at.saturating_add(1) == records.len() => {}
            Record::Error { .. } => {
                return Err("an engine trace's error record is its last".to_owned());
            }
            Record::Run { .. } | Record::Step(_) | Record::Exit { .. } => {
                return Err(
                    "an engine trace holds frame and string records, and one error last".to_owned(),
                );
            }
        }
    }
    Ok(last.unwrap_or(0))
}

#[cfg(test)]
mod tests;
