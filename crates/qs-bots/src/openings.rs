// SPDX-License-Identifier: GPL-3.0-or-later

//! What touching each button and trigger of a level moves, as the level's own QuakeC does it
//! (BOT-11): each is touched by the player in a copy of the running world, and the brush models
//! the firing reaches and moves are read from its trace (FIRE-2.7).

use qc_progs::Progs;
use qs_map_gen::playable::{Opening, Touched};
use qs_sim::{FireBy, FireOptions, QcValue, TraceEvent, World};
use qs_units::Vec3;

/// How far a brush model's origin must go from where it was for the firing to have moved it
/// (BOT-11.2), as a door within it of where it rests stands shut (BOT-2.23).
const MOVED_PAST: f32 = 1.0;

/// `SOLID_TRIGGER` (`defs.qc`): what a player sets off by coming into it.
const SOLID_TRIGGER: f32 = 1.0;
/// `SOLID_BSP` (`defs.qc`): what a player sets off by running into it.
const SOLID_BSP: f32 = 4.0;

/// What touching each edict of `world` that a player touches moves (BOT-11.1): every edict with a
/// `touch` that is a trigger or solid, touched by the player in a copy of `world`
/// and followed as a firing is (FIRE-3). Those that move nothing are left out.
#[must_use]
pub fn measured(world: &World, progs: &Progs<'_>) -> Vec<Opening> {
    let bodies = world.bodies(progs);
    let model_of = |n: usize| match world.edict_field(progs, n, "model") {
        Some(QcValue::String(model)) => core::str::from_utf8(&model)
            .ok()
            .and_then(|model| model.strip_prefix('*')?.parse::<usize>().ok()),
        _ => None,
    };
    let origin_of = |n: usize| {
        bodies
            .iter()
            .find(|body| body.number == n)
            .map(|body| body.origin)
    };
    let mut openings = Vec::new();
    for body in &bodies {
        let touched = match body.solid {
            SOLID_TRIGGER => Touched::Inside,
            SOLID_BSP => Touched::Beside,
            _ => continue,
        };
        if !matches!(
            world.edict_field(progs, body.number, "touch"),
            Some(QcValue::Function(name)) if !name.is_empty()
        ) {
            continue;
        }
        let mut copy = world.clone();
        let options = FireOptions {
            by: FireBy::Touch,
            ..FireOptions::default()
        };
        let Ok(trace) = copy.fire(progs, body.number, options) else {
            continue;
        };
        let mut moves: Vec<usize> = Vec::new();
        for event in &trace.events {
            let entity = match event {
                TraceEvent::Removed { entity, .. } => *entity,
                TraceEvent::Changed { entity, fields, .. }
                    if fields.iter().any(|field| {
                        let QcValue::Vector(to) = field.value else {
                            return false;
                        };
                        field.name == "origin"
                            && origin_of(*entity)
                                .is_some_and(|from| (Vec3::from(to) - from).length() > MOVED_PAST)
                    }) =>
                {
                    *entity
                }
                _ => continue,
            };
            if entity == body.number {
                continue;
            }
            if let Some(moved) = model_of(entity)
                && !moves.contains(&moved)
            {
                moves.push(moved);
            }
        }
        if !moves.is_empty() {
            openings.push(Opening {
                by: body.number,
                touched,
                at: body.abs,
                moves,
            });
        }
    }
    openings
}
