// SPDX-License-Identifier: GPL-3.0-or-later

//! Compiling the open map (P6-11, P6-13, MAP-7, MAP-16): `map.find_leaks` compiles it in memory
//! with `qs-map-bsp` and reports whether it leaks, the leak's trail from the entity the outside
//! reached out to the void (QBSP-9.8), and the textures its WADs lack; `map.compile` does the
//! same and writes the BSP, portal and leak files beside the map, as id's qbsp names them.
//! Both read the map as it is in the editor, saved or not, without the layers left out of
//! exports (MAP-9), and its WADs from the project, the map's folder or the game, as the
//! texture browser finds them. The last report is kept with the map, for the map view.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use qs_commands::{Command, NoParams, Outcome, Precondition};
use qs_map::qbsp::QbspWarning;
use qs_map_bsp::{Compiled, Compiler, Warning};
pub use qs_map_vis::PortalOutline;
use qs_units::{DBounds, DVec3};
use qs_wad::Wad;
use qs_wad::write::WadBuilder;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::map::playable::LastCompile;
use crate::preview::HasPreview;
use crate::{Workbench, WorkbenchError};
use qs_map::{Region, Surface, TexDef};
use qs_map_edit::textures::{Game, GameTextures, find_wad};
use qs_map_edit::{EntityIndex, MapEditError, MapGame as _, MapReport, MapSource};

/// The id of `map.find_leaks`.
pub const MAP_LEAKS: &str = "map.find_leaks";
/// The id of `map.compile`.
pub const MAP_COMPILE: &str = "map.compile";
/// The id of `map.portals`.
pub const MAP_PORTALS: &str = "map.portals";

/// The dialect the open map is compiled in: ericw-tools', as the modder's own tools compile it.
pub(crate) const COMPILE_DIALECT: qs_map_bsp::Dialect = qs_map_bsp::Dialect::Extended;

impl<L: crate::Loader> Workbench<L> {
    /// The open map compiled in memory, its WADs found in the project, beside the map or in
    /// the game at `game`; its report, kept with the map; and the map's path. With `region`
    /// only that part is compiled, sealed (MAP-16), and its report is not kept as the map's.
    pub(crate) fn compile_map(
        &mut self,
        game: Option<&Path>,
        region: Option<&CompileRegion>,
    ) -> Result<(Compiled, MapReport, PathBuf), WorkbenchError> {
        let document = self.map().ok_or(WorkbenchError::NoMap)?;
        if let MapSource::Bsp(_) = document.source() {
            return Err(WorkbenchError::NoMapSource {
                path: document.path().to_path_buf(),
            });
        }
        let places = document.external_folders(self.root());
        let mut load = |name: &str| {
            places
                .iter()
                .find_map(|dir| std::fs::read(dir.join(name)).ok())
        };
        // The region's rooms are named by their places in the map as the editor holds it, before
        // its omitted layers are taken out.
        let region = region
            .map(|region| region.of(document.file()))
            .transpose()?;
        let mut file = document.file().without_omitted_layers();
        // L-137: with no world brushes there is no level, and the compile would call it sealed.
        if !file.world().is_some_and(qs_map::Entity::has_brushes) {
            return Err(WorkbenchError::NoWorldBrushes);
        }
        // The seal's `skip` is not the map's: a WAD with no `skip` is not reported for it.
        let seal_only = region.is_some() && !uses_texture(&file, SEAL_TEXTURE);
        if let Some(region) = &region {
            file = region
                .cut(&file, &CompileRegion::seal())
                .map_err(WorkbenchError::RegionSeal)?;
        }
        let text = file.to_bytes();
        let maps = self.played_game().maps();
        let compiler = Compiler::default()
            .with_dialect(COMPILE_DIALECT)
            .for_game(maps);
        let failed = |error| WorkbenchError::MapCompile { error };
        // The world's `_wad` or `wad`, split at `;` as the texture browser and ericw-tools read
        // it (MAP-6.3). The compiler takes one WAD: one found is passed as it is; several are
        // merged, the first texture of a name kept.
        let game = game.map(|base| Game::at(base, maps));
        let mut found: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let mut missing_wads = Vec::new();
        for raw in file.wad_paths(qs_map::Compiler::EricwTools) {
            let name = String::from_utf8_lossy(&raw).into_owned();
            match find_wad(&name, self.root(), document.path().parent(), game.as_ref()) {
                Some((path, bytes)) => found.push((path.unwrap_or_else(|| name.into()), bytes)),
                None => missing_wads.push(name),
            }
        }
        // P6-43: a texture no WAD of the world has is looked for in the game's own levels,
        // whose BSPs hold the game's textures; they are read in place and passed on in memory.
        if let Some(game) = &game {
            let lacking = lacking_textures(&file, &found);
            let levels = (!lacking.is_empty()).then(|| GameTextures::read(game));
            if let Some(wad) = levels.and_then(|levels| levels.wad_of(lacking)) {
                found.push((PathBuf::from(GAME_LEVELS), wad));
            }
        }
        let wad = match found.len() {
            0 => None,
            1 => found.pop().map(|(_, bytes)| bytes),
            _ => Some(merged(&found)?),
        };
        let mut compiled = compiler
            .compile_with_externals(&text, wad.as_deref(), &mut load)
            .map_err(failed)?;
        if seal_only {
            compiled.warnings.retain(|warning| {
                !matches!(warning, Warning::Map(QbspWarning::TextureNotFound { name })
                    if name.as_slice() == SEAL_TEXTURE)
            });
        }
        let report = MapReport::of(&compiled, missing_wads);
        let path = document.path().to_path_buf();
        if region.is_none() {
            let edits = document.edits();
            let map = document.file().to_bytes();
            self.maps.keep_report(report.clone(), edits)?;
            self.map_work.last_compile = Some(LastCompile::new((map, maps), compiled.bsp.clone()));
        }
        Ok((compiled, report, path))
    }
}

