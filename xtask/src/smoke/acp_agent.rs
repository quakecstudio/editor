// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke test's stub agent (`cargo xtask smoke-agent`): an agent of the Agent Client
//! Protocol that runs a fixed script instead of a model, so the agent journey checks the IDE's
//! side of the protocol and its tools without a model or an account. It speaks ACP version 1
//! on its standard input and output, one message a line (`specs/acp/v1/`). Each prompt turn
//! does these in order:
//!
//! 1. It reads `progs.src` through the client (`fs/read_text_file`).
//! 2. It asks permission to write a note (`session/request_permission`).
//! 3. When allowed, it writes the note through the client (`fs/write_text_file`): the lines of
//!    `progs.src` it read, so the journey can tell the read and the write both arrived.
//! 4. It starts the first MCP server `session/new` handed it and runs [`SCRIPT`]'s commands,
//!    each reported as a tool call with its result.
//! 5. It says what the compile found and ends the turn.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use super::mcp::Mcp;
use super::surface::Surface;

/// The protocol version spoken (`initialization.mdx`).
const PROTOCOL_VERSION: u64 = 1;
/// JSON-RPC's "Method not found" (JSON-RPC 2.0, section 5.1).
const METHOD_NOT_FOUND: i64 = -32601;
/// The session this agent makes; it makes one.
const SESSION: &str = "smoke";
/// The file read through the client.
const READ: &str = "progs.src";
/// The note written through the client, in the session's folder.
pub(crate) const NOTE: &str = "smoke-agent.txt";
/// The permission option that allows the write, and the one that refuses it.
const ALLOW: &str = "allow";
const REJECT: &str = "reject";
/// How long one command may take: `map.compile` runs the whole compile.
const WAIT: Duration = Duration::from_secs(900);
/// The commands the turn runs, in order, each with its parameters; `preview.play` is given the
/// map `map.generate` answered with.
pub(crate) const SCRIPT: [&str; 4] = [
    "map.generate",
    "map.compile",
    "preview.play",
    "preview.stop",
];

/// Runs the agent until its input closes.
pub(crate) fn main() -> Result<bool, String> {
    let mut agent = Stub {
        input: std::io::stdin().lock(),
        next: 0,
        cwd: PathBuf::new(),
        servers: Vec::new(),
    };
    while let Some(message) = agent.read()? {
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => answer(
                &id,
                &json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "agentCapabilities": {},
                    "agentInfo": { "name": "smoke-agent", "version": "0" },
                }),
            )?,
            Some("session/new") => {
                agent.cwd = params
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map_or_default(PathBuf::from);
                agent.servers = params
                    .get("mcpServers")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                answer(&id, &json!({ "sessionId": SESSION }))?;
            }
            Some("session/prompt") => {
                agent.turn()?;
                answer(&id, &json!({ "stopReason": "end_turn" }))?;
            }
            Some(_) => write(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": METHOD_NOT_FOUND, "message": "Method not found" },
            }))?,
            None => {}
        }
    }
    Ok(true)
}

/// Writes `message` as one line of standard output.
fn write(message: &Value) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("writing to the client: {e}"))
}

/// Answers the client's request `id` with `result`.
fn answer(id: &Value, result: &Value) -> Result<(), String> {
    write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Sends `update` to the client as a `session/update` notification.
fn update(update: &Value) -> Result<(), String> {
    write(&json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": { "sessionId": SESSION, "update": update },
    }))
}

/// The agent's state: its input, its requests' ids, and the session's folder and servers.
struct Stub<R> {
    input: R,
    next: u64,
    cwd: PathBuf,
    servers: Vec<Value>,
}

impl<R: std::io::BufRead> Stub<R> {
    /// The next message from the client; `None` when its input has closed.
    fn read(&mut self) -> Result<Option<Value>, String> {
        let mut line = String::new();
        let read = self
            .input
            .read_line(&mut line)
            .map_err(|e| format!("reading from the client: {e}"))?;
        if read == 0 {
            return Ok(None);
        }
        serde_json::from_str(line.trim_end())
            .map(Some)
            .map_err(|e| format!("not a message: {e}: {line}"))
    }

