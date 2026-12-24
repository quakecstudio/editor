// SPDX-License-Identifier: GPL-3.0-or-later

//! The agent's engine tools (P4-03, AGT-2, PRIN-2): the running game read and driven through
//! the bridge, each answering what the agent can reason over. `engine.inspect` reads edicts,
//! globals or the call stack (BRIDGE-4.9); `engine.console` runs a console command and answers
//! the lines it printed; `engine.screenshot` writes the frame the game draws as a PNG. Each is
//! a function over the bridge's [`Client`], so `cargo xtask bridge-client` runs the same code
//! against the real preview host headless, and a command over the [`Preview`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use qs_commands::{Command, Outcome, Precondition, RegisterError, Registry};
use qs_engine::{
    BridgeEvent, Client, ClientError, Foes, InspectWhat, InventoryKey, Look, MOST_ADVANCE_FRAMES,
    MOST_CONDITIONS, Place, PlayerButton, PlayerInput, Until, ViewTurn, Wading, base64_decode,
};
use qs_sim::{ADDBOT_NO_ROOM, BotSkill};
use qs_units::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{HasPreview, Preview, PreviewError};
use crate::ids::Edict;

/// The id of the command that reads the running game's edicts, globals or call stack.
pub(crate) const ENGINE_INSPECT: &str = "engine.inspect";

/// The id of the command that runs a console command and answers what it printed.
pub(crate) const ENGINE_CONSOLE: &str = "engine.console";

/// The id of the command that writes the running game's frame as a PNG.
pub const ENGINE_SCREENSHOT: &str = "engine.screenshot";

/// The id of the command that brings a bot into the running game.
pub(crate) const GAME_ADD_BOT: &str = "game.add_bot";

/// The id of the command that drops a bot from the running game.
pub(crate) const GAME_REMOVE_BOT: &str = "game.remove_bot";

/// The id of the command that plays the running game as its player, frame by frame.
pub(crate) const GAME_ACT: &str = "game.act";

/// The id of the command that reads the running game's state digest.
pub(crate) const GAME_STATE: &str = "game.state";

/// The id of the command that keeps a named copy of the running game.
pub(crate) const GAME_CHECKPOINT: &str = "game.checkpoint";

/// The id of the command that puts a kept copy of the game back.
pub(crate) const GAME_RESTORE: &str = "game.restore";

/// The id of the command that walks the player to a place.
pub(crate) const GAME_GOTO: &str = "game.goto";

/// The id of the command that has a bot's mind look for the level's exit.
pub(crate) const GAME_FIND_EXIT: &str = "game.find_exit";

/// How long `engine.console` waits for the first line a command prints.
pub(crate) const CONSOLE_WAIT: Duration = Duration::from_secs(2);

/// How long the console stays quiet before `engine.console` takes a command's output as ended.
pub const CONSOLE_QUIET: Duration = Duration::from_millis(250);

/// What `engine.inspect` reads (BRIDGE-4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Inspected {
    /// The edicts in use, each with its number and classname.
    Entities,
    /// One edict's classname and fields; `edict` names it.
    Edict,
    /// Every named global.
    Globals,
    /// The call stack, while the game is stopped in a frame.
    Stack,
}

/// The parameters of `engine.inspect`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EngineInspectParams {
    /// What to read.
    pub what: Inspected,
    /// The edict, for `edict`, which is refused when absent; the other reads take none.
    #[serde(default)]
    pub edict: Option<Edict>,
}

/// The parameters of `engine.console`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EngineConsoleParams {
    /// The console command, such as `give all`.
    pub command: String,
}

/// How well a bot plays (BOT-1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BotSkillParam {
    /// Skill 0.
    Easy,
    /// Skill 1.
    Normal,
    /// Skill 2.
    Hard,
    /// Skill 3.
    Nightmare,
}

impl BotSkillParam {
    /// The skill's number, as `addbot` takes it.
    pub(crate) const fn level(self) -> u8 {
        let skill = match self {
            Self::Easy => BotSkill::Easy,
            Self::Normal => BotSkill::Normal,
            Self::Hard => BotSkill::Hard,
            Self::Nightmare => BotSkill::Nightmare,
        };
        skill.level()
    }
}

/// The parameters of `game.add_bot`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameAddBotParams {
    /// How well it plays; the game's `skill` setting when absent.
    #[serde(default)]
    pub skill: Option<BotSkillParam>,
    /// Its name; the first free name of the list when absent.
    #[serde(default)]
    pub name: Option<String>,
}

