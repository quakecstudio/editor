// SPDX-License-Identifier: GPL-3.0-or-later

//! Compiling the open map with a profile (P6-20), and playing it from the view (P6-12).

use qs_units::DVec3;
use qs_workbench::map::compile::{MAP_PORTALS, MapPortals};
use qs_workbench::map::play_from_here::{MAP_PLAY_FROM_HERE, PlayFromHereParams};
use qs_workbench::map::profile::{
    MAP_CHOOSE_PROFILE, MAP_PROFILES, MAP_RUN_PROFILE, Profile, ProfileRun, RunProfileParams,
};

use super::MapFeature;
use crate::features::{Commands, ShellRequest};
use crate::map::profiles::ProfileAction;
use crate::shell::ShellError;

impl MapFeature {
    /// Runs a compile control's action (P6-20).
    pub(crate) fn profile_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: ProfileAction,
    ) -> Result<serde_json::Value, ShellError> {
        match action {
            ProfileAction::Choose(name) => {
                let chosen = commands.attempt::<_, String>(
                    MAP_CHOOSE_PROFILE,
                    &RunProfileParams {
                        profile: Some(name),
                    },
                );
                self.load_profiles(commands);
                chosen.map(|_| serde_json::Value::Null)
            }
            ProfileAction::Run => self.run_profile(commands),
            ProfileAction::ShowPortals => {
                let read: Result<MapPortals, ShellError> =
                    commands.attempt(MAP_PORTALS, &serde_json::json!({}));
                read.map(|read| {
                    self.map_editor
                        .profiles_mut()
                        .set_portals(Some(read.portals));
                    serde_json::Value::Null
                })
            }
            ProfileAction::HidePortals => {
                self.map_editor.profiles_mut().set_portals(None);
                Ok(serde_json::Value::Null)
            }
            ProfileAction::RestoreBackup => self.restore_backup(commands),
        }
    }

    /// Gives the map editor the compile profiles and the one chosen (P6-20).
    pub(crate) fn load_profiles(&mut self, commands: &mut Commands<'_>) {
        let listed: Result<Vec<Profile>, ShellError> =
            commands.attempt(MAP_PROFILES, &serde_json::json!({}));
        let names = listed
            .map_or_default(|profiles| profiles.into_iter().map(|profile| profile.name).collect());
        let chosen = commands
            .session()
            .context()
            .workbench
            .chosen_profile()
            .to_owned();
        self.map_editor.profiles_mut().set_profiles(names, chosen);
    }

    /// Runs the chosen compile profile and shows how it ended; the portals shown are read
    /// again, from the compile just made (P6-20).
    pub(crate) fn run_profile(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let ran: Result<ProfileRun, ShellError> =
            commands.attempt(MAP_RUN_PROFILE, &RunProfileParams::default());
        let run = ran?;
        self.map_editor.profiles_mut().set_run(run);
        self.check_playability(commands);
        if self.map_editor.profiles().shows_portals() {
            let read: Result<MapPortals, ShellError> =
                commands.attempt(MAP_PORTALS, &serde_json::json!({}));
            if let Ok(read) = read {
                self.map_editor
                    .profiles_mut()
                    .set_portals(Some(read.portals));
            }
        }
        Ok(serde_json::Value::Null)
    }

    /// Compiles the open map fast and plays it with the player's eye at the 3D view's camera,
    /// facing its way (P6-12, MAP-13).
    pub(crate) fn play_from_here(
        &mut self,
        commands: &mut Commands<'_>,
    ) -> Result<serde_json::Value, ShellError> {
        let Some(camera) = self.map_editor.camera().copied() else {
            return Ok(serde_json::Value::Null);
        };
        let played = commands.attempt(
            MAP_PLAY_FROM_HERE,
            &PlayFromHereParams {
                eye: Some(DVec3::from_array(camera.origin.get().map(f64::from))),
                angles: Some([
                    f64::from(camera.pitch.get()),
                    f64::from(camera.yaw.get()),
                    0.0,
                ]),
                region: None,
                start: qs_workbench::GameStart::Running,
                game: self
                    .map_editor
                    .played_game(commands.session().context().workbench.game()),
            },
        );
        // As Play from the toolbar: the error on the toolbar, and the guide when no game was
        // found (P3-21).
        commands.set_notice(played.as_ref().err().map(ToString::to_string));
        if played.is_err() {
            self.requests.push(ShellRequest::OpenGameGuide);
        }
        played
    }
}
