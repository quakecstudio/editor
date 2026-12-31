// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask sim-diff [--game quake|quakeworld|hexen2] <route> [-- <engine word>...]`: the
//! server
//! simulation differential (P3-25, DIFF-16). The route plays through the engine oracle, id's
//! server, and through `qs-sim`; the state after the map loads and after each server frame must
//! be the same in both, every named global and every named field of every edict read by its type
//! (DIFF-16.2). With `--game quakeworld` the oracle is id's QuakeWorld server, qwsv, on id's
//! QuakeWorld QuakeC, and `qs-sim`'s clients send their string commands in the frames qwsv's
//! did (QW-8.5). With `--game hexen2` it is uHexen2's server playing the listen game on the
//! install `-basedir` names, and `qs-sim` loads the game as the preview host does for Hexen II.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_progs::{GameProfile, Progs, ReadOptions};
use qc_trace::{Record, Trace};
use qc_types::{Number, Slot};
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_sim::scenario::{HostWords, Moment, NoDriver, Scenario, SignonSchedule};
use qs_sim::{
    EdictNumber, FieldOffset, GlobalOffset, LoadOptions, MaxPlayers, NamedValue, QcValue, RawState,
    Room, State, World, read_state,
};
use qs_vfs::{LoadedFile, StdFs, Vfs};

use qs_sim::hexen2_strings::HostStrings;

use crate::corpus;

use crate::oracles::{self, Game as Server};

/// `cargo xtask sim-diff <route> [-- <engine word>...]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// Which of id's servers the route plays through.
    #[arg(long, value_enum, default_value_t)]
    game: Server,
    /// The route, in the engine oracle's script form (`oracles/README.md`).
    route: PathBuf,
    /// Play the route on this map in place of its `map` line; repeated, on each in turn.
    #[arg(long = "map")]
    maps: Vec<String>,
    /// The engine's command line, after `--`: `-basedir <dir>` and the like.
    #[arg(last = true)]
    engine: Vec<String>,
}

/// Plays the route through both, on each map `--map` names or its own, and compares every
/// frame; returns whether they agreed on every map.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let text =
        fs::read_to_string(&args.route).map_err(|e| format!("{}: {e}", args.route.display()))?;
    let route = Scenario::parse(&text).map_err(|e| e.to_string())?;
    let built = oracles::build(root)?;
    let out = root.join("target/sim-diff");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    if args.maps.is_empty() {
        return compare(&built, args.game, &args.route, &route, &out, &args.engine);
    }
    let mut passed = true;
    for map in &args.maps {
        // DIFF-16.5: the route on another map is the same script with that map line.
        let script = out.join(format!("{map}.route"));
        let replaced = on_map(&text, map);
        fs::write(&script, replaced).map_err(|e| format!("{}: {e}", script.display()))?;
        let rerouted = Scenario {
            map: map.clone(),
            ..route.clone()
        };
        passed &= compare(&built, args.game, &script, &rerouted, &out, &args.engine)?;
    }
    Ok(passed)
}

