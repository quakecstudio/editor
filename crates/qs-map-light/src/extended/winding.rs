// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/polylib.hh, center, bounds, calc_sides, clip, dice

//! A face's polygon cut into pieces no wider than a subdivision, as `-emissivequality HIGH`
//! places a surface light's and a bounce's points (LIGHT-20.9).

use crate::{Axis, Vec3, to_f32};

/// `DEFAULT_ON_EPSILON`: how near a plane a corner is taken to be on it.
const ON_EPSILON: f32 = 0.1;

/// Which side of a cutting plane a corner is on (`planeside_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Front,
    Back,
    On,
}

/// A polygon of single-precision corners (`winding3f_t`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Winding(pub(crate) Vec<Vec3>);

impl Winding {
    /// `center`: the mean of the corners.
    pub(crate) fn center(&self) -> Vec3 {
        let mut total = Vec3::ZERO;
        for &corner in &self.0 {
            total += corner;
        }
        let count = u16::try_from(self.0.len()).map_or(1.0, f32::from);
        total * (1.0 / count)
    }

    /// `dice`: the polygon, cut at each multiple of `subdivision` along x, y, then z where its
    /// box, shrunk by a unit each side, spans one, the part in front of each cut before the
    /// part behind; each piece no cut crosses given to `save` in that order.
    pub(crate) fn dice(&self, subdivision: f32, save: &mut impl FnMut(&Self)) {
        let Some(&first) = self.0.first() else {
            return;
        };
        let (mut mins, mut maxs) = (first.get().map(f64::from), first.get().map(f64::from));
        for corner in &self.0 {
            for ((low, high), c) in mins.iter_mut().zip(&mut maxs).zip(corner.get()) {
                *low = low.min(f64::from(c));
                *high = high.max(f64::from(c));
            }
        }
        let step = f64::from(subdivision);
        let cut = Axis::ALL.into_iter().find_map(|axis| {
            let low = ((mins.get(axis.index())? + 1.0) / step).floor();
            let high = ((maxs.get(axis.index())? - 1.0) / step).floor();
            (low < high).then_some((axis, step * (1.0 + low)))
        });
        let Some((axis, dist)) = cut else {
            save(self);
            return;
        };
        let (front, back) = self.clip(axis, dist);
        for piece in [front, back].into_iter().flatten() {
            piece.dice(subdivision, save);
        }
    }

    /// `clip` by the plane along `axis` at `dist`: the part in front and the part behind,
    /// none for a side no corner is on; a corner within 0.1 of the plane goes to both.
    fn clip(&self, axis: Axis, dist: f64) -> (Option<Self>, Option<Self>) {
        let dists: Vec<f32> = self
            .0
            .iter()
            .map(|corner| to_f32(f64::from(corner[axis]) - dist))
            .collect();
        let sides: Vec<Side> = dists
            .iter()
            .map(|&d| {
                if d > ON_EPSILON {
                    Side::Front
                } else if d < -ON_EPSILON {
                    Side::Back
                } else {
                    Side::On
                }
            })
            .collect();
        if !sides.contains(&Side::Front) {
            return (None, Some(self.clone()));
        }
        if !sides.contains(&Side::Back) {
            return (Some(self.clone()), None);
        }
        let (mut front, mut back) = (Vec::new(), Vec::new());
        let count = self.0.len();
        for (index, (&here, (&side, &d))) in self.0.iter().zip(sides.iter().zip(&dists)).enumerate()
        {
            match side {
                Side::On => {
                    front.push(here);
                    back.push(here);
                    continue;
                }
                Side::Front => front.push(here),
                Side::Back => back.push(here),
            }
            let next = index.checked_add(1).and_then(|n| n.checked_rem(count));
            let Some(next) = next else {
                continue;
            };
            let (Some(&next_side), Some(&next_d), Some(&there)) =
                (sides.get(next), dists.get(next), self.0.get(next))
            else {
                continue;
            };
            if next_side == Side::On || next_side == side {
                continue;
            }
            let along = d / (d - next_d);
            let mut mid = Vec3::ZERO;
            for j in Axis::ALL {
                // The cut's own axis is the plane's distance exactly.
                mid[j] = if j == axis {
                    to_f32(dist)
                } else {
                    here[j] + along * (there[j] - here[j])
                };
            }
            front.push(mid);
            back.push(mid);
        }
        (Some(Self(front)), Some(Self(back)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square on z 0 from `(0, 0)` to `(size, size)`.
    fn square(size: f32) -> Winding {
        Winding(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, size, 0.0),
            Vec3::new(size, size, 0.0),
            Vec3::new(size, 0.0, 0.0),
        ])
    }

    fn pieces(winding: &Winding, subdivision: f32) -> Vec<Winding> {
        let mut out = Vec::new();
        winding.dice(subdivision, &mut |piece| out.push(piece.clone()));
        out
    }

    // spec LIGHT-20.9: a polygon is cut at each multiple of the subdivision along x, then y,
    // the part in front of a cut first; one no wider than the subdivision with a unit spare
    // each side is not cut.
    #[test]
    fn dice_cuts_at_each_multiple_front_first() {
        assert_eq!(pieces(&square(16.0), 16.0), [square(16.0)]);
        let wider = Winding(
            square(17.8)
                .0
                .iter()
                .map(|c| Vec3::new(c.x() - 0.9, c.y() - 0.9, 0.0))
                .collect(),
        );
        assert_eq!(
            pieces(&wider, 16.0),
            core::slice::from_ref(&wider),
            "a unit spare each side"
        );
        assert_eq!(pieces(&square(17.0), 16.0).len(), 4);
        let cut = pieces(&square(32.0), 16.0);
        assert_eq!(cut.len(), 4);
        let centers: Vec<Vec3> = cut.iter().map(Winding::center).collect();
        assert_eq!(
            centers,
            [
                Vec3::new(24.0, 24.0, 0.0),
                Vec3::new(24.0, 8.0, 0.0),
                Vec3::new(8.0, 24.0, 0.0),
                Vec3::new(8.0, 8.0, 0.0)
            ]
        );
        assert!(pieces(&Winding::default(), 16.0).is_empty());
    }

    // spec LIGHT-20.9: a corner within 0.1 of a cut goes to both sides, and a cut with no
    // corner in front of or behind it keeps the polygon whole on the other side.
    #[test]
    fn clip_shares_corners_on_the_cut() {
        let triangle = Winding(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(16.05, 8.0, 0.0),
            Vec3::new(0.0, 16.0, 0.0),
        ]);
        let (front, back) = triangle.clip(Axis::X, 16.0);
        assert_eq!(front, None);
        assert_eq!(back, Some(triangle));
        let (front, back) = square(32.0).clip(Axis::Y, 16.0);
        let (front, back) = (front.unwrap_or_default(), back.unwrap_or_default());
        assert_eq!(front.0.len(), 4);
        assert_eq!(back.0.len(), 4);
        assert!(front.0.iter().all(|c| c.y() >= 16.0));
        assert!(back.0.iter().all(|c| c.y() <= 16.0));
    }
}
