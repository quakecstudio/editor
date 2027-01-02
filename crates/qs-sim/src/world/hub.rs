// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_SavegameComment, SaveGamestate, RestoreClients, LoadGamestate, Host_Changelevel2_f, Host_Restart_f, Host_Savegame_f, Host_Loadgame_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SpawnServer, SV_SaveSpawnparms

//! Hexen II's level states (H2-16): `SaveGamestate` writes a level, or its clients, as text
//! when the game leaves a level of a unit, and `LoadGamestate` puts it back when the game
//! returns; `RestoreClients` brings the players from the level they left.

use qc_builtins::hexen2_effects::Effects;
use qc_edict::EdictNumber;
use std::collections::BTreeMap;

use qc_progs::{Game, Progs};
use qc_types::{PROGS_OFS_PARM0, Slot};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{ProgramNumber, RunError, ServerState};
use qs_bytes::stdio::{Conversion, Scan, format_f};
use qs_vfs::MissionPack;

use super::save::{MAX_LIGHTSTYLES, SAVEGAME_VERSION, SaveError, next_block};
use super::{SpawnWatch, Spawner, World};
use crate::clients::{ClientId, ClientParms, NUM_SPAWN_PARMS};
use crate::messages::{split_block, split_saved};
use crate::server::ServerCall;
use crate::spawn::{ParseRules, Parser, SpawnError, Token};

/// `FL_ARCHIVE_OVERRIDE` (`server.h`): an edict `SaveGamestate` does not write.
const FL_ARCHIVE_OVERRIDE: i32 = 1_048_576;
/// `SAVEGAME_COMMENT_LENGTH`: the comment's characters, "0-19: level name, 21-rest: save
/// time".
const COMMENT_LENGTH: usize = 39;
/// The level name's most characters in the comment.
const COMMENT_NAME: usize = 20;
/// Where the save time starts in the comment.
const COMMENT_TIME_AT: usize = 21;

/// What `SaveGamestate` writes (H2-16.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamestateScope<'a> {
    /// The level, `<map>.gip`: its header with the time `stamp`, light styles, effects,
    /// globals and edicts.
    Level(&'a SaveStamp),
    /// Its clients, `clients.gip`: the active clients' edicts alone.
    Clients,
}

/// What Hexen II keeps in its user directory between the levels of a unit (H2-16.7): each
/// level left with `changelevel2`, `<map>.gip`; the clients' last state, `clients.gip`; and
/// `old_svtime`, the time the last level was left at. The host keeps it with the rest of
/// [`super::HostState`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hub {
    levels: BTreeMap<String, Vec<u8>>,
    clients: Option<Vec<u8>>,
    left_at: f64,
}

/// Which level command brought the clients to a level whose state the hub may keep
/// (H2-16.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// `changelevel2`: `LoadGamestate (level, startspot, 0)`.
    Unit,
    /// `restart restore`: `LoadGamestate (mapname, startspot, 3)`.
    Restore,
    /// `load` of a saved game: `LoadGamestate (mapname, NULL, 2)` (H2-16.8).
    Load,
}

/// A Hexen II saved game (H2-16.8): the directory `Host_Savegame_f` writes, `info.dat` and
/// each level the hub kept, `<map>.gip`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hexen2Save {
    /// `info.dat`.
    pub info: Vec<u8>,
    /// Each `.gip` file's text by its name.
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Whether a saved game's objective masks must read, `if (gameflags & GAME_PORTALS)`: the
/// mission pack's must (H2-16.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectiveMasks {
    /// Portals of Praevus: a mask that does not read fails the load.
    Required,
    /// The original game: a mask that does not read keeps the one before.
    Optional,
}

impl From<MissionPack> for ObjectiveMasks {
    /// `gameflags & GAME_PORTALS`, set whenever the search path holds the mission pack, whatever
    /// game directory is played on top of it (H2-8.8).
    fn from(pack: MissionPack) -> Self {
        match pack {
            MissionPack::Present => Self::Required,
            MissionPack::Absent => Self::Optional,
        }
    }
}

/// The extension of a level state's file.
const GIP: &str = ".gip";

