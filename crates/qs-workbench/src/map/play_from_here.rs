// SPDX-License-Identifier: GPL-3.0-or-later

//! `map.play_from_here` (P6-12): the open map compiled quickly and played from a point, such as
//! the map view's camera, while its full compile is made to be swapped in.

use std::collections::HashSet;
use std::path::Path;

use qs_bsp::{Bsp, BspLoader};
use qs_commands::{Command, Outcome, Precondition};
use qs_engine::{ClientError, ErrorCode};
use qs_map_edit::textures::light_palette;
use qs_map_edit::{MapEditError, MapGame as _, MapReport};
use qs_map_light::{Extras, Finish, Light, Lighted, Sampling, Sidecars};
use qs_sim::DEFAULT_VIEWHEIGHT;
use qs_sim::collision::{CONTENTS_SOLID, HullSet};
use qs_units::{DVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::compile::CompileRegion;
use crate::WorkbenchError;
use crate::preview::game_options::GameOptions;
use crate::preview::{GameStart, HasPreview, Preview, PreviewError};

/// The id of `map.play_from_here`.
pub const MAP_PLAY_FROM_HERE: &str = "map.play_from_here";

/// The parameters of `map.play_from_here`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayFromHereParams {
    /// Where the player's eye goes: the map view's camera. The player's origin is
    /// `view_ofs` below it, moved up or down to the nearest place its box fits. When not
    /// given, the player starts where the map's own first `info_player_start` stands, as
    /// the game starts the map; a map with none is refused.
    #[serde(default)]
    pub eye: Option<DVec3>,
    /// Which way the player faces, pitch, yaw and roll in degrees; when not given, the way
    /// the player start faces with no eye, and ahead along x with one.
    #[serde(default)]
    pub angles: Option<[f64; 3]>,
    /// Compile only this part of the map, closed off with walls, so that the room you work on
    /// compiles at once. The whole map is compiled when not given.
    #[serde(default)]
    pub region: Option<CompileRegion>,
    /// Whether the game runs or is left paused where the player was put. Paused, the game
    /// starts paused, the player is put in place and one frame is run to show the view from
    /// there: `engine.screenshot` then shows the map with every monster where the map put
    /// it, not yet awake, which is the picture to review a room by; `preview.resume` plays
    /// on. Running when not given.
    #[serde(default)]
    pub start: GameStart,
    /// The game: single player, coop or deathmatch, the players on this machine and the bots;
    /// the one `preview.set_game` chose when absent, single player with no bots until then. The
    /// player put at the eye is the first.
    #[serde(default)]
    pub game: Option<GameOptions>,
}

/// How far, in whole units up or down, [`PlayFromHereParams::origin_in`] looks for room for
/// the player's box: as far as the box is tall above its origin and then some, so a camera
/// near a floor or a ceiling still finds the room beside it.
const PLAYER_ROOM_SEARCH: u8 = 64;

/// Hull 1, the clipping hull of the player's box, (-16, -16, -24) to (16, 16, 32) (BSP-11.3).
const PLAYER_HULL: usize = 1;

/// The classname of the entity a map starts its player at.
const PLAYER_START: &[u8] = b"info_player_start";

impl PlayFromHereParams {
    /// Why no player fits at `eye`. It names what gave the place: the camera, or with no eye the
    /// map's own start, whose origin is `view_ofs` below the eye.
    fn no_room(&self, eye: DVec3) -> PreviewError {
        if self.eye.is_some() {
            return PreviewError::NoRoom(eye);
        }
        let [x, y, z] = eye.get();
        PreviewError::NoRoomAtStart(DVec3::new(x, y, z - f64::from(DEFAULT_VIEWHEIGHT)))
    }

    /// Refuses a region that `eye` is outside, before anything is compiled or written: it would
    /// put the player in the seal.
    fn check_region(&self, file: &qs_map::MapFile, eye: DVec3) -> Result<(), PreviewError> {
        let Some(region) = &self.region else {
            return Ok(());
        };
        if region.of(file).map_err(PreviewError::Build)?.holds(eye) {
            return Ok(());
        }
        Err(PreviewError::Build(if self.eye.is_none() {
            WorkbenchError::StartOutsideRegion
        } else {
            WorkbenchError::EyeOutsideRegion
        }))
    }

