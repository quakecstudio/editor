// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP surface: `quakec-ide mcp` over stdio, one JSON-RPC message a line (`docs/mcp.md`),
//! each tool call answered or given up after a time limit.

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::surface::{CallError, Surface};

/// The protocol version a legacy client opens with (`docs/mcp.md`, Protocol).
const LEGACY_VERSION: &str = "2025-11-25";

/// How long `initialize` may take: the server opens and checks the project first.
const OPEN_WAIT: Duration = Duration::from_secs(300);

/// What starts a server: the program and its arguments.
pub(crate) struct Launch<'a> {
    /// `quakec-ide`.
    pub(crate) exe: &'a Path,
    /// The project the server opens.
    pub(crate) project: &'a Path,
    /// The game folder it plays over.
    pub(crate) game: &'a Path,
    /// A folder the tools may write under besides the project.
    pub(crate) write: &'a Path,
    /// Where the server's stderr is kept.
    pub(crate) stderr: &'a Path,
    /// The home folder the server runs with, each platform's app folders under it
    /// (`qs-paths`), so its settings, cache and logs are the run's own and a command such as
    /// `settings.reset` never touches the user's.
    pub(crate) home: &'a Path,
    /// The running app's socket, when the tools run in its session (`--connect`) rather than
    /// in the server's own.
    pub(crate) connect: Option<&'a Path>,
}

/// A running `quakec-ide mcp`.
pub(crate) struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: u64,
    /// Every command called, for the report's list of what only the sweep touched.
    used: BTreeSet<String>,
}

impl Mcp {
    /// Starts the server and opens the session as a legacy client (`initialize`).
    pub(crate) fn start(launch: &Launch<'_>) -> Result<Self, CallError> {
        std::fs::create_dir_all(launch.home)
            .map_err(|e| CallError::Transport(format!("{}: {e}", launch.home.display())))?;
        let stderr = std::fs::File::create(launch.stderr)
            .map_err(|e| CallError::Transport(format!("{}: {e}", launch.stderr.display())))?;
        let mut command = Command::new(launch.exe);
        command.arg("mcp");
        if let Some(socket) = launch.connect {
            command.arg("--connect").arg(socket);
        }
        command.arg(launch.project).arg("--write").arg(launch.write);
        // The app's session plays over the install it chose; `--connect` takes no `--game`.
        if launch.connect.is_none() {
            command.arg("--game").arg(launch.game);
        }
        command.envs(super::home_vars(launch.home)).stderr(stderr);
        Self::open(command)
    }

    /// Starts the server `command` runs, its stderr as the command sets it, and opens the
    /// session as a legacy client (`initialize`).
    pub(crate) fn open(mut command: Command) -> Result<Self, CallError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| {
                CallError::Transport(format!("{}: {e}", command.get_program().display()))
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CallError::Transport("the server has no stdout".to_owned()))?;
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let mut mcp = Self {
            child,
            stdin,
            lines,
            next: 0,
            used: BTreeSet::new(),
        };
        mcp.request(
            "initialize",
            &json!({
                "protocolVersion": LEGACY_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "cargo-xtask-smoke", "version": "0" },
            }),
            OPEN_WAIT,
        )?;
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        Ok(mcp)
    }

    fn send(&mut self, message: &Value) -> Result<(), CallError> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| CallError::Transport("the server's stdin is closed".to_owned()))?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|e| CallError::Transport(format!("writing to the server: {e}")))
    }

    /// Sends a request and waits up to `wait` for its answer, skipping notifications.
    fn request(
        &mut self,
        method: &str,
        params: &Value,
        wait: Duration,
    ) -> Result<Value, CallError> {
        self.next = self.next.saturating_add(1);
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let line = match self.lines.recv_timeout(wait) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(CallError::Timeout(wait)),
                Err(RecvTimeoutError::Disconnected) => return Err(self.exited()),
            };
            let message: Value = serde_json::from_str(&line)
                .map_err(|e| CallError::Transport(format!("not JSON on stdout: {e}: {line}")))?;
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(CallError::Protocol(error.to_string()));
            }
            return message
                .get("result")
                .cloned()
                .ok_or_else(|| CallError::Transport(format!("an answer with no result: {line}")));
        }
    }

    /// The error for a server that has gone, with its exit status when it has one.
    fn exited(&mut self) -> CallError {
        let status = self
            .child
            .wait()
            .map_or_else(|e| e.to_string(), |status| status.to_string());
        CallError::Exited(status)
    }

    /// The tools the server offers, by name (`tools/list`).
    pub(crate) fn tools(&mut self) -> Result<BTreeSet<String>, CallError> {
        let listed = self.request("tools/list", &json!({}), OPEN_WAIT)?;
        Ok(listed
            .get("tools")
            .and_then(Value::as_array)
            .map_or_default(|tools| {
                tools
                    .iter()
                    .filter_map(|tool| tool.get("name").and_then(Value::as_str))
                    .map(str::to_owned)
                    .collect()
            }))
    }

    /// Every command called on this server.
    pub(crate) const fn used(&self) -> &BTreeSet<String> {
        &self.used
    }

    /// Closes stdin and waits for the server to stop, as a client that has gone does.
    pub(crate) fn stop(mut self) -> Result<(), CallError> {
        drop(self.stdin.take());
        let status = self
            .child
            .wait()
            .map_err(|e| CallError::Transport(format!("waiting for the server: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(CallError::Exited(status.to_string()))
        }
    }
}

impl Surface for Mcp {
    fn call(&mut self, command: &str, params: Value, wait: Duration) -> Result<Value, CallError> {
        self.used.insert(command.to_owned());
        let result = self.request(
            "tools/call",
            &json!({ "name": command, "arguments": params }),
            wait,
        )?;
        let text = || {
            result
                .get("content")
                .and_then(Value::as_array)
                .and_then(|content| content.first())
                .and_then(|block| block.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(CallError::answered(text()));
        }
        if let Some(structured) = result.get("structuredContent") {
            return Ok(structured.clone());
        }
        let text = text();
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if matches!(self.child.try_wait(), Ok(None)) {
            let _gone = self.child.kill();
            let _reaped = self.child.wait();
        }
    }
}
