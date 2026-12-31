// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic scenarios (`docs/spec/scenario.md`, SCN; P3-19): a route of the engine oracle
//! (DIFF-16.1) with a seed, a player start, assertions on globals and fields, and screenshots,
//! played in a [`World`] in the process. `play` runs the steps and shows the world to a
//! visitor, which the server simulation differential reads frame by frame; `run` checks a
//! scenario's assertions and answers with a [`Report`].

use std::fmt;

use qc_progs::{Game, GameProfile, Progs};
use qs_units::Vec3;
use serde::Serialize;

pub use qs_units::{Degrees, Seconds};

use crate::console::ConsoleName;
use crate::{
    CLIENT_EDICT, ClientId, EditError, LISTEN_SLOTS, MAX_SCOREBOARD, MaxPlayers, NamedValue,
    QcValue, State, UserCmd, World, WorldError, atoi, spawn::ftoi,
};

/// One server frame's length when a scenario does not say: `Host_FilterTime`'s shortest.
pub const SCN_FRAMETIME: Seconds = Seconds::new(1.0 / 72.0);

/// The frame in which a Quake or Hexen II client sends `begin` (SCN-2.11, DIFF-16.1): it
/// connects in frame 1 and answers each signon stage in the next frame.
const ENTERED: usize = 4;

/// A scenario as SCN-1 reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    /// The engine's command line words its `engine` lines give.
    pub engine: Vec<String>,
    /// The map.
    pub map: String,
    /// A server frame's length.
    pub frametime: Seconds,
    /// The state the server's random source starts at, `None` for MOVE-6.1's 1 (SCN-1.3).
    pub seed: Option<u32>,
    /// The local clients, 1 to 16, each connecting in frame 1 (DIFF-16.7).
    pub players: usize,
    /// Where the player is put once it has entered the game (SCN-1.4).
    pub start: Option<Start>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// When each client sends each string command, in place of DIFF-16.7's signon stages and
    /// the `cmd` lines; `None` for those (QW-8.5).
    pub schedule: Option<SignonSchedule>,
}

/// A schedule line's fields: the frame, the client and the command (QW-8.5).
const SCHEDULE_FIELDS: usize = 3;

/// The string commands QuakeWorld's clients send, each with the server frame that reads it
/// (QW-8.5): what the QuakeWorld server oracle writes, `<frame> <client> <command>` a line,
/// the client counted from 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignonSchedule {
    commands: Vec<(usize, ClientId, String)>,
}

impl SignonSchedule {
    /// Reads the oracle's schedule `text`.
    ///
    /// # Errors
    ///
    /// [`ScenarioError`] for a line that is not a frame from 1, a client from 1 to 16 and a
    /// command.
    pub fn parse(text: &str) -> Result<Self, ScenarioError> {
        let mut commands = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let error = || ScenarioError {
                line: number.saturating_add(1),
                message: "a schedule line is <frame> <client> <command>".to_owned(),
            };
            let mut parts = line.splitn(SCHEDULE_FIELDS, ' ');
            let frame = parts
                .next()
                .and_then(|word| word.parse::<usize>().ok())
                .filter(|&frame| frame >= 1)
                .ok_or_else(error)?;
            let client = parts
                .next()
                .and_then(|word| word.parse::<usize>().ok())
                .and_then(|n| ClientId::new(n.checked_sub(1)?))
                .ok_or_else(error)?;
            let command = parts.next().filter(|c| !c.is_empty()).ok_or_else(error)?;
            commands.push((frame, client, command.to_owned()));
        }
        Ok(Self { commands })
    }

    /// The commands `client` sends for server frame `frame`, in order; `connect` carries the
    /// userinfo the oracle's client sends, `CL_SendConnectPacket`'s with id's defaults and the
    /// client's name (QW-8.5, QW-9.5).
    fn at(&self, frame: usize, client: ClientId) -> impl Iterator<Item = String> + '_ {
        self.commands
            .iter()
            .filter(move |(at, who, _)| *at == frame && *who == client)
            .map(move |(_, _, command)| {
                if command == "connect" {
                    client.connect_line()
                } else {
                    command.clone()
                }
            })
    }
}

/// A player start: an origin and a yaw (SCN-1.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// Where the player stands.
    pub origin: Vec3,
    /// Which way it faces.
    pub yaw: Degrees,
}

