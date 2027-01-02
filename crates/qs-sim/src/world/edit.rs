// SPDX-License-Identifier: GPL-3.0-or-later

//! What the bridge's editing commands change (BRIDGE-4.9, BRIDGE-4.4): one field written with
//! a typed value, an entity spawned or edited as the map spawns them (EDICT-8), freed, or the
//! player moved.

use qc_edict::EdictNumber;
use qc_progs::Progs;
use qc_types::{Etype, Slot, ValueType};
use qc_vm::ServerState;
use qs_units::{Axis, Vec3};

use super::spawner::Spawning;
use super::{CLIENT_EDICT, SpawnWatch, Spawner, World};
use crate::clients::ClientId;
use crate::collision::{MoveKind, test_entity_position};
use crate::spawn::{EdictPlace, LoadError, SpawnHost, apply_key};
use crate::world::QcValue;

use crate::POINT;

/// Why an edit was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The edict is not in use (BRIDGE-4.5).
    NoSuchEdict(usize),
    /// The progs has no field of that name.
    NoSuchField(String),
    /// A value of another type than the field's, or naming nothing (BRIDGE-4.4).
    BadValue(String),
    /// The world or the player, which are never freed.
    Kept(usize),
    /// Spawning failed: no classname, or one naming no function, or its function failed.
    Spawn(String),
    /// A spawn in play precached a model or sound the map had not (BRIDGE-4.12): the client
    /// has the map's lists, so a new name waits for the map to load again.
    NotPrecached(String),
    /// The player's box is in something solid at the point asked for and at every height
    /// tried around it (BRIDGE-4.19).
    NoRoom,
}

/// How far up or down of the point asked for, in whole units, [`World::place_player`] looks
/// for room for the player (BRIDGE-4.19).
const ROOM_SEARCH: u8 = 64;

/// How many brush models with no model drawn a sight line goes on through before it stops at
/// the next (AGPLAY-2.11): a wall seen through is rare, a row of them rarer.
const SIGHT_THROUGH: u8 = 8;

impl core::fmt::Display for EditError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoSuchEdict(n) => write!(f, "edict {n} is not in use"),
            Self::NoSuchField(name) => write!(f, "no field {name}"),
            Self::BadValue(why) => f.write_str(why),
            Self::Kept(n) => write!(f, "edict {n} is never freed"),
            Self::Spawn(why) => write!(f, "spawning: {why}"),
            Self::NotPrecached(name) => write!(
                f,
                "spawning: {name} is not precached by the map; reload the map to load it"
            ),
            Self::NoRoom => write!(
                f,
                "no room for the player there, or within {ROOM_SEARCH} units above or below"
            ),
        }
    }
}

impl core::error::Error for EditError {}

impl World {
    /// Writes field `name` of edict `n` with `value`, which must be of the field's type
    /// (BRIDGE-4.4).
    ///
    /// # Errors
    ///
    /// [`EditError`] for an edict not in use, a field the progs does not have, or a value of
    /// another type or naming nothing.
    pub fn set_field_value(
        &mut self,
        progs: &Progs<'_>,
        n: usize,
        name: &str,
        value: &QcValue,
    ) -> Result<(), EditError> {
        let first = self.check_field_value(progs, n, name, value)?;
        let slots = self.slots_of(progs, value)?;
        for (i, slot) in slots.into_iter().enumerate() {
            self.set_field(n, first.saturating_add(i), slot);
        }
        self.relink(progs, n)
    }

    /// `SV_LinkEdict (ent, false)` after an edit, so the world's collision sees the edict
    /// where its fields now put it: its origin, its size, its `solid` (WORLD-3). The world
    /// itself is never linked.
    fn relink(&mut self, progs: &Progs<'_>, n: usize) -> Result<(), EditError> {
        if n == 0 {
            return Ok(());
        }
        self.call(progs)
            .link(n)
            .map_err(|e| EditError::Spawn(e.to_string()))
    }

