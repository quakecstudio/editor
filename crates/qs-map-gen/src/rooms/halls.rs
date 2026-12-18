// SPDX-License-Identifier: GPL-3.0-or-later

//! Halls whose walls run at half a right angle: a hall turned half a right angle, its corners
//! cut back to short walls so that it reads as a diamond, and a long gallery with its corners
//! cut.

use qs_map::BrushError;

use super::{
    Built, LESSER_LIGHT, LIGHT_DROP, LIGHT_INSET, LIGHT_LIFT, MAIN_LIGHT, Room, SPOT_INSET,
    eight_sided,
};
use crate::layout::GALLERY_CUT;
use crate::mass::{Coat, Mass};
use crate::theme::Paints;

/// How long a diamond's short walls are each side of their middles: a doorway's half width
/// and its frame's, with room to spare.
const DIAMOND_FLAT: f64 = 96.0;
/// How far in from a gallery's cut corners its corner spots stand.
const GALLERY_SPOT: f64 = 112.0;

impl Room<'_> {
    /// A hall turned half a right angle: its eight walls the four long ones of a diamond and
    /// four short ones where its doorways are, a lamp in its middle and lights toward each
    /// doorway.
    pub(super) fn diamond(&self, mass: &mut Mass, paints: &Paints) -> Result<Built, BrushError> {
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let [hx, hy] = self.plan.half;
        let cut = hx.min(hy) - DIAMOND_FLAT;
        let space = Coat::space(&paints.floor, &paints.ceiling, &paints.wall);
        mass.carve(&space.prism(&eight_sided(self.middle(), [hx, hy], cut), [floor, top])?)?;
        let mut built = Built::default();
        let (_, sides) = self.around(SPOT_INSET);
        for offset in sides {
            built.spots.push(self.standing(offset, floor));
        }
        built
            .lights
            .push((self.at([0.0, 0.0], top - LIGHT_DROP), MAIN_LIGHT));
        built.lamps.push(self.at([0.0, 0.0], top));
        let (_, lesser) = self.around(LIGHT_INSET);
        for offset in lesser {
            built
                .lights
                .push((self.at(offset, floor + LIGHT_LIFT), LESSER_LIGHT));
        }
        Ok(built)
    }

    /// A long hall with its corners cut, pilasters along its walls and lamps down its length.
    pub(super) fn gallery(&self, mass: &mut Mass, paints: &Paints) -> Result<Built, BrushError> {
        let floor = self.plan.floor;
        let top = floor + self.plan.height;
        let [hx, hy] = self.plan.half;
        let (reach, _) = self.turned();
        let space = Coat::space(&paints.floor, &paints.ceiling, &paints.wall);
        mass.carve(&space.prism(
            &eight_sided(self.middle(), [hx, hy], GALLERY_CUT),
            [floor, top],
        )?)?;
        let mut built = Built::default();
        self.pilasters(paints, [floor, top], &mut built)?;
        let (corners, _) = self.around(GALLERY_SPOT);
        let (_, sides) = self.around(SPOT_INSET);
        for offset in corners.into_iter().chain(sides) {
            built.spots.push(self.standing(offset, floor));
        }
        for along in [-reach / 2.0, 0.0, reach / 2.0] {
            built.lights.push((
                self.at(self.turned_offset(along, 0.0), top - LIGHT_DROP),
                MAIN_LIGHT,
            ));
            built
                .lamps
                .push(self.at(self.turned_offset(along, 0.0), top));
        }
        Ok(built)
    }
}