/// The route `text` with its `map` lines naming `map` (DIFF-16.5).
fn on_map(text: &str, map: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.starts_with("map ") {
            out.push_str("map ");
            out.push_str(map);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Plays `route`, the script at `script`, through both and compares every frame.
fn compare(
    built: &oracles::Oracles<'_>,
    server: Server,
    script: &Path,
    route: &Scenario,
    out: &Path,
    engine_words: &[String],
) -> Result<bool, String> {
    let stem = script
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("route");
    // DIFF-16.8: in the oracle's order, the words after `--` and then the route's `engine`
    // lines, so the first `-listen` and the last `+<name> <value>` are the same on both sides.
    let mut engine = engine_words.to_vec();
    engine.extend(route.engine.iter().cloned());
    // DIFF-16.8: a `+` word qs-sim cannot read as a setting would run only in the oracle.
    if let Some(word) = HostWords::unread(&engine, server.progs_game()) {
        return Err(format!(
            "{word}: sim-diff reads a + word as +<setting> <value>; id's stuffcmds would run \
             it as a command qs-sim does not"
        ));
    }
    let trace_path = out.join(format!("{stem}.trace"));
    oracles::engine_trace(built, server, script, &trace_path, engine_words)?;
    let bytes = fs::read(&trace_path).map_err(|e| format!("{}: {e}", trace_path.display()))?;
    let trace = qc_trace::decode(&bytes).map_err(|e| format!("{}: {e:?}", trace_path.display()))?;
    // QW-8.5: QuakeWorld's clients send their commands in the frames qwsv's did.
    let mut route = route.clone();
    if let Some(signon) = server.signon(&trace_path) {
        let text = fs::read_to_string(&signon).map_err(|e| format!("{}: {e}", signon.display()))?;
        let schedule = SignonSchedule::parse(&text)
            .map_err(|e| format!("{}: line {}: {}", signon.display(), e.line, e.message))?;
        route.schedule = Some(schedule);
    }
    let route = &route;
    let game = Game::load(server, &engine, &route.map)?;
    let progs = Progs::read_with(&game.progs, ReadOptions::of(server.progs_game()))
        .map_err(|e| format!("the progs: {e}"))?;
    let mut oracle = OracleFrames::new(&progs, &trace)?;
    let mut failure = None;
    let frames = game.play(&progs, route, |frame, mine| {
        let Some(theirs) = oracle.next_state()? else {
            failure = Some(format!(
                "the oracle ran {} frames, qs-sim more",
                frame.saturating_sub(1)
            ));
            return Ok(false);
        };
        let found = differences(&theirs, mine);
        if found.is_empty() {
            return Ok(true);
        }
        failure = Some(format!("frame {frame}:\n      {}", found.join("\n      ")));
        Ok(false)
    })?;
    if failure.is_none() && oracle.next_state()?.is_some() {
        failure = Some(format!("qs-sim ran {frames} frames, the oracle more"));
    }
    if let Some(failure) = failure {
        println!("FAIL  sim-diff {}: {failure}", script.display());
        return Ok(false);
    }
    println!(
        "ok    sim-diff {}: {frames} frames the same in {} and qs-sim",
        script.display(),
        server.server_name()
    );
    Ok(true)
}

/// The game as `qs-sim` plays it: the progs and the map from the game directory.
struct Game {
    /// Which of id's servers the route is compared with.
    server: Server,
    /// The engine's command line, the command line's words and the route's `engine` words.
    engine: Vec<String>,
    progs: Vec<u8>,
    vfs: Vfs<StdFs>,
    map: String,
    bsp_bytes: Vec<u8>,
}

impl Game {
    fn load(server: Server, engine: &[String], map: &str) -> Result<Self, String> {
        let vfs = Self::search_path(server, engine)?;
        let read = |name: &str| -> Result<Vec<u8>, String> {
            vfs.load(name.as_bytes())
                .map_err(|e| format!("{name}: {e:?}"))?
                .map(LoadedFile::into_bytes)
                .ok_or_else(|| format!("{name} is not on the search path"))
        };
        // QW-1.1: qwsv reads `qwprogs.dat` from `qw`, id's QuakeWorld QuakeC in the asset cache
        // (`oracles/README.md`, "The QuakeWorld server oracle").
        // H2-2.4: Hexen II's server reads the program `maplist.txt` names for the map.
        let progs = match server {
            Server::Quake => read("progs.dat")?,
            Server::Hexen2 => read(&vfs.hexen2_progs(map))?,
            Server::QuakeWorld => {
                let path = corpus::asset_cache()
                    .ok_or("no asset cache: set QS_TEST_ASSETS")?
                    .join("codebase/quakeworld/qwprogs.dat");
                fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
            }
        };
        let bsp_bytes = read(&format!("maps/{map}.bsp"))?;
        Ok(Self {
            server,
            engine: engine.to_vec(),
            progs,
            vfs,
            map: map.to_owned(),
            bsp_bytes,
        })
    }

    /// The search path `server`'s game reads: H2-8's for Hexen II, FS-4's for the others.
    fn search_path(server: Server, engine: &[String]) -> Result<Vfs<StdFs>, String> {
        match server {
            Server::Hexen2 => Vfs::hexen2(StdFs, engine, "."),
            Server::Quake | Server::QuakeWorld => Vfs::new(StdFs, engine, "."),
        }
        .map_err(|e| format!("{e:?}"))
    }

    /// Plays `route`, giving `visit` the state after the map loads and after each frame
    /// (DIFF-16.1), as a scenario plays (SCN-2.11); stops when `visit` says to, and returns the
    /// frames visited.
    fn play(
        &self,
        progs: &Progs<'_>,
        route: &Scenario,
        mut visit: impl FnMut(usize, &State) -> Result<bool, String>,
    ) -> Result<usize, String> {
        // H2-10.1: Hexen II's maps are BSP29 with eight hulls in each model.
        let format = match self.server {
            Server::Hexen2 => BspFormat::Hexen2,
            Server::Quake | Server::QuakeWorld => BspFormat::Quake,
        };
        let bsp = Bsp::read_format(&self.bsp_bytes, BspLoader::default(), format, &[])
            .map_err(|e| e.message(&self.map))?;
        // One search path, as the preview host keeps one.
        let files = Self::search_path(self.server, &self.engine)?;
        let reader = Rc::new(move |name: &str| {
            files
                .load(name.as_bytes())
                .ok()
                .flatten()
                .map(LoadedFile::into_bytes)
        });
        // DIFF-16.1: id's server runs the progs as it is, with id's builtin table; DIFF-16.8:
        // with the slots `-listen` gives and the settings of `+<name> <value>`, as id's
        // `Host_FindMaxClients` and `stuffcmds` read the same words.
        let host = HostWords::of(&self.engine);
        // QW-2.1: QuakeWorld's server has its client slots whatever the command line says.
        let maxplayers = match self.server {
            Server::Quake | Server::Hexen2 => host.maxplayers,
            Server::QuakeWorld => MaxPlayers::new(i32::try_from(route.players).unwrap_or(1)),
        };
        // H2-6.1: Hexen II's server loads strings.txt for each map.
        let host_strings = match self.server {
            Server::Hexen2 => {
                let bytes = self
                    .vfs
                    .load(HostStrings::FILE.as_bytes())
                    .map_err(|e| format!("{}: {e:?}", HostStrings::FILE))?
                    .ok_or("Host_LoadStrings: couldn't load strings.txt")?;
                HostStrings::parse(&bytes.into_bytes()).map_err(|e| e.to_string())?
            }
            Server::Quake | Server::QuakeWorld => HostStrings::default(),
        };
        let options = LoadOptions {
            profile: GameProfile::own(self.server.progs_game()),
            edition: self.vfs.edition(),
            maxplayers,
            settings: host.settings,
            host_strings,
            // EDICT-1.10: id's room, as the oracle has, whatever the game played has.
            room: Some(Room::default()),
            ..LoadOptions::default()
        };
        let mut world =
            World::load(progs, &self.map, &bsp, reader, options).map_err(|e| e.to_string())?;
        world.settle(progs).map_err(|e| e.to_string())?;
        // A route's frames are all it has: its assertions and screenshots, if any, are a
        // scenario's (SCN-1.5, SCN-1.6) and the oracle's harness has none.
        route
            .play(
                &mut world,
                progs,
                &mut NoDriver,
                |moment, frame, world| match moment {
                    Moment::Frame => visit(frame, &world.state(progs)),
                    Moment::Expect(_) | Moment::Screenshot(_) => Ok(true),
                },
            )
            .map_err(|error| error.to_string())
    }
}

/// The oracle's raw state, replayed from its trace.
struct Replayed<'p> {
    progs: &'p Progs<'p>,
    globals: Vec<Slot>,
    fields: Vec<Vec<Slot>>,
    edict_size: i64,
    strings: BTreeMap<u32, Vec<u8>>,
}

impl RawState for Replayed<'_> {
    fn global(&self, slot: GlobalOffset) -> Slot {
        self.globals
            .get(slot.index())
            .copied()
            .unwrap_or(Slot::ZERO)
    }

    fn field(&self, edict: EdictNumber, slot: FieldOffset) -> Slot {
        self.fields
            .get(edict.index())
            .and_then(|row| row.get(slot.index()))
            .copied()
            .unwrap_or(Slot::ZERO)
    }

    fn num_edicts(&self) -> usize {
        self.fields.len()
    }

    fn entity(&self, value: Slot) -> usize {
        let value = i64::from(value.as_i32());
        if value < 0 || value.checked_rem(self.edict_size) != Some(0) {
            return 0;
        }
        value
            .checked_div(self.edict_size)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
    }

    fn string(&self, progs: &Progs<'_>, value: Slot) -> Vec<u8> {
        let bits = value.bits();
        if let Some(text) = self.strings.get(&bits) {
            return text.clone();
        }
        progs.string(value.as_i32()).map_or_default(<[u8]>::to_vec)
    }
}

