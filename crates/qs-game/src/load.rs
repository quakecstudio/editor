// SPDX-License-Identifier: GPL-3.0-or-later

//! Loading a level. [`Args::load_map`] does it in steps, and each step has a file here: `files`
//! finds and reads the game's files, `server` starts the server, `client` connects the player,
//! `sound` opens the sound, `pictures` reads what is drawn over the game, and `mesh` builds what
//! is drawn of the map. `saves` saves games and loads them. This file also chooses which level
//! comes first, and which one follows a console command.

use std::rc::Rc;

use qc_progs::{Game, GameProfile, Progs, ReadOptions};
use qs_bsp::{Bsp, BspFormat, BspLoader, ConsolePrint};
use qs_client::{Client, DemoRecorder};
use qs_render::{Play, SurfaceSettings};
use qs_sim::debug::Debugger;
use qs_sim::input::Input;
use qs_sim::{Arrival, FteStart, HostState, OpenProgram, SaveGame, SpawnParms};
use qs_vfs::{FS_GAMENAME, LoadedFile, QW_GAMENAME, StdFs, Vfs};

use crate::Error;
use crate::args::{Args, HostGame};
use crate::demos::{Demos, Level};
use crate::game::{Game as PlayedGame, HostAction, NextLevel};
use crate::map_bsp::MapBsp;
use crate::played_level::PlayedLevel;
use crate::rand::Rand;
use crate::rsshot::RemoteShot;

mod client;
mod files;
mod materials;
mod mesh;
mod pictures;
mod saves;
mod server;
mod sound;
#[cfg(test)]
mod tests;

pub(crate) use client::ClientLink;
pub(crate) use files::GameFiles;
pub(crate) use mesh::WorldMesh;
#[cfg(test)]
pub(crate) use server::load_failure;

use client::printed_text;
use files::required;
use materials::materials;
use pictures::load_pictures;
use server::StartedServer;

/// The map the host opens on with none named: Quake's `start`, and for Hexen II the first
/// level's, whose files are read behind the menu (H2-27.15).
const START_MAP: &str = "start";
const HEXEN2_MENU_MAP: &str = "demo1";

/// The level to load, and how the player comes to it. [`LevelRequest::new`] asks for a level
/// started afresh; each caller sets the fields that differ.
pub(crate) struct LevelRequest<'a> {
    /// The map's name, `maps/<map>.bsp`'s.
    pub(crate) map: &'a str,
    /// Whether the server's host starts anew or goes on from the last level.
    pub(crate) host: LevelHost,
    /// The level, or only Hexen II's menu over its files.
    pub(crate) opening: Opening,
    /// What the player takes along from the last level: health, weapons, ammunition
    /// (PHYS-10.4).
    pub(crate) carried: Option<SpawnParms>,
    /// The start spot a Hexen II level names (H2-16.1).
    pub(crate) spot: Option<String>,
    /// How the player comes to a Hexen II level that may have been left before (H2-16.7).
    pub(crate) arrival: Option<Arrival>,
    /// The saved game to read over the level.
    pub(crate) save: Option<&'a SaveGame>,
    /// The debugger whose breakpoints can stop the level as it spawns.
    pub(crate) watched: Option<Watched>,
    /// The demo being recorded, which takes the level's first messages.
    pub(crate) recorder: Option<&'a mut DemoRecorder>,
}

impl<'a> LevelRequest<'a> {
    /// The level `map` started afresh on `host`.
    pub(crate) const fn new(map: &'a str, host: LevelHost) -> Self {
        Self {
            map,
            host,
            opening: Opening::Level,
            carried: None,
            spot: None,
            arrival: None,
            save: None,
            watched: None,
            recorder: None,
        }
    }
}

/// What a map load's host starts from.
pub(crate) enum LevelHost {
    /// A new host, with or without its startup configuration (INPUT-3.7).
    New(Startup),
    /// The last level's host, kept (MOVE-6.3, PHYS-12.3).
    Kept(Box<HostState>),
}

impl LevelHost {
    /// The last level's host, when it is kept.
    pub(crate) const fn kept(&self) -> Option<&HostState> {
        match self {
            Self::New(_) => None,
            Self::Kept(host) => Some(host),
        }
    }