/// The parameters of `game.act` (AGPLAY-1.9).
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameActParams {
    /// The buttons held from now on, every other let go; `[]` lets every button go, and the
    /// buttons held before stay held when absent, so a call that only turns or sends an
    /// impulse after one that held `attack` goes on firing.
    #[serde(default)]
    pub buttons: Option<Vec<PlayerButton>>,
    /// How the view turns before the first frame's move: `{"by": [pitch, yaw]}` from where it
    /// looks or `{"to": [pitch, yaw]}`, in degrees; the view stays as it is when absent. A turn
    /// holds its pitch until the player walks forward again; `game.state`'s `aim` is the `to`
    /// that points the gun at what takes damage.
    #[serde(default)]
    pub turn: Option<ViewTurn>,
    /// An impulse to send, from 1 to 255, such as a weapon's number; none is sent when absent.
    #[serde(default)]
    pub impulse: Option<u8>,
    /// Hexen II's inventory key, `left`, `right` or `use`; none is pressed when absent.
    #[serde(default)]
    pub inventory: Option<InventoryKey>,
    /// The host frames to run, 1/72 of a second each, from 1 to 720; 1 when absent, or 720
    /// with `until`.
    #[serde(default)]
    #[schemars(range(min = 1, max = MOST_ADVANCE_FRAMES))]
    pub frames: Option<u32>,
    /// From 1 to 16 conditions, each an object named by its `on`, that end the frames early on
    /// the frame the first of them holds: `death`, `damage`, `sound` (one the player hears from
    /// a foe), `level_change`, `level_end`, `near` (a `point` or an `edict`, and a `distance`),
    /// `removed` (an `edict`) or `field` (an `edict`, a `field` and the `value` it holds); none
    /// when absent.
    #[serde(default)]
    #[schemars(length(min = 1, max = MOST_CONDITIONS))]
    pub until: Option<Vec<Until>>,
}

/// The parameters of `game.checkpoint` and `game.restore` (AGPLAY-3.9).
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameCheckpointParams {
    /// The copy's name, from 1 to 64 bytes; a copy kept under it before is replaced.
    pub name: String,
}

/// The parameters of `game.goto` (AGPLAY-4.19).
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameGotoParams {
    /// The point to walk to, `[x, y, z]` in map units; give this or `edict`, which is walked
    /// to when absent.
    #[serde(default)]
    pub point: Option<Vec3>,
    /// The edict to walk to, where a player stands on it, one `game.state` has listed on the
    /// level; give this or `point`, which is walked to when absent.
    #[serde(default)]
    pub edict: Option<Edict>,
    /// The most whole host frames the walk runs, from 1 to 720; 720 when absent.
    #[serde(default)]
    #[schemars(range(min = 1, max = MOST_ADVANCE_FRAMES))]
    pub frames: Option<u32>,
    /// Whether the route may go through slime and lava: `through` (the default), as a bot
    /// goes where no dry way is shorter by far, or `dry`, keeping out of them.
    #[serde(default)]
    pub wading: Wading,
    /// What the walk does about the foes it meets: `stop` (the default), ending at `foe`,
    /// `sound` and `damage`, or `pass`, running on past them and through damage.
    #[serde(default)]
    pub foes: Foes,
}

impl GameGotoParams {
    /// The place to walk to (AGPLAY-4.17).
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for both a point and an edict, neither, or a point that is
    /// not three finite numbers, before anything is sent.
    fn place(&self) -> Result<Place, PreviewError> {
        let bad = || PreviewError::BadValue {
            field: "point".to_owned(),
            kind: "list of three finite numbers, or an edict in its place".to_owned(),
        };
        match (self.point, self.edict) {
            (Some(point), None) if point.get().iter().all(|axis| axis.is_finite()) => {
                Ok(Place::Point { point: point.get() })
            }
            (None, Some(edict)) => Ok(Place::Edict {
                edict: qc_edict::EdictNumber::from(edict).index(),
            }),
            (Some(_), _) | (None, None) => Err(bad()),
        }
    }
}

