// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line (ADR-0008, BRIDGE-1.1): `-basedir PATH`, `-game NAME`, `-kpf PATH` and
//! `-bridge PATH`, the engine's own single-dash options, which the IDE launches the host with.

use std::path::PathBuf;

use crate::Error;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use qc_progs::{Engine, Game, GameProfile};
use qs_render::Look;
use qs_sim::protocol::ProtocolVersion;
use qs_sim::{LISTEN_SLOTS, MAX_LOCAL_PLAYERS, MaxPlayers, Skill};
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
    /// The folder the game is installed in: the one that holds `id1`, or `data1` for Hexen II.
    #[arg(long)]
    pub basedir: Option<PathBuf>,
    /// A mod to play: the name of its folder inside the game's folder. Give it again to add
    /// another mod on top: `-game mg3 -game mymod` plays `mymod` over `mg3`.
    #[arg(long, value_parser = single_name)]
    pub game: Vec<String>,
    /// The rerelease's `QuakeEX.kpf`, when it is not in the game's folder.
    #[arg(long)]
    pub kpf: Option<PathBuf>,
    /// The socket that the IDE connects to the game on.
    #[arg(long)]
    pub bridge: Option<PathBuf>,
    /// Play the mission pack Dissolution of Eternity (`rogue`).
    #[arg(long)]
    pub rogue: bool,
    /// Allow the cheats `god`, `give` and `noclip` in QuakeWorld.
    #[arg(long)]
    pub cheats: bool,
    /// Play the mission pack Scourge of Armagon (`hipnotic`).
    #[arg(long)]
    pub hipnotic: bool,
    /// Play Hexen II's mission pack, Portal of Praevus.
    #[arg(long)]
    pub portals: bool,
    /// How the game looks. Without it, Quake and QuakeWorld look as in QuakeSpasm, and Hexen II as
    /// in uHexen2.
    #[arg(long = "look", value_enum)]
    pub look: Option<LookArg>,
    /// The brightness of the picture, as GLQuake's `-gamma` sets it. Below 1 is brighter.
    #[arg(long)]
    pub gamma: Option<f32>,
    /// The version of the network protocol that the server uses.
    #[arg(long, value_enum, default_value_t = ProtocolArg::FitzQuake)]
    pub protocol: ProtocolArg,
    /// Start a game for several players, with this many places: 8 when you give no number, 16 at
    /// most. It is a deathmatch unless `--rules` says otherwise. Bots can join it.
    #[arg(long, num_args = 0..=1, default_missing_value = "8", allow_negative_numbers = true)]
    pub listen: Option<i32>,
    /// The rules of a new game.
    #[arg(long, value_enum)]
    pub rules: Option<Rules>,
    /// The game and the engine it is played as.
    #[command(flatten)]
    pub profile: ProfileArg,
    /// How many people play on this computer, 1 to 4. Each gets a window of their own. The game
    /// needs a place for each (`-listen`).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=i64::from(MAX_LOCAL_PLAYERS)))]
    pub players: u8,
    /// How many bots join as the first map starts.
    #[arg(long, default_value_t = 0)]
    pub bots: u8,
    /// How well those bots play. Without it, they play at the game's skill.
    #[arg(long, value_enum)]
    pub bot_skill: Option<SkillArg>,
    /// The skill a new game starts at. Without it, the game's own `skill` setting is used.
    #[arg(long, value_enum)]
    pub skill: Option<SkillArg>,
    /// Start with a free camera at this place, facing this way.
    #[arg(long, num_args = 4, value_names = ["x", "y", "z", "yaw"], allow_negative_numbers = true)]
    pub at: Option<Vec<f32>>,
    /// Start with a free camera at the map's first water or sky.
    #[arg(long, value_enum)]
    pub show: Option<Show>,
    /// Play no sound.
    #[arg(long)]
    pub nosound: bool,
    /// The `.cue` file of a CD image to play the music from. Without it, the game uses the CD
    /// image in the game's folder, such as GOG's `game.cue`, when there is one.
    #[arg(long)]
    pub cd_image: Option<PathBuf>,
    /// Play no CD music.
    #[arg(long)]
    pub nocdaudio: bool,
    /// Run with no window and no sound, for tests and scripts. Needs `-bridge`.
    #[arg(long, requires = "bridge")]
    pub headless: bool,
    /// Start the game paused, with every entity where the map put it and no monster awake. Only
    /// the IDE can resume it, so without `-bridge` this does nothing.
    #[arg(long)]
    pub paused: bool,
    /// Fly through the map with a free camera instead of playing.
    #[arg(long)]
    pub fly: bool,
    /// Where to show the number of triangles and entities drawn, the camera's place and the frame
    /// rate.
    #[arg(long, value_enum, default_value = "hidden")]
    pub stats: Stats,
    /// Turn a free camera slowly for this many seconds with no limit on the frame rate, print the
    /// frame rate, and exit.
    #[arg(long, value_name = "seconds")]
    pub benchmark: Option<f32>,
    /// Time how fast the map draws from this place with no window, as Quake's `timerefresh`
    /// command does. Prints the times and exits.
    #[arg(long, num_args = 3, value_names = ["x", "y", "z"], allow_negative_numbers = true)]
    pub timerefresh: Option<Vec<f32>>,
    /// Play a view script with no window: save the pictures it asks for, and write the sound to
    /// the second file.
    #[arg(long, num_args = 2, value_names = ["script", "audio"])]
    pub view_script: Option<Vec<std::path::PathBuf>>,
    /// The size of the pictures of `--view-script`: 320 by 240 without it.
    #[arg(long, num_args = 2, value_names = ["width", "height"])]
    pub view_size: Option<Vec<u32>>,
    /// Where on the screen the window opens.
    #[arg(long, num_args = 2, value_names = ["x", "y"], allow_negative_numbers = true)]
    pub position: Option<Vec<f32>>,
    /// The size of the window, in points: 1280 by 800 without it.
    #[arg(long, num_args = 2, value_names = ["width", "height"])]
    pub size: Option<Vec<f32>>,
    /// The map to start on, such as `e1m1`. Without it, Quake starts on `start`, and Hexen II
    /// shows its menu.
    pub map: Option<String>,
    /// Other options of Quake's engine that say where it finds its files, after `--`: `-path`,
    /// `-proghack`.
    #[arg(last = true)]
    pub engine: Vec<String>,
}

