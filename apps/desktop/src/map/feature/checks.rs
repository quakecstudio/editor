// SPDX-License-Identifier: GPL-3.0-or-later

//! Checks of the open map: its issues, leaks, logic and balance, its use of the engine's limits,
//! and whether it can be finished.

use qs_map_edit::{EntityIndex, MAP_ISSUES, MapIssues};
use qs_sim::FireBy;
use qs_workbench::map::balance::{BalanceParams, MAP_BALANCE, MapBalance};
use qs_workbench::map::budget::{BudgetParams, MAP_BUDGET, MAP_BUDGET_FOUND, MapBudget};
use qs_workbench::map::compile::MAP_LEAKS;
use qs_workbench::map::logic::{
    FireParams, LogicIssues, LogicParams, MAP_FIRE, MAP_LOGIC_ISSUES, MapFired,
};
use qs_workbench::map::playable::{
    Answer, MAP_PLAYABILITY, MAP_PLAYABILITY_FOUND, Playability, PlayabilityParams,
};

use super::MapFeature;
use crate::features::Commands;
use crate::shell::ShellError;

/// What [`MapFeature::refresh_map_budget`] did with the map's budget (L-79).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Budgeting {
    /// Nothing: the meters shown are current, or the map cannot be measured.
    Idle,
    /// It shows a budget it did not show before.
    Shown,
    /// One is being made on its own thread.
    Running,
}

impl MapFeature {
    /// Fires `entity` of the open map in the simulation, at the skill and in the kind of game
    /// the view shows, normal single player when it shows every entity, and shows the trace in
    /// the Logic tab (L-76).
    pub(super) fn fire_entity(
        &mut self,
        commands: &mut Commands<'_>,
        entity: EntityIndex,
    ) -> Result<serde_json::Value, ShellError> {
        let (skill, mode) = self.map_editor.shown_game();
        let fired: MapFired = commands.attempt(
            MAP_FIRE,
            &FireParams {
                entity,
                skill,
                mode,
                by: FireBy::Either,
                seconds: None,
            },
        )?;
        let at = commands.session().context().map_edits();
        self.map_editor.set_fired(entity, fired, at);
        Ok(serde_json::Value::Null)
    }

    /// Lists the issues only running the open map shows in the Logic tab (L-76).
    pub(super) fn check_map_logic(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let (skill, mode) = self.map_editor.shown_game();
        let found: LogicIssues =
            commands.attempt(MAP_LOGIC_ISSUES, &LogicParams { skill, mode })?;
        let at = commands.session().context().map_edits();
        self.map_editor.set_logic_issues(found, at);
        Ok(serde_json::Value::Null)
    }

    /// Makes the open map's balance sheets on every skill, with a tally of the selection, and
    /// shows them in the Balance tab (L-78).
    pub(super) fn check_map_balance(
        &mut self,
        commands: &mut Commands<'_>,
        selection: Vec<EntityIndex>,
    ) -> Result<serde_json::Value, ShellError> {
        let found: MapBalance = commands.attempt(MAP_BALANCE, &BalanceParams { selection })?;
        let at = commands.session().context().map_edits();
        self.map_editor.set_balance(found, at);
        Ok(serde_json::Value::Null)
    }

    /// Checks the open map for leaks and missing textures, and then that it can be finished
    /// (P6-11, L-77).
    pub(super) fn check_leaks(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let checked = commands
            .execute(MAP_LEAKS, serde_json::json!({}))
            .map_err(ShellError::from);
        if checked.is_ok() {
            self.check_playability(commands);
        }
        checked
    }

