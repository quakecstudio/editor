// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_precache_model, PF_precache_sound, PF_lightstyle, PF_cvar, PF_cvar_set
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Set
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_SendServerInfoChange

//! The deterministic mock engine of `differential.md` (DIFF-6, DIFF-7).
//!
//! Most of this is a design of this project, not a port: the fixture and the world builtins'
//! answers are decisions made so two independent runners produce the same trace (DIFF-6
//! Source). Where the mock does what id's server does, the method cites the function.
//!
//! The fixture holds the engine state a class `state` builtin reads or writes as plain data
//! (BUILTIN-4.2): the precache lists and model bounds, the lightstyles, the cvars, the
//! `changelevel` flag, the command buffer and the sizes of the three message buffers
//! (DIFF-6.5), and the DIFF-6.2 random source.

use std::collections::BTreeSet;

use qc_progs::Game;

use crate::error::FatalError;
use crate::files::Files;
use crate::hexen2_effects::Effects;
use crate::hexen2_objectives::Objectives;
use crate::hexen2_strings::HostStrings;
use crate::info::{HighChars, INFO_VALUE_BUFFERS, InfoTable, QuakeWorldInfo};
use crate::localization::Localization;
use crate::math::q_atof;
use crate::strbuf::StringBuffers;
use crate::tokenize::Tokens;
use crate::userinfo::{ClientSlot, Clients};

/// The settings the mock keeps, with the texts of DIFF-2.4.
///
/// `skill`, `deathmatch`, `coop` and `teamplay` start at `1`, `0`, `0`, `0`; a scenario's
/// `cvar` line replaces a text. Any other name reads as 0 and `cvar_set` of it changes nothing
/// (BUILTIN-11.8, DIFF-2.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cvars {
    entries: Vec<(String, String)>,
    /// How many times each setting of `entries`, by its place, has been set: QuakeWorld's
    /// `SV_CheckVars` notices a set by its new `string` pointer, whatever the text (QW-9.4).
    sets: Vec<u32>,
    /// The names of the settings QuakeWorld's server declares serverinfo, `cvar_t`'s `info`
    /// (QW-9.4), which each set copies into the serverinfo of [`Cvars::info`].
    info_names: Vec<String>,
    /// QuakeWorld's info strings (QW-9.1), which `Cvar_Set` writes the serverinfo of; empty
    /// for Quake's server, which has none.
    info: QuakeWorldInfo,
}

impl Default for Cvars {
    fn default() -> Self {
        let entries = vec![
            ("skill".to_string(), "1".to_string()),
            ("deathmatch".to_string(), "0".to_string()),
            ("coop".to_string(), "0".to_string()),
            ("teamplay".to_string(), "0".to_string()),
        ];
        Self {
            sets: vec![0; entries.len()],
            entries,
            info_names: Vec::new(),
            info: QuakeWorldInfo::default(),
        }
    }
}

impl Cvars {
    /// The settings a world of `game` starts from: Quake's four above, those four and
    /// `randomclass`, `registered`, `oem`, `sv_ce_scale` and `sv_ce_max_size` 0 for Hexen II
    /// (H2-2.5), and none for QuakeWorld's, whose server registers
    /// its own table (QW-7.6).
    #[must_use]
    pub fn of(game: Game) -> Self {
        match game {
            Game::Quake => Self::default(),
            Game::Hexen2 => {
                let mut cvars = Self::default();
                for name in [
                    "randomclass",
                    "registered",
                    "oem",
                    "sv_ce_scale",
                    "sv_ce_max_size",
                ] {
                    cvars.entries.push((name.to_owned(), "0".to_owned()));
                    cvars.sets.push(0);
                }
                cvars
            }
            Game::QuakeWorld => Self {
                entries: Vec::new(),
                sets: Vec::new(),
                ..Self::default()
            },
        }
    }

    /// The text of the setting named `name`, or `None` when there is none (BUILTIN-11.7).
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of the setting named `name`, its text read as id's `Q_atof` reads it into
    /// `cvar->value` (BUILTIN-11.7), or `None` when there is none.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<f32> {
        self.text(name).map(q_atof)
    }

    /// Sets the text of `name` when it is a known setting, else does nothing (BUILTIN-11.8,
    /// DIFF-2.4). Returns whether the setting existed.
    ///
    /// A serverinfo setting's new text goes to the server's info string too, as QuakeWorld's
    /// `Cvar_Set` does it, `if (var->info) Info_SetValueForKey (svs.info, var_name, value,
    /// MAX_SERVERINFO_STRING);` (QW-9.4).
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        let Some(place) = self.entries.iter().position(|(key, _)| key == name) else {
            return false;
        };
        if let Some(entry) = self.entries.get_mut(place) {
            entry.1 = value.to_string();
        }
        if let Some(sets) = self.sets.get_mut(place) {
            *sets = sets.wrapping_add(1);
        }
        if self.is_server_info(name) {
            let high = self.high_chars();
            // A refusal is only printed.
            let _refused = self.info.set_value_for_key(
                InfoTable::Server,
                name.as_bytes(),
                value.as_bytes(),
                high,
            );
        }
        true
    }

    /// Whether `name` is a serverinfo setting, `var->info` (QW-9.4).
    #[must_use]
    pub fn is_server_info(&self, name: &str) -> bool {
        self.info_names.iter().any(|info| info == name)
    }

    /// QuakeWorld's `Cvar_RegisterVariable` of a serverinfo setting (QW-9.4): `name` created
    /// with `value` unless it exists, then set through [`Cvars::set`], which copies it into
    /// the server's info string.
    pub fn create_server_info(&mut self, name: &str, value: &str) {
        if self.text(name).is_some() {
            return;
        }
        self.entries.push((name.to_owned(), String::new()));
        self.sets.push(0);
        self.info_names.push(name.to_owned());
        let _existed = self.set(name, value);
    }

    /// How many times the setting `name` has been set, `None` when there is none: a new
    /// count stands for the new `string` pointer `Cvar_Set` makes (QW-9.4).
    #[must_use]
    pub fn sets(&self, name: &str) -> Option<u32> {
        let place = self.entries.iter().position(|(key, _)| key == name)?;
        self.sets.get(place).copied()
    }

    /// QuakeWorld's info strings (QW-9.1).
    #[must_use]
    pub const fn info(&self) -> &QuakeWorldInfo {
        &self.info
    }

    /// QuakeWorld's info strings, for changing (QW-9.1).
    pub const fn info_mut(&mut self) -> &mut QuakeWorldInfo {
        &mut self.info
    }

    /// Whether a new info pair keeps high characters: `sv_highchars.value`, 0 until the setting
    /// is registered, as id's `cvar_t` starts with no value (QW-9.3).
    #[must_use]
    pub fn high_chars(&self) -> HighChars {
        match self.value("sv_highchars") {
            Some(value) if value != 0.0 => HighChars::Kept,
            Some(_) | None => HighChars::Filtered,
        }
    }

    /// Adds the setting `name` with `value` unless it exists, vkQuake's `Cvar_Create`
    /// (BUILTIN-18.6).
    pub fn create(&mut self, name: &str, value: &str) {
        if self.text(name).is_none() {
            self.entries.push((name.to_owned(), value.to_owned()));
            self.sets.push(0);
        }
    }
}

