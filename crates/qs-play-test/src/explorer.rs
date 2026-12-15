// SPDX-License-Identifier: GPL-3.0-or-later

//! The script: plays the running level by discovery (L-203). Each move it reads `game.state`,
//! then fights a monster it was sent, or takes an item, tries a door or a button, steps onto a
//! teleport, or walks to the nearest place in sight it has not been to, in that order, until a
//! level loads or ends. The frontier of places seen and not visited is how a person explores a
//! level they do not know (Yamauchi 1997, frontier-based exploration).

use serde_json::{Value, json};

use qs_engine::Wading;
use qs_workbench::CONSOLE;

use crate::{Play, PlayError};

const STATE: &str = "game.state";
const GO_TO: &str = "game.go_to";
const ACT: &str = "game.act";
const CHECKPOINT: &str = "game.checkpoint";
const RESTORE: &str = "game.restore";
/// The name of the copies of the game the script goes back to, numbered.
const SAVE: &str = "play-test";
/// How many saves are kept: when the newest is in a trap, the one before is loaded.
const MOST_SAVES: usize = 3;
/// The fewest moves between two saves, and the least health a save is made with: a player
/// saves when out of a fight and well, as a person quick-saves.
const SAVE_EVERY: usize = 10;
const SAVE_HEALTH: f64 = 50.0;
/// The most times the game is put back to its save in a level before the death stands.
const MOST_RESTORES: usize = 20;

/// How far `game.state` looks: farther than a level reaches.
const RADIUS: f64 = 16384.0;
/// The player's eye above its origin, id's `view_ofs` (`client.qc`, `PutClientInServer`).
const EYE: f64 = 22.0;
/// The frames one shot runs: a little over a third of a second, the time between a shotgun's
/// shots (`weapons.qc`, `W_Attack`).
const SHOT_FRAMES: u32 = 24;
/// The most shots at one monster before it is left alone.
const MOST_SHOTS: usize = 40;
/// The frames waited while a level loads.
const LOAD_FRAMES: u32 = 36;
/// The frames a dead player in a deathmatch waits with every button let go, and then holds
/// `jump` to respawn.
const DEAD_FRAMES: u32 = 36;
const RESPAWN_FRAMES: u32 = 12;
/// The frames a deathmatch player waits where it is when nothing is left to go to, for the
/// others to come and the items to come back.
const LOITER_FRAMES: u32 = 72;
/// The turns, pitch and yaw in degrees, a shot that missed tries next from where the foe is,
/// around it in turn: a step of the angle a client sends (PHYS-9.6, H2-17.9) and a little, so
/// each reaches the server as another step.
const AIMS: [[f64; 2]; 9] = [
    [1.5, 0.0],
    [-1.5, 0.0],
    [0.0, 1.5],
    [0.0, -1.5],
    [1.5, 1.5],
    [1.5, -1.5],
    [-1.5, 1.5],
    [-1.5, -1.5],
    [0.0, 0.0],
];
/// Mouse look, which a player who aims with the mouse holds down: without it the client
/// drifts the pitch the explorer turns to back toward level while it stands (VIEW-2.2).
const MOUSE_LOOK: &str = "+mlook";
/// How many times the doors and buttons tried are tried again once nothing else is left: a
/// key taken since may open them.
const MOST_RETRIES: usize = 3;
/// The prefixes of the classes taken and tried.
const ITEMS: [&str; 2] = ["item_", "weapon_"];
/// id's `func_door` and `func_door_secret` name themselves `door` once spawned
/// (`doors.qc`: `self.classname = "door";`), as do the mods built on them.
const OPENERS: [&str; 3] = ["door", "func_door", "func_button"];
/// How the player turns to look for what hurt it, and how many times.
const TURN: [f64; 2] = [0.0, 90.0];
const TURNS: usize = 3;

/// What a move went to: an edict sent, or a point.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Edict(u64),
    Point(Value),
}

impl Target {
    const fn is_edict(&self) -> bool {
        match self {
            Self::Edict(_) => true,
            Self::Point(_) => false,
        }
    }

    /// `game.go_to`'s parameters for it, wading as given (AGPLAY-4.11).
    fn params(&self, wading: Wading) -> Value {
        match self {
            Self::Edict(edict) => json!({ "edict": edict, "wading": wading }),
            Self::Point(point) => json!({ "point": point, "wading": wading }),
        }
    }
}