    /// Measures how much of the target engine's limits the open map uses (L-79) once it has a
    /// compile's report, or was opened from a BSP, whoever compiled it: the agent, MCP or the
    /// palette too, and again when its edits, its target or the project's sources change. The
    /// spawns run on their own thread; each call looks for their answer without waiting, and
    /// lists the map's issues again when it comes.
    pub(crate) fn refresh_map_budget(&mut self, commands: &mut Commands<'_>) -> Budgeting {
        let at = commands.session().context().map_edits();
        if let Some(started) = self.budgeting {
            let found: Result<Option<MapBudget>, ShellError> =
                commands.attempt(MAP_BUDGET_FOUND, &serde_json::json!({}));
            match found {
                Ok(None) if started == at => return Budgeting::Running,
                Ok(Some(found)) if started == at => {
                    self.budgeting = None;
                    self.map_editor.set_budget(found, at);
                    drop(self.check_map_issues(commands));
                    return Budgeting::Shown;
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "the map's budget could not be made"),
            }
            self.budgeting = None;
        }
        let measurable = commands
            .session()
            .context()
            .workbench
            .map()
            .is_some_and(|document| {
                document.report().is_some()
                    || matches!(document.source(), qs_map_edit::MapSource::Bsp(_))
            });
        if !measurable {
            return Budgeting::Idle;
        }
        // The budget kept is found only while the map, the target and the sources are those it
        // was made of (BUDGET-3.3); none found means one is to be made.
        let current: Result<Option<MapBudget>, ShellError> =
            commands.attempt(MAP_BUDGET_FOUND, &serde_json::json!({}));
        if let Ok(Some(found)) = current {
            if self.map_editor.shows_budget(&found, at) {
                return Budgeting::Idle;
            }
            self.map_editor.set_budget(found, at);
            return Budgeting::Shown;
        }
        // The meters shown are of another target or other sources.
        self.map_editor.clear_budget();
        let params = BudgetParams {
            answer: Answer::Later,
        };
        let started: Result<Option<MapBudget>, ShellError> = commands.attempt(MAP_BUDGET, &params);
        match started {
            Ok(_) => {
                self.budgeting = Some(at);
                Budgeting::Running
            }
            Err(error) => {
                tracing::warn!(%error, "the map's budget could not be made");
                Budgeting::Idle
            }
        }
    }

    /// Starts checking that the open map, just compiled, can be finished (L-77), the map played on
    /// its own thread so that the window stays live; [`MapFeature::poll_playability`] takes the
    /// answer. A map that cannot be checked, such as one whose project does not
    /// build, says why (ADR-0036).
    pub(super) fn check_playability(&mut self, commands: &mut Commands<'_>) {
        let params = PlayabilityParams {
            answer: Answer::Later,
            ..PlayabilityParams::default()
        };
        let started: Result<Option<Playability>, ShellError> =
            commands.attempt(MAP_PLAYABILITY, &params);
        let at = commands.session().context().map_edits();
        self.playing = started.is_ok().then_some(at);
        if let Err(error) = started {
            self.map_editor.set_not_played(error.to_string(), at);
        }
    }

    /// Whether a budget [`MapFeature::refresh_map_budget`] started has not answered yet, for
    /// tests that wait on its thread.
    #[cfg(test)]
    pub(crate) const fn making_budget(&self) -> bool {
        self.budgeting.is_some()
    }

    /// Whether a check [`MapFeature::check_playability`] started has not answered yet, for tests
    /// that wait on its thread.
    #[cfg(test)]
    pub(crate) const fn checking_playability(&self) -> bool {
        self.playing.is_some()
    }

    /// Takes the answer of the check [`MapFeature::check_playability`] started once it is done,
    /// and lists the map's issues again, which its findings join; whether it is still running.
    /// An edit since it started drops it: its answer is of another map.
    pub(crate) fn poll_playability(&mut self, commands: &mut Commands<'_>) -> bool {
        let Some(started) = self.playing else {
            return false;
        };
        let at = commands.session().context().map_edits();
        if at != started {
            self.playing = None;
            return false;
        }
        let found: Result<Option<Playability>, ShellError> =
            commands.attempt(MAP_PLAYABILITY_FOUND, &serde_json::json!({}));
        match found {
            Ok(None) => true,
            Ok(Some(found)) => {
                self.playing = None;
                self.map_editor.set_playability(found, at);
                drop(self.check_map_issues(commands));
                false
            }
            Err(error) => {
                self.playing = None;
                self.map_editor.set_not_played(error.to_string(), at);
                false
            }
        }
    }

    /// Lists the open map's issues in the map editor's issue browser (P6-19).
    pub(crate) fn check_map_issues(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let found: MapIssues = commands.attempt(MAP_ISSUES, &serde_json::json!({}))?;
        let at = commands.session().context().map_edits();
        self.map_editor.set_issues(found.issues, at);
        Ok(serde_json::Value::Null)
    }
}