/// The settings `Host_Loadgame_f` reads after the time and the player count, in order, each
/// set when it is not below 0.
const LOADED_SETTINGS: [&str; 5] = [
    "deathmatch",
    "coop",
    "teamplay",
    "randomclass",
    "_cl_playerclass",
];

/// The settings `Host_Loadgame_f` sets to 0 before it reads them.
const CLEARED_SETTINGS: [&str; 4] = ["deathmatch", "coop", "teamplay", "randomclass"];

/// `current_skill = (int)(tempf + 0.1);`: what a 1.06 save's float skill is rounded by.
const SKILL_ROUNDING: f32 = 0.1;

/// The clients' state a level restores each client from as it enters (H2-16.7), and
/// `RestoreClients`' `time_diff`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Arriving {
    clients: Vec<u8>,
    time_diff: f64,
}

impl super::HostState {
    /// `Host_Map_f`: a new game, `Host_RemoveGIPFiles` emptying the hub (H2-16.7) and the
    /// objectives set anew (H2-13.14, H2-16.8).
    pub fn new_game(&mut self) {
        self.hub = Hub::default();
        self.objectives = None;
    }

    /// `Host_Loadgame_f` (H2-16.8): the hub emptied, `info.dat` read (the version, the
    /// comment, 16 parms, the skill, the map, the time, the player count, `deathmatch`,
    /// `coop`, `teamplay`, `randomclass`, `_cl_playerclass` and the two objective masks), the
    /// skill set as `(int)(tempf + 0.1)`, the four play settings set to 0 and then to each
    /// read that is not below 0, the masks read, and the save's `.gip` files put in the hub.
    /// Returns the map, whose kept level [`World::arrive`] restores.
    ///
    /// # Errors
    ///
    /// [`SaveError::Version`] for a version other than 5 and [`SaveError::Unreadable`] for
    /// any other field that does not read, the masks only when `masks` says they must.
    pub fn load_hexen2_game(
        &mut self,
        save: &Hexen2Save,
        masks: ObjectiveMasks,
    ) -> Result<String, SaveError> {
        self.hub = Hub::default();
        let mut scan = Scan::new(&save.info);
        read_version(&mut scan)?;
        let mut fields = vec![scan.scanf(b"%s\n")];
        for _ in 0..NUM_SPAWN_PARMS {
            fields.push(scan.scanf(b"%f\n"));
        }
        let skill = scan.scanf(b"%f\n");
        let map = scan.scanf(b"%s\n");
        fields.push(scan.scanf(b"%f\n"));
        fields.push(scan.scanf(b"%d\n"));
        let settings: Vec<_> = LOADED_SETTINGS
            .iter()
            .map(|name| (*name, scan.scanf(b"%f\n")))
            .collect();
        let info_masks = [scan.scanf(b"%u\n"), scan.scanf(b"%u\n")];
        let (Some(Conversion::Float(skill)), Some(Conversion::Word(map))) =
            (skill.first(), map.first())
        else {
            return Err(SaveError::Unreadable);
        };
        let unread = fields.iter().any(|field| field.len() != 1)
            || settings.iter().any(|(_, field)| field.len() != 1)
            || (masks == ObjectiveMasks::Required && info_masks.iter().any(|m| m.len() != 1));
        if unread {
            return Err(SaveError::Unreadable);
        }
        let skill = float_to_int(skill + SKILL_ROUNDING);
        self.cvars.set("skill", &skill.to_string());
        for name in CLEARED_SETTINGS {
            self.cvars.set(name, "0");
        }
        for (name, field) in &settings {
            if let [Conversion::Float(value)] = field.as_slice()
                && *value >= 0.0
            {
                self.cvars.set(name, &format_f(f64::from(*value)));
            }
        }
        let mut objectives = self.objectives.unwrap_or_default();
        for (mask, read) in objectives.iter_mut().zip(&info_masks) {
            if let [Conversion::Unsigned(value)] = read.as_slice() {
                *mask = *value;
            }
        }
        self.objectives = Some(objectives);
        for (name, text) in &save.files {
            if let Some(level) = name.strip_suffix(GIP) {
                self.hub.levels.insert(level.to_owned(), text.clone());
            }
        }
        Ok(String::from_utf8_lossy(map).into_owned())
    }

