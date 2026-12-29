// SPDX-License-Identifier: GPL-3.0-or-later

//! Which entities the map view shows: the filter by skill and kind of game (P5-13), and what the
//! document hides.

use std::collections::BTreeSet;

use qs_map_edit::{EntityIndex, MapDocument, MapRevision};
use qs_sim::Skill;
use qs_workbench::{GameMode, GameOptions};

use crate::map::scene::LinkView;
use crate::strings::Text;

use super::MapEditor;

/// The entities the map view shows: every one, or those the game spawns at a skill or in a
/// kind of game (P5-13, `map.entities_removed_by_skill`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowFilter {
    /// Every entity.
    #[default]
    Every,
    /// Single player on easy.
    Easy,
    /// Single player on normal.
    Normal,
    /// Single player on hard.
    Hard,
    /// Single player on nightmare.
    Nightmare,
    /// Coop on normal.
    Coop,
    /// Deathmatch.
    Deathmatch,
}

impl ShowFilter {
    /// Every choice, in the order offered.
    pub(super) const ALL: [Self; 7] = [
        Self::Every,
        Self::Easy,
        Self::Normal,
        Self::Hard,
        Self::Nightmare,
        Self::Coop,
        Self::Deathmatch,
    ];

    /// The skill and kind of game it spawns the map at, none for every entity.
    #[must_use]
    pub const fn game(self) -> Option<(Skill, GameMode)> {
        match self {
            Self::Every => None,
            Self::Easy => Some((Skill::Easy, GameMode::Single)),
            Self::Normal => Some((Skill::Normal, GameMode::Single)),
            Self::Hard => Some((Skill::Hard, GameMode::Single)),
            Self::Nightmare => Some((Skill::Nightmare, GameMode::Single)),
            Self::Coop => Some((Skill::Normal, GameMode::Coop)),
            Self::Deathmatch => Some((Skill::Normal, GameMode::Deathmatch)),
        }
    }

    /// Its name in the menu.
    pub(super) const fn text(self) -> Text {
        match self {
            Self::Every => Text::MapShowEvery,
            Self::Easy => Text::MapSkillEasy,
            Self::Normal => Text::MapSkillNormal,
            Self::Hard => Text::MapSkillHard,
            Self::Nightmare => Text::MapSkillNightmare,
            Self::Coop => Text::MapCoop,
            Self::Deathmatch => Text::MapDeathmatch,
        }
    }
}

/// Which entities and previews the view draws.
#[derive(Debug, Default)]
pub(super) struct Shown {
    /// The filter chosen in the toolbar.
    pub(super) filter: ShowFilter,
    /// The entities the filter hides, and the map's edits they were found at.
    filtered: BTreeSet<EntityIndex>,
    filtered_at: Option<MapRevision>,
    /// The entities the document hides, by `map.hide`, `map.isolate` or a hidden layer
    /// (P5-14), and the revision they were read at.
    kept_out: BTreeSet<EntityIndex>,
    kept_out_at: Option<MapRevision>,
    /// Which links it draws.
    pub(super) links: LinkView,
    /// Which lights' previews it draws (P7-09, LIGHT-7.4).
    pub(super) lights: LinkView,
}

impl Shown {
    /// The entities of `document` not drawn: those the filter hides and those the document
    /// does.
    pub(super) fn hidden(&mut self, document: &MapDocument) -> BTreeSet<EntityIndex> {
        if self.kept_out_at != Some(document.revision()) {
            self.kept_out = document.hidden_entities();
            self.kept_out_at = Some(document.revision());
        }
        self.filtered.union(&self.kept_out).copied().collect()
    }
}

impl MapEditor {
    /// The filter to find the hidden entities with again, when the map was edited since they
    /// were found at `edits`.
    #[must_use]
    pub fn filter_stale(&self, edits: MapRevision) -> Option<ShowFilter> {
        (self.shown.filter != ShowFilter::Every && self.shown.filtered_at != Some(edits))
            .then_some(self.shown.filter)
    }

    /// Takes the filter chosen and the entities it hides, found at the map's edits `edits`;
    /// every entity shown when it could not be found.
    pub fn set_hidden(
        &mut self,
        show: ShowFilter,
        hidden: Option<Vec<EntityIndex>>,
        edits: MapRevision,
    ) {
        match hidden {
            Some(hidden) => {
                self.shown.filter = show;
                self.shown.filtered = hidden.into_iter().collect();
            }
            None => {
                self.shown.filter = ShowFilter::Every;
                self.shown.filtered.clear();
            }
        }
        self.shown.filtered_at = Some(edits);
    }

    /// The skill and the kind of game the view shows, normal single player when it shows
    /// every entity: what an entity is fired at (L-76).
    #[must_use]
    pub fn shown_game(&self) -> (Skill, GameMode) {
        self.shown.filter.game().unwrap_or_default()
    }

    /// The game Play and Play from here start (L-245): `chosen`, the game `preview.set_game`
    /// chose, at the skill the view's filter shows; none, the chosen game as it is, when the
    /// filter shows every entity.
    #[must_use]
    pub fn played_game(&self, chosen: GameOptions) -> Option<GameOptions> {
        self.shown.filter.game().map(|(skill, _)| GameOptions {
            skill: Some(skill),
            ..chosen
        })
    }
}
