// SPDX-License-Identifier: GPL-3.0-or-later

//! Journey 5: an agent works in the project over the Agent Client Protocol (P4-14, AGT-7), as
//! the agent panel runs one. The run is the client, through `qs_acp::Agent` as the app is, and
//! hands the agent the IDE's tools as an MCP server in `session/new`:
//!
//! - `quakec-ide mcp <project> --write --game` headless, every run;
//! - `quakec-ide mcp <project> --connect` with `--on-screen`, the arguments the app's own
//!   threads hand an agent (`ide_tools`), so the agent's commands run in the app's session.
//!
//! The agent is one of these:
//!
//! - The stub ([`crate::smoke::acp_agent`]), every run. The journey checks that its read, its
//!   permission request, its write and each of its commands arrived, and what it said.
//! - Claude Code through its ACP adapter, with `--live-agent`. It needs Node and a signed-in
//!   `claude`, and costs tokens. The journey checks that a level was written and that the
//!   answer speaks of a leak; it does not judge the wording.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use qs_acp::{
    Agent, AgentCommand, CLAUDE_CODE_ADAPTER, ClientInfo, Event, Files, McpServer, OptionKind,
    Outcome, StopReason, ToolStatus,
};

use crate::smoke::acp_agent::{NOTE, SCRIPT};
use crate::smoke::report::{Row, Verdict};
use crate::smoke::{Journey, Project, Run, Setup, Via, fail_start, home_vars};

/// How long the stub's turn may take: it compiles a level.
const STUB_WAIT: Duration = Duration::from_secs(1200);
/// How long Claude Code's turn may take.
const LIVE_WAIT: Duration = Duration::from_secs(1800);
/// How often the agent is asked for what it said, when it said nothing.
const POLL: Duration = Duration::from_millis(20);
/// What the stub is asked; it runs its script whatever the words.
const STUB_TASK: &str = "Generate a small level, compile it and play it.";
/// What Claude Code is asked.
const LIVE_TASK: &str = "Use the QuakeC Studio tools to generate a small level with seed 1 \
                         (map.generate), compile it (map.compile), and tell me in one sentence \
                         whether it leaks.";
/// The file the stub reads through the client.
const READ: &str = "progs.src";

/// The agent a case runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Speaker {
    /// The stub agent this program runs as `smoke-agent`.
    Stub,
    /// Claude Code through its ACP adapter.
    ClaudeCode,
}

impl Speaker {
    const fn case(self) -> &'static str {
        match self {
            Self::Stub => "stub agent: read, ask, write, generate, compile, play",
            Self::ClaudeCode => "Claude Code: generate, compile, say whether it leaks",
        }
    }

    fn command(self) -> Result<AgentCommand, String> {
        Ok(match self {
            Self::Stub => AgentCommand {
                program: std::env::current_exe().map_err(|e| format!("this program: {e}"))?,
                args: vec!["smoke-agent".to_owned()],
                env: Vec::new(),
            },
            Self::ClaudeCode => AgentCommand {
                program: PathBuf::from("npx"),
                args: vec!["-y".to_owned(), CLAUDE_CODE_ADAPTER.to_owned()],
                env: Vec::new(),
            },
        })
    }

    const fn task(self) -> (&'static str, Duration) {
        match self {
            Self::Stub => (STUB_TASK, STUB_WAIT),
            Self::ClaudeCode => (LIVE_TASK, LIVE_WAIT),
        }
    }
}

/// What a turn showed.
#[derive(Clone, Debug, Default)]
struct Turn {
    /// The files the agent read through the client.
    read: Vec<PathBuf>,
    /// The permission requests answered.
    asked: usize,
    /// The files the agent wrote through the client.
    written: Vec<PathBuf>,
    /// Each tool call's title and last status, by id.
    tools: BTreeMap<String, (String, Option<ToolStatus>)>,
    /// What the agent said.
    said: String,
    /// Why the turn ended.
    ended: Option<StopReason>,
}