/// One step of a scenario.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A client string command of a client, read in the next frame (DIFF-16.7).
    Command(ClientId, String),
    /// A line typed at the server's console, run in the next frame (DIFF-16.6).
    Console(String),
    /// The move a client sends each frame from now on (DIFF-16.7).
    Move(ClientId, UserCmd),
    /// Frames to run.
    Frames(u32),
    /// An assertion, checked here (SCN-1.5).
    Expect(Expectation),
    /// A screenshot asked for here, by its name (SCN-1.6).
    Screenshot(String),
}

/// An assertion (SCN-1.5): a target, how it compares and what with.
#[derive(Clone, Debug, PartialEq)]
pub struct Expectation {
    /// The line it is on, from 1.
    pub line: usize,
    /// The line's text after `expect `.
    pub text: String,
    /// What is read.
    pub target: Target,
    /// How it compares.
    pub op: Op,
    /// What it is compared with.
    pub value: Expected,
}

/// What an assertion reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A named global.
    Global(String),
    /// A named field of an edict.
    Field(Edict, String),
}

/// Which edict an assertion reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edict {
    /// This edict number.
    Number(usize),
    /// The player, edict 1.
    Player,
    /// The lowest-numbered edict in use with this classname.
    Classname(String),
}

/// A comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `<`, floats only.
    Lt,
    /// `<=`, floats only.
    Le,
    /// `>`, floats only.
    Gt,
    /// `>=`, floats only.
    Ge,
}

impl Op {
    /// The operator `word` writes.
    fn of(word: &str) -> Option<Self> {
        Some(match word {
            "==" => Self::Eq,
            "!=" => Self::Ne,
            "<" => Self::Lt,
            "<=" => Self::Le,
            ">" => Self::Gt,
            ">=" => Self::Ge,
            _ => return None,
        })
    }

    /// Whether it orders, which only floats do.
    const fn orders(self) -> bool {
        match self {
            Self::Eq | Self::Ne => false,
            Self::Lt | Self::Le | Self::Gt | Self::Ge => true,
        }
    }

    /// Whether `ordering`, the read value against the expected one, satisfies it.
    fn holds(self, ordering: Option<std::cmp::Ordering>) -> bool {
        use std::cmp::Ordering::{Equal, Greater, Less};
        matches!(
            (self, ordering),
            (Self::Eq, Some(Equal))
                | (Self::Ne, Some(Less | Greater) | None)
                | (Self::Lt, Some(Less))
                | (Self::Gt, Some(Greater))
                | (Self::Le, Some(Less | Equal))
                | (Self::Ge, Some(Greater | Equal))
        )
    }
}

/// The value an assertion compares with.
#[derive(Clone, Debug, PartialEq)]
pub enum Expected {
    /// A float.
    Float(f32),
    /// A vector.
    Vector([f32; 3]),
    /// A string.
    String(String),
    /// An edict, `#n`.
    Entity(usize),
}

/// Why a scenario's text does not read: its line, from 1, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioError {
    /// The line, 0 for the scenario as a whole.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ScenarioError {}