/// The oracle's state at frame 0 and after each frame, one at a time: the trace's frame
/// records applied in order to all-zero globals and fields (TRACE-4.12), its strings as its
/// string records say.
struct OracleFrames<'p, 't> {
    replayed: Replayed<'p>,
    records: core::slice::Iter<'t, Record>,
    entityfields: usize,
}

impl<'p, 't> OracleFrames<'p, 't> {
    fn new(progs: &'p Progs<'p>, trace: &'t Trace) -> Result<Self, String> {
        let header = &trace.header;
        Ok(Self {
            replayed: Replayed {
                progs,
                globals: Vec::new(),
                fields: Vec::new(),
                edict_size: i64::from(header.edict_size()).max(1),
                strings: BTreeMap::new(),
            },
            records: trace.records.iter(),
            entityfields: usize::try_from(header.entityfields())
                .map_err(|_| "a field count past usize")?,
        })
    }

    /// The next frame's state, `None` after the last.
    fn next_state(&mut self) -> Result<Option<State>, String> {
        for record in self.records.by_ref() {
            let replayed = &mut self.replayed;
            match record {
                Record::String { value, text } => {
                    replayed.strings.insert(*value, text.as_bytes().to_vec());
                }
                Record::Frame { changes, .. } => {
                    for change in changes.globals() {
                        let slot = usize::try_from(change.slot).map_err(|_| "a slot past usize")?;
                        if replayed.globals.len() <= slot {
                            replayed.globals.resize(slot.saturating_add(1), Slot::ZERO);
                        }
                        if let Some(cell) = replayed.globals.get_mut(slot) {
                            *cell = Slot::from_bits(change.bits);
                        }
                    }
                    for change in changes.fields() {
                        let edict =
                            usize::try_from(change.edict).map_err(|_| "an edict past usize")?;
                        let field =
                            usize::try_from(change.field).map_err(|_| "a field past usize")?;
                        if replayed.fields.len() <= edict {
                            replayed.fields.resize(
                                edict.saturating_add(1),
                                vec![Slot::ZERO; self.entityfields],
                            );
                        }
                        if let Some(cell) = replayed
                            .fields
                            .get_mut(edict)
                            .and_then(|row| row.get_mut(field))
                        {
                            *cell = Slot::from_bits(change.bits);
                        }
                    }
                    return Ok(Some(read_state(replayed.progs, &*replayed)));
                }
                Record::Error { message, .. } => {
                    return Err(format!(
                        "the oracle stopped on an error: {}",
                        String::from_utf8_lossy(message.as_bytes())
                    ));
                }
                Record::Run { .. } | Record::Step(_) | Record::Exit { .. } => {
                    return Err("not an engine trace".to_owned());
                }
            }
        }
        Ok(None)
    }
}