    /// The eye and the facing to play `file` from: those given, or with no eye the map's
    /// first `info_player_start`, the eye `view_ofs` above its origin and the facing its
    /// own unless one is given (L-52).
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoPlayerStart`] when no eye is given and the map has no start.
    pub(crate) fn view_in(
        &self,
        file: &qs_map::MapFile,
    ) -> Result<(DVec3, Option<[f64; 3]>), WorkbenchError> {
        if let Some(eye) = self.eye {
            return Ok((eye, self.angles));
        }
        let start = file
            .entities
            .iter()
            .find(|entity| entity.classname() == Some(PLAYER_START))
            .ok_or(WorkbenchError::NoPlayerStart)?;
        let [x, y, z] = start.origin().get();
        let eye = DVec3::new(x, y, z + f64::from(DEFAULT_VIEWHEIGHT));
        Ok((eye, self.angles.or_else(|| start.angles())))
    }

    /// Where the player's origin goes in `bsp` for the eye `eye`: `view_ofs` (id's
    /// `'0 0 22'`, NET-4.4) below the eye, at the nearest height within
    /// `PLAYER_ROOM_SEARCH` units where hull 1, the player's box, is not in solid; looked
    /// for first above, then below, a unit at a time.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NoRoom`] when the box fits nowhere along that line, or the eye is not a
    /// point the game can hold.
    pub fn origin_in(eye: DVec3, bsp: &Bsp<'_>) -> Result<Vec3, PreviewError> {
        let no_room = || PreviewError::NoRoom(eye);
        let [x, y, eye] = eye.get().map(single);
        let z = eye - DEFAULT_VIEWHEIGHT;
        if ![x, y, z].iter().all(|c| c.is_finite()) {
            return Err(no_room());
        }
        let heads = bsp.models.first().map_or_default(|model| model.headnode);
        let hulls = HullSet::new(bsp);
        let hull = hulls.hull(PLAYER_HULL, &heads);
        let fits = |p: Vec3| {
            hull.point_contents(hull.first, p)
                .is_ok_and(|contents| contents != CONTENTS_SOLID)
        };
        (0..=PLAYER_ROOM_SEARCH)
            .flat_map(|step| [f32::from(step), -f32::from(step)])
            .map(|lift| Vec3::new(x, y, z + lift))
            .find(|&p| fits(p))
            .ok_or_else(no_room)
    }
}

/// The light below which a place is dark: the level id raises the player's own weapon to, so
/// that it can be seen (REND-4.11).
const DARK_BELOW: i32 = 24;

/// The classnames that start with this are lights.
const LIGHT_CLASS: &[u8] = b"light";

/// A place of a lit map and the light there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceLight {
    /// The classname of the entity that stands there.
    pub classname: String,
    /// Its origin.
    pub origin: Vec3,
    /// The light of the floor below it, as the game shades a model standing there
    /// (REND-4.10): 0 is black, about 100 a lit room, 255 the most a lightmap holds.
    pub light: i32,
}

/// The classnames that start with this are where a player enters the map.
const PLAYER_START_CLASS: &[u8] = b"info_player";

/// The first light style a switchable light is given (LIGHT-6): below it a style is one
/// of the fixed patterns, which are never off.
const FIRST_SWITCHABLE_STYLE: u32 = 32;

/// `START_OFF`, the spawnflag a light starts off with: id's `light` (`misc.qc` of QuakeC
/// 1.01) runs `lightstyle(self.style, "a")` for it.
const START_OFF: u32 = 1;

