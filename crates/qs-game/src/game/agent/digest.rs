// SPDX-License-Identifier: GPL-3.0-or-later

//! The state digest an agent reads (`docs/spec/agent-play.md`, AGPLAY-2): the level, whether
//! the player plays, what the player's status bar shows, where the player is and the
//! entities near it, read from the client as it read the frame's messages and from the
//! server.
//!
//! Implements AGPLAY-2.

use qc_progs::Progs;
use qs_client::{BarReading, Client, Hexen2Reading, IntermissionKind, PlayerReading, SentEntity};
use qs_sim::{CLIENT_EDICT, ClientId, QcValue};
use serde_json::{Map, Value, json};

use super::super::{Game, Server};
use super::until::{box_distance, vector};

/// How far from the player `state` lists the entities when not told (AGPLAY-2.6).
pub(crate) const DEFAULT_RADIUS: f64 = 1024.0;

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

    /// The player's origin on the server (AGPLAY-2.5), `None` with no player edict in use.
    pub(super) fn player_origin(&self, progs: &Progs<'_>) -> Option<[f32; 3]> {
        vector(
            self.world
                .edict_field(progs, CLIENT_EDICT, "origin")
                .as_ref(),
        )
    }

    /// The state digest (AGPLAY-2.1 to AGPLAY-2.6, AGPLAY-5.1), reading `client` as it read the last
    /// frame's messages, listing the entities it was sent within `radius` of the player.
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
        let view = self.view(progs, radius);
        let reading = client.reading();
        let player = |name: &str| self.world.edict_field(progs, CLIENT_EDICT, name);
        let origin = vector(player("origin").as_ref());
        let entities =
            origin.map_or_else(Vec::new, |origin| self.near(progs, client, origin, radius));
        json!({
            "level": level,
            "player": status.name(),
            "bar": reading.to_json(),
            "origin": origin,
            "velocity": vector(player("velocity").as_ref()),
            "angles": client.viewangles(),
            "on_ground": self.world.on_ground(CLIENT_EDICT),
            "water_level": float(player("waterlevel").as_ref()),
            "liquid": liquid(float(player("watertype").as_ref())),
            "entities": entities,
            "view": view,
        })
    }

    /// The entities the client was last sent within `radius` of `origin`, the player left
    /// out, nearest first (AGPLAY-2.6).
    fn near(
        &self,
        progs: &Progs<'_>,
        client: &Client,
        origin: [f32; 3],
        radius: f64,
    ) -> Vec<Value> {
        let mut near: Vec<(f32, SentEntity)> = client
            .sent_entities()
            .into_iter()
            .filter(|sent| sent.number != CLIENT_EDICT)
            .map(|sent| (box_distance(origin, sent.origin, sent.origin), sent))
            .filter(|(away, _)| f64::from(*away) <= radius)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.number.cmp(&b.1.number)));
        near.into_iter()
            .map(|(away, sent)| {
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
                entity.insert("model".to_owned(), json!(client.model_name(sent.model)));
                entity.insert("distance".to_owned(), json!(away));
                Value::Object(entity)
            })
            .collect()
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
