// SPDX-License-Identifier: GPL-3.0-or-later

//! The state digest an agent reads (`docs/spec/agent-play.md`, AGPLAY-2): the level, whether
//! the player plays, what the player's status bar shows, where the player is and the
//! entities near it, read from the client as it read the frame's messages and from the
//! server.
//!
//! Implements AGPLAY-2.

use qc_progs::Progs;
use qs_client::{
    BarReading, Client, Hexen2Reading, IntermissionKind, PlayerReading, SentEntity, Whose,
};
use qs_sim::{CLIENT_EDICT, ClientId, QcValue, plain_text};
use serde_json::{Map, Value, json};

use super::super::{Game, Server};
use super::until::{Heard, box_distance, vector};
use super::view::GUN_HEIGHT;

/// How far from the player `state` lists the entities when not told (AGPLAY-2.6).
pub(crate) const DEFAULT_RADIUS: f64 = 1024.0;

/// How far each corner of an entity's box is moved toward its middle before the line from the
/// player's eye to it is traced (AGPLAY-2.9), so a corner on a wall's face is not inside it.
const CORNER_IN: f32 = 1.0;

/// The corners of a box.
const CORNERS: usize = 8;

/// Whether the player plays (AGPLAY-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlayerStatus {
    /// The level plays and the player's health is above 0.
    Alive,
    /// The player's health is 0 or less.
    Dead,
    /// A level's end shows.
    Intermission,
    /// The game's end shows.
    Finale,
    /// The player's client has not yet signed on to the level the server runs, or the server
    /// has not yet spawned it there.
    Loading,
    /// No level runs.
    NoLevel,
}

impl PlayerStatus {
    const fn name(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Dead => "dead",
            Self::Intermission => "intermission",
            Self::Finale => "finale",
            Self::Loading => "loading",
            Self::NoLevel => "no_level",
        }
    }
}

/// How the player stopped playing under an `advance` (AGPLAY-3.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// It died.
    Death,
    /// A level's or the game's end shows.
    LevelEnd,
}

impl Stop {
    /// The `end` it gives, named as the condition that waits for it (AGPLAY-3.3).
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Death => "death",
            Self::LevelEnd => "level_end",
        }
    }
}

/// What a bar reading says, as the digest's `bar` (AGPLAY-2.4).
trait BarJson {
    fn to_json(&self) -> Value;
}

impl BarJson for BarReading {
    fn to_json(&self) -> Value {
        let [shells, nails, rockets, cells] = self.ammo_counts;
        json!({
            "health": self.health,
            "armor": self.armor,
            "ammo": self.ammo,
            "weapon": self.weapon,
            "weapons": self.weapons,
            "shells": shells,
            "nails": nails,
            "rockets": rockets,
            "cells": cells,
            "items": self.items,
        })
    }
}

impl BarJson for Hexen2Reading {
    fn to_json(&self) -> Value {
        let [blue_mana, green_mana] = self.mana;
        let inventory: Map<String, Value> = self
            .inventory()
            .map(|(name, count)| (name.to_owned(), json!(count)))
            .collect();
        json!({
            "class": self.class,
            "class_name": self.class_name(),
            "health": self.health,
            "armor_class": self.armor_class,
            "blue_mana": blue_mana,
            "green_mana": green_mana,
            "level": self.level,
            "inventory": inventory,
            "pieces": self.pieces.iter().map(|name| plain_text(name)).collect::<Vec<_>>(),
        })
    }
}

impl BarJson for PlayerReading {
    fn to_json(&self) -> Value {
        match self {
            Self::Quake(reading) => reading.to_json(),
            Self::Hexen2(reading) => reading.to_json(),
        }
    }
}

/// The float `value` holds, `None` for another type.
pub(super) const fn float(value: Option<&QcValue>) -> Option<f32> {
    match value {
        Some(QcValue::Float(f)) => Some(*f),
        _ => None,
    }
}

/// The liquids by `watertype`, `CONTENTS_WATER`, `CONTENTS_SLIME` and `CONTENTS_LAVA`
/// (BSP-12.2), as the digest names them (AGPLAY-2.8).
const LIQUIDS: [(f32, &str); 3] = [(-3.0, "water"), (-4.0, "slime"), (-5.0, "lava")];

/// The liquid of a `watertype`, `None` out of one (AGPLAY-2.8).
#[expect(
    clippy::float_cmp,
    reason = "AGPLAY-2.8: watertype holds a contents number, a whole float"
)]
fn liquid(watertype: Option<f32>) -> Option<&'static str> {
    let watertype = watertype?;
    LIQUIDS
        .iter()
        .find(|(contents, _)| *contents == watertype)
        .map(|(_, name)| *name)
}

