// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP server (P4-13, AGT-7, PRIN-6): the agent's tools, which are the IDE's commands,
//! offered to other agents over the Model Context Protocol, one JSON-RPC message per line on
//! stdio. Each tool is a command of the registry the window, the palette and the command line
//! run, and every command is a tool: an outside agent can do whatever a person at the window
//! can, the terminal and tasks included, where the built-in agent is held to its own list
//! (`qs-agent`). What holds an outside agent is the roots below, the review its map edits wait
//! in, and its client's own permissions, which read each tool's annotations.
//!
//! The protocol is `rmcp`'s, the Rust SDK of the protocol's own project: it answers both eras,
//! modern requests carrying their version in `_meta` (MCP 2026-07-28) with `server/discover`,
//! and legacy clients that open with `initialize` (MCP 2025-11-25, 2025-06-18, 2025-03-26 and
//! 2024-11-05), and negotiates the version. This crate gives it the tools, the roots and the
//! session that runs them.
//!
//! The server keeps no state of the conversation: the project it serves and the roots it may
//! read and write are its configuration, given when it starts (2026-07-28, "Statelessness").
//! Every path a tool's arguments name is taken from the project when relative, and it, and the
//! project itself for a tool that writes, must lie under a root, or the call fails as a tool
//! execution error. The command session is not `Send` (the analysis caches `Rc` trees), so it
//! runs on a thread of its own, which the async handler sends each call to.
//!
//! The tools run on [`Commands`]: a [`Session`] the server makes for itself (headless), or
//! [`Connected`], the running app's session over its socket (`--connect`), so that a game the
//! agent plays or an edit it makes is the one the window shows.

use std::path::{Path, PathBuf};

use qs_paths::arguments::{absolute_paths, collect_paths};
use qs_paths::{lexical, lies_under};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use qs_commands::params::read_parameters;
use qs_commands::remote::{Client, Described, RemoteError};
use qs_commands::{CommandError, Precondition, Preconditions, Session};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool as McpTool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::runtime::{self, Runtime};
use tokio::sync::oneshot;

pub use qs_commands::Access;

/// One tool offered: a command of the registry, and whether it only reads (the project, the
/// paths it names, the game) or may write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// The command's id, which is the tool's name.
    pub id: Arc<str>,
    /// Whether it only reads.
    pub access: Access,
    /// The parameters whose paths it only reads, by name at any depth: a tool that writes may
    /// still only read there (`qs_commands::Command::READS`).
    pub reads: Vec<String>,
}

/// The prefix of the map's commands.
const MAP_COMMANDS: &str = "map.";
/// The workbench's command that names the open project's directory, as `root`.
const PROJECT_INFO: &str = "project.info";
/// The workbench's command that names the open map's file.
const INSPECT_MAP: &str = "map.list_entities";
/// The kinds of the app window's own commands, which change the window and its layout and no
/// file of the project or the user's: they run over `--connect` with no write root (L-236).
/// `settings.` is not among them, as `settings.set` and `settings.reset` write the user's
/// settings file.
const WINDOW_KINDS: [&str; 3] = ["view.", "editor.", "help."];
/// The map editor's command that writes a backup of the open map.
const MAP_BACKUP: &str = "map.backup";
/// The workbench's command that opens a map in place of the open one.
const OPEN_MAP: &str = "map.open";
/// The workbench's command that makes a map and opens it in place of the open one.
const NEW_MAP: &str = "map.new";
/// The workbench's command that generates a level and opens it in place of the open one.
const GENERATE_MAP: &str = "map.generate";
/// The commands that open a map of their own, so need none open: the file each makes or
/// opens is held to the project by the command itself.
const OPENERS: [&str; 3] = [OPEN_MAP, NEW_MAP, GENERATE_MAP];
/// The workbench's command that makes the last map edit again: a map edit under another name.
const REPEAT_EDIT: &str = "edit.repeat";
/// The workbench's commands that take back and make again the last change of the session's
/// history, which may be an edit of the open map.
const HISTORY: [&str; 2] = ["edit.undo", "edit.redo"];
/// The workbench's commands that read what the running game and the terminals have sent: the
/// app runs them every frame. Until one runs, what was sent is kept, so a session with no frame
/// runs them itself (L-254: a game left unread grew the server by 9 MB a second).
const READ_SENT: [&str; 2] = [PREVIEW_POLL, TERMINAL_POLL];
const PREVIEW_POLL: &str = "preview.poll";
const TERMINAL_POLL: &str = "terminal.poll";
/// The field of `preview.poll`'s answer that names the edict picked since the last.
const PICKED: &str = "picked";
/// How often a session waiting for a call reads what was sent, as often as the app's frame
/// loop does while a game runs.
const READ_SENT_EVERY: Duration = Duration::from_millis(50);