/// The part of the open map to compile, instead of the whole map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompileRegion {
    /// Compile the innermost rooms that these entities are in. A layer or group counts as a room.
    /// The part compiled is the box around those rooms.
    Rooms(Vec<EntityIndex>),
    /// The box from `min` to `max`.
    Box {
        /// Its least corner.
        min: DVec3,
        /// Its greatest corner.
        max: DVec3,
    },
}

impl CompileRegion {
    /// The region of `file` it names.
    ///
    /// # Errors
    ///
    /// [`MapEditError::NoEntity`] for an entity past the map's,
    /// [`WorkbenchError::NotInRoom`] for one in no room, and [`WorkbenchError::NoRegion`] for a
    /// region with no volume.
    pub(super) fn of(&self, file: &qs_map::MapFile) -> Result<Region, WorkbenchError> {
        let region = match self {
            Self::Box { min, max } => Region::new(DBounds::new(*min, *max)),
            Self::Rooms(entities) => {
                let rooms = file.rooms();
                let mut around = Vec::with_capacity(entities.len());
                for &entity in entities {
                    let found = file
                        .entities
                        .get(entity.get())
                        .ok_or(WorkbenchError::MapEdit(MapEditError::NoEntity { entity }))?;
                    let room = rooms.of(found).first().copied();
                    around.push(room.ok_or(WorkbenchError::NotInRoom { entity })?);
                }
                Region::of_rooms(around)
            }
        };
        region.ok_or(WorkbenchError::NoRegion)
    }

    /// The surface the region is sealed with (MAP-16.4): `skip`, solid and never drawn, so the
    /// cut draws nothing and lights nothing, and the player sees the void where the region
    /// ends.
    fn seal() -> Surface {
        Surface {
            texture: SEAL_TEXTURE.to_vec(),
            texdef: TexDef::Standard {
                shift: [0.0; 2],
                rotate: 0.0,
                scale: [1.0; 2],
            },
        }
    }
}

/// The texture a region is sealed with (MAP-16.4).
const SEAL_TEXTURE: &[u8] = b"skip";
/// What a region compile's files are named after, beside the map: `<map>-region.bsp`, so the
/// whole map's compile is not written over (MAP-16.5).
const REGION_SUFFIX: &str = "-region";

/// What the WAD of the game's levels' textures is called in an error about it.
const GAME_LEVELS: &str = "the game's levels";

/// The textures the faces of `file` name that no WAD of `wads` holds, each once in any case;
/// a WAD that does not read holds none, and is reported when the WADs are merged.
fn lacking_textures<'f>(file: &'f qs_map::MapFile, wads: &[(PathBuf, Vec<u8>)]) -> Vec<&'f [u8]> {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    for (_, bytes) in wads {
        if let Ok(wad) = Wad::read(bytes) {
            seen.extend(
                wad.lumps()
                    .iter()
                    .map(|lump| lump.name.as_bytes().to_ascii_lowercase()),
            );
        }
    }
    let mut lacking = Vec::new();
    for entity in &file.entities {
        for brush in entity.brushes() {
            for face in &brush.faces {
                if seen.insert(face.texture().to_ascii_lowercase()) {
                    lacking.push(face.texture());
                }
            }
        }
    }
    lacking
}

/// Whether any face of `file` names `texture`, in any case.
fn uses_texture(file: &qs_map::MapFile, texture: &[u8]) -> bool {
    file.entities.iter().any(|entity| {
        entity.brushes().any(|brush| {
            brush
                .faces
                .iter()
                .any(|face| face.texture().eq_ignore_ascii_case(texture))
        })
    })
}