    /// Whether a level whose spawn the QuakeC stops ends the load (PHYS-13.14): a host
    /// started with no startup script (headless, a view script, `--timerefresh`) has no one at
    /// its console to load another, where the window and a level loaded later go on with
    /// their server stopped.
    pub(crate) const fn ends_on_stop(&self) -> bool {
        matches!(self, Self::New(Startup::Bare))
    }

    /// The kept host state for [`LoadOptions::host`] and the console text for
    /// [`LoadOptions::startup`]: `definition`'s startup script only for a new host that runs
    /// it (INPUT-3.7, H2-26.1).
    pub(crate) fn host_and_startup(
        self,
        definition: qc_progs::Game,
    ) -> (Option<HostState>, Vec<u8>) {
        match self {
            Self::New(Startup::Script) => (None, definition.startup().to_vec()),
            Self::New(Startup::Bare) => (None, Vec::new()),
            Self::Kept(host) => (Some(*host), Vec::new()),
        }
    }
}

/// Whether a new host runs its game's startup script before its first map's settings are read
/// (INPUT-3.7, H2-26.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Startup {
    /// The game's startup script, `exec quake.rc` as QuakeSpasm's `Host_Init` runs it or
    /// `exec hexen.rc` as uHexen2's does: the windowed host's.
    Script,
    /// Nothing: a headless run starts from the defaults, as a scenario needs.
    Bare,
}

/// What the host opens on (H2-27.15): a level, or, for Hexen II started with no map, the
/// menu its `hexen.rc` opens, with the level's files read and no server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Opening {
    /// The level, spawned and entered.
    #[default]
    Level,
    /// No level: its map is read for the client and the renderer, never spawned.
    Menu,
}

/// The breakpoints a level loads with, and the level, which a stop in a spawn function holds
/// to load again once its spawning ends (WORLD-9.7).
pub(crate) struct Watched {
    /// The last level's debugger, from the start of the spawning.
    pub(crate) debugger: Debugger,
    /// The level.
    pub(crate) level: NextLevel,
}

/// What the host does after a host command (PHYS-13.6).
pub(crate) enum Outcome {
    /// Plays this level now.
    Load(Box<PlayedLevel>),
    /// Stops.
    Quit,
    /// Goes on as it was.
    Stay,
}

impl Outcome {
    /// When `game`'s level stays, the level goes on with what its program had open before the host
    /// tried to load another.
    fn or_resume(self, game: &mut PlayedGame, open: OpenProgram) -> Self {
        match self {
            Self::Stay => game.world_mut().resume_program(open),
            Self::Load(_) | Self::Quit => {}
        }
        self
    }
}

impl Args {
    /// Loads the level `request` asks for, ready to play its first frame. In order: read the
    /// files, start the server, connect the player's client, open the sound, read the pictures,
    /// and build what is drawn.
    pub(crate) fn load_map(
        &self,
        mut request: LevelRequest<'_>,
    ) -> Result<Box<PlayedLevel>, Error> {
        let map = request.map;
        let recorder = request.recorder.take();
        let look = self.drawn_look();

        let search_path = Rc::new(self.search_path(request.host.kept())?);
        let mut files = GameFiles::new(&search_path, *self.profile);
        let palette = self.palette(&search_path)?;
        let bsp_name = format!("maps/{map}.bsp");
        let bsp_bytes = required(&search_path, &bsp_name)?;
        // H2-10.1: Hexen II's maps are BSP29 with eight hulls in each model.
        let format = BspFormat::from(self.profile.game());
        let bsp = Bsp::read_format(&bsp_bytes, BspLoader::default(), format, &[])
            .map_err(|e| Error::Load(e.message(&bsp_name)))?;

        let mut server = self.start_server(request, &search_path, &files, (&bsp, &bsp_bytes))?;

        let mut rand = Rand::new();
        let mut client = self.new_client(&search_path, bsp.map_checksums().checksum2);
        let events = server.connect(&mut client, recorder, (&mut files, &mut rand))?;
        let StartedServer {
            mut game,
            client_link,
            vis,
            ..
        } = server;

        let mut audio = self.open_sound(&search_path, &files);
        audio.follow_settings(game.world());
        audio.handle(&events, &mut rand);

        let pics = load_pictures(&search_path, &palette, &mut client)?;
        // BSP-19.1: the client reads the world's keys from the text the server spawned.
        let mut play = Play::new(palette.clone(), pics, game.world().map_text());
        play.look = look;
        let formats = self.profile.model_formats();
        play.materials = materials(&search_path, formats, game.world());
        files.load_models(&mut play, &mut client, &bsp)?;
        play.load_sky(&*files.read);

        let WorldMesh {
            mesh,
            instances,
            printed: lit_printed,
        } = files.map_mesh((map, &bsp_bytes), game.world(), (&palette, look))?;
        play.set_instances(instances);
        // BSP-26.3: `Mod_LoadBrushModel` reads the `.vis` after the `.lit`.
        let vis_printed = vis
            .printed
            .into_iter()
            .map(|line| (ConsolePrint::Developer, line));
        for line in lit_printed.into_iter().chain(vis_printed) {
            game.console_print(line);
        }

        Ok(Box::new(PlayedLevel {
            map: map.to_owned(),
            camera: self.first_camera(&mesh, game.world().map_text()),
            bsp: MapBsp::read(bsp_bytes.clone(), vis.file, format)
                .map_err(|e| Error::Load(e.message(&bsp_name)))?,
            printed: printed_text(&events),
            mesh,
            play,
            game,
            audio,
            client,
            files,
            rand,
            client_link,
            demos: Demos::new(),
            input: Input::new(),
            surfaces: SurfaceSettings::new(look),
            remote_shot: RemoteShot::Idle,
        }))
    }