/// `frames` as a command that runs at most so many takes them, the host's own most when absent
/// (AGPLAY-4.17, AGPLAY-6.1).
///
/// # Errors
///
/// [`PreviewError::BadValue`] for a number outside 1 to [`MOST_ADVANCE_FRAMES`], before anything is sent.
fn most_frames(frames: Option<u32>) -> Result<Option<u32>, PreviewError> {
    match frames {
        Some(frames) if !(1..=MOST_ADVANCE_FRAMES).contains(&frames) => {
            Err(PreviewError::BadValue {
                field: "frames".to_owned(),
                kind: format!("whole number from 1 to {MOST_ADVANCE_FRAMES}"),
            })
        }
        frames => Ok(frames),
    }
}

/// The parameters of `game.find_exit` (AGPLAY-6.1).
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameFindExitParams {
    /// The most whole host frames it runs, from 1 to 720; 720 when absent.
    #[serde(default)]
    #[schemars(range(min = 1, max = MOST_ADVANCE_FRAMES))]
    pub frames: Option<u32>,
}

/// The parameters of `game.state` (AGPLAY-2.7).
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameStateParams {
    /// How far from the player, in map units, the entities are listed: a number above 0; the
    /// host's own 1024 when absent.
    #[serde(default)]
    pub radius: Option<f64>,
    /// How closely the view lists the places in sight: `wide` (the default), one to a cube of 128
    /// units, to explore by, or `close`, one to a cube of 32, to search a room by.
    #[serde(default)]
    pub look: Look,
}

impl GameStateParams {
    /// The radius asked for (AGPLAY-2.1).
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for a radius that is not a number above 0, before anything
    /// is sent.
    fn radius(&self) -> Result<Option<f64>, PreviewError> {
        match self.radius {
            Some(radius) if !(radius.is_finite() && radius > 0.0) => Err(PreviewError::BadValue {
                field: "radius".to_owned(),
                kind: "number above 0".to_owned(),
            }),
            radius => Ok(radius),
        }
    }
}

impl GameActParams {
    /// The frames to run: `frames`; when absent 1, or [`MOST_ADVANCE_FRAMES`] with `until`
    /// (AGPLAY-1.9, AGPLAY-3.9).
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for a number outside 1 to [`MOST_ADVANCE_FRAMES`], before
    /// anything is sent, so a refused call changes nothing.
    fn frames(&self) -> Result<u32, PreviewError> {
        let absent = if self.until.is_some() {
            MOST_ADVANCE_FRAMES
        } else {
            1
        };
        let frames = self.frames.unwrap_or(absent);
        if (1..=MOST_ADVANCE_FRAMES).contains(&frames) {
            Ok(frames)
        } else {
            Err(PreviewError::BadValue {
                field: "frames".to_owned(),
                kind: format!("whole number from 1 to {MOST_ADVANCE_FRAMES}"),
            })
        }
    }

    /// The conditions to wait on (AGPLAY-3.1, AGPLAY-3.9), none when absent.
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for an empty list, more than [`MOST_CONDITIONS`], or a
    /// condition that cannot be waited on, before anything is sent.
    fn until(&self) -> Result<&[Until], PreviewError> {
        let Some(until) = &self.until else {
            return Ok(&[]);
        };
        if !(1..=MOST_CONDITIONS).contains(&until.len()) {
            return Err(PreviewError::BadValue {
                field: "until".to_owned(),
                kind: format!("list of 1 to {MOST_CONDITIONS} conditions"),
            });
        }
        for condition in until {
            condition.check().map_err(|why| PreviewError::BadValue {
                field: "until".to_owned(),
                kind: why.to_string(),
            })?;
        }
        Ok(until)
    }

    /// What the player's `input` asks.
    fn input(&self) -> PlayerInput {
        PlayerInput {
            buttons: self.buttons.clone(),
            turn: self.turn,
            impulse: self.impulse,
            inventory: self.inventory,
        }
    }
}

/// A bot's name as a console line takes it (BOT-9.3): quoted, its own quotes and control
/// characters, a line's end among them, left out.
fn quoted_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|&c| c != '"' && !c.is_control())
        .collect();
    format!(" \"{kept}\"")
}

impl GameAddBotParams {
    /// What the command answers for the console's `lines`: them, and after a refusal for want
    /// of a free slot how to start a game with room for bots (BOT-9.6).
    fn answered(mut lines: Vec<String>) -> Vec<String> {
        if lines.iter().any(|line| line.starts_with(ADDBOT_NO_ROOM)) {
            lines.push(NO_ROOM_REMEDY.to_owned());
        }
        lines
    }