    /// The state the hub kept of the level `map`, `<map>.gip`; `None` for none.
    #[must_use]
    pub fn saved_level(&self, map: &str) -> Option<&[u8]> {
        self.hub.levels.get(map).map(Vec::as_slice)
    }

    /// `Cvar_SetValue ("skill", sk)`: the skill a saved level's header sets before its map
    /// spawns (H2-16.4).
    pub fn set_skill(&mut self, skill: f32) {
        self.cvars.set("skill", &format_f(f64::from(skill)));
    }
}

/// What `LoadGamestate` restores for, its `ClientsMode` (H2-16.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreMode {
    /// 0: `changelevel2` going back to a level of the unit.
    Changelevel,
    /// 1: `RestoreClients`' clients.
    Clients,
    /// 2: `load` of a saved game.
    Loadgame,
    /// 3: `restart restore`, the single player game's respawn.
    Restart,
}

impl RestoreMode {
    /// Whether each edict read is marked `stats_restored`, `ClientsMode == 1 || 2 || 3`.
    const fn restores_stats(self) -> bool {
        !matches!(self, Self::Changelevel)
    }
}

/// The time `Host_SavegameComment` writes from `Sys_DateTimeString`, `MM/DD/YYYY HH:MM`, the
/// seconds cut off (H2-16.2); the host reads the clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveStamp(String);

impl SaveStamp {
    /// The stamp of `month` (1 to 12), `day`, `year`, `hour` and `minute`, each two digits but
    /// the year's four.
    #[must_use]
    pub fn new(month: u8, day: u8, year: u16, hour: u8, minute: u8) -> Self {
        Self(format!(
            "{month:02}/{day:02}/{year:04} {hour:02}:{minute:02}"
        ))
    }
}

/// A level's state as `LoadGamestate` reads its header, before the map is spawned (H2-16.4).
#[derive(Clone, Debug, PartialEq)]
pub struct SavedLevel {
    /// The skill, which the host sets before it spawns the map.
    pub skill: f32,
    /// The map to spawn.
    pub map: String,
    /// `sv.time` when the level was left.
    pub time: f32,
    /// What follows the header: the light styles, effects, globals and edicts.
    body: Vec<u8>,
}

impl SavedLevel {
    /// `LoadGamestate`'s header (H2-16.4): `%i\n` the version, then `%s\n` the comment,
    /// `%f\n` the skill, `%s\n` the map and `%f\n` the time.
    ///
    /// # Errors
    ///
    /// [`SaveError::Version`] for a version other than 5, [`SaveError::Unreadable`] for one
    /// that does not read or any other field that does not.
    pub fn read(text: &[u8]) -> Result<Self, SaveError> {
        let mut scan = Scan::new(text);
        read_version(&mut scan)?;
        let comment = scan.scanf(b"%s\n");
        let skill = scan.scanf(b"%f\n");
        let map = scan.scanf(b"%s\n");
        let time = scan.scanf(b"%f\n");
        match (
            comment.as_slice(),
            skill.as_slice(),
            map.as_slice(),
            time.as_slice(),
        ) {
            (
                [Conversion::Word(_)],
                [Conversion::Float(skill)],
                [Conversion::Word(map)],
                [Conversion::Float(time)],
            ) => Ok(Self {
                skill: *skill,
                map: String::from_utf8_lossy(map).into_owned(),
                time: *time,
                body: scan.rest().to_vec(),
            }),
            _ => Err(SaveError::Unreadable),
        }
    }
}

/// `fscanf (f, "%i\n", &version)`: a version that does not read fails the load, one other
/// than 5 is refused.
fn read_version(scan: &mut Scan<'_>) -> Result<(), SaveError> {
    match scan.scanf(b"%i\n").as_slice() {
        [Conversion::Int(SAVEGAME_VERSION)] => Ok(()),
        [Conversion::Int(version)] => Err(SaveError::Version(*version)),
        _ => Err(SaveError::Unreadable),
    }
}

impl World {
    /// Hexen II's `sv.startspot` (H2-16.1): empty for none.
    #[must_use]
    pub fn startspot(&self) -> &str {
        &self.startspot
    }