/// What `--look` names (REND-13, H2-28.1).
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookArg {
    /// As QuakeSpasm: smooth textures, glowing lights and a view as wide as the window.
    Quakespasm,
    /// As GLQuake.
    Glquake,
    /// As uHexen2.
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
    /// Quake's own, from 1996.
    #[value(name = "15")]
    NetQuake,
    /// FitzQuake's, with room for bigger maps.
    #[default]
    #[value(name = "666")]
    FitzQuake,
    /// RMQ's, with room for the biggest maps.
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
    /// Nowhere.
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
    /// The players play the levels together.
    Coop,
    /// The players fight each other.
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
}

impl HostGame for Game {
    fn value_name(self) -> &'static str {
        self.name()
    }

    fn value_help(self) -> &'static str {
        match self {
            Self::Quake => "Quake",
            Self::QuakeWorld => "QuakeWorld, Quake's version for playing over the internet",
            Self::Hexen2 => "Hexen II",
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
}

/// `--definition` and `--engine` as they are written, before the pair is checked.
#[derive(clap::Args)]
struct ProfileWords {
    /// Which game to play.
    #[arg(long, value_parser = DefinitionParser, default_value = "quake")]
    definition: Game,
    /// The engine to play the game as. It decides what the mod's program may do and how much a map
    /// may hold. Without it, Quake plays as id's engine, QuakeWorld as id's server, and Hexen II
    /// as uHexen2.
    #[arg(id = "played_engine", long = "engine", value_parser = engine_parser())]
    engine: Option<Engine>,
}

/// The game and the engine that `--definition` and `--engine` name, a pair of ENGT-3.16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileArg(GameProfile);

impl core::ops::Deref for ProfileArg {
    type Target = GameProfile;

    fn deref(&self) -> &GameProfile {
        &self.0
    }
}

impl From<GameProfile> for ProfileArg {
    fn from(profile: GameProfile) -> Self {
        Self(profile)
    }
}

impl TryFrom<ProfileWords> for ProfileArg {
    type Error = clap::Error;

    /// The game on its own engine when `--engine` is not given.
    fn try_from(words: ProfileWords) -> Result<Self, clap::Error> {
        let ProfileWords { definition, engine } = words;
        let profile = match engine {
            Some(engine) => GameProfile::new(definition, engine),
            None => Ok(GameProfile::own(definition)),
        };
        profile.map(Self).map_err(|error| {
            clap::Error::raw(
                clap::error::ErrorKind::ValueValidation,
                format!("{error}\n"),
            )
        })
    }
}

impl clap::FromArgMatches for ProfileArg {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        ProfileWords::from_arg_matches(matches)?.try_into()
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl clap::Args for ProfileArg {
    fn augment_args(cmd: clap::Command) -> clap::Command {
        ProfileWords::augment_args(cmd)
    }

    fn augment_args_for_update(cmd: clap::Command) -> clap::Command {
        ProfileWords::augment_args_for_update(cmd)
    }
}

/// What `--engine` takes: an engine by its [`Engine::id`] (ENGT-3.13).
fn engine_parser() -> impl TypedValueParser<Value = Engine> {
    PossibleValuesParser::new(Engine::ALL.map(Engine::id)).try_map(|id| {
        Engine::from_id(&id).ok_or_else(|| Error::Usage(format!("no engine is named {id}")))
    })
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
    /// Easy.
    #[value(name = "0")]
    Easy,
    /// Normal.
    #[value(name = "1")]
    Normal,
    /// Hard.
    #[value(name = "2")]
    Hard,
    /// Nightmare.
    #[value(name = "3")]
    Nightmare,
}

impl SkillArg {
    /// The skill it names.
    pub const fn skill(self) -> Skill {
        match self {
            Self::Easy => Skill::Easy,
            Self::Normal => Skill::Normal,
            Self::Hard => Skill::Hard,
            Self::Nightmare => Skill::Nightmare,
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

    /// The file that keeps the host's settings, in its config directory (`qs-paths`), or none when
    /// the platform has no such directory. An FTE mod has a file of its own, named after its
    /// folder, because its settings are its own program's (FTEBI-53.9).
    pub(crate) fn config_path(&self) -> Option<PathBuf> {
        let file = if self.profile.starts_as_fte() {
            let base = || self.basedir.as_ref()?.file_name()?.to_str();
            let folder = self.game.last().map(String::as_str).or_else(base);
            let folder: String = folder
                .unwrap_or_default()
                .chars()
                .map(|c| match c.to_ascii_lowercase() {
                    c if c.is_ascii_alphanumeric() || c == '-' => c,
                    _ => '_',
                })
                .collect();
            format!("quakec-engine-fteqw-{folder}.cfg")
        } else {
            self.profile.game().config_file().to_owned()
        };
        Some(qs_paths::current().ok()?.config().join(file))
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
        let unset = match self.profile.game() {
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
            .map_or_else(|| Look::default_for(*self.profile), LookArg::look)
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