impl Scenario {
    /// Reads `text` as SCN-1 says.
    ///
    /// # Errors
    ///
    /// [`ScenarioError`] for a word SCN-1 does not list, a line whose rest does not read as its
    /// word says, a second `seed` or `start`, or no `map`.
    pub fn parse(text: &str) -> Result<Self, ScenarioError> {
        let mut scenario = Self {
            engine: Vec::new(),
            map: String::new(),
            frametime: SCN_FRAMETIME,
            seed: None,
            players: 1,
            start: None,
            steps: Vec::new(),
            schedule: None,
        };
        for (number, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            let at = number.saturating_add(1);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let error = |message: &str| ScenarioError {
                line: at,
                message: message.to_owned(),
            };
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            match word {
                "engine" => scenario.engine.push(rest.to_owned()),
                "map" => rest.clone_into(&mut scenario.map),
                "frametime" => {
                    scenario.frametime = rest
                        .parse()
                        .ok()
                        .filter(|t: &f64| *t > 0.0 && *t <= 1.0)
                        .map(Seconds::new)
                        .ok_or_else(|| error("frametime is above 0, at most 1"))?;
                }
                "players" => {
                    if !scenario.steps.is_empty() {
                        return Err(error("players comes before the frames"));
                    }
                    scenario.players = rest
                        .parse()
                        .ok()
                        .filter(|n| (1..=MAX_SCOREBOARD).contains(n))
                        .ok_or_else(|| error("players is a count from 1 to 16"))?;
                }
                "cmd" => {
                    let (client, rest) = client_of(rest).ok_or_else(|| error(CLIENT))?;
                    if client.slot() >= scenario.players {
                        return Err(error(&client.past_players(scenario.players)));
                    }
                    scenario.steps.push(Step::Command(client, rest.to_owned()));
                }
                "console" => scenario.steps.push(Step::Console(rest.to_owned())),
                "move" => {
                    let (client, rest) = client_of(rest).ok_or_else(|| error(CLIENT))?;
                    if client.slot() >= scenario.players {
                        return Err(error(&client.past_players(scenario.players)));
                    }
                    let cmd = parse_move(rest).ok_or_else(|| {
                        error("move is pitch yaw roll forward side up buttons impulse")
                    })?;
                    scenario.steps.push(Step::Move(client, cmd));
                }
                "frames" => scenario.steps.push(Step::Frames(
                    rest.parse()
                        .ok()
                        .filter(|n| *n >= 1)
                        .ok_or_else(|| error("frames is a count from 1"))?,
                )),
                "seed" => {
                    if scenario.seed.is_some() {
                        return Err(error("a second seed"));
                    }
                    scenario.seed = Some(
                        rest.parse()
                            .map_err(|_| error("seed is a whole number from 0 to 4294967295"))?,
                    );
                }
                "start" => {
                    if scenario.start.is_some() {
                        return Err(error("a second start"));
                    }
                    let numbers = floats(rest).ok_or_else(|| error("start is x y z yaw"))?;
                    let [x, y, z, yaw] = numbers[..] else {
                        return Err(error("start is x y z yaw"));
                    };
                    scenario.start = Some(Start {
                        origin: Vec3::new(x, y, z),
                        yaw: Degrees::new(yaw),
                    });
                }
                "expect" => scenario.steps.push(Step::Expect(
                    parse_expect(rest, at).map_err(|m| error(&m.to_string()))?,
                )),
                "screenshot" => {
                    let named = !rest.is_empty()
                        && rest
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                    if !named {
                        return Err(error("screenshot is a name of letters, digits, - and _"));
                    }
                    scenario.steps.push(Step::Screenshot(rest.to_owned()));
                }
                _ => return Err(error("unknown line")),
            }
        }
        if scenario.map.is_empty() {
            return Err(ScenarioError {
                line: 0,
                message: "no map line".to_owned(),
            });
        }
        Ok(scenario)
    }

