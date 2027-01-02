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

use qc_builtins::system::Host;
use qc_edict::system::SystemDefs;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_sema::{Db, Dialect, FileId, ModuleInput};
use qs_bsp::{Bsp, BspLoader};
use qs_bytes::crc::crc_block;
use qs_sim::{FteStart, GameFolder, LoadOptions, MaxPlayers, World, add_engine_fields};
use qs_vfs::{StdFs, Vfs};

/// The vectors' folder.
pub const VECTORS: &str = "docs/spec/vectors/fte-server";

/// The name of the map every vector runs on.
const MAP: &str = "room";

/// The file that gives the map other entities, in the game's folder.
const ENTITIES: &str = "maps/room.ent";

/// The folder of the game both servers run, a mod of Quake's.
const GAME_FOLDER: &str = "vectors";
/// Quake's own folder, which has the map.
const BASE_FOLDER: &str = "id1";

/// The folder of the vectors' models, and the folder of the game that they are in.
const MODELS: &str = "models";

/// The file of the program that both servers run.
const PROGRAM: &str = "progs.dat";

/// The files of the game's folder that the vectors read.
const GAME_FILES: [(&str, &[u8]); 8] = [
    ("lines.txt", b"one\r\ntwo\n\nfour\0five\rsix\nlast"),
    ("both.txt", b"outside\n"),
    ("data/both.txt", b"in data\n"),
    ("secret.cfg", b"password\n"),
    ("configs/secret.cfg", b"password\n"),
    ("words/b.txt", b"bee"),
    ("words/a.txt", b"a"),
    ("words/more/c.lst", b"sea"),
];
/// The folders of those files, in which a vector may leave its own.
const FILE_FOLDERS: [&str; 4] = ["data", "configs", "words", "maps"];

/// The folder of the programs that the vectors' programs add.
const ADDED: &str = "added";

/// What an added program's file ends with.
const NO_ENTRY_POINT: &str = "void() StartFrame = {};\n";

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

/// What a vector's program may use to go on after `test` returns. `test_frame` runs at the start of
/// each later frame for as long as `test_frames` is not 0.
const LATER_FRAMES: &str = "
float test_frames;
var void() test_frame;
";