    /// The level the host opens on (H2-27.15): the map named, else Hexen II's menu over
    /// `demo1`'s files, as uHexen2 starts with no map and its `hexen.rc` opens the menu, or
    /// `demo1` as a new game when headless, with no menu to start one from, else Quake's
    /// `start`. Under FTE it is the first of the maps that FTE's server tries (FTEBI-53.7).
    pub(crate) fn first_level(&self) -> (String, Opening) {
        if let Some(map) = &self.map {
            return (map.clone(), Opening::Level);
        }
        let opening = match self.profile.game() {
            Game::Hexen2 if !self.headless => Opening::Menu,
            Game::Hexen2 | Game::Quake | Game::QuakeWorld => Opening::Level,
        };
        if self.profile.starts_as_fte() {
            let words = self.engine();
            let files = Vfs::fteqw(StdFs, &words, ".");
            let map = FteStart::new(&files, &words).first_map();
            return (map.unwrap_or_else(|| START_MAP.to_owned()), opening);
        }
        let map = match self.profile.game() {
            Game::Hexen2 => HEXEN2_MENU_MAP,
            Game::Quake | Game::QuakeWorld => START_MAP,
        };
        (map.to_owned(), opening)
    }

    /// The map the host starts on, loaded as [`Args::load_map`] loads it with `startup`,
    /// and paused when [`Args::starts_paused`]. A map loaded later, by a level change or a
    /// `map` command, is paused when the game was (`Game::carry_from`).
    pub(crate) fn first_map(&self, startup: Startup) -> Result<Box<PlayedLevel>, Error> {
        let (map, opening) = self.first_level();
        let mut demos = Demos::new();
        let mut loaded = self.load_map(LevelRequest {
            opening,
            recorder: Some(demos.recorder()),
            ..LevelRequest::new(&map, LevelHost::New(startup))
        })?;
        // QW-15.8: what the startup printed is still shown after the level is read again.
        let mut host = loaded.game.world().host_state();
        if self.reads_first_level_again(host.quake_world_gamedir())
            || self.starts_another_program(&map, &host)
        {
            let _open = loaded.game.end_program(&mut host);
            let printed = loaded.game.take_printed();
            demos = Demos::new();
            loaded = self.load_map(LevelRequest {
                opening,
                recorder: Some(demos.recorder()),
                ..LevelRequest::new(&map, LevelHost::Kept(Box::new(host)))
            })?;
            for line in printed {
                loaded.game.console_line(&String::from_utf8_lossy(&line));
            }
        }
        loaded.demos = demos;
        // NET-7.13: the other local players join after the first, each in the next free slot;
        // the game brings them into each later level itself.
        for number in 2..=self.players {
            loaded
                .game
                .join_local_player(number)
                .map_err(|error| Error::Load(error.to_string()))?
                .ok_or_else(|| Error::Load(format!("no free slot for player {number}")))?;
        }
        // BOT-9.3: the bots the command line asks for, brought in by the first frame's
        // `Cbuf_Execute`.
        for line in self.bot_lines() {
            loaded.game.world_mut().console(&line);
        }
        if self.starts_paused() {
            loaded.game.start_paused();
        }
        Ok(loaded)
    }