/// The bounds of a model list entry, for `setmodel` (BUILTIN-9.4, DIFF-6.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelBounds {
    /// The model's mins.
    pub mins: [f32; 3],
    /// The model's maxs.
    pub maxs: [f32; 3],
}

/// The deterministic random source of DIFF-6.2: a 32-bit linear congruential state.
///
/// `state = state * 1103515245 + 12345` modulo 2^32; each draw returns `(state >> 16) & 0x7fff`.
/// `random` (BUILTIN-6.6) is the only mock builtin that draws from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng {
    state: u32,
}

/// The multiplier of DIFF-6.2, `DIFF_RAND_MULTIPLIER`.
pub const DIFF_RAND_MULTIPLIER: u32 = 1_103_515_245;
/// The increment of DIFF-6.2, `DIFF_RAND_INCREMENT`.
pub const DIFF_RAND_INCREMENT: u32 = 12345;

impl Rng {
    /// A source seeded with the scenario's `seed` (DIFF-3.2, DIFF-2.2).
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// One draw: advances the state and returns `(state >> 16) & 0x7fff` (DIFF-6.2).
    pub fn next_rand(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(DIFF_RAND_MULTIPLIER)
            .wrapping_add(DIFF_RAND_INCREMENT);
        (self.state >> 16) & 0x7fff
    }
}

/// The three output buffers whose sizes the mock keeps (DIFF-6.5).
///
/// The mock keeps only the byte count of each: the unreliable datagram and the reliable
/// datagram (`LIMIT_MAX_DATAGRAM`, 1024) and the signon buffer (`BUILTIN_SIGNON_SIZE`, 8192).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buffers {
    /// Bytes in the unreliable datagram (`MSG_BROADCAST`).
    pub unreliable: usize,
    /// Bytes in the reliable datagram (`MSG_ALL`).
    pub reliable: usize,
    /// Bytes in the signon buffer (`MSG_INIT`); under vkQuake's profile, in its last signon
    /// buffer (BUILTIN-18.40).
    pub signon: usize,
    /// Signon buffers vkQuake has added past its first (BUILTIN-18.40).
    pub extra_signon_buffers: usize,
    /// Bytes in vkQuake's multicast buffer (`MSG_MULTICAST`, BUILTIN-18.40).
    pub multicast: usize,
    /// QuakeWorld's `sv.datagram.overflowed`: a write emptied the unreliable datagram since
    /// it was last cleared (QW-3.10).
    pub unreliable_overflowed: bool,
    /// QuakeWorld's `sv.signon_buffer_size` of each signon buffer `SV_FlushSignon` has moved
    /// past (QW-3.10).
    pub quake_world_signon_sizes: [usize; QW_MAX_SIGNON_BUFFERS],
}

/// `LIMIT_MAX_DATAGRAM`, the datagram size (BUILTIN-13.3).
pub const LIMIT_MAX_DATAGRAM: usize = 1024;
/// `BUILTIN_SIGNON_SIZE`, the signon buffer size (BUILTIN-13.3).
pub const BUILTIN_SIGNON_SIZE: usize = 8192;
/// `BUILTIN_CMD_TEXT_SIZE`, the command buffer size (BUILTIN-11.5).
pub const BUILTIN_CMD_TEXT_SIZE: usize = 8192;

/// `LIMIT_MAX_SOUNDS`, the sound precache list size (LIMIT-6.2), id's `MAX_SOUNDS`.
pub const LIMIT_MAX_SOUNDS: usize = 256;
/// `LIMIT_MAX_MODELS`, the model precache list size (LIMIT-6.2), id's `MAX_MODELS`.
pub const LIMIT_MAX_MODELS: usize = 256;

/// Hexen II's `MAX_MODELS`, its model precache list (H2-4.8).
pub const H2_MAX_MODELS: usize = 512;
/// Hexen II's `MAX_SOUNDS` under its default protocol, 19, `MAX_SOUNDS_H2MP` (H2-4.8).
pub const H2_MAX_SOUNDS: usize = 512;
/// Hexen II's `NET_MAXMESSAGE`, the size of its datagram, reliable datagram and signon
/// buffer (H2-4.12).
pub const H2_NET_MAXMESSAGE: usize = 16_384;
/// Hexen II's `STRINGTEMP_BUFFERS`, the ring of buffers `ftos` and `vtos` write (H2-4.5).
pub const H2_STRINGTEMP_BUFFERS: usize = 16;

/// vkQuake's `MAX_SOUNDS` (BUILTIN-18.3).
pub const VKQUAKE_MAX_SOUNDS: usize = 2048;
/// vkQuake's `MAX_DATAGRAM`, the size of its datagrams and multicast buffer (BUILTIN-18.40).
pub const VKQUAKE_MAX_DATAGRAM: usize = 64_000;
/// vkQuake's `SIGNON_SIZE`, the size of each of its signon buffers (BUILTIN-18.40).
pub const VKQUAKE_SIGNON_SIZE: usize = 31_500;
/// vkQuake's `MAX_SIGNON_BUFFERS` (BUILTIN-18.40).
pub const VKQUAKE_MAX_SIGNON_BUFFERS: usize = 256;

/// vkQuake's `MAX_MODELS` (BUILTIN-18.3).
pub const VKQUAKE_MAX_MODELS: usize = 8192;
/// vkQuake's runaway count in LIMIT-4.3's terms: a run executes at most 0x1000000 statements
/// (BUILTIN-18.26).
pub const VKQUAKE_RUNAWAY: u32 = 0x0100_0001;

/// What a builtin number the profile's dispatch does not implement does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unimplemented {
    /// The engine's error: `PF_Fixme` (BUILTIN-1.2, BUILTIN-18.2).
    #[default]
    Error,
    /// Nothing, returning 0: the compiler differential's choice, so a function a mod compiles
    /// for another engine runs to its end in both progs (DIFF-12.26).
    ReturnsZero,
}

