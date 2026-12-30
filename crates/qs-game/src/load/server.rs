// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting a level's server: the options its world is made with, the level it is restored from,
//! and its entities spawned and its player connected.

use std::rc::Rc;

use qc_builtins::fte::system::Host;
use qc_progs::{OpcodeSet, Progs, ReadOptions};
use qs_bsp::{Bsp, BspLoader, BspVersion, ConsolePrint};
use qs_client::MissionPacks;
use qs_sim::debug::{Debugger, Location};
use qs_sim::hexen2_strings::HostStrings;
use qs_sim::rerelease::patch_builtins;
use qs_sim::spawn::LoadError;
use qs_sim::{
    Arrival, EngineProfile, FteqwFolder, FteqwGameStart, FteqwStart, HostState, LoadOptions,
    SaveGame, SavedLevel, World, WorldError,
};
use qs_vfs::{Element, StdFs, Vfs};

use super::client::ClientLink;
use super::files::{GameFiles, VisSearch, host_strings, required, statement_lines};
use super::{LevelHost, LevelRequest, Opening, Startup};
use crate::Error;
use crate::args::Args;
use crate::game::{Game, HeldSpawn, Reporting};
use crate::rsshot::DiskFiles;

/// A server just started, and what the next steps of the load need to know of it.
pub(super) struct StartedServer {
    pub(super) game: Game,
    /// Whose client plays the level.
    pub(super) client_link: ClientLink,
    /// Whether the level spawned to its end and is ready for its player: neither a breakpoint
    /// nor an error stopped it.
    pub(super) is_entered: bool,
    /// The external `.vis` file the map uses, and what looking for it printed.
    pub(super) vis: VisSearch,
}

/// The level `map` as the player left it, for one entered by `arrival` that the last level's
/// `host` kept (H2-16.4). The host takes the skill the level was left at.
pub(super) fn kept_level(
    host: Option<&mut HostState>,
    arrival: Option<Arrival>,
    map: &str,
) -> Result<Option<SavedLevel>, Error> {
    let (Some(host), Some(_)) = (host, arrival) else {
        return Ok(None);
    };
    let level = host
        .saved_level(map)
        .map(SavedLevel::read)
        .transpose()
        .map_err(|e| Error::Load(e.to_string()))?;
    if let Some(level) = &level {
        host.set_skill(level.skill);
    }
    Ok(level)
}

