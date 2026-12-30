// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEQW's builtins in our server against FTEQW's own dedicated server (FTEBI).
//!
//! A vector is a QuakeC file of `docs/spec/vectors/fte-server/` that defines `test`, and beside
//! it a text file with what FTE's server printed while `test` ran. Both servers run the same
//! `progs.dat` on the same map. [`oracle`] runs FTE's server, and [`ours`] ours.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use qc_builtins::fte::funstring::{Glyph, Marks, drawn, shown_text};
use qc_builtins::fte::system::{Host, MemorySystem};
use qc_edict::system::SystemDefs;
use qc_progs::{OpcodeSet, Progs, ReadOptions};
use qc_sema::{Db, Dialect, FileId, ModuleInput};
use qs_bsp::{Bsp, BspLoader};
use qs_bytes::unicode::Encoding;
use qs_sim::{EngineProfile, LoadOptions, MaxPlayers, World};

/// The vectors' folder.
pub const VECTORS: &str = "docs/spec/vectors/fte-server";

/// The name of the map every vector runs on.
const MAP: &str = "room";

/// The file that gives the map other entities.
const ENTITIES: &str = "maps/room.ent";

/// The folder of the game both servers run, a mod of Quake's.
const GAME_FOLDER: &str = "vectors";
/// Quake's own folder, which has the map.
const BASE_FOLDER: &str = "id1";

/// The folder of the vectors' models, and the folder of the game that they are in.
const MODELS: &str = "models";

/// The other files of the game folder that the vectors read.
const GAME_FILES: [(&str, &[u8]); 9] = [
    ("lines.txt", b"one\r\ntwo\n\nfour\0five\rsix\nlast"),
    ("both.txt", b"outside\n"),
    ("data/both.txt", b"in data\n"),
    ("secret.cfg", b"password\n"),
    ("configs/secret.cfg", b"password\n"),
    ("words/b.txt", b"bee"),
    ("words/a.txt", b"a"),
    ("words/more/c.lst", b"sea"),
    ("data/room.way", WAYPOINTS),
];

/// Waypoints of the room: the way from the first to the fifth that has fewer turns costs more, and
/// nothing leads to the last.
const WAYPOINTS: &[u8] = b"7
40 40 40 32 2
1 160 1
2 80 2
200 40 40 16 1
3 100 256
// the way round
40 200 40 0 2
3 150 4
0 80 0
300 300 100 24.5 3
4 200 0
0 300 8
1 90 0
450 450 100 40 1
3 200 16
450 370 30 8 1
3 20 0
20 500 200 0 0
";

/// The folder of the programs that the vectors' programs add.
const ADDED: &str = "added";

/// The line before what `test` prints, and the one after it.
const BEGIN: &str = "@begin";
const END: &str = "@end";

/// How long our server may take to run `test`, in frames.
const MOST_FRAMES: u32 = 1000;
/// `maxclients`, as FTE's dedicated server starts with it.
const MOST_CLIENTS: i32 = 8;
/// 0.1 as a setting of the console has it, which the vectors that watch things move set FTE's frames to.
const FRAME: f64 = 0.100_000_001_490_116_12;

/// The functions that the system definitions declare, for a program that has no use for them.
const UNUSED: &str = "
void() main = {};
void() PlayerPreThink = {};
void() PlayerPostThink = {};
void() ClientKill = {};
void() ClientConnect = {};
void() ClientDisconnect = {};
void() SetNewParms = {};
void() SetChangeParms = {};
void() PutClientInServer = {};
";