    /// Sends the request `method` to the client and waits for its answer.
    fn ask(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.next = self.next.saturating_add(1);
        let id = self.next;
        write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let message = self
                .read()?
                .ok_or_else(|| format!("the client went away before answering {method}"))?;
            if message.get("method").is_some() || message.get("id") != Some(&json!(id)) {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(format!("{method} refused: {error}"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// One prompt turn, as the module says.
    fn turn(&mut self) -> Result<(), String> {
        let read = self.ask(
            "fs/read_text_file",
            &json!({ "sessionId": SESSION, "path": self.cwd.join(READ) }),
        )?;
        let text = read
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let asked = self.ask(
            "session/request_permission",
            &json!({
                "sessionId": SESSION,
                "toolCall": {
                    "toolCallId": "note",
                    "title": format!("Write {NOTE}"),
                    "kind": "edit",
                    "status": "pending",
                },
                "options": [
                    { "optionId": ALLOW, "name": "Allow", "kind": "allow_once" },
                    { "optionId": REJECT, "name": "Reject", "kind": "reject_once" },
                ],
            }),
        )?;
        let allowed = asked.pointer("/outcome/optionId").and_then(Value::as_str) == Some(ALLOW);
        if allowed {
            self.ask(
                "fs/write_text_file",
                &json!({
                    "sessionId": SESSION,
                    "path": self.cwd.join(NOTE),
                    "content": format!("{} lines in {READ}\n", text.lines().count()),
                }),
            )?;
        }
        let said = match self.servers.first() {
            Some(server) => run_script(server, &self.cwd)?,
            None => "no MCP server was handed to the session".to_owned(),
        };
        update(&json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": said },
        }))
    }
}

/// The program, arguments and environment of an MCP server as `session/new` gives it
/// (`McpServerStdio`).
fn command_of(server: &Value, cwd: &Path) -> Command {
    let mut command = Command::new(
        server
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    let args = server.get("args").and_then(Value::as_array);
    command.args(args.into_iter().flatten().filter_map(Value::as_str));
    let env = server.get("env").and_then(Value::as_array);
    for var in env.into_iter().flatten() {
        if let (Some(name), Some(value)) = (
            var.get("name").and_then(Value::as_str),
            var.get("value").and_then(Value::as_str),
        ) {
            command.env(name, value);
        }
    }
    command.current_dir(cwd).stderr(Stdio::null());
    command
}

/// Starts `server` and runs [`SCRIPT`] on it, each command a tool call; what the compile found,
/// in words.
fn run_script(server: &Value, cwd: &Path) -> Result<String, String> {
    let mut mcp = Mcp::open(command_of(server, cwd)).map_err(|e| format!("the MCP server: {e}"))?;
    let mut map = Value::Null;
    let mut compiled = Value::Null;
    for (step, command) in SCRIPT.into_iter().enumerate() {
        let id = format!("call-{step}");
        update(&json!({
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "title": command,
            "kind": "execute",
            "status": "in_progress",
        }))?;
        let params = match command {
            "map.generate" => json!({ "size": "small", "seed": 1 }),
            "preview.play" => json!({ "map": map }),
            _ => json!({}),
        };
        let (status, text) = match mcp.call(command, params, WAIT) {
            Ok(answer) => {
                match command {
                    "map.generate" => map = answer.get("path").cloned().unwrap_or(Value::Null),
                    "map.compile" => compiled = answer.clone(),
                    _ => {}
                }
                ("completed", answer.to_string())
            }
            Err(why) => ("failed", why.to_string()),
        };
        update(&json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": id,
            "status": status,
            "content": [{ "type": "content", "content": { "type": "text", "text": text } }],
        }))?;
    }
    let _stopped = mcp.stop();
    let leak = compiled
        .get("leak")
        .and_then(Value::as_array)
        .is_some_and(|leak| !leak.is_empty());
    Ok(if compiled.is_null() {
        "The level was not compiled.".to_owned()
    } else if leak {
        format!("The level {map} leaks.")
    } else {
        format!("The level {map} compiled with no leak.")
    })
}
