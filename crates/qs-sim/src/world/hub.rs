// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_SavegameComment, SaveGamestate, RestoreClients, LoadGamestate

//! Hexen II's level states (H2-16): `SaveGamestate` writes a level, or its clients, as text
//! when the game leaves a level of a unit, and `LoadGamestate` puts it back when the game
//! returns; `RestoreClients` brings the players from the level they left.

use qc_builtins::hexen2_effects::Effects;
use qc_edict::EdictNumber;
use qc_progs::Progs;
use qc_types::{PROGS_OFS_PARM0, Slot};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{RunError, ServerState};
use qs_bytes::stdio::{Conversion, Scan, format_f};

use super::save::{MAX_LIGHTSTYLES, SAVEGAME_VERSION, SaveError, next_block};
use super::{SpawnWatch, Spawner, World};
use crate::builtins::SimCall;
use crate::clients::{ClientId, NUM_SPAWN_PARMS};
use crate::spawn::{ParseRules, Parser, Token};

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
pub enum GamestateScope {
    /// The level, `<map>.gip`: its header, light styles, effects, globals and edicts.
    Level,
    /// Its clients, `clients.gip`: the active clients' edicts alone.
    Clients,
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
pub struct LevelState {
    /// The skill, which the host sets before it spawns the map.
    pub skill: f32,
    /// The map to spawn.
    pub map: String,
    /// `sv.time` when the level was left.
    pub time: f32,
    /// What follows the header: the light styles, effects, globals and edicts.
    body: Vec<u8>,
}

impl LevelState {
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

    /// `SaveGamestate` (H2-16.2): the version; for the level, the comment with `stamp`, the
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
        scope: GamestateScope,
        stamp: &SaveStamp,
    ) -> Result<Vec<u8>, SaveError> {
        let mut out = format!("{SAVEGAME_VERSION}\n").into_bytes();
        let end = match scope {
            GamestateScope::Level => {
                let mut comment = self.hexen2_comment(progs, stamp);
                comment.push(b'\n');
                out.extend_from_slice(&comment);
                let skill = self.builtins.mock.engine().cvars.value("skill");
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
                let effects = self.builtins.mock.engine().effects.save();
                out.extend_from_slice(effects.map_err(SaveError::Effects)?.as_bytes());
                out.extend_from_slice(b"-1\n");
                self.write_globals(progs, &mut out)?;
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
                GamestateScope::Level => true,
                GamestateScope::Clients => {
                    let active = ClientId::new(client)
                        .is_some_and(|id| self.builtins.messages.clients.is_active(id));
                    client = client.saturating_add(1);
                    active
                }
            };
            if write {
                out.extend_from_slice(format!("{n}\n").as_bytes());
                self.write_edict(progs, n, &mut out)?;
            }
        }
        Ok(out)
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
        state: &LevelState,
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
        let engine = self.builtins.mock.engine_mut();
        for (slot, style) in engine.lightstyles.iter_mut().zip(&styles) {
            *slot = Some(String::from_utf8_lossy(style).into_owned());
        }
        engine.effects = Effects::load(&mut scan).map_err(SaveError::Effects)?;
        self.read_edicts(progs, scan.rest(), mode)?;
        let time = f64::from(state.time);
        match mode {
            RestoreMode::Changelevel => {
                self.builtins.mock.engine_mut().clock = time;
                self.builtins.paused = true;
                self.restore_serverflags();
            }
            RestoreMode::Loadgame => self.builtins.mock.engine_mut().clock = time,
            RestoreMode::Restart => {
                self.builtins.mock.engine_mut().clock = time;
                self.restore_serverflags();
            }
            RestoreMode::Clients => {}
        }
        Ok(())
    }

    /// `RestoreClients` (H2-16.5): the clients file read back, `LoadGamestate(NULL, NULL, 1)`;
    /// then for each active client its edict's `team`, `netname` and `playerclass`, its parms,
    /// `time`, `self` and `PARM0` the time since the level was left, `time_diff`, and
    /// `ClientReEnter`; then the clients written again, which is returned.
    ///
    /// # Errors
    ///
    /// [`SaveError`] for a file that does not read, and [`SaveError::Run`] for a
    /// `ClientReEnter` that fails.
    pub fn restore_clients(
        &mut self,
        progs: &Progs<'_>,
        clients: &[u8],
        time_diff: f64,
        stamp: &SaveStamp,
    ) -> Result<Vec<u8>, SaveError> {
        let mut scan = Scan::new(clients);
        read_version(&mut scan)?;
        self.read_edicts(progs, scan.rest(), RestoreMode::Clients)?;
        let active: Vec<_> = self
            .builtins
            .messages
            .clients
            .iter()
            .filter(|(_, slot)| slot.is_active())
            .map(|(id, slot)| (id, slot.name.clone(), slot.colors, slot.spawn_parms))
            .collect();
        for (id, name, colors, parms) in active {
            let name = self.make_string(name);
            let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
            call.hexen2_reenter(id, name, colors, parms, time_diff)
                .map_err(|error| SaveError::Run(error.to_string()))?;
        }
        self.save_gamestate(progs, GamestateScope::Clients, stamp)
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
        let name = SimCall::frame(&mut self.machine, progs, &mut self.builtins).hexen2_level_name();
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
    ) -> Result<(), SaveError> {
        let mut rest = text;
        let mut entnum = None;
        while !rest.is_empty() {
            let mut scan = Scan::new(rest);
            let read = scan.scanf(b"%i\n");
            if let [Conversion::Int(number)] = read.as_slice() {
                entnum = Some(*number);
            }
            let (block, after) = next_block(scan.rest())?;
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
                    self.parse_globals(progs, &mut parser)?;
                    let startspot = self.make_string(self.startspot.clone().into_bytes());
                    self.set_global("startspot", Slot::from_i32(startspot));
                }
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
        let mut spawner = Spawner {
            world: self,
            progs,
            state: ServerState::Loading,
            watch: SpawnWatch::Unwatched,
        };
        let init = parser
            .parse_saved_edict(&mut spawner, edict)
            .map_err(SaveError::Parse)?;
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
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        call.link(n, false)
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

impl SimCall<'_, '_, '_> {
    /// `RestoreClients`' call for client `id` (H2-16.5): `team` from `colors`, `netname` the
    /// string `name`, `playerclass` the slot's, `parm1` to `parm16`, `time`, `self`, `PARM0`
    /// `time_diff` as a float, then `ClientReEnter`.
    fn hexen2_reenter(
        &mut self,
        id: ClientId,
        name: i32,
        colors: i32,
        parms: [Slot; NUM_SPAWN_PARMS],
        time_diff: f64,
    ) -> Result<(), RunError> {
        let ent = id.edict();
        self.name_client_edict(id, name, colors);
        for (n, parm) in (1..=NUM_SPAWN_PARMS).zip(parms) {
            self.set_global(&format!("parm{n}"), parm);
        }
        self.set_time(self.clock());
        let value = self.value_of(ent);
        self.set_global("self", Slot::from_i32(value));
        let parm0 = i32::from(PROGS_OFS_PARM0);
        if self
            .context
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
