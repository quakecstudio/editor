// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line (ADR-0008, BRIDGE-1.1): `-basedir PATH`, `-game NAME`, `-kpf PATH` and
//! `-bridge PATH`, the engine's own single-dash options, which the IDE launches the host with.

use std::path::PathBuf;

use crate::Error;
use qc_progs::Game;
use qs_render::Look;
use qs_sim::protocol::ProtocolVersion;
use qs_sim::{BotSkill, LISTEN_SLOTS, MAX_LOCAL_PLAYERS, MaxPlayers};
use qs_units::Vec3;

/// QuakeWorld's server's `maxclients` by default.
const QW_MAXCLIENTS: i32 = 8;

/// The engine-style options, each written with one dash as the engines and ADR-0008 write
/// them; clap reads them with two.
const ENGINE_OPTIONS: [&str; 9] = [
    "-basedir",
    "-game",
    "-rogue",
    "-hipnotic",
    "-portals",
    "-kpf",
    "-bridge",
    "-protocol",
    "-listen",
];

/// `quakec-engine [-basedir PATH] [-game NAME] [-kpf PATH] [-bridge PATH] [-protocol
/// 15|666|999] [map]`.
#[derive(clap::Parser, Clone, Debug, PartialEq)]
#[command(
    name = "quakec-engine",
    about = "The QuakeC Studio engine: the game the IDE previews in"
)]
pub struct Args {
    /// The game root holding `id1`.
    #[arg(long)]
    pub basedir: Option<PathBuf>,
    /// A mod: a single directory name under the game root. Given more than once, each is
    /// added in turn and searched before the ones before it, as Ironwail reads `-game`
    /// (FS-1.11): `-game mg3 -game mymod` plays `mymod` over `mg3`.
    #[arg(long, value_parser = single_name)]
    pub game: Vec<String>,
    /// The rerelease's `QuakeEX.kpf`, read from this path instead of the game root.
    #[arg(long)]
    pub kpf: Option<PathBuf>,
    /// The bridge's socket, where the IDE connects (BRIDGE-1.1).
    #[arg(long)]
    pub bridge: Option<PathBuf>,
    /// The mission pack `rogue`, the engine's `-rogue`.
    #[arg(long)]
    pub rogue: bool,
    /// QuakeWorld's server's `-cheats`: the console's `god`, `give` and `noclip` allowed and
    /// the serverinfo's `*cheats` `ON` (QW-23.4).
    #[arg(long)]
    pub cheats: bool,
    /// The mission pack `hipnotic`, the engine's `-hipnotic`.
    #[arg(long)]
    pub hipnotic: bool,
    /// Hexen II's mission pack, Portal of Praevus, uHexen2's `-portals` (H2-8.8), which the IDE
    /// gives for a project built on it.
    #[arg(long)]
    pub portals: bool,
    /// How frames look: QuakeSpasm's (gamma 1, trilinear filtering, glowing fullbrights,
    /// overbright light, the view widened to the window's shape), GLQuake's (REND-13) or
    /// uHexen2's GL build's (H2-28); without it, the game's own (`Args::drawn_look`).
    #[arg(long = "look", value_enum)]
    pub look: Option<LookArg>,
    /// GLQuake's `-gamma` (REND-3.1); without it, the look's (REND-13.2).
    #[arg(long)]
    pub gamma: Option<f32>,
    /// The protocol the server writes its messages in, QuakeSpasm's `-protocol`, which sets
    /// `sv_protocol` when the host starts: FitzQuake's 666 (the default), id's 15 or RMQ's 999
    /// (NET-6.11).
    #[arg(long, value_enum, default_value_t = ProtocolArg::FitzQuake)]
    pub protocol: ProtocolArg,
    /// The engine's `-listen [n]`: a server of `n` client slots, 8 with no number or one below
    /// 1, at most 16, and `deathmatch` 1 (NET-7.1), with room for bots (`addbot`, BOT-1.2).
    #[arg(long, num_args = 0..=1, default_missing_value = "8", allow_negative_numbers = true)]
    pub listen: Option<i32>,
    /// The rules of a new game: coop sets `coop` 1 and `deathmatch` 0, as the console's
    /// `coop 1` before a `map` does, in place of `-listen`'s `deathmatch` 1; deathmatch sets
    /// `deathmatch` 1.
    #[arg(long, value_enum)]
    pub rules: Option<Rules>,
    /// The game definition the host plays (QW-1.2): Quake's; QuakeWorld's, whose server
    /// loads its game as QW-1.1 says, `qwprogs.dat` read before `progs.dat`, the game the
    /// progs' CRC names, and each local player a QuakeWorld client that signs on over the
    /// frames; or Hexen II's, from `data1` and the mission pack (H2-8), its progs the one
    /// `maplist.txt` names for the map (H2-2.4).
    #[arg(long, value_parser = DefinitionParser, default_value = "quake")]
    pub definition: Game,
    /// The local players, 1 to 4 (L-86): the first in the window or the Game tab, each other
    /// one in a window of its own, joined after the first; it needs as many slots
    /// (`-listen`).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=i64::from(MAX_LOCAL_PLAYERS)))]
    pub players: u8,
    /// Bots brought in as the first map starts, `addbot` typed once for each (BOT-1.2); they
    /// take the slots after the local players.
    #[arg(long, default_value_t = 0)]
    pub bots: u8,
    /// How well those bots play, 0 to 3 (BOT-1.4); the game's `skill` setting without it.
    #[arg(long, value_enum)]
    pub bot_skill: Option<SkillArg>,
    /// The skill a new game starts at, 0 to 3, the `skill` setting set before the first map
    /// spawns (DIFF-3.2), as the console's `skill 2` before a `map` sets it; the game's own
    /// `skill` setting without it.
    #[arg(long, value_enum)]
    pub skill: Option<SkillArg>,
    /// Where a free camera starts: x, y, z and yaw.
    #[arg(long, num_args = 4, value_names = ["x", "y", "z", "yaw"], allow_negative_numbers = true)]
    pub at: Option<Vec<f32>>,
    /// Start a free camera at the map's first water or sky.
    #[arg(long, value_enum)]
    pub show: Option<Show>,
    /// No sound device, the engine's `-nosound`.
    #[arg(long)]
    pub nosound: bool,
    /// A CD image's cue sheet whose audio tracks are the music (SND-6.4); without it,
    /// `game.cue` in the game root when there is one, as GOG's release keeps its CD, or a
    /// mission pack's `gamea.cue` or `gamed.cue` (SND-6.5).
    #[arg(long)]
    pub cd_image: Option<PathBuf>,
    /// No CD music, QuakeSpasm's `-nocdaudio`.
    #[arg(long)]
    pub nocdaudio: bool,
    /// No window and no sound: frames of 1/72 of a second, the bridge served between them,
    /// and `screenshot` drawn offscreen; for scenario runs, CI and a client's tests; needs
    /// `-bridge`.
    #[arg(long, requires = "bridge")]
    pub headless: bool,
    /// The game starts paused once the map has loaded, before a frame runs: every entity is
    /// where the map put it until the IDE resumes or steps the game, so a look at the map
    /// shows it before a monster has seen the player. It is the bridge's client that goes
    /// on, over a socket or the pipes of a game embedded in the app: with no bridge the word
    /// does nothing, since nothing could resume the game.
    #[arg(long)]
    pub paused: bool,
    /// A free camera instead of the player.
    #[arg(long)]
    pub fly: bool,
    /// Where the frame's statistics go: nowhere, or the window's title after the map's name,
    /// with the triangles, entities, eye and frame rate (L-145).
    #[arg(long, value_enum, default_value = "hidden")]
    pub stats: Stats,
    /// No vsync, a free camera turning slowly, and after this many seconds the frame rate on
    /// stdout and exit (P2-152).
    #[arg(long, value_name = "seconds")]
    pub benchmark: Option<f32>,
    /// id's `timerefresh` (`R_TimeRefresh_f`) with no window, for `cargo xtask bench`: the
    /// map loaded and a second of server frames timed, then 128 frames drawn offscreen from this
    /// eye, the yaw at i/128 of a turn, pitch 0, with no server frame between them, 16 times;
    /// then id's line and a JSON line of the times on stdout (P3-29, ENG-17).
    #[arg(long, num_args = 3, value_names = ["x", "y", "z"], allow_negative_numbers = true)]
    pub timerefresh: Option<Vec<f32>>,
    /// Plays a view script with no window (P3-28): its map, frames, places and shots at 320 by
    /// 240 with no status bar or weapon, and the sound mixed meanwhile written to the second
    /// file, as the view oracle plays the same script in id's engine (VIEWDIFF-1).
    #[arg(long, num_args = 2, value_names = ["script", "audio"])]
    pub view_script: Option<Vec<std::path::PathBuf>>,
    /// The size `--view-script` draws its shots at, 320 by 240 without it (VIEWDIFF-2.1).
    #[arg(long, num_args = 2, value_names = ["width", "height"])]
    pub view_size: Option<Vec<u32>>,
    /// Where the window opens, to put it on a chosen display.
    #[arg(long, num_args = 2, value_names = ["x", "y"], allow_negative_numbers = true)]
    pub position: Option<Vec<f32>>,
    /// The window's size when it opens, in points; 1280 by 800 without it.
    #[arg(long, num_args = 2, value_names = ["width", "height"])]
    pub size: Option<Vec<f32>>,
    /// The map to start on: without one, Quake's `start`, and Hexen II's menu (H2-27.15).
    pub map: Option<String>,
    /// Any other engine options for the game filesystem, after `--`: `-path`, `-proghack`
    /// and the like, as the engine reads them.
    #[arg(last = true)]
    pub engine: Vec<String>,
}

