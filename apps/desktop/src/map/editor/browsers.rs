// SPDX-License-Identifier: GPL-3.0-or-later

//! The tabs below the map view: textures, entities, prefabs, issues, logic and balance.

use eframe::egui::Ui;
use qs_map_edit::textures::TextureSources;
use qs_map_edit::{EntityIndex, MapDocument, MapFound, MapIssue, MapRevision, Prefab};
use qs_workbench::map::balance::MapBalance;
use qs_workbench::map::logic::{LogicIssues, MapFired};

use crate::help::Topic;
use crate::map::balance::BalancePane;
use crate::map::browser::EntityBrowser;
use crate::map::issues::IssueBrowser;
use crate::map::logic::LogicPane;
use crate::map::prefabs::PrefabBrowser;
use crate::map::texture_browser::TextureBrowser;
use crate::map::tools::BrushAction;
use crate::strings::Text;
use crate::theme::Theme;

use super::MapEditor;
use super::actions::MapAction;
use super::camera::Framing;

/// The browsers of the tab below the map view, as the mockup has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BottomTab {
    /// The texture browser (P6-10).
    #[default]
    Textures,
    /// The entity browser (P5-13).
    Entities,
    /// The prefab browser (P6-23).
    Prefabs,
    /// The issue browser and search (P6-19).
    Issues,
    /// Firing entities and the issues only running shows (L-76).
    Logic,
    /// The map's balance sheets on each skill (L-78).
    Balance,
}

impl BottomTab {
    /// Every tab with its name, in the order shown.
    const ALL: [(Self, Text); 6] = [
        (Self::Textures, Text::MapTextures),
        (Self::Entities, Text::Entities),
        (Self::Prefabs, Text::MapPrefabs),
        (Self::Issues, Text::MapIssues),
        (Self::Logic, Text::MapLogic),
        (Self::Balance, Text::MapBalance),
    ];

    /// The help its button opens.
    const fn topic(self) -> Topic {
        match self {
            Self::Textures => Topic::MapTextures,
            Self::Entities => Topic::MapEntities,
            Self::Prefabs => Topic::MapPrefabs,
            Self::Issues => Topic::MapIssues,
            Self::Logic => Topic::MapLogic,
            Self::Balance => Topic::MapBalance,
        }
    }
}

/// The browsers below the view, and which one is shown.
#[derive(Debug, Default)]
pub(super) struct Browsers {
    pub(super) tab: BottomTab,
    /// The texture browser (P6-10).
    pub(super) textures: TextureBrowser,
    /// The entity browser (P5-13).
    entities: EntityBrowser,
    /// The prefab browser (P6-23).
    prefabs: PrefabBrowser,
    /// The issue browser and search (P6-19).
    pub(super) issues: IssueBrowser,
    /// The Logic tab: the last trace and the logic issues (L-76).
    pub(super) logic: LogicPane,
    /// The Balance tab (L-78).
    pub(super) balance: BalancePane,
}

impl Browsers {
    /// Drops what was found of the map before its edits `at`.
    fn follow(&mut self, at: MapRevision) {
        self.issues.follow(at);
        self.logic.follow(at);
        self.balance.follow(at);
    }

    /// Forgets what was found of the last map.
    pub(super) fn clear(&mut self) {
        self.issues.clear();
        self.logic.clear();
        self.balance.clear();
    }
}