    /// Plays the scenario in `world`, settled on its map (SCN-2.11): the client connects in frame 1
    /// and signs on as its game's client does, `start` puts the player once it has entered the
    /// game, and each step runs in order, `driver` before each frame. `visit` sees the world after the map
    /// settled and after each frame
    /// (with the frame's number), and at each assertion and screenshot; it stops the play by
    /// answering `false`. Returns the frames run.
    ///
    /// # Errors
    ///
    /// [`PlayError`]: a frame's run error, a start the player could not be moved to, or the
    /// visitor's error.
    pub fn play<E>(
        &self,
        world: &mut World,
        progs: &Progs<'_>,
        driver: &mut dyn Driver,
        mut visit: impl FnMut(Moment<'_>, usize, &World) -> Result<bool, E>,
    ) -> Result<usize, PlayError<E>> {
        let slots = world.maxplayers().get();
        if self.players > slots {
            return Err(PlayError::Players {
                players: self.players,
                slots,
            });
        }
        let mut frame = 0_usize;
        if !visit(Moment::Frame, frame, world).map_err(PlayError::Visit)? {
            return Ok(frame);
        }
        let clients: Vec<ClientId> = (0..self.players).filter_map(ClientId::new).collect();
        let mut cmds = vec![UserCmd::default(); clients.len()];
        // A schedule's route places its player itself.
        let mut start = self.start.filter(|_| self.schedule.is_none());
        for step in &self.steps {
            match step {
                Step::Move(client, next) => {
                    if let Some(cmd) = cmds.get_mut(client.slot()) {
                        *cmd = *next;
                    }
                }
                // QW-8.5: a schedule holds the `cmd` lines too, each at the frame it is read.
                Step::Command(client, text) => {
                    if self.schedule.is_none() {
                        world.client_command(*client, text);
                    }
                }
                Step::Console(text) => {
                    world.console(text);
                    world.console("\n");
                }
                Step::Expect(expectation) => {
                    if !visit(Moment::Expect(expectation), frame, world)
                        .map_err(PlayError::Visit)?
                    {
                        return Ok(frame);
                    }
                }
                Step::Screenshot(name) => {
                    if !visit(Moment::Screenshot(name), frame, world).map_err(PlayError::Visit)? {
                        return Ok(frame);
                    }
                }
                Step::Frames(count) => {
                    for _ in 0..*count {
                        frame = frame.saturating_add(1);
                        // DIFF-16.1, DIFF-16.7, PHYS-10.7: each client connects in frame 1 and
                        // answers each signon stage in the next frame, as the oracle's do.
                        for (&client, cmd) in clients.iter().zip(&cmds) {
                            match (&self.schedule, world.game()) {
                                (Some(schedule), _) => {
                                    for text in schedule.at(frame, client) {
                                        world.client_command(client, &text);
                                    }
                                }
                                // SCN-2.4: QuakeWorld's client connects out of band, asks
                                // for the level with `new`, answers the server's lists and
                                // signon buffer with the level's count and the map's
                                // checksum, and begins once its `spawn` is answered.
                                (None, Game::QuakeWorld) => match frame {
                                    1 => world.client_command(client, client.connect_line()),
                                    2 => {
                                        world.client_command(client, "new");
                                        let (signon, begin) = world.signon_commands_quakeworld();
                                        for text in signon.into_iter().chain([begin]) {
                                            world.client_command(client, text);
                                        }
                                    }
                                    _ => {}
                                },
                                (None, Game::Quake | Game::Hexen2) => match frame {
                                    1 => world.connect_next_frame(client),
                                    2 => world.client_command(client, "prespawn"),
                                    3 => {
                                        world.client_command(client, client.signon_name());
                                        // DIFF-16.9: Hexen II's client sends its class
                                        // between the two.
                                        match world.game() {
                                            Game::Hexen2 => {
                                                let class = world
                                                    .setting("_cl_playerclass")
                                                    .map_or(0, ftoi);
                                                world.client_command(
                                                    client,
                                                    format!("playerclass {class}\n"),
                                                );
                                            }
                                            Game::Quake | Game::QuakeWorld => {}
                                        }
                                        world.client_command(client, "color 0 0\n");
                                        world.client_command(client, "spawn ");
                                    }
                                    ENTERED => world.client_command(client, "begin"),
                                    _ => {}
                                },
                            }
                            world.set_command(client, *cmd);
                        }
                        driver
                            .before_frame(world, progs, self.frametime.get())
                            .map_err(|error| PlayError::Frame { frame, error })?;
                        world
                            .frame(progs, self.frametime.get())
                            .map_err(|error| PlayError::Frame { frame, error })?;
                        for (&client, cmd) in clients.iter().zip(&mut cmds) {
                            drop(world.take_messages(client));
                            // An impulse is sent once.
                            cmd.impulse = 0;
                        }
                        // SCN-2.11: the start once the player is in the game.
                        if let Some(at) = start.filter(|_| world.is_spawned(ClientId::FIRST)) {
                            start = None;
                            world
                                .move_player(progs, at.origin, [0.0, at.yaw.get(), 0.0])
                                .map_err(|error| PlayError::Start { frame, error })?;
                        }
                        if !visit(Moment::Frame, frame, world).map_err(PlayError::Visit)? {
                            return Ok(frame);
                        }
                    }
                }
            }
        }
        Ok(frame)
    }

    /// Plays the scenario in `world`, `driver` before each frame, and checks its assertions
    /// (SCN-2).
    #[must_use]
    pub fn run(&self, world: &mut World, progs: &Progs<'_>, driver: &mut dyn Driver) -> Report {
        let mut checks = Vec::new();
        let mut screenshots = Vec::new();
        let played = self.play(world, progs, driver, |moment, frame, world| {
            match moment {
                Moment::Frame => {}
                Moment::Expect(expectation) => checks.push(expectation.check(world, progs)),
                Moment::Screenshot(name) => {
                    screenshots.push(Shot::taken(&world.state(progs), name, frame));
                }
            }
            Ok::<bool, !>(true)
        });
        let (frames, error) = match played {
            Ok(frames) => (frames, None),
            Err(PlayError::Frame { frame, error }) => {
                (frame, Some(format!("frame {frame}: {error}")))
            }
            Err(PlayError::Start { frame, error }) => {
                (frame, Some(format!("the player's start: {error}")))
            }
            Err(error @ PlayError::Players { .. }) => (0, Some(error.to_string())),
            Err(PlayError::Visit(never)) => match never {},
        };
        Report {
            passed: error.is_none() && checks.iter().all(|check| check.passed),
            frames,
            checks,
            screenshots,
            error,
        }
    }
}

impl ClientId {
    /// The `name` command a local client of a route sends as it enters the game (DIFF-16.7,
    /// NET-7.13): `player` for the first, `player<n>` for client n after it.
    fn signon_name(self) -> String {
        format!("name \"{}\"\n", self.player_name())
    }