/// What `--look` names (REND-13, H2-28.1).
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookArg {
    /// QuakeSpasm's look.
    Quakespasm,
    /// GLQuake's look.
    Glquake,
    /// uHexen2's GL build's look.
    Uhexen2,
}

impl LookArg {
    /// The renderer's look.
    pub const fn look(self) -> Look {
        match self {
            Self::Quakespasm => Look::QuakeSpasm,
            Self::Glquake => Look::GlQuake,
            Self::Uhexen2 => Look::Hexen2,
        }
    }
}

/// What `--protocol` takes (NET-6.1).
#[derive(clap::ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProtocolArg {
    /// `PROTOCOL_NETQUAKE`, id's.
    #[value(name = "15")]
    NetQuake,
    /// `PROTOCOL_FITZQUAKE`.
    #[default]
    #[value(name = "666")]
    FitzQuake,
    /// `PROTOCOL_RMQ`.
    #[value(name = "999")]
    Rmq,
}

impl ProtocolArg {
    /// The protocol it names, the host's first `sv_protocol` (NET-6.11).
    pub const fn version(self) -> ProtocolVersion {
        match self {
            Self::NetQuake => ProtocolVersion::NetQuake,
            Self::FitzQuake => ProtocolVersion::FitzQuake,
            Self::Rmq => ProtocolVersion::Rmq,
        }
    }
}