    /// Carries out `action` (PHYS-13.6): a level loaded, the game saved or loaded as
    /// `Host_Savegame_f` and `Host_Loadgame_f` do, or the host stopped.
    pub(crate) fn act(
        &self,
        game: &mut PlayedGame,
        action: HostAction,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Outcome {
        // H2-16.6: Hexen II saves and loads its levels' state itself.
        let hexen2_saves = match game.world().game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        match action {
            HostAction::Level(mut next) => {
                // CLIENT-10.6: no level follows the one a demo plays over.
                if demos.refuses(next.connection, game) {
                    return Outcome::Stay;
                }
                // CLIENT-10.3: a new game ends a recording, and `record`'s map starts its own.
                demos.before_level(next.connection, game, client);
                // The program is not told that its level ends for a map that is not there.
                let mut outcome = match self.find_map(&next.map, &next.host) {
                    Err(error) => {
                        Self::tell_not_spawned(game, &next.map, &error);
                        Outcome::Stay
                    }
                    Ok(()) => {
                        let open = game.end_program(&mut next.host);
                        let watched = game.level_debugger().map(|debugger| Watched {
                            debugger,
                            level: next.clone(),
                        });
                        self.next_level(game, next, watched, demos.recorder())
                            .or_resume(game, open)
                    }
                };
                if let Outcome::Load(loaded) = &mut outcome {
                    loaded.keep_client(game, client);
                }
                Self::tell_demos(outcome, game, (demos, client))
            }
            HostAction::Spawned(next) => {
                let mut outcome = self.next_level(game, next, None, demos.recorder());
                if let Outcome::Load(loaded) = &mut outcome {
                    loaded.keep_client(game, client);
                }
                outcome
            }
            HostAction::Save(name) if hexen2_saves => {
                self.save_hexen2(game, &name);
                Outcome::Stay
            }
            HostAction::Load(name) if hexen2_saves => {
                let outcome = self.load_hexen2(game, &name, (demos, client));
                Self::tell_demos(outcome, game, (demos, client))
            }
            HostAction::Save(name) => {
                self.save_quake(game, &name);
                Outcome::Stay
            }
            HostAction::Load(name) => {
                let outcome = self.load_quake(game, &name, (demos, client));
                Self::tell_demos(outcome, game, (demos, client))
            }
            HostAction::Quit => Outcome::Quit,
        }
    }

    /// Loads `next`, its spawning watched by `watched`'s breakpoints when given (WORLD-9.7);
    /// stays on this level when it does not load, printing why on `game`'s console
    /// (CLIENT-11.1).
    fn next_level(
        &self,
        game: &mut PlayedGame,
        next: NextLevel,
        watched: Option<Watched>,
        recorder: &mut DemoRecorder,
    ) -> Outcome {
        let request = LevelRequest {
            carried: next.carried,
            spot: next.spot,
            arrival: next.arrival,
            watched,
            recorder: Some(recorder),
            ..LevelRequest::new(&next.map, LevelHost::Kept(Box::new(next.host)))
        };
        match self.load_map(request) {
            Ok(loaded) => Outcome::Load(loaded),
            Err(error) => {
                Self::tell_not_spawned(game, &next.map, &error);
                Outcome::Stay
            }
        }
    }

    /// Says on `game`'s console that the level `map` did not load, and why (CLIENT-11.1).
    fn tell_not_spawned(game: &mut PlayedGame, map: &str, error: &Error) {
        game.console_line(&format!("Couldn't spawn server maps/{map}.bsp\n"));
        game.console_line(&format!("{error}\n"));
    }

    /// Tells the demos how a level asked for came out (CLIENT-10.8), and gives it back.
    fn tell_demos(
        mut outcome: Outcome,
        game: &mut PlayedGame,
        (demos, client): (&mut Demos, &mut Client),
    ) -> Outcome {
        let level = match &mut outcome {
            Outcome::Load(loaded) => Level::Loaded(&mut loaded.client),
            Outcome::Quit | Outcome::Stay => Level::Stayed(client),
        };
        demos.after_level(level, game);
        outcome
    }

    /// QuakeWorld's game directory for a level's search path (QW-15.2, QW-15.8): a new host's
    /// last `-game`, which its startup text runs as the server's `gamedir`
    /// ([`Self::startup_text`]); a kept host's, as its console last set it. `None` for Quake, and
    /// under FTE, whose search path has the folders of the command line alone (FS-7.5).
    fn quake_world_gamedir(&self, host: Option<&HostState>) -> Option<String> {
        if self.profile.starts_as_fte() {
            return None;
        }
        match self.profile.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => return None,
        }
        match host {
            Some(host) => host.quake_world_gamedir().map(str::to_owned),
            None => self.game.last().cloned(),
        }
    }

