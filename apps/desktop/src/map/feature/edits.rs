// SPDX-License-Identifier: GPL-3.0-or-later

//! Each edit the map editor asks for, run as its `map.*` command.

use qs_layout::{
    MAP_CAMERA, MAP_GRID, MAP_KEEP_VIEW, MAP_PANES, MAP_SHADING, MapGridParams, MapPanesParams,
    MapShadingParams,
};
use qs_map::TextureLock;
use qs_map_edit::texture_import::{AddWadParams, MAP_ADD_WAD, TEXTURE_IMPORT, TextureImportParams};
use qs_map_edit::{
    AddLayerParams, BspSave, ContainerParams, Copied, CopyParams, EntityIndex, EntityListParams,
    EntityParams, ExtractLinkedParams, FlipParams, GroupParams, LAYER_KEY, LinkParams,
    MAP_ADD_LAYER, MAP_COMPARE, MAP_COPY, MAP_DELETE, MAP_DUPLICATE, MAP_EXTRACT_LINKED, MAP_FIX,
    MAP_FLIP, MAP_GROUP, MAP_HIDE, MAP_ISOLATE, MAP_LINK, MAP_LINK_DUPLICATE, MAP_LOCK,
    MAP_MAKE_BRUSH_ENTITY, MAP_MAKE_STRUCTURAL, MAP_MOVE, MAP_MOVE_TO, MAP_PASTE, MAP_PLACE,
    MAP_PLACE_PREFAB, MAP_REMOVE_KEY, MAP_RESOLVE, MAP_SAVE, MAP_SEARCH, MAP_SELECT, MAP_SEPARATE,
    MAP_SET_FLAG, MAP_SET_KEY, MAP_SET_LAYER, MAP_SHOW_ALL, MAP_TURN, MAP_UNGROUP, MAP_UNLOCK_ALL,
    MakeBrushEntityParams, MakeStructuralParams, MapDifference, MapFixParams, MapFound, MapSaved,
    MoveParams, MoveToParams, PasteParams, PlaceParams, PlacePrefabParams, RemoveKeyParams,
    ResolveParams, SaveParams, SelectParams as MapSelectParams, Selection, SetFlagParams,
    SetKeyParams, SetLayerParams, TurnParams,
};
use qs_units::DVec3;

use super::MapFeature;
use crate::features::Commands;
use crate::map::editor::{
    Arrange, ClipboardAction, DiskNotice, MapAction, MenuAction, ViewSetting,
};
use crate::map::groups::GroupAction;
use crate::shell::ShellError;
use crate::strings::{group_name, layer_name};

