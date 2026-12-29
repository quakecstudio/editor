// SPDX-License-Identifier: GPL-3.0-or-later

//! The key editor of the Properties panel: the selected entity's keys, its spawnflags and a new
//! key.

use std::collections::{BTreeMap, HashMap};

use eframe::egui::{self, RichText, Ui};
use qs_map_edit::{EntityIndex, EntityKeys, FileOrigin, GameFile, GameFileKind, MapRevision};

use crate::icons::{Icon, Toggled};
use crate::map::fields::{Field, Searched, Typed, spawnflags};
use crate::map::scene::{CLASSNAME, SPAWNFLAGS, Scene};
use crate::strings::{self, Text, also_selected};
use crate::suggest::{Offer, Offers, Suggest};
use crate::theme::{Theme, Token};

use super::MapEditor;
use super::actions::MapAction;
use super::classes::Classes;
use super::linking::Linking;

/// The key editor's columns: the key, its value and its buttons.
const KEY_COLUMNS: usize = 3;

/// The width of the new key's and new value's fields, in points.
const NEW_PAIR_WIDTH: f32 = 90.0;

/// The key editor of the selected entity.
#[derive(Debug, Default)]
pub(super) struct KeyEditor {
    /// The selected entity's keys, as `map.read_entity` gave them.
    selected: Option<(EntityIndex, EntityKeys)>,
    /// The document revision the keys were read at.
    read_at: Option<MapRevision>,
    /// The values being typed, by key.
    typing: HashMap<String, String>,
    /// The new key and value being typed.
    adding: (String, String),
    /// The project's and the game's files of each kind, which a key naming one offers, each
    /// with where it is (MAP-8.11).
    files: BTreeMap<GameFileKind, Vec<Offer>>,
    /// Which folders the files were searched in.
    searched: Searched,
}

/// The selected entity's keys while its part of the panel is drawn.
struct Selected<'a> {
    entity: EntityIndex,
    keys: &'a EntityKeys,
    /// The entities selected besides it, which an edit also sets.
    also: &'a [EntityIndex],
    /// The map's targetnames, each with the classes that have it.
    targets: Vec<Offer>,
}

impl KeyEditor {
    /// The entity whose keys are shown.
    pub(super) fn entity(&self) -> Option<EntityIndex> {
        self.selected.as_ref().map(|(entity, _)| *entity)
    }

    /// The keys shown.
    pub(super) fn keys(&self) -> Option<&EntityKeys> {
        self.selected.as_ref().map(|(_, keys)| keys)
    }

    /// The group whose own entity's keys are shown (MAP-9.1).
    pub(super) fn group(&self) -> Option<EntityIndex> {
        let (entity, keys) = self.selected.as_ref()?;
        keys.is_group().then_some(*entity)
    }

    /// The class of the selected entity, a field for each of its keys, its spawnflags and a new
    /// key; what they asked for. `also` are the entities selected besides it.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        also: &[EntityIndex],
        (classes, scene, linking): (&Classes, &Scene, &mut Linking),
    ) -> Vec<MapAction> {
        let Some((entity, keys)) = &self.selected else {
            ui.label(
                RichText::new(Text::MapNoSelection.get()).color(theme.color(Token::TextMuted)),
            );
            return Vec::new();
        };
        let selected = Selected {
            entity: *entity,
            keys,
            also,
            // UI-24: a value from a known set is offered with what it names as it is typed.
            targets: keys
                .targetnames
                .iter()
                .map(|named| Offer {
                    name: named.name.clone(),
                    detail: named.classnames.join(", "),
                })
                .collect(),
        };
        let files = (&self.files, self.searched);
        let mut actions: Vec<MapAction> = selected.heading(ui, theme).into_iter().collect();
        egui::Grid::new(ui.scope_id().with(selected.entity))
            .num_columns(KEY_COLUMNS)
            .striped(true)
            .show(ui, |ui| {
                for (key, value) in &keys.pairs {
                    ui.label(RichText::new(key).color(theme.color(Token::TextMuted)));
                    let typed = self
                        .typing
                        .entry(key.clone())
                        .or_insert_with(|| value.clone());
                    actions.extend(selected.value_ui(
                        ui,
                        theme,
                        (key, value, typed),
                        (classes, scene, files),
                        linking,
                    ));
                    if Icon::Delete.tool(ui, Text::MapRemoveKey).clicked() {
                        actions.push(MapAction::RemoveKey(selected.entity, key.clone()));
                    }
                    ui.end_row();
                }
            });
        actions.extend(selected.flags_ui(ui));
        actions.extend(selected.new_key_ui(ui, theme, &mut self.adding, &linking.targeting));
        actions
    }
}

