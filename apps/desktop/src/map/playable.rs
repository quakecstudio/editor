// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether the open map can be finished, in the map view (L-77, MAP-36): what `map.playability`
//! found after the last compile, kept until the map changes, said in the Properties panel under
//! the leak check, and each point that the player found no way out from drawn as a dot in every pane.

use eframe::egui::{Painter, RichText, Ui};
use qs_map_edit::MapRevision;
use qs_workbench::map::playable::{ExitReach, Playability};

use crate::map::panes::Projection;
use crate::strings::{Text, not_played, stop_count, trap_count, unreached_count};
use crate::theme::{Theme, Token};

/// The radius of the dot of a trap, in points.
const TRAP_DOT: f32 = 4.0;

/// What became of the last check that the map can be finished.
#[derive(Debug)]
enum Checked {
    /// A player played the map, and came to this.
    Played(Playability),
    /// The map was not played, and why.
    NotPlayed(String),
}

/// What `map.playability` last found, and the map's edits it was found at.
#[derive(Debug, Default)]
pub(crate) struct PlayView {
    found: Option<(Checked, MapRevision)>,
}

impl PlayView {
    /// Takes what `map.playability` found in the map at `at`.
    pub(crate) fn set(&mut self, found: Playability, at: MapRevision) {
        self.found = Some((Checked::Played(found), at));
    }

    /// The map at `at` could not be played, for the reason `why` (ADR-0036).
    pub(crate) fn set_not_played(&mut self, why: String, at: MapRevision) {
        self.found = Some((Checked::NotPlayed(why), at));
    }

    /// Forgets what was found when the map is no longer at the edits it was found at.
    pub(crate) fn follow(&mut self, edits: MapRevision) {
        if self.found.as_ref().is_some_and(|(_, at)| *at != edits) {
            self.found = None;
        }
    }

    /// What was found, when the map was played.
    pub(crate) fn found(&self) -> Option<&Playability> {
        match &self.found {
            Some((Checked::Played(found), _)) => Some(found),
            Some((Checked::NotPlayed(_), _)) | None => None,
        }
    }

    /// What was found, in the Properties panel: whether the exit is reached, and how many
    /// traps and unreached things there are.
    pub(crate) fn properties(&self, ui: &mut Ui, theme: &Theme) {
        if let Some((Checked::NotPlayed(why), _)) = &self.found {
            let warn = theme.color(Token::StatusWarn);
            ui.label(RichText::new(not_played(why)).color(warn));
            ui.separator();
        }
        let Some(found) = self.found() else {
            return;
        };
        let (exit, token) = match found.exit {
            ExitReach::Reached => (Text::MapExitReached, Token::StatusOk),
            ExitReach::NotReached => (Text::MapExitNotReached, Token::StatusError),
            ExitReach::OutOfTime => (Text::MapExitOutOfTime, Token::StatusWarn),
            ExitReach::NoExit => (Text::MapNoExit, Token::StatusWarn),
        };
        ui.label(RichText::new(exit.get()).color(theme.color(token)));
        let error = theme.color(Token::StatusError);
        if !found.traps.is_empty() {
            ui.label(RichText::new(trap_count(found.traps.len())).color(error));
        }
        if !found.stops.is_empty() {
            ui.label(RichText::new(stop_count(found.stops.len())).color(error));
        }
        if !found.unreached.is_empty() {
            let warn = theme.color(Token::StatusWarn);
            ui.label(RichText::new(unreached_count(found.unreached.len())).color(warn));
        }
        ui.separator();
    }

    /// Draws a dot through `projection` at each point that the player found no way out from, or where the
    /// game stops.
    pub(crate) fn draw(&self, painter: &Painter, projection: &Projection, theme: &Theme) {
        let Some(found) = self.found() else {
            return;
        };
        let stops = found.stops.iter().map(|stop| stop.at);
        let points = found.traps.iter().copied().chain(stops);
        for at in points.filter_map(|point| projection.point(point)) {
            painter.circle_filled(at, TRAP_DOT, theme.color(Token::StatusError));
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use egui_kittest::kittest::Queryable;
    use qs_units::Vec3;
    use qs_workbench::map::playable::{ExitReach, Playability, SeenLevel, Stop};

    use super::{MapRevision, PlayView};
    use crate::strings::{Text, stop_count, trap_count};
    use crate::theme::{Mode, Theme};

    /// Whether the panel of a map played with the end `exit`, `traps` and `stops` says `text`.
    fn says(exit: ExitReach, traps: usize, stops: usize, text: &str) -> bool {
        let mut view = PlayView::default();
        let stop = Stop {
            at: Vec3::ZERO,
            message: "no target".to_owned(),
        };
        let found = Playability {
            exit,
            exits: Vec::new(),
            seen: SeenLevel::All,
            unreached: Vec::new(),
            traps: vec![Vec3::ZERO; traps],
            stops: vec![stop; stops],
            seconds: 1.0,
        };
        view.set(found, MapRevision::default());
        let theme = Theme::load(Mode::Dark).unwrap();
        let harness = theme.harness().build_ui(|ui| view.properties(ui, &theme));
        harness.query_by_label(text).is_some()
    }

    // No spec statement: L-77, the panel says how the player that played the map ended, and in how many
    // places it was trapped or the game stops
    #[test]
    fn the_panel_says_what_the_player_came_to() {
        for (exit, text) in [
            (ExitReach::Reached, Text::MapExitReached),
            (ExitReach::NotReached, Text::MapExitNotReached),
            (ExitReach::OutOfTime, Text::MapExitOutOfTime),
            (ExitReach::NoExit, Text::MapNoExit),
        ] {
            assert!(says(exit, 0, 0, text.get()), "{exit:?}");
        }
        assert!(says(ExitReach::Reached, 2, 0, &trap_count(2)));
        assert!(!says(ExitReach::Reached, 0, 0, &trap_count(0)));
        assert!(says(ExitReach::Reached, 0, 2, &stop_count(2)));
        assert!(!says(ExitReach::Reached, 0, 0, &stop_count(0)));
    }
}