/// Whose rules the mock follows where engines differ (BUILTIN-18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineProfile {
    /// id's engine: its builtin table and its limits.
    #[default]
    Id,
    /// vkQuake's: every builtin number reaches the dispatch and its precache lists are longer
    /// (BUILTIN-18.1, BUILTIN-18.3).
    VkQuake,
}

impl EngineProfile {
    /// The builtin numbers the engine's table has for a progs of `game`, as
    /// [`qc_vm::Builtins::limit`] gives them (VM-14.7): QuakeWorld's 83 (QW-3.1) and Hexen II's
    /// 114 (H2-2.3) under any profile, and for Quake id's 79 (LIMIT-5.1) or none for vkQuake
    /// (BUILTIN-18.1).
    #[must_use]
    pub const fn builtin_limit(self, game: Game) -> Option<u32> {
        match (game, self) {
            (Game::Quake, Self::Id) | (Game::QuakeWorld | Game::Hexen2, _) => {
                Some(game.num_builtins())
            }
            (Game::Quake, Self::VkQuake) => None,
        }
    }

    /// The count each run's runaway counter starts from (LIMIT-4.3): id's
    /// [`qc_vm::LIMIT_RUNAWAY`], or vkQuake's [`VKQUAKE_RUNAWAY`] (BUILTIN-18.26).
    #[must_use]
    pub const fn runaway(self) -> u32 {
        match self {
            Self::Id => qc_vm::LIMIT_RUNAWAY,
            Self::VkQuake => VKQUAKE_RUNAWAY,
        }
    }

    /// The bytes `WriteAngle` writes: id's one, vkQuake's two (`PRFL_SHORTANGLE`, BUILTIN-18.40).
    #[must_use]
    pub const fn angle_bytes(self) -> usize {
        match self {
            Self::Id => 1,
            Self::VkQuake => 2,
        }
    }

    /// The bytes `WriteCoord` writes: id's two, vkQuake's four (`PRFL_INT32COORD`, or
    /// `PRFL_FLOATCOORD` with the extensions, BUILTIN-18.40).
    #[must_use]
    pub const fn coord_bytes(self) -> usize {
        match self {
            Self::Id => core::mem::size_of::<i16>(),
            Self::VkQuake => core::mem::size_of::<f32>(),
        }
    }

    /// The size of message buffer `dest`, and `None` for a client's reliable message, which
    /// the mock does not keep (BUILTIN-13.3, BUILTIN-18.40).
    #[must_use]
    pub const fn message_limit(self, dest: MessageDest) -> Option<usize> {
        match (self, dest) {
            (_, MessageDest::One) => None,
            (Self::Id, MessageDest::Broadcast | MessageDest::All | MessageDest::Multicast) => {
                Some(LIMIT_MAX_DATAGRAM)
            }
            (Self::Id, MessageDest::Init) => Some(BUILTIN_SIGNON_SIZE),
            (Self::VkQuake, MessageDest::Broadcast | MessageDest::All | MessageDest::Multicast) => {
                Some(VKQUAKE_MAX_DATAGRAM)
            }
            (Self::VkQuake, MessageDest::Init) => Some(VKQUAKE_SIGNON_SIZE),
        }
    }

    /// The size of precache list `kind` (LIMIT-6.2, BUILTIN-18.3).
    #[must_use]
    pub const fn precache_limit(self, kind: Precache) -> usize {
        match (self, kind) {
            (Self::Id, Precache::Sound) => LIMIT_MAX_SOUNDS,
            (Self::Id, Precache::Model) => LIMIT_MAX_MODELS,
            (Self::VkQuake, Precache::Sound) => VKQUAKE_MAX_SOUNDS,
            (Self::VkQuake, Precache::Model) => VKQUAKE_MAX_MODELS,
        }
    }
}

/// The entries of each precache list when a caller gives more than the profile's (LIMIT-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrecacheRoom {
    /// The model list's entries, entry 0 among them.
    pub models: usize,
    /// The sound list's entries, entry 0 among them.
    pub sounds: usize,
}

impl PrecacheRoom {
    /// The entries of list `kind`.
    #[must_use]
    pub const fn entries(self, kind: Precache) -> usize {
        match kind {
            Precache::Model => self.models,
            Precache::Sound => self.sounds,
        }
    }
}

/// One of the two precache lists (BUILTIN-10, LIMIT-6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precache {
    /// The sound list, `precache_sound`.
    Sound,
    /// The model list, `precache_model`.
    Model,
}

/// An append that did not fit: a full precache list (LIMIT-6.2), message buffer
/// (BUILTIN-13.3) or command buffer (BUILTIN-11.5). Nothing was appended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow;

/// QuakeWorld's `MAX_MSGLEN` and `MAX_DATAGRAM`, 1450 each: the size of every server message
/// buffer (QW-3.10).
pub const QW_MAX_MSGLEN: usize = 1450;
/// `SV_FlushSignon`'s `sv.signon.maxsize - 512`: the bytes at which QuakeWorld moves to a new
/// signon buffer (QW-3.10).
pub const QW_SIGNON_FLUSH: usize = QW_MAX_MSGLEN - 512;
/// QuakeWorld's `MAX_SIGNON_BUFFERS` (QW-3.10).
pub const QW_MAX_SIGNON_BUFFERS: usize = 8;

/// What a QuakeWorld message buffer does with bytes that do not fit, its `allowoverflow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AllowOverflow {
    /// Set: the buffer is cleared and takes them.
    Cleared,
    /// Not set: `Sys_Error`.
    Error,
}

/// QuakeWorld's `sv.state` as `SV_SendServerInfoChange` reads it, `if (!sv.state) return;`
/// (QW-9.4): whether a level has begun to spawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelState {
    /// `ss_dead`: before `SV_SpawnServer` sets `sv.state = ss_loading;`.
    #[default]
    Dead,
    /// `ss_loading` or `ss_active`: from the level's spawn on.
    Begun,
}

/// `svc_serverinfo`'s byte before the key and the value (QW-9.4).
const SVC_SERVERINFO_BYTES: usize = 1;

/// The NUL `MSG_WriteString` ends each string with.
const STRING_END: usize = 1;

/// A QuakeWorld message write that did not fit (QW-3.10), id's `SZ_GetSpace` errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuakeWorldOverflow {
    /// `overflow without allowoverflow set`.
    Full,
    /// `%i is > full buffer size`, of a buffer with `allowoverflow`.
    Larger,
}