    /// Whether [`World::set_field_value`] would write field `name` of edict `n` with `value`,
    /// writing nothing, for an edit held until the game resumes (BRIDGE-4.4); the field's
    /// first slot.
    ///
    /// # Errors
    ///
    /// The [`EditError`] the write would fail with.
    pub fn check_field_value(
        &self,
        progs: &Progs<'_>,
        n: usize,
        name: &str,
        value: &QcValue,
    ) -> Result<usize, EditError> {
        if !self.in_use(n) {
            return Err(EditError::NoSuchEdict(n));
        }
        let def = progs
            .ed_find_field(name.as_bytes())
            .ok_or_else(|| EditError::NoSuchField(name.to_owned()))?;
        if !value.matches_type(def.def_type().into()) {
            return Err(EditError::BadValue(format!("{name} is not of that type")));
        }
        // A string is made only when written; every other value resolves here.
        if !matches!(value, QcValue::String(_)) {
            self.resolve(progs, value)?;
        }
        Ok(usize::try_from(def.ofs).unwrap_or(usize::MAX))
    }

    /// The slots `value` is stored in, a string made for a string.
    fn slots_of(&mut self, progs: &Progs<'_>, value: &QcValue) -> Result<Vec<Slot>, EditError> {
        match value {
            QcValue::String(text) => Ok(vec![Slot::from_i32(self.make_entity_text(text.clone()))]),
            other => self.resolve(progs, other),
        }
    }

    /// The slots a value other than a string is stored in.
    fn resolve(&self, progs: &Progs<'_>, value: &QcValue) -> Result<Vec<Slot>, EditError> {
        let bad = |what: &str| EditError::BadValue(format!("no {what} of that name or number"));
        Ok(match value {
            QcValue::Float(f) => vec![Slot::from_f32(*f)],
            QcValue::Vector(v) => v.map(Slot::from_f32).to_vec(),
            QcValue::Number(number) => number.slots(),
            QcValue::Void | QcValue::String(_) => Vec::new(),
            QcValue::Entity(n) => {
                let number = i32::try_from(*n).map_err(|_| bad("edict"))?;
                let entity = self
                    .machine
                    .edicts()
                    .edict_num(number)
                    .map_err(|_| bad("edict"))?;
                vec![Slot::from_i32(entity.bits())]
            }
            QcValue::Field(name) => {
                let def = progs
                    .ed_find_field(name.as_bytes())
                    .ok_or_else(|| bad("field"))?;
                vec![Slot::from_i32(
                    i32::try_from(def.ofs).map_err(|_| bad("field"))?,
                )]
            }
            QcValue::Function(name) => {
                let target = progs
                    .ed_find_function(name.as_bytes())
                    .ok_or_else(|| bad("function"))?;
                let index = progs
                    .functions()
                    .iter()
                    .position(|f| f == target)
                    .and_then(|i| i32::try_from(i).ok())
                    .ok_or_else(|| bad("function"))?;
                vec![Slot::from_i32(index)]
            }
        })
    }

    /// Spawns an entity of the key-values `pairs` as a map entity is spawned (EDICT-8): an
    /// edict allocated, the pairs applied, then the function its `classname` names run with
    /// `self` the edict, as at the map's load, so its precaches work (BRIDGE-4.12); returns its
    /// number.
    ///
    /// # Errors
    ///
    /// [`EditError::Spawn`] for no free edict, a pair that does not parse, no `classname` or
    /// one naming no function, or a spawn function that fails; [`EditError::NotPrecached`]
    /// when the function precached a name the map had not. Each frees the edict and leaves
    /// the precache lists and the messages to the clients as they were.
    pub fn spawn_entity(
        &mut self,
        progs: &Progs<'_>,
        pairs: &[(String, String)],
    ) -> Result<usize, EditError> {
        let engine = self.server.builtins.engine();
        let lists = (engine.model_precache.len(), engine.sound_precache.len());
        let sent = (engine.buffers, self.server.messages.clone());
        let mut spawner = Spawner::new(self, progs, ServerState::Loading, SpawnWatch::Unwatched);
        let n = spawner
            .allocate(EdictPlace::Allocated)
            .map_err(|e| EditError::Spawn(e.to_string()))?;
        let spawned = spawner.spawn_pairs(n, pairs);
        let engine = self.server.builtins.engine_mut();
        let added = engine
            .model_precache
            .get(lists.0)
            .or_else(|| engine.sound_precache.get(lists.1))
            .cloned();
        engine.model_precache.truncate(lists.0);
        engine.sound_precache.truncate(lists.1);
        let result = match (spawned, added) {
            (Err(error), _) => Err(error),
            (Ok(()), Some(name)) => Err(EditError::NotPrecached(name)),
            (Ok(()), None) => return Ok(n.index()),
        };
        Spawner::new(self, progs, ServerState::Active, SpawnWatch::Unwatched).free(n);
        // What the function told the clients speaks of an entity, or of a model, that is not there.
        (
            self.server.builtins.engine_mut().buffers,
            self.server.messages,
        ) = sent;
        result
    }