    /// `SaveGamestate` (H2-16.2): the version; for the level, the comment with its stamp, the
    /// skill, the map, the time, the light styles, the effects, `-1` and the globals; then
    /// `%i` and `ED_Write` of each edict from 1 below `num_edicts` (the level) or of each
    /// active client's (its clients), but one flagged `FL_ARCHIVE_OVERRIDE`.
    ///
    /// # Errors
    ///
    /// [`SaveError::Effects`] for an effect `SV_SaveEffects` cannot write, and
    /// [`SaveError::BadValue`] for a value that names nothing.
    pub fn save_gamestate(
        &mut self,
        progs: &Progs<'_>,
        scope: GamestateScope<'_>,
    ) -> Result<Vec<u8>, SaveError> {
        let mut out = format!("{SAVEGAME_VERSION}\n").into_bytes();
        let end = match scope {
            GamestateScope::Level(stamp) => {
                let mut comment = self.hexen2_comment(progs, stamp);
                comment.push(b'\n');
                out.extend_from_slice(&comment);
                let skill = self.server.builtins.engine().cvars.value("skill");
                for line in [
                    format_f(f64::from(skill.unwrap_or(0.0))),
                    self.map.clone(),
                    format_f(self.time()),
                ] {
                    out.extend_from_slice(line.as_bytes());
                    out.push(b'\n');
                }
                for style in 0..MAX_LIGHTSTYLES {
                    out.extend_from_slice(self.light_style(style).unwrap_or("m").as_bytes());
                    out.push(b'\n');
                }
                let effects = self.server.builtins.engine().effects.save();
                out.extend_from_slice(effects.map_err(SaveError::Effects)?.as_bytes());
                out.extend_from_slice(b"-1\n");
                if self.profile().runs_fte_vm() {
                    let engine = self.server.builtins.engine_mut();
                    let first = ProgramNumber::FIRST;
                    out.extend(engine.globals_text(&mut self.machine, progs, first));
                } else {
                    self.write_globals(progs, &mut out)?;
                }
                self.machine.edicts().num_edicts()
            }
            GamestateScope::Clients => self.maxplayers().get().saturating_add(1),
        };
        // `host_client` steps with each edict written or passed over, but not one flagged.
        let mut client = 0_usize;
        for n in 1..end {
            let flags = float_to_int(self.field(n, "flags").as_f32());
            if flags & FL_ARCHIVE_OVERRIDE != 0 {
                continue;
            }
            let write = match scope {
                GamestateScope::Level(_) => true,
                GamestateScope::Clients => {
                    let active =
                        ClientId::new(client).is_some_and(|id| self.server.clients.is_active(id));
                    client = client.saturating_add(1);
                    active
                }
            };
            if write {
                out.extend_from_slice(format!("{n}\n").as_bytes());
                if self.profile().runs_fte_vm() {
                    out.extend(self.fte_edict_text(progs, EdictNumber::new(n)));
                } else {
                    self.write_edict(progs, n, &mut out)?;
                }
            }
        }
        match scope {
            GamestateScope::Level(_) => {
                out.extend(self.server.saved_lines());
                out.extend(self.call(progs).added_text());
            }
            GamestateScope::Clients => {}
        }
        Ok(out)
    }

    /// What FTE keeps of edict `number`: nothing of a free one (FTEVM-24.13).
    fn fte_edict_text(&mut self, progs: &Progs<'_>, number: EdictNumber) -> Vec<u8> {
        if self.machine.edicts().is_free(number) == Some(true) {
            return b"{\n}\n".to_vec();
        }
        let engine = self.server.builtins.engine_mut();
        engine.entity_text(&mut self.machine, progs, number)
    }

