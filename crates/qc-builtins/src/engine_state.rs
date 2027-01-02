// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_lightstyle, PF_cvar, PF_cvar_set
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cvar.c, Cvar_Set
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_SendServerInfoChange

//! [`EngineState`]: what the engine keeps that a builtin reads or writes (BUILTIN-4.2).
//!
//! It is the precache lists and model bounds, the lightstyles, the settings, the clock, the
//! command buffer, the engine's own strings and the random source. A running game keeps them
//! here, and so does a program run on its own for a test or for the comparison with id's VM.
//!
//! It counts the bytes of the message buffers and does not keep the bytes (DIFF-6.5). The game's
//! server writes them, in `qs-sim`.
//!
//! Where a method does what a function of id's does, it cites the function. Some choices are
//! this project's own, such as the random source (DIFF-6.2), so that two runs give the same
//! result.

mod cvars;
mod message;
mod played;
mod precache;
mod profile;
mod rng;
mod strings;
mod temp_strings;

pub(crate) use cvars::wildcmp;
pub use cvars::{Access, Cvars, Setting};
pub use message::{
    BUILTIN_SIGNON_SIZE, Buffers, H2_NET_MAXMESSAGE, LIMIT_MAX_DATAGRAM, MessageDest, Overflow,
    QW_MAX_MSGLEN, QW_MAX_SIGNON_BUFFERS, QW_SIGNON_FLUSH, QuakeWorldOverflow,
    VKQUAKE_MAX_DATAGRAM,
};
pub use played::{Delivery, Multicast, PlayedProtocol, PlayedServer, Receivers};
pub use precache::{H2_MAX_MODELS, H2_MAX_SOUNDS, ModelBounds, Precache, PrecacheRoom};
pub use profile::{BuiltinSet, Unimplemented};
pub use rng::Rng;
pub use strings::{EngineStrings, SetString, StaticBuffer};

use std::collections::BTreeSet;

use qc_progs::{GameProfile, Progs};
use qc_vm::Machine;

use crate::error::FatalError;
use crate::files::Files;
use crate::fte::{FteState, Logic, MeshSigns, Numbers, Rules, Unnamed};
use crate::hexen2_effects::Effects;
use crate::hexen2_objectives::Objectives;
use crate::hexen2_strings::HostStrings;
use crate::info::INFO_VALUE_BUFFERS;
use crate::localization::Localization;
use crate::strbuf::StringBuffers;
use crate::system::Host;
use crate::tokenize::Tokens;
use crate::userinfo::Clients;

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

/// The game that a map was made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapOrigin {
    /// One of the Quake games.
    #[default]
    Quake,
    /// Half-Life: a map of version 30.
    HalfLife,
}

