// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sbar.c, Sbar_Init, Sbar_Draw, SetChainPosition, Inv_Update, ShowDMDown_f, ShowDMUp_f, ShowInfoDown_f, ShowInfoUp_f, InvLeft_f, InvRight_f, InvUse_f, InvDrop_f, InvOff_f, ToggleDM_f, SB_InvChanged, SB_InvReset, SB_ViewSizeChanged

//! What Hexen II's status bar keeps between frames (H2-23.3, H2-23.4, H2-23.8): `sbar.c`'s
//! statics, the bar's height and the chain's place, and `cl`'s inventory order and selection,
//! with the commands that change them.

use qc_vm::convert::float_to_int;
use qs_sim::BarCommand;

use crate::console::KeyDest;

/// `BAR_TOP_HEIGHT`, `BAR_TOTAL_HEIGHT` and `BAR_BUMP_HEIGHT`: the bar's top half, both halves
/// and the bumps above it, in pixels.
pub const BAR_TOP_HEIGHT: f32 = 46.0;
pub const BAR_TOTAL_HEIGHT: f32 = BAR_TOP_HEIGHT + 98.0;
pub const BAR_BUMP_HEIGHT: f32 = 23.0;
/// `MAX_INVENTORY`: the artifacts, `cnt_torch` to `cnt_invincibility`.
pub const INVENTORY_SLOTS: usize = 15;
/// "`#define INVENTORY_DISPLAY_TIME 4`": seconds the inventory stays open after a key.
const INVENTORY_DISPLAY_TIME: f32 = 4.0;
/// "`#define INV_MAX_ICON 6`".
const INV_MAX_ICON: usize = 6;
/// "`if (delta < 0.5) delta = 0.5;`": the least a step moves the bar or the chain.
const LEAST_STEP: f32 = 0.5;
/// `SetChainPosition`'s "`(health*195)/maxHealth`", its speed, 5, and "`< 0.1`", near
/// enough.
const CHAIN_SPAN: f32 = 195.0;
const CHAIN_SPEED: f32 = 5.0;
const CHAIN_NEAR: f32 = 0.1;
/// `ShowInfoUp_f`'s and `SB_ViewSizeChanged`'s "`scr_viewsize.integer > 110`": the sizes
/// that sink the bar.
const VIEWSIZE_SUNK: i32 = 110;
/// `InvUse_f`'s and `InvDrop_f`'s "`in_impulse = 23`" and "`in_impulse = 44`".
const IMPULSE_USE: u8 = 23;
const IMPULSE_DROP: u8 = 44;
/// `dm_mode`'s default, "1", and the most `ToggleDM_f` goes to.
const DM_MODE_DEFAULT: i32 = 1;
const DM_MODE_MOST: i32 = 2;

/// Whether a `+` command's state is held: `sb_ShowInfo`, `sb_ShowDM` and `inv_flg`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Showing {
    /// Held, or open.
    Shown,
    /// Not.
    #[default]
    Hidden,
}

/// How `SetChainPosition` moves the chain: "`immediate`" or eased.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chain {
    /// To its place at once.
    Immediate,
    /// Toward it by 5 times the distance a second, at least half a pixel.
    Eased,
}

/// `Inv_Update`'s `force`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Update {
    /// `Inv_Update (false)`: only an open inventory sends, and closes.
    Closing,
    /// `Inv_Update (true)`: the selection is sent whatever the inventory shows.
    Forced,
}

/// `cl.inv_order`, `cl.inv_count`, `cl.inv_startpos` and `cl.inv_selected` (H2-23.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    order: [u8; INVENTORY_SLOTS],
    count: usize,
    start: usize,
    /// `None` for "`cl.inv_selected = -1`".
    selected: Option<usize>,
}

/// What a bar command asks of the host: a local sound and an impulse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarOutcome {
    /// `S_LocalSound`'s sound.
    pub sound: Option<&'static str>,
    /// `in_impulse`.
    pub impulse: Option<u8>,
}

/// `sbar.c`'s statics and `cl`'s inventory (H2-23.3, H2-23.4).
#[derive(Clone, Debug, PartialEq)]
pub struct BarState {
    /// `BarHeight` and `BarTargetHeight`.
    height: f32,
    target: f32,
    /// `ChainPosition`.
    chain: f32,
    /// `sb_ShowInfo`, `sb_ShowDM` and `inv_flg`.
    info: Showing,
    dm: Showing,
    open: Showing,
    /// `info_up`: the mission pack's objectives shown (H2-24.4).
    objectives: Showing,
    /// `InventoryHideTime`.
    hide_time: f32,
    /// `DMMode.integer`, which `toggle_dm` changes without the setting, and the setting's
    /// value it was last set from.
    dm_mode: i32,
    dm_setting: Option<f32>,
    /// `cl`'s inventory.
    inventory: Inventory,
    /// What `Inv_Update` last sent, `clc_inv_select`, until the next move carries it.
    selection: Option<u8>,
    /// The view size and the intermission `SCR_CalcRefdef` last ran for.
    sized: Option<(i32, i32)>,
}