    /// `LoadGamestate` after the host has spawned `state.map` at `state.skill` with the
    /// start spot (H2-16.4): the light styles, the effects, then the globals and edicts; for
    /// `changelevel2` the time, a pause and `serverflags` from the level left; for a saved
    /// game the time; for `restart restore` the time and `serverflags`. The host then runs
    /// [`World::restore_clients`] for `changelevel2` and `restart restore`.
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a part that does not read, or an edict that does not link.
    pub fn restore_level(
        &mut self,
        progs: &Progs<'_>,
        state: &SavedLevel,
        mode: RestoreMode,
    ) -> Result<(), SaveError> {
        let mut scan = Scan::new(&state.body);
        let mut styles = Vec::with_capacity(MAX_LIGHTSTYLES);
        for _ in 0..MAX_LIGHTSTYLES {
            match scan.scanf(b"%s\n").as_slice() {
                [Conversion::Word(style)] => styles.push(style.clone()),
                _ => return Err(SaveError::Unreadable),
            }
        }
        self.server.restore_styles(&styles);
        let effects = Effects::load(&mut scan).map_err(SaveError::Effects)?;
        self.server.builtins.engine_mut().effects = effects;
        let (edicts, lines) = split_saved(scan.rest());
        // The names first, since an entity may have a model that was added late (FTEBI-30.12).
        let mut call = self.call(progs);
        call.restore_lines(lines);
        // The programs too, since an entity may have a function of one.
        call.restore_added(lines)
            .map_err(|error| SaveError::Run(error.to_string()))?;
        self.read_edicts(progs, edicts, mode, None)?;
        let time = f64::from(state.time);
        match mode {
            RestoreMode::Changelevel => {
                self.server.builtins.engine_mut().clock = time;
                self.server.paused = true;
                self.restore_serverflags();
            }
            RestoreMode::Loadgame => self.server.builtins.engine_mut().clock = time,
            RestoreMode::Restart => {
                self.server.builtins.engine_mut().clock = time;
                self.restore_serverflags();
            }
            RestoreMode::Clients => {}
        }
        Ok(())
    }

    /// Hexen II's `Host_Changelevel2_f` before it spawns the next level (H2-16.7):
    /// `old_svtime = sv.time;` and the level kept in the hub as `<map>.gip`,
    /// `SaveGamestate (false)`, its comment stamped `stamp`.
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a level [`World::save_gamestate`] cannot write.
    pub fn save_unit_level(
        &mut self,
        progs: &Progs<'_>,
        stamp: &SaveStamp,
    ) -> Result<(), SaveError> {
        let text = self.save_gamestate(progs, GamestateScope::Level(stamp))?;
        self.hub.left_at = self.time();
        self.hub.levels.insert(self.map.clone(), text);
        Ok(())
    }

    /// `SV_SpawnServer`'s first step as Hexen II leaves this level for another (H2-16.7):
    /// `if (svs.changelevel_issued) SaveGamestate(true);`, the clients kept in the hub as
    /// `clients.gip` when the progs asked for the level change. Nothing in another game.
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a client [`World::save_gamestate`] cannot write.
    pub fn save_leaving_clients(&mut self, progs: &Progs<'_>) -> Result<(), SaveError> {
        match self.game() {
            Game::Hexen2 if self.server.builtins.engine().changelevel_issued => {}
            Game::Hexen2 | Game::Quake | Game::QuakeWorld => return Ok(()),
        }
        let text = self.save_gamestate(progs, GamestateScope::Clients)?;
        self.hub.clients = Some(text);
        Ok(())
    }

    /// This newly spawned level reached by `arrival` (H2-16.7). With `state`, the hub's
    /// `<map>.gip` read before the map spawned, the level is restored as
    /// `LoadGamestate (level, startspot, 0)` or `(mapname, startspot, 3)` restores it
    /// ([`World::restore_level`]), and `time_diff` is `sv.time - old_svtime`, or 0 for
    /// `restart restore`; without, as `RestoreClients (0)` after `SV_SpawnServer`, it is
    /// `sv.time - old_svtime`. Each client is then restored from the hub's `clients.gip` as it
    /// enters ([`World::connect`]); with none kept, `LoadGamestate (NULL, NULL, 1)` opens no
    /// file and no client is.
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a level that does not read.
    pub fn arrive(
        &mut self,
        progs: &Progs<'_>,
        state: Option<&SavedLevel>,
        arrival: Arrival,
    ) -> Result<(), SaveError> {
        let time_diff = match (state, arrival) {
            (Some(state), Arrival::Unit) => {
                self.restore_level(progs, state, RestoreMode::Changelevel)?;
                self.time() - self.hub.left_at
            }
            (Some(state), Arrival::Restore) => {
                self.restore_level(progs, state, RestoreMode::Restart)?;
                0.0
            }
            (Some(state), Arrival::Load) => {
                self.restore_level(progs, state, RestoreMode::Loadgame)?;
                return self.loaded_hexen2_game(progs);
            }
            // `LoadGamestate (mapname, NULL, 2)` with no file: `Host_Error`.
            (None, Arrival::Load) => return Err(SaveError::Unreadable),
            (None, Arrival::Unit | Arrival::Restore) => self.time() - self.hub.left_at,
        };
        self.arriving = self
            .hub
            .clients
            .clone()
            .map(|clients| Arriving { clients, time_diff });
        Ok(())
    }