    /// A route's local client's name: `player` for the first, `player<n>` for client n after
    /// it (DIFF-16.7, NET-7.13), as the QuakeWorld oracle's clients name themselves too.
    fn player_name(self) -> String {
        if self == Self::FIRST {
            "player".to_owned()
        } else {
            format!("player{}", self.slot().saturating_add(1))
        }
    }

    /// The `connect` the client sends, carrying `CL_SendConnectPacket`'s userinfo with id's
    /// defaults and the client's name (QW-8.5, QW-9.5).
    pub(crate) fn connect_line(self) -> String {
        format!(
            "connect \"\\name\\{}\\topcolor\\0\\bottomcolor\\0\\rate\\2500\\msg\\1\\noaim\\0\"",
            self.player_name()
        )
    }

    /// What a scenario line naming this client past its `players` is told (DIFF-16.7).
    fn past_players(self, players: usize) -> String {
        format!(
            "#{} names a client past the {players} players",
            self.slot().saturating_add(1)
        )
    }
}

/// What a `cmd` or `move` line with a bad `#<n>` is told.
const CLIENT: &str = "#<n> names a local client from 1 to 16";

/// The client a `cmd` or `move` line's rest names with `#<n>`, from 1, and the rest after it;
/// the first client with none (DIFF-16.7).
fn client_of(text: &str) -> Option<(ClientId, &str)> {
    let Some(named) = text.strip_prefix('#') else {
        return Some((ClientId::FIRST, text));
    };
    let (number, rest) = named.split_once(' ')?;
    let slot = number.parse::<usize>().ok()?.checked_sub(1)?;
    Some((ClientId::new(slot)?, rest))
}

/// Whitespace-separated numbers.
fn floats(text: &str) -> Option<Vec<f32>> {
    text.split_whitespace().map(|w| w.parse().ok()).collect()
}

/// `move <pitch> <yaw> <roll> <forward> <side> <up> <buttons> <impulse>` (SCN-1.2).
fn parse_move(text: &str) -> Option<UserCmd> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [pitch, yaw, roll, forward, side, up, buttons, impulse] = words[..] else {
        return None;
    };
    let angle = |w: &str| w.parse::<f32>().ok();
    let short = |w: &str| w.parse::<i16>().ok().map(f32::from);
    let byte = |w: &str| w.parse::<u8>().ok();
    Some(UserCmd {
        angles: [angle(pitch)?, angle(yaw)?, angle(roll)?],
        forward: short(forward)?,
        side: short(side)?,
        up: short(up)?,
        buttons: byte(buttons)?,
        impulse: byte(impulse)?,
        ..UserCmd::default()
    })
}

/// Why an `expect` line does not parse (SCN-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpectError {
    /// `expect global` without a name, an op and a value.
    GlobalForm,
    /// `expect field` without an edict, a name, an op and a value.
    FieldForm,
    /// `classname=` with no classname.
    EmptyClassname,
    /// An edict that is not a number, `player` or `classname=<name>`.
    EdictForm,
    /// Neither `expect global` nor `expect field`.
    TargetForm,
    /// No op and value after the target.
    OpValueForm,
    /// An op that is not `==`, `!=`, `<`, `<=`, `>` or `>=`.
    Op,
    /// A value that does not parse.
    Value,
    /// An ordering op on a value that is not a float.
    OrderedNotFloat,
}

impl fmt::Display for ExpectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GlobalForm => "expect global <name> <op> <value>",
            Self::FieldForm => "expect field <edict> <name> <op> <value>",
            Self::EmptyClassname => "classname= names a classname",
            Self::EdictForm => "an edict is a number, player or classname=<name>",
            Self::TargetForm => "expect global ... or expect field ...",
            Self::OpValueForm => "expect ... <op> <value>",
            Self::Op => "an op is ==, !=, <, <=, > or >=",
            Self::Value => {
                "a value is a number, a vector 'x y z', a string in double quotes or an edict #n"
            }
            Self::OrderedNotFloat => "<, <=, > and >= compare floats",
        })
    }
}