    /// Applies the key-values `pairs` to edict `n` as its spawn would parse them (EDICT-8).
    ///
    /// # Errors
    ///
    /// [`EditError`] for an edict not in use or a pair that does not parse.
    pub fn edit_entity(
        &mut self,
        progs: &Progs<'_>,
        n: usize,
        pairs: &[(String, String)],
    ) -> Result<(), EditError> {
        if !self.in_use(n) {
            return Err(EditError::NoSuchEdict(n));
        }
        let mut spawner = Spawner::new(self, progs, ServerState::Active, SpawnWatch::Unwatched);
        spawner
            .apply_pairs(EdictNumber::new(n), pairs)
            .map_err(|e| EditError::BadValue(e.to_string()))?;
        self.relink(progs, n)
    }

    /// Frees edict `n`, `ED_Free`, which unlinks it; the world and the player are kept.
    ///
    /// # Errors
    ///
    /// [`EditError`] for an edict not in use, the world or the player.
    pub fn remove_entity(&mut self, progs: &Progs<'_>, n: usize) -> Result<(), EditError> {
        if !self.in_use(n) {
            return Err(EditError::NoSuchEdict(n));
        }
        if n == 0 || n == CLIENT_EDICT {
            return Err(EditError::Kept(n));
        }
        Spawner::new(self, progs, ServerState::Active, SpawnWatch::Unwatched)
            .free(EdictNumber::new(n));
        Ok(())
    }

    /// Moves the player to `origin`, facing `angles`, as a teleporter does: `setorigin`, the
    /// angles with `fixangle` so the client takes them, and no velocity.
    ///
    /// # Errors
    ///
    /// [`EditError::NoSuchEdict`] before the player has entered the game, or what linking
    /// it fails with.
    pub fn move_player(
        &mut self,
        progs: &Progs<'_>,
        origin: Vec3,
        angles: [f32; 3],
    ) -> Result<(), EditError> {
        if !self.is_spawned(ClientId::FIRST) || !self.in_use(CLIENT_EDICT) {
            return Err(EditError::NoSuchEdict(CLIENT_EDICT));
        }
        let mut call = self.call(progs);
        call.set_vector(CLIENT_EDICT, "origin", origin);
        call.set_angles(CLIENT_EDICT, "angles", angles);
        call.set_vector(CLIENT_EDICT, "velocity", Vec3::ZERO);
        call.set_float(CLIENT_EDICT, "fixangle", 1.0);
        call.link(CLIENT_EDICT)
            .map_err(|e| EditError::Spawn(e.to_string()))
    }

    /// Moves the player as [`World::move_player`] does to the place nearest `origin` where
    /// its box is in nothing solid, the world's or an entity's, as `SV_TestEntityPosition`
    /// finds it (WORLD-7.6): `origin` itself, else a unit at a time up to `ROOM_SEARCH`
    /// above and then below it, the nearer first and above before below. The place it was
    /// moved to. Implements BRIDGE-4.19.
    ///
    /// # Errors
    ///
    /// [`EditError::NoSuchEdict`] before the player has entered the game;
    /// [`EditError::NoRoom`] when no place tried is free, the player left where it was; or
    /// what the trace or linking it fails with.
    pub fn place_player(
        &mut self,
        progs: &Progs<'_>,
        origin: Vec3,
        angles: [f32; 3],
    ) -> Result<Vec3, EditError> {
        if !self.is_spawned(ClientId::FIRST) || !self.in_use(CLIENT_EDICT) {
            return Err(EditError::NoSuchEdict(CLIENT_EDICT));
        }
        let mut call = self.call(progs);
        let was = call.vector(CLIENT_EDICT, "origin");
        let mut found = Ok(None);
        for lift in (0..=ROOM_SEARCH).flat_map(|step| [f32::from(step), -f32::from(step)]) {
            let mut at = origin;
            at[Axis::Z] += lift;
            call.set_vector(CLIENT_EDICT, "origin", at);
            match test_entity_position(&call, CLIENT_EDICT) {
                Ok(true) => {}
                Ok(false) => {
                    found = Ok(Some(at));
                    break;
                }
                Err(error) => {
                    found = Err(EditError::Spawn(error.to_string()));
                    break;
                }
            }
        }
        // Whatever the search met, the player is where it was until it is moved.
        call.set_vector(CLIENT_EDICT, "origin", was);
        let at = found?.ok_or(EditError::NoRoom)?;
        self.move_player(progs, at, angles)?;
        Ok(at)
    }

