// SPDX-License-Identifier: GPL-3.0-or-later

//! Map editing (P6-40): the open map and the map commands that need no QuakeC.
//!
//! `map.open` reads a `.map`, or a shipped `.bsp`'s entity lump when the map has no source, into a
//! `MapStore`; the entity commands (`map.select`, `map.place_entity`, `map.move_entity`,
//! `map.rotate_entity`, `map.delete_entity`, `map.set_key`, `map.remove_key`), the brush tools,
//! shapes, layers, links, prefabs, the issues list, staged review, face UVs and textures edit it,
//! each with undo where it changes the map; and `map.save` writes the `.map`, or for a BSP a `.ent`
//! override beside it or the BSP with its entity lump rewritten (P5-06, MAP-4, MAP-22). Edits go
//! through `qs-map`'s lossless document, so a saved `.map` differs from the one read only where an
//! edit changed it (MAP-7).
//!
//! The crate reads no QuakeC: a context gives it the project's entity classes and the running
//! game through the `HasMap` seam, which `qs-workbench` answers.

use core::fmt;
use qs_commands::params::ValueSource;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use qs_bsp::{Bsp, BspFormat, BspLoader, ent_file_names};
use qs_commands::{BoxError, Command, Outcome, Precondition, RegisterError, Registry, UndoStep};
use qs_map::{Entity, Item, MapFile};

pub use brush_tools::{
    Axis, BrushChamferParams, BrushExtrudeParams, BrushHollowParams, BrushIntersectParams,
    BrushScaleParams, BrushShearParams, BrushSplitEdgeParams, BrushSplitFaceParams,
    BrushSweepParams, BrushVerticesParams, ExtrudeMode, FlipParams, MAP_BRUSH_CHAMFER,
    MAP_BRUSH_EXTRUDE, MAP_BRUSH_HOLLOW, MAP_BRUSH_INTERSECT, MAP_BRUSH_SCALE, MAP_BRUSH_SHEAR,
    MAP_BRUSH_SPLIT_EDGE, MAP_BRUSH_SPLIT_FACE, MAP_BRUSH_SWEEP, MAP_BRUSH_VERTICES, MAP_FLIP,
    MAP_REPLACE_TEXTURE, MAP_TURN, NewVertex, ReplaceTextureParams, Replaced, Selection,
    TurnParams, VertexMove,
};
pub use brushes::{
    BrushClipParams, BrushCreateParams, BrushHullParams, BrushIndex, BrushMergeParams,
    BrushMoveParams, BrushParams, BrushTextureParams, BrushVertexParams, BrushesEdited,
    Keep as KeepPart, Lock, MAP_BRUSH_CLIP, MAP_BRUSH_CREATE, MAP_BRUSH_DELETE, MAP_BRUSH_HULL,
    MAP_BRUSH_MERGE, MAP_BRUSH_MOVE, MAP_BRUSH_SUBTRACT, MAP_BRUSH_TEXTURE, MAP_BRUSH_VERTEX,
};
pub use build::{
    BuildPassageParams, BuildRoomParams, BuildTextures, DoorwayBuilt, Lighting, PassageBuilt,
    PassageDoor, RoomBuilt, RoomKind, RoomSide, TopShape,
};
pub use classes::{ClassInfo, FlagInfo, KeyChoice, KeyInfo, Placement};
pub use containers::{
    AddLayerParams, ContainerParams, ExtractLinkedParams, GroupParams, MAP_ADD_LAYER,
    MAP_EXTRACT_LINKED, MAP_GROUP, MAP_LINK_DUPLICATE, MAP_MAKE_BRUSH_ENTITY, MAP_MAKE_STRUCTURAL,
    MAP_SEPARATE, MAP_UNGROUP, MakeBrushEntityParams, MakeStructuralParams,
};
pub use disk::{
    Keep, MAP_COMPARE, MAP_RESOLVE, MapDifference, MapOnDisk, ResolveParams, map_files_changed,
    map_put_back,
};
pub use error::{MapEditError, Needed};
pub use flags::{FlagChange, MAP_SET_FLAG, SetFlagParams};
pub use game_files::{FileOrigin, GameFile, GameFileKind, GameFilesParams, MAP_GAME_FILES};
pub use generate::{
    FormMade, GenerateParams, LevelSize, LockMade, MAP_GENERATE, MapGenerated, RoomMade,
};
#[cfg(test)]
pub(crate) use groups::MAP_EXPORT;
pub use groups::{
    EntityListParams, ExportParams, LAYER_KEY, LayerId, LayerInfo, LayerOption, MAP_HIDE,
    MAP_ISOLATE, MAP_LAYERS, MAP_LOCK, MAP_SET_LAYER, MAP_SHOW_ALL, MAP_UNLOCK_ALL, SetLayerParams,
    Switch,
};
pub use inspect::{EntityInfo, InspectParams, MapInspected, RoomInfo, RoomShape};
pub use issues::{
    ADD_A_WAD, MAP_FIX, MAP_ISSUES, MAP_SEARCH, MapFixParams, MapFound, MapIssue, MapIssues,
    MapSearchParams, NO_WORLD_BRUSHES, QuickFix,
};
pub use links::{LinkParams, MAP_LINK};
pub use live::LiveChange;
pub use outline::{MAP_MOVE_TO, MAP_OUTLINE, MoveToParams, OutlineParams, OutlineRow, RowKind};
pub use prefabs::{
    Copied, CopyParams, MAP_COPY, MAP_PASTE, MAP_PLACE_PREFAB, MAP_PREFABS, MAP_SAVE_PREFAB,
    PasteParams, PlacePrefabParams, Prefab, PrefabSaved, Prefabs, SavePrefabParams,
};
pub use report::{BspLump, LumpCounts, MapReport, Seal, Written};
pub use review::{
    HunkEntity, HunkSide, MAP_ACCEPT, MAP_REJECT, MAP_STAGE, MAP_STAGED, MAP_UNSTAGE, MapHunk,
    MapHunkNumber, MapHunksParams,
};
pub use shapes::{ArchWall, BrushShapeParams, Circle, Climb, MAP_BRUSH_SHAPE, ShapeSpec};
pub use store::{
    EntityCheck, EntityProblem, GameFolders, HasMap, LiveMap, MapGame, MapProject, MapStore,
};
pub use survey::{
    Bounds, BrushInfo, BrushesListed, BrushesParams, Counted, MapSummary, SummaryParams,
};

