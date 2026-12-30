// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_Init, CSQC_Shutdown, CSQC_Abort

//! The program that the first player's client runs in a game of FTEQW's engine, `csprogs.dat`:
//! its file, and what the client lends it (CSM-33).

#![expect(
    clippy::mem_forget,
    reason = "self_cell's macro forgets the owner it moved into the cell; the cell drops it"
)]

use core::error::Error;
use std::rc::Rc;

use qc_builtins::engine_state::{Cvars, Precache};
use qc_builtins::fte::system::Host;
use qc_builtins::info::InfoTable;
use qc_edict::FittedProgram;
use qc_progs::{Progs, ReadError, ReadOptions};
use qs_bsp::{Bsp, BspFormat, BspLoader, ConsolePrint};
use qs_client::{Client, Event, GameState, ProgramStart};
use qs_render::Palette;
use qs_sim::client_program::{
    Access, Beside, ClientDevices, ClientFrame, ClientProgram, ClientStart, Event as ProgramEvent,
    Hosting, Lent, Move, Packet, Playback, ProgramError, SentMoves,
};
use qs_sim::fteqw_network::ProgramRead;
use qs_sim::reading::Reader;
use qs_sim::{FteqwFolder, ModelFiles, UserCmd, World};
use qs_vfs::{StdFs, Vfs};

use crate::game::Game;

mod devices;
mod drawing;

use devices::HostDevices;
pub(crate) use drawing::ProgramDrawing;

/// The client's own program.
const CLIENT_FILE: &str = "csprogs.dat";
/// The one that a client which may cheat has beside it.
const ADDON_FILE: &str = "csaddon.dat";
/// The server's, which may have functions that draw a status bar.
const SERVER_FILE: &str = "progs.dat";
/// The place of the first player, whose program it is.
const SEAT: usize = 0;
/// The milliseconds of a second.
const MS: f32 = 1000.0;
/// What draws the game, as `CSQC_RendererRestarted` is told.
const RENDERER: &[u8] = b"wgpu";

self_cell::self_cell!(
    /// A program's file and the program read from it, which borrows the file's bytes.
    struct ProgramFile {
        owner: Vec<u8>,
        #[covariant]
        dependent: Progs,
    }
);

impl ProgramFile {
    fn read(bytes: Vec<u8>) -> Result<Self, ReadError> {
        Self::try_new(bytes, |bytes| {
            Progs::read_with(bytes, ReadOptions::UNCHECKED)
        })
    }
}

/// A program at work.
struct Running {
    file: ProgramFile,
    program: ClientProgram,
}

/// How the host stands to the client's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Health {
    Fine,
    /// The program failed, which ends the game.
    Failed,
}

/// The moves that the host has sent in Quake's and Hexen II's games.
#[derive(Clone, Debug, Default, PartialEq)]
struct HostMoves {
    /// `cl.movesequence`.
    next: i32,
    sent: Vec<SentMoves>,
}

impl HostMoves {
    /// `UPDATE_BACKUP`: how many are kept.
    const KEPT: usize = 64;

    fn keep(&mut self, sent: SentMoves) {
        self.next = sent.sequence.wrapping_add(1);
        if self.sent.len() >= Self::KEPT {
            self.sent.remove(0);
        }
        self.sent.push(sent);
    }

    /// The server is in this process, so it has answered each of them.
    fn show(&self, frame: &mut ClientFrame) {
        frame.sequence = self.next;
        frame.answered = self.next.wrapping_sub(1);
        self.sent.clone_into(&mut frame.sent);
    }
}

/// The first player's program, and what the client lends it.
pub(crate) struct LevelProgram {
    files: ModelFiles,
    system: Host,
    devices: Rc<HostDevices>,
    format: BspFormat,
    /// The game's settings, as they were when the host last lent them.
    settings: Cvars,
    pub(crate) frame: ClientFrame,
    running: Option<Running>,
    moves: HostMoves,
    /// What there is to print, by who sees it.
    printed: Vec<(ConsolePrint, Vec<u8>)>,
    /// A line that the program has not ended.
    unfinished: Vec<u8>,
    commands: Vec<u8>,
    health: Health,
}