impl Tool {
    /// Whether it changes the open map or writes its files.
    fn edits_map(&self) -> bool {
        self.access == Access::Write
            && (self.id.starts_with(MAP_COMMANDS) || &*self.id == REPEAT_EDIT)
    }

    /// Whether it changes whatever the session's history last changed: the open map's edit,
    /// when that is it.
    fn walks_history(&self) -> bool {
        HISTORY.contains(&&*self.id)
    }

    /// Runs this tool on `session` with `arguments`. A map tool that writes runs only when the open
    /// map's file lies under a write root, since it may write beside it; `map.open`, `map.new` and
    /// `map.generate` replace the open map, and their path is checked as an argument; `edit.undo`
    /// and `edit.redo`, which may take back or make again an edit of the open map, are held to the
    /// same root while a map is open. Its edit is made at once,
    /// as an outside agent's edit of a file is (L-43): no review is begun for it, and undo, or a
    /// checkpoint restored, which reads the open map again from its file, takes it back. An edit
    /// made while a person has the map's review open in the app joins that review, as any edit
    /// there does.
    fn run_tool<K: Commands>(
        &self,
        session: &mut K,
        arguments: Value,
        settings: &ServerSettings,
    ) -> Result<Value, ToolError> {
        let history = self.walks_history();
        if !(self.edits_map() || history) || OPENERS.contains(&&*self.id) {
            return session.run(&self.id, arguments);
        }
        let open = match session.run(INSPECT_MAP, Value::Object(serde_json::Map::new())) {
            Ok(open) => open,
            // With no map open, undo and redo have no map edit to reach, and nothing lies
            // beside an open map to hold to a root: the tool answers for itself, refusing under
            // its own name when it needs a map.
            Err(_) if history => return session.run(&self.id, arguments),
            Err(error) if error.is_no_map() && !settings.write.is_empty() => {
                return session.run(&self.id, arguments);
            }
            Err(_) if settings.write.is_empty() => {
                return Err(ToolError::ReadOnly { tool: self.clone() });
            }
            Err(error) => return Err(error),
        };
        if settings.write.is_empty() {
            return Err(ToolError::ReadOnly { tool: self.clone() });
        }
        let path = open.get("path").and_then(Value::as_str).unwrap_or_default();
        let full = lexical(Path::new(path));
        if !settings.write.iter().any(|root| lies_under(&full, root)) {
            return Err(ToolError::OutsideRoots {
                path: full,
                tool: self.clone(),
                checked: RootUse::Write,
            });
        }
        session.run(&self.id, arguments)
    }
}

/// What the server serves: its project, its roots and the name it gives.
#[derive(Clone, Debug)]
pub struct ServerSettings {
    /// The project directory, which relative paths are taken from.
    pub project: PathBuf,
    /// The directories a tool may read under; the project's at least.
    pub read: Vec<PathBuf>,
    /// The directories a tool may write under; each may be read too.
    pub write: Vec<PathBuf>,
    /// Whether the session's open project may be written as well as read: over `--connect`,
    /// the project the app has open (L-236).
    pub project_use: ProjectUse,
    /// The server's name, for `serverInfo`.
    pub name: String,
    /// The server's version.
    pub version: String,
}

/// Why the server did not start, or stopped badly.
#[derive(Debug)]
pub enum McpError {
    /// The session could not be made: the project did not open, or the commands did not
    /// register.
    Session(String),
    /// The session's thread ended before answering.
    Stopped,
    /// The runtime could not be made, or the transport failed before serving.
    Io(std::io::Error),
    /// The transport failed while serving, as when the client went with an answer owed.
    Transport {
        /// How it failed.
        error: std::io::Error,
        /// The backup of the map's unsaved edits written on stopping, if any (L-238).
        kept: Option<PathBuf>,
    },
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Session(why) => f.write_str(why),
            Self::Stopped => f.write_str("the command session stopped"),
            Self::Io(error) => write!(f, "{error}"),
            Self::Transport { error, kept: None } => write!(f, "{error}"),
            Self::Transport {
                error,
                kept: Some(backup),
            } => write!(
                f,
                "{error}; the map's unsaved edits are kept in {}; map.restore_backup puts them \
                 back",
                backup.display()
            ),
        }
    }
}

impl std::error::Error for McpError {}