/// What every vector's program ends with: it runs `test` once the map has loaded and then stops
/// FTE's server.
const ENTRY_POINTS: &str = "
void() info_player_start = {};
void(entity e, string m) entry_setmodel = #3;
void() func_wall = { self.solid = 4; self.movetype = 7; entry_setmodel(self, self.model); };
void(string s, ...) entry_print = #0:print;
void(string s) entry_localcmd = #46;
float entry_ran;
void() StartFrame = {
	if (entry_ran)
		return;
	entry_ran = 1;
	entry_print(\"@begin\\n\");
	test();
	entry_print(\"@end\\n\");
	entry_localcmd(\"quit\\n\");
};
";

/// One vector's program.
#[derive(Clone, Debug)]
pub struct Vector {
    /// The name of its files.
    pub name: String,
    /// The `progs.dat` both servers run.
    pub progs: Vec<u8>,
    /// The entities that the map has in place of its own.
    pub entities: Option<Vec<u8>>,
    /// The programs that it may add, by the names of their files.
    pub added: Rc<[(String, Vec<u8>)]>,
}

/// A source file and the program it compiles to.
type Compiled = (PathBuf, Vec<u8>);

/// The programs in the folder `dir`, each compiled with `builtins` and `last` after its source.
fn programs(dir: &Path, builtins: &str, last: &str) -> Result<Vec<Compiled>, Box<dyn Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "qc"))
        .collect();
    files.sort();
    let compiled = files.into_iter().map(|path| {
        let source = std::fs::read_to_string(&path)?;
        let progs = compile(builtins, &source, last)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok((path, progs))
    });
    compiled.collect()
}

impl Vector {
    /// The vectors of the repository at `root`, in the order of their names, compiled.
    ///
    /// # Errors
    ///
    /// When a file cannot be read or its program does not compile.
    pub fn all(root: &Path) -> Result<Vec<Self>, Box<dyn Error>> {
        let dir = root.join(VECTORS);
        let builtins = std::fs::read_to_string(dir.join("builtins.qh"))?;
        let name_of = |path: &Path| {
            let name = path.file_stem().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let added = programs(&dir.join(ADDED), &builtins, "void() StartFrame = {};\n")?;
        let added = added.into_iter();
        let added: Rc<[(String, Vec<u8>)]> = added
            .map(|(path, progs)| (format!("{}.dat", name_of(&path)), progs))
            .collect();
        let vectors = programs(&dir, &builtins, ENTRY_POINTS)?.into_iter();
        let vectors = vectors.map(|(path, progs)| Self {
            progs,
            name: name_of(&path),
            entities: std::fs::read(path.with_extension("ent")).ok(),
            added: Rc::clone(&added),
        });
        Ok(vectors.collect())
    }

    /// What FTE's server printed for it, as recorded.
    #[must_use]
    pub fn recording(&self, root: &Path) -> PathBuf {
        root.join(VECTORS).join(format!("{}.txt", self.name))
    }
}

/// The `progs.dat` of a vector's `source` after the system definitions and `builtins`, and `last` after it.
fn compile(builtins: &str, source: &str, last: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let system = format!("#pragma target fte\n{}", SystemDefs::QUAKE.defs_source());
    let files = [
        ("defs.qc", system),
        ("builtins.qh", builtins.to_owned()),
        ("test.qc", source.to_owned()),
        ("entry.qc", format!("{UNUSED}{last}")),
    ];
    let names = files.each_ref().map(|(name, _)| *name);
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let mut input = ModuleInput::default();
    for (number, (name, text)) in files.into_iter().enumerate() {
        let id = FileId::new(number);
        db.set_file(id, PathBuf::from(name), text.into_bytes());
        input.compiled.push(id);
    }
    let name_of = |id: FileId| names.get(id.index()).map_or_default(ToString::to_string);
    let compiled = qc_codegen::compile_module(&mut db, &input, name_of)
        .map_err(|error| format!("{error:?}"))?;
    Ok(qc_progs::write(&compiled.progs).map_err(|error| format!("{error:?}"))?)
}

/// The vectors' map, compiled.
///
/// # Errors
///
/// When the map cannot be read or does not compile.
pub fn map(root: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let text = std::fs::read(root.join(VECTORS).join(format!("{MAP}.map")))?;
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&text, None)
        .map_err(|error| format!("{error:?}"))?;
    Ok(compiled.bsp)
}

/// The lines `printed` has between [`BEGIN`] and [`END`], or to its end when `test` did not
/// return.
fn between<'a>(printed: impl Iterator<Item = &'a [u8]>) -> Vec<String> {
    printed
        .skip_while(|line| *line != BEGIN.as_bytes())
        .skip(1)
        .take_while(|line| *line != END.as_bytes())
        .filter(|line| !line.is_empty())
        .map(|line| line.escape_ascii().to_string())
        .collect()
}

/// The line for a server that ended while `test` ran, before FTE's message.
const ENDED: &str = "@ended ";