pub mod backup;
mod brush_tools;
mod brushes;
mod build;
mod classes;
mod containers;
mod disk;
mod error;
mod flags;
mod game_files;
mod generate;
mod groups;
mod inspect;
mod issues;
mod links;
mod live;
mod outline;
mod prefabs;
mod query;
mod report;
mod review;
mod shapes;
pub mod solid;
mod store;
mod survey;
pub mod texture_import;
pub mod textures;
pub mod uv;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backup::{MapBackup, MapBackups, MapRestoreBackup};
use crate::texture_import::TextureImport;
use crate::uv::{FaceAlign, FaceUv};

/// Degrees in a whole turn; a rotated yaw is kept below it.
const FULL_TURN: f64 = 360.0;
/// The angles id's QuakeC reads as straight up, `if (self.angles == '0 -1 0')
/// self.movedir = '0 0 1';` (subs.qc, `SetMovedir`), which turning leaves.
const UP: [f64; 3] = [0.0, -1.0, 0.0];
/// The angles `SetMovedir` reads as straight down, `'0 -2 0'`, which turning leaves.
const DOWN: [f64; 3] = [0.0, -2.0, 0.0];

/// The extension of a map's source file.
pub(crate) const MAP_EXTENSION: &str = "map";
/// The extension of a compiled map, whose entities `map.open` reads when it has no source.
pub const BSP_EXTENSION: &str = "bsp";

/// Whether `path` opens in the map editor rather than the code editor: a `.map`, or a `.bsp`
/// whose entities it edits, by its extension in any case.
#[must_use]
pub fn opens_in_map_editor(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case(MAP_EXTENSION)
            || extension.eq_ignore_ascii_case(BSP_EXTENSION)
    })
}

/// The id of `map.open`.
pub const MAP_OPEN: &str = "map.open";
/// The id of `map.new`.
pub(crate) const MAP_NEW: &str = "map.new";
/// The id of `map.select`.
pub const MAP_SELECT: &str = "map.select";
/// The id of `map.place_entity`.
pub const MAP_PLACE: &str = "map.place_entity";
/// The id of `map.move_entity`.
pub const MAP_MOVE: &str = "map.move_entity";
/// The id of `map.rotate_entity`.
pub(crate) const MAP_ROTATE: &str = "map.rotate_entity";
/// The id of `map.delete_entity`.
pub const MAP_DELETE: &str = "map.delete_entity";
/// The id of `map.set_key`.
pub const MAP_SET_KEY: &str = "map.set_key";
/// The id of `map.remove_key`.
pub const MAP_REMOVE_KEY: &str = "map.remove_key";
/// The id of `map.read_entity`.
pub const MAP_ENTITY: &str = "map.read_entity";
/// The id of `map.duplicate_entity`.
pub const MAP_DUPLICATE: &str = "map.duplicate_entity";
/// The id of `map.list_entities`.
pub(crate) const MAP_INSPECT: &str = "map.list_entities";
/// The id of `map.brushes`.
pub const MAP_BRUSHES: &str = "map.brushes";
/// The id of `map.summary`.
pub(crate) const MAP_SUMMARY: &str = "map.summary";
/// The id of `map.save`.
pub const MAP_SAVE: &str = "map.save";

/// Where the open map came from, which decides how it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapSource {
    /// A `.map` file, saved over itself.
    Map,
    /// A compiled BSP with no `.map` source (MAP-22): its bytes, for rewriting the lump.
    Bsp(Vec<u8>),
}

/// An entity of a map, by its place in the file from 0, the world first.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct EntityIndex(usize);

impl EntityIndex {
    /// The world, the first entity of every map.
    pub const WORLD: Self = Self(0);

    /// The entity at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place in the file.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }

    /// Whether it is the world.
    #[must_use]
    pub const fn is_world(self) -> bool {
        self.0 == Self::WORLD.0
    }
}

impl fmt::Display for EntityIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A count of the changes to the open map and its selection, for a view to know when to read
/// it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MapRevision(u64);

impl MapRevision {
    /// The revision after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// The map open in the map view.
#[derive(Clone, Debug, PartialEq)]
pub struct MapDocument {
    path: PathBuf,
    source: MapSource,
    file: MapFile,
    selected: Option<EntityIndex>,
    unsaved: bool,
    revision: MapRevision,
    edits: MapRevision,
    /// The last value [`MapDocument::edits`] was given, which only grows, so an undo step
    /// knows its own map.
    stamped: MapRevision,
    /// The file the entities were last read from or written to: the `.map`, the `.ent` beside
    /// a BSP, or the BSP (P5-17).
    origin: PathBuf,
    /// Its bytes as last read or written.
    disk: DiskStamp,
    /// The map on disk, when another program changed it while this one had unsaved edits.
    conflict: Option<MapFile>,
    /// The entities hidden and locked in the editor (P5-14).
    view: groups::ViewState,
    /// The last compile's report and the edits it was made at (P6-11).
    report: Option<(MapReport, MapRevision)>,
    /// The map as its review began, while the edits since wait to be accepted or rejected
    /// (P6-21).
    staged: Option<MapFile>,
    /// The format a BSP it was opened from is read in: the played game's (H2-31.4).
    maps: BspFormat,
}

/// What a file held, as a hash of its bytes, to tell when another program changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DiskStamp(u64);

impl DiskStamp {
    /// The stamp of `bytes`.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        use core::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// A map as read from disk.
struct MapRead {
    source: MapSource,
    file: MapFile,
    /// The file its entities came from.
    origin: PathBuf,
    /// That file's bytes.
    disk: DiskStamp,
}

impl MapRead {
    /// The map at `path`: a `.map`, or the entities of a BSP of the format `maps`, from the
    /// `.ent` beside it the engine reads in place of the lump (BSP-19.1), else the lump.
    fn of(path: &Path, maps: BspFormat) -> Result<Self, MapEditError> {
        let bytes = std::fs::read(path).map_err(|_| MapEditError::NoFile {
            path: path.to_path_buf(),
        })?;
        let is_bsp = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(BSP_EXTENSION));
        let (source, text, origin, disk) = if is_bsp {
            let bsp =
                Bsp::read_format(&bytes, BspLoader::default(), maps, &[]).map_err(|error| {
                    MapEditError::Bsp {
                        path: path.to_path_buf(),
                        error,
                    }
                })?;
            let ent = ent_files(path, bsp.entity_lump)
                .into_iter()
                .find_map(|ent| std::fs::read(&ent).ok().map(|text| (ent, text)));
            let (text, origin, disk) = match ent {
                Some((ent, text)) => {
                    let disk = DiskStamp::of(&text);
                    (text, ent, disk)
                }
                None => (
                    bsp.entities().to_vec(),
                    path.to_path_buf(),
                    DiskStamp::of(&bytes),
                ),
            };
            (MapSource::Bsp(bytes), text, origin, disk)
        } else {
            let disk = DiskStamp::of(&bytes);
            (MapSource::Map, bytes, path.to_path_buf(), disk)
        };
        let file = MapFile::parse(&text).map_err(|error| MapEditError::Map {
            path: origin.clone(),
            error,
        })?;
        Ok(Self {
            source,
            file,
            origin,
            disk,
        })
    }
}

impl MapDocument {
    /// The files another program may change under it: its own and, for a BSP, the `.ent` its
    /// entities came from (P5-17).
    #[must_use]
    pub fn watched(&self) -> Vec<PathBuf> {
        let mut out = vec![self.path.clone()];
        if self.origin != self.path {
            out.push(self.origin.clone());
        }
        out
    }