/// How a `game.go_to` or a `game.act` ended (AGPLAY-3.1, AGPLAY-4.10), as far as the script
/// cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// A level loaded, or the level ended in its intermission.
    Level,
    /// A foe came into sight, or the player was hurt.
    Threat,
    /// The player died.
    Death,
    /// The edict waited on was taken away.
    Removed,
    /// Anything else: arrived, stuck, no route, every frame run.
    Other,
}

impl End {
    /// The end `answer` names.
    fn of(answer: &Value) -> Self {
        match answer.get("end").and_then(Value::as_str) {
            Some("level_change" | "level_end") => Self::Level,
            Some("foe" | "damage") => Self::Threat,
            Some("death") => Self::Death,
            Some("removed") => Self::Removed,
            _ => Self::Other,
        }
    }
}

/// What a death means to the script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    /// One player's game: the game is put back to its last save.
    Single,
    /// A deathmatch: the player respawns, as id's `PlayerDeathThink` lets it (`client.qc`:
    /// "wait for all buttons released", then "wait for any button down"), and plays on until
    /// the level ends at the frag limit.
    Deathmatch,
}

/// How the player stands, from a state digest's `player` (AGPLAY-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Alive,
    Dead,
    /// The level ended: its intermission or the game's finale.
    Ended,
    /// No level runs yet, or one is loading.
    Loading,
}

impl Standing {
    fn of(state: &Value) -> Self {
        match state.get("player").and_then(Value::as_str) {
            Some("alive") => Self::Alive,
            Some("dead") => Self::Dead,
            Some("intermission" | "finale") => Self::Ended,
            _ => Self::Loading,
        }
    }
}

/// A copy of the game the script made, and what it knew then: put back together.
#[derive(Clone, Debug)]
struct Save {
    name: String,
    /// The move it was made at.
    moves: usize,
    frontier: Vec<Value>,
    tried: Vec<Target>,
    /// Where the player went since, each walk that moved it.
    walked: Vec<Target>,
    /// How many times it was put back.
    restored: usize,
}

/// Why the game is put back to a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Back {
    /// The player died: the newest save, not going again where it went last; once it was put
    /// back to that save before, the play from it led to death twice, so the one before,
    /// not going again anywhere it went since.
    Died,
    /// Nothing it can reach is left, as in a pit or a dead end a drop led into: the newest
    /// save with a walk since, the one before when the newest was made in the trap, not going
    /// again anywhere it went since.
    NoWayOn,
}

/// Whether the last walk arrived where it went: a save is made only where a walk arrived, so
/// never in a pit or on a lift no route leads out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    Arrived,
    Unsure,
}

/// Whether the level was played yet: one loading after it was is the next, the level's end
/// even when the move that left it ended before the change was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Awaited,
    Played,
}

/// A level played to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    /// The moves it took.
    pub moves: usize,
    /// How many times the player died, or was caught where no route led out, and the game was
    /// put back to its last save.
    pub restores: usize,
}

/// The script, and what it has found of the level.
#[derive(Debug)]
pub struct Explorer {
    rules: Rules,
    /// The places seen and not visited yet.
    frontier: Vec<Value>,
    /// What it went to, which it does not go to again.
    tried: Vec<Target>,
    /// The doors and buttons it has been sent, which it remembers once out of sight.
    openers: Vec<u64>,
    retries: usize,
    moves: usize,
    most_moves: usize,
    /// The saves kept, the oldest first, and how many were made.
    saves: Vec<Save>,
    saves_made: usize,
    footing: Footing,
    restores: usize,
}

impl Explorer {
    /// A script that plays by `rules` and gives up after `most_moves` commands.
    #[must_use]
    pub const fn new(most_moves: usize, rules: Rules) -> Self {
        Self {
            rules,
            frontier: Vec::new(),
            tried: Vec::new(),
            openers: Vec::new(),
            retries: 0,
            moves: 0,
            most_moves,
            saves: Vec::new(),
            saves_made: 0,
            footing: Footing::Arrived,
            restores: 0,
        }
    }