/// `expect <target> <op> <value>` (SCN-1.5).
fn parse_expect(text: &str, line: usize) -> Result<Expectation, ExpectError> {
    let (target, rest) = match text.split_once(' ') {
        Some(("global", rest)) => {
            let (name, rest) = rest.split_once(' ').ok_or(ExpectError::GlobalForm)?;
            (Target::Global(name.to_owned()), rest)
        }
        Some(("field", rest)) => {
            let (edict, rest) = rest.split_once(' ').ok_or(ExpectError::FieldForm)?;
            let (name, rest) = rest.split_once(' ').ok_or(ExpectError::FieldForm)?;
            let edict = match edict {
                "player" => Edict::Player,
                _ => match edict.strip_prefix("classname=") {
                    Some(class) if !class.is_empty() => Edict::Classname(class.to_owned()),
                    Some(_) => return Err(ExpectError::EmptyClassname),
                    None => Edict::Number(edict.parse().map_err(|_| ExpectError::EdictForm)?),
                },
            };
            (Target::Field(edict, name.to_owned()), rest)
        }
        _ => return Err(ExpectError::TargetForm),
    };
    let (op, value) = rest.split_once(' ').ok_or(ExpectError::OpValueForm)?;
    let op = Op::of(op).ok_or(ExpectError::Op)?;
    let value = parse_value(value.trim()).ok_or(ExpectError::Value)?;
    if op.orders() && !matches!(value, Expected::Float(_)) {
        return Err(ExpectError::OrderedNotFloat);
    }
    Ok(Expectation {
        line,
        text: text.to_owned(),
        target,
        op,
        value,
    })
}

/// A value as an assertion writes it (SCN-1.5).
fn parse_value(text: &str) -> Option<Expected> {
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        let numbers = floats(inner)?;
        let [x, y, z] = numbers[..] else {
            return None;
        };
        return Some(Expected::Vector([x, y, z]));
    }
    if let Some(inner) = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .filter(|_| text.len() >= 2)
    {
        return Some(Expected::String(inner.to_owned()));
    }
    if let Some(number) = text.strip_prefix('#') {
        return number.parse().ok().map(Expected::Entity);
    }
    text.parse().ok().map(Expected::Float)
}

/// The slots and the settings an engine command line chooses (BOT-9.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostWords {
    /// The server's slots.
    pub maxplayers: MaxPlayers,
    /// The settings, each a name and a value, in order.
    pub settings: Vec<(String, String)>,
}

impl HostWords {
    /// The first `+` word that is not a setting's name followed by its value: one naming a
    /// console command, such as `+exec dm.cfg` or `+god`, or with no value after it, which id's
    /// `stuffcmds` runs as a command and these words do not read (DIFF-16.8), of `game`'s
    /// commands.
    #[must_use]
    pub fn unread(words: &[String], game: Game) -> Option<&str> {
        let names = ConsoleName::of(GameProfile::own(game));
        words.iter().enumerate().find_map(|(at, word)| {
            let name = word.strip_prefix('+')?;
            let value = words.get(at.saturating_add(1));
            let command = names
                .iter()
                .any(|known| matches!(known, ConsoleName::Command(c) if c == name));
            let setting = !name.is_empty()
                && !command
                && value.is_some_and(|value| !value.starts_with(['+', '-']));
            (!setting).then_some(word.as_str())
        })
    }

    /// The slots `-dedicated [n]` and then `-listen [n]` choose as `Host_FindMaxClients` reads
    /// them, the first of each word, `deathmatch` 1 for more than one (NET-7.1), then each
    /// `+<name> <value>` pair as a setting.
    #[must_use]
    pub fn of(words: &[String]) -> Self {
        let mut maxplayers = MaxPlayers::SINGLE;
        for option in ["-dedicated", "-listen"] {
            if let Some(at) = words.iter().position(|w| w == option) {
                let count = words
                    .get(at.saturating_add(1))
                    .map_or(LISTEN_SLOTS, |next| atoi(next.as_bytes()));
                maxplayers = MaxPlayers::new(if count < 1 { LISTEN_SLOTS } else { count });
            }
        }
        let mut settings = Vec::new();
        if maxplayers.is_multiplayer() {
            settings.push(("deathmatch".to_owned(), "1".to_owned()));
        }
        for pair in words.windows(2) {
            if let [name, value] = pair
                && let Some(name) = name.strip_prefix('+')
                && !name.is_empty()
                && !value.starts_with(['+', '-'])
            {
                settings.push((name.to_owned(), value.clone()));
            }
        }
        Self {
            maxplayers,
            settings,
        }
    }
}

