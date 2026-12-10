// SPDX-License-Identifier: GPL-3.0-or-later

//! The map outline (P5-16, MAP-31): every layer, group and entity of the open map in a tree as
//! TrenchBroom's map inspector shows them: the default layer, holding the world and what no layer
//! names, then each layer; in each, its groups, then its entities by classname and targetname, each
//! with its brush count. `map.outline` filters it by text; `map.move_to_layer_or_group` moves an
//! entity or a group into another layer or group, as dragging a row does.

use qs_commands::params::ValueSource;
use std::collections::{BTreeMap, BTreeSet};

use qs_commands::{Command, Outcome, Precondition};
use qs_map::{EntityPlace, RoomKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::groups::NAME_KEY;
use super::links::TARGETNAME;
use super::{EntityIndex, MapDocument, MapEdited, edit_map};
use crate::{HasMap, MapEditError};

/// The id of `map.outline`.
pub const MAP_OUTLINE: &str = "map.outline";
/// The id of `map.move_to_layer_or_group`.
pub const MAP_MOVE_TO: &str = "map.move_to_layer_or_group";

/// The parameters of `map.outline`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlineParams {
    /// Keep only what holds this text, ignoring case: a classname, a key, a value or a name;
    /// the layers and groups around a match stay. Everything is kept when absent.
    #[serde(default)]
    pub filter: Option<String>,
}

/// What a row of the outline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RowKind {
    /// A layer, or the default layer, which is the world.
    Layer,
    /// A group.
    Group,
    /// A group linked to others (MAP-9.5).
    LinkedGroup,
    /// An entity.
    Entity,
}

/// One row of the outline and the rows under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutlineRow {
    /// The entity the row is: the world for the default layer.
    pub entity: EntityIndex,
    /// What it is.
    pub kind: RowKind,
    /// A layer's or group's name, an entity's classname.
    pub label: String,
    /// An entity's targetname.
    pub targetname: Option<String>,
    /// The brushes of the entity itself.
    pub brushes: usize,
    /// The rows under it: groups, then entities.
    pub rows: Vec<OutlineRow>,
}

impl OutlineRow {
    /// Whether this row or a row under it is `entity`'s.
    #[must_use]
    pub fn holds(&self, entity: EntityIndex) -> bool {
        self.entity == entity || self.rows.iter().any(|row| row.holds(entity))
    }

    /// The row's entity and every entity under it, the row's own first: what an action on
    /// the row acts on, a group with its members.
    #[must_use]
    pub fn entities(&self) -> Vec<EntityIndex> {
        let mut entities = vec![self.entity];
        for row in &self.rows {
            entities.extend(row.entities());
        }
        entities
    }

    /// How many rows this row and those under it hold.
    #[must_use]
    pub fn count(&self) -> usize {
        self.rows
            .iter()
            .map(Self::count)
            .fold(1, usize::saturating_add)
    }
}

/// The parameters of `map.move_to_layer_or_group`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveToParams {
    /// The entity or group to move.
    pub entity: EntityIndex,
    /// The layer or group to move it into; the world for the default layer.
    pub into: EntityIndex,
}