    /// Plays the running level until a level loads or the level ends, the player alive, with
    /// mouse look held down.
    ///
    /// # Errors
    ///
    /// [`PlayError::Died`] when the player dies, [`PlayError::Lost`] when nothing seen is left
    /// to go to, [`PlayError::OutOfMoves`] when it takes more moves than it may, and the
    /// errors of the commands.
    pub fn play(&mut self, play: &mut Play) -> Result<Finished, PlayError> {
        self.call(play, CONSOLE, json!({ "command": MOUSE_LOOK }))?;
        let mut level = Level::Awaited;
        while self.moves < self.most_moves {
            let state = self.call(play, STATE, json!({ "radius": RADIUS }))?;
            let end = match (Standing::of(&state), level) {
                (Standing::Ended, _) | (Standing::Loading, Level::Played) => End::Level,
                (Standing::Dead, _) => self.died(play, state)?,
                (Standing::Loading, Level::Awaited) => {
                    End::of(&self.call(play, ACT, json!({ "frames": LOAD_FRAMES }))?)
                }
                (Standing::Alive, _) => {
                    level = Level::Played;
                    self.save(play, &state)?;
                    match self.step(play, &state) {
                        Err(PlayError::Died(state)) => self.died(play, state)?,
                        other => other?,
                    }
                }
            };
            if end == End::Level {
                return Ok(Finished {
                    moves: self.moves,
                    restores: self.restores,
                });
            }
        }
        Err(PlayError::OutOfMoves(self.moves))
    }

    /// Saves the game when the player in `state` is out of a fight, out of slime and lava and
    /// well, where its last walk arrived, and the last save is [`SAVE_EVERY`] moves old.
    fn save(&mut self, play: &mut Play, state: &Value) -> Result<(), PlayError> {
        match self.rules {
            Rules::Single => {}
            Rules::Deathmatch => return Ok(()),
        }
        let well = at(at(state, "bar"), "health")
            .as_f64()
            .is_some_and(|health| health >= SAVE_HEALTH);
        let due = self
            .saves
            .last()
            .is_none_or(|save| self.moves >= save.moves.saturating_add(SAVE_EVERY));
        if well
            && due
            && self.footing == Footing::Arrived
            && Self::foe(state).is_none()
            && !Self::burning(state)
        {
            let name = format!("{SAVE}-{}", self.saves_made % MOST_SAVES);
            self.call(play, CHECKPOINT, json!({ "name": name }))?;
            self.saves_made = self.saves_made.saturating_add(1);
            if self.saves.len() >= MOST_SAVES {
                self.saves.remove(0);
            }
            self.saves.push(Save {
                name,
                moves: self.moves,
                frontier: self.frontier.clone(),
                tried: self.tried.clone(),
                walked: Vec::new(),
                restored: 0,
            });
        }
        Ok(())
    }

    /// The player died in `state`: the game is put back to its last save, and what the script
    /// knew then with it, but where it went last is not gone to again, as a person reloads and
    /// tries another way; the death stands with no save, or once it was put back
    /// [`MOST_RESTORES`] times.
    fn died(&mut self, play: &mut Play, state: Value) -> Result<End, PlayError> {
        match self.rules {
            Rules::Single => {}
            Rules::Deathmatch => return self.respawn(play),
        }
        if self.back_to_save(play, Back::Died)? {
            Ok(End::Other)
        } else {
            Err(PlayError::Died(state))
        }
    }

    /// Respawns the dead player of a deathmatch: every button let go, then `jump` held.
    fn respawn(&mut self, play: &mut Play) -> Result<End, PlayError> {
        tracing::info!(moves = self.moves, "died: respawning");
        let waited = self.call(play, ACT, json!({ "frames": DEAD_FRAMES }))?;
        if End::of(&waited) == End::Level {
            return Ok(End::Level);
        }
        let pressed = self.call(
            play,
            ACT,
            json!({ "buttons": ["jump"], "frames": RESPAWN_FRAMES }),
        )?;
        Ok(match End::of(&pressed) {
            End::Level => End::Level,
            End::Threat | End::Death | End::Removed | End::Other => End::Other,
        })
    }