impl Default for BarState {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    /// `cl.inv_count`.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    /// `cl.inv_selected`, `None` for -1.
    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// `cl.inv_startpos`.
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }

    /// The order's artifacts, `cl.inv_order` to `cl.inv_count`.
    #[must_use]
    pub fn order(&self) -> &[u8] {
        self.order.get(..self.count).unwrap_or_default()
    }

    /// "`cl.inv_order[cl.inv_selected]`" while `cl.inv_selected >= 0`.
    pub(crate) fn current(&self) -> Option<u8> {
        self.order.get(self.selected?).copied()
    }

    /// The `i`th icon shown: "`(cl.inv_startpos + i) % cl.inv_count`" and its artifact.
    pub(crate) fn shown(&self, i: usize) -> Option<(usize, u8)> {
        let at = self.start.checked_add(i)?.checked_rem(self.count)?;
        Some((at, *self.order.get(at)?))
    }

    /// `Inv_Update`'s "`cl.v.inventory = cl.inv_order[cl.inv_selected] + 1`", 0 for none.
    fn value(&self) -> u8 {
        match self.selected {
            Some(_) if self.count > 0 => self.current().map_or(0, |a| a.saturating_add(1)),
            Some(_) | None => 0,
        }
    }

    /// `SB_InvChanged` with `counts`, `cnt_torch` on: the artifacts no longer held leave the
    /// order, the new ones join it in slot order, the selection and the start are kept in
    /// range. Whether `Inv_Update (true)` follows.
    fn changed(&mut self, counts: &[f32; INVENTORY_SLOTS]) -> bool {
        let held = |artifact: u8| {
            counts
                .get(usize::from(artifact))
                .is_some_and(|&n| float_to_int(n) > 0)
        };
        let mut force = self.current().is_some_and(|a| !held(a));
        let mut examined = [false; INVENTORY_SLOTS];
        let mut order = [0_u8; INVENTORY_SLOTS];
        let mut position = 0_usize;
        for &artifact in self.order() {
            if held(artifact) {
                if let Some(slot) = order.get_mut(position) {
                    *slot = artifact;
                }
                if let Some(seen) = examined.get_mut(usize::from(artifact)) {
                    *seen = true;
                }
                position = position.saturating_add(1);
            }
        }
        for (artifact, seen) in (0..).zip(examined) {
            if !seen && held(artifact) {
                if let Some(slot) = order.get_mut(position) {
                    *slot = artifact;
                }
                position = position.saturating_add(1);
            }
        }
        // The order past the new count keeps what it held, as C's array does.
        for (slot, new) in self.order.iter_mut().zip(order).take(position) {
            *slot = new;
        }
        self.count = position;
        if self.selected.is_some_and(|s| s >= self.count) {
            self.selected = self.count.checked_sub(1);
            force = true;
        }
        if self.count > 0 && self.selected.is_none() {
            self.selected = Some(0);
            force = true;
        }
        // "make sure that startpos isn't borked"
        if self.count <= 1 {
            self.start = 0;
        } else if let Some(selected) = self.selected {
            if self.start >= self.count {
                self.start = selected;
            } else {
                let position = selected
                    .wrapping_add(self.count)
                    .wrapping_sub(self.start)
                    .checked_rem(self.count)
                    .unwrap_or(0);
                if position >= INV_MAX_ICON {
                    self.start = selected;
                }
            }
        }
        force
    }

    /// The selection as C's `int`, -1 for none.
    fn selected_index(&self) -> usize {
        self.selected.unwrap_or(usize::MAX)
    }

    /// `InvLeft_f`'s move in an open inventory: at the leftmost icon the icons scroll.
    fn left(&mut self) {
        let count = self.count;
        let back = |n: usize| n.wrapping_add(count).wrapping_sub(1).checked_rem(count);
        if self.selected == Some(self.start) {
            self.start = back(self.start).unwrap_or(0);
            self.selected = Some(self.start);
        } else {
            self.selected = back(self.selected_index());
        }
    }

    /// `InvRight_f`'s move in an open inventory: at the rightmost icon shown the icons scroll.
    fn right(&mut self) {
        let count = self.count;
        let span = if count >= INV_MAX_ICON {
            INV_MAX_ICON
        } else {
            count
        };
        let right_icon = self
            .start
            .wrapping_add(span)
            .wrapping_sub(1)
            .checked_rem(count);
        if self.selected.is_some() && self.selected == right_icon {
            self.start = self.start.wrapping_add(1).checked_rem(count).unwrap_or(0);
        }
        self.selected = self.selected_index().wrapping_add(1).checked_rem(count);
    }
}