    /// `traceline (start, end, FALSE, player)`: the line from `start` to `end` through the
    /// world and its entities, the player passed through (WORLD-8.4).
    ///
    /// # Errors
    ///
    /// `WorldError::Frame` when the trace stops the engine (`Sys_Error`).
    pub fn trace_line(
        &mut self,
        progs: &Progs<'_>,
        start: Vec3,
        end: Vec3,
    ) -> Result<LineHit, super::WorldError> {
        self.trace_line_past(progs, start, end, CLIENT_EDICT)
    }

    /// `traceline (start, end, FALSE, pass)`: as [`World::trace_line`], edict `pass` passed
    /// through, as a bot looks out from inside its own box (BOT-1.6).
    ///
    /// # Errors
    ///
    /// `WorldError::Frame` when the trace stops the engine (`Sys_Error`).
    pub fn trace_line_past(
        &mut self,
        progs: &Progs<'_>,
        start: Vec3,
        end: Vec3,
        pass: usize,
    ) -> Result<LineHit, super::WorldError> {
        self.line(progs, (start, end), MoveKind::Normal, pass)
    }

    /// `traceline (start, end, TRUE, player)`: the line from `start` to `end` through the
    /// world and its brush models alone (`MOVE_NOMONSTERS`, WORLD-8.4), the player passed
    /// through: what an eye at `start` sees, past monsters and items (AGPLAY-5.14). A brush
    /// model with no model drawn, as Hipnotic's `func_togglewall`, is seen through: the line
    /// goes on past it, up to `SIGHT_THROUGH` of them (AGPLAY-2.11).
    ///
    /// # Errors
    ///
    /// `WorldError::Frame` when the trace stops the engine (`Sys_Error`).
    pub fn sight_line(
        &mut self,
        progs: &Progs<'_>,
        start: Vec3,
        end: Vec3,
    ) -> Result<LineHit, super::WorldError> {
        let mut from = start;
        let mut pass = CLIENT_EDICT;
        let mut hit = LineHit::default();
        for _ in 0..=SIGHT_THROUGH {
            hit = self.line(progs, (from, end), MoveKind::NoMonsters, pass)?;
            let call = self.call(progs);
            match (hit.edict.map(EdictNumber::index), hit.point) {
                (Some(n), Some(point)) if !call.has_model(n) => {
                    from = point;
                    pass = n;
                }
                _ => break,
            }
        }
        Ok(hit)
    }

    /// The line from `start` to `end` as a `kind` move traces it, edict `pass` passed through.
    /// Hexen II's `traceline` does not trace it with the hull `pass` names (H2-14.1).
    fn line(
        &mut self,
        progs: &Progs<'_>,
        (start, end): (Vec3, Vec3),
        kind: MoveKind,
        pass: usize,
    ) -> Result<LineHit, super::WorldError> {
        let mut call = self.call(progs);
        let trace = call
            .hull_cleared(pass, |call| {
                call.trace((start, POINT, POINT, end), kind, pass)
            })
            .map_err(super::WorldError::Frame)?;
        Ok(LineHit {
            edict: trace.ent.filter(|&n| n != 0).map(EdictNumber::new),
            point: (trace.fraction < 1.0).then_some(trace.endpos),
        })
    }
}