    /// Puts the game back to a save for `why`, and what the script knew then with it, not
    /// going again where it went since ([`Back`]); `false` with no save to go back to, or
    /// once it was put back [`MOST_RESTORES`] times.
    fn back_to_save(&mut self, play: &mut Play, why: Back) -> Result<bool, PlayError> {
        if self.restores >= MOST_RESTORES {
            return Ok(false);
        }
        let mut blamed = Vec::new();
        match why {
            Back::Died => {
                if self.saves.len() > 1 && self.saves.last().is_some_and(|save| save.restored > 0) {
                    let dropped = self.saves.pop();
                    blamed.extend(dropped.into_iter().flat_map(|save| save.walked));
                    blamed.extend(
                        self.saves
                            .last()
                            .into_iter()
                            .flat_map(|save| save.walked.clone()),
                    );
                } else {
                    let Some(save) = self.saves.last() else {
                        return Ok(false);
                    };
                    blamed.extend(save.walked.last().cloned());
                }
            }
            Back::NoWayOn => {
                if self.saves.last().is_some_and(|save| save.walked.is_empty()) {
                    self.saves.pop();
                }
                let Some(save) = self.saves.last() else {
                    return Ok(false);
                };
                if save.walked.is_empty() {
                    return Ok(false);
                }
                blamed.extend(save.walked.iter().cloned());
            }
        }
        let Some(save) = self.saves.last_mut() else {
            return Ok(false);
        };
        tracing::info!(
            moves = self.moves,
            restores = self.restores,
            ?why,
            save = %save.name,
            "back to the save"
        );
        let name = save.name.clone();
        (self.frontier, self.tried) = (save.frontier.clone(), save.tried.clone());
        save.walked.clear();
        save.restored = save.restored.saturating_add(1);
        self.tried.extend(blamed);
        self.call(play, RESTORE, json!({ "name": name }))?;
        self.restores = self.restores.saturating_add(1);
        self.footing = Footing::Arrived;
        Ok(true)
    }

    /// One move from `state`.
    fn step(&mut self, play: &mut Play, state: &Value) -> Result<End, PlayError> {
        self.look(state);
        if let Some(foe) = Self::foe(state) {
            return self.fight(play, foe, state);
        }
        let target = self
            .seen(state, &ITEMS)
            .or_else(|| self.seen(state, &OPENERS));
        let target = target
            .or_else(|| self.teleport(state))
            .or_else(|| self.nearest(state))
            .or_else(|| {
                self.openers
                    .iter()
                    .map(|&edict| Target::Edict(edict))
                    .find(|target| !self.was_tried(target))
            });
        let Some(target) = target else {
            if self.retries < MOST_RETRIES && self.tried.iter().any(Target::is_edict) {
                self.retries = self.retries.saturating_add(1);
                self.tried.retain(|target| !target.is_edict());
                return Ok(End::Other);
            }
            match self.rules {
                Rules::Single => {}
                // Nothing left in a deathmatch: the items come back and the others come by, so
                // the player waits and goes everywhere again.
                Rules::Deathmatch => {
                    self.tried.clear();
                    self.retries = 0;
                    let waited = self.call(play, ACT, json!({ "frames": LOITER_FRAMES }))?;
                    return Ok(End::of(&waited));
                }
            }
            // Nothing left it can reach: caught where a walk since a save led, as into a pit or
            // under a lift no route leads out of, a person reloads.
            if self.back_to_save(play, Back::NoWayOn)? {
                return Ok(End::Other);
            }
            return Err(PlayError::Lost(state.clone()));
        };
        self.go(play, target)
    }

