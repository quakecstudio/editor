// SPDX-License-Identifier: GPL-3.0-or-later

//! Play and the play loop's other controls: what Play plays now, why it cannot, and what the
//! toolbar says of it.

use qs_commands::Precondition;
use qs_workbench::map::play_from_here::{MAP_PLAY_FROM_HERE, PlayFromHereParams};
use qs_workbench::{PLAY, PlayParams, PlayState};

use super::Shell;
use super::area::CentreTab;
use super::error::ShellError;
use crate::features::Commands;
use crate::strings::Text;

/// What Play last played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Played {
    /// The project, on the game's own first map.
    Project,
    /// The map open in the Map tab.
    Map,
}

impl Shell {
    /// Runs the command `id` a key or a menu item chose, with no parameters. Play is run as
    /// the toolbar's button runs it, so it shows why it failed and opens the guide to the
    /// game's files when they are what it lacked (P3-21). Another whose precondition is not
    /// met is not run: the toolbar says why (UI-25); the others have nowhere to show a failure
    /// but the log.
    pub fn run_chosen(&mut self, id: &str) {
        if id == PLAY {
            self.control(id);
        } else if let Some(reason) = self.unmet_reason(id) {
            self.refuse(id, reason);
        } else if let Err(error) = self
            .session
            .execute(id, serde_json::Value::Object(serde_json::Map::new()))
        {
            tracing::warn!(%error, command = id, "command failed");
        }
    }

    /// Runs the play-loop command `id` from the toolbar, keeping its error for the toolbar to
    /// show until the next command. Play, while the Map tab shows an open map, plays that
    /// map from its own player start (L-52), and again from the Game tab while that shows
    /// the map's game; anywhere else it plays the project.
    pub(super) fn control(&mut self, id: &str) {
        if id == PLAY
            && let Some(reason) = self.unmet_reason(id)
        {
            self.refuse(id, reason);
            // P3-21: Play that lacks the game opens the guide to its files.
            if reason == Text::PlayNeedsGameFiles {
                self.show_game_guide();
            }
            return;
        }
        let map_shown = self.play_command() == MAP_PLAY_FROM_HERE;
        if id == PLAY {
            self.played = if map_shown {
                Played::Map
            } else {
                Played::Project
            };
        }
        // L-245: Play starts at the skill the map view's filter shows.
        let game = self
            .features
            .map
            .map_editor
            .played_game(self.session.context().workbench.game());
        let result = if id == PLAY && map_shown {
            let params = PlayFromHereParams {
                eye: None,
                angles: None,
                region: None,
                start: qs_workbench::GameStart::Running,
                game,
            };
            serde_json::to_value(params)
                .map_err(ShellError::from)
                .and_then(|params| Ok(self.session.execute(MAP_PLAY_FROM_HERE, params)?))
        } else if id == PLAY {
            let params = PlayParams {
                map: None,
                game,
                module: None,
            };
            serde_json::to_value(params)
                .map_err(ShellError::from)
                .and_then(|params| Ok(self.session.execute(id, params)?))
        } else {
            self.session
                .execute(id, serde_json::json!({}))
                .map_err(ShellError::from)
        };
        let failed = result.is_err();
        self.notice = result.err().map(|error| error.reason());
        if failed && id == PLAY {
            self.open_guide_to_missing_files();
        }
    }

    /// Why the command `id` cannot run now, as the toolbar says it (UI-25): Play's own reason
    /// for Play, else its first unmet precondition's. `None` when it can run.
    fn unmet_reason(&mut self, id: &str) -> Option<Text> {
        if id == PLAY {
            self.play_unmet()
        } else {
            self.unmet_precondition(id).map(Text::unmet)
        }
    }

    /// Says on the toolbar why the command `id` was not run, until it can run.
    fn refuse(&mut self, id: &str, reason: Text) {
        self.notice = Some(reason.get().to_owned());
        self.refused = Some((id.to_owned(), reason));
    }

    /// Takes a refused command's reason off the toolbar once the command can run (UI-25),
    /// unless the toolbar has said something else since.
    fn forget_refusal(&mut self) {
        let Some((id, reason)) = self.refused.take() else {
            return;
        };
        if self.notice.as_deref() != Some(reason.get()) {
            return;
        }
        if self.unmet_reason(&id).is_none() {
            self.notice = None;
        } else {
            self.refused = Some((id, reason));
        }
    }

    /// The toolbar's reasons before it is drawn (UI-25): a refusal no longer true is taken off,
    /// and while a stopped game's Play cannot run, why: `None` while it can, or a game runs.
    pub(super) fn toolbar_reasons(&mut self) -> Option<Text> {
        self.forget_refusal();
        // Only a stopped game's Play starts one; Stop and Resume always act.
        let stopped = self.session.context().preview.state() == PlayState::Stopped;
        stopped.then(|| self.play_unmet()).flatten()
    }

    /// The command Play runs now: `map.play_from_here` when the map tab shows the open map, or
    /// the Game tab shows one last played from it, else `preview.play`.
    fn play_command(&self) -> &'static str {
        // The Game tab shows what was last played: Play there plays that again.
        let of_map = match self.centre_tab {
            CentreTab::Map => true,
            CentreTab::Game => self.played == Played::Map,
            CentreTab::Editor | CentreTab::Search => false,
        };
        if of_map && self.session.context().workbench.map().is_some() {
            MAP_PLAY_FROM_HERE
        } else {
            PLAY
        }
    }

    /// Why Play and its options cannot run now, as their tooltip says (UI-25): the unmet
    /// precondition of the command Play runs, and with no project open and no Quake found the
    /// game's files first, as the Welcome page's first step says. `None` when Play can run.
    fn play_unmet(&mut self) -> Option<Text> {
        let precondition = self.unmet_precondition(self.play_command())?;
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let no_game = self
            .features
            .project
            .game_found(&mut commands)
            .is_some_and(|files| !files.state.plays());
        Some(if precondition == Precondition::Project && no_game {
            Text::PlayNeedsGameFiles
        } else {
            Text::unmet(precondition)
        })
    }
}