/// What a tool may do in the session's open project, which is a root as `--read` and
/// `--write` directories are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectUse {
    /// Read and written: the server was started without `--read-only`.
    Written,
    /// Only read: `--read-only`.
    Read,
}

/// What a path a tool names is checked for: the roots it must lie under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootUse {
    /// Read: a `--read` or `--write` root.
    Read,
    /// Written: a `--write` root.
    Write,
}

/// Why a tool call was answered with an error instead of the command's output.
#[derive(Debug)]
pub enum ToolError {
    /// The command failed in the session.
    Command(CommandError),
    /// The running app's command failed: its message.
    Remote(String),
    /// The running app could not be reached or read.
    Connection(RemoteError),
    /// A path the call names lies outside the roots its tool may use.
    OutsideRoots {
        /// The path, made absolute and lexical.
        path: PathBuf,
        /// The tool.
        tool: Tool,
        /// What the path was checked for.
        checked: RootUse,
    },
    /// A tool that writes, on a server with no root to write under (`--read-only`).
    ReadOnly {
        /// The tool.
        tool: Tool,
    },
}

impl ToolError {
    /// Whether it is the refusal of a command that needs an open map, with none open.
    fn is_no_map(&self) -> bool {
        match self {
            Self::Command(CommandError::PreconditionUnmet { precondition, .. }) => {
                *precondition == Precondition::Map
            }
            Self::Remote(why) => why.ends_with(&format!(
                "needs {}: {}",
                Precondition::Map.what(),
                Precondition::Map.how()
            )),
            Self::Command(_)
            | Self::Connection(_)
            | Self::OutsideRoots { .. }
            | Self::ReadOnly { .. } => false,
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Command(error) => write!(f, "{error}"),
            Self::Remote(why) => f.write_str(why),
            Self::Connection(error) => write!(f, "{error}"),
            Self::OutsideRoots {
                path,
                tool,
                checked,
            } => {
                let (kind, option) = match checked {
                    RootUse::Read => ("read", "--read"),
                    RootUse::Write => ("write", "--write"),
                };
                write!(
                    f,
                    "{} is outside the roots {} may {kind} under: start the server with \
                     {option} <folder> to allow it",
                    path.display(),
                    tool.id
                )
            }
            Self::ReadOnly { tool } => write!(
                f,
                "the server is read only (--read-only): {} writes, and nothing may be written",
                tool.id
            ),
        }
    }
}

impl std::error::Error for ToolError {}

/// What the server's own reads of [`READ_SENT`] took that a command tells only once, until the
/// client's own call of it asks: that a terminal tab changed, and the edict last picked in the
/// game's window.
#[derive(Debug, Default)]
pub struct Unread {
    terminals: Changed,
    picked: Option<Value>,
}

/// Whether a terminal tab changed since the client last asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Changed {
    #[default]
    No,
    Yes,
}

impl Unread {
    /// Keeps what `answer`, `id`'s to the server, tells once.
    fn keep(&mut self, id: &str, answer: &Value) {
        if id == TERMINAL_POLL && *answer == Value::Bool(true) {
            self.terminals = Changed::Yes;
        }
        if id == PREVIEW_POLL
            && let Some(picked) = answer.get(PICKED)
        {
            self.picked = Some(picked.clone());
        }
    }

    /// Adds what was kept to `answer`, `id`'s to the client, which has then been told it.
    fn tell(&mut self, id: &str, answer: &mut Value) {
        if id == TERMINAL_POLL && std::mem::take(&mut self.terminals) == Changed::Yes {
            *answer = Value::Bool(true);
        }
        if id == PREVIEW_POLL
            && let Some(picked) = self.picked.take()
            && let Some(status) = answer.as_object_mut()
        {
            // One picked since is the later.
            status.entry(PICKED).or_insert(picked);
        }
    }
}

/// What the server's tools run on.
pub trait Commands {
    /// Every command: its id, summary, parameter schema and whether it only reads.
    fn offered(&self) -> Vec<Described>;

    /// Runs the command `id` with `arguments`: its output, or why it failed.
    ///
    /// # Errors
    ///
    /// The command's failure, or the connection's ([`ToolError`]).
    fn run(&mut self, id: &str, arguments: Value) -> Result<Value, ToolError>;

    /// The directory of the project the session has open now, which may not be the one the
    /// server started on: the app's, over `--connect`, or one `project.open` opened (L-169).
    /// `None` with no project open.
    fn project(&mut self) -> Option<PathBuf> {
        let info = self
            .run(PROJECT_INFO, Value::Object(serde_json::Map::new()))
            .ok()?;
        info.get("root").and_then(Value::as_str).map(PathBuf::from)
    }