impl MapFeature {
    /// Runs what the map editor asked for as `map.*` commands, then reads the selected
    /// entity's keys again.
    pub(crate) fn map_actions(&mut self, commands: &mut Commands<'_>, actions: Vec<MapAction>) {
        if actions.is_empty() {
            return;
        }
        for action in actions {
            let result: Result<serde_json::Value, ShellError> = match action {
                MapAction::Select(entity) => {
                    commands.attempt(MAP_SELECT, &MapSelectParams { entity })
                }
                MapAction::Move(entity, by) => {
                    commands.attempt(MAP_MOVE, &MoveParams { entity, by })
                }
                MapAction::Arrange(arrange) => Self::arrange(commands, arrange),
                MapAction::Menu(menu) => self.menu_action(commands, menu),
                MapAction::AddWad(path) => commands.attempt(MAP_ADD_WAD, &AddWadParams { path }),
                MapAction::Delete(entity) => commands.attempt(MAP_DELETE, &EntityParams { entity }),
                MapAction::Duplicate(entity) => {
                    commands.attempt(MAP_DUPLICATE, &EntityParams { entity })
                }
                MapAction::SetKey(entity, also, key, value) => commands.attempt(
                    MAP_SET_KEY,
                    &SetKeyParams {
                        entity,
                        key,
                        value,
                        also,
                    },
                ),
                MapAction::Place(classname, origin) => self.place(commands, classname, origin),
                MapAction::SetFlag(entity, also, flag, change) => commands.attempt(
                    MAP_SET_FLAG,
                    &SetFlagParams {
                        entity,
                        also,
                        flag,
                        change,
                    },
                ),
                MapAction::Link(entity, key, target) => commands.attempt(
                    MAP_LINK,
                    &LinkParams {
                        entity,
                        key,
                        target,
                    },
                ),
                MapAction::Filter(show) => self
                    .filter_map(commands, show)
                    .map(|()| serde_json::Value::Null),
                MapAction::Group(action) => self.group_action(commands, action),
                MapAction::MoveTo(entity, into) => {
                    commands.attempt(MAP_MOVE_TO, &MoveToParams { entity, into })
                }
                MapAction::View(setting) => Self::view_setting(commands, &setting),
                MapAction::ImportTexture(path, name, dither) => {
                    let imported = commands.attempt(
                        TEXTURE_IMPORT,
                        &TextureImportParams {
                            path,
                            name: Some(name),
                            dither,
                        },
                    );
                    // The browser and the open map read the WAD again, the new texture in it.
                    self.load_map_textures(commands);
                    imported
                }
                MapAction::CheckLeaks => self.check_leaks(commands),
                MapAction::PlayFromHere => self.play_from_here(commands),
                MapAction::ListPrefabs => self.list_prefabs(commands),
                MapAction::PlacePrefab(path, origin) => commands.attempt(
                    MAP_PLACE_PREFAB,
                    &PlacePrefabParams {
                        path,
                        origin,
                        grid: Some(commands.session().context().layout.map_grid.units()),
                    },
                ),
                MapAction::Clipboard(action) => self.clipboard_action(commands, action),
                MapAction::CheckIssues => self.check_map_issues(commands),
                MapAction::Fire(entity) => self.fire_entity(commands, entity),
                MapAction::CheckLogic => self.check_map_logic(commands),
                MapAction::CheckBalance(selection) => self.check_map_balance(commands, selection),
                MapAction::Fix(fix) => {
                    let fixed =
                        commands.attempt::<_, serde_json::Value>(MAP_FIX, &MapFixParams { fix });
                    // The list shows the map as it now is, the issue fixed gone.
                    fixed.and_then(|_| self.check_map_issues(commands))
                }
                MapAction::Profile(action) => self.profile_action(commands, action),
                MapAction::Review(action) => self.review_action(commands, action),
                MapAction::Find(search) => {
                    let found: Result<MapFound, ShellError> = commands.attempt(MAP_SEARCH, &search);
                    found.and_then(|found| {
                        let at = commands.session().context().map_edits();
                        let entity = self.map_editor.select_found(&found);
                        self.map_editor.set_found(found, at);
                        commands.attempt(MAP_SELECT, &MapSelectParams { entity })
                    })
                }
                MapAction::SelectFound(found) => {
                    let entity = self.map_editor.select_found(&found);
                    commands.attempt(MAP_SELECT, &MapSelectParams { entity })
                }
                MapAction::RemoveKey(entity, key) => {
                    commands.attempt(MAP_REMOVE_KEY, &RemoveKeyParams { entity, key })
                }
                MapAction::Save => {
                    let saved: Result<MapSaved, ShellError> =
                        commands.attempt(MAP_SAVE, &SaveParams { bsp: BspSave::Ent });
                    match saved {
                        Ok(saved) => {
                            self.disk_watch.wrote(saved.path);
                            Ok(serde_json::Value::Null)
                        }
                        Err(error) => {
                            // A refusal may be a change the watcher missed: look now, so the
                            // notice offers a way out.
                            self.check_map_on_disk(commands);
                            Err(error)
                        }
                    }
                }
                MapAction::Resolve(keep) => {
                    let resolved: Result<serde_json::Value, ShellError> =
                        commands.attempt(MAP_RESOLVE, &ResolveParams { keep });
                    if resolved.is_ok() {
                        self.map_editor.set_disk(DiskNotice::None);
                    }
                    resolved
                }
                MapAction::Brush(action) => self.brush_action(commands, action),
                MapAction::Compare => {
                    let compared: Result<Vec<MapDifference>, ShellError> =
                        commands.attempt(MAP_COMPARE, &serde_json::json!({}));
                    compared.map(|differences| {
                        let lines = differences
                            .into_iter()
                            .map(|d| format!("{}: {}", d.entity, d.text))
                            .collect();
                        self.map_editor.set_disk(DiskNotice::Compared(lines));
                        serde_json::Value::Null
                    })
                }
            };
            let refused = result.err().map(|error| {
                tracing::warn!(%error, "map edit refused");
                error.to_string()
            });
            self.map_editor.set_refused(refused);
        }
    }