/// What runs before each of a scenario's server frames, as a host's bots set their moves
/// (BOT-9.1).
pub trait Driver {
    /// Runs before a server frame of `frametime` seconds.
    ///
    /// # Errors
    ///
    /// Why it could not run, which stops the play as the frame's error.
    fn before_frame(
        &mut self,
        world: &mut World,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<(), WorldError>;
}

/// Nothing before each frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDriver;

impl Driver for NoDriver {
    fn before_frame(&mut self, _: &mut World, _: &Progs<'_>, _: f64) -> Result<(), WorldError> {
        Ok(())
    }
}

/// Where a run is when it shows the world to its visitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment<'s> {
    /// After the map settled (frame 0) or after a frame.
    Frame,
    /// At an assertion.
    Expect(&'s Expectation),
    /// At a screenshot, by its name.
    Screenshot(&'s str),
}

/// Why a play stopped before its last step.
#[derive(Debug)]
pub enum PlayError<E> {
    /// A frame failed with a run error (SCN-2.3).
    Frame {
        /// The frame, from 1.
        frame: usize,
        /// Why.
        error: WorldError,
    },
    /// The player could not be put at the scenario's start.
    Start {
        /// The frame the player entered the game in, from 1.
        frame: usize,
        /// Why.
        error: EditError,
    },
    /// The visitor stopped the play.
    Visit(E),
    /// The scenario has more players than the world has slots, where id's server stops with
    /// "Host_CheckForNewClients: no free clients" (DIFF-16.7).
    Players {
        /// The scenario's players.
        players: usize,
        /// The world's slots.
        slots: usize,
    },
}

impl<E: fmt::Display> fmt::Display for PlayError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame { frame, error } => write!(f, "frame {frame}: {error}"),
            Self::Start { error, .. } => write!(f, "the player's start: {error}"),
            Self::Visit(error) => error.fmt(f),
            Self::Players { players, slots } => write!(
                f,
                "{players} players but {slots} slots: give the server more with -listen"
            ),
        }
    }
}

/// The result of a scenario's run (SCN-2.4).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// Every assertion passed and no frame failed.
    pub passed: bool,
    /// The frames that ran.
    pub frames: usize,
    /// Each assertion checked, in order.
    pub checks: Vec<Check>,
    /// Each screenshot asked for, in order.
    pub screenshots: Vec<Shot>,
    /// The frame's run error, or the start's, that stopped the run.
    pub error: Option<String>,
}

/// One assertion's outcome (SCN-2.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    /// Its line, from 1.
    pub line: usize,
    /// Its text after `expect `.
    pub text: String,
    /// Whether it held.
    pub passed: bool,
    /// The value read, as the scenario writes values, or why there is none.
    pub found: String,
}

/// A screenshot asked for (SCN-1.6): its name, its frame and the player's eye.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shot {
    /// Its name.
    pub name: String,
    /// The frame it was asked for after.
    pub frame: usize,
    /// The player's origin.
    pub origin: Vec3,
    /// The player's origin plus its `view_ofs`.
    pub eye: Vec3,
    /// The player's `v_angle`.
    pub angles: [f32; 3],
}

impl Expectation {
    /// The expectation checked against `world` (SCN-2.2).
    fn check(&self, world: &World, progs: &Progs<'_>) -> Check {
        let state = world.state(progs);
        let found = self.target.read(world, &state);
        let (passed, found) = match found {
            Ok(value) => match self.value.compare(&value) {
                Some(ordering) => (self.op.holds(ordering), value.shown()),
                None => (
                    false,
                    format!("{}, not of the type expected", value.shown()),
                ),
            },
            Err(why) => (false, why.to_string()),
        };
        Check {
            line: self.line,
            text: self.text.clone(),
            passed,
            found,
        }
    }
}

/// Why an assertion's target has no value (SCN-2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadError {
    /// No global has the name.
    NoGlobal(String),
    /// No edict in use has the classname.
    NoClassname(String),
    /// The edict is not in use.
    NotInUse(usize),
    /// No field has the name.
    NoField(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGlobal(name) => write!(f, "no global {name}"),
            Self::NoClassname(class) => write!(f, "no edict in use with classname {class}"),
            Self::NotInUse(number) => write!(f, "edict {number} is not in use"),
            Self::NoField(name) => write!(f, "no field {name}"),
        }
    }
}