    /// The last compile's report, when the map has not been edited since (P6-11).
    #[must_use]
    pub fn report(&self) -> Option<&MapReport> {
        self.report
            .as_ref()
            .filter(|(_, made)| *made == self.edits)
            .map(|(report, _)| report)
    }

    /// Keeps `report`, made of the map at `edits`.
    pub(crate) fn set_report(&mut self, report: MapReport, edits: MapRevision) {
        self.report = Some((report, edits));
    }

    /// Its revision, which changes whenever the map or the selection does.
    #[must_use]
    pub const fn revision(&self) -> MapRevision {
        self.revision
    }

    /// Its revision of the map alone, which a selection leaves: a view of the map's contents
    /// reads it again only when this changes; an undo gives it back its earlier value.
    #[must_use]
    pub const fn edits(&self) -> MapRevision {
        self.edits
    }

    /// Marks the selection changed.
    const fn touch(&mut self) {
        self.revision = self.revision.next();
    }

    /// Marks the map changed to a state it has not had.
    const fn touch_map(&mut self) {
        self.stamped = self.stamped.next();
        self.edits = self.stamped;
        self.touch();
    }

    /// The file it was read from.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where it came from.
    #[must_use]
    pub const fn source(&self) -> &MapSource {
        &self.source
    }

    /// Puts `entities` in place of the map's, as a review's rejected hunks do (P6-21): the
    /// selection and what is hidden and locked are kept while each place names the same entity.
    pub(crate) fn replace_entities(&mut self, entities: Vec<Entity>) {
        // Places still name the same entities when every place holds an entity with the same
        // keys as before; otherwise the selection and what is hidden and locked are forgotten.
        let same_places = entities.len() == self.file.entities.len()
            && entities
                .iter()
                .zip(&self.file.entities)
                .all(|(new, old)| new.pairs().eq(old.pairs()));
        if !same_places {
            self.view = groups::ViewState::default();
            self.selected = None;
        }
        self.file.entities = entities;
    }

    /// Puts `file` in place of the map's entities, nothing selected and nothing hidden or
    /// locked, as a backup restored is (P6-20).
    pub(crate) fn replace_file(&mut self, file: MapFile) {
        self.file = file;
        self.selected = None;
        self.view = groups::ViewState::default();
    }

    /// The map as edited.
    #[must_use]
    pub const fn file(&self) -> &MapFile {
        &self.file
    }

    /// The selected entity.
    #[must_use]
    pub const fn selected(&self) -> Option<EntityIndex> {
        self.selected
    }

    /// Whether it was edited since it was opened or saved.
    #[must_use]
    pub const fn is_unsaved(&self) -> bool {
        self.unsaved
    }

    /// The format the BSP it was opened from is read in, the played game's when it was opened
    /// (H2-31.4).
    #[must_use]
    pub const fn maps(&self) -> BspFormat {
        self.maps
    }

    /// The `.ent` the engine reads in place of a BSP's entity lump, the first of its names
    /// beside the BSP (BSP-19.1); `None` for a `.map`.
    fn ent_override(&self) -> Option<PathBuf> {
        let MapSource::Bsp(bytes) = &self.source else {
            return None;
        };
        let bsp = Bsp::read_format(bytes, BspLoader::default(), self.maps, &[]).ok()?;
        ent_files(&self.path, bsp.entity_lump)
            .into_iter()
            .find(|path| path.is_file())
    }

    pub(crate) fn entity_mut(&mut self, entity: EntityIndex) -> Result<&mut Entity, MapEditError> {
        self.file
            .entities
            .get_mut(entity.get())
            .ok_or(MapEditError::NoEntity { entity })
    }

    /// A map edit's error from `qs-map`, at the open map.
    fn map_error(&self, error: qs_map::MapError) -> MapEditError {
        MapEditError::Map {
            path: self.path.clone(),
            error,
        }
    }

    /// Moves `entity` by `by`: a point entity's origin; a brush entity's brushes, and its origin
    /// when it has one (MAP-2.7, MAP-3.2).
    fn move_entity(&mut self, entity: EntityIndex, by: [f64; 3]) -> Result<(), MapEditError> {
        let found = self.entity_mut(entity)?;
        let shift = |p: [f64; 3]| [p[0] + by[0], p[1] + by[1], p[2] + by[2]];
        let mut moved = Ok(());
        for item in &mut found.items {
            if let Item::Brush(brush) = item {
                for face in &mut brush.faces {
                    let points = face.points().map(shift);
                    let texture = face.texture().to_vec();
                    let texdef = *face.texdef();
                    if let Err(error) = face.set(points, &texture, texdef) {
                        moved = Err(error);
                    }
                }
            }
        }
        let has_origin = found.value(b"origin").is_some();
        if !found.has_brushes() || has_origin {
            let origin = origin_text(shift(found.origin()));
            if let Err(error) = found.set(b"origin", origin.as_bytes()) {
                moved = Err(error);
            }
        }
        moved.map_err(|error| self.map_error(error))
    }

    /// Turns point entity `entity` by `degrees` about the vertical: its `angles` yaw when it has
    /// `angles`, else its `angle` (EDICT-8.2 reads `angle` as the yaw), kept from 0 to 360.
    fn rotate_entity(&mut self, entity: EntityIndex, degrees: f64) -> Result<(), MapEditError> {
        let found = self.entity_mut(entity)?;
        if found.is_brush_entity() || entity.is_world() {
            return Err(MapEditError::NotPointEntity { entity });
        }
        let [pitch, yaw, roll] = found.angles().unwrap_or_default();
        if [UP, DOWN].contains(&[pitch, yaw, roll]) {
            return Ok(());
        }
        let yaw = number((yaw + degrees).rem_euclid(FULL_TURN));
        let result = if found.value(b"angles").is_some() {
            let text = [number(pitch), yaw, number(roll)].join(" ");
            found.set(b"angles", text.as_bytes())
        } else {
            found.set(b"angle", yaw.as_bytes())
        };
        result.map_err(|error| self.map_error(error))
    }
}

/// How `map.save` writes a map read from a BSP (MAP-22).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BspSave {
    /// A `.ent` file beside the BSP, which QuakeSpasm and its descendants read in place of
    /// the lump.
    #[default]
    Ent,
    /// The BSP itself, its entity lump replaced.
    Lump,
}

