// SPDX-License-Identifier: GPL-3.0-or-later

//! The buttons of a level (`func_button`, `buttons.qc`, and Dissolution of Eternity's
//! `func_elvtr_button`) as a player stands on them and walks round them (BOT-2.18).

use qs_bsp::Bsp;
use qs_units::{Axis, Vec3};

use super::{
    Bearer, FEET, FINE, FOOTING, Ground, Held, NOT_MOVED, PLAYER_HULL, Read, Stays, Volume, movedir,
};

/// The classes that are buttons.
pub(super) const BUTTONS: [&str; 2] = ["func_button", "func_elvtr_button"];
/// How much of a button is left out once it is pressed ("`if (!self.lip) self.lip = 4;`").
const BUTTON_LIP: f32 = 4.0;

/// A button: solid where it is drawn until it is pressed, and then where pressing takes it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Button {
    model: usize,
    /// Its sides, as `setmodel` gives them.
    volume: Volume,
    /// How far pressing it moves it ("`self.pos2 = self.pos1 +
    /// self.movedir*(fabs(self.movedir*self.size) - self.lip);`").
    pressed: Vec3,
    /// What removes it, when something can (`killtarget`).
    removed: Option<Held>,
}

impl Button {
    /// The button `r` is, which `removed` removes; `None` when it has no brush model.
    pub(super) fn new(r: &Read<'_>, bsp: &Bsp<'_>, removed: Option<Held>) -> Option<Self> {
        let model = r.model?;
        let volume = Volume::of_model(bsp, model)?;
        Some(Self {
            model,
            volume,
            pressed: r.slides(movedir(r.angles()), volume, None, BUTTON_LIP),
            removed,
        })
    }

    /// Whether it is in the level for a player holding `held`.
    fn is_there(&self, held: Held) -> bool {
        self.removed.is_none_or(|removed| !held.has(removed))
    }

    /// Whether it moves straight up or down, so it bears a player on it all the way; one that
    /// moves aside goes from under the player.
    fn goes_up_or_down(&self) -> bool {
        let [x, y, _] = self.pressed.get();
        x.abs() < FINE && y.abs() < FINE
    }

    /// Where a player standing on it has its origin, with the button `up` from where it is drawn.
    fn on(&self, up: f32) -> f32 {
        self.volume.bounds.maxs().z() + up + FEET
    }

    /// Whether its top, as it is drawn, bears a player whose middle is at `[x, y, _]` with
    /// [`FOOTING`] to spare each way, by its shape, which may be turned in its sides.
    fn under(&self, ground: &Ground<'_>, at: Vec3) -> bool {
        let [x, y, _] = at.get();
        let z = self.on(0.0) - FINE;
        [
            [FOOTING, 0.0],
            [-FOOTING, 0.0],
            [0.0, FOOTING],
            [0.0, -FOOTING],
        ]
        .into_iter()
        .all(|[dx, dy]| ground.solid_in(PLAYER_HULL, self.model, Vec3::new(x + dx, y + dy, z)))
    }

    /// Whether it holds the point `at` of the player's hull both where it is drawn and where
    /// pressing takes it: a player presses it and passes where either leaves room.
    pub(super) fn blocks(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> bool {
        self.is_there(held)
            && ground.solid_in(PLAYER_HULL, self.model, at)
            && ground.solid_in(PLAYER_HULL, self.model, at - self.pressed)
    }

    /// Where a player falling from `at` lands on it as it is drawn, if it is under it.
    pub(super) fn catches(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> Option<f32> {
        let on = self.on(0.0);
        (self.is_there(held)
            && self.goes_up_or_down()
            && on <= at.z() + FINE
            && self.under(ground, at))
        .then_some(on)
    }

    /// Where it bears a player at `at`, as it is drawn or pressed.
    pub(super) fn bearers(
        &self,
        ground: &Ground<'_>,
        held: Held,
        at: Vec3,
    ) -> impl Iterator<Item = Bearer> {
        let up_or_down = self.is_there(held) && self.goes_up_or_down();
        [NOT_MOVED, self.pressed]
            .into_iter()
            .filter(move |moved| {
                up_or_down && (at.z() - self.on(moved.z())).abs() < FINE && self.under(ground, at)
            })
            .map(move |moved| Bearer {
                model: self.model,
                moved,
                // One due back is no floor until it is: a walker comes down on it too low.
                stays: Stays::Open,
            })
    }

    /// Where it bears a player that came to `at`, on it as it is drawn, once it is pressed.
    pub(super) fn takes(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> Option<Vec3> {
        let [_, _, up] = self.pressed.get();
        let to = at.with_z(self.on(up));
        let mut over = to;
        over[Axis::Z] += FINE;
        (self.catches(ground, held, at).is_some()
            && (at.z() - self.on(0.0)).abs() < FINE
            && up.abs() > FINE
            && !ground.blocked(held, over))
        .then_some(to)
    }
}