/// What FTE's server says once its first frames have run, which a `test` that sleeps lasts longer than.
const STARTED: [&str; 3] = [
    "Server spawned.",
    "Exe: ",
    "======== Quake Initialized ========",
];

fn is_of_starting(line: &str) -> bool {
    STARTED.iter().any(|said| line.starts_with(said))
}

/// What FTE prints for `break`.
const BREAK: &str = "break statement";

/// FTE's `lines` as ours are: an error that ended the server is one line, [`ENDED`] and the message.
/// FTE also prints which functions ran, after a warning too, and that it wrote a core dump.
fn without_reports(mut lines: Vec<String>) -> Vec<String> {
    const ERROR: &str = "SV_Error: ";
    let ended = lines.iter().position(|line| line.starts_with(ERROR));
    let report = ended.map(|at| lines.split_off(at));
    for line in &mut lines {
        // `break` ends no line, so the first function that ran follows on the same one.
        if let Some(message) = line.strip_prefix(BREAK) {
            let ran = message == "<progs.dat>" || message.starts_with(' ');
            if ran {
                line.truncate(BREAK.len());
            }
        }
    }
    lines.retain(|line| {
        let ran = line.starts_with(' ')
            && line
                .split_once(" : ")
                .is_some_and(|(_, name)| !name.contains(' '));
        !ran && !line.starts_with("COM_WriteFile: ")
            && !is_of_starting(line)
            && line != "<progs.dat>"
            && line != "<NO STACK>"
            && !line.starts_with("    ")
    });
    if let Some(report) = report {
        let message: Vec<&str> = report
            .iter()
            .map(|line| line.strip_prefix(ERROR).unwrap_or(line))
            .take_while(|line| *line != "Server ended")
            .filter(|line| !line.is_empty())
            .collect();
        lines.push(format!("{ENDED}{}", message.join("\\n")));
    }
    lines
}

/// What our server prints while `vector`'s `test` runs on the map `bsp`, with the models of the
/// repository at `root`.
///
/// # Errors
///
/// When the map does not load.
pub fn ours(vector: &Vector, bsp: &[u8], root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let bsp = Bsp::read(bsp, BspLoader::default()).map_err(|error| format!("{error:?}"))?;
    let progs = Progs::read_with(&vector.progs, ReadOptions::UNCHECKED)
        .map_err(|error| format!("{error:?}"))?;
    let mut files = GAME_FILES.to_vec();
    files.extend(vector.entities.as_deref().map(|text| (ENTITIES, text)));
    files.extend(vector.added.iter().map(|(name, progs)| (&**name, &**progs)));
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        maxplayers: MaxPlayers::new(MOST_CLIENTS),
        system: Host::new(Rc::new(MemorySystem::new(GAME_FOLDER.as_bytes(), &files))),
        ..LoadOptions::default()
    };
    let vectors = root.join(VECTORS);
    let models = move |name: &str| {
        let is_model = Path::new(name).starts_with(MODELS);
        is_model.then(|| std::fs::read(vectors.join(name)).ok())?
    };
    let mut world = World::load(&progs, MAP, &bsp, Rc::new(models), options)
        .map_err(|error| error.to_string())?;
    let mut printed: Vec<Vec<u8>> = Vec::new();
    for frame in 0..MOST_FRAMES {
        // FTEBI-30.1: the level's first frames are run while it loads.
        let ended = if frame == 0 {
            world.settle(&progs)
        } else {
            world.frame(&progs, FRAME)
        };
        printed.extend(world.take_console_output());
        if let Err(error) = ended {
            let error = error.to_string();
            let message = error
                .split_once(": ")
                .map_or(error.as_str(), |(_, said)| said);
            printed.push(format!("{ENDED}{}", message.trim()).into_bytes());
            break;
        }
        if printed.iter().any(|line| line == END.as_bytes()) {
            break;
        }
    }
    for line in &mut printed {
        *line = without_colours(line);
    }
    let mut lines = between(printed.iter().map(Vec::as_slice));
    lines.retain(|line| !is_of_starting(line));
    Ok(lines)
}