impl MapDocument {
    /// The outline of the open map, filtered by `filter` (MAP-31).
    #[must_use]
    pub fn outline(&self, filter: Option<&str>) -> Vec<OutlineRow> {
        let file = &self.file;
        let parents = file.parents();
        let mut children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (place, entity) in file.entities.iter().enumerate().skip(1) {
            // A layer is a top row; it stands in no container.
            if matches!(entity.container(), Some((RoomKind::Layer, _))) {
                continue;
            }
            let parent = parents
                .get(place)
                .copied()
                .flatten()
                .map_or(0, EntityPlace::get);
            children.entry(parent).or_default().push(place);
        }
        let filter = filter
            .map(str::to_lowercase)
            .filter(|filter| !filter.is_empty());
        let mut seen = BTreeSet::new();
        let mut layers = vec![0];
        layers.extend(
            file.entities
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e.container(), Some((RoomKind::Layer, _))))
                .map(|(place, _)| place),
        );
        layers
            .into_iter()
            .filter_map(|place| self.row(place, &children, filter.as_deref(), &mut seen))
            .collect()
    }

    /// The row of the entity at `place` and those under it, or none when `filter` keeps
    /// nothing of it; `seen` stops a loop of groups naming each other.
    fn row(
        &self,
        place: usize,
        children: &BTreeMap<usize, Vec<usize>>,
        filter: Option<&str>,
        seen: &mut BTreeSet<usize>,
    ) -> Option<OutlineRow> {
        if !seen.insert(place) {
            return None;
        }
        let entity = self.file.entities.get(place)?;
        let (kind, label) = match entity.container() {
            Some((RoomKind::Layer, _)) => (RowKind::Layer, entity.text(NAME_KEY)),
            Some((RoomKind::Group, _)) if entity.is_linked_group() => {
                (RowKind::LinkedGroup, entity.text(NAME_KEY))
            }
            Some((RoomKind::Group, _)) => (RowKind::Group, entity.text(NAME_KEY)),
            None if place == 0 => (RowKind::Layer, None),
            None => (
                RowKind::Entity,
                entity
                    .classname()
                    .map(|name| String::from_utf8_lossy(name).into_owned()),
            ),
        };
        let mut under: Vec<OutlineRow> = children
            .get(&place)
            .into_iter()
            .flatten()
            .filter_map(|&child| self.row(child, children, filter, seen))
            .collect();
        under.sort_by(|a, b| {
            let rank = |row: &OutlineRow| row.kind == RowKind::Entity;
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.targetname.cmp(&b.targetname))
                .then_with(|| a.entity.cmp(&b.entity))
        });
        let row = OutlineRow {
            entity: EntityIndex::new(place),
            kind,
            label: label.unwrap_or_default(),
            targetname: entity.text(TARGETNAME),
            brushes: entity.brushes().count(),
            rows: under,
        };
        let keep = match filter {
            None => true,
            Some(filter) => !row.rows.is_empty() || entity.mentions(filter),
        };
        keep.then_some(row)
    }

    /// The layer or group the entity or group at `entity` would go into at `into`, the world
    /// for the default layer, and whether it is already there.
    fn move_target(
        &self,
        entity: EntityIndex,
        into: EntityIndex,
    ) -> Result<(Option<(RoomKind, qs_map::ContainerId)>, bool), MapEditError> {
        let moved = self
            .file
            .entities
            .get(entity.get())
            .ok_or(MapEditError::NoEntity { entity })?;
        // The world and a layer's own entity stand in no container.
        if entity.is_world() || matches!(moved.container(), Some((RoomKind::Layer, _))) {
            return Err(MapEditError::CannotMove { entity });
        }
        let target = self
            .file
            .entities
            .get(into.get())
            .ok_or(MapEditError::NoEntity { entity: into })?
            .container();
        if target.is_none() && !into.is_world() {
            return Err(MapEditError::NotContainer { entity: into });
        }
        // A group cannot go into itself or a group inside it.
        let parents = self.file.parents();
        let mut at = Some(EntityPlace::new(into.get()));
        for _ in 0..parents.len() {
            match at {
                Some(place) if place.get() == entity.get() => {
                    return Err(MapEditError::NotContainer { entity: into });
                }
                Some(place) => at = parents.get(place.get()).copied().flatten(),
                None => break,
            }
        }
        let now = parents.get(entity.get()).copied().flatten();
        let there = now.map_or_else(|| into.is_world(), |now| now.get() == into.get());
        Ok((target, there))
    }

    /// Moves the entity or group at `entity` into the layer or group at `into`, the world for
    /// the default layer.
    fn move_to(&mut self, entity: EntityIndex, into: EntityIndex) -> Result<(), MapEditError> {
        let (target, _) = self.move_target(entity, into)?;
        let moved = self.entity_mut(entity)?;
        let set = moved.put_in(target);
        set.map_err(|error| self.map_error(error))
    }
}

/// `map.outline`.
pub(super) struct MapOutline;

impl<C: HasMap + 'static> Command<C> for MapOutline {
    const ID: &'static str = MAP_OUTLINE;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "The open map's outline: the default layer and each layer, \
        their groups and linked groups, then their entities by classname and targetname, with \
        brush counts; with filter, only what holds the text and what is around it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = OutlineParams;
    type Output = Vec<OutlineRow>;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: OutlineParams,
    ) -> Result<Outcome<Vec<OutlineRow>, C>, MapEditError> {
        let document = context.map_store().map().ok_or(MapEditError::NoMap)?;
        Ok(Outcome::unchanged(
            document.outline(params.filter.as_deref()),
        ))
    }
}

/// `map.move_to_layer_or_group`.
pub(super) struct MapMoveTo;

impl<C: HasMap + 'static> Command<C> for MapMoveTo {
    const ID: &'static str = MAP_MOVE_TO;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Moves an entity or a group of the open map into a layer or \
        a group, or into the default layer given the world, as TrenchBroom writes it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = MoveToParams;
    type Output = MapEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: MoveToParams,
    ) -> Result<Outcome<MapEdited, C>, MapEditError> {
        let document = context.map_store().map().ok_or(MapEditError::NoMap)?;
        let (_, there) = document.move_target(params.entity, params.into)?;
        if there {
            // Already there: nothing changes, and no undo step is made.
            return Ok(Outcome::unchanged(MapEdited {
                entity: Some(params.entity),
            }));
        }
        let ((), step) = edit_map(context, |document| {
            document.move_to(params.entity, params.into)
        })?;
        Ok(Outcome::undoable(
            MapEdited {
                entity: Some(params.entity),
            },
            step,
        ))
    }
}

#[cfg(test)]
mod tests;
