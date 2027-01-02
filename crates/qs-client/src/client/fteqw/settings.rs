// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, r_powerupglow, r_lightflicker, r_rocketlight, cl_item_bobbing
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, r_dimlight_colour, r_brightlight_colour, r_redlight_colour, r_greenlight_colour, r_bluelight_colour, r_rocketlight_colour

//! The settings that the messages of FTE's server are shown by.

use qc_builtins::fte::MeshSigns;
use qc_builtins::math::q_atof;
use qs_units::Vec3;

use super::effects::EffectSettings;
use super::tracks::TrackSettings;

/// The settings of FTE's client, each of them as FTE starts with it when the host has none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FteqwSettings {
    /// How the effects look (FTENET-7.3, FTENET-7.7).
    pub effects: EffectSettings,
    /// How the entities look (FTENET-10).
    pub links: LinkSettings,
    /// How the entities move (FTENET-9).
    pub tracks: TrackSettings,
}

impl FteqwSettings {
    /// The settings that `number` and `text` give by name.
    #[must_use]
    pub fn read<'a>(
        number: impl Fn(&str) -> Option<f32>,
        text: impl Fn(&str) -> Option<&'a str>,
    ) -> Self {
        Self {
            effects: EffectSettings::read(&number, &text),
            links: LinkSettings::read(&number, &text),
            tracks: TrackSettings::read(&number),
        }
    }
}

/// The first `N` numbers of a setting's text, 0 for each that it lacks.
pub(super) fn numbers<const N: usize>(text: &str) -> [f32; N] {
    let mut words = text.split_ascii_whitespace();
    [(); N].map(|()| words.next().map_or(0.0, q_atof))
}

/// A colour, and the radius of the light that has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowLight {
    pub color: Vec3,
    pub radius: f32,
}

impl GlowLight {
    const fn new(color: [f32; 3], radius: f32) -> Self {
        let [red, green, blue] = color;
        Self {
            color: Vec3::new(red, green, blue),
            radius,
        }
    }
}

/// The settings that the look of the server's entities depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkSettings {
    /// `r_brightlight_colour`, `r_dimlight_colour`, `r_bluelight_colour`, `r_redlight_colour` and
    /// `r_greenlight_colour`.
    pub bright: GlowLight,
    pub dim: GlowLight,
    pub blue: GlowLight,
    pub red: GlowLight,
    pub green: GlowLight,
    /// `r_rocketlight_colour` and `r_rocketlight`.
    pub rocket: GlowLight,
    pub rocket_light: f32,
    /// `r_lightflicker`: 0 has the lights shine evenly.
    pub flicker: f32,
    /// `r_powerupglow`: 0 is for players that give no light.
    pub player_glow: f32,
    /// `cl_model_bobbing`: 0 has turning things stay at their height.
    pub bobbing: f32,
    /// `r_meshpitch` and `r_meshroll`.
    pub mesh: MeshSigns,
}

impl Default for LinkSettings {
    fn default() -> Self {
        const BRIGHT: GlowLight = GlowLight::new([2.0, 1.0, 0.5], 400.0);
        const DIM: GlowLight = GlowLight::new([2.0, 1.0, 0.5], 200.0);
        const BLUE: GlowLight = GlowLight::new([0.5, 0.5, 3.0], 200.0);
        const RED: GlowLight = GlowLight::new([3.0, 0.5, 0.5], 200.0);
        const GREEN: GlowLight = GlowLight::new([0.5, 3.0, 0.5], 200.0);
        const ROCKET: GlowLight = GlowLight::new([2.0, 1.0, 0.25], 200.0);
        Self {
            bright: BRIGHT,
            dim: DIM,
            blue: BLUE,
            red: RED,
            green: GREEN,
            rocket: ROCKET,
            rocket_light: 1.0,
            flicker: 1.0,
            player_glow: 1.0,
            bobbing: 0.0,
            mesh: MeshSigns::from_settings(None, None),
        }
    }
}

impl LinkSettings {
    fn read<'a>(
        number: impl Fn(&str) -> Option<f32>,
        text: impl Fn(&str) -> Option<&'a str>,
    ) -> Self {
        let usual = Self::default();
        let light = |name: &str, usual| {
            text(name).map_or(usual, |text| {
                let [red, green, blue, radius] = numbers(text);
                GlowLight::new([red, green, blue], radius)
            })
        };
        Self {
            bright: light("r_brightlight_colour", usual.bright),
            dim: light("r_dimlight_colour", usual.dim),
            blue: light("r_bluelight_colour", usual.blue),
            red: light("r_redlight_colour", usual.red),
            green: light("r_greenlight_colour", usual.green),
            rocket: light("r_rocketlight_colour", usual.rocket),
            rocket_light: number("r_rocketlight")
                .map_or(usual.rocket_light, |light| light.clamp(0.0, 1.0)),
            flicker: number("r_lightflicker").unwrap_or(usual.flicker),
            player_glow: number("r_powerupglow").unwrap_or(usual.player_glow),
            bobbing: number("cl_model_bobbing").unwrap_or(usual.bobbing),
            mesh: MeshSigns::from_settings(number("r_meshpitch"), number("r_meshroll")),
        }
    }
}
