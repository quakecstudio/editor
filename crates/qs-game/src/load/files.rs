// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding and reading the game's files: the folders and paks a level is read from, the files
//! that go beside a map, and the names of the ones each game needs.

use std::path::PathBuf;
use std::rc::Rc;

use qc_lno::LnoFile;
use qc_progs::{OpcodeSet, Progs};
use qs_bsp::{
    BSP_ENT_EXTENSION, Bsp, BspFormat, BspLoader, ConsolePrint, PathId, VisFile, VisMiss,
    companion_name, ent_file_names,
};
use qs_bytes::crc::crc_block;
use qs_client::{Client, ModelInfo, Models, ProgramStart};
use qs_mdl::animated::AnimatedModel;
use qs_mdl::mdl::{IdLimits, Mdl, MdlRules};
use qs_mdl::spr::Sprite;
use qs_render::{Liquids, Look, Palette};
use qs_sim::client_program::{Event as ProgramEvent, Move, Packet};
use qs_sim::collision::LeafTree;
use qs_sim::fteqw_network::ProgramRead;
use qs_sim::hexen2_strings::HostStrings;
use qs_sim::localization::{Localization, RRE_LOC_FILE};
use qs_sim::reading::Reader as MessageReader;
use qs_sim::{FteqwGameStart, HostState};
use qs_vfs::zip::Zip;
use qs_vfs::{Element, LoadedFile, StdFs, Vfs};

use super::LevelHost;
use crate::Error;
use crate::args::{Args, HostGame};
use crate::client_program::LevelProgram;
use crate::keys::{DefaultKeys, host_files};

/// QuakeSpasm's `r_nolerp_list`: the models whose animation is not interpolated
/// (CLIENT-7.3).
const NOLERP: [&str; 9] = [
    "progs/flame.mdl",
    "progs/flame2.mdl",
    "progs/braztall.mdl",
    "progs/brazshrt.mdl",
    "progs/longtrch.mdl",
    "progs/flame_pyre.mdl",
    "progs/v_saw.mdl",
    "progs/v_xfist.mdl",
    "progs/h2stuff/newfire.mdl",
];

/// A file of the install by name, `None` when it is not on the search path.
pub(super) type Reader = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// The search-path element a file is found in, the first 0.
pub(super) type Ranker = Rc<dyn Fn(&str) -> Option<usize>>;

/// The file `name`, or an error naming every folder and pak searched when it is in none.
pub(super) fn required(search_path: &Vfs<StdFs>, name: &str) -> Result<Vec<u8>, Error> {
    search_path
        .load(name.as_bytes())
        .map_err(|e| Error::Load(format!("{name}: {e}")))?
        .map(LoadedFile::into_bytes)
        .ok_or_else(|| {
            let searched: Vec<&str> = search_path.elements().iter().map(Element::name).collect();
            Error::Load(format!(
                "{name} is in none of the folders and paks the game searches: {}",
                searched.join(", ")
            ))
        })
}

/// The game's files, as the client and the renderer read them: from the search path, by name.
pub(crate) struct GameFiles {
    pub(super) read: Reader,
    /// The search-path element each file is found in (REND-12.1).
    pub(super) rank: Ranker,
    /// The path id of each search-path element's game directory (BSP-18.4).
    pub(super) path_ids: Vec<PathId>,
    /// Whose loader reads the alias models: Hexen II's reads Raven's format too (H2-10.6).
    pub(super) rules: MdlRules,
    /// How the game's maps are laid out: Hexen II's have eight hulls in each model (H2-10.1).
    pub(super) format: BspFormat,
    /// Which liquids the game blends at `r_wateralpha` (REND-9.1, H2-22.14).
    pub(super) liquids: Liquids,
    /// Whether FTEQW's engine runs the game, whose models may be of any format it reads.
    pub(super) opcodes: OpcodeSet,
    /// The program of the first player's client, in a game of FTEQW's engine.
    pub(crate) program: Option<LevelProgram>,
}