/// A whole number a map entity's key holds, 0 for none or one that is not a number.
fn key_number(entity: &qs_map::Entity, key: &[u8]) -> u32 {
    entity
        .value(key)
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

impl PlaceLight {
    /// The light at `origin` of the lit map `bsp` as a game just started lights it: every
    /// style as the map was lit, but those of `off`, the switchable lights that start off.
    #[must_use]
    pub fn at(bsp: &Bsp<'_>, off: &[u8], origin: Vec3) -> i32 {
        let scale = |style: u8| {
            if off.contains(&style) {
                0
            } else {
                qs_client::UNSET_STYLE_SCALE
            }
        };
        qs_client::light_point(bsp, &scale, origin)
    }

    /// The light styles of `lump`'s lights that start off: each light with a switchable
    /// style and the `START_OFF` spawnflag.
    fn styles_off(lump: &qs_map::MapFile) -> Vec<u8> {
        lump.entities
            .iter()
            .filter(|entity| {
                entity
                    .classname()
                    .is_some_and(|name| name.starts_with(LIGHT_CLASS))
                    && key_number(entity, b"spawnflags") & START_OFF != 0
            })
            .map(|entity| key_number(entity, b"style"))
            .filter(|&style| style >= FIRST_SWITCHABLE_STYLE)
            .filter_map(|style| u8::try_from(style).ok())
            .collect()
    }

    /// The light where the player was put, at `origin`, and the entities of the lit map `bsp`
    /// that stand in the dark: each entity of its entity lump, which is what the game spawns,
    /// that the game draws or a player enters at, where the light is below `DARK_BELOW`.
    /// `drawn` says whether a classname's entities are drawn, which the project's QuakeC
    /// tells by the model its spawn function sets; a path corner, a trigger's target or a
    /// sound has nothing to see. An entity with a model of the map's is passed over: its
    /// origin is not where it stands.
    ///
    /// # Errors
    ///
    /// The lump's error when it does not parse, so that no list is not read as no dark.
    pub fn around(
        bsp: &Bsp<'_>,
        origin: Vec3,
        drawn: &dyn Fn(&str) -> bool,
    ) -> Result<(i32, Vec<Self>), qs_map::MapError> {
        let lump = qs_map::MapFile::parse(bsp.entity_lump)?;
        let off = Self::styles_off(&lump);
        let mut dark = Vec::new();
        for entity in lump.entities.iter().skip(1) {
            let Some(classname) = entity.classname() else {
                continue;
            };
            let name = String::from_utf8_lossy(classname);
            let seen = classname.starts_with(PLAYER_START_CLASS) || drawn(&name);
            if !seen || entity.value(b"origin").is_none() || entity.submodel().is_some() {
                continue;
            }
            let origin = Vec3::from(entity.origin().get().map(single));
            let light = Self::at(bsp, &off, origin);
            if light < DARK_BELOW {
                dark.push(Self {
                    classname: name.into_owned(),
                    origin,
                    light,
                });
            }
        }
        Ok((Self::at(bsp, &off, origin), dark))
    }
}

/// What `map.play_from_here` played.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PlayedHere {
    /// The map's name, as the game's `map` command takes it.
    pub map: String,
    /// Where the game put the player: its origin, in the map's units. It is the eye less
    /// the view height when the player's box is free there, else the nearest height above
    /// or below where it is free of the world and of every entity (BRIDGE-4.19).
    pub origin: Vec3,
    /// What compiling it found.
    pub report: MapReport,
    /// What lighting it warned of, as `light` prints each.
    pub light_warnings: Vec<String>,
    /// The light where the player was put (REND-4.10): 0 is black, about 100 a lit room.
    /// Below 24 the place is too dark to see by, and a picture of it shows little. It is the
    /// fast light's, as the game starts with: the lights' own light with no bounce, and a
    /// switchable light that starts off as dark. The full light swapped in afterwards can
    /// only be brighter where the map sets bounce.
    pub light: i32,
    /// The entities that stand in the dark, a light below 24 by the same measure: the
    /// player starts, and the monsters, items and other things the game draws. A room is
    /// dark when what stands in it is; add a light there, or raise one's `light` key.
    pub dark: Vec<PlaceLight>,
}

/// A float of a map, as the game's single precision holds it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the game holds positions and angles in single precision"
)]
const fn single(value: f64) -> f32 {
    value as f32
}

