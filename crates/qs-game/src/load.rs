// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading a map from the user's Quake install (P1-19): its server, its client, what the
//! renderer draws, and where a free camera stands in it.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_lno::LnoFile;
use qc_progs::{Progs, ReadOptions};
use qs_bsp::wads::{wad_files, wad_key};
use qs_bsp::{
    BSP_ENT_EXTENSION, Bsp, BspLoader, BspVersion, ConsolePrint, FoundLit, LitChoice, PathId,
    VisFile, VisMiss, companion_name, ent_file_names, mod_load_lighting,
};
use qs_bytes::crc::crc_block;
use qs_client::GameState;
use qs_client::GameStateMut;
use qs_client::{
    BarTexts, BigFont, ClassColors, Client, DemoRecorder, Event, Hexen2, Hexen2Bar, InfoStrings,
    MENU_BIGFONT, MENU_BIGFONT_OLD, MENU_BIGFONT_SIZES, MENU_HEXEN2_HELP, MENU_HEXEN2_PICTURES,
    MENU_SAVEGAMES, Menu, ModelInfo, Models, PuzzleNames, QuakeWorld, Random, SaveSlot,
};
use qs_mdl::mdl::{IdLimits, Mdl, MdlRules};
use qs_mdl::spr::Sprite;
use qs_render::{
    Camera, Degrees, Extras, Liquid, Liquids, Look, MapMesh, MeshBuilder, ModelGame, Palette, Pics,
    Placement, Play, Surface, TextureFiles,
};
use qs_sim::debug::{Debugger, locate};
use qs_sim::hexen2_strings::HostStrings;
use qs_sim::localization::{Localization, RRE_LOC_FILE};
use qs_sim::quakeworld_client::Collision;
use qs_sim::rerelease::patch_builtins;
use qs_sim::spawn::LoadError;
use qs_sim::{
    Arrival, ClientId, Hexen2Save, HostState, LoadOptions, ObjectiveMasks, Room, SaveGame,
    SavedLevel, SpawnParms, World, WorldError,
};
use qs_vfs::zip::Zip;
use qs_vfs::{Element, FS_GAMENAME, LoadedFile, MissionPack, QW_GAMENAME, StdFs, Vfs};
use qs_wad::{MapWad, QPic};

use crate::AXES;
use crate::Error;
use crate::args::{Args, HostGame, Show};
use crate::audio::{Audio, CdImage, Device, MusicFiles, MusicPlace, NoMusic, RootMusic};
use crate::demos::{Connection, Demos, Level};
use crate::game::{Game, HeldSpawn, HostAction, NextLevel, Reporting};
use crate::keys::host_files;
use crate::map_bsp::MapBsp;
use crate::rsshot::DiskFiles;
use crate::seats::Loopback;
use crate::settings::HostSettings;

/// `rand ()`'s linear congruential step, `next = next * 1103515245 + 12345`.
const RAND_MULTIPLIER: u32 = 1_103_515_245;
/// The step's increment.
const RAND_INCREMENT: u32 = 12345;
/// C's `RAND_MAX`, the mask of the value given.
const RAND_MAX: u32 = qs_client::CLIENT_RAND_MAX.unsigned_abs();
/// How far a viewpoint over a sky's middle rises (down) and looks, in units and degrees.
const SKY_VIEW: (f32, f32) = (-160.0, -55.0);
/// How far a viewpoint over water or a lit surface rises and looks down.
const SURFACE_VIEW: (f32, f32) = (96.0, 55.0);
/// How far a viewpoint stands back from a surface's middle.
const STAND_BACK: f32 = 96.0;
/// The pitch a start at a placed point looks down at.
const PLACED_PITCH: f32 = 30.0;

/// The height of a player's eyes above its origin, `view_ofs` in id's QuakeC `client.qc`.
const EYE_HEIGHT: f32 = 22.0;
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
/// The 2D pictures the HUD and the console read from files rather than `gfx.wad` (HUD-2,
/// CON-3.2).
const LMPS: [&str; 42] = [
    "gfx/ranking.lmp",
    "gfx/complete.lmp",
    "gfx/inter.lmp",
    "gfx/finale.lmp",
    "gfx/conback.lmp",
    // `SCR_DrawPause`'s and `SCR_DrawLoading`'s (VIEW-7.6, VIEW-7.7).
    "gfx/pause.lmp",
    "gfx/loading.lmp",
    // The menus' (MENU).
    "gfx/qplaque.lmp",
    "gfx/ttl_main.lmp",
    "gfx/mainmenu.lmp",
    "gfx/ttl_sgl.lmp",
    "gfx/sp_menu.lmp",
    "gfx/menudot1.lmp",
    "gfx/menudot2.lmp",
    "gfx/menudot3.lmp",
    "gfx/menudot4.lmp",
    "gfx/menudot5.lmp",
    "gfx/menudot6.lmp",
    "gfx/help0.lmp",
    "gfx/help1.lmp",
    "gfx/help2.lmp",
    "gfx/help3.lmp",
    "gfx/help4.lmp",
    "gfx/help5.lmp",
    "gfx/box_tl.lmp",
    "gfx/box_ml.lmp",
    "gfx/box_bl.lmp",
    "gfx/box_tm.lmp",
    "gfx/box_mm.lmp",
    "gfx/box_mm2.lmp",
    "gfx/box_bm.lmp",
    "gfx/box_tr.lmp",
    "gfx/box_mr.lmp",
    "gfx/box_br.lmp",
    "gfx/p_option.lmp",
    "gfx/ttl_cstm.lmp",
    "gfx/p_load.lmp",
    "gfx/p_save.lmp",
    "gfx/bigbox.lmp",
    "gfx/menuplyr.lmp",
    "gfx/p_multi.lmp",
    "gfx/mp_menu.lmp",
];

/// Whose client plays a level: a new one, connected as the level loaded, or the last level's,
/// which a QuakeWorld server kept connected and which signs on again itself (QW-22.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClientLink {
    /// The level's own client, connected as it loaded.
    Connected,
    /// The last level's clients, the first player's and each seat's, go on.
    Kept,
}

/// A map read from an install: its name, its mesh, its play assets and where its player
/// starts.
pub(crate) struct Loaded {
    pub(crate) map: String,
    pub(crate) mesh: MapMesh,
    pub(crate) play: Play,
    pub(crate) camera: Camera,
    pub(crate) game: Game,
    pub(crate) audio: Audio,
    pub(crate) client: Client,
    pub(crate) bsp: MapBsp,
    pub(crate) describer: Describer,
    pub(crate) rand: Rand,
    /// What the map's first client frame printed for the console: the server's version line,
    /// the divider and the level's name (CLIENT-1.7).
    pub(crate) printed: Vec<Vec<u8>>,
    /// Whether `client` is the level's own or the last level's, kept (QW-22.4).
    pub(crate) client_link: ClientLink,
    /// The demos of a host that starts on this map: their recorder holds the messages of
    /// its connection, so `record` can start after it (CLIENT-10.2). A host that came here
    /// from another level keeps the demos it had.
    pub(crate) demos: Demos,
}

impl Loaded {
    /// QW-22.4: a level that kept the clients is played by the host's client, `client`, which
    /// goes on sending the new map's `checksum2`; the client made for the level takes its
    /// place there, to be dropped with the level it leaves. A level's own client has read nothing
    /// that a digest of `game`, the level left, gave.
    fn keep_client(&mut self, game: &mut Game, client: &mut Client) {
        if self.client_link == ClientLink::Connected {
            game.client_made();
        }
        if self.client_link == ClientLink::Kept {
            core::mem::swap(&mut self.client, client);
            if let Some(check) = match client.game_state() {
                GameState::QuakeWorld(state) => Some(&**state),
                GameState::Quake | GameState::Hexen2(_) => None,
            }
            .map(QuakeWorld::map_check)
            {
                self.client.set_map_check(check);
            }
        }
    }
}

/// A file of the install by name, `None` when it is not on the search path.
type Reader = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;
/// The search-path element a file is found in, the first 0.
type Ranker = Box<dyn Fn(&str) -> Option<usize>>;

/// The music files of a game's search path, then Hexen II's install's own `music/` (RRE-3.5,
/// H2-26.6), each ranked by where it is found (H2-18.15).
struct GameMusic {
    read: Reader,
    rank: Ranker,
    /// The path id of each search-path element, by the element's index as `rank` gives it;
    /// both are of the same search path, opened from the same arguments.
    path_ids: Vec<PathId>,
    root: Option<RootMusic>,
}

impl MusicFiles for GameMusic {
    fn place(&self, name: &str) -> Option<MusicPlace> {
        match (self.rank)(name) {
            Some(element) => self
                .path_ids
                .get(element)
                .copied()
                .map(MusicPlace::SearchPath),
            None => self
                .root
                .as_ref()
                .is_some_and(|root| root.contains(name))
                .then_some(MusicPlace::InstallRoot),
        }
    }

