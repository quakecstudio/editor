// SPDX-License-Identifier: GPL-3.0-or-later

//! Saving a game and loading a saved one: Quake's `<name>.sav`, and Hexen II's folder with a file
//! for each level the player has been to.

use std::path::{Path, PathBuf};

use qs_client::{Client, GameState, Hexen2, MENU_SAVEGAMES, SaveSlot};
use qs_sim::{Arrival, Hexen2Save, ObjectiveMasks, SaveGame};

use super::{LevelHost, LevelRequest, Outcome};
use crate::args::Args;
use crate::demos::{Connection, Demos};
use crate::game::Game;

/// A Hexen II saved game's description, beside its `.gip` files (H2-16.8).
const HEXEN2_INFO: &str = "info.dat";

impl Args {
    /// `Host_Savegame_f`: the game written to `<name>.sav`.
    pub(super) fn save_quake(&self, game: &mut Game, name: &str) {
        let path = self.save_path(name);
        game.console_line(&format!("Saving game to {}...\n", path.display()));
        if let Some(text) = game.save() {
            // `FS_CreatePath`: a new install has no `fte` folder yet (FS-7.6).
            if self.profile.starts_as_fte() {
                let _created = std::fs::create_dir_all(self.game_dir());
            }
            match std::fs::write(&path, text) {
                Ok(()) => game.console_line("done.\n"),
                Err(_) => game.console_line("ERROR: couldn't open.\n"),
            }
        }
    }