/// What `--stats` names: where the frame's statistics are shown (L-145).
#[derive(clap::ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stats {
    /// Nowhere: the title names the map alone.
    #[default]
    Hidden,
    /// In the window's title.
    Title,
}

/// What a frame drew, for the title when `--stats title` asks for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameFigures {
    /// The triangles drawn.
    pub(crate) triangles: usize,
    /// The models and sprites drawn.
    pub(crate) entities: usize,
    /// Where the eye is.
    pub(crate) eye: Vec3,
    /// The frames a second.
    pub(crate) fps: f32,
}

impl Stats {
    /// The window's title on `map`: its name, then `figures` when they are asked for (L-145).
    pub(crate) fn title(self, map: &str, figures: &FrameFigures) -> String {
        match self {
            Self::Hidden => format!("QuakeC Studio preview: {map}"),
            Self::Title => {
                let [x, y, z] = figures.eye.get();
                format!(
                    "QuakeC Studio preview: {map}  {} triangles  {} entities  ({x:.0} {y:.0} \
                     {z:.0})  {:.0} fps",
                    figures.triangles, figures.entities, figures.fps
                )
            }
        }
    }
}

/// What `--rules` names.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    /// Coop: `coop` 1, `deathmatch` 0.
    Coop,
    /// Deathmatch: `deathmatch` 1.
    Deathmatch,
}

/// The host's own facts about each game: where its files start and what it runs first.
pub(crate) trait HostGame {
    /// The name `--definition` takes for it.
    fn value_name(self) -> &'static str;

    /// What `--help` says of it.
    fn value_help(self) -> &'static str;

    /// The game directory every search path starts with: id's `GAMENAME` (FS-1.7), or
    /// Hexen II's `data1` (H2-27.7).
    fn base_dir(self) -> &'static str;