/// Hexen II's `strings.txt`, which its server does not start without (H2-6.1).
pub(super) fn host_strings(search_path: &Vfs<StdFs>) -> Result<HostStrings, Error> {
    let bytes = search_path
        .load(HostStrings::FILE.as_bytes())
        .ok()
        .flatten()
        .ok_or_else(|| Error::Load("Host_LoadStrings: couldn't load strings.txt".to_owned()))?;
    HostStrings::parse(&bytes.into_bytes()).map_err(|e| Error::Load(e.to_string()))
}

/// The source line of each of `progs`' statements, from the `progs.lno` beside it when it was
/// made with this progs (LNO-4.1), else none.
pub(super) fn statement_lines(search_path: &Vfs<StdFs>, progs: &Progs<'_>) -> Vec<i32> {
    required(search_path, "progs.lno")
        .ok()
        .and_then(|bytes| LnoFile::read(&bytes).ok())
        .filter(|lno| lno.matches_header(progs.header()).is_ok())
        .map_or_default(|lno| lno.lines)
}

impl GameFiles {
    /// The files `search_path` finds, for `game`, whose colours are those of `palette`.
    pub(super) fn new(
        search_path: &Rc<Vfs<StdFs>>,
        game: qc_progs::Game,
        opcodes: OpcodeSet,
        palette: &Palette,
    ) -> Self {
        let read = Rc::clone(search_path);
        let rank = Rc::clone(search_path);
        let read: Reader = Rc::new(move |name: &str| {
            read.load(name.as_bytes())
                .ok()
                .flatten()
                .map(LoadedFile::into_bytes)
        });
        let format = BspFormat::from(game);
        Self {
            program: match opcodes {
                OpcodeSet::Fteqw => {
                    let files = Rc::clone(&read);
                    Some(LevelProgram::new(search_path, files, format, palette))
                }
                OpcodeSet::Game => None,
            },
            read,
            rank: Rc::new(move |name: &str| rank.find(name.as_bytes()).map(|file| file.element())),
            path_ids: search_path.path_ids(),
            rules: MdlRules::from(game),
            format,
            liquids: Liquids::from(game),
            opcodes,
        }
    }

    /// The model `name` as FTEQW reads it, from its file `bytes`; `None` when it does not.
    fn animated_model(&self, name: &str, bytes: &[u8]) -> Option<ModelInfo> {
        let read = AnimatedModel::read(name, bytes, &|file| self.read(file));
        let loaded = read
            .inspect_err(|error| tracing::warn!(name, %error, "the model does not read"))
            .ok()?;
        for message in &loaded.messages {
            tracing::warn!("{}", String::from_utf8_lossy(&message.line(name)));
        }
        Some(ModelInfo::animated(loaded.model, crc_block(bytes)))
    }

    /// The file `name` of the game's search path, `None` when it is not on it.
    pub(crate) fn read(&self, name: &str) -> Option<Vec<u8>> {
        (self.read)(name)
    }

    /// The path id of the game directory whose search-path element the file `name` is found
    /// in, `None` when it is not on the search path (BSP-18.4).
    pub(super) fn path_id(&self, name: &str) -> Option<PathId> {
        (self.rank)(name).and_then(|element| self.path_ids.get(element).copied())
    }