    /// Runs what the view's context menu asked that no other action does (P7-08).
    fn menu_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: MenuAction,
    ) -> Result<serde_json::Value, ShellError> {
        match action {
            MenuAction::MakeBrushEntity(classname, brushes) => commands.attempt(
                MAP_MAKE_BRUSH_ENTITY,
                &MakeBrushEntityParams { classname, brushes },
            ),
            MenuAction::MakeStructural(entity) => {
                commands.attempt(MAP_MAKE_STRUCTURAL, &MakeStructuralParams { entity })
            }
            MenuAction::ExtractLinked(entities) => {
                // The group the first names, its own entity.
                let group = commands
                    .session()
                    .context()
                    .workbench
                    .map()
                    .and_then(|map| {
                        let entities_now = &map.file().entities;
                        let id = entities_now.get(entities.first()?.get())?.group()?;
                        entities_now
                        .iter()
                        .position(|e| {
                            matches!(e.container(), Some((qs_map::RoomKind::Group, g)) if g == id)
                        })
                        .map(EntityIndex::new)
                    });
                let Some(group) = group else {
                    return Ok(serde_json::Value::Null);
                };
                commands.attempt(MAP_EXTRACT_LINKED, &ExtractLinkedParams { group, entities })
            }
            MenuAction::SelectAll(entities) => {
                let mut entities = entities.into_iter();
                let entity = entities.next();
                self.map_editor.select_also(entities.collect());
                commands.attempt(MAP_SELECT, &MapSelectParams { entity })
            }
        }
    }

    /// Places an entity of `classname` at `origin`, naming the current layer, as TrenchBroom
    /// puts a new entity there (P7-08).
    fn place(
        &self,
        commands: &mut Commands<'_>,
        classname: String,
        origin: DVec3,
    ) -> Result<serde_json::Value, ShellError> {
        let keys = self
            .map_editor
            .current_layer()
            .map(|(_, id)| (LAYER_KEY.to_owned(), id.text()))
            .into_iter()
            .collect();
        commands.attempt(
            MAP_PLACE,
            &PlaceParams {
                classname,
                origin,
                keys,
            },
        )
    }

    /// Flips or turns the selection (P7-08).
    pub(super) fn arrange(
        commands: &mut Commands<'_>,
        arrange: Arrange,
    ) -> Result<serde_json::Value, ShellError> {
        match arrange {
            Arrange::Flip(entities, brushes, axis) => commands.attempt(
                MAP_FLIP,
                &FlipParams {
                    selection: Selection { entities, brushes },
                    axis,
                    lock: TextureLock::default(),
                },
            ),
            Arrange::Turn(entities, brushes, degrees) => commands.attempt(
                MAP_TURN,
                &TurnParams {
                    selection: Selection { entities, brushes },
                    degrees,
                    lock: TextureLock::default(),
                },
            ),
        }
    }

    /// Copies the selection as map text for the window to put on the clipboard, or pastes map
    /// text on the layout's grid (P7-08).
    fn clipboard_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: ClipboardAction,
    ) -> Result<serde_json::Value, ShellError> {
        match action {
            ClipboardAction::Copy(brushes, entities) => {
                let copied: Copied =
                    commands.attempt(MAP_COPY, &CopyParams { brushes, entities })?;
                self.copied = Some(copied.text);
                Ok(serde_json::Value::Null)
            }
            ClipboardAction::Paste(text, at) => {
                let grid = Some(commands.session().context().layout.map_grid.units());
                commands.attempt(MAP_PASTE, &PasteParams { text, at, grid })
            }
        }
    }

    /// Takes the map text the last copy wrote, for the window's clipboard.
    pub(crate) const fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    /// Runs a change of how the map view looks, a `view.*` command of the layout.
    fn view_setting(
        commands: &mut Commands<'_>,
        setting: &ViewSetting,
    ) -> Result<serde_json::Value, ShellError> {
        match setting {
            ViewSetting::Panes(panes) => {
                commands.attempt(MAP_PANES, &MapPanesParams { panes: *panes })
            }
            ViewSetting::Shading(shading) => {
                commands.attempt(MAP_SHADING, &MapShadingParams { shading: *shading })
            }
            ViewSetting::Grid(size) => commands.attempt(MAP_GRID, &MapGridParams { size: *size }),
            ViewSetting::Camera(params) => commands.attempt(MAP_CAMERA, params),
            ViewSetting::KeepView(params) => commands.attempt(MAP_KEEP_VIEW, params),
        }
    }

    /// Runs a hide, isolate, lock or layer change from the map editor as its `map.*` command
    /// (P5-14).
    pub(crate) fn group_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: GroupAction,
    ) -> Result<serde_json::Value, ShellError> {
        match action {
            GroupAction::Hide(entities) => {
                commands.attempt(MAP_HIDE, &EntityListParams { entities })
            }
            GroupAction::Isolate(entities) => {
                commands.attempt(MAP_ISOLATE, &EntityListParams { entities })
            }
            GroupAction::Lock(entities) => {
                commands.attempt(MAP_LOCK, &EntityListParams { entities })
            }
            GroupAction::ShowAll => commands.attempt(MAP_SHOW_ALL, &serde_json::json!({})),
            GroupAction::UnlockAll => commands.attempt(MAP_UNLOCK_ALL, &serde_json::json!({})),
            GroupAction::SetLayer(layer, setting, switch) => commands.attempt(
                MAP_SET_LAYER,
                &SetLayerParams {
                    layer,
                    setting,
                    switch,
                },
            ),
            GroupAction::Group(entities, brushes) => {
                let groups = commands
                    .session()
                    .context()
                    .workbench
                    .map()
                    .map_or(0, |map| {
                        let entities = &map.file().entities;
                        let group = |e: &&qs_map::Entity| {
                            matches!(e.container(), Some((qs_map::RoomKind::Group, _)))
                        };
                        entities.iter().filter(group).count()
                    });
                let name = group_name(groups.saturating_add(1));
                commands.attempt(
                    MAP_GROUP,
                    &GroupParams {
                        name,
                        entities,
                        brushes,
                    },
                )
            }
            GroupAction::Ungroup(group) => {
                commands.attempt(MAP_UNGROUP, &ContainerParams { group })
            }
            GroupAction::LinkDuplicate(group) => {
                commands.attempt(MAP_LINK_DUPLICATE, &ContainerParams { group })
            }
            GroupAction::Separate(group) => {
                commands.attempt(MAP_SEPARATE, &ContainerParams { group })
            }
            GroupAction::AddLayer => {
                let count = self.map_editor.layer_count();
                commands.attempt(
                    MAP_ADD_LAYER,
                    &AddLayerParams {
                        name: layer_name(count.saturating_add(1)),
                    },
                )
            }
        }
    }
}
