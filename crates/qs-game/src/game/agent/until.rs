// SPDX-License-Identifier: GPL-3.0-or-later

//! The conditions an `advance` waits on (`docs/spec/agent-play.md`, AGPLAY-3.3, AGPLAY-3.4),
//! checked once the player's client has read the frame.
//!
//! Implements AGPLAY-3.3 and AGPLAY-3.4.

use qc_progs::Progs;
use qc_types::Number;
use qs_bots::Mode;
use qs_bridge::{FieldValue, Place, Until};
use qs_client::Client;
use qs_sim::{CLIENT_EDICT, QcValue};
use qs_units::{Axis, Bounds, Vec3};

use super::digest::PlayerStatus;
use super::goto::KNOWN_FOE_NEAR;
use crate::game::Game;
use crate::values::f64_to_f32;

/// How near the player something made a sound it heard (AGPLAY-4.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Heard {
    Far,
    /// Within [`KNOWN_FOE_NEAR`].
    Near,
}

impl Heard {
    /// A sound from `origin` as a player at `me` hears it.
    pub(super) fn at(me: Vec3, origin: Vec3) -> Self {
        if box_distance(me, Bounds::at(origin)) <= KNOWN_FOE_NEAR {
            Self::Near
        } else {
            Self::Far
        }
    }
}

/// The distance from `point` to the box `bounds`: 0 inside it, and to a point the
/// box of that point alone.
pub(super) fn box_distance(point: Vec3, bounds: Bounds) -> f32 {
    let (min, max) = (bounds.mins(), bounds.maxs());
    let mut squared = 0.0;
    for axis in Axis::ALL {
        let (p, lo, hi) = (point[axis], min[axis], max[axis]);
        let away = (lo - p).max(p - hi).max(0.0);
        squared += away * away;
    }
    f32::sqrt(squared)
}

/// Whether `field` holds `value` (AGPLAY-3.4): a float, rounded to a float, or an entity's
/// number; a vector's three; a string's text, or a function's or a field's name.
#[expect(
    clippy::float_cmp,
    reason = "spec AGPLAY-3.4: a field holds the value exactly, as QuakeC's == compares"
)]
fn holds(field: &QcValue, value: &FieldValue) -> bool {
    match (field, value) {
        (QcValue::Float(f), FieldValue::Number(n)) => *f == f64_to_f32(*n),
        (QcValue::Entity(e), FieldValue::Number(n)) => {
            u32::try_from(*e).is_ok_and(|e| f64::from(e) == *n)
        }
        (QcValue::Number(number), FieldValue::Number(n)) => {
            let held = match *number {
                Number::Integer(value) => f64::from(value),
                Number::Uint(value) => f64::from(value),
                Number::Double(value) => value,
                // A condition's number is a double, which holds not every whole number of 64 bits.
                Number::Int64(_) | Number::Uint64(_) => return number.to_string() == n.to_string(),
            };
            held == *n
        }
        (QcValue::Vector(v), FieldValue::Vector(w)) => {
            v.iter().zip(w).all(|(a, b)| *a == f64_to_f32(*b))
        }
        (QcValue::String(text), FieldValue::Text(t)) => text.as_slice() == t.as_bytes(),
        (QcValue::Function(name) | QcValue::Field(name), FieldValue::Text(t)) => name == t,
        (
            QcValue::Float(_)
            | QcValue::Vector(_)
            | QcValue::String(_)
            | QcValue::Entity(_)
            | QcValue::Field(_)
            | QcValue::Function(_)
            | QcValue::Number(_)
            | QcValue::Void,
            FieldValue::Number(_) | FieldValue::Vector(_) | FieldValue::Text(_),
        ) => false,
    }
}

/// The vector `value` holds, `None` for another type.
pub(super) const fn vector(value: Option<&QcValue>) -> Option<Vec3> {
    match value {
        Some(QcValue::Vector(v)) => Some(Vec3::from_array(*v)),
        _ => None,
    }
}

impl Game {
    /// The place in `until` of the first condition that holds now, `client` having read the
    /// frame (AGPLAY-3.2).
    pub(super) fn met(&self, progs: &Progs<'_>, client: &Client, until: &[Until]) -> Option<usize> {
        until
            .iter()
            .position(|condition| self.holds_now(progs, client, condition))
    }

    /// The foes whose sounds the player heard start since the last check, as the player's client
    /// read them (AGPLAY-3.11).
    pub(super) fn foes_heard(&self, progs: &Progs<'_>, client: &Client) -> Vec<(usize, Heard)> {
        let (sounds, _) = client.sounds_since(self.agent.seen.sounds);
        if sounds.is_empty() {
            return Vec::new();
        }
        let bodies = self.world.bodies(progs);
        let Some(me) = bodies.iter().find(|body| body.number == CLIENT_EDICT) else {
            return Vec::new();
        };
        let mode = Mode::of(&self.world);
        sounds
            .into_iter()
            .filter_map(|sound| {
                let edict = usize::try_from(sound.entity.get()).ok()?;
                Some((edict, Heard::at(me.origin, sound.origin)))
            })
            .filter(|(edict, _)| {
                bodies
                    .iter()
                    .any(|body| body.number == *edict && mode.is_foe(me, body))
            })
            .collect()
    }

    /// Whether `condition` holds (AGPLAY-3.3, AGPLAY-3.4).
    fn holds_now(&self, progs: &Progs<'_>, client: &Client, condition: &Until) -> bool {
        let seen = self.agent.seen;
        let level_changed = self.agent.levels != seen.levels;
        match condition {
            Until::Death => self.player_status(client) == PlayerStatus::Dead,
            Until::LevelEnd => matches!(
                self.player_status(client),
                PlayerStatus::Intermission | PlayerStatus::Finale
            ),
            Until::LevelChange => level_changed,
            // A new level's client counts afresh, so only one level's count is compared.
            Until::Damage => !level_changed && client.damage_read() != seen.damage,
            Until::Sound => !level_changed && !self.foes_heard(progs, client).is_empty(),
            Until::Near { to, distance } => {
                let Some(origin) = self.player_origin(progs) else {
                    return false;
                };
                let away = match to {
                    Place::Point { point } => box_distance(origin, Bounds::at(Vec3::from(*point))),
                    Place::Edict { edict } => {
                        let corner =
                            |name| vector(self.world.edict_field(progs, *edict, name).as_ref());
                        match (corner("absmin"), corner("absmax")) {
                            (Some(min), Some(max)) => box_distance(origin, Bounds::new(min, max)),
                            _ => return false,
                        }
                    }
                };
                away <= *distance
            }
            Until::Removed { edict } => !self.world.in_use(*edict),
            Until::Field {
                edict,
                field,
                value,
            } => self
                .world
                .edict_field(progs, *edict, field)
                .is_some_and(|held| holds(&held, value)),
        }
    }
}