    /// The `.ent` file's text `search`'s `Mod_LoadEntities` takes for the BSP `bsp_name`
    /// whose entity lump is `lump`: the first of [`EntSearch::names`] found, and none when
    /// that one is from a game directory of lower priority than the BSP's, for the second is
    /// then not tried (BSP-19.1, BSP-19.2, H2-10.4); with the lines it prints on the way
    /// (BSP-19.4).
    pub(super) fn external_entities(
        &self,
        search: EntSearch,
        bsp_name: &str,
        lump: &[u8],
    ) -> EntFile {
        let mut printed = Vec::new();
        let mut found = None;
        for (print, name) in search.names(bsp_name, lump) {
            printed.push((print, format!("trying to load {name}")));
            if let Some(text) = self.read(&name) {
                found = Some((name, text));
                break;
            }
        }
        let text = found.and_then(|(name, text)| {
            let found = self.path_id(&name)?;
            if self
                .path_id(bsp_name)
                .is_none_or(|map| map.admits_companion_from(found))
            {
                let line = format!("Loaded external entity file {name}");
                printed.push((ConsolePrint::Developer, line));
                Some(text)
            } else {
                let line = format!("ignored {name} from a gamedir with lower priority");
                printed.push((ConsolePrint::Developer, line));
                None
            }
        });
        EntFile { text, printed }
    }

    /// The external `.vis` file QuakeSpasm's `Mod_FindVisibilityExternal` opens for the map
    /// `bsp_name` in the game directory `game_dir`, `com_gamedir`, with the entry for the map:
    /// `maps/<map>.vis`, else `<game directory>.vis`, none from a game directory of lower
    /// priority than the map's; with the lines it prints on the way (BSP-26.1, BSP-26.3).
    pub(super) fn external_vis(&self, bsp_name: &str, game_dir: &str) -> VisSearch {
        let mut printed = vec!["trying to open external vis file".to_owned()];
        let file = self.find_external_vis(bsp_name, game_dir, &mut printed);
        VisSearch { file, printed }
    }

    /// [`GameFiles::external_vis`]'s file, its lines added to `printed`.
    fn find_external_vis(
        &self,
        bsp_name: &str,
        game_dir: &str,
        printed: &mut Vec<String>,
    ) -> Option<VisFile> {
        let map_vis = VisFile::map_file_name(bsp_name);
        let (name, bytes) = match self.read(&map_vis) {
            Some(bytes) => (map_vis, bytes),
            None => {
                let name = VisFile::game_file_name(game_dir);
                printed.push(format!("{map_vis} not found, trying {name}"));
                let Some(bytes) = self.read(&name) else {
                    printed.push("external vis not found".to_owned());
                    return None;
                };
                (name, bytes)
            }
        };
        let found = self.path_id(&name)?;
        if self
            .path_id(bsp_name)
            .is_some_and(|map| !map.admits_companion_from(found))
        {
            printed.push(format!("ignored {name} from a gamedir with lower priority"));
            return None;
        }
        printed.push(format!("Found external VIS {name}"));
        let short_name = VisFile::skip_path(bsp_name);
        match VisFile::find(bytes, short_name) {
            Ok(file) => {
                printed.push("found valid external .vis file for map".to_owned());
                Some(file)
            }
            Err(VisMiss::NotFound) => {
                printed.push(format!("{short_name} not found in {name}"));
                None
            }
            Err(VisMiss::BadEntry) => None,
        }
    }
}

impl Models for GameFiles {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        if name.starts_with('*') || name.ends_with(".bsp") {
            return Some(ModelInfo::brush());
        }
        let bytes = (self.read)(name)?;
        if name.ends_with(".spr") {
            return Some(ModelInfo::sprite(&Sprite::read(&bytes).ok()?));
        }
        match self.opcodes {
            OpcodeSet::Fteqw => return self.animated_model(name, &bytes),
            OpcodeSet::Game => {}
        }
        let mdl = Mdl::read_for(&bytes, IdLimits::Checked, self.rules).ok()?;
        let mut info = ModelInfo::alias(&mdl);
        info.nolerp = NOLERP.contains(&name);
        info.crc = crc_block(&bytes);
        Some(info)
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        (self.read)(name)
    }

    fn leafs(&mut self, world: &str) -> Option<LeafTree> {
        let bytes = (self.read)(world)?;
        let bsp = Bsp::read_format(&bytes, BspLoader::default(), self.format, &[]).ok()?;
        Some(LeafTree::new(&bsp))
    }

    fn start_program(&mut self, client: &Client) -> ProgramStart {
        self.program
            .as_mut()
            .map_or(ProgramStart::Missing, |program| program.start(client))
    }

    fn program_reads(
        &mut self,
        client: &Client,
        message: &mut MessageReader<'_>,
        packet: Packet,
    ) -> ProgramRead {
        self.program
            .as_mut()
            .map_or(ProgramRead::NoProgram, |program| {
                program.read(client, message, packet)
            })
    }

    fn program_moves(&mut self, client: &Client, asked: Move) -> Move {
        self.program
            .as_mut()
            .map_or(asked, |program| program.change_move(client, asked))
    }

    fn program_takes(&mut self, client: &Client, event: ProgramEvent<'_>) -> bool {
        self.program
            .as_mut()
            .is_some_and(|program| program.tell(client, event))
    }
}