impl QuakeWorldOverflow {
    /// The `Sys_Error` of a write of `length` bytes that did not fit.
    #[must_use]
    pub const fn fatal(self, length: usize) -> FatalError {
        match self {
            Self::Full => FatalError::QuakeWorldOverflow,
            Self::Larger => FatalError::QuakeWorldLarger { length },
        }
    }
}

/// A network message destination id's `WriteDest` resolves `to` to (BUILTIN-13.1).
///
/// A client slot's reliable message ([`MessageDest::One`]) is not kept by the mock and never
/// overflows (DIFF-6.5); the other three are counted in [`Buffers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageDest {
    /// 0 `MSG_BROADCAST`: the unreliable datagram (BUILTIN-13.1).
    Broadcast,
    /// 1 `MSG_ONE`: the reliable message of `msg_entity`'s client slot (BUILTIN-13.1).
    One,
    /// 2 `MSG_ALL`: the reliable datagram (BUILTIN-13.1).
    All,
    /// 3 `MSG_INIT`: the signon buffer (BUILTIN-13.1).
    Init,
    /// 4 `MSG_EXT_MULTICAST` or 5 `MSG_EXT_ENTITY` under vkQuake's profile: the multicast
    /// buffer (BUILTIN-18.40).
    Multicast,
}

/// The mock engine fixture (DIFF-6). It answers the class `world` builtins by the
/// deterministic rules of DIFF-7.
#[derive(Clone, Debug, PartialEq)]
pub struct MockEngine {
    /// The sound precache list, entry 0 the empty string (DIFF-3.3, BUILTIN-10.3).
    pub sound_precache: Vec<String>,
    /// The model precache list: entry 0 empty, 1 the world, 2.. the submodels (DIFF-3.3).
    pub model_precache: Vec<String>,
    /// The bounds of each named model for `setmodel` (DIFF-6.3), when a `model` directive gave
    /// them; a name not here uses the DIFF-6.3 default rule.
    pub model_bounds: Vec<(String, ModelBounds)>,
    /// The 64 lightstyles, each a string or none (BUILTIN-12.6, DIFF-3.2).
    pub lightstyles: Vec<Option<String>>,
    /// The settings (DIFF-2.4).
    pub cvars: Cvars,
    /// Whether a `changelevel` was issued since the map started (BUILTIN-11.6, DIFF-6.4).
    pub changelevel_issued: bool,
    /// The command buffer `localcmd` and `changelevel` append to; never run (DIFF-6.4). Kept
    /// as bytes so an overflow is detected (BUILTIN-11.5).
    pub command_buffer: Vec<u8>,
    /// The three message buffer sizes (DIFF-6.5).
    pub buffers: Buffers,
    /// The random source (DIFF-6.2).
    pub rng: Rng,
    /// The engine-made strings, by their value (EDICT-13.1, EDICT-13.3).
    pub strings: EngineStrings,
    /// `checkclient`'s last choice and the clock at which it was made (DIFF-7.3).
    pub checkclient: CheckClient,
    /// Whether each client slot (1 to `maxclients`) has a player in it (DIFF-4.2).
    ///
    /// Index `n - 1` is client slot `n`; a slot that is active and spawned receives the
    /// printing and network builtins (BUILTIN-11, BUILTIN-12.7). The VM test environment that
    /// runs a single builtin leaves them all empty.
    pub clients_active: Vec<bool>,
    /// Whether the server is active, id's `sv.active` (BUILTIN-11.8, BUILTIN-12.7).
    ///
    /// `false` while the map loads (DIFF-3.2) and `true` from the settle frames on (DIFF-3.6);
    /// it decides whether `cvar_set` broadcasts and whether `lightstyle` sends.
    pub server_active: bool,
    /// QuakeWorld's `sv.state` as a serverinfo setting's change reads it (QW-9.4).
    pub level: LevelState,
    /// Whose rules the mock follows (BUILTIN-18); id's unless the caller chooses another.
    pub profile: EngineProfile,
    /// Precache lists of more entries than the profile's, for counting a map's precaches
    /// past them (LIMIT-6.3); `None`, the profile's.
    pub precache_room: Option<PrecacheRoom>,
    /// What a builtin number with no implementation does; the engine's error unless the
    /// caller chooses otherwise (DIFF-12.26).
    pub unimplemented: Unimplemented,
    /// The token list vkQuake's tokenize builtins fill and `argv` reads (BUILTIN-18.23).
    pub tokens: Tokens,
    /// Each client's userinfo, name and colours under vkQuake's profile (BUILTIN-18.27).
    pub clients: Clients,
    /// The client slots, from 0, QuakeWorld's `stuffcmd(e, "disconnect\n")` marked to be
    /// dropped as the frame's messages are sent, `cl->drop` (QW-3.9).
    pub drops: BTreeSet<usize>,
    /// The files QuakeC wrote and the open file table, under vkQuake's profile (BUILTIN-18.36).
    pub files: Files,
    /// vkQuake's 64 string buffers (BUILTIN-18.39).
    pub string_buffers: StringBuffers,
    /// The rerelease's localized strings, none unless the host loads them (RRE-1.6).
    pub localization: Localization,
    /// Hexen II's `strings.txt`, none unless the host loads it (H2-6.1).
    pub host_strings: HostStrings,
    /// Hexen II's mission pack objectives (H2-4.24).
    pub objectives: Objectives,
    /// Hexen II's effect slots, `sv.Effects` (H2-7).
    pub effects: Effects,
    /// The server clock `sv.time`, a `double` (DIFF-3.2): 1.0 at map start.
    ///
    /// `spawn` and `remove` read it for the edict reuse policy and `freetime` (EDICT-6,
    /// EDICT-7); `checkclient` reads it for its reconsider interval (DIFF-7.3). The runner
    /// advances it each frame (DIFF-5.2); the VM test environment leaves it at 1.0.
    pub clock: f64,
}

/// The lightstyle count id does not range-check against, `LIMIT_MAX_LIGHTSTYLES` (BUILTIN-12.6).
pub const LIMIT_MAX_LIGHTSTYLES: usize = 64;

/// A client slot's reliable message is `LIMIT_MAX_MSGLEN` bytes, id's `MAX_MSGLEN` (BUILTIN-13.4).
///
/// The mock does not keep it (DIFF-6.5), so this names the size for documentation only.
pub const LIMIT_MAX_MSGLEN: usize = 8000;

