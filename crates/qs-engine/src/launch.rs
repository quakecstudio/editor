// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the preview host and starting it (ADR-0005, ADR-0008): the binary shipped beside
//! the app, or a path the user set, never downloaded; launched with `-basedir <run root>
//! -game <mod>`, `-kpf` where the run root cannot link the file, and `-bridge <socket>`.

use std::fmt;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::Duration;

use qc_progs::GameProfile;

use crate::client::{Client, ClientError};
use crate::run_root::RunRoot;

/// The preview host's executable name.
const HOST_NAME: &str = "quakec-engine";
/// What the host puts before the error it stops with, on its last line (`apps/quakec-engine`).
const HOST_ERROR_PREFIX: &str = "quakec-engine: ";

/// How often, and how far apart, the client tries the host's socket while it starts: for a
/// minute, since the host loads the whole map before it listens.
const CONNECT_ATTEMPTS: u32 = 1200;
const CONNECT_PAUSE: Duration = Duration::from_millis(50);
/// How many pauses a host that closed its bridge on `initialize` is waited for to stop, five
/// seconds (CLIENT-12.4): it closes the bridge only as it exits.
const STOP_ATTEMPTS: u32 = 100;

/// What to launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    /// The preview host's executable ([`locate_host`]).
    pub host: PathBuf,
    /// The run root to play in.
    pub run_root: RunRoot,
    /// The map to start on, the host's own default when `None`.
    pub map: Option<String>,
    /// Where the host listens for the bridge (BRIDGE-1.1).
    pub socket: PathBuf,
    /// Further words of the host's command line, such as `--nosound`.
    pub extra: Vec<String>,
}

/// A host that is running, and the client connected to it. The caller owns the process: it
/// sends `shutdown` and waits for it, or kills it.
pub struct Running {
    /// The host's process.
    pub child: Child,
    /// The bridge, initialized.
    pub client: Client,
}

/// A host the app runs in its own process, in its own window (ADR-0028), in place of the
/// preview host's process: the embedded game view. The app's top layer implements it; the
/// layers below start and stop the game through it and speak the same bridge to it.
pub trait EmbeddedHost {
    /// Whether the app shows the game in its own window now: it has a device to draw on, and
    /// its layout puts the game there.
    fn shows(&self) -> bool;

    /// Starts the game `spec` describes, its host and socket aside, and gives the bridge's
    /// client, initialized as `client_name`.
    ///
    /// # Errors
    ///
    /// [`LaunchError::Embedded`] when the game does not load, [`LaunchError::Bridge`] when its
    /// bridge does not initialize.
    fn start(&mut self, spec: &LaunchSpec, client_name: &str) -> Result<Client, LaunchError>;

    /// Stops the game the last [`EmbeddedHost::start`] made, if it still runs.
    fn stop(&mut self);
}

/// Why the host did not start or connect.
#[derive(Debug)]
pub enum LaunchError {
    /// No preview host at the configured path, or beside the app.
    NotFound(PathBuf),
    /// The process did not start.
    Spawn(std::io::Error),
    /// The host stopped before its bridge connected.
    Exited {
        /// Its status.
        status: ExitStatus,
        /// The error it said it stopped with, its last line on its error output; `None` when
        /// it said nothing.
        said: Option<String>,
    },
    /// The bridge did not connect or initialize.
    Bridge(ClientError),
    /// The game did not start in the app's own process (ADR-0028), with why.
    Embedded(String),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(f, "no preview host at {}", path.display()),
            Self::Spawn(error) => write!(f, "the preview host did not start: {error}"),
            Self::Exited {
                said: Some(said), ..
            } => write!(f, "the preview host stopped as it started: {said}"),
            Self::Exited { status, said: None } => {
                write!(f, "the preview host stopped as it started: {status}")
            }
            Self::Bridge(error) => write!(f, "{error}"),
            Self::Embedded(why) => write!(f, "the game did not start: {why}"),
        }
    }
}

impl std::error::Error for LaunchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) => Some(error),
            Self::Bridge(error) => Some(error),
            Self::NotFound(_) | Self::Exited { .. } | Self::Embedded(_) => None,
        }
    }
}

/// The preview host's executable: `configured` when given, else the one beside `app`, the
/// running app's executable (inside the macOS bundle, `Contents/MacOS`, P4-18). A link to the
/// app, as the macOS package puts in `/usr/local/bin`, is followed first, so the host is the
/// one beside the real executable.
///
/// # Errors
///
/// [`LaunchError::NotFound`] when there is no file there.
pub fn locate_host(configured: Option<&Path>, app: &Path) -> Result<PathBuf, LaunchError> {
    let path = match configured {
        Some(path) => path.to_path_buf(),
        None => std::fs::canonicalize(app)
            .unwrap_or_else(|_| app.to_path_buf())
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!("{HOST_NAME}{}", std::env::consts::EXE_SUFFIX)),
    };
    if path.is_file() {
        Ok(path)
    } else {
        Err(LaunchError::NotFound(path))
    }
}

impl LaunchSpec {
    /// The extra word that runs the host with no window and no sound, its frames drawn
    /// offscreen for a screenshot.
    pub const HEADLESS: &'static str = "--headless";
    /// The extra word, followed by a game's name (`quake`, `quakeworld` or `hexen2`), that
    /// plays that game (QW-1.2, H2-1).
    pub const DEFINITION: &'static str = "--definition";
    /// The extra word, followed by an engine's id such as `fteqw`, that plays the game as that
    /// engine (ENGT-3.16).
    pub const ENGINE: &'static str = "--engine";
    /// The extra word that starts the game paused, before a frame runs after the map loads.
    pub const PAUSED: &'static str = "--paused";