impl MapEditor {
    /// The tabs below the view and the browser chosen; what it asked for.
    pub(super) fn browsers_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        document: &MapDocument,
    ) -> Vec<MapAction> {
        let mut actions = Vec::new();
        self.browsers.follow(document.edits());
        // The one entity selected, which the Logic tab's Fire fires.
        let one_selected = document.selected().filter(|_| self.also.is_empty());
        // Wrapped, so a tab's controls that do not fit go to a second line rather than make
        // the browser wider than the view above it.
        ui.horizontal_wrapped(|ui| {
            for (tab, text) in BottomTab::ALL {
                ui.selectable_value(&mut self.browsers.tab, tab, text.get());
            }
            self.browsers.tab.topic().button(ui, theme);
            ui.separator();
            match self.browsers.tab {
                BottomTab::Textures => self.browsers.textures.header(ui, theme, document),
                BottomTab::Entities => {
                    self.browsers
                        .entities
                        .header(ui, theme, &self.classes.names)
                }
                BottomTab::Prefabs => actions.extend(self.browsers.prefabs.header(ui, theme)),
                BottomTab::Issues => actions.extend(self.browsers.issues.header(ui, theme)),
                BottomTab::Logic => {
                    actions.extend(self.browsers.logic.header(ui, theme, one_selected))
                }
                BottomTab::Balance => {
                    let selection = document
                        .selected()
                        .into_iter()
                        .chain(self.also.iter().copied())
                        .collect();
                    actions.extend(self.browsers.balance.header(ui, selection));
                }
            }
        });
        ui.separator();
        match self.browsers.tab {
            BottomTab::Textures => {
                self.browsers.textures.body(ui, theme);
                if let Some(path) = self.browsers.textures.take_dropped_wad() {
                    actions.push(MapAction::AddWad(path));
                }
                if let Some((from, to)) = self.browsers.textures.take_replace() {
                    actions.push(MapAction::Brush(BrushAction::ReplaceTexture(
                        from,
                        to,
                        self.tools.chosen().to_vec(),
                    )));
                }
            }
            BottomTab::Entities => self.browsers.entities.body(
                ui,
                theme,
                &self.classes.names,
                &self.classes.looks,
                &self.classes.models,
            ),
            BottomTab::Prefabs => self.browsers.prefabs.body(ui, theme),
            BottomTab::Issues => {
                actions.extend(self.browsers.issues.body(ui, theme));
                // A place an issue is about, such as a trap, is framed in the view.
                if let Some(point) = self.browsers.issues.take_look() {
                    self.cameras.frame = Some(Framing::Place(point));
                }
            }
            BottomTab::Logic => actions.extend(self.browsers.logic.body(ui, theme)),
            BottomTab::Balance => actions.extend(self.browsers.balance.body(ui, theme)),
        }
        actions
    }

    /// Takes the prefabs `map.prefabs` listed (P6-23).
    pub fn set_prefabs(&mut self, prefabs: Vec<Prefab>) {
        self.browsers.prefabs.set_prefabs(prefabs);
    }

    /// Takes the open map's texture sources, read again when the map opens or a WAD changes.
    pub fn set_texture_sources(&mut self, sources: TextureSources) {
        self.browsers.textures.set_sources(sources);
    }

    /// Whether the texture sources were made for other WADs or another chosen game than
    /// `document` and `chosen` now give.
    pub fn textures_stale(&self, document: &MapDocument, chosen: Option<&std::path::Path>) -> bool {
        self.browsers.textures.is_stale(document, chosen)
    }

    /// The WAD files the texture browser reads, to watch for another program's writes.
    pub fn texture_watched(&self) -> Vec<std::path::PathBuf> {
        self.browsers.textures.watched()
    }

    /// The texture browser, for tests.
    #[cfg(test)]
    pub(crate) const fn texture_browser(&self) -> &TextureBrowser {
        &self.browsers.textures
    }

    /// Takes the trace of `entity` fired in the map at `at`, and shows the Logic tab (L-76).
    pub fn set_fired(&mut self, entity: EntityIndex, trace: MapFired, at: MapRevision) {
        self.browsers.logic.set_fired(entity, trace, at);
        self.browsers.tab = BottomTab::Logic;
    }

    /// Takes the issues `map.logic_issues` found in the map at `at`, and shows the Logic tab
    /// (L-76).
    pub fn set_logic_issues(&mut self, found: LogicIssues, at: MapRevision) {
        self.browsers.logic.set_issues(found, at);
        self.browsers.tab = BottomTab::Logic;
    }

    /// Takes the sheets `map.balance` made of the map at `at`, and shows the Balance tab
    /// (L-78).
    pub fn set_balance(&mut self, found: MapBalance, at: MapRevision) {
        self.browsers.balance.set(found, at);
        self.browsers.tab = BottomTab::Balance;
    }

    /// Takes the issues `map.issues` found in the map at `at` (P6-19).
    pub fn set_issues(&mut self, issues: Vec<MapIssue>, at: MapRevision) {
        self.browsers.issues.set_issues(issues, at);
    }

    /// Takes what `map.search` found in the map at `at` (P6-19).
    pub fn set_found(&mut self, found: MapFound, at: MapRevision) {
        self.browsers.issues.set_found(found, at);
    }

    /// The texture chosen in the browser, which new brushes take (P7-08).
    pub(crate) fn current_texture(&self) -> Option<String> {
        self.browsers.textures.selected().map(str::to_owned)
    }
}