/// Whose `Mod_LoadEntities` looks for a map's `.ent` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntSearch {
    /// QuakeSpasm's: `<map>@<crc>.ent`, then `<map>.ent`, each name a verbose line
    /// (BSP-19.1, BSP-19.4).
    QuakeSpasm,
    /// uHexen2's: `<map>.ent` alone, its name a developer line (H2-10.4).
    Hexen2,
    /// QuakeWorld's: none, the entity lump alone.
    Lump,
}

impl From<qc_progs::Game> for EntSearch {
    /// Whose search `game`'s server makes: QuakeSpasm's for Quake (BSP-19.1), uHexen2's for
    /// Hexen II (H2-10.4), and none for QuakeWorld.
    fn from(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::Quake => Self::QuakeSpasm,
            qc_progs::Game::QuakeWorld => Self::Lump,
            qc_progs::Game::Hexen2 => Self::Hexen2,
        }
    }
}

impl EntSearch {
    /// The names it tries for the BSP `bsp_name` whose entity lump is `lump`, in order, each
    /// with the console print its name goes through: QuakeSpasm's `Con_DPrintf2`, uHexen2's
    /// `Con_DPrintf`; the lump alone tries none.
    fn names(self, bsp_name: &str, lump: &[u8]) -> Vec<(ConsolePrint, String)> {
        match self {
            Self::QuakeSpasm => ent_file_names(bsp_name, lump)
                .map(|name| (ConsolePrint::Verbose, name))
                .to_vec(),
            Self::Hexen2 => vec![(
                ConsolePrint::Developer,
                companion_name(bsp_name, BSP_ENT_EXTENSION),
            )],
            Self::Lump => Vec::new(),
        }
    }
}

/// The `.ent` file `Mod_LoadEntities` takes, with the lines it prints (BSP-19.4).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntFile {
    /// The file's text, `None` for the entity lump.
    pub(crate) text: Option<Vec<u8>>,
    /// Each line with the console print it goes through, in order.
    pub(crate) printed: Vec<(ConsolePrint, String)>,
}

/// The external `.vis` file `Mod_FindVisibilityExternal` opens, with the lines it prints
/// (BSP-26.3).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct VisSearch {
    /// The file with the map's entry.
    pub(crate) file: Option<VisFile>,
    /// Each `Con_DPrintf` line, in order.
    pub(crate) printed: Vec<String>,
}

impl Args {
    /// The folders and paks a level on `host` reads its files from: QuakeWorld's with its game
    /// directory (QW-15.1), Hexen II's `data1` and mission pack (H2-8), or Quake's.
    pub(super) fn search_path(&self, host: &LevelHost) -> Result<Vfs<StdFs>, Error> {
        let gamedir = self.quake_world_gamedir(host.kept());
        let engine = self.engine();
        match self.opcodes {
            OpcodeSet::Fteqw => return Ok(Vfs::fteqw(StdFs, &engine, ".")),
            OpcodeSet::Game => {}
        }
        match self.definition {
            qc_progs::Game::Quake => Vfs::new(StdFs, &engine, "."),
            qc_progs::Game::QuakeWorld => Vfs::quake_world(StdFs, &engine, ".", gamedir.as_deref()),
            // H2-8.11: Hexen II reads one `-game`, so a second would go unsearched.
            qc_progs::Game::Hexen2 if self.game.len() > 1 => {
                return Err(Error::Usage(format!(
                    "Hexen II takes one -game folder, not {}: give the mission pack with \
                     -portals and the mod with -game",
                    self.game.join(" and ")
                )));
            }
            qc_progs::Game::Hexen2 => Vfs::hexen2(StdFs, &engine, "."),
        }
        .map_err(|e| Error::Load(e.to_string()))
    }

