// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_R_AddEntityMask, PF_R_RenderScene
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/view.c, V_EditExternalModels

//! What the scene of a program's own shows of the client's things (FTENET-16).

use qs_sim::client_program::{
    DrawnAs, DrawnEntity, DynamicLight as ProgramLight, EnginesOwn, Scene as ProgramScene,
    ScenePart,
};
use qs_units::Vec3;

use super::link::brightness;
use crate::client::Client;
use crate::scene::{DynamicLight, EntitySlot, Scene, SceneEntity};

/// The things in a scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawnParts {
    /// The parts of the map that move.
    pub map: Vec<SceneEntity>,
    pub drawn: Vec<DrawnEntity>,
}

impl DrawnParts {
    /// Takes out the engine's things that have the number `key`.
    fn take_out(&mut self, key: i32) {
        let slot = usize::try_from(key).ok().map(EntitySlot::new);
        self.map.retain(|part| Some(part.entity) != slot);
        self.drawn.retain(|drawn| drawn.key != key);
    }

    /// `V_EditExternalModels`: the things are seen by the one that has the number `viewer`.
    fn see_as(&mut self, viewer: i32) {
        self.drawn
            .retain(|drawn| !drawn.drawn_as.has(DrawnAs::WEAPON));
        for drawn in &mut self.drawn {
            drawn.drawn_as = if drawn.key == viewer && viewer != 0 {
                drawn.drawn_as.with(DrawnAs::EXTERNAL)
            } else {
                drawn.drawn_as.without(DrawnAs::EXTERNAL)
            };
        }
    }
}

impl Client {
    /// The things that `program` shows, some of them those of `scene`, the client's own.
    #[must_use]
    pub fn parts_of(&self, scene: &Scene, program: &ProgramScene) -> DrawnParts {
        let mut parts = DrawnParts::default();
        // The program's own are changed by it before it hands its scene over, and so stay apart
        // from the engine's until all the steps are taken.
        let mut own = Vec::new();
        for part in &program.parts {
            match part {
                ScenePart::Engines(EnginesOwn::Entities { without }) => {
                    let is_left = |slot: EntitySlot| {
                        let mut left = without.iter();
                        left.any(|number| slot == EntitySlot::new(number.index()))
                    };
                    let map = scene.entities.iter();
                    let map = map.filter(|part| !is_left(part.entity));
                    parts.map.extend(map.copied());
                    let drawn = scene.drawn.iter();
                    let drawn = drawn.filter(|drawn| {
                        let slot = usize::try_from(drawn.key).map(EntitySlot::new);
                        drawn.key != 0 && !slot.is_ok_and(is_left)
                    });
                    parts.drawn.extend(drawn.cloned());
                }
                ScenePart::Engines(part @ (EnginesOwn::Weapon | EnginesOwn::Effects)) => {
                    let in_hand = *part == EnginesOwn::Weapon;
                    let drawn = scene.drawn.iter().filter(|drawn| {
                        drawn.key == 0 && drawn.drawn_as.has(DrawnAs::WEAPON) == in_hand
                    });
                    parts.drawn.extend(drawn.cloned());
                }
                ScenePart::Own(drawn) => own.push((**drawn).clone()),
                ScenePart::Without(number) => {
                    parts.take_out(i32::try_from(number.index()).unwrap_or(0));
                }
                ScenePart::SeenBy(viewer) => parts.see_as(*viewer),
            }
        }
        let (map, drawn) = self.level.parted(own);
        parts.map.extend(map);
        parts.drawn.extend(drawn);
        parts
    }

    /// Has `scene` show what `program` does of the map, with the things in `parts`.
    pub fn show_program_scene(&self, scene: &mut Scene, program: &ProgramScene, parts: DrawnParts) {
        scene.view.origin = program.view.origin;
        scene.view.angles = program.view.angles;
        scene.stereo = None;
        scene.entities = parts.map;
        scene.drawn = parts.drawn;
        let lights = program.lights.iter();
        let lights = lights.filter(|light| light.lights_the_map());
        scene
            .lights
            .extend(lights.map(|light| self.program_light(light)));
    }

    fn program_light(&self, light: &ProgramLight) -> DynamicLight {
        let time = self.clock.time;
        let bright = if light.pattern.is_empty() {
            let style = u8::try_from(light.style).unwrap_or(0);
            self.level.style_brightness(style, time)
        } else {
            brightness(&light.pattern, time)
        };
        let color: Vec3 = light.color * bright;
        DynamicLight {
            origin: light.origin,
            radius: light.radius,
            color: color.get(),
            ..DynamicLight::default()
        }
    }
}
