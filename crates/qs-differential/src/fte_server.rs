// SPDX-License-Identifier: GPL-3.0-or-later

//! Small programs in our server against FTEQW's own dedicated server.
//!
//! A vector is a QuakeC file of `docs/spec/vectors/fte-server/` that defines `test`, and beside
//! it a text file with what FTE's server printed while `test` ran. Both servers run the same
//! `progs.dat` on the same map. [`Oracle`] runs FTE's server, and [`ours`] ours.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use qc_edict::system::SystemDefs;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_sema::{Db, Dialect, FileId, ModuleInput};
use qs_bsp::{Bsp, BspLoader};
use qs_sim::{LoadOptions, MaxPlayers, World};

/// The vectors' folder.
pub const VECTORS: &str = "docs/spec/vectors/fte-server";

/// The name of the map every vector runs on.
const MAP: &str = "room";

/// The folder of the game both servers run, a mod of Quake's.
const GAME_FOLDER: &str = "vectors";
/// Quake's own folder, which has the map.
const BASE_FOLDER: &str = "id1";

/// The line before what `test` prints, and the one after it.
const BEGIN: &str = "@begin";
const END: &str = "@end";

/// How long our server may take to run `test`, in frames.
const MOST_FRAMES: u32 = 1000;
/// `maxclients`, as FTE's dedicated server starts with it.
const MOST_CLIENTS: i32 = 8;
/// How long a frame is, in seconds: 0.1 as a setting of the console has it.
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
void(string s) entry_print = #25;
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
}

impl Vector {
    /// The vectors of the repository at `root`, in the order of their names, compiled.
    ///
    /// # Errors
    ///
    /// When a file cannot be read or its program does not compile.
    pub fn all(root: &Path) -> Result<Vec<Self>, Box<dyn Error>> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(VECTORS))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "qc"))
            .collect();
        files.sort();
        let vectors = files.into_iter().map(|path| {
            let source = std::fs::read_to_string(&path)?;
            let progs = compile(&source).map_err(|error| format!("{}: {error}", path.display()))?;
            let name = path.file_stem().unwrap_or_default();
            Ok(Self {
                name: name.to_string_lossy().into_owned(),
                progs,
            })
        });
        vectors.collect()
    }

    /// What FTE's server printed for it, as recorded.
    #[must_use]
    pub fn recording(&self, root: &Path) -> PathBuf {
        root.join(VECTORS).join(format!("{}.txt", self.name))
    }
}