/// Runs the agent journey headless: the stub, and Claude Code when `live` names it.
pub(crate) fn run(run: &mut Run, assets: &Path, speakers: &[Speaker]) {
    for &speaker in speakers {
        run.via = Via::Acp;
        let Some(setup) = Setup::new(run, Journey::Agent, Project::Id1, assets) else {
            continue;
        };
        let server = McpServer {
            name: "QuakeC Studio".to_owned(),
            command: run.exe.clone(),
            args: vec![
                "mcp".to_owned(),
                setup.project.to_string_lossy().into_owned(),
                "--write".to_owned(),
                setup.project.to_string_lossy().into_owned(),
                "--game".to_owned(),
                setup.install.to_string_lossy().into_owned(),
            ],
            env: env_of(setup.home()),
        };
        case(run, speaker, &setup.project, server);
    }
    run.via = Via::Mcp;
}

/// Runs the stub in the desktop app's session: the app opened on its own project, and the
/// agent handed the server the app hands its own agents.
pub(crate) fn on_app(run: &mut Run, assets: &Path) {
    run.via = Via::AppAcp;
    if let Some(setup) = Setup::new(run, Journey::Agent, Project::Id1, assets) {
        match setup.open_app(run) {
            Ok(_app) => {
                let server = McpServer {
                    name: "QuakeC Studio".to_owned(),
                    command: run.exe.clone(),
                    args: vec![
                        "mcp".to_owned(),
                        setup.project.to_string_lossy().into_owned(),
                        "--connect".to_owned(),
                    ],
                    env: env_of(setup.home()),
                };
                case(run, Speaker::Stub, &setup.project, server);
            }
            Err(why) => fail_start(run, &setup.label, why),
        }
    }
    run.via = Via::Mcp;
}

/// [`home_vars`] as the protocol's environment variables.
fn env_of(home: &Path) -> Vec<(String, String)> {
    home_vars(home)
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_string_lossy().into_owned()))
        .collect()
}

/// One case: `speaker` given its task in `project` with `server`, and its row.
fn case(run: &mut Run, speaker: Speaker, project: &Path, server: McpServer) {
    let started = Instant::now();
    let since = SystemTime::now();
    let checked = speaker
        .command()
        .and_then(|command| turn(&command, project, server, speaker.task()))
        .and_then(|turn| match speaker {
            Speaker::Stub => check_stub(&turn, project),
            Speaker::ClaudeCode => check_live(&turn, project, since),
        });
    let (verdict, detail) = match checked {
        Ok(detail) => (Verdict::Pass, detail),
        Err(why) => (Verdict::Fail, why),
    };
    run.used
        .extend(SCRIPT.iter().map(|command| (*command).to_owned()));
    run.add(Row {
        journey: Journey::Agent.name().to_owned(),
        case: speaker.case().to_owned(),
        surface: run.via.name().to_owned(),
        verdict,
        detail,
        secs: started.elapsed().as_secs_f64(),
        finished: None,
    });
}

/// Whether `path` lies in `project`, its `..`s followed, so the agent never reads or writes
/// outside it.
fn inside(path: &Path, project: &Path) -> bool {
    qc_project::normalize(path).starts_with(qc_project::normalize(project))
}