    /// `Host_Loadgame_f` after `LoadGamestate (mapname, NULL, 2)` (H2-16.8):
    /// `SV_SaveSpawnparms ()`, which keeps `serverflags`; edict 1's `playerclass` as
    /// `_cl_playerclass` and the progs' `cl_playerclass`; the server paused and the game
    /// loaded, so the client enters with no spawn function.
    fn loaded_hexen2_game(&mut self, progs: &Progs<'_>) -> Result<(), SaveError> {
        let kept = self
            .save_spawn_parms(progs)
            .map_err(|error| SaveError::Run(error.to_string()))?;
        self.carried = Some(kept);
        let class = self.field(ClientId::FIRST.edict(), "playerclass");
        self.server
            .builtins
            .engine_mut()
            .cvars
            .set("_cl_playerclass", &format_f(f64::from(class.as_f32())));
        self.set_global("cl_playerclass", class);
        self.server.paused = true;
        self.server.loaded = true;
        self.arriving = None;
        Ok(())
    }

    /// `Host_Savegame_f` (H2-16.8): refused as [`World::save_game`] refuses; else the level
    /// kept in the hub, `SaveGamestate (false)`, the hub's `clients.gip` removed, and the
    /// saved game made of the hub's levels and `info.dat`: the version, the comment with
    /// `stamp`, the first client's 16 parms, the skill `%d`, the map, the time, the player
    /// count `%d`, `deathmatch`, `coop`, `teamplay`, `randomclass` and `_cl_playerclass`, and
    /// the two objective masks `%u`.
    ///
    /// # Errors
    ///
    /// [`SaveError::NotPlaying`], [`SaveError::Multiplayer`] and [`SaveError::DeadPlayer`]
    /// for a game that cannot be saved, and [`SaveError`] for a level that does not write.
    pub fn save_hexen2_game(
        &mut self,
        progs: &Progs<'_>,
        stamp: &SaveStamp,
    ) -> Result<Hexen2Save, SaveError> {
        self.check_savable()?;
        let level = self.save_gamestate(progs, GamestateScope::Level(stamp))?;
        self.hub.levels.insert(self.map.clone(), level);
        self.hub.clients = None;
        let mut info = format!("{SAVEGAME_VERSION}\n").into_bytes();
        info.extend_from_slice(&self.hexen2_comment(progs, stamp));
        info.push(b'\n');
        let parms = self
            .server
            .clients
            .get(ClientId::FIRST)
            .map_or_default(|slot| slot.spawn_parms.floats());
        let cvars = &self.server.builtins.engine().cvars;
        let setting = |name: &str| format_f(f64::from(cvars.value(name).unwrap_or(0.0)));
        let mut lines: Vec<String> = parms
            .iter()
            .map(|parm| format_f(f64::from(*parm)))
            .collect();
        lines.push(float_to_int(cvars.value("skill").unwrap_or(0.0)).to_string());
        lines.push(self.map.clone());
        lines.push(format_f(self.time()));
        lines.push(self.maxplayers().get().to_string());
        lines.extend(LOADED_SETTINGS.iter().map(|name| setting(name)));
        let masks = self.server.builtins.engine().objectives.masks();
        lines.extend(masks.iter().map(u32::to_string));
        for line in lines {
            info.extend_from_slice(line.as_bytes());
            info.push(b'\n');
        }
        let files = self
            .hub
            .levels
            .iter()
            .map(|(map, text)| (format!("{map}{GIP}"), text.clone()))
            .collect();
        Ok(Hexen2Save { info, files })
    }