impl Game {
    /// Whether the player plays (AGPLAY-2.3), as `client` read the last frame.
    pub(super) fn player_status(&self, client: &Client) -> PlayerStatus {
        if self.server == Server::Inactive {
            return PlayerStatus::NoLevel;
        }
        if !client.signed_on() || !self.world.is_spawned(ClientId::FIRST) {
            return PlayerStatus::Loading;
        }
        let health = match client.reading() {
            PlayerReading::Quake(bar) => bar.health,
            PlayerReading::Hexen2(bar) => bar.health,
        };
        match client.intermission_kind() {
            Some(IntermissionKind::LevelEnd) => PlayerStatus::Intermission,
            Some(IntermissionKind::Finale) => PlayerStatus::Finale,
            None if health <= 0 => PlayerStatus::Dead,
            None => PlayerStatus::Alive,
        }
    }

    /// How the player stopped playing (AGPLAY-3.10): dead, or at a level's or the game's end,
    /// after the frame before it played; `None` when it plays on or did not play.
    pub(super) fn stopped_playing(&self, client: &Client) -> Option<Stop> {
        if self.agent.seen.status != Some(PlayerStatus::Alive) {
            return None;
        }
        match self.player_status(client) {
            PlayerStatus::Dead => Some(Stop::Death),
            PlayerStatus::Intermission | PlayerStatus::Finale => Some(Stop::LevelEnd),
            PlayerStatus::Alive | PlayerStatus::Loading | PlayerStatus::NoLevel => None,
        }
    }

    /// The player's origin on the server (AGPLAY-2.5), `None` with no player edict in use.
    pub(super) fn player_origin(&self, progs: &Progs<'_>) -> Option<[f32; 3]> {
        vector(
            self.world
                .edict_field(progs, CLIENT_EDICT, "origin")
                .as_ref(),
        )
    }