impl Target {
    /// The value the target names in `state`, or why there is none.
    fn read(&self, world: &World, state: &State) -> Result<QcValue, ReadError> {
        fn named<'a>(values: &'a [NamedValue], name: &str) -> Option<&'a QcValue> {
            values
                .iter()
                .find(|value| value.name == name)
                .map(|value| &value.value)
        }
        match self {
            Target::Global(name) => named(&state.globals, name)
                .cloned()
                .ok_or_else(|| ReadError::NoGlobal(name.clone())),
            Target::Field(edict, name) => {
                let number = match edict {
                    Edict::Number(n) => *n,
                    Edict::Player => CLIENT_EDICT,
                    Edict::Classname(class) => (0..state.edicts.len())
                        .find(|n| {
                            world.in_use(*n)
                                && state.edicts.get(*n).is_some_and(|fields| {
                                    named(fields, "classname")
                                        == Some(&QcValue::String(class.as_bytes().to_vec()))
                                })
                        })
                        .ok_or_else(|| ReadError::NoClassname(class.clone()))?,
                };
                if !world.in_use(number) {
                    return Err(ReadError::NotInUse(number));
                }
                let fields = state
                    .edicts
                    .get(number)
                    .ok_or(ReadError::NotInUse(number))?;
                if let Some(value) = named(fields, name) {
                    return Ok(value.clone());
                }
                // SCN-1.7: `<vector>_x`, `_y` or `_z` reads that component.
                let component = name.rsplit_once('_').and_then(|(stem, axis)| {
                    let index = ["x", "y", "z"].iter().position(|&a| a == axis)?;
                    match named(fields, stem)? {
                        QcValue::Vector(vector) => vector.get(index).copied(),
                        _ => None,
                    }
                });
                component
                    .map(QcValue::Float)
                    .ok_or_else(|| ReadError::NoField(name.clone()))
            }
        }
    }
}

impl Expected {
    /// How `value` compares with the expected value; `None` when they are of different types. A
    /// vector, a string or an edict is equal or not: `Less` stands for not equal.
    fn compare(&self, value: &QcValue) -> Option<Option<std::cmp::Ordering>> {
        use std::cmp::Ordering::{Equal, Less};
        let equal = |same: bool| Some(Some(if same { Equal } else { Less }));
        match (value, self) {
            (QcValue::Float(a), Expected::Float(b)) => Some(a.partial_cmp(b)),
            (QcValue::Vector(a), Expected::Vector(b)) => {
                // SCN-1.5: compared exactly, component by component.
                equal(
                    a.iter()
                        .zip(b)
                        .all(|(x, y)| x.partial_cmp(y) == Some(Equal)),
                )
            }
            (QcValue::String(a), Expected::String(b)) => equal(a == b.as_bytes()),
            (QcValue::Entity(a), Expected::Entity(b)) => equal(a == b),
            _ => None,
        }
    }
}

impl QcValue {
    /// A value as a scenario writes it.
    #[must_use]
    pub fn shown(&self) -> String {
        match self {
            QcValue::Float(f) => f.to_string(),
            QcValue::Vector([x, y, z]) => format!("'{x} {y} {z}'"),
            QcValue::String(bytes) => format!("\"{}\"", String::from_utf8_lossy(bytes)),
            QcValue::Entity(n) => format!("#{n}"),
            QcValue::Field(name) | QcValue::Function(name) => name.clone(),
            QcValue::Number(number) => number.to_string(),
            QcValue::Void => "void".to_owned(),
        }
    }
}

impl Shot {
    /// The screenshot `name` asked for after frame `frame`: the player's eye (SCN-1.6).
    fn taken(state: &State, name: &str, frame: usize) -> Self {
        let vector = |field: &str| {
            state
                .edicts
                .get(CLIENT_EDICT)
                .and_then(|fields| fields.iter().find(|f| f.name == field))
                .and_then(|f| match f.value {
                    QcValue::Vector(v) => Some(v),
                    _ => None,
                })
                .unwrap_or_default()
        };
        let origin = Vec3::from(vector("origin"));
        Self {
            name: name.to_owned(),
            frame,
            origin,
            eye: origin + Vec3::from(vector("view_ofs")),
            angles: vector("v_angle"),
        }
    }
}

#[cfg(test)]
mod tests;