/// The most differences one frame's report names (DIFF-16.4).
const SHOWN: usize = 12;

/// The differences between the oracle's state and ours, globals first, then edict by edict,
/// at most [`SHOWN`] of them; edicts past one side's end read as that side's zero state
/// (DIFF-16.3).
fn differences(theirs: &State, mine: &State) -> Vec<String> {
    let mut out: Vec<String> = differs(&theirs.globals, &mine.globals)
        .map(|at| at.describe("global"))
        .collect();
    let edicts = theirs.edicts.len().max(mine.edicts.len());
    for n in 0..edicts {
        if out.len() >= SHOWN {
            break;
        }
        let (a, b) = (theirs.edicts.get(n), mine.edicts.get(n));
        let zero_a = a.is_none().then(|| zeroed(b));
        let zero_b = b.is_none().then(|| zeroed(a));
        let (Some(a), Some(b)) = (a.or(zero_a.as_ref()), b.or(zero_b.as_ref())) else {
            continue;
        };
        let classname = a
            .iter()
            .chain(b.iter())
            .find(|f| f.name == "classname")
            .and_then(|f| match &f.value {
                QcValue::String(text) => Some(String::from_utf8_lossy(text).into_owned()),
                _ => None,
            })
            .filter(|name| !name.is_empty())
            .map_or_else(String::new, |name| format!(" ({name})"));
        out.extend(differs(a, b).map(|at| at.describe(&format!("edict {n}{classname} field"))));
    }
    out.truncate(SHOWN);
    out
}