    /// The console line: `addbot [skill] ["name"]` (BOT-9.3).
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for a name of digits alone with no skill, which `addbot`
    /// would take for the skill (BOT-1.4).
    pub(crate) fn console_line(&self) -> Result<String, PreviewError> {
        let digits = |name: &String| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit());
        if self.skill.is_none() && self.name.as_ref().is_some_and(digits) {
            return Err(PreviewError::BadValue {
                field: "name".to_owned(),
                kind: "skill beside a name of digits alone".to_owned(),
            });
        }
        let skill = self.skill.map(|skill| format!(" {}", skill.level()));
        let name = self.name.as_deref().map(quoted_name);
        Ok(format!(
            "addbot{}{}",
            skill.unwrap_or_default(),
            name.unwrap_or_default()
        ))
    }
}

/// The parameters of `game.remove_bot`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameRemoveBotParams {
    /// The bot's name; the bot in the highest slot when absent.
    #[serde(default)]
    pub name: Option<String>,
}

impl GameRemoveBotParams {
    /// The console line: `removebot ["name"]` (BOT-9.3).
    #[must_use]
    pub(crate) fn console_line(&self) -> String {
        format!(
            "removebot{}",
            self.name.as_deref().map_or_default(quoted_name)
        )
    }
}

/// A size to draw a screenshot at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShotSize {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

/// The parameters of `engine.screenshot`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EngineScreenshotParams {
    /// Where to write the PNG; `build/screenshots/screenshot-<n>.png` in the project, the
    /// first `n` from 1 not taken, when absent.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// The size to draw it at; the game's own when absent.
    #[serde(default)]
    pub size: Option<ShotSize>,
}

/// A screenshot written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Screenshot {
    /// The PNG.
    pub path: PathBuf,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

/// What a console command printed, and every event that came with it.
#[derive(Debug)]
pub struct ConsoleOutput {
    /// The text of each `console/line` after the command, in order.
    pub lines: Vec<String>,
    /// Every event received, those from before the command first, for the preview to take.
    pub events: Vec<BridgeEvent>,
}

impl EngineInspectParams {
    /// Reads what these parameters ask of the game behind `client` (BRIDGE-4.9), answered as the
    /// host answers it.
    ///
    /// # Errors
    ///
    /// [`PreviewError::BadValue`] for `edict` with no edict, or the bridge's error.
    pub fn inspect(&self, client: &mut Client) -> Result<Value, PreviewError> {
        let what = match (self.what, self.edict) {
            (Inspected::Entities, _) => InspectWhat::Entities,
            (Inspected::Globals, _) => InspectWhat::Globals,
            (Inspected::Stack, _) => InspectWhat::Stack,
            (Inspected::Edict, Some(edict)) => InspectWhat::Edict(edict.into()),
            (Inspected::Edict, None) => {
                return Err(PreviewError::BadValue {
                    field: "edict".to_owned(),
                    kind: "edict number".to_owned(),
                });
            }
        };
        Ok(client.inspect(what)?)
    }
}

/// Runs `command` in the console of the game behind `client` and gathers the lines it printed:
/// the first `console/line` that comes within `within`, then each that follows until none has
/// come for `quiet` (BRIDGE-4.9). A command that prints nothing in time answers no lines.
///
/// # Errors
///
/// The bridge's error, or [`ClientError::Closed`] when the host went away.
pub fn console_output(
    client: &mut Client,
    command: &str,
    within: Duration,
    quiet: Duration,
) -> Result<ConsoleOutput, ClientError> {
    let mut events = client.take_events();
    let before = events.len();
    client.console(command)?;
    let mut lines_seen = Vec::new();
    let mut wait = within;
    loop {
        match client.wait_event("console/line", wait) {
            Ok(line) => lines_seen.push(line),
            Err(ClientError::Timeout) => break,
            Err(error) => return Err(error),
        }
        wait = quiet;
    }
    // The other events that came meanwhile, then the lines, which the console panel shows in
    // the order they came after them.
    events.extend(client.take_events());
    events.extend(lines_seen);
    let lines = events
        .iter()
        .skip(before)
        .filter(|event| event.method == "console/line")
        .map(|event| {
            event
                .params
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    Ok(ConsoleOutput { lines, events })
}

/// Writes the frame the game behind `client` draws, at `size` or its own, to `path` as a PNG
/// (BRIDGE-4.9), making its folder.
///
/// # Errors
///
/// The bridge's error, [`ClientError::Unsupported`] when the answer holds no PNG, or
/// [`PreviewError::Write`] when the file cannot be written.
pub fn screenshot_to(
    client: &mut Client,
    path: &Path,
    size: Option<ShotSize>,
) -> Result<Screenshot, PreviewError> {
    let answer = client.screenshot(size.map(|s| (s.width, s.height)))?;
    let png = answer
        .get("png")
        .and_then(Value::as_str)
        .and_then(base64_decode)
        .ok_or_else(|| ClientError::Unsupported("screenshot".to_owned()))?;
    let dimension = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or_default()
    };
    let write = |error| PreviewError::Write(path.to_path_buf(), error);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(write)?;
    }
    std::fs::write(path, png).map_err(write)?;
    Ok(Screenshot {
        path: path.to_path_buf(),
        width: dimension("width"),
        height: dimension("height"),
    })
}