    /// `RestoreClients` for client `id` as it enters a level it arrived at (H2-16.5,
    /// H2-16.7): its edict read back from the arriving clients' state,
    /// `LoadGamestate(NULL, NULL, 1)`; then, when it is active, its edict's `team`,
    /// `netname` and `playerclass`, its parms, `time`, `self` and `PARM0` the `time_diff`, and
    /// `ClientReEnter`; then the clients written again to the hub, `SaveGamestate (true)`.
    /// Nothing when the level was not arrived at.
    pub(crate) fn restore_client(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<(), SaveError> {
        let Some(arriving) = self.arriving.clone() else {
            return Ok(());
        };
        let mut scan = Scan::new(&arriving.clients);
        read_version(&mut scan)?;
        self.read_edicts(progs, scan.rest(), RestoreMode::Clients, Some(id.edict()))?;
        let slot = self
            .server
            .clients
            .get(id)
            .filter(|slot| slot.is_active())
            .map(|slot| (slot.name.clone(), slot.colors, slot.spawn_parms.clone()));
        if let Some((name, colors, parms)) = slot {
            let name = self.make_string(name);
            let mut call = self.call(progs);
            call.hexen2_reenter(id, name, colors, &parms, arriving.time_diff)
                .map_err(|error| SaveError::Run(error.to_string()))?;
        }
        let text = self.save_gamestate(progs, GamestateScope::Clients)?;
        self.hub.clients = Some(text);
        Ok(())
    }

    /// `*sv_globals.serverflags = svs.serverflags;`, the flags the level left kept.
    fn restore_serverflags(&mut self) {
        let flags = self
            .carried
            .as_ref()
            .map_or(Slot::from_f32(0.0), |carried| carried.serverflags);
        self.set_global("serverflags", flags);
    }

    /// `Host_SavegameComment` (H2-16.2): the level's name, at most 20 bytes, its line ends
    /// made spaces, `stamp` from 21, in 39 characters, every space an `_`.
    fn hexen2_comment(&mut self, progs: &Progs<'_>, stamp: &SaveStamp) -> Vec<u8> {
        let name = self.call(progs).hexen2_level_name();
        let mut text = vec![b' '; COMMENT_LENGTH];
        for (at, byte) in text.iter_mut().zip(name.iter().take(COMMENT_NAME)) {
            *at = if *byte == b'\n' || *byte == b'\r' {
                b' '
            } else {
                *byte
            };
        }
        let time = text.iter_mut().skip(COMMENT_TIME_AT);
        for (at, byte) in time.zip(stamp.0.bytes()) {
            *at = byte;
        }
        text.into_iter()
            .map(|b| if b == b' ' { b'_' } else { b })
            .collect()
    }

    /// `LoadGamestate`'s edicts (H2-16.4): while text is left, `%i\n` a number and its block,
    /// up to `}`; an empty block ends the file. `-1` is the globals, after which `startspot`
    /// is put back; another number's edict is marked used, cleared but for the world, read,
    /// marked `stats_restored` for `mode`, and when it is not free linked, `num_edicts` grown
    /// past it, and its `modelindex` found again from its `model`.
    fn read_edicts(
        &mut self,
        progs: &Progs<'_>,
        text: &[u8],
        mode: RestoreMode,
        only: Option<usize>,
    ) -> Result<(), SaveError> {
        let mut rest = text;
        let mut entnum = None;
        while !rest.is_empty() {
            let mut scan = Scan::new(rest);
            let read = scan.scanf(b"%i\n");
            if let [Conversion::Int(number)] = read.as_slice() {
                entnum = Some(*number);
            }
            let (block, after) = if self.profile().runs_fte_vm() {
                split_block(scan.rest())
            } else {
                next_block(scan.rest())?
            };
            rest = after;
            let mut parser = Parser::new(block, ParseRules::of(self.game()));
            match parser.next_token() {
                Token::End => break,
                Token::Word(word) if word == b"{" => {}
                Token::Word(_) if read.len() != 1 => return Err(SaveError::Unreadable),
                Token::Word(_) => return Err(SaveError::NoBrace),
            }
            if read.len() != 1 {
                return Err(SaveError::Unreadable);
            }
            match entnum {
                Some(-1) => {
                    if self.profile().runs_fte_vm() {
                        let engine = self.server.builtins.engine_mut();
                        let first = ProgramNumber::FIRST;
                        let text = parser.rest();
                        let read = engine.read_globals(&mut self.machine, progs, first, text);
                        read.ok_or(SaveError::Parse(SpawnError::EofInEntity))?;
                    } else {
                        self.parse_globals(progs, &mut parser)?;
                    }
                    let startspot = self.make_string(self.startspot.clone().into_bytes());
                    self.set_global("startspot", Slot::from_i32(startspot));
                }
                // H2-16.7: a client entering reads its own edict alone.
                Some(number)
                    if only.is_some_and(|only| usize::try_from(number).ok() != Some(only)) => {}
                Some(number) => self.read_edict(progs, &mut parser, number, mode)?,
                None => return Err(SaveError::Unreadable),
            }
        }
        Ok(())
    }

    /// One edict of [`World::read_edicts`].
    fn read_edict(
        &mut self,
        progs: &Progs<'_>,
        parser: &mut Parser<'_>,
        number: i32,
        mode: RestoreMode,
    ) -> Result<(), SaveError> {
        let n = usize::try_from(number)
            .ok()
            .filter(|&n| self.machine.edicts().is_free(EdictNumber::new(n)).is_some())
            .ok_or(SaveError::BadNumber(number))?;
        let edict = EdictNumber::new(n);
        // "ED_ParseEdict() will always memset ent->v to 0", but the world's: `if (ent !=
        // sv.edicts)`.
        if n != 0 {
            self.machine.edicts_mut().clear_edict(edict);
        }
        let init = if self.profile().runs_fte_vm() {
            let engine = self.server.builtins.engine_mut();
            let read = engine.read_entity(&mut self.machine, progs, edict, parser.rest());
            read.ok_or(SaveError::Parse(SpawnError::EofInEntity))?;
            self.machine.edicts().is_free(edict) == Some(false)
        } else {
            let mut spawner =
                Spawner::new(self, progs, ServerState::Loading, SpawnWatch::Unwatched);
            parser
                .parse_saved_edict(&mut spawner, edict)
                .map_err(SaveError::Parse)?
        };
        if !init {
            self.machine.edicts_mut().mark_free(edict);
        }
        if mode.restores_stats() {
            self.set_system_field(n, "stats_restored", Slot::from_f32(1.0));
        }
        if !init {
            return Ok(());
        }
        let edicts = self.machine.edicts_mut();
        if n >= edicts.num_edicts() {
            edicts.set_num_edicts(n.saturating_add(1));
        }
        let modelindex = self.field(n, "modelindex").as_f32();
        let model = self.field(n, "model");
        let model = (modelindex != 0.0 && model.as_i32() != 0)
            .then(|| self.string_value(progs, model))
            .flatten();
        let mut call = self.call(progs);
        call.link(n)
            .map_err(|error| SaveError::Link(error.to_string()))?;
        if let Some(model) = model {
            let index = call
                .model_index(&model)
                .map_err(|error| SaveError::Link(error.to_string()))?;
            call.set_float(n, "modelindex", int_to_float(index));
        }
        Ok(())
    }
}

impl ServerCall<'_, '_, '_> {
    /// `RestoreClients`' call for client `id` (H2-16.5): `team` from `colors`, `netname` the
    /// string `name`, `playerclass` the slot's, `parm1` to `parm16`, `time`, `self`, `PARM0`
    /// `time_diff` as a float, then `ClientReEnter`.
    fn hexen2_reenter(
        &mut self,
        id: ClientId,
        name: i32,
        colors: i32,
        parms: &ClientParms,
        time_diff: f64,
    ) -> Result<(), RunError> {
        let ent = id.edict();
        self.name_client_edict(id, name, colors);
        self.give_parms(parms);
        self.set_time(self.clock());
        let value = self.value_of(ent);
        self.set_global("self", Slot::from_i32(value));
        let parm0 = i32::from(PROGS_OFS_PARM0);
        if self
            .vm
            .machine()
            .set_global(parm0, Slot::from_f32(double_to_float(time_diff)))
            .is_err()
        {
            // PARM0 is always a global.
        }
        let function = self.global("ClientReEnter").as_i32();
        self.run(function)
    }
}
