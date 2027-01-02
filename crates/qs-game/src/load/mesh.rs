// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading what the renderer draws: the map's surfaces, the models, and where the camera stands.

use qs_bsp::wads::{wad_files, wad_key};
use qs_bsp::{Bsp, BspLoader, ConsolePrint, FoundLit, LitChoice, PathId, mod_load_lighting};
use qs_client::Client;
use qs_render::{
    Camera, Degrees, Extras, Liquid, Look, MapMesh, MeshBuilder, ModelGame, Palette, Placement,
    Play, Surface, TextureFiles,
};
use qs_sim::World;
use qs_sim::quakeworld_client::Collision;
use qs_units::Vec3;
use qs_wad::MapWad;

use super::files::GameFiles;
use crate::Error;
use crate::args::{Args, Show};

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
/// The world's model index, 1, `cl.model_precache[1]`: the map, already read.
const WORLD_MODEL: usize = 1;

/// The map's mesh, as [`GameFiles::map_mesh`] makes it.
pub(crate) struct WorldMesh {
    /// The world's and the other brush models' surfaces.
    pub(crate) mesh: MapMesh,
    /// Each entity drawn by another BSP's model, with its instance in the mesh.
    pub(crate) instances: Vec<(qs_client::EntitySlot, usize)>,
    /// The line the map's `.lit` printed, with its console print (BSP-18.9).
    pub(crate) printed: Option<(ConsolePrint, String)>,
}

impl GameFiles {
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
        play.model_formats = self.formats;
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

    /// Reads the pictures that `client`'s server has put on its screen into `play`; whether any was
    /// added, and the map needs a new renderer.
    pub(crate) fn load_pictures(&self, play: &mut Play, client: &Client) -> bool {
        let mut is_added = false;
        for path in client.picture_files() {
            is_added |= play.add_picture(&path, &*self.read);
        }
        is_added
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

    /// The bytes of each WAD `Mod_LoadWadFiles` opens for the world whose entity text is
    /// `entities`, while `external_textures` is set (WAD3-4.1): the files `W_LoadWadList` opens
    /// for its `wad` key (WAD3-4.2), in the key's order, each name's file, else the same under
    /// `gfx/`; a name with neither is left out.
    pub(super) fn world_wads(
        &self,
        entities: &[u8],
        external_textures: Option<f32>,
    ) -> Vec<Vec<u8>> {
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

    /// The choice QuakeSpasm's `Mod_LoadLighting` makes of the `.lit` file `lit_name` for the
    /// BSP `bsp_name` whose lighting lump is `lighting_len` bytes, with the file's `bytes`
    /// (BSP-18).
    pub(super) fn lit_choice<'a>(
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
}

impl Args {
    /// Where the camera stands as the level starts: at the point the command line gives, facing
    /// the kind of surface it asks to see, at the player's start in `entities`, or in the middle
    /// of the map.
    pub(super) fn first_camera(&self, mesh: &MapMesh, entities: &[u8]) -> Camera {
        let at: Option<[f32; 4]> = self
            .at
            .as_deref()
            .and_then(|values| <[f32; 4]>::try_from(values).ok());
        if let Some([x, y, z, yaw]) = at {
            let mut camera = Camera::new(Vec3::new(x, y, z), Degrees::new(yaw));
            camera.turn(Degrees::new(0.0), Degrees::new(PLACED_PITCH));
            return camera;
        }
        self.show
            .map(|show| match show {
                Show::Water => Surface::Turbulent(Liquid::Blended),
                Show::Sky => Surface::Sky,
            })
            .and_then(|surface| camera_facing(mesh, surface))
            .or_else(|| player_start_camera(entities))
            .unwrap_or_else(|| Camera::new(mesh.bounds.centre(), Degrees::new(0.0)))
    }
}

/// Whether an entity's `model` is a brush model of a BSP of its own, drawn from that file:
/// any `.bsp`, the health and ammo boxes and the barrels of `maps/b_*.bsp` among them, but the
/// map's own, `world`, whose models are the mesh's.
pub(super) fn is_external_brush_model(model: &str, world: &str) -> bool {
    model.ends_with(".bsp") && model != world
}

/// A camera looking at the middle of the first batch drawn as `surface` is, any liquid for a
/// liquid, in the map: above water looking down, below sky looking up.
fn camera_facing(mesh: &MapMesh, surface: Surface) -> Option<Camera> {
    let batch = mesh.batches.iter().find(|b| b.surface.drawn_as(surface))?;
    let first = usize::try_from(batch.first).ok()?;
    let count = usize::try_from(batch.count).ok()?;
    let corners: Vec<Vec3> = mesh
        .indices
        .get(first..first.checked_add(count)?)?
        .iter()
        .filter_map(|&i| mesh.vertices.get(usize::try_from(i).ok()?))
        .map(|v| Vec3::from(v.position))
        .collect();
    let n = f32::from(u16::try_from(corners.len()).ok()?);
    let mut middle = Vec3::ZERO;
    for corner in &corners {
        middle += corner.map(|c| c / n);
    }
    let (rise, pitch) = match surface {
        Surface::Sky => SKY_VIEW,
        Surface::Turbulent(_) | Surface::Lit => SURFACE_VIEW,
    };
    let mut camera = Camera::new(
        Vec3::new(middle.x() - STAND_BACK, middle.y(), middle.z() + rise),
        Degrees::new(0.0),
    );
    camera.turn(Degrees::new(0.0), Degrees::new(pitch));
    Some(camera)
}

/// The first `info_player_start`'s origin, at eye height, and angle in the entity lump.
fn player_start_camera(entities: &[u8]) -> Option<Camera> {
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
            return Some(Camera::new(Vec3::from(origin), Degrees::new(angle)));
        }
    }
    None
}