    /// The line `Host_Init` runs before the first map (INPUT-3.7): QuakeSpasm's "`exec
    /// quake.rc`", and uHexen2's "`Cbuf_InsertText ("exec hexen.rc\n");`" (H2-26.1).
    fn startup(self) -> &'static [u8];

    /// The host's own configuration file for the game, in its config directory (INPUT-4.5):
    /// each game keeps its bindings and settings apart (H2-26.2).
    fn config_file(self) -> &'static str;

    /// [`Self::config_file`] in the host's config directory (`qs-paths`), or none when the
    /// platform has no such directory.
    fn config_path(self) -> Option<PathBuf>;
}

impl HostGame for Game {
    fn value_name(self) -> &'static str {
        self.name()
    }

    fn value_help(self) -> &'static str {
        match self {
            Self::Quake => "id's Quake, protocol 15: WinQuake's server and client",
            Self::QuakeWorld => "id's QuakeWorld, protocol 28: its server, `qwsv`, and its client",
            Self::Hexen2 => {
                "Raven's Hexen II, protocol 19: uHexen2's `hexen2` server and client (H2-8, H2-13)"
            }
        }
    }

    fn base_dir(self) -> &'static str {
        match self {
            Self::Quake | Self::QuakeWorld => qs_vfs::FS_GAMENAME,
            Self::Hexen2 => qs_vfs::H2_GAMENAME,
        }
    }

    fn startup(self) -> &'static [u8] {
        match self {
            Self::Quake | Self::QuakeWorld => b"exec quake.rc",
            Self::Hexen2 => b"exec hexen.rc",
        }
    }

    fn config_file(self) -> &'static str {
        match self {
            Self::Quake => "quakec-engine.cfg",
            Self::QuakeWorld => "quakec-engine-quakeworld.cfg",
            Self::Hexen2 => "quakec-engine-hexen2.cfg",
        }
    }

    fn config_path(self) -> Option<PathBuf> {
        qs_paths::current()
            .ok()
            .map(|dirs| dirs.config().join(self.config_file()))
    }
}

/// What `--definition` takes: a game by its [`HostGame::value_name`] (QW-1.2).
#[derive(Clone, Copy, Debug)]
struct DefinitionParser;

impl clap::builder::TypedValueParser for DefinitionParser {
    type Value = Game;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Game, clap::Error> {
        let name = clap::builder::PossibleValuesParser::new(Game::ALL.map(HostGame::value_name))
            .parse_ref(cmd, arg, value)?;
        Game::ALL
            .into_iter()
            .find(|game| game.value_name() == name)
            .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::InvalidValue).with_cmd(cmd))
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(Game::ALL.into_iter().map(|game| {
            clap::builder::PossibleValue::new(game.value_name()).help(game.value_help())
        })))
    }
}

/// What `--bot-skill` (BOT-1.4) and `--skill` take.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillArg {
    /// Skill 0.
    #[value(name = "0")]
    Easy,
    /// Skill 1.
    #[value(name = "1")]
    Normal,
    /// Skill 2.
    #[value(name = "2")]
    Hard,
    /// Skill 3.
    #[value(name = "3")]
    Nightmare,
}

impl SkillArg {
    /// The skill it names.
    pub const fn skill(self) -> BotSkill {
        match self {
            Self::Easy => BotSkill::Easy,
            Self::Normal => BotSkill::Normal,
            Self::Hard => BotSkill::Hard,
            Self::Nightmare => BotSkill::Nightmare,
        }
    }
}

/// What `--show` starts at.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// The map's first water.
    Water,
    /// The map's first sky.
    Sky,
}

impl Args {
    /// The process's command line.
    pub fn from_env() -> Self {
        <Self as clap::Parser>::parse_from(engine_style(std::env::args()))
    }

    /// The command line `words`, the host's name left out, as the host reads its own.
    ///
    /// # Errors
    ///
    /// [`Error::Usage`] with clap's message when the words do not parse.
    pub fn parse_words(words: impl IntoIterator<Item = String>) -> Result<Self, Error> {
        let line = core::iter::once("quakec-engine".to_owned()).chain(words);
        <Self as clap::Parser>::try_parse_from(engine_style(line))
            .map_err(|error| Error::Usage(error.to_string()))
    }