impl Selected<'_> {
    /// The entity's class, with a button to fire it when it alone is selected (L-76), and how
    /// many entities are selected besides it.
    fn heading(&self, ui: &mut Ui, theme: &Theme) -> Option<MapAction> {
        let mut fire = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.keys.classname.clone().unwrap_or_default()).strong());
            if self.also.is_empty()
                && Icon::Trigger
                    .tool(ui, Text::MapFire)
                    .on_hover_text(Text::MapFireHint.get())
                    .clicked()
            {
                fire = Some(MapAction::Fire(self.entity));
            }
        });
        if !self.also.is_empty() {
            let count = also_selected(self.also.len());
            ui.label(RichText::new(count).color(theme.color(Token::TextMuted)));
        }
        fire
    }

    /// The field of `key`, chosen by what the QuakeC says of it, with the eyedropper beside one
    /// that names an entity to fire; the value set.
    fn value_ui(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        (key, value, typed): (&String, &String, &mut String),
        (classes, scene, (files, searched)): (&Classes, &Scene, Files<'_>),
        linking: &mut Linking,
    ) -> Option<MapAction> {
        let info = self.keys.keys.iter().find(|k| k.name == *key);
        let numbered: Vec<Offer> = info
            .into_iter()
            .flat_map(|k| &k.choices)
            .map(|choice| Offer {
                name: choice.value.clone(),
                detail: choice.name.clone(),
            })
            .collect();
        let field = if linking.targeting.contains(key) {
            Field::Target(&self.targets)
        } else if key == CLASSNAME {
            Field::Class(&classes.offers)
        } else if !numbered.is_empty() {
            Field::Numbered(&numbered)
        } else if let Some(kind) = info.and_then(|k| k.file) {
            let files = files.get(&kind).map_or_default(Vec::as_slice);
            Field::File(files, searched)
        } else {
            let ty = info.map(|k| k.ty.as_str());
            Field::Typed(Typed::of(key, ty, scene.values.get(key)))
        };
        let mut action = None;
        ui.horizontal(|ui| {
            if let Some(set) = field.ui(ui, theme, key, typed, value) {
                action = Some(MapAction::SetKey(
                    self.entity,
                    self.also.to_vec(),
                    key.clone(),
                    set,
                ));
            }
            if matches!(field, Field::Target(_)) {
                let picking = linking.picking.as_ref() == Some(key);
                let state = if picking { Toggled::On } else { Toggled::Off };
                if Icon::Pick
                    .toggle(ui, state, Text::MapPick, Text::MapPickHint)
                    .clicked()
                {
                    linking.picking = (!picking).then(|| key.clone());
                }
            }
        });
        action
    }

    /// The class's spawnflags as checkboxes; the one changed.
    fn flags_ui(&self, ui: &mut Ui) -> Option<MapAction> {
        if self.keys.spawnflags.is_empty() {
            return None;
        }
        let value = self
            .keys
            .pairs
            .iter()
            .rev()
            .find(|(k, _)| k == SPAWNFLAGS)
            .map_or_default(|(_, v)| v.as_str());
        let (flag, change) = spawnflags(ui, &self.keys.spawnflags, value)?;
        Some(MapAction::SetFlag(
            self.entity,
            self.also.to_vec(),
            flag,
            change,
        ))
    }

    /// A new pair: the key offers those its class reads and the entity does not set, each with
    /// its type, default and comment, and takes any other; the value of a targeting key offers
    /// the map's targetnames.
    fn new_key_ui(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        adding: &mut (String, String),
        targeting: &[String],
    ) -> Option<MapAction> {
        let known = &self.keys.keys;
        let unset: Vec<Offer> = known
            .iter()
            .filter(|key| !self.keys.pairs.iter().any(|(k, _)| *k == key.name))
            .map(|key| Offer {
                name: key.name.clone(),
                detail: strings::key_detail(
                    &key.ty,
                    key.default.as_deref(),
                    key.comment.as_deref(),
                ),
            })
            .collect();
        let mut action = None;
        ui.horizontal(|ui| {
            let field = Suggest {
                name: Text::MapKey.get(),
                offers: Offers::Given(&unset),
                width: NEW_PAIR_WIDTH,
            };
            let picked = field.show(ui, theme, &mut adding.0);
            let default = picked
                .and_then(|name| known.iter().find(|key| key.name == name))
                .and_then(|key| key.default.clone());
            if let Some(default) = default
                && adding.1.is_empty()
            {
                adding.1 = default;
            }
            if targeting.contains(&adding.0) {
                let field = Suggest {
                    name: Text::MapValue.get(),
                    offers: Offers::Given(&self.targets),
                    width: NEW_PAIR_WIDTH,
                };
                field.show(ui, theme, &mut adding.1);
            } else {
                let value = ui.add(
                    egui::TextEdit::singleline(&mut adding.1)
                        .hint_text(Text::MapValue.get())
                        .desired_width(NEW_PAIR_WIDTH),
                );
                value.accessible_name(Text::MapValue.get());
            }
            let ready = !adding.0.trim().is_empty();
            let add = ui
                .add_enabled_ui(ready, |ui| Icon::Add.tool(ui, Text::MapAddKey))
                .inner;
            if add.clicked() {
                let (key, value) = core::mem::take(adding);
                action = Some(MapAction::SetKey(
                    self.entity,
                    self.also.to_vec(),
                    key.trim().to_owned(),
                    value,
                ));
            }
        });
        action
    }
}