/// The `progs.dat` of a vector's `source`, after the system definitions and before [`ENTRY_POINTS`].
fn compile(source: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let system = format!("#pragma target fte\n{}", SystemDefs::QUAKE.defs_source());
    let files = [
        ("defs.qc", system),
        ("test.qc", source.to_owned()),
        ("entry.qc", format!("{UNUSED}{ENTRY_POINTS}")),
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
    Ok(qc_progs::write(&compiled.progs)?)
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

/// What FTE's server says as it starts, which may come between the lines of a `test`.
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

/// What our server prints while `vector`'s `test` runs on the map `bsp`.
///
/// # Errors
///
/// When the map does not load.
pub fn ours(vector: &Vector, bsp: &[u8]) -> Result<Vec<String>, Box<dyn Error>> {
    let bsp = Bsp::read(bsp, BspLoader::default())?;
    let progs = Progs::read_with(&vector.progs, ReadOptions::UNCHECKED)?;
    let options = LoadOptions {
        profile: GameProfile::new(Game::Quake, Engine::Fteqw)?,
        maxplayers: MaxPlayers::new(MOST_CLIENTS),
        settings: vec![("developer".to_owned(), "1".to_owned())],
        ..LoadOptions::default()
    };
    let mut world = World::load(&progs, MAP, &bsp, Rc::new(|_: &str| None), options)
        .map_err(|error| error.to_string())?;
    let mut printed: Vec<Vec<u8>> = Vec::new();
    for frame in 0..MOST_FRAMES {
        // The level's first frames are run while it loads.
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
    let mut lines = between(printed.iter().map(Vec::as_slice));
    lines.retain(|line| !is_of_starting(line));
    Ok(lines)
}

/// FTE's dedicated server and the folder it runs in.
#[derive(Clone, Debug)]
pub struct Oracle {
    server: PathBuf,
    base: PathBuf,
}

impl Oracle {
    /// The server program `server`, given `bsp` in the folders of a game under `work`.
    ///
    /// # Errors
    ///
    /// When the folder cannot be written.
    pub fn new(server: &Path, work: &Path, bsp: &[u8]) -> Result<Self, Box<dyn Error>> {
        let maps = work.join(BASE_FOLDER).join("maps");
        std::fs::create_dir_all(&maps)?;
        std::fs::write(maps.join(format!("{MAP}.bsp")), bsp)?;
        std::fs::create_dir_all(work.join(GAME_FOLDER))?;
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
        std::fs::write(folder.join("progs.dat"), &vector.progs)?;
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
                "+set",
                "developer",
                "1",
            ])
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
    fn an_error_of_ftes_server_is_one_line() {
        let printed = [
            "one",
            "break statement<progs.dat>",
            "     test.qc : test",
            "Server spawned.",
            "SV_Error: a bad thing",
            "of two lines",
            "Server ended",
            "later",
        ];
        assert_eq!(
            without_reports(printed.map(str::to_owned).to_vec()),
            [
                "one",
                "break statement",
                "@ended a bad thing\\nof two lines"
            ]
        );
    }

    /// Our server prints what FTE's printed for the program `name`.
    fn prints_what_ftes_printed(name: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bsp = map(&root).unwrap();
        let mut vectors = Vector::all(&root).unwrap().into_iter();
        let vector = vectors.find(|vector| vector.name == name).unwrap();
        let recorded = std::fs::read_to_string(vector.recording(&root)).unwrap();
        let recorded: Vec<&str> = recorded.lines().collect();
        assert_eq!(ours(&vector, &bsp).unwrap(), recorded, "{name}");
    }

    #[test]
    fn every_program_has_a_test() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = Vector::all(&root).unwrap().into_iter().map(|v| v.name);
        let names: Vec<String> = names.collect();
        assert_eq!(names, ["numbers", "server", "text", "words"]);
    }

    #[test]
    fn ids_builtins_do_what_ftes_do() {
        prints_what_ftes_printed("server");
    }

    // spec FTEBI-2.6: a print of more than 4094 bytes loses the rest and its line end
    // spec FTEBI-3.1: strings are joined to 65543 bytes at most
    // spec FTEBI-3.2: a character is a byte unless `utf8_enable` is on
    // spec FTEBI-3.3: `strconv`'s letters and colours, and the case of Quake's own characters
    // spec FTEBI-3.4: what `strlennocol` and `strdecolorize` leave of colours, links and styles
    // spec FTEBI-3.5: the offsets of `strncmp` and `strncasecmp`
    // spec FTEBI-3.6: `strpad` after a text and before it, and a text wider than asked
    // spec FTEBI-3.7: `chr2str` in each encoding
    // spec FTEBI-3.8: what `strreplace` and `strireplace` put in, and their longest result
    // spec FTEBI-3.9: `infoget` and `infoadd`, and what each refuses
    #[test]
    fn texts_are_what_ftes_are() {
        prints_what_ftes_printed("text");
    }

    // spec FTEBI-4.1: `ftos`'s decimal places, and id's way
    // spec FTEBI-4.2: `vtos`'s six decimal places
    // spec FTEBI-4.3: `stof` of a hexadecimal number and of a character
    // spec FTEBI-4.4: `stov` with and without quotes, and of fewer than three numbers
    // spec FTEBI-4.5: `stoh` with and without `0x`
    // spec FTEBI-4.6: some bits of a number by `itof` and `utof`
    // spec FTEBI-5.1: `anglemod` is not rounded
    // spec FTEBI-5.2: `anglesub` is from -180 to 180
    // spec FTEBI-5.3: `vectoangles` is not rounded, and its roll with a second vector
    // spec FTEBI-5.4: `vectorvectors` of a direction, and of one straight up or down
    // spec FTEBI-5.5: the system's vectors turned as they are
    // spec FTEBI-5.6: `changeyaw`, `changepitch` and `vectoyaw`, with and without `gravitydir`
    #[test]
    fn numbers_are_what_ftes_are() {
        prints_what_ftes_printed("numbers");
    }

    // spec FTEBI-10.1: the words of `tokenize`
    // spec FTEBI-10.2: the words of `tokenize_console`, and `dpcompat_console`
    // spec FTEBI-10.3: the words of `tokenizebyseparator`
    // spec FTEBI-10.4: a word counted from the last, and one that is not there
    // spec FTEBI-10.5: `argescape` of a text that `tokenize` reads back
    // spec FTEBI-10.6: a result of `sprintf` is 65535 bytes at most
    // spec FTEBI-10.7: a wrong directive ends the result and is printed
    // spec FTEBI-10.8: widths and precisions in characters, and with `#` in bytes
    #[test]
    fn words_are_what_ftes_are() {
        prints_what_ftes_printed("words");
    }
}