/// `line` as FTE's server writes it to a terminal, without the marks that colour it.
fn without_colours(line: &[u8]) -> Vec<u8> {
    let room = line.len().saturating_add(2);
    let glyphs = Glyph::PLAIN.parse(line, room, Marks::Read, Encoding::Quake);
    shown_text(&drawn(&glyphs), room, Encoding::Quake)
}

/// FTE's dedicated server and the folder it runs in.
#[derive(Clone, Debug)]
pub struct Oracle {
    server: PathBuf,
    base: PathBuf,
}

impl Oracle {
    /// The server program `server`, given `bsp` and the models of the repository at `root` in the
    /// folders of a game under `work`.
    ///
    /// # Errors
    ///
    /// When the folder cannot be written.
    pub fn new(
        server: &Path,
        work: &Path,
        bsp: &[u8],
        root: &Path,
    ) -> Result<Self, Box<dyn Error>> {
        let maps = work.join(BASE_FOLDER).join("maps");
        std::fs::create_dir_all(&maps)?;
        std::fs::write(maps.join(format!("{MAP}.bsp")), bsp)?;
        let models = work.join(GAME_FOLDER).join(MODELS);
        std::fs::create_dir_all(&models)?;
        for file in std::fs::read_dir(root.join(VECTORS).join(MODELS))? {
            let file = file?;
            std::fs::copy(file.path(), models.join(file.file_name()))?;
        }
        // FTE knows a folder is Quake's by `id1/pak0.pak` or this file, which it runs at the start.
        std::fs::write(work.join(BASE_FOLDER).join("quake.rc"), "")?;
        Ok(Self {
            server: std::fs::canonicalize(server)?,
            base: std::fs::canonicalize(work)?,
        })
    }

    /// What FTE's server prints while `vector`'s `test` runs.
    ///
    /// The server opens no connection and tells no master server of itself: `sv_public` is
    /// -1 and `net_enabled` 0.
    ///
    /// # Errors
    ///
    /// When the server cannot run, or printed nothing of `test`'s.
    pub fn run(&self, vector: &Vector) -> Result<Vec<String>, Box<dyn Error>> {
        let folder = self.base.join(GAME_FOLDER);
        // What the last vector wrote is there.
        for left in ["data", "configs", "words", "maps"] {
            let left = folder.join(left);
            if left.is_dir() {
                std::fs::remove_dir_all(left)?;
            }
        }
        let entities = vector.entities.as_deref().map(|text| (ENTITIES, text));
        let added = vector.added.iter().map(|(name, progs)| (&**name, &**progs));
        for (name, bytes) in GAME_FILES.into_iter().chain(entities).chain(added) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap_or(&folder))?;
            std::fs::write(path, bytes)?;
        }
        std::fs::write(folder.join("progs.dat"), &vector.progs)?;
        // A dedicated server of FTE's starts in deathmatch, which leaves out most of what a map has.
        let play: &[&str] = match vector.entities {
            Some(_) => &["+set", "deathmatch", "0"],
            None => &[],
        };
        let done = Command::new(&self.server)
            .current_dir(&self.base)
            .arg("-basedir")
            .arg(&self.base)
            .args([
                "-nohome",
                "-game",
                GAME_FOLDER,
                "+set",
                "sv_public",
                "-1",
                "+set",
                "net_enabled",
                "0",
            ])
            .args(play)
            .args(["+map", MAP])
            .stdin(Stdio::null())
            .output()?;
        let printed = [done.stdout, done.stderr].concat();
        let lines = || printed.split(|byte| *byte == b'\n');
        if !lines().any(|line| line == BEGIN.as_bytes()) {
            let text = String::from_utf8_lossy(&printed).into_owned();
            return Err(format!("{}: `test` did not run:\n{text}", vector.name).into());
        }
        Ok(without_reports(between(lines())))
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed read fails the test"
    )]

    use super::*;

    #[test]
    fn our_server_prints_what_ftes_printed() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bsp = map(&root).unwrap();
        for vector in Vector::all(&root).unwrap() {
            let recorded = std::fs::read_to_string(vector.recording(&root)).unwrap();
            let recorded: Vec<&str> = recorded.lines().collect();
            assert_eq!(
                ours(&vector, &bsp, &root).unwrap(),
                recorded,
                "{}",
                vector.name
            );
        }
    }
}