    /// The extra words that play `profile`'s game as its engine (ENGT-3.16).
    #[must_use]
    pub fn profile_words(profile: GameProfile) -> [String; 4] {
        [
            Self::DEFINITION,
            profile.game().name(),
            Self::ENGINE,
            profile.engine().id(),
        ]
        .map(str::to_owned)
    }

    /// The command that starts the host (ADR-0008): `-basedir`, `-game` when there is a mod,
    /// `-kpf` when the run root passes the file, `-bridge`, then the extra words and the map.
    #[must_use]
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.host);
        command.args(self.game_words());
        command.arg("-bridge").arg(&self.socket);
        command.args(&self.extra);
        if let Some(map) = &self.map {
            command.arg(map);
        }
        command
    }

    /// The words that name the game to play (ADR-0008): `-basedir`, the run root's game words
    /// ([`RunRoot::game_words`]), and `-kpf` when the run root passes the file.
    #[must_use]
    pub fn game_words(&self) -> Vec<std::ffi::OsString> {
        let mut words: Vec<std::ffi::OsString> =
            vec!["-basedir".into(), self.run_root.path.clone().into()];
        words.extend(self.run_root.game_words().into_iter().map(Into::into));
        if let Some(kpf) = &self.run_root.kpf {
            words.extend(["-kpf".into(), kpf.clone().into()]);
        }
        words
    }

    /// Starts the host and connects to its bridge, initialized as `client_name`.
    ///
    /// # Errors
    ///
    /// [`LaunchError`] when the process does not start or the bridge does not connect; a host
    /// that started is stopped again.
    pub fn launch(&self, client_name: &str) -> Result<Running, LaunchError> {
        let mut command = self.command();
        command.stderr(Stdio::piped());
        let mut child = command.spawn().map_err(LaunchError::Spawn)?;
        let said = child.stderr.take().map(relay);
        match connect(&mut child, &self.socket, client_name) {
            Ok(client) => Ok(Running { child, client }),
            Err(LaunchError::Exited { status, .. }) => {
                // The host has exited, so its error output ends and what it said is whole.
                let said = said.and_then(|relay| relay.join().ok()).flatten();
                Err(LaunchError::Exited { status, said })
            }
            Err(error) => {
                // The host is of no use without its bridge; it is waited for, so it leaves no
                // process behind.
                if let Err(kill) = child.kill().and_then(|()| child.wait().map(drop)) {
                    tracing::warn!(%kill, "the preview host could not be stopped");
                }
                Err(error)
            }
        }
    }
}

/// Passes the host's error output on to the app's, line by line, as when it was inherited,
/// and gives, once it ends, what the host said last: its last line that is not blank, without
/// the [`HOST_ERROR_PREFIX`] the host puts before the error it stops with. Each line is read
/// as bytes, so text that is not UTF-8 is passed on and the pipe is read to its end.
fn relay(stderr: ChildStderr) -> JoinHandle<Option<String>> {
    std::thread::spawn(move || {
        let mut said = None;
        let mut out = std::io::stderr();
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if out.write_all(&line).is_err() {
                tracing::debug!("the preview host's error output could not be passed on");
            }
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end();
            if !text.trim().is_empty() {
                let error = text.strip_prefix(HOST_ERROR_PREFIX).unwrap_or(text);
                said = Some(error.to_owned());
            }
        }
        said
    })
}

/// Connects to the host `child` starts at `socket` and initializes the bridge, trying while
/// the host runs; a host that stops first is [`LaunchError::Exited`].
fn connect(child: &mut Child, socket: &Path, client_name: &str) -> Result<Client, LaunchError> {
    let mut last = ClientError::Timeout;
    for _ in 0..CONNECT_ATTEMPTS {
        if let Some(status) = child.try_wait().map_err(LaunchError::Spawn)? {
            return Err(LaunchError::Exited { status, said: None });
        }
        match Client::connect(socket, 1, Duration::ZERO) {
            Ok(mut client) => {
                return match client.initialize(client_name) {
                    Ok(_) => Ok(client),
                    // CLIENT-12.4: a host whose game could not start closes the bridge and
                    // stops, saying why; any other failure is the bridge's, at once.
                    Err(error) => Err(match error {
                        ClientError::Closed => {
                            stopped(child).unwrap_or(LaunchError::Bridge(ClientError::Closed))
                        }
                        ClientError::Io(_)
                        | ClientError::Rpc { .. }
                        | ClientError::Unsupported(_)
                        | ClientError::Timeout
                        | ClientError::NotAnswering
                        | ClientError::Unreadable(_) => LaunchError::Bridge(error),
                    }),
                };
            }
            Err(error) => last = error,
        }
        std::thread::sleep(CONNECT_PAUSE);
    }
    Err(LaunchError::Bridge(last))
}

/// [`LaunchError::Exited`] once `child` has stopped, waiting up to [`STOP_ATTEMPTS`] pauses;
/// `None` while it still runs, which the caller then stops.
pub(crate) fn stopped(child: &mut Child) -> Option<LaunchError> {
    for _ in 0..STOP_ATTEMPTS {
        match child.try_wait() {
            Ok(Some(status)) => return Some(LaunchError::Exited { status, said: None }),
            Ok(None) => std::thread::sleep(CONNECT_PAUSE),
            Err(error) => return Some(LaunchError::Spawn(error)),
        }
    }
    None
}
