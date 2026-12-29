// SPDX-License-Identifier: GPL-3.0-or-later

//! What an agent that plays asks of the player's mind (AGPLAY-4.33). The agent says where to go, and the
//! mind knows the level and the way there.

use qs_nav::{Goal as Destination, Level, Step, TravelFlags};
use qs_units::Vec3;

use super::Mind;
use crate::view::View;
use crate::weapons::Weapons;

impl Mind {
    /// Learns what the player sees of `level` from where it is.
    pub fn look(&mut self, level: Level<'_>) {
        if let Some(mut navigator) = self.take_navigator(level) {
            navigator.look(level);
            self.navigator = Some(navigator);
        }
    }

    /// Has the player try again in `level` the moves that failed: the game may have changed since.
    pub fn retry_failed(&mut self, level: Level<'_>) {
        if let Some(mut navigator) = self.take_navigator(level) {
            navigator.retry_failed();
            self.navigator = Some(navigator);
        }
    }

    /// The player's next step to `to` in `level`. It pays no heed to the foes that it meets.
    pub fn step_to(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        level: Level<'_>,
        to: Destination,
    ) -> Step {
        let Some(mut navigator) = self.take_navigator(level) else {
            return Step::NoRoute;
        };
        let step = view.next_step(weapons, &mut navigator, to, level);
        let thing = view.thing_to_shoot(&navigator);
        self.navigator = Some(navigator);
        match (step, thing) {
            (Step::Move(walk), Some(thing)) => {
                Step::Move(self.fight.shoot_thing(view, weapons, walk, thing))
            }
            (step, _) => step,
        }
    }

    /// Which of `points` the player comes to soonest in `level` by the routes that it knows. With a
    /// route to none, the one nearest to `me`. `None` of no points.
    pub fn nearest(&mut self, level: Level<'_>, me: Vec3, points: &[Vec3]) -> Option<Vec3> {
        let mut navigator = self.take_navigator(level)?;
        let lengths = navigator.route_lengths(level, points, TravelFlags::Slime);
        self.navigator = Some(navigator);
        let routes = points.iter().zip(lengths);
        let soonest = routes
            .filter_map(|(&point, length)| Some((length?, point)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        soonest.map(|(_, point)| point).or_else(|| {
            let far = |point: &Vec3| (*point - me).length();
            let points = points.iter().copied();
            points.min_by(|a, b| far(a).total_cmp(&far(b)))
        })
    }
}
