// SPDX-License-Identifier: GPL-3.0-or-later

//! A project played through the workbench's commands, on a game run headless in this process.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use qs_commands::{Precondition, Preconditions, Registry, Session};
use qs_engine::{Client, EmbeddedHost, LaunchError, LaunchSpec};
use qs_workbench::{
    Config, FsLoader, HasPreview, HasWorkbench, Preview, PreviewConfig, Workbench, register_preview,
};
use serde_json::Value;

use crate::PlayError;

/// How long the bridge's client waits for the game's socket, in tries and the pause between
/// them: a minute, as for the preview host's own process, since the game loads its whole map
/// before it listens.
const CONNECT_ATTEMPTS: u32 = 1200;
const CONNECT_PAUSE: Duration = Duration::from_millis(50);
/// The words that run the game headless over its bridge (`qs_game::Args`).
const HEADLESS: &str = "--headless";
const BRIDGE: &str = "-bridge";

/// What the workbench's commands run on: the workbench and its preview, as in the MCP server.
pub struct PlayContext {
    workbench: Workbench<FsLoader>,
    preview: Preview,
}

impl Preconditions for PlayContext {
    fn is_met(&self, precondition: Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl HasWorkbench for PlayContext {
    type Loader = FsLoader;

    fn workbench(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }
}

impl HasPreview for PlayContext {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<FsLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

impl qs_map_edit::HasMap for PlayContext {
    type Project = Workbench<FsLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut qs_map_edit::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

/// A project open in the workbench, its game played through the preview's commands.
pub struct Play {
    session: Session<PlayContext>,
}

impl Play {
    /// Opens the project at `project`, to play on the games `config` names.
    ///
    /// # Errors
    ///
    /// [`PlayError::Open`] when the project does not open, [`PlayError::Register`] when the
    /// commands cannot be registered.
    pub fn open(project: &Path, config: PreviewConfig) -> Result<Self, PlayError> {
        let mut workbench = Workbench::new(FsLoader, Config::default());
        workbench.open_project(project).map_err(PlayError::Open)?;
        let preview = Preview::with_embedded(config, Box::new(InProcess { game: None }));
        let mut registry = Registry::new();
        register_preview(&mut registry).map_err(PlayError::Register)?;
        Ok(Self {
            session: Session::new(PlayContext { workbench, preview }, registry),
        })
    }

    /// Runs the command `id` with `params`: its answer.
    ///
    /// # Errors
    ///
    /// [`PlayError::Command`] when it is refused or fails.
    pub fn call(&mut self, id: &'static str, params: Value) -> Result<Value, PlayError> {
        tracing::debug!(id, %params, "play");
        self.session
            .execute(id, params.clone())
            .map_err(|error| PlayError::Command { id, params, error })
    }
}

/// The game, run headless on a thread of this process over a socket of its own, as the app's
/// window runs it in its own process (ADR-0028).
struct InProcess {
    game: Option<JoinHandle<Result<(), qs_game::Error>>>,
}

impl InProcess {
    /// A socket no other game of this process listens on.
    fn socket() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "qs-play-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        if cfg!(windows) {
            PathBuf::from(format!(r"\\.\pipe\{name}"))
        } else {
            std::env::temp_dir().join(format!("{name}.sock"))
        }
    }
}

impl EmbeddedHost for InProcess {
    fn shows(&self) -> bool {
        true
    }

    fn start(&mut self, spec: &LaunchSpec, client_name: &str) -> Result<Client, LaunchError> {
        self.stop();
        let socket = Self::socket();
        let words: Vec<String> = spec
            .game_words()
            .into_iter()
            .map(|word| word.to_string_lossy().into_owned())
            .chain(spec.extra.iter().cloned())
            .chain([
                HEADLESS.to_owned(),
                BRIDGE.to_owned(),
                socket.to_string_lossy().into_owned(),
            ])
            .chain(spec.map.clone())
            .collect();
        let args = qs_game::Args::parse_words(words)
            .map_err(|error| LaunchError::Embedded(error.to_string()))?;
        let game = std::thread::spawn(move || args.run());
        // A game that stops before it listens says why, rather than the socket being waited on.
        let mut tries = 0;
        let mut client = loop {
            if game.is_finished() {
                let why = match game.join() {
                    Ok(Err(error)) => error.to_string(),
                    Ok(Ok(())) => "the game stopped before it listened".to_owned(),
                    Err(_) => "the game's thread panicked".to_owned(),
                };
                return Err(LaunchError::Embedded(why));
            }
            match Client::connect(&socket, 1, CONNECT_PAUSE) {
                Ok(client) => break client,
                Err(error) if tries >= CONNECT_ATTEMPTS => return Err(LaunchError::Bridge(error)),
                Err(_) => tries = tries.saturating_add(1),
            }
        };
        self.game = Some(game);
        client
            .initialize(client_name)
            .map_err(LaunchError::Bridge)?;
        Ok(client)
    }

    fn stop(&mut self) {
        // The preview has asked the game to shut down; one that has not stopped yet stops as
        // its bridge closes, so it is not waited for.
        if let Some(game) = self.game.take_if(|game| game.is_finished()) {
            match game.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, "the game stopped"),
                Err(_) => tracing::warn!("the game's thread panicked"),
            }
        }
        self.game = None;
    }
}