/// `count` of a thing named `one`, or `many` when it is not one of them.
fn counted(count: usize, one: &str, many: &str) -> String {
    let name = if count == 1 { one } else { many };
    format!("{count} {name}")
}

/// The status line of a map played with something to say: its light warnings and what stands
/// in the dark, after whether the game runs or waits; none when there is neither.
pub(super) fn played_status(
    name: &str,
    start: GameStart,
    warnings: &[String],
    dark: &[PlaceLight],
) -> Option<String> {
    let mut found = Vec::new();
    if let Some(first) = warnings.first() {
        let count = counted(warnings.len(), "light warning", "light warnings");
        found.push(format!("{count}, the first {first}"));
    }
    if let Some(first) = dark.first() {
        let count = counted(dark.len(), "entity stands", "entities stand");
        found.push(format!(
            "{count} in the dark, the first a {}",
            first.classname
        ));
    }
    if found.is_empty() {
        return None;
    }
    let verb = match start {
        GameStart::Running => "Playing",
        GameStart::Paused => "Paused in",
    };
    Some(format!("{verb} {name}: {}", found.join("; ")))
}

/// Writes `lit` into the folder `maps` as the map `name` the game loads.
fn write_played(maps: &Path, name: &str, lit: &Lighted) -> Result<(), PreviewError> {
    std::fs::create_dir_all(maps)
        .map_err(|error| PreviewError::Write(maps.to_path_buf(), error))?;
    let files = [
        ("bsp", Some(&lit.bsp)),
        ("lit", lit.lit.as_ref()),
        ("ent", None),
    ];
    for (extension, bytes) in files {
        // A name with a dot of its own keeps it: `e1m1.v2` is `e1m1.v2.bsp`.
        let file = maps.join(format!("{name}.{extension}"));
        match bytes {
            Some(bytes) => std::fs::write(&file, bytes)
                .map_err(|error| PreviewError::Write(file.clone(), error))?,
            // A `.lit` from an earlier play would colour this one wrongly (BSP-18.2), and
            // an `.ent` would people it with another compile's entities.
            None => {
                if file.exists() {
                    std::fs::remove_file(&file)
                        .map_err(|error| PreviewError::Write(file.clone(), error))?;
                }
            }
        }
    }
    Ok(())
}