    /// Reads what the running game and the terminals have sent since the last read, as the
    /// app's frame does, so it is not kept for ever. A command the session lacks, or one whose
    /// state is not met, has nothing to read. What it answers is kept in `unread`, for the
    /// client's own call of the command.
    fn read_sent(&mut self, unread: &mut Unread) {
        for id in READ_SENT {
            // A failure reads nothing; the next call or tick tries again.
            if let Ok(answer) = self.run(id, Value::Object(serde_json::Map::new())) {
                unread.keep(id, &answer);
            }
        }
    }

    /// Writes the open map's unsaved edits, if it has any, to a backup beside it, as
    /// `map.backup` does (L-238): the backup's file. `None` with no map open, no edit unsaved,
    /// or a backup that could not be written.
    fn keep_unsaved(&mut self) -> Option<PathBuf> {
        let kept = self
            .run(MAP_BACKUP, serde_json::json!({ "when": "unsaved" }))
            .ok()?;
        kept.get("path").and_then(Value::as_str).map(PathBuf::from)
    }
}

impl<C: Preconditions + 'static> Commands for Session<C> {
    fn offered(&self) -> Vec<Described> {
        self.registry().commands().map(Described::of).collect()
    }

    fn run(&mut self, id: &str, arguments: Value) -> Result<Value, ToolError> {
        self.execute(id, arguments).map_err(ToolError::Command)
    }
}

/// The running app's session, over the socket it answers on (AGT-7, `--connect`).
pub struct Connected {
    client: Client,
    commands: Vec<Described>,
}

impl Connected {
    /// Connects to the app answering on `socket` and reads its commands.
    ///
    /// # Errors
    ///
    /// [`RemoteError`] when no app answers there or its answer is not a list of commands.
    pub fn connect(socket: &Path) -> Result<Self, RemoteError> {
        let mut client = Client::connect(socket)?;
        let commands = client.commands()?;
        Ok(Self { client, commands })
    }
}

impl Commands for Connected {
    fn offered(&self) -> Vec<Described> {
        self.commands.clone()
    }

    fn run(&mut self, id: &str, arguments: Value) -> Result<Value, ToolError> {
        self.client
            .execute(id, arguments)
            .map_err(ToolError::Connection)?
            .map_err(ToolError::Remote)
    }

    /// Nothing: the app's own frame reads what its game and terminals sent.
    fn read_sent(&mut self, _: &mut Unread) {}

    /// Nothing: the app keeps its open map, and its own backups of it.
    fn keep_unsaved(&mut self) -> Option<PathBuf> {
        None
    }
}

/// One job for the session's thread.
enum Job {
    /// A tool's call: its command, its arguments, and where to send the result.
    Call {
        tool: Tool,
        arguments: Value,
        reply: oneshot::Sender<CallToolResult>,
    },
    /// The client has gone: keep the map's unsaved edits, then stop. The reply is the backup
    /// written, if any.
    Stop {
        reply: oneshot::Sender<Option<PathBuf>>,
    },
}

/// The MCP server: rmcp's handler over a command session on a thread of its own.
#[derive(Clone)]
pub struct Server {
    jobs: mpsc::Sender<Job>,
    tools: Arc<[(Tool, McpTool)]>,
    settings: Arc<ServerSettings>,
}