    /// The engine's command line for the game filesystem: `-basedir`, `-game`, `-rogue`,
    /// `-hipnotic`, `-portals` and the options after `--`.
    pub fn engine(&self) -> Vec<String> {
        let mut engine = Vec::new();
        if let Some(basedir) = &self.basedir {
            engine.extend(["-basedir".to_owned(), basedir.display().to_string()]);
        }
        for game in &self.game {
            engine.extend(["-game".to_owned(), game.clone()]);
        }
        if self.rogue {
            engine.push("-rogue".to_owned());
        }
        if self.hipnotic {
            engine.push("-hipnotic".to_owned());
        }
        if self.portals {
            engine.push("-portals".to_owned());
        }
        engine.extend(self.engine.iter().cloned());
        engine
    }

    /// The server's slots (NET-7.1): `-listen`'s count, `Host_FindMaxClients`' 8 for none or
    /// fewer than 1, else one; with `--definition quakeworld` and no `-listen`, QuakeWorld's
    /// server's `maxclients`, `cvar_t maxclients = {"maxclients","8", false, true};` (QW-14.9).
    pub fn maxplayers(&self) -> MaxPlayers {
        let unset = match self.definition {
            Game::Quake | Game::Hexen2 => MaxPlayers::SINGLE,
            Game::QuakeWorld => MaxPlayers::new(QW_MAXCLIENTS),
        };
        self.listen.map_or(unset, |n| {
            MaxPlayers::new(if n < 1 { LISTEN_SLOTS } else { n })
        })
    }

    /// The look frames are drawn in: `--look`'s, else the game's own (REND-13.1, H2-28.1).
    #[must_use]
    pub fn drawn_look(&self) -> Look {
        self.look
            .map_or_else(|| Look::default_for(self.definition), LookArg::look)
    }

    /// Whether `maxplayers` slots hold `--players` local players.
    ///
    /// # Errors
    ///
    /// [`Error::Usage`] when there are more players than slots.
    pub fn check_players(&self, maxplayers: MaxPlayers) -> Result<(), Error> {
        if usize::from(self.players) > maxplayers.get() {
            return Err(Error::Usage(format!(
                "--players {} needs as many slots: -listen {} or more",
                self.players, self.players
            )));
        }
        Ok(())
    }

    /// The settings a new game of `maxplayers` slots starts with: `deathmatch` 1 for more
    /// than one (NET-7.1), then what `--rules` sets and `--skill`'s `skill` (DIFF-3.2).
    pub fn new_game_settings(&self, maxplayers: MaxPlayers) -> Vec<(String, String)> {
        let mut settings = Vec::new();
        if maxplayers.is_multiplayer() {
            settings.push(("deathmatch".to_owned(), "1".to_owned()));
        }
        let set = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        match self.rules {
            Some(Rules::Coop) => settings.extend([set("coop", "1"), set("deathmatch", "0")]),
            Some(Rules::Deathmatch) => settings.push(set("deathmatch", "1")),
            None => {}
        }
        if let Some(skill) = self.skill {
            settings.push(set("skill", &skill.skill().level().to_string()));
        }
        settings
    }

    /// The console lines that bring `--bots` bots in as the first map starts, each `addbot`
    /// with `--bot-skill` when it is given (BOT-9.3).
    pub fn bot_lines(&self) -> Vec<String> {
        let skill = self
            .bot_skill
            .map_or_else(String::new, |skill| format!(" {}", skill.skill().level()));
        (0..self.bots).map(|_| format!("addbot{skill}\n")).collect()
    }
}

/// `-game`'s value, a single directory name: "gamedir should be a single directory name, not
/// a path", as QuakeSpasm says (ADR-0008).
fn single_name(text: &str) -> Result<String, Error> {
    let plain = !text.is_empty() && text != "." && text != ".." && !text.contains(['/', '\\', ':']);
    if plain {
        Ok(text.to_owned())
    } else {
        Err(Error::Usage(
            "gamedir should be a single directory name, not a path".to_owned(),
        ))
    }
}

/// `args` with each of [`ENGINE_OPTIONS`] given its second dash, so clap reads it; every
/// other word, and every word after `--`, is as it was.
pub(crate) fn engine_style(args: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut passed_on = false;
    let mut out = Vec::new();
    for arg in args {
        if passed_on || !ENGINE_OPTIONS.contains(&arg.as_str()) {
            // The words after `--` go to the game filesystem as they were written.
            passed_on |= arg == "--";
            out.push(arg);
        } else {
            out.push(format!("-{arg}"));
        }
    }
    out
}

#[cfg(test)]
mod tests;