impl BarState {
    /// `Sbar_Init`'s "`BarHeight = BarTargetHeight = BAR_TOP_HEIGHT;`", `dm_mode` at its
    /// default, nothing held and the inventory empty, `SB_InvReset`'s.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            height: BAR_TOP_HEIGHT,
            target: BAR_TOP_HEIGHT,
            chain: 0.0,
            info: Showing::Hidden,
            dm: Showing::Hidden,
            open: Showing::Hidden,
            objectives: Showing::Hidden,
            hide_time: 0.0,
            dm_mode: DM_MODE_DEFAULT,
            dm_setting: None,
            inventory: Inventory {
                order: [0; INVENTORY_SLOTS],
                count: 0,
                start: 0,
                selected: None,
            },
            selection: None,
            sized: None,
        }
    }

    /// `BarHeight`.
    #[must_use]
    pub const fn height(&self) -> f32 {
        self.height
    }

    /// `BarTargetHeight`.
    #[must_use]
    pub const fn target(&self) -> f32 {
        self.target
    }

    /// `ChainPosition`.
    #[must_use]
    pub const fn chain(&self) -> f32 {
        self.chain
    }

    /// `sb_ShowDM`.
    #[must_use]
    pub const fn dm(&self) -> Showing {
        self.dm
    }

    /// `sb_ShowInfo`.
    #[must_use]
    pub const fn info(&self) -> Showing {
        self.info
    }

    /// `inv_flg`: whether the inventory is open.
    #[must_use]
    pub const fn open(&self) -> Showing {
        self.open
    }

    /// `info_up`: whether the objectives are shown (H2-24.4).
    #[must_use]
    pub const fn objectives(&self) -> Showing {
        self.objectives
    }

    /// `InventoryHideTime`.
    #[must_use]
    pub const fn hide_time(&self) -> f32 {
        self.hide_time
    }

    /// `cl`'s inventory.
    #[must_use]
    pub const fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    /// `DMMode.integer`, which `Sbar_SmallDeathmatchOverlay` holds to at most 2.
    pub(crate) fn dm_mode(&mut self) -> i32 {
        if self.dm_mode > DM_MODE_MOST {
            self.dm_mode = DM_MODE_MOST;
        }
        self.dm_mode
    }

    /// The `dm_mode` setting's value: a change sets `DMMode.integer` as `Cvar_Set` does, which
    /// `toggle_dm` changed alone.
    pub fn set_dm_setting(&mut self, value: f32) {
        if self.dm_setting != Some(value) {
            self.dm_setting = Some(value);
            self.dm_mode = float_to_int(value);
        }
    }

    /// `SB_ViewSizeChanged` from `SCR_CalcRefdef` when the view size or the intermission
    /// changed since it last ran (H2-23.3): the bar sunk below the screen in an intermission
    /// or above size 110, else at its top half, at once.
    pub fn resize(&mut self, viewsize: i32, intermission: i32) {
        if self.sized == Some((viewsize, intermission)) {
            return;
        }
        self.sized = Some((viewsize, intermission));
        let height = Self::resting(viewsize, intermission);
        self.height = height;
        self.target = height;
    }

    /// Where the bar rests: "`if (cl.intermission || (scr_viewsize.integer > 110))
    /// BarTargetHeight = 0.0-BAR_BUMP_HEIGHT; else BarTargetHeight = BAR_TOP_HEIGHT;`".
    fn resting(viewsize: i32, intermission: i32) -> f32 {
        if intermission != 0 || viewsize > VIEWSIZE_SUNK {
            -BAR_BUMP_HEIGHT
        } else {
            BAR_TOP_HEIGHT
        }
    }

    /// `Sbar_Draw`'s step of the bar toward its target: `barspeed` times the distance a second,
    /// at least half a pixel, never past it.
    pub(crate) fn move_bar(&mut self, speed: f32, frametime: f32) {
        if self.height < self.target {
            let delta = ((self.target - self.height) * speed * frametime).max(LEAST_STEP);
            self.height = (self.height + delta).min(self.target);
        } else if self.height > self.target {
            let delta = ((self.height - self.target) * speed * frametime).max(LEAST_STEP);
            self.height = (self.height - delta).max(self.target);
        }
    }

    /// `SetChainPosition`: the gem's place along the chain, `health` over `max` of 195 pixels,
    /// health held to 0 and `max`; nothing within a tenth of a pixel. Whether it moved.
    pub(crate) fn set_chain(
        &mut self,
        health: f32,
        max: f32,
        (how, frametime): (Chain, f32),
    ) -> bool {
        let health = health.max(0.0).min(max);
        let target = health * CHAIN_SPAN / max;
        if (self.chain - target).abs() < CHAIN_NEAR {
            return false;
        }
        if how == Chain::Immediate {
            self.chain = target;
        }
        if self.chain < target {
            let delta = ((target - self.chain) * CHAIN_SPEED * frametime).max(LEAST_STEP);
            self.chain = (self.chain + delta).min(target);
        } else if self.chain > target {
            let delta = ((self.chain - target) * CHAIN_SPEED * frametime).max(LEAST_STEP);
            self.chain = (self.chain - delta).max(target);
        }
        true
    }

    /// `Inv_Update`: an open inventory, or any when forced, sends its selection,
    /// `clc_inv_select`, and an unforced one closes.
    pub(crate) fn update(&mut self, how: Update) {
        if self.open == Showing::Hidden && how == Update::Closing {
            return;
        }
        self.selection = Some(self.inventory.value());
        if how == Update::Closing {
            self.open = Showing::Hidden;
        }
    }

    /// The selection `Inv_Update` sent last, `clc_inv_select`'s byte and `cl.v.inventory`,
    /// taken.
    pub fn take_selection(&mut self) -> Option<u8> {
        self.selection.take()
    }

    /// `SB_InvChanged`, after an `svc_update_inv` that sent a count (H2-23.4).
    pub fn inventory_changed(&mut self, counts: &[f32; INVENTORY_SLOTS]) {
        if self.inventory.changed(counts) {
            self.update(Update::Forced);
        }
    }

    /// `SB_InvReset`, from `CL_ClearState`: the inventory empty and closed.
    pub fn reset_inventory(&mut self) {
        self.inventory = Inventory::default();
        self.open = Showing::Hidden;
    }

    /// One of `Sbar_Init`'s commands at `time`, while `intermission` is `cl.intermission`,
    /// `viewsize` is `scr_viewsize.integer` and the keys go to `dest` (H2-23.8, H2-24.4).
    /// `ShowInfoDown_f`'s "`cls.state < ca_connected`" never holds: a client is a
    /// connection.
    pub fn command(
        &mut self,
        command: BarCommand,
        (time, intermission): (f32, i32),
        (viewsize, dest): (i32, KeyDest),
    ) -> BarOutcome {
        let none = BarOutcome::default();
        let sound = |name| BarOutcome {
            sound: Some(name),
            impulse: None,
        };
        let blocked = self.inventory.count == 0 || intermission != 0;
        match command {
            BarCommand::ShowInfo => {
                if self.info == Showing::Shown || intermission != 0 {
                    return none;
                }
                self.target = BAR_TOTAL_HEIGHT;
                self.info = Showing::Shown;
                sound("misc/barmovup.wav")
            }
            BarCommand::HideInfo => {
                self.target = Self::resting(viewsize, intermission);
                self.info = Showing::Hidden;
                sound("misc/barmovdn.wav")
            }
            BarCommand::ShowDm => {
                self.dm = Showing::Shown;
                none
            }
            BarCommand::HideDm => {
                self.dm = Showing::Hidden;
                none
            }
            BarCommand::InvLeft | BarCommand::InvRight if blocked => none,
            BarCommand::InvLeft | BarCommand::InvRight => {
                match (self.open, command) {
                    (Showing::Shown, BarCommand::InvLeft) => self.inventory.left(),
                    (Showing::Shown, _) => self.inventory.right(),
                    (Showing::Hidden, _) => self.open = Showing::Shown,
                }
                self.hide_time = time + INVENTORY_DISPLAY_TIME;
                sound("misc/invmove.wav")
            }
            BarCommand::InvUse | BarCommand::InvDrop if blocked => none,
            BarCommand::InvUse | BarCommand::InvDrop => {
                self.update(Update::Forced);
                self.open = Showing::Hidden;
                if command == BarCommand::InvUse {
                    BarOutcome {
                        sound: Some("misc/invuse.wav"),
                        impulse: Some(IMPULSE_USE),
                    }
                } else {
                    BarOutcome {
                        sound: None,
                        impulse: Some(IMPULSE_DROP),
                    }
                }
            }
            BarCommand::InvOff => {
                self.open = Showing::Hidden;
                none
            }
            // "`if (Key_GetDest() == key_game) { info_up = true; ... }`"
            BarCommand::ShowObjectives => {
                if dest == KeyDest::Game {
                    self.objectives = Showing::Shown;
                }
                none
            }
            BarCommand::HideObjectives => {
                self.objectives = Showing::Hidden;
                none
            }
            BarCommand::ToggleDm => {
                self.dm_mode = self.dm_mode.saturating_add(1);
                if self.dm_mode > DM_MODE_MOST {
                    self.dm_mode = 0;
                }
                none
            }
        }
    }
}

#[cfg(test)]
mod tests;