/// The first `build/screenshots/screenshot-<n>.png` under `project`, from 1, that is not there.
#[must_use]
pub(crate) fn next_screenshot_path(project: &Path) -> PathBuf {
    let folder = project.join("build").join("screenshots");
    (1_u32..)
        .map(|n| folder.join(format!("screenshot-{n}.png")))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join("screenshot.png"))
}

impl Preview {
    /// Runs `command` in the game's console and answers the lines it printed, the console
    /// panel taking them too.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub(crate) fn console_lines(&mut self, command: &str) -> Result<Vec<String>, PreviewError> {
        self.push_line(&format!("] {command}"), "print");
        let output = console_output(self.live_client()?, command, CONSOLE_WAIT, CONSOLE_QUIET)?;
        for event in &output.events {
            self.take_event(&event.method, &event.params);
        }
        Ok(output.lines)
    }
}

/// `engine.inspect`: reads the running game's edicts, globals or call stack.
struct EngineInspect;

impl<C: HasPreview + 'static> Command<C> for EngineInspect {
    const ID: &'static str = ENGINE_INSPECT;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Reads the running game: the edicts in use, one edict's \
        fields, every named global, or the call stack while stopped in a frame.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = EngineInspectParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: EngineInspectParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let answer = params.inspect(preview.live_client()?)?;
        Ok(Outcome::outside_history(answer))
    }
}

/// `engine.console`: runs a console command and answers what it printed.
struct EngineConsole;

impl<C: HasPreview + 'static> Command<C> for EngineConsole {
    const ID: &'static str = ENGINE_CONSOLE;
    const SUMMARY: &'static str = "Runs a command in the running game's console and answers \
        the lines it printed.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = EngineConsoleParams;
    type Output = Vec<String>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: EngineConsoleParams,
    ) -> Result<Outcome<Vec<String>, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let lines = preview.console_lines(&params.command)?;
        Ok(Outcome::outside_history(lines))
    }
}

/// `engine.screenshot`: writes the running game's frame as a PNG.
struct EngineScreenshot;

impl<C: HasPreview + 'static> Command<C> for EngineScreenshot {
    const ID: &'static str = ENGINE_SCREENSHOT;
    const SUMMARY: &'static str = "Writes the frame the running game draws as a PNG, in the \
        project's build/screenshots unless a path is given, and answers where and its size.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = EngineScreenshotParams;
    type Output = Screenshot;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: EngineScreenshotParams,
    ) -> Result<Outcome<Screenshot, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let path = match params.path {
            Some(path) => path,
            None => next_screenshot_path(
                workbench
                    .root()
                    .ok_or(PreviewError::Build(crate::WorkbenchError::NoProject))?,
            ),
        };
        let shot = screenshot_to(preview.live_client()?, &path, params.size)?;
        Ok(Outcome::outside_history(shot))
    }
}

/// `game.add_bot`: brings a bot into the running game (BOT-9.3).
struct GameAddBot;

impl<C: HasPreview + 'static> Command<C> for GameAddBot {
    const ID: &'static str = GAME_ADD_BOT;
    const SUMMARY: &'static str = "Brings a bot into the running game, which needs room for \
        another player: a coop or deathmatch game, as preview.play's game or preview.set_game \
        starts one. Answers what the console printed.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameAddBotParams;
    type Output = Vec<String>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameAddBotParams,
    ) -> Result<Outcome<Vec<String>, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let lines = preview.console_lines(&params.console_line()?)?;
        Ok(Outcome::outside_history(GameAddBotParams::answered(lines)))
    }
}

/// `game.act`: plays the running game as its player, frame by frame (AGPLAY-1.9).
struct GameAct;