impl Server {
    /// Starts the commands `make` builds (a session, or a connection to the app's) on a
    /// thread of its own and serves every one of them as a tool (PRIN-3), each told to the
    /// client as reading only or not (MCP 2026-07-28, `ToolAnnotations.readOnlyHint`).
    ///
    /// # Errors
    ///
    /// [`McpError::Session`] with `make`'s error, or [`McpError::Stopped`].
    pub fn start<K: Commands>(
        make: impl FnOnce() -> Result<K, String> + Send + 'static,
        settings: ServerSettings,
    ) -> Result<Self, McpError> {
        let settings = Arc::new(settings);
        let shared = Arc::clone(&settings);
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, listed) = mpsc::channel::<Result<Vec<(Tool, McpTool)>, String>>();
        std::thread::spawn(move || {
            let mut session = match make() {
                Ok(session) => session,
                Err(why) => {
                    // The starting thread waits on this; if it has gone, nothing is owed.
                    let _sent = ready.send(Err(why));
                    return;
                }
            };
            let offered = session
                .offered()
                .into_iter()
                .map(|command| {
                    let schema = command.params().as_object().cloned().unwrap_or_default();
                    let tool = Tool {
                        id: command.id().into(),
                        access: command.access(),
                        reads: read_parameters(command.params()),
                    };
                    // Nothing is said of the open world: the terminal and tasks run whatever
                    // they are given, which no command declares.
                    let annotations = ToolAnnotations::new().read_only(tool.access == Access::Read);
                    let listed = McpTool::new(
                        command.id().to_owned(),
                        Precondition::describe(command.summary(), command.preconditions()),
                        schema,
                    )
                    .annotate(annotations);
                    (tool, listed)
                })
                .collect();
            if ready.send(Ok(offered)).is_err() {
                return;
            }
            let mut unread = Unread::default();
            loop {
                let job = match inbox.recv_timeout(READ_SENT_EVERY) {
                    Ok(job) => job,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        session.read_sent(&mut unread);
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                };
                match job {
                    Job::Call {
                        tool,
                        arguments,
                        reply,
                    } => {
                        let result = match shared.call(&mut session, &tool, arguments) {
                            Ok(mut output) => {
                                unread.tell(&tool.id, &mut output);
                                tool_result(output)
                            }
                            Err(why) => tool_error(&why.to_string()),
                        };
                        // What the call made the game send is read before its answer goes.
                        session.read_sent(&mut unread);
                        // A client that went away no longer waits for the result.
                        let _sent = reply.send(result);
                    }
                    Job::Stop { reply } => {
                        let _sent = reply.send(session.keep_unsaved());
                        return;
                    }
                }
            }
        });
        let offered: Vec<(Tool, McpTool)> = listed
            .recv()
            .map_err(|_| McpError::Stopped)?
            .map_err(McpError::Session)?;
        Ok(Self {
            jobs,
            tools: offered.into(),
            settings,
        })
    }

    /// The tools offered, each a command of the session.
    pub fn tools(&self) -> impl Iterator<Item = &Tool> {
        self.tools.iter().map(|(tool, _)| tool)
    }

    /// The names of the tools offered.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn tool_names(&self) -> Vec<&str> {
        self.tools.iter().map(|(tool, _)| &*tool.id).collect()
    }

    /// Serves on stdin and stdout until stdin ends, on a runtime of its own: the backup of
    /// the map's unsaved edits it wrote on stopping, if any (L-238).
    ///
    /// # Errors
    ///
    /// [`McpError::Io`] when the runtime or the transport fails.
    pub fn serve_stdio(self) -> Result<Option<PathBuf>, McpError> {
        runtime()?.block_on(async move {
            let (read, write) = rmcp::transport::stdio();
            self.run(read, write).await
        })
    }

    /// The service on `read` and `write`, until the client closes `read`; then the map's
    /// unsaved edits are kept in a backup, whose file it answers.
    ///
    /// Each line of `read` that is not JSON is answered on `write` with JSON-RPC's parse
    /// error, its `id` null, and goes no further; rmcp's transport would pass over it with
    /// no answer (L-235).
    async fn run<R, W>(self, read: R, write: W) -> Result<Option<PathBuf>, McpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let failed = |error: String| std::io::Error::other(error);
        let (ours, theirs) = tokio::io::duplex(DUPLEX_BUFFER);
        let (from_server, to_server) = tokio::io::split(ours);
        let (lines, outgoing) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let requests = tokio::spawn(pass_requests(read, to_server, lines.clone()));
        let answers = tokio::spawn(pass_answers(from_server, lines));
        let writing = tokio::spawn(write_lines(outgoing, write));
        let stopping = self.clone();
        let served = async move {
            let running = self
                .serve(tokio::io::split(theirs))
                .await
                .map_err(|error| failed(error.to_string()))?;
            running
                .waiting()
                .await
                .map_err(|error| failed(error.to_string()))?;
            let joined = |error: tokio::task::JoinError| failed(error.to_string());
            requests.await.map_err(joined)??;
            answers.await.map_err(joined)??;
            writing.await.map_err(joined)?
        }
        .await;
        // The map's unsaved edits are kept however the client went, a broken pipe included
        // (L-238).
        let kept = stopping.stop().await;
        match served {
            Ok(()) => Ok(kept),
            Err(error) => Err(McpError::Transport { error, kept }),
        }
    }

    /// Tells the session the client has gone: it keeps the map's unsaved edits and stops. The
    /// backup written, if any.
    async fn stop(&self) -> Option<PathBuf> {
        let (reply, answer) = oneshot::channel();
        self.jobs.send(Job::Stop { reply }).ok()?;
        answer.await.ok().flatten()
    }

    /// Serves the messages of `input`, one per line, and answers what the server wrote back,
    /// once `input` has ended and every call has been answered, with the backup it wrote on
    /// stopping: for tests and scripts.
    ///
    /// # Errors
    ///
    /// As [`Server::serve_stdio`].
    pub fn serve_bytes(self, input: Vec<u8>) -> Result<Served, McpError> {
        runtime()?.block_on(async move {
            let (client, server) = tokio::io::duplex(DUPLEX_BUFFER);
            let (server_read, server_write) = tokio::io::split(server);
            let (mut client_read, mut client_write) = tokio::io::split(client);
            let serving = tokio::spawn(self.run(server_read, server_write));
            client_write.write_all(&input).await.map_err(McpError::Io)?;
            client_write.shutdown().await.map_err(McpError::Io)?;
            let mut output = Vec::new();
            client_read
                .read_to_end(&mut output)
                .await
                .map_err(McpError::Io)?;
            let kept = serving
                .await
                .map_err(|error| McpError::Io(std::io::Error::other(error.to_string())))??;
            Ok(Served { output, kept })
        })
    }
}