    /// These arguments with the game that the program of the first level was built for, when the
    /// host runs FTE's opcodes and the program tells one (FTEBI-53.10). A program that cannot be
    /// read is left for the level's load to refuse.
    pub(crate) fn of_its_program(&self) -> Self {
        let mut args = self.clone();
        match self.opcodes {
            OpcodeSet::Game => return args,
            OpcodeSet::Fteqw => {}
        }
        let search_path = Vfs::fteqw(StdFs, &self.engine(), ".");
        let name = self.progs_name(&search_path, &self.first_level().0, None);
        let program = search_path.load(name.as_bytes()).ok().flatten();
        let told = program.and_then(|file| qc_progs::Game::of_program(&file.into_bytes()));
        args.definition = told.unwrap_or(self.definition);
        args
    }

    /// The progs of the map `map`: QuakeWorld's `qwprogs.dat`, or `progs.dat` without one
    /// (QW-1.1), Hexen II's as `maplist.txt` names it (H2-2.4), or `progs.dat`. FTE's engine
    /// chooses in its own way, by the settings of `host`, the last level's (FTEBI-53.6).
    pub(super) fn progs_name(
        &self,
        search_path: &Vfs<StdFs>,
        map: &str,
        host: Option<&HostState>,
    ) -> String {
        match self.opcodes {
            OpcodeSet::Fteqw => {
                let words = self.engine();
                let start = FteqwGameStart::new(search_path, &words);
                let new_game = match host {
                    Some(_) => Vec::new(),
                    None => self.new_game_settings(self.maxplayers()),
                };
                let mut asked = new_game.iter().rev();
                let deathmatch = asked.find(|(name, _)| name == "deathmatch");
                let deathmatch = deathmatch.map(|(_, value)| value.as_str());
                return start.program(map, host, deathmatch);
            }
            OpcodeSet::Game => {}
        }
        match self.definition {
            qc_progs::Game::QuakeWorld if search_path.find(b"qwprogs.dat").is_some() => {
                "qwprogs.dat".to_owned()
            }
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => "progs.dat".to_owned(),
            qc_progs::Game::Hexen2 => search_path.hexen2_progs(map),
        }
    }

    /// The rerelease's strings for `progs`, none without the file, and the line that tells of the
    /// keys `progs` prints that have no text (RRE-1.11).
    pub(super) fn localization_of(
        &self,
        search_path: &Vfs<StdFs>,
        progs: &Progs<'_>,
    ) -> Result<(Localization, Option<String>), Error> {
        let text = self.localization(search_path)?;
        let found = match text {
            Some(_) => LocFile::Found,
            None => LocFile::Missing,
        };
        let localization = text.map_or_default(|text| Localization::loc_load_file(&text));
        let missing = localization.missing_keys(progs.strings());
        let untranslated = missing.first().map(|first| {
            let line = found.missing_keys_line(missing.len(), &String::from_utf8_lossy(first));
            tracing::warn!("{line}");
            line
        });
        Ok((localization, untranslated))
    }