/// The engine-made strings the mock keeps, by their value (EDICT-13.1, EDICT-13.3).
///
/// An engine-made string is a value that cannot be a string-table offset; the mock uses the
/// negative values -1, -2, ... in the order the strings are made, and the differential
/// comparison compares their text, not their numbers (EDICT-13.3, DIFF-9.4). `ftos` and `vtos`
/// share one buffer value, so each call overwrites the previous text (BUILTIN-7.4).
///
/// It also notes when the buffer's text changes, so the differential host can write a string
/// record for it (TRACE-4.10, DIFF-3.9), as the oracle's `qs_engine_string_touched` marks the
/// buffer for its next change-carrying record ([`EngineStrings::take_temp_change`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineStrings {
    /// The `ftos`/`vtos` buffer value, once allocated (BUILTIN-7.4).
    temp_value: Option<i32>,
    /// Every engine string's text and whether it may be or was freed, in the order made: the
    /// string -1 first, so a value finds its entry without a search. The temp buffer's text is
    /// updated in place.
    entries: Vec<(Zone, Vec<u8>)>,
    /// Whether the buffer was allocated or given a different text since the last
    /// `take_temp_change` (DIFF-3.9).
    temp_changed: bool,
    /// The other fixed buffers the engine returns strings from, each value once allocated.
    statics: Vec<(StaticBuffer, i32)>,
    /// QuakeWorld's `pr_strtbl` from its entry 1 up to `num_prstr`: the buffer each
    /// `PR_SetString` gave an index (QW-4.2).
    pr_strtbl: Vec<SetString>,
    /// Hexen II's `pr_string_tempindex`, a byte, the ring buffer last written (H2-4.5).
    temp_ring: u8,
}

/// A buffer of id's code QuakeWorld's `PR_SetString` gives an engine string index (QW-4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetString {
    /// `ftos` and `vtos`'s `pr_string_temp`.
    Temp,
    /// One of the buffers [`StaticBuffer`] names.
    Static(StaticBuffer),
    /// `sv.name`, which `mapname` points to.
    MapName,
    /// `sv.worldmodel->name`, the world's `model`.
    WorldModel,
}

/// A fixed buffer of id's code whose text a builtin returns as a string, so a string held
/// from it changes when the buffer does (QW-4.2, QW-9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticBuffer {
    /// One of `Info_ValueForKey`'s four `value` buffers.
    InfoValue(usize),
    /// `PF_infokey`'s own `static char ov[256]`.
    InfoKeyOther,
    /// The constant `""` a missing key returns.
    Empty,
    /// QuakeWorld's `client_t` `name` of a client slot, which the slot's edict's `netname`
    /// points to, `ent->v.netname = PR_SetString(host_client->name);` (QW-4.2).
    ClientName(ClientSlot),
    /// One of Hexen II's [`H2_STRINGTEMP_BUFFERS`] `pr_string_temp` buffers, by its place in
    /// the ring (H2-4.5).
    TempRing(usize),
}

/// Whether `strunzone` may free an engine string (BUILTIN-18.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    /// The engine's own: never freed.
    Kept,
    /// `strzone` made it and `strunzone` has not freed it.
    Zoned,
    /// `strunzone` freed it, so it is no string any more: how many it had freed before, so two
    /// engines that freed the same strings in another order are not equal (DIFF-12.3).
    Freed(usize),
}

impl EngineStrings {
    /// QuakeWorld's `PR_SetString (s)` of the buffer `set` (QW-4.2): its index found again,
    /// `for (i = 0; i <= num_prstr; i++) if (pr_strtbl[i] == s) break; if (i < num_prstr)
    /// return -i;`, which misses the newest entry, else the next entry given to it.
    pub fn pr_set_string(&mut self, set: SetString) {
        let found = self.pr_strtbl.iter().position(|entry| *entry == set);
        // Entry `n` is `pr_strtbl[n + 1]`; `pr_strtbl[0]` is never set.
        let reused = found.is_some_and(|n| n.saturating_add(1) < self.pr_strtbl.len());
        if !reused {
            self.pr_strtbl.push(set);
        }
    }

    /// `num_prstr`, the entries QuakeWorld's `PR_SetString` has given since the progs loaded
    /// (QW-4.2), which `status` prints (QW-23.6).
    #[must_use]
    pub fn num_prstr(&self) -> usize {
        self.pr_strtbl.len()
    }

    /// Sets the one `ftos`/`vtos` temporary buffer to `text` and returns its value (BUILTIN-7.4).
    ///
    /// The first call allocates the value -1; later calls overwrite its text and return the
    /// same value, so an earlier result's text changes (BUILTIN-7.4).
    pub fn set_temp(&mut self, text: Vec<u8>) -> i32 {
        let value = match self.temp_value {
            Some(value) => value,
            None => {
                let value = self.next_value();
                self.temp_value = Some(value);
                self.entries.push((Zone::Kept, Vec::new()));
                self.temp_changed = true;
                value
            }
        };
        if let Some(entry) = self.entry_mut(value)
            && entry.1 != text
        {
            entry.1 = text;
            self.temp_changed = true;
        }
        self.pr_set_string(SetString::Temp);
        value
    }

    /// Sets the fixed buffer `buffer` to `text` and returns its value: allocated the first time,
    /// its text overwritten after, so a string taken from it earlier changes too (QW-9.6).
    pub fn set_static(&mut self, buffer: StaticBuffer, text: Vec<u8>) -> i32 {
        let value = match self.static_value(buffer) {
            Some(value) => value,
            None => {
                let value = self.next_value();
                self.entries.push((Zone::Kept, Vec::new()));
                self.statics.push((buffer, value));
                value
            }
        };
        if let Some(entry) = self.entry_mut(value) {
            entry.1 = text;
        }
        value
    }

    /// Writes `text` to the next of Hexen II's [`H2_STRINGTEMP_BUFFERS`] buffers and returns
    /// its value, `PR_GetTempString`'s `pr_string_temp[(STRINGTEMP_BUFFERS-1) &
    /// ++pr_string_tempindex]` (H2-4.5): buffer 1 first, the byte index wrapping, so the
    /// sixteenth call after one overwrites its text.
    pub fn set_temp_ring(&mut self, text: Vec<u8>) -> i32 {
        self.temp_ring = self.temp_ring.wrapping_add(1);
        let mask = H2_STRINGTEMP_BUFFERS.saturating_sub(1);
        self.set_static(
            StaticBuffer::TempRing(usize::from(self.temp_ring) & mask),
            text,
        )
    }

    /// The value of the fixed buffer `buffer`, when a builtin has returned a string from it.
    #[must_use]
    pub fn static_value(&self, buffer: StaticBuffer) -> Option<i32> {
        self.statics
            .iter()
            .find(|(named, _)| *named == buffer)
            .map(|&(_, value)| value)
    }

