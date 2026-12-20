// SPDX-License-Identifier: GPL-3.0-or-later

//! A context for the map editor's own tests: a map store, with a project and a game that
//! answer what a test gives them, in place of the IDE's workbench and preview.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or offset is a failed test"
)]

use qs_units::{DBounds, DVec3};
use std::path::{Path, PathBuf};

use qs_commands::{Precondition, Preconditions, Registry, Session};
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_wad::write::WadBuilder;
use serde_json::json;

use qs_bsp::BspFormat;
use qs_map_gen::Roster;

use super::{
    ClassInfo, EntityCheck, EntityProblem, GameFolders, HasMap, LiveChange, LiveMap, MapDocument,
    MapGame, MapProject, MapStore, register_map_edit, register_map_game,
};

/// A map store with a project and, when a test gives it one, a game.
#[derive(Default)]
pub struct MapContext {
    pub store: MapStore,
    pub project: TestProject,
    pub game: Option<TestGame>,
}

impl MapContext {
    /// A session over `self` with every map command.
    pub(crate) fn into_session(self) -> Session<Self> {
        let mut registry = Registry::new();
        register_map_edit(&mut registry).unwrap();
        register_map_game(&mut registry).unwrap();
        Session::new(self, registry)
    }

    /// A session over a context with no project and no game.
    pub fn session() -> Session<Self> {
        Self::default().into_session()
    }

    /// A session over a context whose project's folder is `root`, with no game.
    pub fn in_project(root: &Path) -> Session<Self> {
        Self {
            project: TestProject {
                root: Some(root.to_path_buf()),
                ..TestProject::default()
            },
            ..Self::default()
        }
        .into_session()
    }

    /// A session over a context with no project and no game, the map at `path` open.
    pub fn opened(path: &Path) -> Session<Self> {
        let mut session = Self::session();
        session
            .execute(super::MAP_OPEN, json!({ "path": path }))
            .unwrap();
        session
    }

    /// The open map.
    pub fn map(&self) -> Option<&MapDocument> {
        self.store.map()
    }
}

impl Preconditions for MapContext {
    fn is_met(&self, precondition: Precondition) -> bool {
        match precondition {
            Precondition::Project => self.project.root.is_some(),
            Precondition::Map => self.store.map().is_some(),
            Precondition::Game => self.game.is_some(),
            Precondition::PausedGame | Precondition::ProjectGame => false,
        }
    }
}

impl HasMap for MapContext {
    type Project = TestProject;
    type Live = TestGame;

    fn map_store(&mut self) -> &mut MapStore {
        &mut self.store
    }

    fn map_project(&mut self) -> &mut TestProject {
        &mut self.project
    }

    fn live_map(&mut self) -> Option<&mut TestGame> {
        self.game.as_mut()
    }
}

/// The game a test's project plays: its maps' format and its levels' classes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestPlayed {
    pub maps: BspFormat,
    pub roster: Roster,
}

impl MapGame for TestPlayed {
    fn maps(self) -> BspFormat {
        self.maps
    }

    fn roster(self) -> Roster {
        self.roster
    }
}

/// A project that is what a test says: the game it plays, its folder, its classes, the keys
/// its code fires entities by and its check of a map's entities. It counts how often its
/// classes are read, as a real project reads them from its code each time.
#[derive(Default)]
pub struct TestProject {
    pub game: TestPlayed,
    pub root: Option<PathBuf>,
    pub classes: Vec<ClassInfo>,
    pub targeting: Vec<String>,
    pub check: Option<fn(&MapFile) -> Vec<EntityProblem>>,
    /// How many times its classes have been read.
    pub class_reads: usize,
}

impl MapProject for TestProject {
    type Game = TestPlayed;

    fn played_game(&self) -> TestPlayed {
        self.game
    }

    fn project_root(&self) -> Option<PathBuf> {
        self.root.clone()
    }

    fn entity_classes(&mut self) -> Vec<ClassInfo> {
        self.class_reads = self.class_reads.saturating_add(1);
        self.classes.clone()
    }

    fn targeting_keys(&mut self) -> Vec<String> {
        self.targeting.clone()
    }

    fn entity_check(&mut self) -> Option<EntityCheck> {
        let check = self.check?;
        Some(Box::new(check))
    }
}

/// A game that records what the map editor tells it.
#[derive(Default)]
pub struct TestGame {
    /// The folders its files are read from.
    pub folders: GameFolders,
    /// The map it plays, in step with the editor.
    pub playing: Option<PathBuf>,
    /// The changes sent to it, in order.
    pub sent: Vec<LiveChange>,
    /// The maps it was told were read again.
    pub reread: Vec<PathBuf>,
}

impl LiveMap for TestGame {
    type Game = TestPlayed;

    fn plays_in_step(&self, map: &Path) -> bool {
        self.playing.as_deref() == Some(map)
    }

    fn send_changes(&mut self, _: &Path, _: &[Entity], changes: &[LiveChange]) {
        self.sent.extend_from_slice(changes);
    }

    fn read_again(&mut self, map: &Path) {
        self.reread.push(map.to_path_buf());
    }