/// One WAD of the texture lumps of `wads`, each a path and its bytes, in order, the first of
/// a name kept.
fn merged(wads: &[(PathBuf, Vec<u8>)]) -> Result<Vec<u8>, WorkbenchError> {
    let mut builder = WadBuilder::new();
    let mut taken: HashSet<Vec<u8>> = HashSet::new();
    for (path, bytes) in wads {
        let unreadable = |error| WorkbenchError::Wad {
            path: path.clone(),
            error,
        };
        let unwritable = |error| WorkbenchError::WadWrite {
            path: path.clone(),
            error,
        };
        let wad = Wad::read(bytes).map_err(unreadable)?;
        for lump in wad.lumps() {
            if !taken.insert(lump.name.as_bytes().to_ascii_lowercase()) {
                continue;
            }
            let data = wad.data(lump).map_err(unreadable)?;
            builder
                .add(lump.name.as_bytes(), lump.lump_type, data.to_vec())
                .map_err(unwritable)?;
        }
    }
    builder
        .to_bytes()
        .map_err(|error| WorkbenchError::WadWrite {
            path: wads.first().map_or_default(|(path, _)| path.clone()),
            error,
        })
}

/// `map.find_leaks`.
pub(crate) struct MapLeaks;

impl<C: HasPreview + 'static> Command<C> for MapLeaks {
    const ID: &'static str = MAP_LEAKS;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Compiles the open map in memory and reports whether it leaks, \
        with the trail from the entity the outside reaches out to the void, and the textures \
        its WADs lack.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = NoParams;
    type Output = MapReport;
    type Error = WorkbenchError;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<MapReport, C>, WorkbenchError> {
        let (workbench, preview) = context.workbench_and_preview();
        let game = preview.game_base_path(workbench.played_game());
        let (_, report, _) = workbench.compile_map(game.as_deref(), None)?;
        Ok(Outcome::outside_history(report))
    }
}

/// The parameters of `map.compile`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MapCompileParams {
    /// Compile only this part of the map, closed off with walls. The whole map is compiled when not
    /// given.
    #[serde(default)]
    pub region: Option<CompileRegion>,
}

/// `map.compile`.
pub(crate) struct MapCompile;

impl<C: HasPreview + 'static> Command<C> for MapCompile {
    const ID: &'static str = MAP_COMPILE;
    const SUMMARY: &'static str = "Compiles the open map, as it is in the editor, or only a \
        region of it, sealed, to a BSP beside it, with its portal and leak files, and reports \
        whether it leaks and the textures its WADs lack.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = MapCompileParams;
    type Output = MapReport;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: MapCompileParams,
    ) -> Result<Outcome<MapReport, C>, WorkbenchError> {
        let (workbench, preview) = context.workbench_and_preview();
        let game = preview.game_base_path(workbench.played_game());
        let (compiled, mut report, path) =
            workbench.compile_map(game.as_deref(), params.region.as_ref())?;
        let path = if params.region.is_some() {
            let stem = path
                .file_stem()
                .map_or_default(|stem| stem.to_string_lossy().into_owned());
            path.with_file_name(format!("{stem}{REGION_SUFFIX}.map"))
        } else {
            path
        };
        let files = [
            ("bsp", Some(&compiled.bsp)),
            ("prt", compiled.portal_file.as_ref()),
            ("pts", compiled.leak_file.as_ref()),
        ];
        for (extension, bytes) in files {
            let file = path.with_extension(extension);
            let failed = |error| WorkbenchError::Save {
                path: file.clone(),
                error,
            };
            let Some(bytes) = bytes else {
                // A file of an earlier compile would be read as this one's (P6-20).
                match std::fs::remove_file(&file) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(failed(error));
                    }
                    Ok(()) | Err(_) => continue,
                }
            };
            std::fs::write(&file, bytes).map_err(failed)?;
            report.written.push(file);
        }
        Ok(Outcome::outside_history(report))
    }
}

/// The portals of the open map's last compile (P6-20, MAP-28).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MapPortals {
    /// The portal file read.
    pub path: PathBuf,
    /// Each portal's outline.
    pub portals: Vec<PortalOutline>,
}

/// `map.portals`.
pub(crate) struct MapPortalsCommand;

impl<C: HasPreview + 'static> Command<C> for MapPortalsCommand {
    const ID: &'static str = MAP_PORTALS;
    const SUMMARY: &'static str = "Reads the portal file the open map's last compile wrote \
        beside it, each portal's points, to show where the map's leaves meet.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = NoParams;
    type Output = MapPortals;
    type Error = WorkbenchError;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<MapPortals, C>, WorkbenchError> {
        let document = context.workbench().map().ok_or(WorkbenchError::NoMap)?;
        let path = document.path().with_extension("prt");
        let text = qs_paths::read_regular_file(&path)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        let portals =
            qs_map_vis::portal_windings(&text).map_err(|error| WorkbenchError::PortalFile {
                path: path.clone(),
                error,
            })?;
        Ok(Outcome::unchanged(MapPortals { path, portals }))
    }
}

#[cfg(test)]
pub(crate) mod tests;