    /// Walks to `target`, which is not gone to again unless a threat broke the walk off; hurt
    /// by what it does not see, turns to look for it. It keeps out of slime and lava, and goes
    /// through them only where no dry route leads (AGPLAY-4.11).
    fn go(&mut self, play: &mut Play, target: Target) -> Result<End, PlayError> {
        let mut walked = self.call(play, GO_TO, target.params(Wading::Dry))?;
        if at(&walked, "end") == "no_route" {
            walked = self.call(play, GO_TO, target.params(Wading::Through))?;
        }
        let end = End::of(&walked);
        tracing::info!(
            moves = self.moves,
            ?target,
            end = %at(&walked, "end"),
            health = %at(at(at(&walked, "state"), "bar"), "health"),
            origin = %at(at(&walked, "state"), "origin"),
            "walked"
        );
        let state = at(&walked, "state");
        // A walk that went nowhere is not where the player went.
        let footing = match at(&walked, "end").as_str() {
            Some("no_route") => None,
            Some("arrived") => Some(Footing::Arrived),
            _ => Some(Footing::Unsure),
        };
        if let Some(footing) = footing {
            self.footing = footing;
            if let Some(save) = self.saves.last_mut() {
                save.walked.push(target.clone());
            }
        }
        if end != End::Threat || (Self::foe(state).is_none() && Self::burning(state)) {
            self.tried.push(target);
        }
        match end {
            // Hurt by the slime or lava it stands in, it gives up where it was going, as a
            // person would, and climbs out to the nearest dry place in sight.
            End::Threat if Self::foe(state).is_none() && Self::burning(state) => {
                let dry = at(at(state, "view"), "places")
                    .as_array()
                    .and_then(|places| places.iter().find(|place| at(place, "hurts") == false))
                    .map(|place| Target::Point(at(place, "point").clone()));
                match dry {
                    Some(dry) => self.go(play, dry),
                    None => Ok(End::Other),
                }
            }
            End::Threat => {
                let mut state = state.clone();
                for _ in 0..TURNS {
                    if Self::foe(&state).is_some() {
                        break;
                    }
                    let turned = self.call(play, ACT, json!({ "turn": { "by": TURN } }))?;
                    state = at(&turned, "state").clone();
                }
                Ok(End::Other)
            }
            End::Level | End::Death | End::Removed | End::Other => Ok(end),
        }
    }

    /// Shoots `foe`, in sight in `state`, until it dies, goes or is out of sight, turning to
    /// face it before each shot: a shot that missed is tried next a step beside it ([`AIMS`]),
    /// and once every aim missed the player walks toward it as it shoots.
    fn fight(&mut self, play: &mut Play, monster: u64, state: &Value) -> Result<End, PlayError> {
        let mut state = state.clone();
        let mut aim = AIMS.iter().cycle();
        let mut off = [0.0, 0.0];
        let mut missed = 0_usize;
        for _ in 0..MOST_SHOTS {
            let health = Self::entity(&state, monster).map(|entity| at(entity, "health").clone());
            let (Some(me), Some(it)) = (
                vector(at(&state, "origin")),
                Self::entity(&state, monster).and_then(|entity| vector(at(entity, "origin"))),
            ) else {
                return Ok(End::Other);
            };
            let [dx, dy, dz] = [it[0] - me[0], it[1] - me[1], it[2] - me[2] - EYE];
            let yaw = dy.atan2(dx).to_degrees() + off[1];
            let pitch = -dz.atan2(dx.hypot(dy)).to_degrees() + off[0];
            // A foe every aim missed is too far for the angles a client sends: the player
            // closes in on it as it shoots.
            let buttons = if missed >= AIMS.len() {
                &["attack", "forward"][..]
            } else {
                &["attack"][..]
            };
            let shot = self.call(
                play,
                ACT,
                json!({
                    "buttons": buttons,
                    "turn": { "to": [pitch, yaw] },
                    "frames": SHOT_FRAMES,
                    "until": [
                        { "on": "removed", "edict": monster },
                        { "on": "death" },
                        { "on": "level_change" },
                        { "on": "level_end" },
                    ],
                }),
            )?;
            let end = End::of(&shot);
            tracing::info!(
                moves = self.moves,
                monster,
                end = %at(&shot, "end"),
                health = %at(at(at(&shot, "state"), "bar"), "health"),
                "shot"
            );
            match end {
                End::Level => return Ok(end),
                End::Death => return Err(PlayError::Died(at(&shot, "state").clone())),
                End::Removed => return Ok(End::Other),
                End::Threat | End::Other => {}
            }
            state = at(&shot, "state").clone();
            if !Self::foes(&state).contains(&monster) {
                return Ok(End::Other);
            }
            // The answer lists the entities within its own radius, which a foe in sight may
            // be beyond: the state is read again as far as the script reads it.
            if Self::entity(&state, monster).is_none() {
                state = self.call(play, STATE, json!({ "radius": RADIUS }))?;
            }
            // A shot that left the foe as it was missed: the next aims a step beside it.
            if Self::entity(&state, monster).map(|entity| at(entity, "health").clone()) == health {
                off = aim.next().copied().unwrap_or_default();
                missed = missed.saturating_add(1);
            }
        }
        Ok(End::Other)
    }