/// What [`Server::serve_bytes`] answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    /// What the server wrote, one message to a line.
    pub output: Vec<u8>,
    /// The backup of the map's unsaved edits written on stopping, if any.
    pub kept: Option<PathBuf>,
}

/// JSON-RPC 2.0's answer to a message that is not JSON (section 5.1, "-32700 Parse error
/// Invalid JSON was received by the server"), as its example writes it, `id` null.
const PARSE_ERROR_LINE: &[u8] =
    br#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error"},"id":null}"#;

/// The byte order mark rmcp's transport takes off a line before it reads it.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The longest line read, its newline included: rmcp's own cap on a message over stdio, past
/// which its transport drops the line.
const MAX_LINE: usize = rmcp::transport::async_rw::DEFAULT_MAX_LINE_LENGTH;

/// How reading a line of the client's ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineRead {
    /// A line was read, with its newline unless the input ended first.
    Line,
    /// The line was longer than [`MAX_LINE`]: it was read past and dropped.
    TooLong,
    /// The input has ended.
    End,
}

/// The client's input, read a line at a time, none held past [`MAX_LINE`].
struct Lines<R> {
    read: BufReader<R>,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    /// Reads the next line into `line`, in place of what it held. A line over [`MAX_LINE`] is
    /// read to its end but not kept, so that one with no newline cannot fill the memory.
    async fn next(&mut self, line: &mut Vec<u8>) -> std::io::Result<LineRead> {
        line.clear();
        let mut over = false;
        loop {
            let buffered = self.read.fill_buf().await?;
            if buffered.is_empty() {
                return Ok(match (over, line.is_empty()) {
                    (true, _) => LineRead::TooLong,
                    (false, true) => LineRead::End,
                    (false, false) => LineRead::Line,
                });
            }
            let newline = buffered.iter().position(|byte| *byte == b'\n');
            let part = match newline {
                Some(at) => buffered.get(..=at).unwrap_or(buffered),
                None => buffered,
            };
            let taken = part.len();
            if over || line.len().saturating_add(taken) > MAX_LINE {
                over = true;
                line.clear();
            } else {
                line.extend_from_slice(part);
            }
            self.read.consume(taken);
            if newline.is_some() {
                return Ok(if over {
                    LineRead::TooLong
                } else {
                    LineRead::Line
                });
            }
        }
    }
}

/// Passes each line of `read` to rmcp on `to_server`, but answers one that is not JSON, or is
/// longer than [`MAX_LINE`], with [`PARSE_ERROR_LINE`] on `lines`; closes `to_server` when
/// `read` ends.
async fn pass_requests<R, W>(
    read: R,
    mut to_server: W,
    lines: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut read = Lines {
        read: BufReader::new(read),
    };
    let mut line = Vec::new();
    loop {
        let passed = match read.next(&mut line).await? {
            LineRead::End => break,
            LineRead::TooLong => false,
            LineRead::Line => {
                let text = line.strip_prefix(UTF8_BOM).unwrap_or(&line);
                text.iter().all(u8::is_ascii_whitespace)
                    || serde_json::from_slice::<Value>(text).is_ok()
            }
        };
        if passed {
            to_server.write_all(&line).await?;
        } else {
            // The writer is gone only once the server has stopped, when nothing is owed.
            let _sent = lines.send(PARSE_ERROR_LINE.to_vec());
        }
    }
    to_server.shutdown().await
}