impl<C: HasPreview + 'static> Command<C> for GameAct {
    const ID: &'static str = GAME_ACT;
    const SUMMARY: &'static str = "Plays the running game as its player, then answers how that \
        went. It holds the buttons given and lets go the rest. The buttons are forward, back, \
        moveleft, moveright, moveup, movedown, jump, attack, use, speed, and Hexen II's crouch. \
        With no buttons given the held ones stay held, and [] lets all go. It turns the view, and \
        sends an impulse or Hexen II's inventory key. It then runs that many frames of 1/72 s on \
        the stopped clock. The answer has the frames run, how they ended, the server's time, and \
        the state digest after the last frame, as game.state answers it. The frames end with \
        done, error, breakpoint, no_level, death when the player died, level_end when the level's \
        end showed, or the until condition that held first, its place in met. Frames that end \
        with death or level_end let go every button. With until the frames stop on the first \
        frame one of its conditions holds. The conditions are death, damage, sound (one the \
        player hears start from a foe), level_change, level_end, near a point or an edict, an \
        edict removed, or an edict's field holding a value. The game stays paused between calls \
        until preview.resume.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameActParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameActParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let frames = params.frames()?;
        let answer = preview.act(&params.input(), frames, params.until()?)?;
        Ok(Outcome::outside_history(answer))
    }
}

/// `game.state`: the running game's state digest (AGPLAY-2.7).
struct GameStateCommand;

impl<C: HasPreview + 'static> Command<C> for GameStateCommand {
    const ID: &'static str = GAME_STATE;
    const SUMMARY: &'static str = "Reads the running game's state as its player sees it. The level \
        is its map, title and time. The player is alive, dead, intermission, finale, loading or \
        no_level. The status bar shows health, armour, ammunition, weapon, ammunition counts and \
        items, or Hexen II's class, health, armour class, mana, level and inventory. The player \
        has an origin, velocity, view angles, footing and water level. The entities are those the \
        player's client was sent within the radius that the player could see, nearest first. Each \
        has its edict, classname, health, origin, model and distance. One that takes damage also \
        has whether a shot from the gun reaches it and the turn that aims the gun at it. The \
        sounds are those the player heard since the last answer. Each has the edict it came from, \
        where, how far and how loud on the left and the right. To explore by, it has what the \
        player sees. The places of the level's routes in sight within the radius come one to each \
        cube of 128 units, each visited or not and whether it is in slime or lava. With look \
        close they come one to each cube of 32 units: with nothing left to explore, that finds \
        a doorway or a corner beside a way already walked. The teleport, \
        lava, slime and water surfaces in sight are listed, and the foes in sight, each with the \
        shot and the aim. This waits while the level's routes are made, up to ten minutes on a \
        large map; the view is null when the map gives none.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameStateParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameStateParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let radius = params.radius()?;
        Ok(Outcome::outside_history(
            preview.game_state(radius, params.look)?,
        ))
    }
}

/// `game.checkpoint`: keeps a named copy of the running game (AGPLAY-3.9).
struct GameCheckpoint;

impl<C: HasPreview + 'static> Command<C> for GameCheckpoint {
    const ID: &'static str = GAME_CHECKPOINT;
    const SUMMARY: &'static str = "Keeps a copy of the running game under a name, to put back with \
        game.restore. The copy has the world, the player's client and input, the bots and the \
        buttons game.act holds, as they are between frames. Edits made while paused are not kept, \
        and a restore drops them. A copy is kept until the game stops or its progs are reloaded; \
        up to 32 at once. Answers the name, the map and the server's time.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameCheckpointParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameCheckpointParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        Ok(Outcome::outside_history(preview.checkpoint(&params.name)?))
    }
}

/// `game.restore`: puts a kept copy of the game back (AGPLAY-3.9).
struct GameRestore;

impl<C: HasPreview + 'static> Command<C> for GameRestore {
    const ID: &'static str = GAME_RESTORE;
    const SUMMARY: &'static str = "Puts back the copy of the game game.checkpoint kept under \
        the name, its level loaded first when another is running, and leaves the game paused; \
        the same game.act calls from it then run as they did from the checkpoint. The copy \
        stays kept. Answers the state digest, as game.state answers it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameCheckpointParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameCheckpointParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        Ok(Outcome::outside_history(preview.restore(&params.name)?))
    }
}

/// `game.goto`: walks the player to a place (AGPLAY-4.19).
struct GameGoto;