    /// What the view shows: the places not visited join the frontier, those visited leave it;
    /// a place in slime or lava is never gone to for its own sake, as a person keeps out of it.
    fn look(&mut self, state: &Value) {
        for entity in Self::entities(state) {
            let class = at(entity, "classname").as_str().unwrap_or_default();
            if let Some(edict) = at(entity, "edict").as_u64()
                && OPENERS.iter().any(|prefix| class.starts_with(prefix))
                && !self.openers.contains(&edict)
            {
                self.openers.push(edict);
            }
        }
        let places = at(at(state, "view"), "places")
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for place in places.iter().filter(|place| at(place, "hurts") != true) {
            let point = at(place, "point");
            let known = self.frontier.contains(point);
            match (at(place, "visited").as_bool(), known) {
                (Some(false), false) => self.frontier.push(point.clone()),
                (Some(true), true) => self.frontier.retain(|p| p != point),
                (Some(false), true) | (Some(true), false) | (None, _) => {}
            }
        }
    }

    /// The entities of `state`.
    fn entities(state: &Value) -> &[Value] {
        at(state, "entities")
            .as_array()
            .map_or(&[][..], Vec::as_slice)
    }

    /// The entity `edict` of `state`.
    fn entity(state: &Value, edict: u64) -> Option<&Value> {
        Self::entities(state)
            .iter()
            .find(|entity| at(entity, "edict").as_u64() == Some(edict))
    }

    /// Whether `target` was gone to.
    fn was_tried(&self, target: &Target) -> bool {
        self.tried.contains(target)
    }

    /// The foes in sight in `state` (AGPLAY-5.5).
    fn foes(state: &Value) -> Vec<u64> {
        at(at(state, "view"), "foes")
            .as_array()
            .map_or_else(Vec::new, |foes| {
                foes.iter().filter_map(Value::as_u64).collect()
            })
    }

    /// Whether the player stands in slime or lava in `state` (AGPLAY-2.8), which hurts it.
    fn burning(state: &Value) -> bool {
        matches!(at(state, "liquid").as_str(), Some("slime" | "lava"))
    }

    /// The first foe in sight in `state`.
    fn foe(state: &Value) -> Option<u64> {
        Self::foes(state).first().copied()
    }

    /// The nearest entity sent whose class begins with one of `prefixes`, not gone to yet.
    fn seen(&self, state: &Value, prefixes: &[&str]) -> Option<Target> {
        Self::entities(state).iter().find_map(|entity| {
            let target = Target::Edict(at(entity, "edict").as_u64()?);
            let class = at(entity, "classname").as_str()?;
            (prefixes.iter().any(|prefix| class.starts_with(prefix)) && !self.was_tried(&target))
                .then_some(target)
        })
    }

    /// The nearest teleport surface in sight, not gone to yet.
    fn teleport(&self, state: &Value) -> Option<Target> {
        let surfaces = at(at(state, "view"), "surfaces").as_array()?;
        surfaces
            .iter()
            .filter(|surface| at(surface, "kind") == "teleport")
            .map(|surface| Target::Point(at(surface, "point").clone()))
            .find(|target| !self.was_tried(target))
    }

    /// The frontier's place nearest the player, not gone to yet.
    fn nearest(&self, state: &Value) -> Option<Target> {
        let origin = vector(at(state, "origin"))?;
        self.frontier
            .iter()
            .filter_map(|point| Some((distance(origin, vector(point)?), point)))
            .filter(|(_, point)| !self.was_tried(&Target::Point((*point).clone())))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, point)| Target::Point(point.clone()))
    }

    /// Runs `id`, counted as a move.
    fn call(
        &mut self,
        play: &mut Play,
        id: &'static str,
        params: Value,
    ) -> Result<Value, PlayError> {
        self.moves = self.moves.saturating_add(1);
        play.call(id, params)
    }
}

/// The three numbers of `value`.
fn vector(value: &Value) -> Option<[f64; 3]> {
    let axes = value.as_array()?;
    let axis = |n: usize| axes.get(n).and_then(Value::as_f64);
    Some([axis(0)?, axis(1)?, axis(2)?])
}

/// The straight distance from `a` to `b`.
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (x * x + y * y + z * z).sqrt()
}

/// The member `key` of `value`, `null` when it has none.
fn at<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}