impl Spawner<'_, '_> {
    /// Applies `pairs` to edict `n`, as the engine reads them at a level's load.
    fn apply_pairs(&mut self, n: EdictNumber, pairs: &[(String, String)]) -> Result<(), LoadError> {
        // An entity of no pairs is a free one to FTE, and an edit frees nothing.
        if pairs.is_empty() {
            return Ok(());
        }
        if self.world.profile().runs_fte_vm() {
            let text = pairs_text(pairs);
            let _length = self
                .read_entity(n, text.as_bytes())
                .map_err(LoadError::Run)?;
            return Ok(());
        }
        for (key, value) in pairs {
            apply_key(self, n, key.as_bytes(), value.as_bytes()).map_err(LoadError::Spawn)?;
        }
        Ok(())
    }

    /// Has the entity of `pairs`, which edict `n` holds, enter the level as FTE's do (FTEBI-49.7).
    fn enter_pairs(&mut self, n: EdictNumber, pairs: &[(String, String)]) -> Result<(), EditError> {
        let inhibit = self
            .world
            .fte_inhibit(self.progs)
            .map_err(|e| EditError::Spawn(e.to_string()))?;
        let text = format!("{{\n{}", pairs_text(pairs));
        let spawning = self
            .enter_level(n, text.as_bytes(), inhibit)
            .map_err(|e| EditError::Spawn(e.to_string()))?;
        match spawning {
            Spawning::Known => Ok(()),
            Spawning::Unknown => Err(no_spawn_function(classname_of(pairs))),
        }
    }

    /// Applies `pairs` to edict `n` and runs the function its `classname` names (EDICT-8.6).
    fn spawn_pairs(&mut self, n: EdictNumber, pairs: &[(String, String)]) -> Result<(), EditError> {
        self.apply_pairs(n, pairs)
            .map_err(|e| EditError::Spawn(e.to_string()))?;
        if self.world.profile().runs_fte_vm() {
            return self.enter_pairs(n, pairs);
        }
        let classname = classname_of(pairs);
        let function = self
            .find_function(classname.as_bytes())
            .ok_or_else(|| no_spawn_function(classname))?;
        self.spawn(n, function)
            .map_err(|e| EditError::Spawn(e.to_string()))
    }
}

/// The class that `pairs` name, empty for none.
fn classname_of(pairs: &[(String, String)]) -> &str {
    pairs
        .iter()
        .find(|(key, _)| key == "classname")
        .map_or_default(|(_, value)| value.as_str())
}

fn no_spawn_function(classname: &str) -> EditError {
    EditError::Spawn(format!("no spawn function {classname:?}"))
}

/// `text`, which a map has between quotes, as it stands there. A map's text has its escapes as they
/// are written. Only a `"` that would end it, and a last `\` that would keep it from ending, get a
/// `\` of their own.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => {
                out.push('\\');
                out.push(letters.next().unwrap_or('\\'));
            }
            letter => out.push(letter),
        }
    }
    out
}

/// `pairs` as the lines of an entity in a map, up to its `}`.
fn pairs_text(pairs: &[(String, String)]) -> String {
    let lines = pairs
        .iter()
        .map(|(key, value)| format!("\"{}\" \"{}\"\n", quoted(key), quoted(value)));
    lines.chain(["}".to_owned()]).collect()
}

/// What a line traced through the world hits, for the bridge's `pick` (BRIDGE-4.9).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineHit {
    /// The edict hit, `None` for the world or nothing.
    pub edict: Option<EdictNumber>,
    /// Where the line stopped, `None` when it met nothing.
    pub point: Option<Vec3>,
}

impl QcValue {
    /// Whether this value is of the type `kind` holds.
    pub(crate) fn matches_type(&self, kind: ValueType) -> bool {
        let etype = match (kind, self) {
            (ValueType::Id(etype), _) => etype,
            (ValueType::Number(kind), QcValue::Number(number)) => return number.kind() == kind,
            (ValueType::Number(_) | ValueType::Other(_), _) => return false,
        };
        matches!(
            (etype, self),
            (Etype::Float, QcValue::Float(_))
                | (Etype::Vector, QcValue::Vector(_))
                | (Etype::String, QcValue::String(_))
                | (Etype::Entity, QcValue::Entity(_))
                | (Etype::Field, QcValue::Field(_))
                | (Etype::Function, QcValue::Function(_))
                | (Etype::Void | Etype::Pointer, QcValue::Void)
        )
    }
}

#[cfg(test)]
mod tests;
