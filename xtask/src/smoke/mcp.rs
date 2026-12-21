// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP surface: `quakec-ide mcp` over stdio, one JSON-RPC message a line (`docs/mcp.md`),
//! each tool call answered or given up after a time limit.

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
}

/// A running `quakec-ide mcp`.
pub(crate) struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: u64,
}

impl Mcp {
    /// Starts the server and opens the session as a legacy client (`initialize`).
    pub(crate) fn start(launch: &Launch<'_>) -> Result<Self, CallError> {
        let stderr = std::fs::File::create(launch.stderr)
            .map_err(|e| CallError::Transport(format!("{}: {e}", launch.stderr.display())))?;
        let mut child = Command::new(launch.exe)
            .arg("mcp")
            .arg(launch.project)
            .arg("--write")
            .arg(launch.write)
            .arg("--game")
            .arg(launch.game)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|e| CallError::Transport(format!("{}: {e}", launch.exe.display())))?;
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
            return Err(CallError::Refused(text()));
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