    /// The search path's file, else the install root's, as the music read before H2-18.15's
    /// ranking: a file the search path finds but cannot read still plays from the root.
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        (self.read)(name).or_else(|| self.root.as_ref()?.read(name))
    }
}

/// The models the client asks about, read from the install.
pub(crate) struct Describer {
    read: Reader,
    /// The search-path element each file is found in (REND-12.1).
    rank: Ranker,
    /// The path id of each search-path element's game directory (BSP-18.4).
    path_ids: Vec<PathId>,
    /// Whose loader reads the alias models: Hexen II's reads Raven's format too (H2-10.6).
    rules: MdlRules,
    /// Which liquids the game blends at `r_wateralpha` (REND-9.1, H2-22.14).
    liquids: Liquids,
}

impl Describer {
    /// The menus of the game `client` plays (MENU, H2-27): Hexen II's, with the big font's
    /// widths `M_Init` reads from `fontsize.lmp` or measures from the font, else Quake's.
    pub(crate) fn menu(&self, client: &Client) -> Menu {
        let Some(hexen2) = (match client.game_state() {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }) else {
            return Menu::new();
        };
        let font = self
            .read(MENU_BIGFONT_SIZES)
            .and_then(|sizes| {
                let font = BigFont::from_sizes(&sizes);
                if font.is_none() {
                    // `M_Init`'s "Unexpected file size (%ld) for %s".
                    tracing::info!(
                        "Unexpected file size ({}) for {MENU_BIGFONT_SIZES}",
                        sizes.len()
                    );
                }
                font
            })
            .or_else(|| {
                let bytes = self
                    .read(MENU_BIGFONT)
                    .or_else(|| self.read(MENU_BIGFONT_OLD))?;
                let pic = QPic::parse(&bytes).ok()?;
                Some(BigFont::measure(pic.width, pic.pixels))
            })
            .unwrap_or_default();
        Menu::hexen2(hexen2.mission_pack(), font)
    }

    /// The file `name` of the game's search path, `None` when it is not on it.
    pub(crate) fn read(&self, name: &str) -> Option<Vec<u8>> {
        (self.read)(name)
    }

    /// The bytes of each WAD `Mod_LoadWadFiles` opens for the world whose entity text is
    /// `entities`, while `external_textures` is set (WAD3-4.1): the files `W_LoadWadList` opens
    /// for its `wad` key (WAD3-4.2), in the key's order, each name's file, else the same under
    /// `gfx/`; a name with neither is left out.
    fn world_wads(&self, entities: &[u8], external_textures: Option<f32>) -> Vec<Vec<u8>> {
        if external_textures.is_none_or(|value| value == 0.0) {
            return Vec::new();
        }
        let Some(value) = wad_key(entities) else {
            return Vec::new();
        };
        wad_files(&value)
            .iter()
            .filter_map(|names| {
                names
                    .iter()
                    .find_map(|name| self.read(&String::from_utf8_lossy(name)))
            })
            .collect()
    }

    /// The path id of the game directory whose search-path element the file `name` is found
    /// in, `None` when it is not on the search path (BSP-18.4).
    fn path_id(&self, name: &str) -> Option<PathId> {
        (self.rank)(name).and_then(|element| self.path_ids.get(element).copied())
    }