/// Passes each line rmcp writes on `from_server` to `lines`, until rmcp stops.
async fn pass_answers<R: AsyncRead + Unpin>(
    from_server: R,
    lines: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
) -> std::io::Result<()> {
    let mut read = BufReader::new(from_server);
    loop {
        let mut line = Vec::new();
        if read.read_until(b'\n', &mut line).await? == 0 {
            return Ok(());
        }
        let _sent = lines.send(line);
    }
}

/// Writes each of `lines` to `write`, a parse error with a newline after it, until every
/// sender has gone.
async fn write_lines<W: AsyncWrite + Unpin>(
    mut lines: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    mut write: W,
) -> std::io::Result<()> {
    while let Some(mut line) = lines.recv().await {
        if !line.ends_with(b"\n") {
            line.push(b'\n');
        }
        write.write_all(&line).await?;
        write.flush().await?;
    }
    write.shutdown().await
}

impl ServerSettings {
    /// Runs `tool` on `session` with `arguments`, each relative path in them taken from the
    /// project the session has open, else the one the server started on (L-169), and every
    /// path held to the roots.
    fn call<K: Commands>(
        &self,
        session: &mut K,
        tool: &Tool,
        mut arguments: Value,
    ) -> Result<Value, ToolError> {
        let project = session.project().unwrap_or_else(|| self.project.clone());
        absolute_paths(&mut arguments, &project);
        self.check_roots(&project, tool, &arguments)?;
        tool.run_tool(session, arguments, self)
    }

    /// Whether every path `arguments` names lies under a root the tool may use, and, for a
    /// tool that writes, `project`, the session's, too.
    fn check_roots(&self, project: &Path, tool: &Tool, arguments: &Value) -> Result<(), ToolError> {
        let settings = self;
        // The window's own commands change the window, not files (L-236).
        let window = WINDOW_KINDS.iter().any(|kind| tool.id.starts_with(kind));
        let writes = tool.access == Access::Write && !window;
        if writes && settings.write.is_empty() {
            return Err(ToolError::ReadOnly { tool: tool.clone() });
        }
        // The session's open project is a root as the started one is (L-236): read, and
        // written unless `--read-only`. Over `--connect` it is the app's.
        let project = lexical(project);
        let mut write_roots: Vec<&Path> = settings.write.iter().map(PathBuf::as_path).collect();
        if settings.project_use == ProjectUse::Written {
            write_roots.push(&project);
        }
        if writes && !write_roots.iter().any(|root| lies_under(&project, root)) {
            return Err(ToolError::OutsideRoots {
                path: project,
                tool: tool.clone(),
                checked: RootUse::Write,
            });
        }
        let mut paths = Vec::new();
        collect_paths(arguments, &mut paths);
        for (key, path) in paths {
            // A path the tool only reads may lie under any root; one it may write, only under
            // a write root.
            let checked = if !writes || tool.reads.contains(&key) {
                RootUse::Read
            } else {
                RootUse::Write
            };
            let read_roots = match checked {
                RootUse::Read => settings.read.as_slice(),
                RootUse::Write => &[],
            };
            let full = lexical(Path::new(&path));
            let under = write_roots
                .iter()
                .copied()
                .chain(read_roots.iter().map(PathBuf::as_path))
                .chain((checked == RootUse::Read).then_some(project.as_path()))
                .any(|root| lies_under(&full, root));
            if !under {
                return Err(ToolError::OutsideRoots {
                    path: full,
                    tool: tool.clone(),
                    checked,
                });
            }
        }
        Ok(())
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut config = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        config.server_info = Implementation::new(&self.settings.name, &self.settings.version);
        config.instructions = Some(INSTRUCTIONS.to_owned());
        config
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self.tools.iter().map(|(_, tool)| tool.clone()).collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        let tool = self
            .tools
            .iter()
            .map(|(tool, _)| tool.clone())
            .find(|tool| *tool.id == name)
            .ok_or_else(|| ErrorData::invalid_params(format!("Unknown tool: {name}"), None))?;
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let (reply, answer) = oneshot::channel();
        let job = Job::Call {
            tool,
            arguments,
            reply,
        };
        self.jobs
            .send(job)
            .map_err(|_| ErrorData::internal_error("the command session stopped", None))?;
        let result = answer
            .await
            .map_err(|_| ErrorData::internal_error("the command session stopped", None))?;
        Ok(result.into())
    }
}

/// A runtime on this thread, with I/O and time.
fn runtime() -> Result<Runtime, McpError> {
    runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(McpError::Io)
}

/// The bytes `serve_bytes`' in-memory pipe buffers each way.
const DUPLEX_BUFFER: usize = 1 << 16;

