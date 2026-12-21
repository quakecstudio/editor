// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's socket surface: the desktop app started on screen with a home folder of the run's
//! own, and its commands run over the local socket it serves (`qs_commands::remote`, AGT-7),
//! as `quakec-ide mcp --connect` runs them. The window opens on the user's screen, so this
//! surface runs only with `--on-screen`.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use qs_commands::remote::Client;
use serde_json::Value;

use super::surface::{CallError, Surface};

/// How long the app may take to open its window and serve its socket.
const OPEN_WAIT: Duration = Duration::from_secs(120);
/// How often the socket is tried while the app opens.
const POLL: Duration = Duration::from_millis(200);

/// One request to the thread that holds the connection.
type Ask = (String, Value);
/// What the connection answered: the command's output or its refusal, or why the connection
/// failed.
type Told = Result<Result<Value, String>, String>;

/// The desktop app, running, and the connection to its socket.
pub(crate) struct Socket {
    app: Child,
    asks: Sender<Ask>,
    told: Receiver<Told>,
    commands: BTreeSet<String>,
    socket: PathBuf,
}

impl Socket {
    /// Starts `app` on `project` with `home` as its home folder, and connects to its socket.
    pub(crate) fn start(app: &Path, project: &Path, home: &Path) -> Result<Self, CallError> {
        let transport = |e: std::io::Error| CallError::Transport(e.to_string());
        std::fs::create_dir_all(home).map_err(transport)?;
        let log = File::create(home.join("app.log")).map_err(transport)?;
        let child = Command::new(app)
            .arg(project)
            .env("HOME", home)
            .env("APPDATA", home.join("roaming"))
            .env("LOCALAPPDATA", home.join("local"))
            .env_remove("XDG_CACHE_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_STATE_HOME")
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(transport)?)
            .stderr(log)
            .spawn()
            .map_err(|e| CallError::Transport(format!("{}: {e}", app.display())))?;
        let socket = app_dirs(home)?.app_socket().to_path_buf();
        let mut socket_app = Self {
            app: child,
            asks: mpsc::channel().0,
            told: mpsc::channel().1,
            commands: BTreeSet::new(),
            socket: socket.clone(),
        };
        let mut client = socket_app.connect(&socket)?;
        socket_app.commands = client
            .commands()
            .map_err(|e| CallError::Transport(e.to_string()))?
            .iter()
            .map(|described| described.id().to_owned())
            .collect();
        let (asks, asked) = mpsc::channel::<Ask>();
        let (tell, told) = mpsc::channel::<Told>();
        thread::spawn(move || {
            for (id, params) in asked {
                let answer = client.execute(&id, params).map_err(|e| e.to_string());
                if tell.send(answer).is_err() {
                    break;
                }
            }
        });
        socket_app.asks = asks;
        socket_app.told = told;
        Ok(socket_app)
    }

    /// Connects once the app serves `socket`, while the app still runs.
    fn connect(&mut self, socket: &Path) -> Result<Client, CallError> {
        let started = Instant::now();
        loop {
            if let Ok(client) = Client::connect(socket) {
                return Ok(client);
            }
            if let Ok(Some(status)) = self.app.try_wait() {
                return Err(CallError::Exited(status.to_string()));
            }
            if started.elapsed() > OPEN_WAIT {
                return Err(CallError::Timeout(OPEN_WAIT));
            }
            thread::sleep(POLL);
        }
    }

    /// The socket the app serves, for `quakec-ide mcp --connect`.
    pub(crate) fn path(&self) -> &Path {
        &self.socket
    }

    /// The commands the app serves.
    pub(crate) const fn commands(&self) -> &BTreeSet<String> {
        &self.commands
    }
}

/// The app's folders when it runs with `home` as its home folder, as `start` runs it.
fn app_dirs(home: &Path) -> Result<qs_paths::AppDirs, CallError> {
    let home = home.as_os_str().to_owned();
    qs_paths::Platform::current()
        .dirs(|name| match name {
            "HOME" => Some(home.clone()),
            "APPDATA" => Some(PathBuf::from(&home).join("roaming").into_os_string()),
            "LOCALAPPDATA" => Some(PathBuf::from(&home).join("local").into_os_string()),
            _ => None,
        })
        .map_err(|e| CallError::Transport(e.to_string()))
}

impl Surface for Socket {
    fn call(&mut self, command: &str, params: Value, wait: Duration) -> Result<Value, CallError> {
        self.asks
            .send((command.to_owned(), params))
            .map_err(|_| CallError::Transport("the connection's thread stopped".to_owned()))?;
        match self.told.recv_timeout(wait) {
            Ok(Ok(Ok(output))) => Ok(output),
            Ok(Ok(Err(why))) => Err(CallError::Refused(why)),
            Ok(Err(why)) => match self.app.try_wait() {
                Ok(Some(status)) => Err(CallError::Exited(status.to_string())),
                _ => Err(CallError::Transport(why)),
            },
            Err(RecvTimeoutError::Timeout) => Err(CallError::Timeout(wait)),
            Err(RecvTimeoutError::Disconnected) => Err(CallError::Transport(
                "the connection's thread stopped".to_owned(),
            )),
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _killed = self.app.kill();
        let _reaped = self.app.wait();
    }
}
