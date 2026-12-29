// SPDX-License-Identifier: GPL-3.0-or-later

//! What the map editor asks for: each edit, selection or change of the view, which the map feature
//! runs as a command.

use qs_layout::{KeepViewParams, MapCameraParams, MapGrid, MapPanes, MapShading};
use qs_map_edit::{BrushIndex, EntityIndex, FlagChange, Keep, MapFound, MapSearchParams, QuickFix};
use qs_units::{Axis, DVec3};
use qs_wad::texture::Dither;

use super::shown::ShowFilter;
use crate::map::groups::GroupAction;
use crate::map::profiles::ProfileAction;
use crate::map::review::ReviewAction;
use crate::map::tools::BrushAction;

/// An edit or a selection the map editor asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum MapAction {
    /// Select an entity, or clear the selection.
    Select(Option<EntityIndex>),
    /// Move an entity by map units.
    Move(EntityIndex, DVec3),
    /// Flip or turn the selection (P7-08).
    Arrange(Arrange),
    /// Delete an entity.
    Delete(EntityIndex),
    /// Duplicate an entity.
    Duplicate(EntityIndex),
    /// Set a key of an entity and of the others listed.
    SetKey(EntityIndex, Vec<EntityIndex>, String, String),
    /// Set or clear a spawnflag of an entity and of the others listed, each keeping its other
    /// flags.
    SetFlag(EntityIndex, Vec<EntityIndex>, u32, FlagChange),
    /// Place a point entity of a class at an origin.
    Place(String, DVec3),
    /// Point a key of an entity, one the code fires entities by, at another entity.
    Link(EntityIndex, String, EntityIndex),
    /// Show only the entities the game spawns at a skill and in a kind of game.
    Filter(ShowFilter),
    /// Hide, isolate or lock entities, or change a layer (P5-14).
    Group(GroupAction),
    /// Move an entity or group into a layer or group, the world for the default layer (P5-16).
    MoveTo(EntityIndex, EntityIndex),
    /// What the view's context menu asked that no other action does (P7-08).
    Menu(MenuAction),
    /// Add a WAD file to the map's `wad` key (P7-08).
    AddWad(std::path::PathBuf),
    /// Remove a key of an entity.
    RemoveKey(EntityIndex, String),
    /// Save the map.
    Save,
    /// After another program changed the map, keep the file or the edits.
    Resolve(Keep),
    /// List how the changed file differs.
    Compare,
    /// Create, cut, reshape, subtract, merge or delete brushes (P6-08).
    Brush(BrushAction),
    /// Change how the map view looks: its panes, shading, grid or camera.
    View(ViewSetting),
    /// Import the PNG at the path as a texture of the name (P6-16).
    ImportTexture(std::path::PathBuf, String, Dither),
    /// Compile the map fast and play it with the player at the 3D view's camera (P6-12).
    PlayFromHere,
    /// Check the map for leaks and missing textures (P6-11).
    CheckLeaks,
    /// List the project's prefabs (P6-23).
    ListPrefabs,
    /// Copy the prefab at the path into the map at an origin (P6-23).
    PlacePrefab(std::path::PathBuf, DVec3),
    /// Copy the selection to the clipboard, or paste map text (P7-08).
    Clipboard(ClipboardAction),
    /// List the map's issues (P6-19).
    CheckIssues,
    /// Fire an entity in the simulation and show what the QuakeC did (L-76).
    Fire(EntityIndex),
    /// List the issues only running the map shows (L-76).
    CheckLogic,
    /// Count the map's monsters, ammo, health and armour on each skill, with a tally of the
    /// entities selected (L-78).
    CheckBalance(Vec<EntityIndex>),
    /// Apply an issue's quick fix (P6-19).
    Fix(QuickFix),
    /// Search the map's entities and brushes (P6-19).
    Find(MapSearchParams),
    /// Select what a search found, in place of the selection (P7-08).
    SelectFound(MapFound),
    /// Choose or run a compile profile, show the portals or restore a backup (P6-20).
    Profile(ProfileAction),
    /// Accept or reject map edits waiting for review (P6-21).
    Review(ReviewAction),
}

/// What the view's context menu asks that no other action does (P7-08).
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    /// Make the world's brushes a brush entity of the class.
    MakeBrushEntity(String, Vec<BrushIndex>),
    /// Give a brush entity's brushes back to the world.
    MakeStructural(EntityIndex),
    /// Select these entities.
    SelectAll(Vec<EntityIndex>),
    /// Extract these entities of a linked group into new linked groups.
    ExtractLinked(Vec<EntityIndex>),
}

/// A copy of the selection to the clipboard, or a paste of map text (P7-08).
#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardAction {
    /// Copy these brushes and entities as map text.
    Copy(Vec<(EntityIndex, BrushIndex)>, Vec<EntityIndex>),
    /// Paste the text with the middle of its floor at the point, or where it was.
    Paste(String, Option<DVec3>),
}

/// A change of how the map view looks, a `view.*` command of the layout.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewSetting {
    /// Split the map view into other panes (P6-09).
    Panes(MapPanes),
    /// Draw the 3D pane as lines, textured or lit (P7-13).
    Shading(MapShading),
    /// Snap to this grid (P7-08).
    Grid(MapGrid),
    /// Change the camera settings (P7-08).
    Camera(MapCameraParams),
    /// Keep the 3D view's camera as a saved view (UI-23).
    KeepView(KeepViewParams),
}

/// A flip or turn of the selection: its whole entities and its brushes (P7-08).
#[derive(Clone, Debug, PartialEq)]
pub enum Arrange {
    /// Mirror along an axis (`map.flip`).
    Flip(Vec<EntityIndex>, Vec<(EntityIndex, BrushIndex)>, Axis),
    /// Turn by degrees about the vertical (`map.rotate_objects`).
    Turn(Vec<EntityIndex>, Vec<(EntityIndex, BrushIndex)>, f64),
}