/// What the server tells a client's model about using it.
const INSTRUCTIONS: &str = "Every command of QuakeC Studio over the project this server was \
    started on (commands.list names them all). The kinds of tools, by the start of their \
    names: map.* builds, reads and reviews a level (map.brush_* its brushes, the rest its \
    entities, textures, layers, compile and review hunks); project.* compiles, checks, \
    tests and searches the QuakeC; file.*, edit.*, symbol.* and code.* read, change, \
    navigate and fix source files; preview.* and engine.* run the game, debug it and take \
    screenshots, and game.* brings bots into it and drops them; vm.* and scenario.* run QuakeC without the game; texture.* imports an \
    image as a texture; checkpoint.* and git.* keep and restore work; terminal.* and \
    task.* run shell commands; paths.* and files.* are the app's own, for what it is asked \
    to open and what changed on disk. A server connected to the running app (--connect) \
    also has the app's window: view.*, editor.*, settings.* and help.*. Before you write or \
    debug QuakeC, read project.reference: topic quakec for the language and how a mod runs; \
    the dialect in full, with the mistakes a model makes in it: topic vanilla when \
    project.info says vanilla; when it says fteqcc, topic rerelease, and topic fteqcc too \
    where the project's own code uses integers, pointers or classes; \
    topic entities for what the engine calls, how entities move and collide, the builtins \
    and debugging; topic monsters, topic weapons, topic items or topic triggers before \
    adding one; topic models before changing how \
    something looks, topic workflow for tests and \
    scenarios; and topic maps before building a map. Then read the project's own code for the same thing \
    (project.search, project.symbols, file.read) and follow it. In short: \
    compile, test, run QuakeC in the VM, play scenarios, inspect and drive the running game, \
    read files, stage edits as hunks and keep checkpoints; make or open a map, place and \
    key its entities, build its brushes, compile it and find its leaks, save it and play it. \
    A map edit is made at once and edit.undo takes it back. Paths are the project's, absolute or relative to it. \
    To change how a monster, a weapon or an item looks: model.copy_from_game makes a file of \
    the project's own of a model of the game, model.inspect reads it, model.recolor, \
    model.scale and model.move change it, and the QuakeC names the new file; model.import \
    makes a model of a mesh in an .obj, .iqe, .fbx, .md5mesh or .smd file. \
    For a flame, an explosion or another flat model: sprite.import makes a .spr of PNG \
    pictures and sprite.inspect reads one. \
    map.generate makes a whole random level to play or to start from. \
    map.build_room builds a room of a shape of id's levels (hall, chamber, pit, split, court, \
    cross, vault) with its lights and answers its doorways; map.build_passage joins two \
    doorways, with stairs between their floors: build a level from these, no two rooms alike, \
    rather than from boxes. \
    To build a map: map.new (or map.open), then map.list_textures for the texture names there \
    are. A room is map.brush_create for a box and map.brush_hollow for its walls; rooms are \
    joined by a box across the walls between them given to map.brush_subtract. The \
    map.brush_* tools take a brush by its place among its entity's brushes: each \
    answers the places of the brushes it made or changed (`brushes`) and the entity's count \
    (`total`), so use those for the next tool. A tool that changes how many brushes the \
    entity has (hollow, clip, subtract, merge, delete and the like) moves the places of the \
    brushes after the one it worked on, so an answer from before it is stale for those; \
    map.brushes lists the places with each brush's box when they are not known. \
    map.place_entity puts in the player start, lights, monsters and items, with keys such as \
    `light` and `angle`; map.make_brush_entity makes a door of a brush. Then map.issues and \
    map.find_leaks must find nothing, and map.save writes the file. To review a map: \
    map.summary counts what it holds (with a path, a .map file read without opening it, to \
    compare many maps; most_textures keeps its texture list short), map.list_entities lists \
    its entities, and \
    map.play_from_here with engine.screenshot shows it as the game draws it from a point: \
    give it start paused, so the monsters stand where the map put them, and read its `dark` \
    list, the entities no light reaches; look at the picture and fix what is dark, empty or \
    blocked.";

/// A tool's result for `output`: its JSON as text, and as structured content when it is an
/// object (MCP 2026-07-28, "Structured Content").
fn tool_result(output: Value) -> CallToolResult {
    let text = serde_json::to_string_pretty(&output).unwrap_or_default();
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    if output.is_object() {
        result.structured_content = Some(output);
    }
    result
}

/// A tool execution error saying `why` (2026-07-28, "Error Handling").
fn tool_error(why: &str) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(why)])
}

#[cfg(test)]
mod tests;