/// The parameters of `map.open`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapOpenParams {
    /// A `.map` file, or a `.bsp` whose entities to edit.
    pub path: PathBuf,
}

/// The key of an entity's class, and the world's.
const CLASSNAME: &str = "classname";
/// The world's classname.
const WORLD_CLASSNAME: &str = "worldspawn";

/// The parameters of `map.new`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNewParams {
    /// The `.map` file to make, in the open project; one that is there already is refused.
    pub path: PathBuf,
    /// The world's keys and values, in order, such as `wad`; its classname is its own.
    #[serde(default)]
    pub keys: Vec<(String, String)>,
}

/// What `map.open` and `map.new` answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MapOpened {
    /// The map.
    pub path: PathBuf,
    /// Its entities.
    pub entities: usize,
}

/// The parameters of `map.select`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectParams {
    /// The entity to select; the selection is cleared when absent.
    pub entity: Option<EntityIndex>,
}

/// The parameters of `map.place_entity`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceParams {
    /// The new entity's classname.
    pub classname: String,
    /// Where it stands.
    pub origin: [f64; 3],
    /// Its other keys and values, in order.
    #[serde(default)]
    pub keys: Vec<(String, String)>,
}

/// The parameters of `map.move_entity`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveParams {
    /// The entity.
    pub entity: EntityIndex,
    /// How far, in map units.
    pub by: [f64; 3],
}

/// The parameters of `map.rotate_entity`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RotateParams {
    /// The entity, a point entity.
    pub entity: EntityIndex,
    /// Degrees to turn it about the vertical axis, counter-clockwise seen from above.
    pub degrees: f64,
}

/// The parameters of `map.delete_entity` and `map.read_entity`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntityParams {
    /// The entity.
    pub entity: EntityIndex,
}

/// The parameters of `map.set_key`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetKeyParams {
    /// The entity.
    pub entity: EntityIndex,
    /// The key.
    pub key: String,
    /// Its value.
    pub value: String,
    /// Other entities to set it on too, in the same step.
    #[serde(default)]
    pub also: Vec<EntityIndex>,
}

/// The parameters of `map.remove_key`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveKeyParams {
    /// The entity.
    pub entity: EntityIndex,
    /// The key.
    pub key: String,
}

/// The parameters of `map.save`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveParams {
    /// For a map read from a BSP, a `.ent` override (the default) or the BSP rewritten.
    #[serde(default)]
    pub bsp: BspSave,
}

/// What `map.save` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MapSaved {
    /// The file written.
    pub path: PathBuf,
    /// The backup taken of what was saved, for a `.map`; none when it could not be (P6-20).
    pub backup: Option<PathBuf>,
}

/// What an edit answers: the entity it placed or changed, when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MapEdited {
    /// The entity, by its place in the file.
    pub entity: Option<EntityIndex>,
}

/// A targetname of the map and what has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Targetname {
    /// The name.
    pub name: String,
    /// The classnames of the entities named so, sorted, each once.
    pub classnames: Vec<String>,
}

/// What `map.read_entity` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EntityKeys {
    /// The classname, when it has one.
    pub classname: Option<String>,
    /// Its pairs, in file order.
    pub pairs: Vec<(String, String)>,
    /// The keys its class reads, typed, each with its default; empty for a classname that
    /// is no class.
    pub keys: Vec<KeyInfo>,
    /// The spawnflags its class tests or its comment names, by value, each named where the
    /// code or the comment names it.
    pub spawnflags: Vec<FlagInfo>,
    /// The targetnames of the map, the values a `target` or `killtarget` may take, each with
    /// the classnames of the entities that have it.
    pub targetnames: Vec<Targetname>,
    /// Whether it has brushes.
    pub brush: bool,
}

impl EntityKeys {
    /// Whether the entity is in a group, naming one in `_tb_group` (MAP-9.2, P7-08).
    #[must_use]
    pub fn in_group(&self) -> bool {
        self.pairs.iter().any(|(key, _)| key == GROUP_KEY)
    }

    /// Whether the entity is a group's own entity, its `_tb_type` `_tb_group` (MAP-9.1, P7-08).
    #[must_use]
    pub fn is_group(&self) -> bool {
        self.pairs
            .iter()
            .any(|(key, value)| key == GROUP_TYPE_KEY && value == GROUP_TYPE)
    }
}

/// The key naming a layer's or group's kind (MAP-9.1).
const GROUP_TYPE_KEY: &str = "_tb_type";

/// The key a member names its group by (MAP-9.2).
const GROUP_KEY: &str = "_tb_group";

/// A group's `_tb_type` (MAP-9.1).
const GROUP_TYPE: &str = "_tb_group";

impl MapStore {
    /// The map open in the map view.
    #[must_use]
    pub const fn map(&self) -> Option<&MapDocument> {
        self.document.as_ref()
    }