    /// The `.ent` file's text `search`'s `Mod_LoadEntities` takes for the BSP `bsp_name`
    /// whose entity lump is `lump`: the first of [`EntSearch::names`] found, and none when
    /// that one is from a game directory of lower priority than the BSP's, for the second is
    /// then not tried (BSP-19.1, BSP-19.2, H2-10.4); with the lines it prints on the way
    /// (BSP-19.4).
    fn external_entities(&self, search: EntSearch, bsp_name: &str, lump: &[u8]) -> EntFile {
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
    fn external_vis(&self, bsp_name: &str, game_dir: &str) -> VisSearch {
        let mut printed = vec!["trying to open external vis file".to_owned()];
        let file = self.find_external_vis(bsp_name, game_dir, &mut printed);
        VisSearch { file, printed }
    }

    /// [`Describer::external_vis`]'s file, its lines added to `printed`.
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

    /// The choice QuakeSpasm's `Mod_LoadLighting` makes of the `.lit` file `lit_name` for the
    /// BSP `bsp_name` whose lighting lump is `lighting_len` bytes, with the file's `bytes`
    /// (BSP-18).
    fn lit_choice<'a>(
        &self,
        (bsp_name, lit_name): (&str, &str),
        lighting_len: usize,
        bytes: Option<&'a [u8]>,
    ) -> LitChoice<'a> {
        let found = bytes
            .zip(self.path_id(lit_name))
            .map(|(bytes, path_id)| FoundLit { bytes, path_id });
        let map = self.path_id(bsp_name).unwrap_or(PathId::FIRST);
        mod_load_lighting(BspLoader::default(), map, lighting_len, found)
    }

    /// Reads into `play` every model `client` precached, by index, from the search path, and
    /// gives a QuakeWorld client the hulls of the level's brush models, those of `map` and of
    /// each other BSP it precached (QW-14.13).
    ///
    /// # Errors
    ///
    /// [`Error::Load`] for a model that cannot be read.
    pub(crate) fn load_models(
        &self,
        play: &mut Play,
        client: &mut Client,
        map: &Bsp<'_>,
    ) -> Result<(), Error> {
        // H2-22.7: Hexen II's models upload their skins by their flags.
        play.model_game = ModelGame::from(client.progs_game());
        play.load_models(client.model_names(), &*self.read, &*self.rank)
            .map_err(|e| Error::Load(e.to_string()))?;
        // QW-14.13: the prediction clips against the level's brush models, `*n` the map's own
        // and each other `.bsp` read as its own model 0, by the model list's index.
        let mut collision = Collision::new(map);
        for (index, name) in client.model_names().iter().enumerate() {
            if index == WORLD_MODEL || name.starts_with('*') || !name.ends_with(".bsp") {
                continue;
            }
            let Some(bytes) = (self.read)(name) else {
                continue;
            };
            if let Ok(bsp) = Bsp::read_format(&bytes, BspLoader::default(), map.format, &[]) {
                collision.add_brush(index, &bsp);
            }
        }
        client.set_collision(collision);
        Ok(())
    }

    /// The mesh of the map `map`'s `bsp`, read through `palette` in `look`: the world, then every
    /// brush submodel `*n` at the origin, so the mesh's model `n` is the submodel `n`; then each of
    /// `world`'s entities showing a BSP of its own, such as a health box, with each such entity and
    /// its mesh model, for [`Play::set_instances`]. A
    /// `.lit` beside the map lights it in colour (REND-6, BSP-18), as QuakeSpasm's
    /// `Mod_LoadLighting` chooses it from the search path: one from a game directory of lower
    /// priority than the map's, or not usable, is left out. While `external_textures` is set,
    /// the world's textures with no pixels of their own come from the WADs its `wad` key names
    /// (WAD3-4). A swap draws its new BSP with it too (BRIDGE-4.17).
    pub(crate) fn map_mesh(
        &self,
        (map, bytes): (&str, &[u8]),
        world: &World,
        (palette, look): (&Palette, Look),
    ) -> Result<WorldMesh, Error> {
        let name = format!("maps/{map}.bsp");
        // WAD3-4.1: from the entity text `Mod_LoadEntities` kept, the `.ent` file's when it was
        // used.
        let wad_bytes = self.world_wads(world.map_text(), world.setting("external_textures"));
        // WAD3-4.2: a file that is not a WAD is skipped.
        let wads: Vec<MapWad<'_>> = wad_bytes
            .iter()
            .filter_map(|bytes| MapWad::read(bytes).ok())
            .collect();
        // H2-10.1: every BSP of the level in the world's map's format.
        let format = world.bsp_format();
        let bsp = Bsp::read_format(bytes, BspLoader::default(), format, &wads)
            .map_err(|e| Error::Load(e.message(&name)))?;
        let bsp = &bsp;
        let read = |name: &str| {
            self.read(name)
                .ok_or_else(|| Error::Load(format!("{name} is not on the search path")))
        };
        let placements: Vec<Placement> = (0..bsp.models.len())
            .map(|model| Placement {
                model,
                ..Placement::WORLD
            })
            .collect();
        let mut others: Vec<(String, Vec<(Placement, usize)>)> = Vec::new();
        for entity in world.entities().into_iter().skip(1) {
            if is_external_brush_model(&entity.model, &name) {
                let placement = Placement {
                    model: 0,
                    origin: entity.origin,
                    angles: entity.angles,
                };
                let placed = (placement, entity.number.index());
                match others.iter_mut().find(|(name, _)| *name == entity.model) {
                    Some((_, list)) => list.push(placed),
                    None => others.push((entity.model, vec![placed])),
                }
            }
        }
        let lit_name = format!("maps/{map}.lit");
        let lit_bytes = self.read(&lit_name);
        let choice = self.lit_choice((&name, &lit_name), bsp.lighting.len(), lit_bytes.as_deref());
        // BSP-18.9: the line `Mod_LoadLighting` prints, for the game's console.
        let printed = choice.printed(&lit_name);
        let lit = choice.lit().copied();
        let mut builder = MeshBuilder::new(palette, look).with_liquids(self.liquids);
        // REND-13.28: each brush model's textures may be replaced by images named for it.
        let files = |model| Some(TextureFiles::new(model, &*self.read));
        let extras = Extras {
            lit: lit.as_ref(),
            files: files(&name),
        };
        builder
            .add_with(bsp, extras, &placements)
            .map_err(|e| Error::Load(e.to_string()))?;
        let mut next = placements.len();
        for (name, list) in &others {
            let bytes = read(name)?;
            let other = Bsp::read_format(&bytes, BspLoader::default(), format, &[])
                .map_err(|e| Error::Load(e.message(name)))?;
            let list: Vec<Placement> = list.iter().map(|(p, _)| *p).collect();
            let extras = Extras {
                lit: None,
                files: files(name),
            };
            builder
                .add_with(&other, extras, &list)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
        let mut instances = Vec::new();
        for (_, list) in &others {
            for (_, entity) in list {
                instances.push((qs_client::EntitySlot::new(*entity), next));
                next = next.saturating_add(1);
            }
        }
        Ok(WorldMesh {
            mesh: builder.finish(),
            instances,
            printed,
        })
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

/// The map's mesh, as [`Describer::map_mesh`] makes it.
pub(crate) struct WorldMesh {
    /// The world's and the other brush models' surfaces.
    pub(crate) mesh: MapMesh,
    /// Each entity drawn by another BSP's model, with its instance in the mesh.
    pub(crate) instances: Vec<(qs_client::EntitySlot, usize)>,
    /// The line the map's `.lit` printed, with its console print (BSP-18.9).
    pub(crate) printed: Option<(ConsolePrint, String)>,
}

impl Models for Describer {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        if name.starts_with('*') || name.ends_with(".bsp") {
            return Some(ModelInfo::brush());
        }
        let bytes = (self.read)(name)?;
        if name.ends_with(".spr") {
            return Some(ModelInfo::sprite(&Sprite::read(&bytes).ok()?));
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
}

/// The world's model index, 1, `cl.model_precache[1]`: the map, already read.
const WORLD_MODEL: usize = 1;

/// `rand ()` for the client: a linear congruential generator over C's `RAND_MAX`.
#[derive(Clone)]
pub(crate) struct Rand(u32);

impl Rand {
    /// The engine's first state, as `srand` never runs.
    pub(crate) const fn new() -> Self {
        Self(1)
    }

    fn next(&mut self) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(RAND_MULTIPLIER)
            .wrapping_add(RAND_INCREMENT);
        i32::try_from((self.0 >> 1) & RAND_MAX).unwrap_or(0)
    }
}

/// The client and the sound share the engine's one `rand ()`.
impl Random for Rand {
    fn rand(&mut self) -> i32 {
        self.next()
    }
}

impl qs_sound::Random for Rand {
    fn rand(&mut self) -> i32 {
        self.next()
    }
}

/// Whether an entity's `model` is a brush model of a BSP of its own, drawn from that file:
/// any `.bsp`, the health and ammo boxes and the barrels of `maps/b_*.bsp` among them, but the
/// map's own, `world`, whose models are the mesh's.
fn is_external_brush_model(model: &str, world: &str) -> bool {
    model.ends_with(".bsp") && model != world
}

/// A camera looking at the middle of the first batch drawn as `surface` is, any liquid for a
/// liquid, in the map: above water looking down, below sky looking up.
fn facing(mesh: &MapMesh, surface: Surface) -> Option<Camera> {
    let batch = mesh.batches.iter().find(|b| b.surface.drawn_as(surface))?;
    let first = usize::try_from(batch.first).ok()?;
    let count = usize::try_from(batch.count).ok()?;
    let corners: Vec<[f32; 3]> = mesh
        .indices
        .get(first..first.checked_add(count)?)?
        .iter()
        .filter_map(|&i| mesh.vertices.get(usize::try_from(i).ok()?))
        .map(|v| v.position)
        .collect();
    let n = f32::from(u16::try_from(corners.len()).ok()?);
    let mut middle = [0.0_f32; AXES];
    for corner in &corners {
        for (m, c) in middle.iter_mut().zip(corner) {
            *m += c / n;
        }
    }
    let (rise, pitch) = match surface {
        Surface::Sky => SKY_VIEW,
        Surface::Turbulent(_) | Surface::Lit => SURFACE_VIEW,
    };
    let mut camera = Camera::new(
        [middle[0] - STAND_BACK, middle[1], middle[2] + rise],
        Degrees::new(0.0),
    );
    camera.turn(Degrees::new(0.0), Degrees::new(pitch));
    Some(camera)
}

/// The first `info_player_start`'s origin, at eye height, and angle in the entity lump.
fn start(entities: &[u8]) -> Option<Camera> {
    let text = String::from_utf8_lossy(entities);
    for block in text.split('}') {
        let mut fields = block.split('"').skip(1).step_by(2);
        let mut classname = None;
        let mut origin = None;
        let mut angle = 0.0;
        while let (Some(key), Some(value)) = (fields.next(), fields.next()) {
            match key {
                "classname" => classname = Some(value.to_owned()),
                "origin" => {
                    let v: Vec<f32> = value
                        .split_whitespace()
                        .filter_map(|n| n.parse().ok())
                        .collect();
                    if let [x, y, z] = v.as_slice() {
                        origin = Some([*x, *y, *z + EYE_HEIGHT]);
                    }
                }
                "angle" => angle = value.parse().unwrap_or(0.0),
                _ => {}
            }
        }
        if classname.as_deref() == Some("info_player_start")
            && let Some(origin) = origin
        {
            return Some(Camera::new(origin, Degrees::new(angle)));
        }
    }
    None
}

/// Whether the rerelease's localization file was found for a level (RRE-1.10, RRE-1.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocFile {
    /// It was read.
    Found,
    /// None was found, so nothing is localized.
    Missing,
}

impl LocFile {
    /// The console line telling of `count` keys the progs prints with no text, `first` the first
    /// of them (RRE-1.11).
    fn missing_keys_line(self, count: usize, first: &str) -> String {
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

impl Args {
    /// The rerelease's strings (RRE-1.6): with `-kpf`, from the search path, else that archive
    /// (ADR-0008); without it, wherever QuakeSpasm's `LOC_LoadFile` finds them (RRE-1.10).
    fn localization(&self, vfs: &Vfs<StdFs>) -> Result<Option<Vec<u8>>, Error> {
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

    /// Tells the demos how a level asked for came out (CLIENT-10.8), and gives it back.
    fn loaded_or_stayed(
        mut acted: Acted,
        game: &mut Game,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Acted {
        let level = match &mut acted {
            Acted::Load(loaded) => Level::Loaded(&mut loaded.client),
            Acted::Quit | Acted::Stay => Level::Stayed(client),
        };
        demos.after_level(level, game);
        acted
    }

    /// Carries out `action` (PHYS-13.6): a level loaded, the game saved or loaded as
    /// `Host_Savegame_f` and `Host_Loadgame_f` do, or the host stopped.
    pub(crate) fn act(
        &self,
        game: &mut Game,
        action: HostAction,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Acted {
        // H2-16.6: Hexen II saves and loads its levels' state itself.
        let hexen2_saves = match game.world().game() {
            qc_progs::Game::Hexen2 => true,
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => false,
        };
        match action {
            HostAction::Level(next) => {
                // CLIENT-10.6: no level follows the one a demo plays over.
                if demos.refuses(next.connection, game) {
                    return Acted::Stay;
                }
                let watched = game.level_debugger().map(|debugger| Watched {
                    debugger,
                    level: next.clone(),
                });
                // CLIENT-10.3: a new game ends a recording, and `record`'s map starts its own.
                demos.before_level(next.connection, game, client);
                let mut acted = self.next_level(game, next, watched, demos.recorder());
                if let Acted::Load(loaded) = &mut acted {
                    loaded.keep_client(game, client);
                }
                Self::loaded_or_stayed(acted, game, (demos, client))
            }
            HostAction::Spawned(next) => {
                let mut acted = self.next_level(game, next, None, demos.recorder());
                if let Acted::Load(loaded) = &mut acted {
                    loaded.keep_client(game, client);
                }
                acted
            }
            HostAction::Save(name) if hexen2_saves => {
                self.save_hexen2(game, &name);
                Acted::Stay
            }
            HostAction::Load(name) if hexen2_saves => {
                let acted = self.load_hexen2(game, &name, (demos, client));
                Self::loaded_or_stayed(acted, game, (demos, client))
            }
            HostAction::Save(name) => {
                let path = self.save_path(&name);
                game.console_line(&format!("Saving game to {}...\n", path.display()));
                if let Some(text) = game.save() {
                    match std::fs::write(&path, text) {
                        Ok(()) => game.console_line("done.\n"),
                        Err(_) => game.console_line("ERROR: couldn't open.\n"),
                    }
                }
                Acted::Stay
            }
            HostAction::Load(name) => {
                let path = self.save_path(&name);
                game.console_line(&format!("Loading game from {}...\n", path.display()));
                let Ok(text) = std::fs::read(&path) else {
                    game.console_line("ERROR: couldn't open.\n");
                    return Acted::Stay;
                };
                let save = match SaveGame::read(&text) {
                    Ok(save) => save,
                    Err(error) => {
                        game.console_line(&format!("{error}\n"));
                        return Acted::Stay;
                    }
                };
                let host = game.world().host_state();
                // `Host_Loadgame_f`: "`CL_Disconnect_f ();`" first.
                demos.before_level(Connection::New, game, client);
                let recorder = Some(demos.recorder());
                let acted = match self.load_map(
                    &save.map,
                    None,
                    Start::Kept(Box::new(host)),
                    (Some(&save), None, Entry::default()),
                    recorder,
                ) {
                    Ok(loaded) => Acted::Load(Box::new(loaded)),
                    Err(error) => {
                        game.console_line(&format!("{error}\n"));
                        Acted::Stay
                    }
                };
                Self::loaded_or_stayed(acted, game, (demos, client))
            }
            HostAction::Quit => Acted::Quit,
        }
    }

    /// Hexen II's `Host_Savegame_f` (H2-16.8): the game saved to the directory `name` in the
    /// game directory, its old `.gip` files removed, then each level the hub kept and
    /// `info.dat` written; what fails is printed.
    fn save_hexen2(&self, game: &mut Game, name: &str) {
        let Some(save) = game.save_hexen2() else {
            return;
        };
        let dir = self.hexen2_save_dir(name);
        if std::fs::create_dir_all(&dir).is_err() {
            game.console_line("Unable to create save directory\n");
            return;
        }
        game.console_line(&format!("Saving game to {}...\n", dir.display()));
        let written = Self::remove_gip_files(&dir).and_then(|()| {
            save.files
                .iter()
                .try_for_each(|(file, text)| std::fs::write(dir.join(file), text))?;
            std::fs::write(dir.join(HEXEN2_INFO), &save.info)
        });
        if written.is_err() {
            game.console_line("Host_Savegame_f: The game could not be saved properly!\n");
        }
    }

    /// Hexen II's `Host_Loadgame_f` (H2-16.8): `info.dat` and the `.gip` files of the
    /// directory `name` read, the host's hub replaced by them, and the saved map loaded with
    /// its level restored.
    fn load_hexen2(
        &self,
        game: &mut Game,
        name: &str,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Acted {
        let dir = self.hexen2_save_dir(name);
        game.console_line(&format!("Loading game from {}...\n", dir.display()));
        let Ok(info) = std::fs::read(dir.join(HEXEN2_INFO)) else {
            game.console_line("Host_Loadgame_f: ERROR: couldn't open savefile\n");
            return Acted::Stay;
        };
        let files = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let text = file
                    .ends_with(".gip")
                    .then(|| std::fs::read(entry.path()).ok())??;
                Some((file, text))
            })
            .collect();
        let save = Hexen2Save { info, files };
        let masks = ObjectiveMasks::from(
            match client.game_state() {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map_or_default(Hexen2::mission_pack),
        );
        let mut host = game.world().host_state();
        let map = match host.load_hexen2_game(&save, masks) {
            Ok(map) => map,
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                return Acted::Stay;
            }
        };
        // `Host_Loadgame_f`: "`CL_Disconnect();`" first.
        demos.before_level(Connection::New, game, client);
        let entry = Entry {
            spot: None,
            arrival: Some(Arrival::Load),
            opening: Opening::Level,
        };
        match self.load_map(
            &map,
            None,
            Start::Kept(Box::new(host)),
            (None, None, entry),
            Some(demos.recorder()),
        ) {
            Ok(loaded) => Acted::Load(Box::new(loaded)),
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                Acted::Stay
            }
        }
    }

    /// `FS_MakePath (FS_USERDIR, ..., name)`: a Hexen II saved game's directory, under the
    /// game directory.
    fn hexen2_save_dir(&self, name: &str) -> PathBuf {
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(name);
        PathBuf::from(path)
    }

    /// `Host_RemoveGIPFiles (savename)`: every `.gip` file in `dir` removed.
    fn remove_gip_files(dir: &Path) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)?.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".gip") {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Loads `next`, its spawning watched by `watched`'s breakpoints when given (WORLD-9.7);
    /// stays on this level when it does not load, printing why on `game`'s console
    /// (CLIENT-11.1).
    fn next_level(
        &self,
        game: &mut Game,
        next: NextLevel,
        watched: Option<Watched>,
        recorder: &mut DemoRecorder,
    ) -> Acted {
        let entry = Entry {
            spot: next.spot,
            arrival: next.arrival,
            opening: Opening::Level,
        };
        match self.load_map(
            &next.map,
            next.carried,
            Start::Kept(Box::new(next.host)),
            (None, watched, entry),
            Some(recorder),
        ) {
            Ok(loaded) => Acted::Load(Box::new(loaded)),
            Err(error) => {
                game.console_line(&format!("Couldn't spawn server maps/{}.bsp\n", next.map));
                game.console_line(&format!("{error}\n"));
                Acted::Stay
            }
        }
    }

    /// QuakeWorld's game directory for a level's search path (QW-15.2, QW-15.8): a new host's
    /// last `-game`, which its startup text runs as the server's `gamedir`
    /// ([`Self::startup_text`]); a kept host's, as its console last set it. `None` for Quake.
    fn quake_world_gamedir(&self, host: Option<&HostState>) -> Option<String> {
        match self.definition {
            qc_progs::Game::QuakeWorld => {}
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => return None,
        }
        match host {
            Some(host) => host.quake_world_gamedir().map(str::to_owned),
            None => self.game.last().cloned(),
        }
    }

    /// The text a host runs before its first level's settings are read: a new QuakeWorld
    /// host's around its `startup` (QW-15.8, QW-15.11), with `gamedir` its game directory;
    /// `startup` as it is for a kept host, whose settings stand, and for Quake.
    fn startup_text(
        &self,
        host: Option<&HostState>,
        gamedir: Option<&str>,
        startup: Vec<u8>,
    ) -> Vec<u8> {
        match (self.definition, host) {
            (qc_progs::Game::QuakeWorld, None) => {
                qs_sim::LoadOptions::quake_world_startup(gamedir, &startup)
            }
            (qc_progs::Game::QuakeWorld, Some(_))
            | (qc_progs::Game::Quake | qc_progs::Game::Hexen2, _) => startup,
        }
    }

    /// Whether the first level is read again through the game directory the startup text
    /// `left` (QW-15.8): under QuakeWorld, when it is not the one the level was read through,
    /// as qwsv runs a `+gamedir` before its `+map`.
    fn reads_first_level_again(&self, left: Option<&str>) -> bool {
        let read_through = self
            .game
            .last()
            .map(String::as_str)
            .filter(|dir| ![FS_GAMENAME, QW_GAMENAME].contains(dir));
        match self.definition {
            qc_progs::Game::QuakeWorld => left != read_through,
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => false,
        }
    }

    /// `com_basedir`: `-basedir`'s, or the current directory, `.` (QW-15.3).
    fn base_dir_name(&self) -> String {
        self.basedir
            .as_ref()
            .map_or_else(|| ".".to_owned(), |dir| dir.display().to_string())
    }

    /// The game directory, id's `com_gamedir`: the base directory's last `-game` folder
    /// (FS-1.12), else `id1`.
    fn game_dir(&self) -> PathBuf {
        let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
        base.join(
            self.game
                .last()
                .map_or_else(|| self.definition.base_dir(), String::as_str),
        )
    }

    /// Whether the game starts paused (BRIDGE-3.6): `--paused` with a bridge, whose client
    /// is all that can resume it.
    pub(crate) const fn starts_paused(&self) -> bool {
        self.paused && self.bridge.is_some()
    }

    /// The level the host opens on (H2-27.15): the map named, else Hexen II's menu over
    /// `demo1`'s files, as uHexen2 starts with no map and its `hexen.rc` opens the menu, or
    /// `demo1` as a new game when headless, with no menu to start one from, else Quake's
    /// `start`.
    pub(crate) fn first_level(&self) -> (&str, Opening) {
        match (&self.map, self.definition) {
            (Some(map), _) => (map, Opening::Level),
            (None, qc_progs::Game::Hexen2) if self.headless => (HEXEN2_MENU_MAP, Opening::Level),
            (None, qc_progs::Game::Hexen2) => (HEXEN2_MENU_MAP, Opening::Menu),
            (None, qc_progs::Game::Quake | qc_progs::Game::QuakeWorld) => {
                (START_MAP, Opening::Level)
            }
        }
    }

    /// The map the host starts on, loaded as [`Args::load_map`] loads it with `startup`,
    /// and paused when [`Args::starts_paused`]. A map loaded later, by a level change or a
    /// `map` command, is paused when the game was (`Game::carry_from`).
    pub(crate) fn first_map(&self, startup: Startup) -> Result<Loaded, Error> {
        let (map, opening) = self.first_level();
        let entry = Entry {
            opening,
            ..Entry::default()
        };
        let mut demos = Demos::new();
        let mut loaded = self.load_map(
            map,
            None,
            Start::New(startup),
            (None, None, entry.clone()),
            Some(demos.recorder()),
        )?;
        // QW-15.8: what the startup printed is still shown after the level is read again.
        let host = loaded.game.world().host_state();
        if self.reads_first_level_again(host.quake_world_gamedir()) {
            let printed = loaded.game.take_printed();
            demos = Demos::new();
            loaded = self.load_map(
                map,
                None,
                Start::Kept(Box::new(host)),
                (None, None, entry),
                Some(demos.recorder()),
            )?;
            for line in printed {
                loaded.game.console_line(&String::from_utf8_lossy(&line));
            }
        }
        loaded.demos = demos;
        // NET-7.13: the other local players join after the first, each in the next free slot;
        // the game brings them into each later level itself.
        for number in 2..=self.players {
            loaded
                .game
                .join_local_player(number)
                .map_err(|error| Error::Load(error.to_string()))?
                .ok_or_else(|| Error::Load(format!("no free slot for player {number}")))?;
        }
        // BOT-9.3: the bots the command line asks for, brought in by the first frame's
        // `Cbuf_Execute`.
        for line in self.bot_lines() {
            loaded.game.world_mut().console(&line);
        }
        if self.starts_paused() {
            loaded.game.start_paused();
        }
        Ok(loaded)
    }

    /// Reads `map` from the install `-basedir` and `-game` name, with the engine options after
    /// `--` passed on to the game filesystem; starts its server with what the level before it
    /// `carried` (PHYS-10.4), connects its client and reads the models the server precached.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass from the command line to a loaded map reads best in the order it runs"
    )]
    pub(crate) fn load_map(
        &self,
        map: &str,
        carried: Option<SpawnParms>,
        host: Start,
        (save, watched, entry): (Option<&SaveGame>, Option<Watched>, Entry),
        recorder: Option<&mut DemoRecorder>,
    ) -> Result<Loaded, Error> {
        let map = map.to_owned();
        let engine = self.engine();
        let show = self.show.map(|show| match show {
            Show::Water => Surface::Turbulent(Liquid::Blended),
            Show::Sky => Surface::Sky,
        });
        let at: Option<[f32; 4]> = self
            .at
            .as_deref()
            .and_then(|values| <[f32; 4]>::try_from(values).ok());
        let look = self.drawn_look();
        let gamma = self.gamma.unwrap_or_else(|| look.gamma());
        let ends_on_stop = host.ends_on_stop();
        let (mut host, startup) = host.host_and_startup(self.definition);
        // H2-16.4: a level the hub kept is read before its map spawns, at the skill it was
        // left at.
        let kept_level = match (&entry.arrival, host.as_ref()) {
            (Some(_), Some(host)) => host
                .saved_level(&map)
                .map(SavedLevel::read)
                .transpose()
                .map_err(|e| Error::Load(e.to_string()))?,
            _ => None,
        };
        if let (Some(level), Some(host)) = (&kept_level, host.as_mut()) {
            host.set_skill(level.skill);
        }
        let gamedir = self.quake_world_gamedir(host.as_ref());
        let startup = self.startup_text(host.as_ref(), gamedir.as_deref(), startup);
        // QW-15.1: QuakeWorld's search path, `id1`, `qw` and the gamedir; H2-8: Hexen II's,
        // `data1` and the mission pack; else Quake's.
        let open = || -> Result<Vfs<StdFs>, Error> {
            match self.definition {
                qc_progs::Game::Quake => Vfs::new(StdFs, &engine, "."),
                qc_progs::Game::QuakeWorld => {
                    Vfs::quake_world(StdFs, &engine, ".", gamedir.as_deref())
                }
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
        };
        let vfs = open()?;
        let read = |name: &str| -> Result<Vec<u8>, Error> {
            vfs.load(name.as_bytes())
                .map_err(|e| Error::Load(format!("{name}: {e}")))?
                .map(LoadedFile::into_bytes)
                .ok_or_else(|| {
                    let searched: Vec<&str> = vfs.elements().iter().map(Element::name).collect();
                    Error::Load(format!(
                        "{name} is in none of the folders and paks the game searches: {}",
                        searched.join(", ")
                    ))
                })
        };
        let palette = Palette::read(&read("gfx/palette.lmp")?)
            .map_err(|e| Error::Load(e.to_string()))?
            .with_gamma(gamma)
            .with_glowing(self.definition.into());
        let name = format!("maps/{map}.bsp");
        let bytes = read(&name)?;
        // H2-10.1: Hexen II's maps are BSP29 with eight hulls in each model.
        let format = qs_bsp::BspFormat::from(self.definition);
        let bsp = Bsp::read_format(&bytes, BspLoader::default(), format, &[])
            .map_err(|e| Error::Load(e.message(&name)))?;
        // QW-13.8: the map's `checksum2`, which a QuakeWorld client sends with `prespawn`.
        let map_checksum2 = bsp.map_checksums().checksum2;
        // QW-1.1: QuakeWorld's server reads `qwprogs.dat`, and `progs.dat` without one; H2-2.4:
        // Hexen II's the one `maplist.txt` names for the map.
        let progs_name = match self.definition {
            qc_progs::Game::QuakeWorld if vfs.find(b"qwprogs.dat").is_some() => {
                "qwprogs.dat".to_owned()
            }
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => "progs.dat".to_owned(),
            qc_progs::Game::Hexen2 => vfs.hexen2_progs(&map),
        };
        let progs_name = progs_name.as_str();
        let mut progs_bytes = read(progs_name)?;
        // RRE-4.1: QuakeSpasm gives the rerelease's named functions their builtins as it loads the
        // progs, and RRE-4.2 its table then runs to 92.
        let builtins = patch_builtins(&mut progs_bytes);
        let progs = Progs::read_with(&progs_bytes, ReadOptions::of(self.definition))
            .map_err(|e| Error::Load(format!("{progs_name}: {e}")))?;
        // The world reads the other models the progs precaches, such as the health boxes, from the
        // same search path; so do the client and the renderer.
        let reader = || -> Result<Reader, Error> {
            let files = open()?;
            Ok(Rc::new(move |name: &str| {
                files
                    .load(name.as_bytes())
                    .ok()
                    .flatten()
                    .map(LoadedFile::into_bytes)
            }))
        };
        // INPUT-3.5: in QuakeSpasm's look the host's own `default.cfg` covers id1's.
        let files = || -> Result<Reader, Error> {
            let config = self.definition.config_path();
            Ok(host_files(reader()?, look, self.definition, move || {
                config.as_ref().and_then(|path| std::fs::read(path).ok())
            }))
        };
        // The search-path element a file is found in, which decides whether an MD5 model
        // replaces its `.mdl` (REND-12.1).
        let ranker = || -> Result<Ranker, Error> {
            let files = open()?;
            Ok(Box::new(move |name: &str| {
                files.find(name.as_bytes()).map(|file| file.element())
            }))
        };
        // RRE-1.6, RRE-1.10: the rerelease's strings, read before the map as QuakeSpasm's
        // `LOC_Init` reads them, from the search path, the base directory or `QuakeEX.kpf`.
        let text = self.localization(&vfs)?;
        // NET-7.1: `-listen`'s slots; a new game of several sets `deathmatch` 1, and coop
        // `coop` 1, which a later level keeps in its host.
        let maxplayers = self.maxplayers();
        self.check_players(maxplayers)?;
        let settings = if host.is_none() {
            self.new_game_settings(maxplayers)
        } else {
            Vec::new()
        };
        let mut describer = Describer {
            read: reader()?,
            rank: ranker()?,
            path_ids: vfs.path_ids(),
            rules: MdlRules::from(self.definition),
            liquids: Liquids::from(self.definition),
        };
        // BSP-19.1: Quake's server spawns from the `.ent` file QuakeSpasm finds, H2-10.4:
        // Hexen II's from uHexen2's, and QuakeWorld's from the lump.
        let EntFile {
            text: external_entities,
            printed: ent_printed,
        } = describer.external_entities(EntSearch::from(self.definition), &name, bsp.entity_lump);
        // H2-6.1: only Hexen II's server loads strings.txt, and fails without a line of it.
        let host_strings = match self.definition {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => HostStrings::default(),
            qc_progs::Game::Hexen2 => {
                let bytes = vfs
                    .load(HostStrings::FILE.as_bytes())
                    .ok()
                    .flatten()
                    .ok_or_else(|| {
                        Error::Load("Host_LoadStrings: couldn't load strings.txt".to_owned())
                    })?;
                HostStrings::parse(&bytes.into_bytes()).map_err(|e| Error::Load(e.to_string()))?
            }
        };
        // H2-23.2: the status bar reads the same lines, `Host_GetString`'s.
        let bar_strings: Vec<Vec<u8>> = host_strings.lines().map(<[u8]>::to_vec).collect();
        let found = match text {
            Some(_) => LocFile::Found,
            None => LocFile::Missing,
        };
        let localization = text.map_or_default(|text| Localization::loc_load_file(&text));
        // RRE-1.11: a progs printing keys this localization has no text for is told of.
        let missing = localization.missing_keys(progs.strings());
        let untranslated = missing.first().map(|first| {
            let line = found.missing_keys_line(missing.len(), &String::from_utf8_lossy(first));
            tracing::warn!("{line}");
            (ConsolePrint::Always, line)
        });
        let options = LoadOptions {
            external_entities,
            localization,
            host_strings,
            builtins,
            carried,
            edition: vfs.edition(),
            host,
            // PHYS-13.7: `COM_Path_f`'s lines, an archive with its count of files.
            search_path: vfs
                .elements()
                .iter()
                .map(|element| match element {
                    Element::Archive(archive) => {
                        format!("{} ({} files)", archive.name(), archive.file_count())
                    }
                    Element::Directory(directory) => directory.name().to_owned(),
                })
                .collect(),
            // QW-13.12: only QuakeWorld's `download` reads them, and the game reads its progs
            // as Quake's, `Progs::read`.
            packed_files: std::collections::BTreeSet::new(),
            seed: None,
            settings,
            // NET-6.11: QuakeSpasm's `-protocol`, which a later level's kept host overrides.
            protocol: self.protocol.version(),
            // QW-23.4: `-cheats`, which a later level's kept host overrides.
            cheats: if self.cheats {
                qs_sim::Cheats::Allowed
            } else {
                qs_sim::Cheats::Refused
            },
            startup,
            // PHYS-13.13: the words `stuffcmds` reads.
            command_line: qs_sim::CommandLine::new(engine.clone()),
            // EDICT-1.10, LIMIT-6.3: the game has id's limits.
            room: Room::default(),
            maxplayers,
            profile: qs_sim::EngineProfile::Id,
            // QW-15.3: `com_basedir`, `-basedir`'s or the current directory.
            basedir: self.base_dir_name(),
            // QW-18.2: `snap`'s uploads, on the disk under the working directory.
            files: qs_sim::Files::new(Rc::new(DiskFiles)),
            // H2-16.1: only Hexen II's level commands name a start spot.
            startspot: entry.spot.clone(),
        };
        // BRIDGE-3.4, WORLD-9.4: the line of each statement, from the `.lno` beside the progs when
        // it is one for this progs (LNO-4.1).
        let lines = read("progs.lno")
            .ok()
            .and_then(|bytes| LnoFile::read(&bytes).ok())
            .filter(|lno| lno.matches_header(progs.header()).is_ok())
            .map_or_default(|lno| lno.lines);
        // BRIDGE-3.4: a load the QuakeC stops says where, as a failed frame's qc/error does.
        let failed = |error: WorldError| Error::Load(load_failure(&progs, &lines, &error));
        let mut world = World::prepare(&progs, &map, &bsp, files()?, options)
            .map_err(|e| Error::Load(e.to_string()))?;
        // QW-22.4: the last level's clients are still in their slots.
        let kept = match world.game() {
            qc_progs::Game::QuakeWorld => world.is_client_active(ClientId::FIRST),
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => false,
        };
        let client_link = if kept {
            ClientLink::Kept
        } else {
            ClientLink::Connected
        };
        // BSP-26.1: Quake's server map, a BSP29, takes an external `.vis` file's visibility and
        // leaves while `external_vis` is set, before its entities spawn (BSP-26.5).
        let mut vis_printed = Vec::new();
        let mut vis_file = None;
        let reads_vis = match self.definition {
            qc_progs::Game::Quake => true,
            qc_progs::Game::QuakeWorld | qc_progs::Game::Hexen2 => false,
        };
        if reads_vis
            && bsp.version == BspVersion::Bsp29
            && world.setting("external_vis").is_some_and(|on| on != 0.0)
        {
            let search = describer.external_vis(&name, vfs.game_dir());
            vis_printed = search.printed;
            if let Some(file) = search.file {
                let read = file.read();
                vis_printed.extend(read.printed);
                if let Some(vis) = read.vis {
                    let patched = bsp
                        .clone()
                        .with_external_vis(vis, BspLoader::default())
                        .map_err(|e| Error::Load(e.message(&name)))?;
                    world.use_map_bsp(&patched);
                    vis_file = Some(file);
                }
            }
        }
        // CLIENT-3.4: a mission pack's server sends the weapon as its bit number (NET-4.4).
        let played = qs_client::MissionPacks::for_game_dirs(vfs.game_names());
        world.set_game(played.server());
        // WORLD-9.6, WORLD-9.7: a level started from a debugged one spawns watched by its
        // breakpoints; a stop holds the load, and the rest of it waits for the spawning to end.
        // H2-26.8, PHYS-13.14: a spawn, settle or connection the QuakeC stops leaves the level
        // loaded with its server stopped, as `Host_Error` does, not the host.
        // H2-27.15: a start at the menu spawns nothing.
        let mut stopped = None;
        let runs = entry.opening == Opening::Level;
        let held = match (entry.opening, watched) {
            (Opening::Menu, _) => None,
            (Opening::Level, Some(Watched { debugger, level })) => {
                HeldSpawn::spawn(&mut world, &progs, debugger)
                    .map_err(failed)?
                    .map(|spawn| (spawn, level))
            }
            (Opening::Level, None) => {
                stopped = world.spawn_map(&progs).err();
                None
            }
        };
        if runs && held.is_none() && stopped.is_none() {
            stopped = world.settle(&progs).err();
        }
        if runs && held.is_none() && stopped.is_none() {
            // PHYS-10.5: a saved game is read over the settled map before the client enters.
            if let Some(save) = save {
                world
                    .restore(&progs, save)
                    .map_err(|e| Error::Load(e.to_string()))?;
            }
            // H2-16.7: a level of the unit is restored over the settled map, and its clients
            // as they enter.
            if let Some(arrival) = entry.arrival {
                world
                    .arrive(&progs, kept_level.as_ref(), arrival)
                    .map_err(|e| Error::Load(e.to_string()))?;
            }
            // QW-21.16: a QuakeWorld client connects itself once it is made.
            match world.game() {
                qc_progs::Game::QuakeWorld => {}
                qc_progs::Game::Quake | qc_progs::Game::Hexen2 => {
                    stopped = world.connect(&progs).err()
                }
            }
        }
        let spawned = runs && held.is_none() && stopped.is_none();

        let reporting = if self.bridge.is_some() {
            Reporting::Bridge
        } else {
            Reporting::Off
        };
        let mut game = Game::new(world, progs_bytes.clone(), reporting);
        // BOT-9.1: a game with room for bots has their graph made beside it.
        game.set_map_bsp(bytes.clone());
        // INPUT-3.7: what the startup configuration printed, shown as the map starts.
        game.report_console();
        if let Some(line) = untranslated {
            game.console_print(line);
        }
        // BSP-19.4: what `Mod_LoadEntities` printed, only while it looked for a `.ent`.
        if game
            .world()
            .setting("external_ents")
            .is_some_and(|on| on != 0.0)
        {
            for line in ent_printed {
                game.console_print(line);
            }
        }
        let stopped = stopped.map(|error| {
            let message = load_failure(&progs, &lines, &error);
            (error, message)
        });
        if let Some((_, message)) = stopped.as_ref().filter(|_| ends_on_stop) {
            return Err(Error::Load(message.clone()));
        }
        game.set_lines(lines);
        game.set_files(files()?);
        match (held, &stopped, entry.opening) {
            (Some((spawn, level)), _, _) => game.hold_load(spawn, level, progs_name),
            (None, None, Opening::Level) => game.announce(progs_name, &map),
            (None, None, Opening::Menu) => game.shut_down_server(),
            (None, Some((error, message)), _) => game.stop_server(&progs, error, message),
        }
        // The client reads the serverinfo and the spawn messages the connection wrote; a
        // QuakeWorld client signs on over the frames, sending `prespawn` with the map's
        // `checksum2` (QW-14.2).
        let mut client = match game.world().game() {
            qc_progs::Game::QuakeWorld => {
                // QW-21.1: the first local client's qport, as the world connected it.
                let mut client =
                    Client::quake_world(played, map_checksum2, qs_sim::NetAdr::local_client(0).1);
                // QW-24.6: its downloads, on the disk under `com_basedir`.
                client.set_files(
                    qs_sim::Files::new(Rc::new(DiskFiles)),
                    &self.base_dir_name(),
                );
                client
            }
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => match vfs.edition() {
                // H2-18: Hexen II's client, reading protocol 19 with its edition's intermissions.
                qs_vfs::GameEdition::Hexen2 {
                    edition,
                    mission_pack,
                } => Client::hexen2(edition, mission_pack),
                qs_vfs::GameEdition::Quake(_) => Client::new(played),
            },
        };
        // RRE-5.2: a centre print among the spawn messages is kept as `scr_usekfont` says.
        client.set_center_wrap(HostSettings::center_wrap(|name| game.world().setting(name)));
        let mut rand = Rand::new();
        // QW-21.16: the first player's QuakeWorld client connects through id's handshake; a
        // level that kept the last one's clients connects none (QW-22.4).
        let handshake = if spawned
            && client_link == ClientLink::Connected
            && match client.game_state() {
                GameState::QuakeWorld(_) => true,
                GameState::Quake | GameState::Hexen2(_) => false,
            } {
            Loopback::FIRST.handshake(game.world_mut(), &progs, &mut client)?
        } else {
            Vec::new()
        };
        // CLIENT-10.2: a demo being recorded takes the connection's messages as they are read.
        // QW-14.9: a QuakeWorld client's first frame waits for the host's clock.
        let quake_world_client = match client.game_state() {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        };
        let events = match recorder {
            // QW-22.4: the kept client reads its slot's packets, and this one none.
            _ if client_link == ClientLink::Kept => Ok(Vec::new()),
            _ if quake_world_client => Loopback::FIRST.exchange(
                game.world_mut(),
                &mut client,
                0.0,
                (&mut describer, &mut rand),
            ),
            Some(recorder) => {
                let packets = Loopback::FIRST.receive(game.world_mut());
                // The messages kept for a recording started later are this connection's.
                recorder.clear_signons();
                client.frame_recorded(0.0, &packets, recorder, &mut describer, &mut rand)
            }
            None => {
                let packets = Loopback::FIRST.receive(game.world_mut());
                client.frame(0.0, &packets, &mut describer, &mut rand)
            }
        }
        .map_err(|e| Error::Load(format!("client: {e}")))?;
        let events = [handshake, events].concat();
        Loopback::FIRST.answer(game.world_mut(), &events);
        let sounds = reader()?;
        let output = if self.view_script.is_some() {
            Device::Capture
        } else if self.nosound {
            Device::None
        } else {
            Device::Default
        };
        let printed = events
            .iter()
            .filter_map(|event| match event {
                Event::Print(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        // SND-6.4, SND-6.5: the CD's music, the mission pack's own CD for its game, never in a
        // capture, which id's engine has none of to compare.
        let cd = match output {
            Device::Capture => None,
            Device::Default | Device::None if self.nocdaudio => None,
            Device::Default | Device::None => self
                .cd_image
                .clone()
                .or_else(|| {
                    let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
                    Some(base.join(cd_sheet(vfs.game_names()))).filter(|cue| cue.is_file())
                })
                .and_then(|cue| CdImage::open(&cue)),
        };
        // RRE-3.5: the music files, from the same search path, and never in a capture, as the CD;
        // H2-26.6: then Hexen II's install's own `music/`; H2-18.15: each with where it was
        // found, for a song's players to be ranked by it.
        let music: Box<dyn MusicFiles> = match output {
            Device::Capture => Box::new(NoMusic),
            Device::Default | Device::None => {
                let base = self.basedir.clone().unwrap_or_else(|| PathBuf::from("."));
                Box::new(GameMusic {
                    read: Rc::clone(&sounds),
                    rank: ranker()?,
                    path_ids: vfs.path_ids(),
                    root: RootMusic::open(self.definition, &base),
                })
            }
        };
        let mut audio = Audio::open(Box::new(move |name: &str| sounds(name)), output, cd, music);
        // H2-18.16: only Hexen II plays MIDI songs, on the SoundFont read while the map loads.
        match self.definition {
            qc_progs::Game::Hexen2 => {
                if let Err(error) = qs_sound::MidiStream::prepare() {
                    tracing::debug!(%error, "the SoundFont is read with the first song");
                }
            }
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => {}
        }
        audio.follow_settings(game.world());
        audio.handle(&events, &mut rand);
        let mut pics = Pics::new();
        pics.add_wad(&read("gfx.wad")?, &palette)
            .map_err(|e| Error::Load(e.to_string()))?;
        for lmp in LMPS {
            if let Ok(bytes) = read(lmp) {
                pics.add_lmp(lmp, &bytes, &palette)
                    .map_err(|e| Error::Load(e.to_string()))?;
            }
        }
        match client.game_state_mut() {
            GameStateMut::Hexen2(hexen2) => {
                // H2-23.1: Hexen II's own font, which `Draw_Init` fails without.
                pics.add_hexen2_conchars(&read(HEXEN2_CONCHARS)?, &palette)
                    .map_err(|e| Error::Load(e.to_string()))?;
                // H2-23.9: the backtile around the view, which `Draw_Init` fails without too.
                pics.add_hexen2_backtile(&read(HEXEN2_BACKTILE)?, &palette)
                    .map_err(|e| Error::Load(e.to_string()))?;
                // H2-23.10: the console's background, which `Draw_Init` fails without as well.
                pics.add_hexen2_conback(&read(HEXEN2_CONBACK)?, &palette)
                    .map_err(|e| Error::Load(e.to_string()))?;
                // H2-23.7: `CL_LoadPuzzleStrings`, nothing without the file.
                let puzzles = read(HEXEN2_PUZZLES).map_or_else(
                    |_| PuzzleNames::default(),
                    |bytes| PuzzleNames::parse(&bytes),
                );
                // H2-23.2: the bar's pictures, each one `Draw_CachePic` would find.
                for lmp in Hexen2Bar::pictures(&puzzles) {
                    if let Ok(bytes) = read(&lmp) {
                        pics.add_lmp(&lmp, &bytes, &palette)
                            .map_err(|e| Error::Load(e.to_string()))?;
                    }
                }
                // H2-27: the menus' pictures, the help pages opaque as `Draw_CachePicNoTrans` loads
                // them, and the big font with its 0s transparent.
                for lmp in MENU_HEXEN2_PICTURES {
                    if let Ok(bytes) = read(lmp) {
                        pics.add_lmp(lmp, &bytes, &palette)
                            .map_err(|e| Error::Load(e.to_string()))?;
                    }
                }
                for lmp in MENU_HEXEN2_HELP {
                    if let Ok(bytes) = read(lmp) {
                        pics.add_opaque_lmp(lmp, &bytes, &palette)
                            .map_err(|e| Error::Load(e.to_string()))?;
                    }
                }
                if let Ok(bytes) = read(MENU_BIGFONT).or_else(|_| read(MENU_BIGFONT_OLD)) {
                    pics.add_hexen2_bigfont(&bytes, &palette)
                        .map_err(|e| Error::Load(e.to_string()))?;
                }
                // H2-24.5: the intermissions' pictures, their transparent index drawn white.
                for lmp in Hexen2::intermission_pictures() {
                    if let Ok(bytes) = read(lmp) {
                        pics.add_opaque_lmp(lmp, &bytes, &palette)
                            .map_err(|e| Error::Load(e.to_string()))?;
                    }
                }
                // H2-24.4: `CL_LoadInfoStrings`, the mission pack's objectives, which it needs.
                let objectives = match hexen2.mission_pack() {
                    MissionPack::Present => {
                        InfoStrings::parse(&read(HEXEN2_OBJECTIVES).map_err(|_| {
                            Error::Load("CL_LoadInfoStrings: couldn't load infolist.txt".to_owned())
                        })?)
                        .ok_or_else(|| {
                            Error::Load("CL_LoadInfoStrings: no string lines found".to_owned())
                        })?
                    }
                    MissionPack::Absent => InfoStrings::default(),
                };
                hexen2.set_bar_texts(BarTexts {
                    strings: bar_strings,
                    puzzles,
                    class_colors: read(HEXEN2_PLAYER_COLORS).ok().map(ClassColors::new),
                    objectives,
                });
            }
            GameStateMut::Quake | GameStateMut::QuakeWorld(_) => {}
        }
        // BSP-19.1: the client reads the world's keys from the text the server spawned.
        let mut play = Play::new(palette.clone(), pics, game.world().map_text());
        play.look = look;
        describer.load_models(&mut play, &mut client, &bsp)?;
        play.load_sky(&*reader()?);
        let WorldMesh {
            mesh,
            instances,
            printed: lit_printed,
        } = describer.map_mesh((&map, &bytes), game.world(), (&palette, look))?;
        if let Some(line) = lit_printed {
            game.console_print(line);
        }
        // BSP-26.3: `Mod_LoadBrushModel` reads the `.vis` after the `.lit`.
        for line in vis_printed {
            game.console_print((ConsolePrint::Developer, line));
        }
        play.set_instances(instances);
        let placed = at.map(|[x, y, z, yaw]| {
            let mut camera = Camera::new([x, y, z], Degrees::new(yaw));
            camera.turn(Degrees::new(0.0), Degrees::new(PLACED_PITCH));
            camera
        });
        let camera = placed
            .or_else(|| show.and_then(|surface| facing(&mesh, surface)))
            .or_else(|| start(game.world().map_text()))
            .unwrap_or_else(|| {
                let [a, b, c] = mesh.mins;
                let [x, y, z] = mesh.maxs;
                Camera::new(
                    [(a + x) / 2.0, (b + y) / 2.0, (c + z) / 2.0],
                    Degrees::new(0.0),
                )
            });
        let bsp = MapBsp::read(bytes.clone(), vis_file, format)
            .map_err(|e| Error::Load(e.message(&name)))?;
        Ok(Loaded {
            map,
            mesh,
            play,
            game,
            audio,
            client,
            bsp,
            describer,
            rand,
            camera,
            printed,
            client_link,
            demos: Demos::new(),
        })
    }

    /// The demo file `file` in the game directory, `q_snprintf (name, sizeof(name), "%s/%s",
    /// com_gamedir, Cmd_Argv(1))` (CLIENT-10.3).
    pub(crate) fn demo_path(&self, file: &str) -> PathBuf {
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(file);
        PathBuf::from(path)
    }

    /// `<name>.sav` in the game directory, `COM_DefaultExtension (name, ".sav")`.
    fn save_path(&self, name: &str) -> PathBuf {
        let mut file = name.to_owned();
        if Path::new(name).extension().is_none() {
            file.push_str(".sav");
        }
        // `sprintf ("%s/%s", com_gamedir, name)`: the name stays under the game directory, even
        // one that is absolute on its own.
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(file);
        PathBuf::from(path)
    }

    /// `M_ScanSaves`' files (MENU-6.1): the text of `s0.sav` to `s11.sav` in the game directory,
    /// `None` for each that does not open.
    pub(crate) fn saves(&self) -> [Option<Vec<u8>>; MENU_SAVEGAMES] {
        let dir = self.game_dir();
        core::array::from_fn(|n| {
            let file = match self.definition {
                // H2-27.7: Hexen II's `M_ScanSaves` reads `s<n>/info.dat`.
                qc_progs::Game::Hexen2 => dir.join(format!("s{n}")).join(HEXEN2_INFO),
                qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => dir.join(format!("s{n}.sav")),
            };
            std::fs::read(file).ok()
        })
    }

    /// Hexen II's `Host_DeleteSave` of the menu's slot `s<n>` (H2-27.7): its `.gip` files and
    /// `info.dat` removed, then the directory, each left as it is when it cannot be.
    pub(crate) fn delete_hexen2_save(&self, slot: SaveSlot) {
        let dir = self.hexen2_save_dir(&slot.name());
        // `Host_DeleteSave` checks no result: what cannot be removed stays.
        let removed = [
            Self::remove_gip_files(&dir),
            std::fs::remove_file(dir.join(HEXEN2_INFO)),
            std::fs::remove_dir(&dir),
        ];
        for error in removed.into_iter().filter_map(Result::err) {
            tracing::debug!(%error, dir = %dir.display(), "deleting a saved game");
        }
    }
}

/// The mission packs' CDs in GOG's release, by the game directory that plays each (SND-6.5),
/// Scourge of Armagon's first.
const CD_SHEETS: [(&str, &str); 2] = [("hipnotic", "gamea.cue"), ("rogue", "gamed.cue")];

/// The cue sheet in the game root whose CD the game's music plays from (SND-6.4, SND-6.5):
/// GOG's `gamea.cue` for Scourge of Armagon when a game directory (FS-1.13) is `hipnotic`,
/// `gamed.cue` for Dissolution of Eternity when one is `rogue`, without case, else
/// `game.cue`, Quake's own.
fn cd_sheet<S: AsRef<str>>(game_names: &[S]) -> &'static str {
    CD_SHEETS
        .iter()
        .find(|(dir, _)| {
            game_names
                .iter()
                .any(|name| name.as_ref().eq_ignore_ascii_case(dir))
        })
        .map_or("game.cue", |&(_, sheet)| sheet)
}

#[cfg(test)]
mod tests;

/// The breakpoints a level loads with, and the level, which a stop in a spawn function holds
/// to load again once its spawning ends (WORLD-9.7).
pub(crate) struct Watched {
    /// The last level's debugger, from the start of the spawning.
    pub(crate) debugger: Debugger,
    /// The level.
    pub(crate) level: NextLevel,
}

/// What the host does after a host command (PHYS-13.6).
pub(crate) enum Acted {
    /// Plays this level now.
    Load(Box<Loaded>),
    /// Stops.
    Quit,
    /// Goes on as it was.
    Stay,
}

/// What a map load's host starts from.
pub(crate) enum Start {
    /// A new host, with or without its startup configuration (INPUT-3.7).
    New(Startup),
    /// The last level's host, kept (MOVE-6.3, PHYS-12.3).
    Kept(Box<HostState>),
}

impl Start {
    /// Whether a level whose spawn the QuakeC stops ends the load (PHYS-13.14): a host
    /// started with no startup script (headless, a view script, `--timerefresh`) has no one at
    /// its console to load another, where the window and a level loaded later go on with
    /// their server stopped.
    pub(crate) const fn ends_on_stop(&self) -> bool {
        matches!(self, Self::New(Startup::Bare))
    }

    /// The kept host state for [`LoadOptions::host`] and the console text for
    /// [`LoadOptions::startup`]: `definition`'s startup script only for a new host that runs
    /// it (INPUT-3.7, H2-26.1).
    pub(crate) fn host_and_startup(
        self,
        definition: qc_progs::Game,
    ) -> (Option<HostState>, Vec<u8>) {
        match self {
            Self::New(Startup::Script) => (None, definition.startup().to_vec()),
            Self::New(Startup::Bare) => (None, Vec::new()),
            Self::Kept(host) => (Some(*host), Vec::new()),
        }
    }
}

/// A Hexen II saved game's description, beside its `.gip` files (H2-16.8).
const HEXEN2_INFO: &str = "info.dat";
/// Hexen II's font, `Draw_Init`'s `char_texture` (H2-23.1).
const HEXEN2_CONCHARS: &str = "gfx/menu/conchars.lmp";
/// Hexen II's console background, `Draw_Init`'s `conback` (H2-23.10).
const HEXEN2_CONBACK: &str = "gfx/menu/conback.lmp";
/// Hexen II's backtile, `Draw_Init`'s `draw_backtile` (H2-23.9).
const HEXEN2_BACKTILE: &str = "gfx/menu/backtile.lmp";
/// `CL_LoadPuzzleStrings`' file (H2-23.7).
const HEXEN2_PUZZLES: &str = "puzzles.txt";
/// `playerTranslation`, which `FindColor` reads (H2-23.6).
const HEXEN2_PLAYER_COLORS: &str = "gfx/player.lmp";
/// The map the host opens on with none named: Quake's `start`, and for Hexen II the first
/// level's, whose files are read behind the menu (H2-27.15).
const START_MAP: &str = "start";
const HEXEN2_MENU_MAP: &str = "demo1";
/// `infolist.txt`, the mission pack's objectives (H2-24.4).
const HEXEN2_OBJECTIVES: &str = "infolist.txt";

/// How a level is entered: Hexen II's start spot (H2-16.1) and how its clients come to a
/// level the hub may keep (H2-16.7). The default is a level spawned anew with no spot.
#[derive(Clone, Debug, Default)]
pub(crate) struct Entry {
    pub(crate) spot: Option<String>,
    pub(crate) arrival: Option<Arrival>,
    pub(crate) opening: Opening,
}

/// What the host opens on (H2-27.15): a level, or, for Hexen II started with no map, the
/// menu its `hexen.rc` opens, with the level's files read and no server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Opening {
    /// The level, spawned and entered.
    #[default]
    Level,
    /// No level: its map is read for the client and the renderer, never spawned.
    Menu,
}

/// Whether a new host runs its game's startup script before its first map's settings are read
/// (INPUT-3.7, H2-26.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Startup {
    /// The game's startup script, `exec quake.rc` as QuakeSpasm's `Host_Init` runs it or
    /// `exec hexen.rc` as uHexen2's does: the windowed host's.
    Script,
    /// Nothing: a headless run starts from the defaults, as a scenario needs.
    Bare,
}

/// What a load `error` stopped by the QuakeC says: its message, then the function it stopped in
/// and, with the `.lno`'s `lines`, its file and line (BRIDGE-3.4), as a failed frame's
/// `qc/error` names them, so the IDE can say where a spawn function failed.
pub(crate) fn load_failure(progs: &Progs<'_>, lines: &[i32], error: &WorldError) -> String {
    let run = match error {
        WorldError::Spawn(LoadError::Run(run)) | WorldError::Frame(run) => run,
        WorldError::Spawn(LoadError::Spawn(_))
        | WorldError::Progs(_)
        | WorldError::MissingModel(_)
        | WorldError::Hub(_) => {
            return error.to_string();
        }
    };
    let Some(inner) = run.trace.iter().find(|entry| entry.function > 0) else {
        return error.to_string();
    };
    let place = locate(progs, lines, inner.function, inner.statement);
    // L-168: a message that ends its own line, as `objerror ("...\n")` does, keeps the place
    // on its line.
    let said = error.to_string();
    let said = said.trim_end();
    match place.source {
        Some((file, line)) if line > 0 && !file.is_empty() => {
            format!("{said}, in {} at {file}:{line}", place.function)
        }
        Some(_) | None => format!("{said}, in {}", place.function),
    }
}