/// The files a key may name, by their kind, and which folders were searched for them.
type Files<'a> = (&'a BTreeMap<GameFileKind, Vec<Offer>>, Searched);

impl MapEditor {
    /// Whether the keys were read before the map's revision `revision`.
    #[must_use]
    pub fn keys_stale(&self, revision: MapRevision) -> bool {
        self.key_editor.read_at != Some(revision)
    }

    /// Takes the selected entity's keys, or none, read at the map's revision `revision`.
    pub fn set_keys(
        &mut self,
        keys: Option<(EntityIndex, EntityKeys)>,
        revision: Option<MapRevision>,
    ) {
        self.key_editor.read_at = revision;
        if self.key_editor.selected.as_ref().map(|k| k.0) != keys.as_ref().map(|k| k.0) {
            self.key_editor.adding = (String::new(), String::new());
        }
        self.key_editor.typing.clear();
        self.key_editor.selected = keys;
    }

    /// Takes the project's and the game's files a key naming one offers (MAP-8.11), and
    /// which folders were searched for them.
    pub(crate) fn set_files(&mut self, files: Vec<GameFile>, searched: Searched) {
        let mut by_kind: BTreeMap<GameFileKind, Vec<Offer>> = BTreeMap::new();
        for file in files {
            by_kind.entry(file.kind).or_default().push(Offer {
                name: file.name,
                detail: match file.origin {
                    FileOrigin::Project => Text::MapFileInProject,
                    FileOrigin::Game => Text::MapFileInGame,
                }
                .get()
                .to_owned(),
            });
        }
        self.key_editor.files = by_kind;
        self.key_editor.searched = searched;
    }
}