    /// Opens the `.map` at `path`, or the entity lump of a `.bsp` of the format `maps`, the
    /// played game's (H2-31.4), in the map view.
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoFile`] when it cannot be read, [`MapEditError::Bsp`] for a BSP
    /// that does not load and [`MapEditError::Map`] for entities that do not parse.
    pub fn open_map(&mut self, path: &Path, maps: BspFormat) -> Result<&MapDocument, MapEditError> {
        let MapRead {
            source,
            file,
            origin,
            disk,
        } = MapRead::of(path, maps)?;
        let stamped = self
            .document
            .as_ref()
            .map_or_else(MapRevision::default, |old| old.stamped.next());
        Ok(self.document.insert(MapDocument {
            path: path.to_path_buf(),
            source,
            file,
            selected: None,
            view: groups::ViewState::default(),
            unsaved: false,
            revision: self
                .document
                .as_ref()
                .map_or_else(MapRevision::default, |old| old.revision.next()),
            edits: stamped,
            stamped,
            origin,
            disk,
            conflict: None,
            report: None,
            staged: None,
            maps,
        }))
    }

    pub(crate) fn map_mut(&mut self) -> Result<&mut MapDocument, MapEditError> {
        self.document.as_mut().ok_or(MapEditError::NoMap)
    }

    /// Keeps a compile's `report` on the open map, made of it at `edits`: shown until the
    /// map is edited again (P6-11).
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoMap`] when no map is open.
    pub fn keep_report(
        &mut self,
        report: MapReport,
        edits: MapRevision,
    ) -> Result<(), MapEditError> {
        self.map_mut()?.set_report(report, edits);
        Ok(())
    }

    /// The keys of `entity` of the open map, with none of its class's ([`entity_keys`] adds
    /// those).
    fn map_entity(&self, entity: EntityIndex) -> Result<EntityKeys, MapEditError> {
        let document = self.document.as_ref().ok_or(MapEditError::NoMap)?;
        let found = document
            .file
            .entities
            .get(entity.get())
            .ok_or(MapEditError::NoEntity { entity })?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let classname = found.classname().map(text);
        let pairs = found
            .pairs()
            .map(|pair| (text(pair.key()), text(pair.value())))
            .collect();
        let brush = found.is_brush_entity();
        let mut named: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for other in &document.file.entities {
            let Some(name) = other.value(b"targetname").map(text) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let classes = named.entry(name).or_default();
            classes.extend(other.classname().map(text));
        }
        let targetnames = named
            .into_iter()
            .map(|(name, classnames)| Targetname {
                name,
                classnames: classnames.into_iter().collect(),
            })
            .collect();
        Ok(EntityKeys {
            classname,
            pairs,
            keys: Vec::new(),
            spawnflags: Vec::new(),
            targetnames,
            brush,
        })
    }

    /// Writes the open map (MAP-22 for a BSP): a `.map` over itself; a BSP's entities as a
    /// `.ent` beside it, or into the BSP as its entity lump.
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoMap`] with no map open, [`MapEditError::Bsp`] when the BSP
    /// cannot take the lump, [`MapEditError::EntOverride`] for the lump when a `.ent` the
    /// engine reads in its place is beside the BSP, [`MapEditError::ChangedOnDisk`] when
    /// another program changed the map's file since it was read or saved (P5-17), and
    /// [`MapEditError::Save`] when the file cannot be written.
    pub(crate) fn save_map(&mut self, how: BspSave) -> Result<PathBuf, MapEditError> {
        let document = self.map_mut()?;
        let text = document.file.to_bytes();
        let ent = document.ent_override();
        let (path, bytes) = match &document.source {
            MapSource::Map => (document.path.clone(), text),
            MapSource::Bsp(bsp) => {
                // A lump read from a BSP ends at its NUL (MAP-1.1); the bytes after it are
                // not entities.
                let entities = text.split(|&b| b == 0).next().unwrap_or_default().to_vec();
                match how {
                    BspSave::Ent => (
                        ent.unwrap_or_else(|| document.path.with_extension("ent")),
                        entities,
                    ),
                    BspSave::Lump => {
                        if let Some(path) = ent {
                            return Err(MapEditError::EntOverride { path });
                        }
                        let rewritten =
                            qs_bsp::replace_entities(bsp, &entities, BspLoader::default())
                                .map_err(|error| MapEditError::Bsp {
                                    path: document.path.clone(),
                                    error,
                                })?;
                        (document.path.clone(), rewritten)
                    }
                }
            }
        };
        // Saving never overwrites what another program wrote since (P5-17): the file the
        // entities came from, or the BSP read, must hold what was read, and any other file must
        // not be there.
        let known = if path == document.origin {
            Some(document.disk)
        } else if let MapSource::Bsp(read) = &document.source
            && path == document.path
        {
            Some(DiskStamp::of(read))
        } else {
            None
        };
        if let Ok(now) = std::fs::read(&path)
            && known != Some(DiskStamp::of(&now))
        {
            return Err(MapEditError::ChangedOnDisk { path });
        }
        std::fs::write(&path, &bytes).map_err(|error| MapEditError::Save {
            path: path.clone(),
            error,
        })?;
        document.disk = DiskStamp::of(&bytes);
        document.origin.clone_from(&path);
        document.conflict = None;
        if let (MapSource::Bsp(bsp), BspSave::Lump) = (&mut document.source, how) {
            *bsp = bytes;
        }
        document.unsaved = false;
        Ok(path)
    }
}

/// The keys of `entity` of the open map of `context`, typed by its class when the project
/// defines one of its classname (MAP-4).
///
/// # Errors
///
/// [`MapEditError::NoMap`] with no map open and [`MapEditError::NoEntity`] for an entity it
/// does not have.
pub(crate) fn entity_keys<C: HasMap>(
    context: &mut C,
    entity: EntityIndex,
) -> Result<EntityKeys, MapEditError> {
    let mut keys = context.map_store().map_entity(entity)?;
    let class = keys
        .classname
        .as_ref()
        .and_then(|name| context.map_project().entity_class(name));
    if let Some(class) = class {
        keys.keys = class.keys;
        keys.spawnflags = class.spawnflags;
    }
    Ok(keys)
}

/// The `.ent` files the engine looks for, in order, beside the BSP at `path` whose entity
/// lump is `lump` (BSP-19.1).
fn ent_files(path: &Path, lump: &[u8]) -> [PathBuf; 2] {
    ent_file_names(&path.to_string_lossy(), lump).map(PathBuf::from)
}

/// Runs `edit` on the open map of `context` and returns its answer and the step that undoes
/// it, sending the change to the game when one runs on the map (P5-07); an edit that fails
/// leaves the map as it was.
pub(crate) fn edit_map<C: HasMap, T>(
    context: &mut C,
    edit: impl FnOnce(&mut MapDocument) -> Result<T, MapEditError>,
) -> Result<(T, MapStep), MapEditError> {
    let document = context.map_store().map_mut()?;
    let before = (
        document.file.clone(),
        document.selected,
        document.staged.clone(),
    );
    let view = document.view.clone();
    let edits = document.edits;
    match edit(document).and_then(|answer| document.after_edit(&before.0).map(|()| answer)) {
        Ok(answer) => {
            document.unsaved = true;
            // An edit that takes the map back to where its review began ends the review.
            document.settle_review();
            document.touch_map();
            let step = MapStep {
                before: edits,
                after: document.edits,
                other: before,
            };
            send_changes(context, &step.other.0);
            Ok((answer, step))
        }
        Err(error) => {
            (document.file, document.selected, document.staged) = before;
            document.view = view;
            Err(error)
        }
    }
}

/// Sends what changed from the entities of `before` to the open map's to the game of
/// `context`, when it runs on that map (P5-07, MAP-12).
fn send_changes<C: HasMap>(context: &mut C, before: &MapFile) {
    let Some(path) = context
        .map_store()
        .document
        .as_ref()
        .map(|d| d.path.clone())
    else {
        return;
    };
    if !context
        .live_map()
        .is_some_and(|live| live.plays_in_step(&path))
    {
        return;
    }
    let Some(document) = context.map_store().document.as_ref() else {
        return;
    };
    let changes = LiveChange::between(&before.entities, &document.file.entities);
    if let Some(live) = context.live_map()
        && !changes.is_empty()
    {
        live.send_changes(&path, &before.entities, &changes);
    }
}

/// The open map's other state: what undo puts back, then what redo does.
pub(crate) struct MapStep {
    /// The map's [`MapDocument::edits`] before the edit, which undo gives back.
    before: MapRevision,
    /// Its edits after, which redo gives back. A map opened since has had neither.
    after: MapRevision,
    /// The map, the selection and the review snapshot (P6-21) the step swaps in.
    other: (MapFile, Option<EntityIndex>, Option<MapFile>),
}

impl MapStep {
    /// Swaps the map and selection of the open map at `from` edits with the other state,
    /// leaving it at `to`.
    fn apply<C: HasMap>(
        &mut self,
        context: &mut C,
        from: MapRevision,
        to: MapRevision,
    ) -> Result<(), BoxError> {
        let document = context
            .map_store()
            .document
            .as_mut()
            .filter(|document| document.edits == from)
            .ok_or(MapEditError::NoMap)?;
        core::mem::swap(&mut document.file, &mut self.other.0);
        core::mem::swap(&mut document.selected, &mut self.other.1);
        // A rejection undone opens its review again; one that leaves nothing to decide ends it.
        core::mem::swap(&mut document.staged, &mut self.other.2);
        document.settle_review();
        // What is hidden and locked is outside history; when undo or redo changes how many
        // entities there are, its places no longer name the same entities, so it is forgotten.
        if document.file.entities.len() != self.other.0.entities.len() {
            document.view.forget();
        }
        document.unsaved = true;
        document.edits = to;
        document.touch();
        send_changes(context, &self.other.0);
        Ok(())
    }
}

impl<C: HasMap + 'static> UndoStep<C> for MapStep {
    fn undo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, self.after, self.before)
    }

    fn redo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, self.before, self.after)
    }
}

/// A number as a map writes it: whole numbers with no point.
fn number(value: f64) -> String {
    // Adding 0 makes -0 into 0.
    format!("{}", value + 0.0)
}

/// `origin` as a map writes it (MAP-2.7).
fn origin_text(origin: [f64; 3]) -> String {
    origin.map(number).join(" ")
}

/// `map.open`.
struct MapOpen;

impl<C: HasMap + 'static> Command<C> for MapOpen {
    const ID: &'static str = MAP_OPEN;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::Maps)];
    const SUMMARY: &'static str = "Opens a .map in the map view, or a shipped .bsp's entities \
        when the map has no .map source; nothing is selected.";
    type Params = MapOpenParams;
    type Output = MapOpened;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: MapOpenParams,
    ) -> Result<Outcome<MapOpened, C>, MapEditError> {
        let maps = context.game_folders().maps;
        let document = context.map_store().open_map(&params.path, maps)?;
        Ok(Outcome::outside_history(MapOpened {
            path: document.path.clone(),
            entities: document.file.entities.len(),
        }))
    }
}

/// `map.new`.
struct MapNew;

impl<C: HasMap + 'static> Command<C> for MapNew {
    const ID: &'static str = MAP_NEW;
    const SUMMARY: &'static str = "Makes a new .map holding a world with the keys given, and \
        opens it in the map view; a file that is there already is refused.";
    type Params = MapNewParams;
    type Output = MapOpened;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        MapNewParams { path, keys }: MapNewParams,
    ) -> Result<Outcome<MapOpened, C>, MapEditError> {
        let path = new_map_path(context, &path)?;
        let mut world = Entity::new();
        let classname = (CLASSNAME.to_owned(), WORLD_CLASSNAME.to_owned());
        // The world's classname is its own: one among the keys is not taken.
        let keys = keys.iter().filter(|(key, _)| key != CLASSNAME);
        for (key, value) in std::iter::once(&classname).chain(keys) {
            world
                .set(key.as_bytes(), value.as_bytes())
                .map_err(|error| MapEditError::Map {
                    path: path.clone(),
                    error,
                })?;
        }
        let mut file = MapFile::new();
        file.push_entity(world);
        write_new_map(context, path, &file).map(Outcome::outside_history)
    }
}

/// Where a new map asked for at `path` is made: a `.map` in the open project, a relative path
/// taken from it; any other file would not open as the map made. With no project open the
/// path is the caller's to choose, as `map.open`'s is.
///
/// # Errors
///
/// [`MapEditError::NotNewMap`] for a file that is no `.map` or is outside the project, and
/// [`MapEditError::Exists`] for one that is there already.
pub(crate) fn new_map_path<C: HasMap>(
    context: &mut C,
    path: &Path,
) -> Result<PathBuf, MapEditError> {
    let root = context.map_project().project_root();
    let path = root
        .as_ref()
        .map_or_else(|| path.to_path_buf(), |root| root.join(path));
    let is_map = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(MAP_EXTENSION));
    // A `..` could leave the project again after the path began in it.
    let leaves = path
        .components()
        .any(|part| part == std::path::Component::ParentDir);
    if !is_map || leaves || root.is_some_and(|root| !path.starts_with(root)) {
        return Err(MapEditError::NotNewMap { path });
    }
    // Before its folders are made, so a refused map leaves nothing behind.
    if path.exists() {
        return Err(MapEditError::Exists { path });
    }
    Ok(path)
}

/// Writes `file` as the new map at `path`, which [`new_map_path`] gave, and opens it.
///
/// # Errors
///
/// [`MapEditError::Exists`] when a file was made there meanwhile, and [`MapEditError::Save`].
pub(crate) fn write_new_map<C: HasMap>(
    context: &mut C,
    path: PathBuf,
    file: &MapFile,
) -> Result<MapOpened, MapEditError> {
    let saved = |error| MapEditError::Save {
        path: path.clone(),
        error,
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(saved)?;
    }
    // Made only when no file is there, so one made meanwhile is not written over.
    let mut made = match std::fs::File::create_new(&path) {
        Ok(made) => made,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(MapEditError::Exists { path });
        }
        Err(error) => return Err(saved(error)),
    };
    std::io::Write::write_all(&mut made, &file.to_bytes()).map_err(saved)?;
    drop(made);
    let maps = context.game_folders().maps;
    let document = context.map_store().open_map(&path, maps)?;
    Ok(MapOpened {
        path: document.path.clone(),
        entities: document.file.entities.len(),
    })
}

/// `map.select`.
struct MapSelect;

impl<C: HasMap + 'static> Command<C> for MapSelect {
    const ID: &'static str = MAP_SELECT;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Selects an entity of the open map, or clears the selection.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = SelectParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: SelectParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let document = context.map_store().map_mut()?;
        if let Some(entity) = params.entity {
            document.entity_mut(entity)?;
        }
        document.selected = params.entity;
        document.touch();
        Ok(Outcome::outside_history(MapEdited {
            entity: params.entity,
        }))
    }
}

/// `map.place_entity`.
struct MapPlace;

/// What `map.place_entity` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    /// The entity placed, by its place in the file.
    pub entity: Option<EntityIndex>,
    /// When its class's box is in a solid brush there, what is wrong and the nearest place out
    /// of it (START-4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_solid: Option<solid::InSolid>,
    /// When its class is a brush class, which a point entity of cannot work, what is wrong
    /// (L-226).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_brush: Option<String>,
}

impl<C: HasMap + 'static> Command<C> for MapPlace {
    const ID: &'static str = MAP_PLACE;
    const SOURCES: &'static [(&'static str, ValueSource)] =
        &[("classname", ValueSource::Classnames)];
    const SUMMARY: &'static str = "Places a point entity of a classname at an origin in the \
        open map, with the keys given, and selects it; it says when the class's box is in a \
        solid brush there, with the nearest place out of it, and when the class is a brush class, \
        which needs brushes (map.make_brush_entity).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = PlaceParams;
    type Output = Placed;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: PlaceParams,
    ) -> Result<Outcome<Placed, C>, MapEditError> {
        let class = context.map_project().entity_class(&params.classname);
        let no_brush = class.as_ref().and_then(ClassInfo::no_brush);
        let size = class.and_then(|class| {
            Some(solid::BoxSize::of_class(
                class.size?,
                class.shift,
                class.placement,
            ))
        });
        let mut in_solid = None;
        let (entity, step) = edit_map(context, |document| {
            if let Some(size) = size {
                in_solid = solid::Solids::of(&document.file).in_solid(
                    &params.classname,
                    size,
                    params.origin,
                );
            }
            let mut entity = Entity::new();
            let origin = origin_text(params.origin);
            let mut pairs = vec![
                ("classname".to_owned(), params.classname.clone()),
                ("origin".to_owned(), origin),
            ];
            pairs.extend(params.keys.iter().cloned());
            for (key, value) in &pairs {
                entity
                    .set(key.as_bytes(), value.as_bytes())
                    .map_err(|error| document.map_error(error))?;
            }
            document.file.push_entity(entity);
            let index = EntityIndex::new(document.file.entities.len().saturating_sub(1));
            document.selected = Some(index);
            Ok(index)
        })?;
        Ok(Outcome::undoable(
            Placed {
                entity: Some(entity),
                in_solid,
                no_brush,
            },
            step,
        ))
    }
}

/// `map.move_entity`.
struct MapMove;

impl<C: HasMap + 'static> Command<C> for MapMove {
    const ID: &'static str = MAP_MOVE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Moves an entity of the open map: a point entity's origin, \
        a brush entity's brushes.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = MoveParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: MoveParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let ((), step) = edit_map(context, |document| {
            document.move_with_group(params.entity, params.by)
        })?;
        Ok(Outcome::undoable(
            MapEdited {
                entity: Some(params.entity),
            },
            step,
        ))
    }
}

/// `map.rotate_entity`.
struct MapRotate;

impl<C: HasMap + 'static> Command<C> for MapRotate {
    const ID: &'static str = MAP_ROTATE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Turns a point entity of the open map about the vertical: \
        its angle, or its angles' yaw.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = RotateParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: RotateParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let ((), step) = edit_map(context, |document| {
            document.rotate_entity(params.entity, params.degrees)
        })?;
        Ok(Outcome::undoable(
            MapEdited {
                entity: Some(params.entity),
            },
            step,
        ))
    }
}

/// `map.delete_entity`.
struct MapDelete;

impl<C: HasMap + 'static> Command<C> for MapDelete {
    const ID: &'static str = MAP_DELETE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Deletes an entity of the open map; the world stays.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = EntityParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: EntityParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let entity = params.entity;
        let ((), step) = edit_map(context, |document| {
            document.entity_mut(entity)?;
            if entity.is_world() {
                return Err(MapEditError::NotPointEntity { entity });
            }
            document.editable(entity)?;
            document.file.entities.remove(entity.get());
            document.view.deleted(entity);
            document.selected = match document.selected {
                Some(s) if s == entity => None,
                Some(s) if s > entity => Some(EntityIndex::new(s.get().saturating_sub(1))),
                other => other,
            };
            Ok(())
        })?;
        Ok(Outcome::undoable(MapEdited { entity: None }, step))
    }
}

/// `map.duplicate_entity`.
struct MapDuplicate;

impl<C: HasMap + 'static> Command<C> for MapDuplicate {
    const ID: &'static str = MAP_DUPLICATE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Duplicates an entity of the open map, its keys and brushes, \
        in place at the end of the map, and selects the copy; the world is not duplicated. A \
        targetname ending in a number takes the next free number, and the keys the code fires \
        entities by move on by as many.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = EntityParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: EntityParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let entity = params.entity;
        let targeting = context.map_project().targeting_keys();
        let (copy, step) = edit_map(context, |document| {
            if entity.is_world() {
                return Err(MapEditError::NotPointEntity { entity });
            }
            let mut copy = Entity::new();
            copy.items.clone_from(&document.entity_mut(entity)?.items);
            document.number_onward(&mut copy, &targeting)?;
            document.file.push_entity(copy);
            let index = EntityIndex::new(document.file.entities.len().saturating_sub(1));
            document.selected = Some(index);
            Ok(index)
        })?;
        Ok(Outcome::undoable(MapEdited { entity: Some(copy) }, step))
    }
}

/// `map.set_key`.
struct MapSetKey;

impl<C: HasMap + 'static> Command<C> for MapSetKey {
    const ID: &'static str = MAP_SET_KEY;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Sets a key of an entity of the open map, and of the \
        entities in also with it in one step: its last occurrence keeps its place and \
        formatting, a new key goes after the others.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = SetKeyParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: SetKeyParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let ((), step) = edit_map(context, |document| {
            for entity in core::iter::once(params.entity).chain(params.also.iter().copied()) {
                let set = document
                    .entity_mut(entity)?
                    .set(params.key.as_bytes(), params.value.as_bytes());
                set.map_err(|error| document.map_error(error))?;
            }
            Ok(())
        })?;
        Ok(Outcome::undoable(
            MapEdited {
                entity: Some(params.entity),
            },
            step,
        ))
    }
}

/// `map.remove_key`.
struct MapRemoveKey;

impl<C: HasMap + 'static> Command<C> for MapRemoveKey {
    const ID: &'static str = MAP_REMOVE_KEY;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Removes every pair with a key from an entity of the open map.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = RemoveKeyParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: RemoveKeyParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let ((), step) = edit_map(context, |document| {
            document
                .entity_mut(params.entity)?
                .remove(params.key.as_bytes());
            Ok(())
        })?;
        Ok(Outcome::undoable(
            MapEdited {
                entity: Some(params.entity),
            },
            step,
        ))
    }
}

/// `map.read_entity`.
struct MapEntity;

impl<C: HasMap + 'static> Command<C> for MapEntity {
    const ID: &'static str = MAP_ENTITY;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "An entity of the open map: its pairs, the keys its class \
        reads with their types and defaults, and the map's targetnames for its target keys.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = EntityParams;
    type Output = EntityKeys;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: EntityParams,
    ) -> Result<Outcome<EntityKeys, C>, MapEditError> {
        Ok(Outcome::unchanged(entity_keys(context, params.entity)?))
    }
}

/// `map.save`.
struct MapSave;

impl<C: HasMap + 'static> Command<C> for MapSave {
    const ID: &'static str = MAP_SAVE;
    const SUMMARY: &'static str = "Saves the open map: a .map over itself; a BSP's entities as \
        a .ent beside it (bsp: ent, the default) or into the BSP's entity lump (bsp: lump).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = SaveParams;
    type Output = MapSaved;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: SaveParams,
    ) -> Result<Outcome<MapSaved, C>, MapEditError> {
        let store = context.map_store();
        let path = store.save_map(params.bsp)?;
        // The map is saved whatever happens to its backup, which only logs why it failed.
        let backup = match store.map().map(MapDocument::source) {
            Some(MapSource::Map) => match store.backup_map() {
                Ok(backup) => Some(backup.path),
                Err(error) => {
                    tracing::warn!(%error, "the saved map could not be backed up");
                    None
                }
            },
            Some(MapSource::Bsp(_)) | None => None,
        };
        Ok(Outcome::outside_history(MapSaved { path, backup }))
    }
}

/// Registers the `map.*` editing commands.
pub fn register_map_edit<C: HasMap + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(MapOpen)?;
    registry.register(MapNew)?;
    registry.register(generate::MapGenerate)?;
    registry.register(build::MapBuildRoom)?;
    registry.register(build::MapBuildPassage)?;
    registry.register(review::MapStage)?;
    registry.register(review::MapUnstage)?;
    registry.register(review::MapStaged)?;
    registry.register(review::MapAccept)?;
    registry.register(review::MapReject)?;
    registry.register(MapBackup)?;
    registry.register(MapBackups)?;
    registry.register(MapRestoreBackup)?;
    registry.register(MapSelect)?;
    registry.register(MapPlace)?;
    registry.register(MapMove)?;
    registry.register(MapRotate)?;
    registry.register(MapDelete)?;
    registry.register(MapDuplicate)?;
    registry.register(MapSetKey)?;
    registry.register(MapRemoveKey)?;
    registry.register(MapEntity)?;
    registry.register(inspect::MapInspect)?;
    registry.register(survey::MapBrushes)?;
    registry.register(survey::MapSummarise)?;
    registry.register(disk::MapResolve)?;
    registry.register(disk::MapCompare)?;
    registry.register(links::MapLink)?;
    registry.register(flags::MapSetFlag)?;
    registry.register(groups::MapView::<groups::Hide>::new())?;
    registry.register(groups::MapView::<groups::Isolate>::new())?;
    registry.register(groups::MapView::<groups::Lock>::new())?;
    registry.register(groups::ShowAll)?;
    registry.register(groups::UnlockAll)?;
    registry.register(groups::MapSetLayer)?;
    registry.register(groups::MapLayers)?;
    registry.register(groups::MapExport)?;
    registry.register(outline::MapOutline)?;
    registry.register(outline::MapMoveTo)?;
    registry.register(brushes::BrushCreate)?;
    registry.register(brushes::BrushClip)?;
    registry.register(brushes::BrushVertex)?;
    registry.register(brushes::BrushSubtract)?;
    registry.register(brushes::BrushMerge)?;
    registry.register(brushes::BrushDelete)?;
    registry.register(brushes::BrushMove)?;
    registry.register(brushes::BrushTexture)?;
    registry.register(shapes::BrushShape)?;
    registry.register(brush_tools::BrushScale)?;
    registry.register(brush_tools::Flip)?;
    registry.register(brush_tools::Turn)?;
    registry.register(brush_tools::ReplaceTexture)?;
    registry.register(brushes::BrushHull)?;
    registry.register(texture_import::AddWad)?;
    registry.register(brush_tools::BrushShear)?;
    registry.register(brush_tools::BrushExtrude)?;
    registry.register(brush_tools::BrushSweep)?;
    registry.register(brush_tools::BrushHollow)?;
    registry.register(brush_tools::BrushIntersect)?;
    registry.register(brush_tools::BrushVertices)?;
    registry.register(brush_tools::BrushSplitEdge)?;
    registry.register(brush_tools::BrushSplitFace)?;
    registry.register(brush_tools::BrushChamfer)?;
    registry.register(prefabs::ListPrefabs)?;
    registry.register(prefabs::PlacePrefab)?;
    registry.register(prefabs::SavePrefab)?;
    registry.register(prefabs::Copy)?;
    registry.register(containers::Group)?;
    registry.register(containers::Ungroup)?;
    registry.register(containers::AddLayer)?;
    registry.register(containers::LinkDuplicate)?;
    registry.register(containers::Separate)?;
    registry.register(containers::MakeBrushEntity)?;
    registry.register(containers::MakeStructural)?;
    registry.register(containers::ExtractLinked)?;
    registry.register(prefabs::Paste)?;
    registry.register(issues::MapFix)?;
    registry.register(issues::MapSearch)?;
    registry.register(textures::MapTexturesCommand)?;
    registry.register(MapSave)
}

/// Registers the map commands only a context that can run a game offers: `texture.import`,
/// `map.issues`, `map.face_uv` and `map.game_files`, which read the game's files beside the
/// project's, and `map.face_align`. A context with no game finds no game folder to read (`GameFolders`).
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub fn register_map_game<C: HasMap + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(TextureImport)?;
    registry.register(issues::MapIssuesCommand)?;
    registry.register(FaceUv)?;
    registry.register(FaceAlign)?;
    registry.register(game_files::MapGameFiles)
}

/// The map context and the map fixtures the map editor's tests use, and the workbench's map
/// compile tests with the `testing` feature.
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