/// What the engine keeps that a builtin reads or writes (BUILTIN-4.2, DIFF-6).
#[derive(Clone, Debug, PartialEq)]
pub struct EngineState {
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
    /// The builtin numbers of a program that FTEQW runs, FTE's `pr_builtin` (FTEBI-1); `None` on
    /// another engine, whose table is fixed.
    pub fte_numbers: Option<Numbers>,
    /// What the builtins of a program that FTEQW runs keep between calls.
    pub fte: FteState,
    /// The game's files, which the builtins read and write (BUILTIN-18.52, FTEBI-53.8).
    pub host: Host,
    /// Whose map the level is (FTEBI-48.2).
    pub map_origin: MapOrigin,
    /// What the builtins printed on the console since the host took it, `Con_Printf`
    /// (BUILTIN-3.4).
    pub console: Vec<u8>,
    /// QuakeWorld's `sv.state` as a serverinfo setting's change reads it (QW-9.4).
    pub level: LevelState,
    /// The game and the engine the program is run as, whose rules the builtins follow.
    pub profile: GameProfile,
    /// Precache lists of more entries than the profile's, for counting a map's precaches
    /// past them (LIMIT-6.3); `None`, the profile's.
    pub precache_room: Option<PrecacheRoom>,
    /// The server the program is played on (BUILTIN-18.47); `None` for a program run on its own.
    pub played: Option<PlayedServer>,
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
    /// The files that a program of vkQuake's has open (BUILTIN-18.52).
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

impl EngineState {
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
        if let Some(name) = self.cvars.server_info_name(name).map(str::to_owned) {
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
        // FTEBI-34.10: FTE tells every change of a key itself.
        if self.level != LevelState::Begun || self.profile.starts_as_fte() {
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

    /// The state for a map of a program run as `profile`, before any spawn function runs
    /// (DIFF-3.2, DIFF-3.3).
    ///
    /// The sound list holds entry 0; the model list holds entry 0, `maps/<map>.bsp` and the
    /// `submodels` names `*1`..`*n`. The lightstyles are empty, the buffers empty, the
    /// `changelevel` flag clear, and the random source is seeded.
    #[must_use]
    pub fn new(profile: GameProfile, map: &str, submodels: usize, seed: u32) -> Self {
        let mut model_precache = vec![String::new(), format!("maps/{map}.bsp")];
        for n in 1..=submodels {
            model_precache.push(format!("*{n}"));
        }
        Self {
            sound_precache: vec![String::new()],
            model_precache,
            model_bounds: Vec::new(),
            lightstyles: vec![None; LIMIT_MAX_LIGHTSTYLES],
            cvars: Cvars::on_its_own(profile),
            changelevel_issued: false,
            command_buffer: Vec::new(),
            buffers: Buffers::default(),
            rng: Rng::new(seed),
            strings: EngineStrings::new(profile),
            checkclient: CheckClient::default(),
            clients_active: Vec::new(),
            server_active: false,
            fte_numbers: profile.runs_fte_vm().then(|| {
                let mut numbers = Numbers::new(profile.game());
                numbers.reset(Rules::default());
                numbers
            }),
            fte: FteState::default(),
            host: Host::default(),
            map_origin: MapOrigin::default(),
            console: Vec::new(),
            level: LevelState::Dead,
            profile,
            precache_room: None,
            played: None,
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

    /// Gives the builtins of `progs`, which `machine` has just loaded, their numbers, when FTEQW
    /// runs it (FTEBI-1.2, FTEBI-1.4, FTEBI-1.6).
    pub fn number_builtins(&mut self, progs: &Progs<'_>, machine: &mut Machine) {
        if !self.profile.runs_fte_vm() {
            return;
        }
        let game = self.profile.game();
        let mut numbers = Numbers::new(game);
        machine.name_builtins(progs, |name| {
            let unnamed = match numbers.map_named(name) {
                Ok(number) => return Some(number),
                Err(unnamed) => unnamed,
            };
            let name = String::from_utf8_lossy(name);
            match unnamed {
                Unnamed::Unknown => {}
                Unnamed::NoNumber => {
                    self.print(format!("No more builtin slots to allocate for {name}\n"));
                }
            }
            self.print_for_developer(format!("Unknown ssqc builtin: {name}\n"));
            None
        });
        self.fte.logic = Logic::of(progs, game);
        let printed = numbers.reset(Rules::of(progs, game, &self.cvars));
        self.print(printed);
        self.fte_numbers = Some(numbers);
    }

    /// `r_meshpitch` and `r_meshroll`.
    #[must_use]
    pub fn mesh_signs(&self) -> MeshSigns {
        let value = |name: &str| self.cvars.value(name);
        MeshSigns::from_settings(value("r_meshpitch"), value("r_meshroll"))
    }

    /// Whose rules the program that FTE runs is written for.
    #[must_use]
    pub const fn logic(&self) -> Logic {
        self.fte.logic
    }

    /// `Con_Printf`: `text` is on the console (BUILTIN-3.4), as much of it as the engine writes at
    /// once (FTEBI-2.6).
    pub fn print(&mut self, text: impl AsRef<[u8]>) {
        let text = text.as_ref();
        let most = self.profile.longest_print().unwrap_or(text.len());
        self.console
            .extend_from_slice(text.get(..most).unwrap_or(text));
    }

    /// Prints a text that the engine writes a piece at a time, as `ED_Print` does an edict's fields:
    /// each line is a print of its own.
    pub fn print_lines(&mut self, text: &[u8]) {
        for line in text.split_inclusive(|byte| *byte == b'\n') {
            self.print(line);
        }
    }

    /// `Con_DPrintf`: [`Self::print`] when the setting `developer` is not 0.
    pub fn print_for_developer(&mut self, text: impl AsRef<[u8]>) {
        if self.is_developer() {
            self.print(text);
        }
    }

    /// `developer.value`.
    #[must_use]
    pub fn is_developer(&self) -> bool {
        self.cvars
            .value("developer")
            .is_some_and(|value| value != 0.0)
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

    /// `Cbuf_AddText`: appends `text` to the command buffer `localcmd` and `changelevel` use. Text
    /// that would bring the contents to the buffer's size is dropped, with a message
    /// (BUILTIN-11.5, FTEBI-14.5).
    pub fn append_command(&mut self, text: &[u8]) {
        let size = self.profile.command_buffer_size();
        let fits = self
            .command_buffer
            .len()
            .checked_add(text.len())
            .is_some_and(|total| total < size);
        if fits {
            self.command_buffer.extend_from_slice(text);
        } else {
            self.print("Cbuf_AddText: overflow\n");
        }
    }
}