impl LevelProgram {
    /// No program yet, in the game on `search_path`, whose maps are of `format` and whose
    /// pictures are in the colours of `palette`.
    pub(crate) fn new(
        search_path: &Rc<Vfs<StdFs>>,
        files: ModelFiles,
        format: BspFormat,
        palette: &Palette,
    ) -> Self {
        Self {
            files,
            system: Host::new(Rc::new(FteqwFolder::new(Rc::clone(search_path)))),
            devices: Rc::new(HostDevices::new(search_path, palette)),
            format,
            settings: Cvars::default(),
            frame: ClientFrame::default(),
            running: None,
            moves: HostMoves::default(),
            printed: Vec::new(),
            unfinished: Vec::new(),
            commands: Vec::new(),
            health: Health::Fine,
        }
    }

    /// Lends the program `world`'s settings and what `client` knows, until [`Self::end`].
    pub(crate) fn begin(&mut self, world: &World, client: &Client, playback: Playback) {
        copy_settings(world.settings(), &mut self.settings);
        self.frame.playback = playback;
        self.frame.hosting = match playback {
            Playback::Live if world.maxplayers().get() == 1 => Hosting::Alone,
            Playback::Live => Hosting::Shared,
            Playback::Demo | Playback::MultiView => Hosting::Elsewhere,
        };
        self.show(client);
    }

    /// Shows the program what `client` knows, and the moves that the host has sent for it.
    fn show(&mut self, client: &Client) {
        client.show_to_program(&mut self.frame);
        match client.game_state() {
            GameState::QuakeWorld(_) => {}
            GameState::Quake | GameState::Hexen2(_) => self.moves.show(&mut self.frame),
        }
    }

    /// Ends what [`Self::begin`] began: `game` has the settings that the program changed, prints
    /// what it printed and runs its commands. A program that failed ends the game.
    pub(crate) fn end(&mut self, game: &mut Game) {
        self.gather();
        copy_settings(&self.settings, game.world_mut().settings_mut());
        for (print, text) in self.printed.drain(..) {
            game.console_print((print, String::from_utf8_lossy(&text).into_owned()));
        }
        let commands = core::mem::take(&mut self.commands);
        if !commands.is_empty() {
            game.world_mut()
                .stuff_text(qs_sim::ClientId::FIRST, &commands);
        }
        match core::mem::replace(&mut self.health, Health::Fine) {
            Health::Fine => {}
            Health::Failed => game.shut_down_server(),
        }
    }

    /// `CSQC_Init`: starts the program of the level that `client` has come to (CSM-33.1).
    pub(crate) fn start(&mut self, client: &Client) -> ProgramStart {
        self.shut_down();
        self.show(client);
        self.devices.follow(&self.settings);
        match self.load(client) {
            Ok(Some(running)) => {
                self.running = Some(running);
                self.note(ConsolePrint::Developer, "Loaded csqc\n");
                ProgramStart::Runs
            }
            Ok(None) => ProgramStart::Missing,
            Err(error) => {
                self.fail(&*error);
                ProgramStart::Missing
            }
        }
    }