    /// Makes a new engine string holding `text`, with a fresh value (EDICT-13.1).
    ///
    /// Used for `mapname`, `netname` and the world's `model`; its value never changes.
    pub fn make(&mut self, text: Vec<u8>) -> i32 {
        let value = self.next_value();
        self.entries.push((Zone::Kept, text));
        value
    }

    /// Makes a new engine string holding `text` that [`Self::unzone`] may free, `strzone`'s
    /// (BUILTIN-18.9).
    pub fn zone(&mut self, text: Vec<u8>) -> i32 {
        let value = self.next_value();
        self.entries.push((Zone::Zoned, text));
        value
    }

    /// Frees the string `value` when [`Self::zone`] made it and it is not freed yet; returns
    /// whether it did (BUILTIN-18.9).
    pub fn unzone(&mut self, value: i32) -> bool {
        let freed = self
            .entries
            .iter()
            .filter(|(zone, _)| matches!(zone, Zone::Freed(_)))
            .count();
        match self.entry_mut(value) {
            Some(entry) if entry.0 == Zone::Zoned => {
                entry.0 = Zone::Freed(freed);
                true
            }
            Some(_) | None => false,
        }
    }

    /// The temp buffer's value and text when it was allocated or given a different text since
    /// the last call, else `None`; the note is then cleared (DIFF-3.9).
    pub fn take_temp_change(&mut self) -> Option<(i32, Vec<u8>)> {
        if !core::mem::take(&mut self.temp_changed) {
            return None;
        }
        let value = self.temp_value?;
        Some((value, self.text(value)?.to_vec()))
    }

    /// The text of the engine string `value`, or `None` when no engine string has it.
    #[must_use]
    pub fn text(&self, value: i32) -> Option<&[u8]> {
        let (zone, text) = self.entries.get(Self::index(value)?)?;
        match zone {
            Zone::Kept | Zone::Zoned => Some(text.as_slice()),
            Zone::Freed(_) => None,
        }
    }

    /// Where the entry of the engine string `value` is: -1's first (EDICT-13.3).
    fn index(value: i32) -> Option<usize> {
        usize::try_from(value.checked_neg()?.checked_sub(1)?).ok()
    }

    /// The entry of the engine string `value`, freed or not.
    fn entry_mut(&mut self, value: i32) -> Option<&mut (Zone, Vec<u8>)> {
        self.entries.get_mut(Self::index(value)?)
    }

    /// The next free engine-string value: -1, then -2, and so on (EDICT-13.3).
    fn next_value(&mut self) -> i32 {
        let next = self
            .entries
            .len()
            .checked_add(1)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(1);
        next.checked_neg().unwrap_or(i32::MIN)
    }
}

/// `checkclient`'s stored choice and the clock at which it was made (DIFF-7.3).
///
/// Both start at 0 (DIFF-3.2): the last choice is edict 0 (the world) and the time is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CheckClient {
    /// The edict number of the last client `checkclient` chose, id's `sv.lastcheck`.
    pub last_check: i32,
    /// The clock at the last choice, id's `sv.lastchecktime` (a `double`).
    pub last_check_time: f64,
}

/// The `checkclient` reconsider interval, id's `0.1` seconds (DIFF-7.3, BUILTIN-14.3).
pub const BUILTIN_CHECKCLIENT_INTERVAL: f64 = 0.1;

/// `FL_NOTARGET`, the flag `checkclient` skips (DIFF-7.3), id's `FL_NOTARGET`.
pub const BUILTIN_FL_NOTARGET: i32 = 128;

/// `FL_ONGROUND`, one of the flags `walkmove` and `movetogoal` need (DIFF-7.7).
pub const BUILTIN_FL_ONGROUND: i32 = 512;
/// `FL_FLY`, one of the flags `walkmove` and `movetogoal` need (DIFF-7.7).
pub const BUILTIN_FL_FLY: i32 = 1;
/// `FL_SWIM`, one of the flags `walkmove` and `movetogoal` need (DIFF-7.7).
pub const BUILTIN_FL_SWIM: i32 = 2;

impl MockEngine {
    /// Each string QuakeC holds from one of `Info_ValueForKey`'s buffers given the buffer's
    /// text now, as it points into the buffer, which every lookup writes (QW-9.2, QW-9.6).
    pub fn sync_info_buffers(&mut self) {
        for buffer in 0..INFO_VALUE_BUFFERS {
            let named = StaticBuffer::InfoValue(buffer);
            if self.strings.static_value(named).is_some() {
                let text = self.cvars.info().buffer(buffer).to_vec();
                let _value = self.strings.set_static(named, text);
            }
        }
    }

    /// `Cvar_Set (name, value)`: the setting set through [`Cvars::set`], the info buffers
    /// QuakeC holds brought up to date, and for a QuakeWorld serverinfo setting once a level
    /// has begun to spawn, `SV_SendServerInfoChange`'s `svc_serverinfo`, the key and the value
    /// to `sv.reliable_datagram` (QW-9.4). Returns whether the setting existed.
    ///
    /// # Errors
    ///
    /// [`FatalError::QuakeWorldOverflow`] when the change does not fit the reliable datagram,
    /// which has no `allowoverflow`; the setting is set.
    pub fn cvar_set(&mut self, name: &str, value: &str) -> Result<bool, FatalError> {
        let existed = self.cvars.set(name, value);
        self.sync_info_buffers();
        if self.cvars.is_server_info(name) {
            self.send_server_info_change(name.as_bytes(), value.as_bytes())?;
        }
        Ok(existed)
    }

    /// `SV_SendServerInfoChange (key, value)` (QW-9.4, QW-15.5): once a level has begun to
    /// spawn, `svc_serverinfo`, the key and the value to `sv.reliable_datagram`; before, nothing.
    ///
    /// # Errors
    ///
    /// [`FatalError::QuakeWorldOverflow`] when the change does not fit the reliable datagram,
    /// which has no `allowoverflow`.
    pub fn send_server_info_change(&mut self, key: &[u8], value: &[u8]) -> Result<(), FatalError> {
        if self.level != LevelState::Begun {
            return Ok(());
        }
        let len = SVC_SERVERINFO_BYTES
            .saturating_add(key.len())
            .saturating_add(STRING_END)
            .saturating_add(value.len())
            .saturating_add(STRING_END);
        self.append_quake_world_message(MessageDest::All, len)
            .map_err(|overflow| overflow.fatal(len))
    }

