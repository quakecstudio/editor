// SPDX-License-Identifier: GPL-3.0-or-later

//! The command-line surface: `quakec-ide run <id> <params>`, one process a command, over the
//! project and the game it is given. Nothing carries from one call to the next.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::surface::{CallError, Surface};

/// How often a call still running is looked at.
const POLL: Duration = Duration::from_millis(20);
/// The exit code of a Rust program that panicked.
const PANICKED: i32 = 101;

/// `quakec-ide` run over one project and game, with a home folder of the run's own.
pub(crate) struct Cli {
    exe: PathBuf,
    project: PathBuf,
    game: PathBuf,
    home: PathBuf,
}

/// What a finished process wrote and how it ended.
pub(crate) struct Ran {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Ran {
    /// The process's end as a call's: its answer, a refusal, or a crash.
    fn answer(self) -> Result<Value, CallError> {
        if self.status.success() {
            return Ok(serde_json::from_str(&self.stdout).unwrap_or(Value::String(self.stdout)));
        }
        match self.status.code() {
            Some(PANICKED) | None => Err(CallError::Exited(format!(
                "{}: {}",
                self.status,
                self.stderr.trim()
            ))),
            Some(_) => Err(CallError::Refused(self.stderr.trim().to_owned())),
        }
    }
}

impl Cli {
    pub(crate) fn new(exe: &Path, project: &Path, game: &Path, home: &Path) -> Self {
        Self {
            exe: exe.to_path_buf(),
            project: project.to_path_buf(),
            game: game.to_path_buf(),
            home: home.to_path_buf(),
        }
    }

    /// Runs `quakec-ide` with `args` and waits at most `wait` for it to end.
    pub(crate) fn exec(&self, args: &[&str], wait: Duration) -> Result<Ran, CallError> {
        std::fs::create_dir_all(&self.home)
            .map_err(|e| CallError::Transport(format!("{}: {e}", self.home.display())))?;
        let mut child = Command::new(&self.exe)
            .args(args)
            .env("HOME", &self.home)
            .env("APPDATA", self.home.join("roaming"))
            .env("LOCALAPPDATA", self.home.join("local"))
            .env_remove("XDG_CACHE_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_STATE_HOME")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| CallError::Transport(format!("{}: {e}", self.exe.display())))?;
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let status = finish(&mut child, wait)?;
        Ok(Ran {
            status,
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        })
    }

    /// The commands `quakec-ide commands` lists.
    pub(crate) fn commands(&self, wait: Duration) -> Result<BTreeSet<String>, CallError> {
        let listed: Value = serde_json::from_str(&self.exec(&["commands"], wait)?.stdout)
            .map_err(|e| CallError::Transport(format!("quakec-ide commands: {e}")))?;
        Ok(listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|command| command.get("id").and_then(Value::as_str))
            .map(str::to_owned)
            .collect())
    }
}

/// Reads a pipe to its end on a thread of its own, so a full pipe never stops the process.
fn drain(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            let _read = pipe.read_to_string(&mut text);
        }
        text
    })
}

/// Waits up to `wait` for `child` to end; kills it when it does not.
fn finish(child: &mut Child, wait: Duration) -> Result<ExitStatus, CallError> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if started.elapsed() < wait => thread::sleep(POLL),
            Ok(None) => {
                let _killed = child.kill();
                let _reaped = child.wait();
                return Err(CallError::Timeout(wait));
            }
            Err(error) => return Err(CallError::Transport(error.to_string())),
        }
    }
}

impl Surface for Cli {
    fn call(&mut self, command: &str, params: Value, wait: Duration) -> Result<Value, CallError> {
        let params = params.to_string();
        let project = self.project.display().to_string();
        let game = self.game.display().to_string();
        self.exec(
            &[
                "run",
                command,
                &params,
                "--project",
                &project,
                "--game",
                &game,
            ],
            wait,
        )?
        .answer()
    }
}