/// What every vector's program ends with: it runs `test` once the map has loaded, then the later
/// frames that `test` asks for, and then stops FTE's server.
const ENTRY_POINTS: &str = "
void() info_player_start = {};
void(entity e, string m) entry_setmodel = #3;
void() func_wall = { self.solid = 4; self.movetype = 7; entry_setmodel(self, self.model); };
void(string s) entry_print = #25;
void(string s) entry_localcmd = #46;
float entry_ran, entry_done;
void() StartFrame = {
	if (entry_done)
		return;
	if (entry_ran)
		test_frame();
	else
	{
		entry_ran = 1;
		entry_print(\"@begin\\n\");
		test();
	}
	if (test_frames)
		return;
	entry_done = 1;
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
    /// The entities that the map has in place of its own, when the vector has some.
    pub entities: Option<Vec<u8>>,
    /// The programs that it may add, by the names of their files.
    pub added: Rc<[(String, Vec<u8>)]>,
}

/// A source file and the program it compiles to.
type Compiled = (PathBuf, Vec<u8>);

/// The programs in the folder `folder`, in the order of their names, each compiled with `last` after
/// its source.
fn programs(folder: &Path, last: &str) -> Result<Vec<Compiled>, Box<dyn Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "qc"))
        .collect();
    files.sort();
    let compiled = files.into_iter().map(|path| {
        let source = std::fs::read_to_string(&path)?;
        let progs =
            compile(&source, last).map_err(|error| format!("{}: {error}", path.display()))?;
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
        let folder = root.join(VECTORS);
        let name_of = |path: &Path| {
            let name = path.file_stem().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let added = programs(&folder.join(ADDED), NO_ENTRY_POINT)?.into_iter();
        let added: Rc<[(String, Vec<u8>)]> = added
            .map(|(path, progs)| (format!("{}.dat", name_of(&path)), progs))
            .collect();
        let vectors = programs(&folder, ENTRY_POINTS)?.into_iter();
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

/// The `progs.dat` of a vector's `source`, after the system definitions and before `last`.
fn compile(source: &str, last: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let system = format!(
        "#pragma target fte\n{}{LATER_FRAMES}",
        SystemDefs::QUAKE.defs_source()
    );
    let files = [
        ("defs.qc", system),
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
    Ok(qc_progs::write(&compiled.progs)?)
}

/// What every vector plays in: the map, compiled, and the folder of the models.
#[derive(Clone, Debug)]
pub struct Room {
    bsp: Vec<u8>,
    models: PathBuf,
}

impl Room {
    /// The room of the vectors of the repository `root`.
    ///
    /// # Errors
    ///
    /// When the map cannot be read or does not compile.
    pub fn new(root: &Path) -> Result<Self, Box<dyn Error>> {
        let vectors = root.join(VECTORS);
        let text = std::fs::read(vectors.join(format!("{MAP}.map")))?;
        let compiled = qs_map_bsp::Compiler::default()
            .compile(&text, None)
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            bsp: compiled.bsp,
            models: vectors.join(MODELS),
        })
    }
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
const STARTED: [&str; 6] = [
    "Server spawned.",
    "Exe: ",
    "======== Quake Initialized ========",
    "gibfiltr.cfg file was not found.",
    "impfiltr.cfg not found.",
    "Updated needpass.",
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

/// The folder of a game that one of the servers plays.
#[derive(Clone, Debug)]
struct Folders {
    base: PathBuf,
}

impl Folders {
    /// The game in the folder `base`, with the map and the models of `room`.
    fn new(base: &Path, room: &Room) -> Result<Self, Box<dyn Error>> {
        let maps = base.join(BASE_FOLDER).join("maps");
        std::fs::create_dir_all(&maps)?;
        std::fs::write(maps.join(format!("{MAP}.bsp")), &room.bsp)?;
        let models = base.join(GAME_FOLDER).join(MODELS);
        std::fs::create_dir_all(&models)?;
        for file in std::fs::read_dir(&room.models)? {
            let file = file?;
            std::fs::copy(file.path(), models.join(file.file_name()))?;
        }
        // FTE knows a folder is Quake's by `id1/pak0.pak` or this file, which it runs at the start.
        std::fs::write(base.join(BASE_FOLDER).join("quake.rc"), "")?;
        Ok(Self {
            base: std::fs::canonicalize(base)?,
        })
    }

    /// Takes away what the last vector wrote, and gives `vector` its program and its files.
    fn set_out(&self, vector: &Vector) -> Result<(), Box<dyn Error>> {
        let folder = self.base.join(GAME_FOLDER);
        for left in FILE_FOLDERS.map(|name| folder.join(name)) {
            if left.is_dir() {
                std::fs::remove_dir_all(left)?;
            }
        }
        for name in FILE_FOLDERS {
            std::fs::create_dir_all(folder.join(name))?;
        }
        std::fs::create_dir_all(folder.join("words/more"))?;
        let program: (&str, &[u8]) = (PROGRAM, &vector.progs);
        let entities = vector.entities.as_deref().map(|text| (ENTITIES, text));
        let added = vector.added.iter().map(|(name, progs)| (&**name, &**progs));
        let files = GAME_FILES.into_iter().chain([program]);
        for (name, bytes) in files.chain(entities).chain(added) {
            std::fs::write(folder.join(name), bytes)?;
        }
        Ok(())
    }

    /// The game's files, as the preview host finds them.
    fn files(&self) -> Rc<Vfs<StdFs>> {
        let words = ["-game", GAME_FOLDER];
        Rc::new(Vfs::fteqw(StdFs, &words, &self.base.to_string_lossy()))
    }
}

/// What our server prints while `vector`'s `test` runs in `room`, in a game that is laid out in the
/// folder `work`.
///
/// # Errors
///
/// When the folder cannot be written, or the map does not load.
pub fn ours(vector: &Vector, room: &Room, work: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let folders = Folders::new(work, room)?;
    folders.set_out(vector)?;
    let files = folders.files();
    let mut settings = FteStart::new(&files, &[]).settings();
    // The manifest's commands for Quake are for the host's console, which is not here.
    let set = [
        ("com_parseutf8", "0"),
        ("sv_bigcoords", ""),
        ("developer", "1"),
    ];
    settings.extend(set.map(|(name, text)| (name.to_owned(), text.to_owned())));
    let bsp = Bsp::read(&room.bsp, BspLoader::default())?;
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw)?;
    let program = add_engine_fields(vector.progs.clone(), profile);
    let progs = Progs::read_with(&program, ReadOptions::UNCHECKED)?;
    let options = LoadOptions {
        program_file: PROGRAM.to_owned(),
        program_crc: Some(crc_block(&vector.progs)),
        profile,
        maxplayers: MaxPlayers::new(MOST_CLIENTS),
        settings,
        system: Some(Host::Given(Rc::new(GameFolder::new(Rc::clone(&files))))),
        ..LoadOptions::default()
    };
    let read = move |name: &str| Some(files.load(name.as_bytes()).ok()??.into_bytes());
    let mut world = World::load(&progs, MAP, &bsp, Rc::new(read), options)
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
    for line in &mut lines {
        *line = without_colours(line);
    }
    lines.retain(|line| !is_of_starting(line));
    Ok(lines)
}

/// `line` without the marks that colour it: `^&` and a character for each of two colours, `^` and a
/// digit, and `^b`. FTE's server does not write them to its standard output.
fn without_colours(line: &str) -> String {
    let mut parts = line.split('^');
    let mut text = parts.next().unwrap_or_default().to_owned();
    let is_colour = |letter: char| letter == '-' || letter.is_ascii_hexdigit();
    for part in parts {
        let pair = part.strip_prefix('&').and_then(|pair| {
            let (colours, after) = pair.split_at_checked(2)?;
            colours.chars().all(is_colour).then_some(after)
        });
        let one = || part.strip_prefix(|mark: char| mark == 'b' || mark.is_ascii_digit());
        match pair.or_else(one) {
            Some(after) => text.push_str(after),
            None => {
                text.push('^');
                text.push_str(part);
            }
        }
    }
    text
}

/// FTE's dedicated server and the folder it runs in.
#[derive(Clone, Debug)]
pub struct Oracle {
    server: PathBuf,
    folders: Folders,
}

impl Oracle {
    /// The server program `server`, given `room` in the folders of a game under `work`.
    ///
    /// # Errors
    ///
    /// When the folder cannot be written.
    pub fn new(server: &Path, work: &Path, room: &Room) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            server: std::fs::canonicalize(server)?,
            folders: Folders::new(work, room)?,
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
        self.folders.set_out(vector)?;
        let base = &self.folders.base;
        // A dedicated server of FTE's starts in deathmatch, which leaves out most of what a map has.
        let play: &[&str] = match vector.entities {
            Some(_) => &["+set", "deathmatch", "0"],
            None => &[],
        };
        let done = Command::new(&self.server)
            .current_dir(base)
            .arg("-basedir")
            .arg(base)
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

    #[test]
    fn a_line_loses_its_colours_and_no_other_mark() {
        let marked = "^&C0one ^&-F^&0-two ^&zzthree ^b^3four ^five ^&";
        assert_eq!(without_colours(marked), "one two ^&zzthree four ^five ^&");
    }

    /// Our server prints what FTE's printed for the program `name`.
    fn prints_what_ftes_printed(name: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let room = Room::new(&root).unwrap();
        let mut vectors = Vector::all(&root).unwrap().into_iter();
        let vector = vectors.find(|vector| vector.name == name).unwrap();
        let recorded = std::fs::read_to_string(vector.recording(&root)).unwrap();
        let recorded: Vec<&str> = recorded.lines().collect();
        let work = format!("qs-fte-server-{name}-{}", std::process::id());
        let work = std::env::temp_dir().join(work);
        let printed = ours(&vector, &room, &work).unwrap();
        std::fs::remove_dir_all(&work).unwrap();
        assert_eq!(printed, recorded, "{name}");
    }

    #[test]
    fn every_program_has_a_test() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = Vector::all(&root).unwrap().into_iter().map(|v| v.name);
        let names: Vec<String> = names.collect();
        assert_eq!(
            names,
            [
                "addons",
                "bots",
                "checking",
                "commands",
                "digests",
                "engine",
                "entities",
                "extensions",
                "files",
                "hits",
                "lists",
                "memory",
                "models",
                "moves",
                "numbers",
                "physics",
                "player",
                "programs",
                "server",
                "settings",
                "skeletons",
                "slots",
                "sounds",
                "spawning",
                "stores",
                "surfaces",
                "text",
                "walking",
                "words"
            ]
        );
    }

    #[test]
    fn ids_builtins_do_what_ftes_do() {
        prints_what_ftes_printed("server");
    }

    // spec FTEBI-38.5: the program is asked about a line that the console does not know
    // spec FTEBI-39.3, FTEBI-39.4, FTEBI-39.5: what the program gives the console is done at once
    // spec FTEBI-39.8: FTE's commands for settings and for the server's own keys
    #[test]
    fn the_console_does_what_ftes_does() {
        prints_what_ftes_printed("commands");
    }

    // spec FTEBI-13.1, FTEBI-13.2, FTEBI-13.3, FTEBI-13.6: digests of texts and of memory
    // spec FTEBI-13.4, FTEBI-13.5: bytes written as text, and read back
    #[test]
    fn the_digests_are_ftes() {
        prints_what_ftes_printed("digests");
    }

    // spec FTEBI-2.2: the lists have room for more names than id's
    // spec FTEBI-30.2, FTEBI-30.3: names that are added, and names that are no names
    // spec FTEBI-30.4, FTEBI-30.5: numbers of names and names of numbers
    // spec FTEBI-30.6, FTEBI-30.7: the models of weapons, and effects
    // spec FTEBI-31.3, FTEBI-31.4: sizes and models that the program gives
    // spec FTEBI-32.1, FTEBI-32.3, FTEBI-32.4, FTEBI-32.5, FTEBI-32.6, FTEBI-32.7: light styles
    #[test]
    fn the_lists_are_ftes() {
        prints_what_ftes_printed("lists");
    }

    // spec FTEBI-23.1: a sound that is not in the list
    // spec FTEBI-24.8, FTEBI-24.11: a client that is none, and numbers that do not fit
    // spec FTEBI-26.1, FTEBI-26.6, FTEBI-26.7, FTEBI-26.8: what the console says of sounds
    #[test]
    fn the_sounds_are_ftes() {
        prints_what_ftes_printed("sounds");
    }

    // spec FTEBI-33.1, FTEBI-33.2, FTEBI-33.3, FTEBI-33.4, FTEBI-33.5, FTEBI-33.6, FTEBI-33.7
    // spec FTEBI-34.1, FTEBI-34.2, FTEBI-34.3, FTEBI-34.4, FTEBI-34.5, FTEBI-34.6, FTEBI-34.7
    // spec FTEBI-34.8, FTEBI-34.9, FTEBI-35.1, FTEBI-35.3, FTEBI-35.5: the program's own bots
    #[test]
    fn the_clients_slots_are_ftes() {
        prints_what_ftes_printed("slots");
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

    // spec FTEBI-14.1: `strftime` with nothing to convert, and the lengths of some dates
    // spec FTEBI-14.2: the clocks of `gettime`, and the one without a parameter
    // spec FTEBI-14.3: functions by name, one that a global holds, and `timeofday`
    // spec FTEBI-14.4: no request is made, and the addresses of the game's own server
    // spec FTEBI-14.6: `error` for a developer, and one that ends the server
    // spec FTEBI-14.7: the builtins that do nothing
    // spec FTEBI-14.8: a value in a text, and the longest text that has room for it
    #[test]
    fn the_engine_answers_as_ftes_does() {
        prints_what_ftes_printed("engine");
    }

    // spec FTEBI-15.1: the numbers of new entities
    // spec FTEBI-15.3: `find`, `findfloat` and `findflags`, and a field that is not set
    // spec FTEBI-15.4: the order of a chain, and the field that links it
    // spec FTEBI-15.5: `find_list` by each type, and a type that it does not know
    // spec FTEBI-15.6: both ways that `findradius` measures, and what it passes over
    // spec FTEBI-15.7: `respawnedict` of an entity in use, and of a free one
    // spec FTEBI-15.8: what `entityprotection` gives back
    // spec FTEBI-15.9: what a removed entity keeps
    // spec FTEBI-15.10: a copy of every field, to a new entity and to an old one
    // spec FTEBI-15.11: the triggers that an entity is in, and one that is moved there
    // spec FTEBI-16.1: a field by its place, and a place past the end
    // spec FTEBI-16.2: the text of a value of each type
    // spec FTEBI-16.3: a value of each type from a text, and names that nothing has
    // spec FTEBI-16.4: numbers in octal and hexadecimal, and with letters after them
    // spec FTEBI-16.5: an entity as text
    // spec FTEBI-16.6: an entity from text, and texts that have none
    // spec FTEBI-16.7: the fields that count as not set
    #[test]
    fn entities_are_what_ftes_are() {
        prints_what_ftes_printed("entities");
    }

    // spec FTEBI-36.1: every extension that FTE has, and a name in any case
    // spec FTEBI-36.2: the extensions that need a client or a setting
    // spec FTEBI-36.3: the setting of an extension, and the one that is empty from the start
    // spec FTEBI-36.4: a builtin that gets a number, or does not
    // spec FTEBI-36.5: functions that are builtins, and some that are not
    // spec FTEBI-36.6: a builtin that does nothing
    #[test]
    fn the_engine_has_what_ftes_has() {
        prints_what_ftes_printed("extensions");
    }

    // spec FTEBI-19.1: the numbers of programs, before a name too
    // spec FTEBI-19.2: `externvalue` of globals, their addresses and a function
    // spec FTEBI-19.3: `externset` of each type, and of a part of a vector
    // spec FTEBI-19.4: the parameters of a called function, and of `MissingFunc`
    // spec FTEBI-19.5: words that are watched, and addresses that are none
    // spec FTEVM-22.1: a new word is watched in place of the last
    // spec FTEVM-22.2: a change is told of with the function that made it
    #[test]
    fn functions_and_globals_are_reached_by_name() {
        prints_what_ftes_printed("programs");
    }

    // spec FTEBI-6.1: the handles of `buf_create`, and one given out again
    // spec FTEBI-6.2: where `bufstr_add` and `bufstr_set` put a text
    // spec FTEBI-6.3: `buf_implode` of a buffer with empty places
    // spec FTEBI-6.4: `buf_sort` by all of a text and by its first byte
    // spec FTEBI-6.5: each way that `bufstr_find` compares
    // spec FTEBI-6.6: the names that `buf_cvarlist` finds
    // spec FTEBI-7.1: the handles of `hash_createtab`, and a name that is not there
    // spec FTEBI-7.2: a new value, and names in another case
    // spec FTEBI-7.3: several values of one name
    // spec FTEBI-7.4: what `hash_delete` gives
    // spec FTEBI-7.5: the order of `hash_getkey`
    // spec FTEBI-7.6: table 0 has texts
    #[test]
    fn stores_are_what_ftes_are() {
        prints_what_ftes_printed("stores");
    }

    // spec FTEBI-2.1: FTE's first values
    // spec FTEBI-2.8: a setting by its second name
    // spec FTEBI-8.1: a setting that its first use makes, and the names that none can have
    // spec FTEBI-8.2: a name in any case, and the numbers that `cvar_setf` writes
    // spec FTEBI-8.3: what `registercvar` reads and gives
    // spec FTEBI-8.4: the bits of `cvar_type`, and a private setting
    // spec FTEBI-8.5: the names that stand for a builtin
    // spec FTEBI-8.6: the settings that are only the player's, and those that no program reads
    // spec FTEBI-8.7: a setting that nothing sets
    #[test]
    fn settings_are_what_ftes_are() {
        prints_what_ftes_printed("settings");
    }

    // spec FTEBI-9.1: new memory, a block that grows, and no memory
    // spec FTEBI-9.2: a temporary string that grows, and one that has too few bytes
    // spec FTEBI-9.3: an offset that is checked but not used
    // spec FTEBI-9.4: `memcpy` over its own bytes, and the sign of `memcmp`
    // spec FTEBI-9.5: the offsets that `memptradd` refuses
    // spec FTEBI-9.6: `memgetval` and `memsetval` by words, and outside memory
    // spec FTEBI-9.7: `memstrsize` in bytes
    #[test]
    fn memory_is_what_ftes_is() {
        prints_what_ftes_printed("memory");
    }

    // spec FTEBI-11.1: which file a name is, and the names that are refused
    // spec FTEBI-11.2: a `.cfg` file is read in `data/` only
    // spec FTEBI-11.3: the handles and the modes of `fopen`
    // spec FTEBI-11.4: the lines of `fgets`, and its bytes 0
    // spec FTEBI-11.5: a file is written when it is closed
    // spec FTEBI-11.6: `frename` and the refusals of `fcopy`
    // spec FTEBI-11.8: `fexists`, `rmtree` and `whichpack`
    // spec FTEBI-11.9: `fseek` and `fsize`
    // spec FTEBI-11.10: `fread` and `fwrite`
    // spec FTEBI-11.11: a file in the program's memory
    // spec FTEBI-11.12: a buffer's lines from a file and to one
    // spec FTEBI-12.1: the handles of `search_begin`, and the patterns that are refused
    // spec FTEBI-12.2: patterns of folders
    // spec FTEBI-12.3: several patterns, and a path that is found again
    // spec FTEBI-12.4: a number that the search has no file for
    #[test]
    fn files_are_what_ftes_are() {
        prints_what_ftes_printed("files");
    }

    // spec FTEBI-21.1: the bits of what fills a place
    // spec FTEBI-21.2: the hull of a box, and how far before a wall it stops
    // spec FTEBI-21.3: a move through water, and out of it
    // spec FTEBI-21.4, PRULE-2.23: a brush model that is turned
    // spec FTEBI-21.6: where a linked entity's box is
    // spec FTEBI-21.7, PRULE-2.25: the triggers that a mover is in, the last linked first
    // spec FTEBI-21.8: a brush model that is water, and a corpse
    // spec FTEBI-21.9: the contents that stop a mover
    // spec FTEBI-21.10, PRULE-2.20: what does not stop a move, and its kinds
    // spec FTEBI-21.11, PRULE-2.21: the nearest of two
    // spec FTEBI-21.12: holes in a wall
    // spec FTEBI-21.13: triggers, everything, a chain, and one entity alone
    // spec FTEBI-21.14: the contents of brush models
    // spec FTEBI-21.66: a line for the world, which meets what nothing owns
    // spec FTEBI-22.1: `traceline` and `tracebox`
    // spec FTEBI-22.2: what a move did
    // spec FTEBI-22.3: `pointcontents` and `pointcontentsmask`
    #[test]
    fn moves_are_what_ftes_are() {
        prints_what_ftes_printed("moves");
    }

    // spec FTEBI-21.17: what each `movetype` does, one that the engine does not know too
    // spec FTEBI-21.18: a function of the program in place of the engine's move
    // spec FTEBI-21.19: a speed that is too high, held both ways
    // spec FTEBI-21.20: an entity that thinks again in a frame, and a setting that stops it
    // spec FTEBI-21.21: a flying and a sliding entity through a portal
    // spec FTEBI-21.22: a slide into a corner
    // spec FTEBI-21.23: a missile and what it meets, and a swimmer that stays in the water
    // spec FTEBI-21.24: an entity that follows another that has turned
    // spec FTEBI-21.25: into a liquid, with `contentstransition` and without
    // spec FTEBI-21.26: what is thrown lands, and what bounces goes on
    // spec FTEBI-21.27: what stands falls and thinks
    // spec FTEBI-21.28: a chain of two, one of which turns
    // spec FTEBI-21.29: `tracetoss` past an entity, and for 200 steps
    // spec FTEBI-21.30: a door that stops at its think, and one that its think moves
    // spec FTEBI-21.31: a push that takes an entity along, and one that is blocked
    // spec FTEBI-21.32: a push that turns what is on the pusher
    // spec FTEBI-21.33, PRULE-2.8: what does not stop a pusher
    // spec FTEBI-21.64: `pushmove`
    // spec FTEBI-21.65: `newmis`, and the setting that stops it
    // spec PRULE-2.4: gravity along x, by half
    // spec PRULE-2.5: what moves off the ground leaves it
    // spec PRULE-2.6: `bouncefactor` and `bouncestop`
    // spec PRULE-2.9: a pusher's think that moves and turns it
    // spec PRULE-2.11: a slide against two walls
    // spec PRULE-2.12: a swimmer out of water
    // spec PRULE-2.16: the movetypes that FTE adds
    // spec PRULE-2.19: a portal turns the speed
    // spec PRULE-2.28: a touch has the trace
    // spec PRULE-2.29: a place is rounded once
    #[test]
    fn things_move_as_ftes_do() {
        prints_what_ftes_printed("physics");
    }

    // spec FTEBI-21.34: a stuck bot goes back, or up to the nearest place that is free
    // spec FTEBI-21.35, PRULE-2.14: a ladder with a wall behind it, and the water of the map
    // spec FTEBI-21.36: what falls, and what does not in water, on a ladder and out of water
    // spec FTEBI-21.37, PRULE-2.13: stairs, in the air too by a setting, and a wall that it looks at
    // spec FTEBI-21.38: the velocity that the frame gives it, its punch and its lean
    // spec FTEBI-21.39: friction at an edge
    #[test]
    fn the_frames_move_a_bot_as_ftes_do() {
        prints_what_ftes_printed("bots");
    }

    // spec FTEBI-21.46: `runstandardplayerphysics`, with the settings of a client's last command
    // spec FTEBI-21.48: stuck in a block, and beside it
    // spec FTEBI-21.49: flying, passing through walls and standing still
    // spec FTEBI-21.50, FTEBI-21.51: walls, corners and stairs, with each setting for them
    // spec FTEBI-21.52, FTEBI-21.54: friction by its settings, and turning in the air
    // spec FTEBI-21.53: jumps, held and again, and out of water and down a ladder
    // spec FTEBI-21.55: standing on a wall
    // spec PRULE-2.26, PRULE-2.27: the move and its settings
    #[test]
    fn a_player_moves_as_ftes_does() {
        prints_what_ftes_printed("player");
    }

    // spec FTEBI-22.1: the steps trace as a program's `tracebox` does
    // spec FTEBI-22.4: `droptofloor` along `gravitydir`, and of what is stuck
    // spec FTEBI-22.5: `checkbottom` on the floor, over an edge, and on a wall
    // spec FTEBI-22.6: steps up and down a stair, over an edge, in the air and in water
    // spec FTEBI-22.7: `walkmove` with and without the trace, `walkmovedist` and `movestep`
    // spec FTEBI-22.8: a monster that has to turn first
    // spec FTEBI-22.9: `movetogoal` next to the goal, in the air and stuck
    // spec PRULE-2.30: a monster's step
    #[test]
    fn monsters_step_as_ftes_do() {
        prints_what_ftes_printed("walking");
    }

    // spec FTEBI-49.3: the first entity is the world, and each later one a new entity
    // spec FTEBI-49.4: how the names and values of an entity are read
    // spec FTEBI-49.6: which entities the settings leave out
    // spec FTEBI-49.7: the functions that run for an entity, and the text that it has
    // spec FTEBI-49.8: classes that need no function
    // spec FTEBI-49.9: the world's angles once the entities have been spawned
    #[test]
    fn a_level_starts_as_ftes_does() {
        prints_what_ftes_printed("spawning");
    }

    // spec FTEVM-24.2, FTEVM-24.3: each program has its own globals and its own texts
    // spec FTEVM-24.4: both programs read the fields of an entity
    // spec FTEVM-24.5: a function runs in its own program, whoever calls it
    // spec FTEVM-24.6: what both programs declare as shared
    // spec FTEBI-52.1: the number of a program, and of one that is not there
    // spec FTEBI-52.2: a program is added once
    // spec FTEBI-19.6: what the builtins that find functions and globals by name find
    // spec FTEBI-51.3: the settings that an added program's globals have
    #[test]
    fn a_program_adds_another_as_ftes_does() {
        prints_what_ftes_printed("addons");
    }

    // spec FTEBI-49.2: `initents` runs before the entities
    // spec FTEBI-49.6: with `CheckSpawn` no flag leaves an entity out
    // spec FTEBI-49.7: `CheckSpawn` runs in place of each function
    #[test]
    fn a_program_chooses_its_entities() {
        prints_what_ftes_printed("checking");
    }

    // spec FTEBI-46.1: when the model decides, and when the box of the entity does
    // spec FTEBI-46.2: a model of triangles
    // spec FTEBI-46.3: the pose, the turns and the bones that a model is met in
    // spec FTEBI-46.5: a model that nothing can move, as the shape of an entity
    // spec FTEBI-46.7: the boxes around the bones of a Half-Life model
    #[test]
    fn models_are_hit_as_ftes_are() {
        prints_what_ftes_printed("hits");
    }

    // spec FTEMDL-2.1, FTEMDL-3.5, FTEMDL-3.6: places between two poses, and rounds
    // spec FTEMDL-5.1, FTEMDL-5.2, FTEMDL-5.4, FTEMDL-5.5: the files beside a model
    // spec FTEMDL-6.2, FTEMDL-6.3: the animations of a Quake model
    // spec FTEMDL-14.2, FTEMDL-14.3, FTEMDL-14.4, FTEMDL-14.6: a Half-Life model
    // spec FTEBI-43.1, FTEBI-43.2, FTEBI-43.3, FTEBI-43.4: what the animations and skins are
    // spec FTEBI-43.5: what the console says of a model that is not there
    // spec FTEBI-43.6, FTEBI-43.7, FTEBI-43.8: the events of an animation
    #[test]
    fn animations_are_what_ftes_are() {
        prints_what_ftes_printed("models");
    }

    // spec FTEBI-44.1, FTEBI-44.2: a skeleton is made and ended
    // spec FTEBI-44.3, FTEBI-44.4, FTEBI-44.5: what an entity or a list shows is blended
    // spec FTEBI-44.6, FTEBI-44.7, FTEBI-44.8: bones are told, set, turned and copied
    // spec FTEBI-44.9, FTEBI-44.10, FTEBI-44.11: places in the map, and entities that are held
    // spec FTEBI-44.12, FTEBI-44.13: the matrices, and the names and carriers of bones
    #[test]
    fn skeletons_are_what_ftes_are() {
        prints_what_ftes_printed("skeletons");
    }

    // spec FTEBI-20.1: the corners of a face
    // spec FTEBI-20.2: its triangles
    // spec FTEBI-20.3: what a corner has
    // spec FTEBI-20.4: the nearest face, and a place on it
    // spec FTEBI-20.5: a face that the model does not have
    // spec FTEBI-20.6: an entity that a place sees
    // spec FTEBI-20.7: a command, a setting, and no such name
    // spec FTEBI-20.8: no rigid bodies
    #[test]
    fn surfaces_are_what_ftes_are() {
        prints_what_ftes_printed("surfaces");
    }
}