/// Starts the agent, opens a session in `project` with `server`, gives it the task and answers
/// it until the turn ends: reads and writes in the project, and each permission allowed once.
fn turn(
    command: &AgentCommand,
    project: &Path,
    server: McpServer,
    (task, wait): (&str, Duration),
) -> Result<Turn, String> {
    let mut agent = Agent::spawn(command, project, || {}).map_err(|e| e.to_string())?;
    let info = ClientInfo {
        name: "cargo-xtask-smoke".to_owned(),
        title: "QuakeC Studio smoke test".to_owned(),
        version: "0".to_owned(),
    };
    let sent = |e: qs_acp::AcpError| e.to_string();
    agent
        .client()
        .initialize(&info, Files::ThroughClient)
        .map_err(sent)?;
    let servers = [server];
    let mut turn = Turn::default();
    let started = Instant::now();
    while turn.ended.is_none() {
        if started.elapsed() > wait {
            return Err(format!("the turn did not end in {} s", wait.as_secs()));
        }
        let events = agent.poll();
        if events.is_empty() {
            thread::sleep(POLL);
        }
        for event in events {
            let client = agent.client();
            match event {
                Event::Initialized { .. } => client.new_session(project, &servers).map_err(sent)?,
                Event::SessionReady(session) => client.prompt(&session, task).map_err(sent)?,
                Event::ReadFile { request, path } => {
                    match fs::read_to_string(&path)
                        .ok()
                        .filter(|_| inside(&path, project))
                    {
                        Some(text) => client.answer_read(&request, &text).map_err(sent)?,
                        None => client.refuse_file(&request, "no such file").map_err(sent)?,
                    }
                    turn.read.push(path);
                }
                Event::WriteFile {
                    request,
                    path,
                    content,
                } => {
                    if inside(&path, project) && fs::write(&path, content).is_ok() {
                        client.answer_write(&request).map_err(sent)?;
                        turn.written.push(path);
                    } else {
                        client
                            .refuse_file(&request, "outside the project")
                            .map_err(sent)?;
                    }
                }
                Event::PermissionAsked {
                    request, options, ..
                } => {
                    let allow = options.iter().find(|option| {
                        matches!(option.kind, OptionKind::AllowOnce | OptionKind::AllowAlways)
                    });
                    let outcome = allow.map_or(Outcome::Cancelled, |option| {
                        Outcome::Selected(option.id.clone())
                    });
                    client.answer(&request, &outcome).map_err(sent)?;
                    turn.asked = turn.asked.saturating_add(1);
                }
                Event::ToolCall(call) | Event::ToolCallUpdate(call) => {
                    let entry = turn
                        .tools
                        .entry(call.id.as_str().to_owned())
                        .or_insert_with(|| (String::new(), None));
                    if let Some(title) = call.title {
                        entry.0 = title;
                    }
                    if call.status.is_some() {
                        entry.1 = call.status;
                    }
                }
                Event::Message(text) => turn.said.push_str(&text),
                Event::TurnEnded(reason) => turn.ended = Some(reason),
                Event::Refused { method, message } => {
                    return Err(format!("the agent refused {method}: {message}"));
                }
                Event::WrongVersion(version) => {
                    return Err(format!("the agent speaks protocol version {version}"));
                }
                Event::Exited => return Err("the agent exited before its turn ended".to_owned()),
                Event::Thought(_) | Event::Plan(_) => {}
            }
        }
    }
    Ok(turn)
}

/// The stub's turn: it read `progs.src`, asked once, wrote its note with the line count it
/// read, ran each command of its script to completion and said the level compiled.
fn check_stub(turn: &Turn, project: &Path) -> Result<String, String> {
    let source = project.join(READ);
    if !turn.read.contains(&source) {
        return Err(format!("the agent read no {READ} through the client"));
    }
    if !turn.written.contains(&project.join(NOTE)) {
        return Err(format!("the agent wrote no {NOTE} through the client"));
    }
    if turn.asked != 1 {
        return Err(format!("{} permission requests, not 1", turn.asked));
    }
    let lines = fs::read_to_string(&source)
        .map_err(|e| format!("{}: {e}", source.display()))?
        .lines()
        .count();
    let note = fs::read_to_string(project.join(NOTE)).unwrap_or_default();
    let expected = format!("{lines} lines in {READ}\n");
    if note != expected {
        return Err(format!("the note says {note:?}, not {expected:?}"));
    }
    for command in SCRIPT {
        let status = turn
            .tools
            .values()
            .find(|(title, _)| title == command)
            .map(|(_, status)| *status);
        if status != Some(Some(ToolStatus::Completed)) {
            return Err(format!("{command}: {status:?} through the agent"));
        }
    }
    if turn.ended != Some(StopReason::EndTurn) {
        return Err(format!("the turn ended {:?}", turn.ended));
    }
    if !turn.said.contains("compiled with no leak") {
        return Err(format!("the agent said {:?}", turn.said));
    }
    Ok(format!(
        "{} tool calls; said {:?}",
        turn.tools.len(),
        turn.said
    ))
}