    /// The rerelease's strings (RRE-1.6): with `-kpf`, from the search path, else that archive
    /// (ADR-0008); without it, wherever QuakeSpasm's `LOC_LoadFile` finds them (RRE-1.10).
    pub(super) fn localization(&self, vfs: &Vfs<StdFs>) -> Result<Option<Vec<u8>>, Error> {
        let Some(kpf) = &self.kpf else {
            return vfs
                .load_rerelease(RRE_LOC_FILE)
                .map_err(|e| Error::Load(format!("{RRE_LOC_FILE}: {e}")));
        };
        if let Some(file) = vfs
            .load(RRE_LOC_FILE.as_bytes())
            .map_err(|e| Error::Load(format!("{RRE_LOC_FILE}: {e}")))?
        {
            return Ok(Some(file.into_bytes()));
        }
        let file =
            std::fs::File::open(kpf).map_err(|e| Error::Load(format!("{}: {e}", kpf.display())))?;
        Zip::open(file)
            .and_then(|mut archive| archive.read(RRE_LOC_FILE))
            .map_err(|e| Error::Load(format!("{}: {e}", kpf.display())))
    }

    /// The files as the server and its console read them, with this program's own `default.cfg`
    /// and `config.cfg` over the game's (INPUT-3.5).
    pub(super) fn server_files(&self, files: &GameFiles) -> Reader {
        let config = self.config_path();
        host_files(Rc::clone(&files.read), self.default_keys(), move || {
            config.as_ref().and_then(|path| std::fs::read(path).ok())
        })
    }

    /// Whose keys `default.cfg` gives (INPUT-3.5, H2-26.9, FTEBI-53.2).
    fn default_keys(&self) -> DefaultKeys {
        match (self.opcodes, self.drawn_look()) {
            (OpcodeSet::Fteqw, _) | (OpcodeSet::Game, Look::GlQuake) => DefaultKeys::TheGames,
            (OpcodeSet::Game, Look::QuakeSpasm | Look::Hexen2) => match self.definition {
                qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => DefaultKeys::Ours,
                qc_progs::Game::Hexen2 => DefaultKeys::Both,
            },
        }
    }

    /// `com_basedir`: `-basedir`'s, or the current directory, `.` (QW-15.3).
    pub(super) fn base_dir_name(&self) -> String {
        self.basedir
            .as_ref()
            .map_or_else(|| ".".to_owned(), |dir| dir.display().to_string())
    }

    /// The game directory, id's `com_gamedir`: the base directory's last `-game` folder
    /// (FS-1.12), else `id1`.
    pub(super) fn game_dir(&self) -> PathBuf {
        match self.opcodes {
            OpcodeSet::Fteqw => {
                let files = Vfs::fteqw(StdFs, &self.engine(), ".");
                return PathBuf::from(files.game_dir());
            }
            OpcodeSet::Game => {}
        }
        let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
        base.join(
            self.game
                .last()
                .map_or_else(|| self.definition.base_dir(), String::as_str),
        )
    }

    /// The demo file `file` in the game directory, `q_snprintf (name, sizeof(name), "%s/%s",
    /// com_gamedir, Cmd_Argv(1))` (CLIENT-10.3).
    pub(crate) fn demo_path(&self, file: &str) -> PathBuf {
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(file);
        PathBuf::from(path)
    }
}

/// Whether the rerelease's localization file was found for a level (RRE-1.10, RRE-1.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LocFile {
    /// It was read.
    Found,
    /// None was found, so nothing is localized.
    Missing,
}

impl LocFile {
    /// The console line telling of `count` keys the progs prints with no text, `first` the first
    /// of them (RRE-1.11).
    pub(super) fn missing_keys_line(self, count: usize, first: &str) -> String {
        match self {
            Self::Found => format!(
                "{count} of the progs' localized strings, such as {first}, have no text in \
                 {RRE_LOC_FILE}; they print as they are"
            ),
            Self::Missing => format!(
                "{count} of the progs' strings, such as {first}, are localized strings, and no \
                 {RRE_LOC_FILE} was found: they print as they are. The rerelease's own install \
                 has the file"
            ),
        }
    }
}