    /// The program of the level, started; `None` when it has none.
    fn load(&mut self, client: &Client) -> Result<Option<Running>, Box<dyn Error>> {
        let found = |name: &str| (self.files)(name);
        let own = found(CLIENT_FILE);
        if self
            .settings
            .value("cl_nocsqc")
            .is_some_and(|value| value != 0.0)
        {
            if own.is_some() {
                let line = "^&E0Server is using csqc, but its disabled via cl_nocsqc\n";
                self.note(ConsolePrint::Always, line);
            }
            return Ok(None);
        }
        let has_addon = self.may_cheat();
        let (name, bytes, access, beside) = match (own, has_addon.then(|| found(ADDON_FILE))) {
            (Some(own), Some(_)) => (CLIENT_FILE, own, Access::Game, Beside::Addon),
            (Some(own), None) => (CLIENT_FILE, own, Access::Game, Beside::Nothing),
            (None, Some(Some(addon))) => (ADDON_FILE, addon, Access::Game, Beside::Nothing),
            (None, Some(None) | None) => match found(SERVER_FILE) {
                Some(servers) => (SERVER_FILE, servers, Access::HudOnly, Beside::Nothing),
                None => return Ok(None),
            },
        };
        if !has_addon {
            let line = "skipping csaddon.dat due to cheat restrictions\n";
            self.note(ConsolePrint::Developer, line);
        }
        let read = Progs::read_with(&bytes, ReadOptions::UNCHECKED)?;
        let fitted = FittedProgram::new(&read)?;
        for warning in fitted.warnings() {
            self.printed.push((ConsolePrint::Always, warning.clone()));
        }
        let file = ProgramFile::read(fitted.bytes().to_vec())?;

        let Some(names) = client.level_names() else {
            return Ok(None);
        };
        match (access, name) {
            (Access::HudOnly, _) => {}
            (Access::Game, ADDON_FILE) => {
                self.note(ConsolePrint::Developer, "loaded csaddon.dat...\n");
            }
            (Access::Game, _) => self.note(ConsolePrint::Developer, "Loaded csprogs.dat\n"),
        }
        let world = names.models.get(1).map_or("", String::as_str);
        let map = world
            .strip_prefix("maps/")
            .and_then(|name| name.strip_suffix(".bsp"))
            .unwrap_or(world);
        let map_bytes = (self.files)(world).unwrap_or_default();
        let bsp = Bsp::read_format(&map_bytes, BspLoader::default(), self.format, &[])?;
        let effects: Vec<String> = names
            .effects
            .iter()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect();
        let started = ClientProgram::start(
            file.borrow_dependent(),
            ClientStart {
                map,
                level_name: names.level,
                bsp: &bsp,
                model_names: names.models,
                sound_names: names.sounds,
                effect_names: &effects,
                devices: ClientDevices::new(Rc::<HostDevices>::clone(&self.devices)),
                models: Rc::clone(&self.files),
                system: self.system.clone(),
                access,
                beside,
                renderer: RENDERER,
            },
            &mut Lent {
                frame: &mut self.frame,
                settings: &mut self.settings,
            },
        );
        match started {
            Ok(program) => {
                match access {
                    Access::HudOnly => {
                        self.note(ConsolePrint::Developer, "Loaded [csqc]progs.dat\n");
                    }
                    Access::Game => {}
                }
                Ok(Some(Running { file, program }))
            }
            Err(error) => {
                self.print(&error.printed);
                match error.error {
                    // The server's program is only the client's when it has such functions.
                    without @ ProgramError::NoHud => {
                        self.note(ConsolePrint::Developer, &format!("{without}\n"));
                        Ok(None)
                    }
                    error @ (ProgramError::Machine(_)
                    | ProgramError::Run(_)
                    | ProgramError::NoEvents(_)
                    | ProgramError::NoEntities
                    | ProgramError::RemovesWorld
                    | ProgramError::NoMenus
                    | ProgramError::NotMenu) => Err(error.into()),
                }
            }
        }
    }

    /// `csqc_singlecheats`: whether the client may cheat.
    fn may_cheat(&self) -> bool {
        match self.frame.playback {
            Playback::Demo | Playback::MultiView => return true,
            Playback::Live => {}
        }
        let told = self
            .settings
            .info()
            .blob_for_key(InfoTable::Server, b"*cheats");
        let told = told.unwrap_or_default();
        if told.is_empty() {
            return self.frame.hosting == Hosting::Alone;
        }
        told.eq_ignore_ascii_case(b"on") || qs_sim::atoi(&told) != 0
    }

    /// `CSQC_Shutdown`: the level's program ends.
    pub(crate) fn shut_down(&mut self) {
        let _told = self.call(|program, progs, lent| Ok(program.shut_down(progs, lent)?));
        self.gather();
        self.running = None;
    }

    /// Runs `body` on the program, when there is one that runs. One that fails is gone.
    pub(crate) fn call<T>(
        &mut self,
        body: impl FnOnce(&mut ClientProgram, &Progs<'_>, &mut Lent<'_>) -> Result<T, ProgramError>,
    ) -> Option<T> {
        let running = self.running.as_mut()?;
        let mut lent = Lent {
            frame: &mut self.frame,
            settings: &mut self.settings,
        };
        let done = body(
            &mut running.program,
            running.file.borrow_dependent(),
            &mut lent,
        );
        match done {
            Ok(done) => Some(done),
            Err(error) => {
                self.gather();
                self.running = None;
                self.fail(&error);
                None
            }
        }
    }

