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
use crate::client::{ParseError, Score};
use crate::console::KeyDest;
use crate::hud::{
    Anchor, Armor, BarOutcome, BarState, BarValues, HUD_GAME_DEATHMATCH, Hexen2Bar, Hexen2Reading,
    Hexen2Screen, HudItem, INVENTORY_SLOTS, InfoStrings, Lasted, Placed, PuzzleNames, Showing,
    Story,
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

/// The status bar: what it shows and what it reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Bar {
    /// The status bar's state and `cl`'s inventory (H2-23).
    pub(super) state: BarState,
    /// What `Inv_Update` sent last, which the next move carries, `clc_inv_select`.
    pub(super) selection: Option<u8>,
    /// The files the status bar reads.
    pub(super) texts: BarTexts,
    /// The settings the status bar reads.
    pub(super) settings: BarSettings,
}

impl Bar {
    /// `CL_ClearState`'s: `sbar.c`'s statics outlast `cl`, and `SB_InvReset` empties `cl`'s
    /// inventory.
    pub(super) fn cleared(&self) -> Self {
        let mut state = self.state.clone();
        state.reset_inventory();
        Self {
            state,
            selection: None,
            texts: self.texts.clone(),
            settings: self.settings,
        }
    }
}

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
    /// The mission pack's `infolist.txt`, empty without the pack (H2-24.4).
    pub objectives: InfoStrings,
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
        self.bar.texts = texts;
    }

    /// The settings the status bar reads.
    pub fn set_bar_settings(&mut self, settings: BarSettings) {
        self.bar.settings = settings;
        self.bar.state.set_dm_setting(settings.dm_mode);
    }

    /// The status bar's state.
    #[must_use]
    pub const fn bar(&self) -> &BarState {
        &self.bar.state
    }

    /// What the top bar shows of the player (AGPLAY-2.4), for the class the settings name.
    #[must_use]
    pub fn bar_reading(&self) -> Hexen2Reading {
        let pieces = self
            .inventory
            .puzzle_pieces
            .iter()
            .filter(|name| !name.is_empty())
            .map(|name| self.bar.texts.puzzles.find(name).unwrap_or(name).to_vec())
            .collect();
        self.bar_values()
            .reading(self.bar.settings.class, self.mission_pack, pieces)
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
        let Some(value) = self.bar.state.take_selection() else {
            return;
        };
        for ((name, _), field) in super::SC1_FIELDS.iter().zip(&mut self.inventory.sc1) {
            if *name == "inventory" {
                *field = f32::from(value);
            }
        }
        self.bar.selection = Some(value);
    }

    /// The inventory slot the next move sends, `clc_inv_select`, taken (H2-17.6).
    pub fn take_selection(&mut self) -> Option<u8> {
        self.bar.selection.take()
    }

    /// One of the status bar's commands (H2-23.8, H2-24.4), at `time` in `intermission` with
    /// the view size and the keys' destination `keys`.
    pub fn bar_command(
        &mut self,
        command: BarCommand,
        (time, intermission): (f32, i32),
        keys: (i32, KeyDest),
    ) -> BarOutcome {
        let outcome = self.bar.state.command(command, (time, intermission), keys);
        self.send_selection();
        outcome
    }

    /// The bar as `frame` and `values` show it.
    fn bar_view<'a>(&'a self, frame: &BarFrame<'a>, values: &'a BarValues) -> Hexen2Bar<'a> {
        Hexen2Bar {
            screen: frame.screen,
            time: frame.time,
            frametime: frame.frametime,
            values,
            class: self.bar.settings.class,
            mission_pack: self.mission_pack,
            gametype: frame.gametype,
            scores: frame.scores,
            classes: &self.classes,
            viewentity: frame.viewentity,
            king_of_hill: self.king_of_hill,
            puzzle_pieces: &self.inventory.puzzle_pieces,
            strings: &self.bar.texts.strings,
            puzzles: &self.bar.texts.puzzles,
            class_colors: self.bar.texts.class_colors.as_ref(),
            viewsize: frame.viewsize,
            barspeed: self.bar.settings.barspeed,
        }
    }

    /// `SB_ViewSizeChanged` then `Sbar_Draw` for `frame` (H2-23).
    pub(in crate::client) fn status_bar(&mut self, frame: &BarFrame<'_>) -> Vec<Placed> {
        self.bar.state.resize(frame.viewsize, frame.intermission);
        let values = self.bar_values();
        let mut state = self.bar.state.clone();
        let items = self.bar_view(frame, &values).status_bar(&mut state);
        self.bar.state = state;
        self.send_selection();
        items
    }

    /// `Plaque_Draw (plaquemessage, false)`, then with `info_up` `UpdateInfoMessage` and
    /// `Info_Plaque_Draw` (H2-24.3, H2-24.4): the plaque's line of `strings.txt`, none past
    /// its lines, and the objectives the masks hold.
    pub(in crate::client) fn plaques(&self, screen: [i32; 2]) -> Vec<Placed> {
        let text = Hexen2Screen { screen };
        let message = self
            .plaque
            .and_then(|line| self.bar.texts.strings.get(line.index()))
            .map_or(&[][..], Vec::as_slice);
        let mut out = text.plaque(message);
        if self.bar.state.objectives() == Showing::Shown {
            let objectives = &self.bar.texts.objectives;
            let message = objectives.message(self.inventory.info_masks);
            out.extend(text.info_plaque(&message, objectives));
        }
        out
    }

    /// `SB_IntermissionOverlay` for `frame`, `since` seconds after the level was completed
    /// (H2-24.5): in deathmatch the scores; else the intermission's picture over the screen
    /// and its story. A screen whose story has lasted gives the intermission after it.
    /// A message line past `strings.txt`'s is kept as the `Host_Error` the next frame
    /// returns.
    pub(in crate::client) fn intermission_overlay(
        &mut self,
        frame: &BarFrame<'_>,
        since: f32,
    ) -> (Vec<Placed>, Option<i32>) {
        if frame.gametype == HUD_GAME_DEATHMATCH {
            let values = self.bar_values();
            return (self.bar_view(frame, &values).deathmatch_scores(), None);
        }
        let Some(screen) = self.intermission else {
            return (Vec::new(), None);
        };
        let mut out = vec![Placed {
            anchor: Anchor::Screen,
            item: HudItem::Backdrop {
                path: screen.pic.to_owned(),
            },
        }];
        let index = screen.message_index.index();
        let Some(message) = self.bar.texts.strings.get(index) else {
            self.screen_error = Some(ParseError::IntermissionString {
                index,
                count: self.bar.texts.strings.len(),
            });
            return (out, None);
        };
        let printed = Hexen2Screen {
            screen: frame.screen,
        }
        .story(Story {
            message,
            flags: screen.flags,
            since,
            lasting_time: screen.lasting_time,
        });
        out.extend(printed.items);
        let next = (printed.lasted == Lasted::Over).then_some(screen.next);
        (out, next)
    }

    /// `CL_SetupIntermission` for the screen after a lasted one, its number; a number with
    /// no screen is kept as the `Host_Error` the next frame returns.
    pub(in crate::client) fn next_intermission(&mut self, number: i32) -> Option<i32> {
        match self.setup_intermission(number) {
            Ok(number) => Some(number),
            Err(error) => {
                self.screen_error = Some(error);
                None
            }
        }
    }

    /// `SB_ViewSizeChanged` alone, for a frame the bar is not drawn in.
    pub(in crate::client) fn resize_bar(&mut self, viewsize: i32, intermission: i32) {
        self.bar.state.resize(viewsize, intermission);
    }
}