    /// The text a host runs before its first level's settings are read: a new QuakeWorld
    /// host's around its `startup` (QW-15.8, QW-15.11), with `gamedir` its game directory;
    /// `startup` as it is for a kept host, whose settings stand, and for Quake.
    fn startup_text(
        &self,
        host: Option<&HostState>,
        gamedir: Option<&str>,
        startup: Vec<u8>,
    ) -> Vec<u8> {
        match (self.profile.game(), host) {
            (Game::QuakeWorld, None) => qs_sim::LoadOptions::quake_world_startup(gamedir, &startup),
            (Game::QuakeWorld, Some(_)) | (Game::Quake | Game::Hexen2, _) => startup,
        }
    }

    /// Whether the first level is read again through the game directory the startup text
    /// `left` (QW-15.8): under QuakeWorld, when it is not the one the level was read through,
    /// as qwsv runs a `+gamedir` before its `+map`.
    fn reads_first_level_again(&self, left: Option<&str>) -> bool {
        if self.profile.starts_as_fte() {
            return false;
        }
        let read_through = self
            .game
            .last()
            .map(String::as_str)
            .filter(|dir| ![FS_GAMENAME, QW_GAMENAME].contains(dir));
        match self.profile.game() {
            Game::QuakeWorld => left != read_through,
            Game::Quake | Game::Hexen2 => false,
        }
    }

    /// Whether the startup text left a setting by which FTE runs another program for `map` than the
    /// one that was read before the text ran (FTEBI-53.6).
    fn starts_another_program(&self, map: &str, host: &HostState) -> bool {
        if !self.profile.starts_as_fte() {
            return false;
        }
        let words = self.engine();
        let files = Vfs::fteqw(StdFs, &words, ".");
        let start = FteStart::new(&files, &words);
        let program = |host| {
            let named = start.named_program(host);
            files.server_progs(*self.profile, map, named.as_deref())
        };
        program(None) != program(Some(host))
    }

    /// These arguments with the game that the header of the first level's program names, under FTE
    /// and when the header names one (FTEBI-53.10). A program that cannot be read is left for the
    /// level's load to refuse.
    pub(crate) fn of_its_program(&self) -> Self {
        let mut args = self.clone();
        if self.profile.starts_as_fte() {
            let words = self.engine();
            let files = Vfs::fteqw(StdFs, &words, ".");
            let named = FteStart::new(&files, &words).named_program(None);
            let map = self.first_level().0;
            let name = files.server_progs(*self.profile, &map, named.as_deref());
            let bytes = files.load(name.as_bytes()).ok().flatten();
            let bytes = bytes.map_or_default(LoadedFile::into_bytes);
            let program = Progs::read_with(&bytes, ReadOptions::UNCHECKED).ok();
            let profile = program
                .and_then(|program| program.game())
                .and_then(|game| GameProfile::new(game, self.profile.engine()).ok());
            if let Some(profile) = profile {
                args.profile = profile.into();
            }
        }
        args
    }

    /// Whether the game starts paused (BRIDGE-3.6): `--paused` with a bridge, whose client
    /// is all that can resume it.
    pub(crate) const fn starts_paused(&self) -> bool {
        self.paused && self.bridge.is_some()
    }
}