impl<C: HasPreview + 'static> Command<C> for GameGoto {
    const ID: &'static str = GAME_GOTO;
    const SUMMARY: &'static str = "Walks the player to a point or an edict along the route the \
        bots take, holding the player's own buttons. It runs, jumps gaps and ledges, swims and \
        waits on lifts, for at most the frames given. It pauses the game first. The walk stops at \
        the first of these: the player died (death), the level's end showed (level_end), a level \
        loaded (level_change), damage taken (damage), a foe the state has not listed coming into \
        sight (foe), a sound heard from a foe out of sight (sound), the place reached or the edict \
        touched (arrived), no progress in two seconds (stuck), or every frame run (done). With no \
        route it runs no frame (no_route). The next walks' routes go round the door or wall a walk \
        was stuck on, the way it was going, until a walk to an edict arrives, a level loads or a \
        checkpoint is restored. An edict is taken only once the state has listed it on the level, \
        in entities or view.foes. With wading dry the route keeps out of slime and lava; with foes \
        pass the walk runs on past foes and through damage. Answers as game.act does: the frames \
        run, the end, the server's time and the state digest, and with a route its length, the \
        straight distance to the place and how far from it the walk ended.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameGotoParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameGotoParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let to = params.place()?;
        let frames = most_frames(params.frames)?;
        let (_, preview) = context.workbench_and_preview();
        Ok(Outcome::outside_history(preview.goto(
            to,
            frames,
            params.wading,
            params.foes,
        )?))
    }
}

/// `game.find_exit`: has a bot's mind play the player (AGPLAY-6.1).
struct GameFindExit;

impl<C: HasPreview + 'static> Command<C> for GameFindExit {
    const ID: &'static str = GAME_FIND_EXIT;
    const SUMMARY: &'static str = "Has a bot play the player, which looks for the level's exit, in \
        Quake and Hexen II. It \
        goes by what it has seen, uses what it finds, and fights the foes it meets, for at most the \
        frames given. It pauses the game first. It stops at the first of these: the player died \
        (death), the level's end showed (level_end), a level loaded (level_change), every frame run \
        (done), or no way out found from where the player is (no_route). What it has learnt of the \
        level is kept for the next call, until a level loads. Called with the player dead, it begins \
        again first. Answers as game.act does: the frames run, the end, the server's time and the \
        state digest.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameFindExitParams;
    type Output = Value;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameFindExitParams,
    ) -> Result<Outcome<Value, C>, PreviewError> {
        let frames = most_frames(params.frames)?;
        let (_, preview) = context.workbench_and_preview();
        Ok(Outcome::outside_history(preview.find_exit(frames)?))
    }
}

/// How to start a game with room for a bot, after the console's refusal.
pub(crate) const NO_ROOM_REMEDY: &str = "To play with bots, start a coop or deathmatch game, \
    which has room for at least 8 players: preview.play with game {\"mode\": \"deathmatch\", \
    \"bots\": 1}, preview.set_game before Play, or Play options in the toolbar.";

/// `game.remove_bot`: drops a bot from the running game (BOT-9.3).
struct GameRemoveBot;

impl<C: HasPreview + 'static> Command<C> for GameRemoveBot {
    const ID: &'static str = GAME_REMOVE_BOT;
    const SUMMARY: &'static str = "Drops a bot from the running game, the one named or the \
        last brought in, and answers what the console printed.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = GameRemoveBotParams;
    type Output = Vec<String>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: GameRemoveBotParams,
    ) -> Result<Outcome<Vec<String>, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let lines = preview.console_lines(&params.console_line())?;
        Ok(Outcome::outside_history(lines))
    }
}

/// Registers `engine.inspect`, `engine.console`, `engine.screenshot`, `game.add_bot`,
/// `game.remove_bot`, `game.act`, `game.state`, `game.checkpoint` and `game.restore`.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub(crate) fn register_engine<C: HasPreview + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(EngineInspect)?;
    registry.register(EngineConsole)?;
    registry.register(EngineScreenshot)?;
    registry.register(GameAddBot)?;
    registry.register(GameRemoveBot)?;
    registry.register(GameAct)?;
    registry.register(GameStateCommand)?;
    registry.register(GameCheckpoint)?;
    registry.register(GameRestore)?;
    registry.register(GameGoto)?;
    registry.register(GameFindExit)
}

#[cfg(test)]
mod tests;