    /// Where the player stands in the graph's heights, which are above its feet (AGPLAY-5.3): Hexen
    /// II's player has its origin at its feet.
    pub(super) fn player_place(&self, progs: &Progs<'_>) -> Option<[f32; 3]> {
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == CLIENT_EDICT)?;
        Some(qs_bots::standing(me))
    }

    /// The state digest (AGPLAY-2.1 to AGPLAY-2.6, AGPLAY-5.1), reading `client` as it read the
    /// last frame's messages, listing the entities it was sent within `radius` of the player.
    pub(super) fn digest(&mut self, progs: &Progs<'_>, client: &Client, radius: f64) -> Value {
        let status = self.player_status(client);
        let level = json!({
            "map": self.world.map(),
            "title": String::from_utf8_lossy(client.levelname()),
            "time": self.world.time(),
        });
        match status {
            PlayerStatus::NoLevel => {
                return json!({ "level": Value::Null, "player": status.name() });
            }
            PlayerStatus::Loading => return json!({ "level": level, "player": status.name() }),
            PlayerStatus::Alive
            | PlayerStatus::Dead
            | PlayerStatus::Intermission
            | PlayerStatus::Finale => {}
        }
        let view = self.view(progs, client, radius);
        let reading = client.reading();
        let player = |name: &str| self.world.edict_field(progs, CLIENT_EDICT, name);
        let origin = vector(player("origin").as_ref());
        let eye = origin
            .zip(vector(player("view_ofs").as_ref()))
            .map(|(origin, view_ofs)| {
                [
                    origin[0] + view_ofs[0],
                    origin[1] + view_ofs[1],
                    origin[2] + view_ofs[2],
                ]
            });
        let velocity = vector(player("velocity").as_ref());
        let water_level = float(player("waterlevel").as_ref());
        let liquid = liquid(float(player("watertype").as_ref()));
        let entities = origin.zip(eye).map_or_else(Vec::new, |(origin, eye)| {
            self.near(progs, client, (origin, eye), radius)
        });
        // AGPLAY-2.12: a client made afresh has read fewer lines than were given.
        let (_, total) = client.heard_since(u64::MAX);
        let since = if total < self.agent.told.heard {
            0
        } else {
            self.agent.told.heard
        };
        let (lines, read) = client.heard_since(since);
        let heard: Vec<Value> = lines
            .into_iter()
            .map(|line| json!({ "shown": line.shown.name(), "text": line.plain() }))
            .collect();
        self.agent.told.heard = read;
        // AGPLAY-2.14: a client made afresh has read fewer hits than were given.
        let since = if client.damage_read() < self.agent.told.hurt {
            0
        } else {
            self.agent.told.hurt
        };
        let hurt: Vec<Value> = client
            .hits_since(since)
            .into_iter()
            .map(|hit| {
                // The world's origin is where `svc_damage` places a missile removed as it hit.
                let from = hit
                    .from
                    .get()
                    .iter()
                    .any(|axis| axis.abs() > 0.0)
                    .then_some(hit.from);
                let away = origin
                    .zip(from)
                    .map(|(origin, from)| box_distance(origin, from.get(), from.get()));
                json!({
                    "armor": hit.armor,
                    "blood": hit.blood,
                    "from": from,
                    "distance": away,
                })
            })
            .collect();
        self.agent.told.hurt = client.damage_read();
        let sounds = self.sounds_told(client, origin);
        let scores: Vec<Value> = client
            .standings()
            .into_iter()
            .map(|row| {
                json!({
                    "name": plain_text(&row.name),
                    "frags": row.frags,
                    "you": row.whose == Whose::Own,
                })
            })
            .collect();
        json!({
            "level": level,
            "player": status.name(),
            "heard": heard,
            "hurt": hurt,
            "sounds": sounds,
            "bar": reading.to_json(),
            "scores": scores,
            "origin": origin,
            "velocity": velocity,
            "angles": client.viewangles(),
            "on_ground": self.world.on_ground(CLIENT_EDICT),
            "water_level": water_level,
            "liquid": liquid,
            "entities": entities,
            "view": view,
        })
    }

    /// The sounds the player heard start since the last digest given (AGPLAY-2.16), the player's
    /// own origin `origin`.
    fn sounds_told(&mut self, client: &Client, origin: Option<[f32; 3]>) -> Vec<Value> {
        let (_, total) = client.sounds_since(u64::MAX);
        // A client made afresh has heard fewer sounds than were given.
        let since = if total < self.agent.told.sounds {
            0
        } else {
            self.agent.told.sounds
        };
        self.agent.told.sounds = total;
        let (sounds, _) = client.sounds_since(since);
        // AGPLAY-4.20: the level's alone, whose edicts they name.
        let (level, _) = client.sounds_since(since.max(client.sounds_before_level()));
        for sound in level {
            if let (Some(me), Ok(edict)) = (origin, usize::try_from(sound.entity.get())) {
                let at = Heard::at(me, sound.origin.get());
                let told = self.agent.heard.entry(edict).or_insert(at);
                *told = at.max(*told);
            }
        }
        sounds
            .into_iter()
            .map(|sound| {
                json!({
                    "name": sound.name,
                    "edict": usize::try_from(sound.entity.get()).ok(),
                    "origin": sound.origin,
                    "distance": origin.map(|me| box_distance(me, sound.origin.get(), sound.origin.get())),
                    "left": sound.volumes.left,
                    "right": sound.volumes.right,
                })
            })
            .collect()
    }

    /// The entities the client was last sent within `radius` of `origin`, the player left
    /// out, that the player's `eye` sees, nearest first by the distance to their boxes
    /// (AGPLAY-2.6, AGPLAY-2.9, AGPLAY-2.10).
    fn near(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        (origin, eye): ([f32; 3], [f32; 3]),
        radius: f64,
    ) -> Vec<Value> {
        let sent = client.sent_entities();
        let gun = [origin[0], origin[1], origin[2] + GUN_HEIGHT];
        let mut near: Vec<(f32, SentEntity, [[f32; 3]; 2])> = Vec::new();
        for sent in sent.into_iter().filter(|sent| sent.number != CLIENT_EDICT) {
            let (min, max) = self.sight_box(progs, &sent);
            let away = box_distance(origin, min, max);
            if f64::from(away) <= radius && self.sees(progs, eye, sent.number, (min, max)) {
                near.push((away, sent, [min, max]));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.number.cmp(&b.1.number)));
        // AGPLAY-4.13.
        self.agent
            .listed
            .extend(near.iter().map(|(_, sent, _)| sent.number));
        near.into_iter()
            .map(|(away, sent, [min, max])| {
                let mut entity = Map::new();
                entity.insert("edict".to_owned(), json!(sent.number));
                if self.world.in_use(sent.number) {
                    let classname = self.world.classname(progs, sent.number);
                    if !classname.is_empty() {
                        entity.insert("classname".to_owned(), json!(classname));
                    }
                    let health = self.world.edict_field(progs, sent.number, "health");
                    if let Some(health) = float(health.as_ref()) {
                        entity.insert("health".to_owned(), json!(health));
                    }
                }
                entity.insert("origin".to_owned(), json!(sent.origin));
                let [[x, y, z], [a, b, c]] = [min, max];
                let middle = [(x + a) / 2.0, (y + b) / 2.0, (z + c) / 2.0];
                entity.insert("middle".to_owned(), json!(middle));
                // AGPLAY-2.15: what a shot does to it, for what takes damage.
                let takedamage = self.world.edict_field(progs, sent.number, "takedamage");
                if float(takedamage.as_ref()).is_some_and(|takes| takes > 0.0) {
                    let (shot, aim) = self.gun_on(progs, (CLIENT_EDICT, gun), sent.number, middle);
                    entity.insert("shot".to_owned(), json!(shot));
                    entity.insert("aim".to_owned(), json!(aim));
                }
                entity.insert("model".to_owned(), json!(client.model_name(sent.model)));
                entity.insert("frame".to_owned(), json!(sent.frame));
                entity.insert("distance".to_owned(), json!(away));
                Value::Object(entity)
            })
            .collect()
    }

    /// The box of an entity the client was sent, which the player sees and the digest measures
    /// (AGPLAY-2.10): the model's own size, not `absmin` and `absmax`, which Hexen II widens round
    /// a brush model to hold it however it turns; the point where it was sent without one.
    fn sight_box(&self, progs: &Progs<'_>, sent: &SentEntity) -> ([f32; 3], [f32; 3]) {
        let field = |name: &str| vector(self.world.edict_field(progs, sent.number, name).as_ref());
        match (field("origin"), field("mins"), field("maxs")) {
            (Some([x, y, z]), Some([a, b, c]), Some([d, e, f])) => {
                ([x + a, y + b, z + c], [x + d, y + e, z + f])
            }
            _ => (sent.origin.get(), sent.origin.get()),
        }
    }

    /// Whether the player, its eye at `eye`, sees edict `number` by looking round (AGPLAY-2.9):
    /// the client was sent it and a sight line reaches its box.
    pub(super) fn player_sees(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        eye: [f32; 3],
        number: usize,
    ) -> bool {
        let sent = client.sent_entities();
        let Some(sent) = sent.iter().find(|sent| sent.number == number) else {
            return false;
        };
        let bounds = self.sight_box(progs, sent);
        self.sees(progs, eye, number, bounds)
    }

    /// Whether a line from `eye` to the middle of edict `number`'s box from `min` to `max`, or
    /// to one of its corners moved `CORNER_IN` toward the middle, meets nothing on the way or
    /// meets that edict first (AGPLAY-2.9).
    fn sees(
        &mut self,
        progs: &Progs<'_>,
        eye: [f32; 3],
        number: usize,
        (min, max): ([f32; 3], [f32; 3]),
    ) -> bool {
        let middle: [f32; 3] = std::array::from_fn(|axis| {
            let (low, high) = (min.get(axis).copied(), max.get(axis).copied());
            low.zip(high).map_or(0.0, |(low, high)| (low + high) / 2.0)
        });
        let corner = |bits: usize| -> [f32; 3] {
            std::array::from_fn(|axis| {
                let (low, high) = (min.get(axis).copied(), max.get(axis).copied());
                let (low, high) = low.zip(high).unwrap_or_default();
                let inward = CORNER_IN.min((high - low) / 2.0);
                if (bits >> axis) & 1 == 0 {
                    low + inward
                } else {
                    high - inward
                }
            })
        };
        let corners = (0..CORNERS).map(corner);
        std::iter::once(middle).chain(corners).any(|point| {
            self.world.sight_line(progs, eye, point).is_ok_and(|hit| {
                hit.point.is_none() || hit.edict.is_some_and(|hit| hit.index() == number)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::liquid;

    // spec AGPLAY-2.8: a watertype of water, slime or lava names its liquid; empty, solid,
    // sky and none name none
    #[test]
    fn a_watertype_names_its_liquid() {
        assert_eq!(liquid(Some(-3.0)), Some("water"));
        assert_eq!(liquid(Some(-4.0)), Some("slime"));
        assert_eq!(liquid(Some(-5.0)), Some("lava"));
        for none in [Some(-1.0), Some(-2.0), Some(-6.0), Some(0.0), None] {
            assert_eq!(liquid(none), None, "{none:?}");
        }
    }
}