/// `fields` with every value zero, for an edict one side has not reached.
fn zeroed(fields: Option<&Vec<NamedValue>>) -> Vec<NamedValue> {
    fields.map_or_default(|fields| {
        fields
            .iter()
            .map(|f| NamedValue {
                name: f.name.clone(),
                value: zero_of(&f.value),
            })
            .collect()
    })
}

fn zero_of(value: &QcValue) -> QcValue {
    match value {
        QcValue::Float(_) => QcValue::Float(0.0),
        QcValue::Vector(_) => QcValue::Vector([0.0; 3]),
        QcValue::String(_) => QcValue::String(Vec::new()),
        QcValue::Entity(_) => QcValue::Entity(0),
        QcValue::Field(_) => QcValue::Field(String::new()),
        QcValue::Function(_) => QcValue::Function(String::new()),
        QcValue::Number(number) => QcValue::Number(Number::from_slots(number.kind(), &[])),
        QcValue::Void => QcValue::Void,
    }
}

/// Where two value lists first differ.
struct Difference<'a> {
    name: &'a str,
    theirs: &'a QcValue,
    mine: &'a QcValue,
}

impl Difference<'_> {
    fn describe(&self, what: &str) -> String {
        format!(
            "{what} {}: id's server {:?}, qs-sim {:?}",
            self.name, self.theirs, self.mine
        )
    }
}

fn differs<'a>(
    theirs: &'a [NamedValue],
    mine: &'a [NamedValue],
) -> impl Iterator<Item = Difference<'a>> {
    theirs
        .iter()
        .zip(mine)
        .filter(|(a, b)| !same(&a.value, &b.value))
        .map(|(a, b)| Difference {
            name: &a.name,
            theirs: &a.value,
            mine: &b.value,
        })
}

/// Whether two values are the same, floats by their bits (DIFF-16.2).
fn same(a: &QcValue, b: &QcValue) -> bool {
    match (a, b) {
        (QcValue::Float(x), QcValue::Float(y)) => x.to_bits() == y.to_bits(),
        (QcValue::Vector(x), QcValue::Vector(y)) => {
            x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests;