impl Preview {
    /// Puts the running game's player as near `origin` as its box is free of the map's entities too,
    /// which the BSP's hull does not hold, and answers where that is (BRIDGE-4.19); `None` when an
    /// entity fills the place and every height near it.
    fn place_player(
        &mut self,
        origin: Vec3,
        angles: [f32; 3],
    ) -> Result<Option<Vec3>, PreviewError> {
        let client = self.client().ok_or(PreviewError::NotRunning)?;
        match client.place_player_near(origin.get(), angles) {
            Ok(placed) => Ok(Some(Vec3::from(placed))),
            Err(ClientError::Rpc {
                code: ErrorCode::InvalidParams,
                ..
            }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// `map.play_from_here`.
pub(crate) struct MapPlayFromHere;

impl<C: HasPreview + 'static> Command<C> for MapPlayFromHere {
    const ID: &'static str = MAP_PLAY_FROM_HERE;
    const SUMMARY: &'static str = "Compiles the open map quickly, with no vis and fast light, \
        and starts the game on it. The player starts at the point \
        and angle given, such as the map view's camera, or at the \
        map's own player start. The answer says where the player \
        was put, how light it is there and which entities stand in \
        the dark. With start paused, the game waits before its \
        monsters wake, so a screenshot shows the map as it was \
        built.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = PlayFromHereParams;
    type Output = PlayedHere;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: PlayFromHereParams,
    ) -> Result<Outcome<PlayedHere, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let document = workbench
            .map()
            .ok_or(PreviewError::Build(WorkbenchError::NoMap))?;
        let (eye, angles) = params
            .view_in(document.file())
            .map_err(PreviewError::Build)?;
        params.check_region(document.file(), eye)?;
        let game = preview.game_base_path(workbench.played_game());
        let format = workbench.played_game().maps();
        let (compiled, report, path) = workbench
            .compile_map(game.as_deref(), params.region.as_ref())
            .map_err(PreviewError::Build)?;
        // What the compile tells light of each face and leaf (QBSP-15.54, QBSP-15.55).
        let sidecars = Sidecars::new(compiled.surfaces, compiled.leaves);
        // The game's palette colours what glass and a projected texture give (LIGHT-11.6).
        let palette = light_palette(workbench.root(), (game.as_deref(), format));
        let extras = Extras {
            palette: palette.as_deref(),
            ..sidecars.extras()
        };
        // The quick light, without dirt and bounce (MAP-13, LIGHT-8.8).
        let lit = Light::new(Sampling::Fast)
            .with_finish(Finish::Quick)
            .for_game(format)
            .run_with(&compiled.bsp, extras)
            .map_err(|error| PreviewError::Build(WorkbenchError::MapLight { error }))?;
        let bsp =
            Bsp::read_format(&lit.bsp, BspLoader::default(), format, &[]).map_err(|error| {
                PreviewError::Build(WorkbenchError::MapEdit(MapEditError::Bsp {
                    path: path.clone(),
                    error,
                }))
            })?;
        let built = preview.checked_build(workbench)?;
        let (project, mod_name) = (&built.project, &built.mod_name);
        let name = path
            .file_stem()
            .map_or_default(|stem| stem.to_string_lossy().into_owned());
        let maps = project.join("build").join(mod_name).join("maps");
        write_played(&maps, &name, &lit)?;
        // The map is written first, as a compile writes it; a camera with no room for the
        // player then plays nothing.
        let origin = PlayFromHereParams::origin_in(eye, &bsp).map_err(|_| params.no_room(eye))?;
        // What is drawn is what the QuakeC gives a model; read before the game starts, so
        // that nothing plays when it cannot be told.
        let drawn: HashSet<String> = workbench
            .entity_classes()
            .map_err(PreviewError::Build)?
            .into_iter()
            .filter(|class| class.model.is_some())
            .map(|class| class.name)
            .collect();
        let entity_lump = |error| {
            PreviewError::Build(WorkbenchError::MapEdit(MapEditError::Map {
                path: path.clone(),
                error,
            }))
        };
        // The player's own light is read again where the game puts it.
        let (_, dark) =
            PlaceLight::around(&bsp, origin, &|name| drawn.contains(name)).map_err(entity_lump)?;
        let game = params.game.unwrap_or_else(|| workbench.game());
        preview.play_built(built, Some(name.clone()), params.start, game)?;
        let angles = angles.unwrap_or_default().map(single);
        let Some(origin) = preview.place_player(origin, angles)? else {
            preview.stop();
            return Err(params.no_room(eye));
        };
        if params.start == GameStart::Paused {
            // One frame, so the client's view is the player's new place; no monster has
            // moved in it. A game that cannot be stepped is not left running half started.
            if let Err(error) = preview.step() {
                preview.stop();
                return Err(error);
            }
        }
        // P7-02: full vis and full light of the same BSP, swapped in when done; a map that leaks
        // has no portals to see through, and plays with the fast compile.
        match compiled.portal_file {
            Some(portals) => preview.start_full_build(
                name.clone(),
                maps.join(format!("{name}.bsp")),
                (compiled.bsp, portals, sidecars, palette, format),
            ),
            None => preview.note(
                "The map leaks: it plays with the fast compile, and its full compile waits for \
                 it to be sealed",
            ),
        }
        let light_warnings: Vec<String> = lit.warnings.iter().map(ToString::to_string).collect();
        let (light, _) = PlaceLight::around(&bsp, origin, &|_| false).map_err(entity_lump)?;
        if let Some(found) = played_status(&name, params.start, &light_warnings, &dark) {
            preview.set_status(found);
        }
        Ok(Outcome::outside_history(PlayedHere {
            map: name,
            origin,
            report,
            light_warnings,
            light,
            dark,
        }))
    }
}