    /// A fresh fixture for a map, before any spawn function runs (DIFF-3.2, DIFF-3.3).
    ///
    /// The sound list holds entry 0; the model list holds entry 0, `maps/<map>.bsp` and the
    /// `submodels` names `*1`..`*n`. The lightstyles are empty, the buffers empty, the
    /// `changelevel` flag clear, and the random source is seeded.
    #[must_use]
    pub fn new(map: &str, submodels: usize, seed: u32) -> Self {
        let mut model_precache = vec![String::new(), format!("maps/{map}.bsp")];
        for n in 1..=submodels {
            model_precache.push(format!("*{n}"));
        }
        Self {
            sound_precache: vec![String::new()],
            model_precache,
            model_bounds: Vec::new(),
            lightstyles: vec![None; LIMIT_MAX_LIGHTSTYLES],
            cvars: Cvars::default(),
            changelevel_issued: false,
            command_buffer: Vec::new(),
            buffers: Buffers::default(),
            rng: Rng::new(seed),
            strings: EngineStrings::default(),
            checkclient: CheckClient::default(),
            clients_active: Vec::new(),
            server_active: false,
            level: LevelState::Dead,
            profile: EngineProfile::Id,
            precache_room: None,
            unimplemented: Unimplemented::Error,
            tokens: Tokens::default(),
            clients: Clients::default(),
            drops: BTreeSet::new(),
            files: Files::default(),
            string_buffers: StringBuffers::default(),
            localization: Localization::default(),
            host_strings: HostStrings::default(),
            objectives: Objectives::default(),
            effects: Effects::default(),
            clock: 1.0,
        }
    }

    /// Whether client slot `number` (1 to `maxclients`) has a player (DIFF-4.2).
    ///
    /// A slot outside 1 to `clients_active.len()` is never active.
    #[must_use]
    pub fn client_active(&self, number: usize) -> bool {
        number
            .checked_sub(1)
            .and_then(|index| self.clients_active.get(index))
            .copied()
            .unwrap_or(false)
    }

    /// The names of precache list `kind`, entry 0 the empty string.
    #[must_use]
    pub fn precache_names(&self, kind: Precache) -> &[String] {
        self.precache_list(kind)
    }

    /// The list `kind` names.
    fn precache_list(&self, kind: Precache) -> &Vec<String> {
        match kind {
            Precache::Sound => &self.sound_precache,
            Precache::Model => &self.model_precache,
        }
    }

    /// The entry number of `name` in precache list `kind`, looked up from entry 0, or `None`
    /// (BUILTIN-9.3, BUILTIN-12.2). Entry 0 is the empty string.
    #[must_use]
    pub fn precache_index(&self, kind: Precache, name: &str) -> Option<usize> {
        self.precache_list(kind)
            .iter()
            .position(|entry| entry == name)
    }

    /// Appends `name` to precache list `kind` unless it is already there (BUILTIN-10.3).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the list already has [`EngineProfile::precache_limit`] entries
    /// (LIMIT-6.2, BUILTIN-18.3).
    pub fn precache(&mut self, kind: Precache, name: &str) -> Result<(), Overflow> {
        let limit = self.profile.precache_limit(kind);
        self.precache_up_to(kind, name, limit)
    }

    /// Appends `name` to precache list `kind` as [`Self::precache`] does, with Hexen II's
    /// lists, [`H2_MAX_SOUNDS`] and [`H2_MAX_MODELS`] entries (H2-4.8).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the list is full.
    pub fn precache_hexen2(&mut self, kind: Precache, name: &str) -> Result<(), Overflow> {
        let limit = match kind {
            Precache::Sound => H2_MAX_SOUNDS,
            Precache::Model => H2_MAX_MODELS,
        };
        self.precache_up_to(kind, name, limit)
    }

    /// Appends `name` to list `kind` unless it is there, refusing it when the list has `limit`
    /// entries, or the room [`Self::precache_room`] gives in place of `limit`.
    fn precache_up_to(&mut self, kind: Precache, name: &str, limit: usize) -> Result<(), Overflow> {
        if self.precache_index(kind, name).is_some() {
            return Ok(());
        }
        let limit = self.precache_room.map_or(limit, |room| room.entries(kind));
        let list = match kind {
            Precache::Sound => &mut self.sound_precache,
            Precache::Model => &mut self.model_precache,
        };
        if list.len() >= limit {
            return Err(Overflow);
        }
        list.push(name.to_owned());
        Ok(())
    }

    /// Gives the light style array `styles` entries in place of id's
    /// [`LIMIT_MAX_LIGHTSTYLES`], for counting a map that sets more (LIMIT-6.4); fewer than
    /// id's are taken as id's.
    pub fn set_lightstyle_room(&mut self, styles: usize) {
        self.lightstyles
            .resize(styles.max(LIMIT_MAX_LIGHTSTYLES), None);
    }

    /// Sets lightstyle `style` to `value` (BUILTIN-12.6); `style` is already range-checked by
    /// the caller to the array, 0 to [`LIMIT_MAX_LIGHTSTYLES`] - 1 unless given more room.
    pub fn set_lightstyle(&mut self, style: usize, value: &[u8]) {
        if let Some(cell) = self.lightstyles.get_mut(style) {
            *cell = Some(String::from_utf8_lossy(value).into_owned());
        }
    }

    /// Appends `len` bytes to message buffer `dest` (DIFF-6.5).
    ///
    /// `dest` is 0 (`MSG_BROADCAST`, the unreliable datagram), 2 (`MSG_ALL`, the reliable
    /// datagram) or 3 (`MSG_INIT`, the signon buffer); a client's reliable message
    /// (`MSG_ONE`) is not kept and never overflows (DIFF-6.5).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the bytes do not fit, id's `SZ_GetSpace: overflow` (BUILTIN-13.3); the
    /// size is not changed.
    pub fn append_message(&mut self, dest: MessageDest, len: usize) -> Result<(), Overflow> {
        let limit = self.profile.message_limit(dest);
        self.append_message_up_to(dest, len, limit)
    }

    /// Appends `len` bytes to Hexen II's message buffer `dest` as [`Self::append_message`]
    /// does, each buffer [`H2_NET_MAXMESSAGE`] bytes (H2-4.12).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the bytes do not fit; the size is not changed.
    pub fn append_hexen2_message(&mut self, dest: MessageDest, len: usize) -> Result<(), Overflow> {
        let limit = match dest {
            MessageDest::One => None,
            MessageDest::Broadcast
            | MessageDest::All
            | MessageDest::Init
            | MessageDest::Multicast => Some(H2_NET_MAXMESSAGE),
        };
        self.append_message_up_to(dest, len, limit)
    }