/// Claude Code's turn: it ended, a level was written in the project during it, and the answer
/// speaks of a leak.
fn check_live(turn: &Turn, project: &Path, since: SystemTime) -> Result<String, String> {
    if turn.ended != Some(StopReason::EndTurn) {
        return Err(format!("the turn ended {:?}", turn.ended));
    }
    let maps = fs::read_dir(project.join("maps")).map_err(|e| format!("maps/: {e}"))?;
    let made = maps.filter_map(Result::ok).any(|entry| {
        entry.path().extension().is_some_and(|ext| ext == "map")
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified >= since)
    });
    if !made {
        return Err("no level was written in maps/".to_owned());
    }
    if !turn.said.to_lowercase().contains("leak") {
        return Err(format!(
            "the answer does not speak of a leak: {:?}",
            turn.said
        ));
    }
    Ok(format!(
        "{} tool calls; said {:?}",
        turn.tools.len(),
        turn.said
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // No spec statement: L-254, the agent journey answers no read or write outside the project
    #[test]
    fn only_the_project_is_read_or_written() {
        let project = Path::new("/work/smokemod");
        assert!(inside(&project.join("progs.src"), project));
        assert!(!inside(Path::new("/work/other/progs.src"), project));
        assert!(!inside(Path::new("/work/smokemod2/progs.src"), project));
        assert!(inside(&project.join("qc/../progs.src"), project));
        assert!(!inside(&project.join("../other/progs.src"), project));
        assert!(!inside(&project.join("qc/../../../src/main.rs"), project));
    }

    // No spec statement: L-254, the stub's turn passes only when every part arrived
    #[test]
    fn the_stub_turn_needs_every_part() {
        let dir = std::env::temp_dir().join(format!("qs-smoke-agent-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap_or_default();
        fs::write(dir.join(READ), "progs.dat\nworld.qc\n").unwrap_or_default();
        fs::write(dir.join(NOTE), "2 lines in progs.src\n").unwrap_or_default();
        let whole = Turn {
            read: vec![dir.join(READ)],
            asked: 1,
            written: vec![dir.join(NOTE)],
            tools: SCRIPT
                .iter()
                .enumerate()
                .map(|(n, command)| {
                    (
                        n.to_string(),
                        ((*command).to_owned(), Some(ToolStatus::Completed)),
                    )
                })
                .collect(),
            said: "The level x compiled with no leak.".to_owned(),
            ended: Some(StopReason::EndTurn),
        };
        assert!(check_stub(&whole, &dir).is_ok());
        let unread = Turn {
            read: Vec::new(),
            ..whole.clone()
        };
        assert!(check_stub(&unread, &dir).is_err());
        let mut failed = whole.clone();
        if let Some(entry) = failed.tools.values_mut().next() {
            entry.1 = Some(ToolStatus::Failed);
        }
        assert!(check_stub(&failed, &dir).is_err());
        let leaked = Turn {
            said: "The level x leaks.".to_owned(),
            ..whole.clone()
        };
        assert!(check_stub(&leaked, &dir).is_err());
        fs::write(dir.join(NOTE), "3 lines in progs.src\n").unwrap_or_default();
        assert!(check_stub(&whole, &dir).is_err());
        let _gone = fs::remove_dir_all(&dir);
    }
}