    fn game_folders(&self, _: TestPlayed) -> GameFolders {
        self.folders.clone()
    }
}

/// A texture lump `name`, 16 by 16, every pixel 1.
fn miptex(name: &str) -> Vec<u8> {
    let mut lump = name.as_bytes().to_vec();
    lump.resize(16, 0);
    for value in [16_u32, 16, 40, 40 + 256, 40 + 256 + 64, 40 + 256 + 64 + 16] {
        lump.extend_from_slice(&value.to_le_bytes());
    }
    lump.resize(40 + 256 + 64 + 16 + 4, 1);
    lump
}

/// A room of six walls of `wall` around -128 to 128, its +y wall left out when `open`, the
/// first wall's texture `first`, with a player start inside, naming `test.wad`; written with
/// that WAD (holding only `wall`) into a folder of its own; the map's path.
pub fn room(name: &str, first: &str, open: Opening) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-wb-compile-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut wad = WadBuilder::new();
    wad.add(b"wall", qs_wad::WAD_TYP_MIPTEX, miptex("wall"))
        .unwrap();
    std::fs::write(dir.join("test.wad"), wad.to_bytes().unwrap()).unwrap();
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n\"wad\" \"test.wad\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"0 0 24\"\n}\n",
    )
    .unwrap();
    let surface = |texture: &str| Surface {
        texture: texture.as_bytes().to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let (a, b) = (128.0, 144.0);
    let walls = [
        ([-b, -b, -b], [b, b, -a]),
        ([-b, -b, a], [b, b, b]),
        ([-b, -b, -a], [-a, b, a]),
        ([a, -b, -a], [b, b, a]),
        ([-a, -b, -a], [a, -a, a]),
        ([-a, a, -a], [a, b, a]),
    ];
    let kept = match open {
        Opening::Sealed => walls.len(),
        Opening::Open => walls.len().saturating_sub(1),
    };
    for (i, (min, max)) in walls.into_iter().take(kept).enumerate() {
        let texture = if i == 0 { first } else { "wall" };
        let brush = Brush::cuboid(
            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
            &surface(texture),
        )
        .unwrap();
        file.entities[0].items.push(Item::Brush(brush));
    }
    let path = dir.join(format!("{name}.map"));
    std::fs::write(&path, file.to_bytes()).unwrap();
    path
}

/// The BSP of a level of a game: a sealed room compiled with a WAD of `textures`, its walls
/// using them in turn, so the BSP holds each as the game's own levels hold theirs.
pub fn level_bsp(textures: &[&str]) -> Vec<u8> {
    let mut wad = WadBuilder::new();
    for texture in textures {
        wad.add(texture.as_bytes(), qs_wad::WAD_TYP_MIPTEX, miptex(texture))
            .unwrap();
    }
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"0 0 24\"\n}\n",
    )
    .unwrap();
    let (a, b) = (128.0, 144.0);
    let walls = [
        ([-b, -b, -b], [b, b, -a]),
        ([-b, -b, a], [b, b, b]),
        ([-b, -b, -a], [-a, b, a]),
        ([a, -b, -a], [b, b, a]),
        ([-a, -b, -a], [a, -a, a]),
        ([-a, a, -a], [a, b, a]),
    ];
    for ((min, max), texture) in walls.into_iter().zip(textures.iter().cycle()) {
        let surface = Surface {
            texture: texture.as_bytes().to_vec(),
            texdef: TexDef::Standard {
                shift: [0.0; 2],
                rotate: 0.0,
                scale: [1.0; 2],
            },
        };
        let brush = Brush::cuboid(
            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
            &surface,
        )
        .unwrap();
        file.entities[0].items.push(Item::Brush(brush));
    }
    qs_map_bsp::Compiler::default()
        .compile(&file.to_bytes(), Some(&wad.to_bytes().unwrap()))
        .unwrap()
        .bsp
}

/// [`level_bsp`] as Hexen II's maps hold it: each model 80 bytes, its eight head nodes the
/// four of Quake's and four more of 0 (H2-10.1). The widened model lump is put at the end of
/// the file and the header points at it.
pub fn hexen2_level_bsp(textures: &[&str]) -> Vec<u8> {
    let mut bytes = level_bsp(textures);
    // `LUMP_MODELS`, the 15th lump of the table after the version (BSP-1.1).
    let entry = 4 + 14 * 8;
    let word = |bytes: &[u8], at: usize| {
        usize::try_from(i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())).unwrap()
    };
    let (offset, length) = (word(&bytes, entry), word(&bytes, entry + 4));
    let mut widened = Vec::new();
    for model in bytes[offset..offset + length].chunks(64) {
        widened.extend_from_slice(&model[..52]);
        widened.extend_from_slice(&[0; 16]);
        widened.extend_from_slice(&model[52..]);
    }
    let at = i32::try_from(bytes.len()).unwrap();
    let len = i32::try_from(widened.len()).unwrap();
    bytes[entry..entry + 4].copy_from_slice(&at.to_le_bytes());
    bytes[entry + 4..entry + 8].copy_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(&widened);
    bytes
}

/// Whether the room has its +y wall.
#[derive(Clone, Copy)]
pub enum Opening {
    Sealed,
    Open,
}