impl Args {
    /// Starts the server of the level `request` asks for, whose map is `bsp`, read from
    /// `bsp_bytes`. In order: read the progs, make the world, spawn its entities, bring the
    /// player in, and tell the console and the IDE how it went.
    pub(super) fn start_server(
        &self,
        request: LevelRequest<'_>,
        search_path: &Rc<Vfs<StdFs>>,
        files: &GameFiles,
        (bsp, bsp_bytes): (&Bsp<'_>, &[u8]),
    ) -> Result<StartedServer, Error> {
        let map = request.map;
        let opening = request.opening;
        let ends_on_stop = request.host.ends_on_stop();
        let gamedir = self.quake_world_gamedir(request.host.kept());
        let fteqw_startup = self.fteqw_startup(&request.host, search_path);
        let (mut host, startup) = request.host.host_and_startup(self.definition);
        let startup = fteqw_startup.unwrap_or(startup);
        let kept_level = kept_level(host.as_mut(), request.arrival, map)?;
        let startup = self.startup_text(host.as_ref(), gamedir.as_deref(), startup);

        let progs_name = self.progs_name(search_path, map, host.as_ref());
        let mut progs_bytes = required(search_path, &progs_name)?;
        // RRE-4.1: QuakeSpasm gives the rerelease's named functions their builtins as it loads
        // the progs.
        let builtins = patch_builtins(&mut progs_bytes);
        let progs = Progs::read_with(&progs_bytes, ReadOptions::of(self.definition))
            .map_err(|e| Error::Load(format!("{progs_name}: {e}")))?;
        let lines = statement_lines(search_path, &progs);

        let bsp_name = format!("maps/{map}.bsp");
        let entities = files.external_entities(self.definition.into(), &bsp_name, bsp.entity_lump);
        let (localization, untranslated) = self.localization_of(search_path, &progs)?;
        let options = LoadOptions {
            external_entities: entities.text,
            localization,
            builtins,
            carried: request.carried,
            startup,
            startspot: request.spot,
            fteqw: self.fteqw_start(search_path, &progs_name),
            ..self.server_options(search_path, host)?
        };
        let mut world = World::prepare(&progs, map, bsp, self.server_files(files), options)
            .map_err(|e| Error::Load(e.to_string()))?;
        let client_link = ClientLink::of(&world);
        let vis_files = (files, search_path.game_dir());
        let vis = self.use_external_vis(&mut world, bsp, &bsp_name, vis_files)?;
        world.set_game(MissionPacks::for_game_dirs(search_path.game_names()).server());

        let (debugger, level) = request.watched.map(|w| (w.debugger, w.level)).unzip();
        let (held, mut stopped) = match opening {
            Opening::Level => spawn(&mut world, &progs, &lines, debugger)?,
            Opening::Menu => (None, None),
        };
        let is_spawned = opening == Opening::Level && held.is_none() && stopped.is_none();
        if is_spawned {
            let (save, arrival) = (request.save, request.arrival);
            stopped = enter(&mut world, &progs, save, arrival, kept_level.as_ref())?;
        }
        let is_entered = is_spawned && stopped.is_none();

        let mut game = Game::new(world, progs_bytes.clone(), self.reporting());
        // BOT-9.7: the bots of a game with room for them go about in it.
        game.set_map_bsp(bsp_bytes.to_vec());
        // INPUT-3.7: what the startup configuration printed, shown as the map starts.
        game.report_console();
        if let Some(line) = untranslated {
            game.console_print((ConsolePrint::Always, line));
        }
        // BSP-19.4: what `Mod_LoadEntities` printed, only while it looked for a `.ent`.
        let external_ents = game.world().setting("external_ents");
        if external_ents.is_some_and(|on| on != 0.0) {
            for line in entities.printed {
                game.console_print(line);
            }
        }
        let stopped = stopped.map(|error| (load_failure(&lines, &error), error));
        game.set_lines(lines);
        game.set_files(self.server_files(files));
        match (held.zip(level), stopped, opening) {
            (Some((spawn, level)), _, _) => game.hold_load(spawn, level, &progs_name),
            (None, Some((message, _)), _) if ends_on_stop => return Err(Error::Load(message)),
            (None, Some((message, error)), _) => game.stop_server(&progs, &error, &message),
            (None, None, Opening::Level) => game.announce(&progs_name, map),
            (None, None, Opening::Menu) => game.shut_down_server(),
        }
        Ok(StartedServer {
            game,
            client_link,
            is_entered,
            vis,
        })
    }

    /// The startup commands of a new host for FTE's engine (FTEBI-53.1), or `None` for a host that
    /// is kept and for any other engine.
    fn fteqw_startup(&self, host: &LevelHost, search_path: &Vfs<StdFs>) -> Option<Vec<u8>> {
        match self.opcodes {
            OpcodeSet::Game => None,
            OpcodeSet::Fteqw => {
                let words = self.engine();
                let start = FteqwGameStart::new(search_path, &words);
                match host {
                    LevelHost::New(Startup::Script) => Some(start.text().into_bytes()),
                    LevelHost::New(Startup::Bare) => Some(start.bare_text().into_bytes()),
                    LevelHost::Kept(_) => None,
                }
            }
        }
    }

    fn fteqw_start(&self, search_path: &Vfs<StdFs>, program: &str) -> FteqwStart {
        match self.opcodes {
            OpcodeSet::Game => FteqwStart::default(),
            OpcodeSet::Fteqw => FteqwGameStart::new(search_path, &[]).options(program),
        }
    }

    fn fteqw_settings(&self, search_path: &Vfs<StdFs>) -> Vec<(String, String)> {
        match self.opcodes {
            OpcodeSet::Game => Vec::new(),
            OpcodeSet::Fteqw => FteqwGameStart::new(search_path, &[]).settings(),
        }
    }

    /// Whether the game reports its events: to the bridge, when the command line names one.
    const fn reporting(&self) -> Reporting {
        if self.bridge.is_some() {
            Reporting::Bridge
        } else {
            Reporting::Off
        }
    }

    /// What the command line and the files tell the server's world: its settings, protocol and
    /// slots. `host` is the last level's, `None` for a new game.
    pub(super) fn server_options(
        &self,
        search_path: &Rc<Vfs<StdFs>>,
        host: Option<HostState>,
    ) -> Result<LoadOptions, Error> {
        // NET-7.1: `-listen`'s slots; a new game of several sets `deathmatch` 1, and coop
        // `coop` 1, which a later level keeps in its host.
        let maxplayers = self.maxplayers();
        self.check_players(maxplayers)?;
        let settings = if host.is_none() {
            let mut settings = self.fteqw_settings(search_path);
            settings.extend(self.new_game_settings(maxplayers));
            settings
        } else {
            Vec::new()
        };
        Ok(LoadOptions {
            edition: search_path.edition(),
            host,
            // H2-6.1: only Hexen II's server loads `strings.txt`.
            host_strings: match self.definition {
                qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => HostStrings::default(),
                qc_progs::Game::Hexen2 => host_strings(search_path)?,
            },
            // PHYS-13.7: `COM_Path_f`'s lines, an archive with its count of files.
            search_path: search_path
                .elements()
                .iter()
                .map(|element| match element {
                    Element::Archive(archive) => {
                        format!("{} ({} files)", archive.name(), archive.file_count())
                    }
                    Element::Directory(directory) => directory.name().to_owned(),
                })
                .collect(),
            // QW-13.12: only QuakeWorld's `download` reads them, and the game reads its progs
            // as Quake's, `Progs::read`.
            packed_files: std::collections::BTreeSet::new(),
            seed: None,
            settings,
            // NET-6.11: QuakeSpasm's `-protocol`, which a later level's kept host overrides.
            protocol: self.protocol.version(),
            // QW-23.4: `-cheats`, which a later level's kept host overrides.
            cheats: if self.cheats {
                qs_sim::Cheats::Allowed
            } else {
                qs_sim::Cheats::Refused
            },
            // PHYS-13.13: the words `stuffcmds` reads.
            command_line: qs_sim::CommandLine::new(self.engine()),
            // NET-6.12: what the protocol the map is played under gives.
            room: None,
            maxplayers,
            profile: EngineProfile::for_opcodes(self.opcodes),
            opcodes: self.opcodes,
            // QW-15.3: `com_basedir`, `-basedir`'s or the current directory.
            basedir: self.base_dir_name(),
            // QW-18.2: `snap`'s uploads, on the disk under the working directory.
            files: qs_sim::Files::new(Rc::new(DiskFiles)),
            system: match self.opcodes {
                OpcodeSet::Game => Host::default(),
                OpcodeSet::Fteqw => Host::new(Rc::new(FteqwFolder::new(Rc::clone(search_path)))),
            },
            ..LoadOptions::default()
        })
    }

    /// Gives Quake's server map the visibility of an external `.vis` file, while `external_vis`
    /// is set (BSP-26.1). Answers with the file, when it was used, and what was printed.
    pub(super) fn use_external_vis(
        &self,
        world: &mut World,
        bsp: &Bsp<'_>,
        bsp_name: &str,
        (files, game_dir): (&GameFiles, &str),
    ) -> Result<VisSearch, Error> {
        let reads_vis = match self.definition {
            qc_progs::Game::Quake => bsp.version == BspVersion::Bsp29,
            qc_progs::Game::QuakeWorld | qc_progs::Game::Hexen2 => false,
        };
        if !reads_vis || world.setting("external_vis").is_none_or(|on| on == 0.0) {
            return Ok(VisSearch {
                file: None,
                printed: Vec::new(),
            });
        }
        let mut search = files.external_vis(bsp_name, game_dir);
        if let Some(file) = search.file.take() {
            let read = file.read();
            search.printed.extend(read.printed);
            if let Some(vis) = read.vis {
                let patched = bsp
                    .clone()
                    .with_external_vis(vis, BspLoader::default())
                    .map_err(|e| Error::Load(e.message(bsp_name)))?;
                world.use_map_bsp(&patched);
                search.file = Some(file);
            }
        }
        Ok(search)
    }
}

/// Spawns the map's entities and lets them settle. Answers with a spawn that a breakpoint of
/// `debugger` stopped, whose rest waits for the debugger (WORLD-9.7), and with the error the
/// QuakeC stopped it by, which leaves the level loaded with its server stopped (H2-26.8).
pub(super) fn spawn(
    world: &mut World,
    progs: &Progs<'_>,
    lines: &[i32],
    debugger: Option<Debugger>,
) -> Result<(Option<HeldSpawn>, Option<WorldError>), Error> {
    if let Some(debugger) = debugger {
        let held = HeldSpawn::spawn(world, progs, debugger)
            .map_err(|error| Error::Load(load_failure(lines, &error)))?;
        if let Some(held) = held {
            return Ok((Some(held), None));
        }
    } else if let Err(error) = world.spawn_map(progs) {
        return Ok((None, Some(error)));
    }
    Ok((None, world.settle(progs).err()))
}

/// Brings the player into the level just spawned: `save` is read over it (PHYS-10.5), or for
/// `arrival` the level `kept` as the player left it (H2-16.7), and the player connects. A
/// QuakeWorld player connects by its own client's messages instead (QW-21.16). Answers with the
/// error the QuakeC stopped the connection by.
pub(super) fn enter(
    world: &mut World,
    progs: &Progs<'_>,
    save: Option<&SaveGame>,
    arrival: Option<Arrival>,
    kept: Option<&SavedLevel>,
) -> Result<Option<WorldError>, Error> {
    if let Some(save) = save {
        world
            .restore(progs, save)
            .map_err(|e| Error::Load(e.to_string()))?;
    }
    if let Some(arrival) = arrival {
        world
            .arrive(progs, kept, arrival)
            .map_err(|e| Error::Load(e.to_string()))?;
    }
    Ok(match world.game() {
        qc_progs::Game::QuakeWorld => None,
        qc_progs::Game::Quake | qc_progs::Game::Hexen2 => world.connect(progs).err(),
    })
}

/// What a load `error` stopped by the QuakeC says: its message, then the function it stopped in
/// and, with the `.lno`'s `lines`, its file and line (BRIDGE-3.4), as a failed frame's
/// `qc/error` names them, so the IDE can say where a spawn function failed.
pub(crate) fn load_failure(lines: &[i32], error: &WorldError) -> String {
    let run = match error {
        WorldError::Spawn(LoadError::Run(run)) | WorldError::Frame(run) => run,
        WorldError::Spawn(LoadError::Spawn(_))
        | WorldError::Progs(_)
        | WorldError::MissingModel(_)
        | WorldError::Added(_)
        | WorldError::Hub(_) => {
            return error.to_string();
        }
    };
    let Some(inner) = run.trace.iter().find(|entry| entry.function > 0) else {
        return error.to_string();
    };
    let place = Location::of(inner, lines);
    // L-168: a message that ends its own line, as `objerror ("...\n")` does, keeps the place
    // on its line.
    let said = error.to_string();
    let said = said.trim_end();
    match place.source {
        Some((file, line)) if line > 0 && !file.is_empty() => {
            format!("{said}, in {} at {file}:{line}", place.function)
        }
        Some(_) | None => format!("{said}, in {}", place.function),
    }
}