    /// Has the program read its part of a message.
    pub(crate) fn read(
        &mut self,
        client: &Client,
        message: &mut Reader<'_>,
        packet: Packet,
    ) -> ProgramRead {
        if std::env::var_os("DBGD").is_some() {
            eprintln!("DBG read {packet:?}");
        } // DBGTMP
        client.show_clocks_to_program(&mut self.frame);
        match self.call(|program, progs, lent| program.read(progs, lent, message, packet)) {
            Some(true) => ProgramRead::Taken,
            Some(false) => ProgramRead::Declined,
            None => ProgramRead::NoProgram,
        }
    }

    /// `CSQC_Input_Frame`: what the player asks for once the program has seen `asked`.
    pub(crate) fn change_move(&mut self, client: &Client, asked: Move) -> Move {
        self.show(client);
        self.frame.sequence = asked.sequence;
        self.call(|program, progs, lent| Ok(program.change_move(progs, lent, (SEAT, asked))?))
            .unwrap_or(asked)
    }

    /// The same of `input`, a move of `seconds`, in a game whose moves the host sends itself.
    pub(crate) fn change_input(&mut self, client: &Client, seconds: f32, input: &mut UserCmd) {
        if self.running.is_none() {
            return;
        }
        let sequence = self.moves.next;
        let asked = Move::of_input(sequence, seconds * MS, input);
        let changed = self.change_move(client, asked);
        if changed != asked {
            changed.change_input(input);
        }
        self.moves.keep(SentMoves {
            sequence,
            sent_at: self.frame.now,
            moves: vec![changed],
        });
    }

    /// Tells the program of `event`; whether the program has seen to it.
    pub(crate) fn tell(&mut self, client: &Client, event: ProgramEvent<'_>) -> bool {
        client.show_clocks_to_program(&mut self.frame);
        self.call(|program, progs, lent| Ok(program.tell(progs, lent, event)?))
            .unwrap_or(false)
    }

    /// Tells the program of the names among `events` that the server gave during the level.
    pub(crate) fn learn(&mut self, events: &[Event]) {
        let Some(Running { program, .. }) = &mut self.running else {
            return;
        };
        for event in events {
            match event {
                Event::PrecacheModel { number, name } => {
                    program.learn(Precache::Model, *number, name);
                }
                Event::PrecacheSound { number, name } => {
                    program.learn(Precache::Sound, *number, name);
                }
                Event::PrecacheEffect { number, name } => program.learn_effect(*number, name),
                _ => {}
            }
        }
    }

    /// `CSQC_Abort`: `error` ends the program and the game.
    fn fail(&mut self, error: &dyn Error) {
        let line = format!("CSQC_Abort: {error}\nShutting down csqc\n");
        self.note(ConsolePrint::Always, &line);
        self.health = Health::Failed;
    }

    fn note(&mut self, print: ConsolePrint, line: &str) {
        self.printed.push((print, line.as_bytes().to_vec()));
    }

    /// Takes what the program has printed and the commands it has given.
    fn gather(&mut self) {
        let Some(Running { program, .. }) = &mut self.running else {
            return;
        };
        let printed = program.take_console();
        self.commands.extend(program.take_commands());
        self.print(&printed);
    }

    /// Keeps the lines that `text` ends, and the rest until it has ended.
    fn print(&mut self, text: &[u8]) {
        self.unfinished.extend_from_slice(text);
        while let Some(end) = self.unfinished.iter().position(|&byte| byte == b'\n') {
            let line = self.unfinished.drain(..=end).collect();
            self.printed.push((ConsolePrint::Always, line));
        }
    }
}

/// Copies the settings of `from` to `to` when they differ. Each is only ever changed while the
/// other stands still.
fn copy_settings(from: &Cvars, to: &mut Cvars) {
    let is_same = from.all_sets() == to.all_sets()
        && from.all().len() == to.all().len()
        && from.info() == to.info();
    if !is_same {
        to.clone_from(from);
    }
}