    /// Appends `len` bytes to `dest` when they fit in `limit`; `None` keeps no count.
    fn append_message_up_to(
        &mut self,
        dest: MessageDest,
        len: usize,
        limit: Option<usize>,
    ) -> Result<(), Overflow> {
        let Some(limit) = limit else {
            return Ok(());
        };
        let used = match dest {
            MessageDest::Broadcast => &mut self.buffers.unreliable,
            MessageDest::All => &mut self.buffers.reliable,
            MessageDest::Init => &mut self.buffers.signon,
            MessageDest::Multicast => &mut self.buffers.multicast,
            MessageDest::One => return Ok(()),
        };
        match used.checked_add(len) {
            Some(new) if new <= limit => {
                *used = new;
                Ok(())
            }
            _ => Err(Overflow),
        }
    }

    /// Appends `len` bytes to QuakeWorld's message buffer `dest` (QW-3.10), every one
    /// [`QW_MAX_MSGLEN`] bytes: `sv.datagram`, the one with `allowoverflow`, is cleared and
    /// takes the bytes when they do not fit, as `SZ_GetSpace` does; `MSG_ONE` goes to the
    /// client's reliable stream and is not kept.
    ///
    /// # Errors
    ///
    /// [`QuakeWorldOverflow::Full`] when the bytes do not fit a buffer without
    /// `allowoverflow`, [`QuakeWorldOverflow::Larger`] when they are more than a whole buffer;
    /// the size is not changed.
    pub fn append_quake_world_message(
        &mut self,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), QuakeWorldOverflow> {
        let (used, overflow) = match dest {
            MessageDest::Broadcast => (&mut self.buffers.unreliable, AllowOverflow::Cleared),
            MessageDest::All => (&mut self.buffers.reliable, AllowOverflow::Error),
            MessageDest::Init => (&mut self.buffers.signon, AllowOverflow::Error),
            MessageDest::Multicast => (&mut self.buffers.multicast, AllowOverflow::Error),
            MessageDest::One => return Ok(()),
        };
        match used.checked_add(len) {
            Some(new) if new <= QW_MAX_MSGLEN => *used = new,
            _ => match overflow {
                AllowOverflow::Error => return Err(QuakeWorldOverflow::Full),
                AllowOverflow::Cleared if len > QW_MAX_MSGLEN => {
                    return Err(QuakeWorldOverflow::Larger);
                }
                AllowOverflow::Cleared => {
                    *used = len;
                    self.buffers.unreliable_overflowed = true;
                }
            },
        }
        Ok(())
    }

    /// QuakeWorld's `SV_FlushSignon` (QW-3.10), after each spawn function of the map: once
    /// the signon buffer holds [`QW_SIGNON_FLUSH`] bytes or more, a new, empty one; the
    /// eighth is an error.
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the buffer must move on and seven are in use, id's
    /// `sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1`.
    pub fn flush_quake_world_signon(&mut self) -> Result<(), Overflow> {
        if self.buffers.signon < QW_SIGNON_FLUSH {
            return Ok(());
        }
        let next = self.buffers.extra_signon_buffers.saturating_add(1);
        if next >= QW_MAX_SIGNON_BUFFERS.saturating_sub(1) {
            return Err(Overflow);
        }
        // `sv.signon_buffer_size[sv.num_signon_buffers-1] = sv.signon.cursize;`
        if let Some(size) = self
            .buffers
            .quake_world_signon_sizes
            .get_mut(self.buffers.extra_signon_buffers)
        {
            *size = self.buffers.signon;
        }
        self.buffers.extra_signon_buffers = next;
        self.buffers.signon = 0;
        Ok(())
    }

    /// vkQuake's `SV_ReserveSignonSpace (bytes)` (BUILTIN-18.40): a new, empty signon buffer
    /// when the bytes do not fit in the last, at most [`VKQUAKE_MAX_SIGNON_BUFFERS`]; the write
    /// that follows is [`Self::append_message`]'s.
    ///
    /// # Errors
    ///
    /// [`Overflow`] when a new buffer is needed and there are already 256, vkQuake's
    /// `SV_AddSignonBuffer overflow`.
    pub fn reserve_signon(&mut self, bytes: usize) -> Result<(), Overflow> {
        if self.buffers.signon.saturating_add(bytes) > VKQUAKE_SIGNON_SIZE {
            if self.buffers.extra_signon_buffers.saturating_add(1) >= VKQUAKE_MAX_SIGNON_BUFFERS {
                return Err(Overflow);
            }
            self.buffers.extra_signon_buffers = self.buffers.extra_signon_buffers.saturating_add(1);
            self.buffers.signon = 0;
        }
        Ok(())
    }

    /// Appends `text` to the command buffer `localcmd` and `changelevel` use (BUILTIN-11.5).
    ///
    /// # Errors
    ///
    /// [`Overflow`] when the contents plus `text` would reach [`BUILTIN_CMD_TEXT_SIZE`]; `text`
    /// is dropped (BUILTIN-11.5).
    pub fn append_command(&mut self, text: &[u8]) -> Result<(), Overflow> {
        let fits = self
            .command_buffer
            .len()
            .checked_add(text.len())
            .is_some_and(|total| total < BUILTIN_CMD_TEXT_SIZE);
        if fits {
            self.command_buffer.extend_from_slice(text);
            Ok(())
        } else {
            Err(Overflow)
        }
    }

    /// The bounds for a model list entry's name, by the DIFF-6.3 rule.
    ///
    /// Entry 0 is `'0 0 0'`/`'0 0 0'`; a name a `model` directive gave uses those bounds; any
    /// other name ending in `.mdl` is `'-16 -16 -16'`/`'16 16 16'`; every other name (the
    /// world, submodels and sprites among them) is `'0 0 0'`/`'0 0 0'`.
    #[must_use]
    pub fn model_bounds_for(&self, name: &str) -> ModelBounds {
        if name.is_empty() {
            return ModelBounds {
                mins: [0.0; 3],
                maxs: [0.0; 3],
            };
        }
        if let Some((_, bounds)) = self.model_bounds.iter().find(|(key, _)| key == name) {
            return *bounds;
        }
        if name.as_bytes().ends_with(b".mdl") {
            return ModelBounds {
                mins: [-16.0; 3],
                maxs: [16.0; 3],
            };
        }
        ModelBounds {
            mins: [0.0; 3],
            maxs: [0.0; 3],
        }
    }
}