    /// `Host_Loadgame_f`: the game in `<name>.sav`, its map loaded and the save read over it.
    pub(super) fn load_quake(
        &self,
        game: &mut Game,
        name: &str,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Outcome {
        let path = self.save_path(name);
        game.console_line(&format!("Loading game from {}...\n", path.display()));
        let Ok(text) = std::fs::read(&path) else {
            game.console_line("ERROR: couldn't open.\n");
            return Outcome::Stay;
        };
        let save = match SaveGame::read(&text) {
            Ok(save) => save,
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                return Outcome::Stay;
            }
        };
        let mut host = game.world().host_state();
        if let Err(error) = self.find_map(&save.map, &host) {
            game.console_line(&format!("{error}\n"));
            return Outcome::Stay;
        }
        // `Host_Loadgame_f`: "`CL_Disconnect_f ();`" first.
        demos.before_level(Connection::New, game, client);
        let open = game.end_program(&mut host);
        let request = LevelRequest {
            save: Some(&save),
            recorder: Some(demos.recorder()),
            ..LevelRequest::new(&save.map, LevelHost::Kept(Box::new(host)))
        };
        let outcome = match self.load_map(request) {
            Ok(level) => Outcome::Load(level),
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                Outcome::Stay
            }
        };
        outcome.or_resume(game, open)
    }

    /// Hexen II's `Host_Savegame_f` (H2-16.8): the game saved to the directory `name` in the
    /// game directory, its old `.gip` files removed, then each level the hub kept and
    /// `info.dat` written; what fails is printed.
    pub(super) fn save_hexen2(&self, game: &mut Game, name: &str) {
        let Some(save) = game.save_hexen2() else {
            return;
        };
        let dir = self.hexen2_save_dir(name);
        if std::fs::create_dir_all(&dir).is_err() {
            game.console_line("Unable to create save directory\n");
            return;
        }
        game.console_line(&format!("Saving game to {}...\n", dir.display()));
        let written = Self::remove_gip_files(&dir).and_then(|()| {
            save.files
                .iter()
                .try_for_each(|(file, text)| std::fs::write(dir.join(file), text))?;
            std::fs::write(dir.join(HEXEN2_INFO), &save.info)
        });
        if written.is_err() {
            game.console_line("Host_Savegame_f: The game could not be saved properly!\n");
        }
    }

    /// Hexen II's `Host_Loadgame_f` (H2-16.8): `info.dat` and the `.gip` files of the
    /// directory `name` read, the host's hub replaced by them, and the saved map loaded with
    /// its level restored.
    pub(super) fn load_hexen2(
        &self,
        game: &mut Game,
        name: &str,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Outcome {
        let dir = self.hexen2_save_dir(name);
        game.console_line(&format!("Loading game from {}...\n", dir.display()));
        let Ok(info) = std::fs::read(dir.join(HEXEN2_INFO)) else {
            game.console_line("Host_Loadgame_f: ERROR: couldn't open savefile\n");
            return Outcome::Stay;
        };
        let files = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let text = file
                    .ends_with(".gip")
                    .then(|| std::fs::read(entry.path()).ok())??;
                Some((file, text))
            })
            .collect();
        let save = Hexen2Save { info, files };
        let masks = ObjectiveMasks::from(
            match client.game_state() {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .map_or_default(Hexen2::mission_pack),
        );
        let mut host = game.world().host_state();
        // The game is read into a copy first, so that the program is not told of an end that does
        // not come.
        let map = host
            .clone()
            .load_hexen2_game(&save, masks)
            .map_err(|error| error.to_string())
            .and_then(|map| match self.find_map(&map, &host) {
                Ok(()) => Ok(map),
                Err(error) => Err(error.to_string()),
            });
        let map = match map {
            Ok(map) => map,
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                return Outcome::Stay;
            }
        };
        // The program's last words come before what the saved game sets.
        let open = game.end_program(&mut host);
        if let Err(error) = host.load_hexen2_game(&save, masks) {
            game.console_line(&format!("{error}\n"));
            return Outcome::Stay.or_resume(game, open);
        }
        // `Host_Loadgame_f`: "`CL_Disconnect();`" first.
        demos.before_level(Connection::New, game, client);
        let request = LevelRequest {
            arrival: Some(Arrival::Load),
            recorder: Some(demos.recorder()),
            ..LevelRequest::new(&map, LevelHost::Kept(Box::new(host)))
        };
        let outcome = match self.load_map(request) {
            Ok(level) => Outcome::Load(level),
            Err(error) => {
                game.console_line(&format!("{error}\n"));
                Outcome::Stay
            }
        };
        outcome.or_resume(game, open)
    }

    /// `FS_MakePath (FS_USERDIR, ..., name)`: a Hexen II saved game's directory, under the
    /// game directory.
    pub(super) fn hexen2_save_dir(&self, name: &str) -> PathBuf {
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(name);
        PathBuf::from(path)
    }

    /// `Host_RemoveGIPFiles (savename)`: every `.gip` file in `dir` removed.
    fn remove_gip_files(dir: &Path) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)?.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".gip") {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// `<name>.sav` in the game directory, `COM_DefaultExtension (name, ".sav")`.
    pub(super) fn save_path(&self, name: &str) -> PathBuf {
        let mut file = name.to_owned();
        if Path::new(name).extension().is_none() {
            file.push_str(".sav");
        }
        // `sprintf ("%s/%s", com_gamedir, name)`: the name stays under the game directory, even
        // one that is absolute on its own.
        let mut path = self.game_dir().into_os_string();
        path.push("/");
        path.push(file);
        PathBuf::from(path)
    }

    /// `M_ScanSaves`' files (MENU-6.1): the text of `s0.sav` to `s11.sav` in the game directory,
    /// `None` for each that does not open.
    pub(crate) fn saves(&self) -> [Option<Vec<u8>>; MENU_SAVEGAMES] {
        let dir = self.game_dir();
        core::array::from_fn(|n| {
            let file = match self.profile.game() {
                // H2-27.7: Hexen II's `M_ScanSaves` reads `s<n>/info.dat`.
                qc_progs::Game::Hexen2 => dir.join(format!("s{n}")).join(HEXEN2_INFO),
                qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => dir.join(format!("s{n}.sav")),
            };
            std::fs::read(file).ok()
        })
    }

    /// Hexen II's `Host_DeleteSave` of the menu's slot `s<n>` (H2-27.7): its `.gip` files and
    /// `info.dat` removed, then the directory, each left as it is when it cannot be.
    pub(crate) fn delete_hexen2_save(&self, slot: SaveSlot) {
        let dir = self.hexen2_save_dir(&slot.name());
        // `Host_DeleteSave` checks no result: what cannot be removed stays.
        let removed = [
            Self::remove_gip_files(&dir),
            std::fs::remove_file(dir.join(HEXEN2_INFO)),
            std::fs::remove_dir(&dir),
        ];
        for error in removed.into_iter().filter_map(Result::err) {
            tracing::debug!(%error, dir = %dir.display(), "deleting a saved game");
        }
    }
}
