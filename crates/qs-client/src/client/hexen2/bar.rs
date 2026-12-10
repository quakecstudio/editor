// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sbar.c, Inv_Update, SB_InvChanged

//! What Hexen II's client gives its status bar (H2-23): `cl.v` as `svc_update_inv` sent it,
//! the files the bar reads, its settings and its commands; and the selection `Inv_Update`
//! sends, which the next move carries.

use qs_sim::BarCommand;

use super::Hexen2;
use crate::class_colors::ClassColors;
use crate::client::Score;
use crate::hud::{
    Armor, BarOutcome, BarState, BarValues, Hexen2Bar, INVENTORY_SLOTS, Placed, PuzzleNames,
};

/// The artifacts' counts in `entvars_t`'s order from `cnt_torch`, which `Inv_GetCount`
/// indexes.
const COUNT_FIELDS: [&str; INVENTORY_SLOTS] = [
    "cnt_torch",
    "cnt_h_boost",
    "cnt_sh_boost",
    "cnt_mana_boost",
    "cnt_teleport",
    "cnt_tome",
    "cnt_summon",
    "cnt_invisibility",
    "cnt_glyph",
    "cnt_haste",
    "cnt_blast",
    "cnt_polymorph",
    "cnt_flight",
    "cnt_cubeofforce",
    "cnt_invincibility",
];

/// The files Hexen II's status bar reads (H2-23.5 to H2-23.7): `strings.txt`'s lines for the
/// classes' abilities, `puzzles.txt` and `gfx/player.lmp`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BarTexts {
    /// `strings.txt`'s lines, `Host_GetString`'s.
    pub strings: Vec<Vec<u8>>,
    /// `puzzles.txt`.
    pub puzzles: PuzzleNames,
    /// `playerTranslation`, `None` without `gfx/player.lmp`.
    pub class_colors: Option<ClassColors>,
}

/// The settings Hexen II's status bar reads each frame (H2-23.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSettings {
    /// `_cl_playerclass`, `cl_playerclass.integer`.
    pub class: i32,
    /// `dm_mode`.
    pub dm_mode: f32,
    /// `barspeed`.
    pub barspeed: f32,
}

/// "`{"barspeed", "5", CVAR_NONE}`".
const BARSPEED_DEFAULT: f32 = 5.0;

impl Default for BarSettings {
    /// The settings' defaults: class 1, `dm_mode` 1, `barspeed` 5.
    fn default() -> Self {
        Self {
            class: 1,
            dm_mode: 1.0,
            barspeed: BARSPEED_DEFAULT,
        }
    }
}

/// What the client gives its bar for a frame besides its own state.
#[derive(Clone, Copy, Debug)]
pub(in crate::client) struct BarFrame<'a> {
    pub(in crate::client) screen: [i32; 2],
    pub time: f32,
    pub frametime: f32,
    pub gametype: i32,
    pub scores: &'a [Score],
    pub viewentity: usize,
    pub viewsize: i32,
    pub intermission: i32,
}

impl Hexen2 {
    /// The files the status bar reads, as the host loaded them.
    pub fn set_bar_texts(&mut self, texts: BarTexts) {
        self.texts = texts;
    }

    /// The settings the status bar reads.
    pub fn set_bar_settings(&mut self, settings: BarSettings) {
        self.bar_settings = settings;
        self.bar.set_dm_setting(settings.dm_mode);
    }

    /// The status bar's state.
    #[must_use]
    pub const fn bar(&self) -> &BarState {
        &self.bar
    }

    /// `cl.v`'s fields the bar reads.
    pub(crate) fn bar_values(&self) -> BarValues {
        let v = |name: &str| self.inventory(name).unwrap_or(0.0);
        BarValues {
            health: v("health"),
            max_health: v("max_health"),
            bluemana: v("bluemana"),
            greenmana: v("greenmana"),
            max_mana: v("max_mana"),
            intelligence: v("intelligence"),
            wisdom: v("wisdom"),
            dexterity: v("dexterity"),
            strength: v("strength"),
            level: v("level"),
            experience: v("experience"),
            flags: v("flags"),
            armor: Armor {
                amulet: v("armor_amulet"),
                bracer: v("armor_bracer"),
                breastplate: v("armor_breastplate"),
                helmet: v("armor_helmet"),
            },
            rings: [
                v("ring_flight"),
                v("ring_water"),
                v("ring_turning"),
                v("ring_regeneration"),
            ],
            rings_active: v("rings_active"),
            artifact_active: v("artifact_active"),
            counts: COUNT_FIELDS.map(v),
        }
    }

    /// `Inv_Update`'s "`cl.v.inventory = ...`" and its `clc_inv_select`, kept for the next
    /// move, when the bar sent one.
    pub(super) fn send_selection(&mut self) {
        let Some(value) = self.bar.take_selection() else {
            return;
        };
        for ((name, _), field) in super::SC1_FIELDS.iter().zip(&mut self.sc1) {
            if *name == "inventory" {
                *field = f32::from(value);
            }
        }
        self.selection = Some(value);
    }

    /// The inventory slot the next move sends, `clc_inv_select`, taken (H2-17.6).
    pub fn take_selection(&mut self) -> Option<u8> {
        self.selection.take()
    }

    /// One of the status bar's commands (H2-23.8), at `time` in `intermission` with the view
    /// size `viewsize`.
    pub fn bar_command(
        &mut self,
        command: BarCommand,
        (time, intermission): (f32, i32),
        viewsize: i32,
    ) -> BarOutcome {
        let outcome = self.bar.command(command, (time, intermission), viewsize);
        self.send_selection();
        outcome
    }

    /// `SB_ViewSizeChanged` then `Sbar_Draw` for `frame` (H2-23).
    pub(in crate::client) fn status_bar(&mut self, frame: &BarFrame<'_>) -> Vec<Placed> {
        self.bar.resize(frame.viewsize, frame.intermission);
        let values = self.bar_values();
        let bar = Hexen2Bar {
            screen: frame.screen,
            time: frame.time,
            frametime: frame.frametime,
            values: &values,
            class: self.bar_settings.class,
            mission_pack: self.mission_pack,
            gametype: frame.gametype,
            scores: frame.scores,
            classes: &self.classes,
            viewentity: frame.viewentity,
            king_of_hill: self.king_of_hill,
            puzzle_pieces: &self.puzzle_pieces,
            strings: &self.texts.strings,
            puzzles: &self.texts.puzzles,
            class_colors: self.texts.class_colors.as_ref(),
            viewsize: frame.viewsize,
            barspeed: self.bar_settings.barspeed,
        };
        let items = bar.status_bar(&mut self.bar);
        self.send_selection();
        items
    }

    /// `SB_ViewSizeChanged` alone, for a frame the bar is not drawn in.
    pub(in crate::client) fn resize_bar(&mut self, viewsize: i32, intermission: i32) {
        self.bar.resize(viewsize, intermission);
    }
}
