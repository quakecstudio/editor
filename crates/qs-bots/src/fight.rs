// SPDX-License-Identifier: GPL-3.0-or-later

//! How a bot fights (BOT-3, BOT-5, BOT-6): the foe it fights, where it aims, when it fires, and the
//! weapon it holds. It fights as it goes, whichever way that is.

use qs_nav::WeaponRange;
use qs_sim::{Body, Skill, UserCmd, angle_vectors};
use qs_units::Vec3;

use crate::aim::{Aim, FIRE_CONE, angle_between, angles_to, turned};
use crate::menu;
use crate::mind::{ATTACK, SIGHT_CONE, View, distance, drinks, eye, middle};
use crate::rng::BotRng;
use crate::weapons::{Keeps, Weapon, Weapons};

/// How long apart a bot draws a fresh aim error, and sends a weapon's impulse, in seconds
/// (BOT-5.1, BOT-6.2).
const ERROR_TIME: f64 = 0.5;
const IMPULSE_TIME: f64 = 0.5;
/// How high over a player's origin its shots start: `src_z = self.absmin_z + self.size_z * 0.7`
/// (`weapons.qc`, `W_FireShotgun`).
const GUN: f32 = 14.2;
/// The steps of a circle that a client's angles are sent in (`MSG_WriteAngle`).
const ANGLE_STEPS: f32 = 256.0;
/// Degrees in a circle.
const CIRCLE: f32 = 360.0;
/// How far off a thing that does not move a bot may look, in degrees, as it shoots at it.
const ON_TARGET: f32 = 1.0;
/// How far inside a box the nearest point of it is that a weapon strikes at.
const INSIDE: f32 = 2.0;
/// No aim error.
const NO_ERROR: [f32; 2] = [0.0, 0.0];
/// Hexen II's impulse that uses the health flask, `Inventory_Quick(self.impulse - 99)` of
/// `INV_HP_BOOST` 2 (`impulse.hc`, BOT-10.5).
const IMPULSE_FLASK: u8 = 101;

/// A bot's fighting (BOT-3, BOT-5, BOT-6).
#[derive(Clone, Debug)]
pub(crate) struct Fight {
    aim: Aim,
    /// What it keeps of its ammunition as it fights.
    pub(crate) keeps: Keeps,
    /// The foe it fights, and since when it has seen it.
    foe: Option<(usize, f64)>,
    /// Its aim's error, and when it was drawn.
    error: ([f32; 2], f64),
    /// When it last sent a weapon's impulse.
    impulse_at: f64,
    /// The impulse of the menu's choice it took and has not yet sent (BOT-7.3).
    choice: Option<u8>,
}

impl Fight {
    /// The fighting of a bot of `skill` that has seen no foe yet.
    pub(crate) const fn new(skill: Skill) -> Self {
        Self {
            aim: Aim::of(skill),
            keeps: Keeps::Nothing,
            foe: None,
            error: (NO_ERROR, f64::NEG_INFINITY),
            impulse_at: f64::NEG_INFINITY,
            choice: None,
        }
    }

    /// Takes one choice at random of the menu in `text`, if it is one (BOT-7.3).
    pub(crate) fn read(&mut self, text: &[u8], rng: &mut BotRng) {
        let choices = menu::choices(text);
        if !choices.is_empty() {
            self.choice = choices.get(rng.below(choices.len())).copied();
        }
    }

    /// It fights no one any more.
    pub(crate) const fn forget(&mut self) {
        self.foe = None;
    }

    /// Picks the foe it fights (BOT-3.2): the one it fights when it still sees it, else the nearest
    /// it sees, with since when it has seen it.
    pub(crate) fn pick_foe(&mut self, view: &View<'_>) {
        if self.foe.is_some_and(|(foe, _)| view.seen.contains(&foe)) {
            return;
        }
        let me = view.me.origin;
        self.foe = view
            .seen
            .iter()
            .filter_map(|&n| view.bodies.iter().find(|b| b.number == n))
            .map(|body| (body.number, distance(me, body.origin)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| (n, view.time));
    }

    /// Where it aims, pitch and yaw, at the foe it fights (BOT-5.1): the middle of the foe's box
    /// from its eye, off by its error, drawn afresh every half second.
    pub(crate) fn aim_at(&mut self, view: &View<'_>, rng: &mut BotRng) -> Option<[f32; 2]> {
        let (foe, _) = self.foe?;
        let body = view.bodies.iter().find(|b| b.number == foe)?;
        let [pitch, yaw] = angles_to(eye(view.me), middle(body));
        if view.time - self.error.1 >= ERROR_TIME {
            self.error = (self.aim.draw_error(rng), view.time);
        }
        let [ep, ey] = self.error.0;
        Some([pitch + ep, yaw + ey])
    }

    /// The view turned from where it looks toward `want`, as far as its skill turns it in a frame
    /// (BOT-5.2).
    pub(crate) fn turns(&self, view: &View<'_>, want: [f32; 2]) -> [f32; 2] {
        let [pitch, yaw, _] = view.me.v_angle;
        turned([pitch, yaw], want, self.aim.turn * view.seconds())
    }

    /// The view turned on to its left, by steps that the game does not cut off.
    pub(crate) fn turns_round(&self, view: &View<'_>) -> [f32; 3] {
        let [_, yaw, _] = view.me.v_angle;
        let [pitch, yaw] = self.turns(view, [0.0, yaw + SIGHT_CONE]).map(sent);
        [pitch, yaw, 0.0]
    }

    /// The foe it fights, when its weapon in hand strikes only within reach, so it chases it
    /// (BOT-6.4).
    pub(crate) fn chased<'a>(&self, view: &View<'a>, weapons: &Weapons) -> Option<&'a Body> {
        let (foe, _) = self.foe?;
        weapons
            .in_hand(view.me)
            .filter(|weapon| weapon.reach == WeaponRange::Melee)?;
        view.bodies.iter().find(|body| body.number == foe)
    }

    /// Fires in `cmd` when that looks along `aim` (BOT-5.3), and sends a menu's choice (BOT-7.3),
    /// else a flask (BOT-10.5), else for the weapon that it `holds` from now on (BOT-6.2).
    pub(crate) fn acts(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        holds: Option<&Weapon>,
        aim: Option<[f32; 2]>,
        cmd: &mut UserCmd,
    ) {
        let [pitch, yaw, _] = cmd.angles;
        if let (Some(aim), Some((_, since))) = (aim, self.foe) {
            let seen_long = view.time - since >= f64::from(self.aim.reaction);
            let on_target = angle_between(yaw, aim[1]).abs() <= FIRE_CONE
                && angle_between(pitch, aim[0]).abs() <= FIRE_CONE;
            let in_hand = weapons.in_hand(view.me);
            let may_fire = in_hand.is_none_or(|weapon| {
                weapon.has_to_spare(view.me, self.keeps) && !weapon.discharges(view.me)
            });
            if seen_long && on_target && may_fire {
                cmd.buttons |= ATTACK;
            }
        }
        if view.time - self.impulse_at < IMPULSE_TIME {
            return;
        }
        let impulse = if let Some(choice) = self.choice.take() {
            Some(choice)
        } else if drinks(view.me) {
            Some(IMPULSE_FLASK)
        } else {
            holds
                .filter(|best| !best.in_hand(view.me))
                .map(|best| best.impulse)
        };
        if let Some(impulse) = impulse {
            cmd.impulse = impulse;
            self.impulse_at = view.time;
        }
    }

    /// `going` with the view on `target`, a thing that is no foe, and shots at it once the view is
    /// there (NAV-6.4).
    pub(crate) fn shoots_at(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        going: UserCmd,
        target: &Body,
    ) -> UserCmd {
        // It takes its time over what does not move, and does not miss.
        let gun = view.me.origin + Vec3::new(0.0, 0.0, GUN);
        let strikes =
            weapons.in_hand(view.me).map(|weapon| weapon.reach) == Some(WeaponRange::Melee);
        let point = if strikes {
            let inside = Vec3::splat(INSIDE);
            gun.max(target.abs.mins() + inside)
                .min(target.abs.maxs() - inside)
        } else {
            middle(target)
        };
        let want = angles_to(gun, point).map(sent);
        let [pitch, yaw] = self.turns(view, want);
        let mut cmd = looking(going, [pitch, yaw, 0.0]);
        let far = (point - gun).length();
        let holds = weapons.against_thing(view.me, far);
        self.acts(view, weapons, holds, None, &mut cmd);
        // One that bursts it puts away first, when it has another (BOT-6.6).
        let in_hand = weapons.in_hand(view.me);
        let may_fire = in_hand.is_none_or(|weapon| {
            (weapon.blast < far || holds == Some(weapon)) && !weapon.discharges(view.me)
        });
        if may_fire
            && angle_between(yaw, want[1]).abs() < ON_TARGET
            && angle_between(pitch, want[0]).abs() < ON_TARGET
        {
            cmd.buttons |= ATTACK;
        }
        cmd
    }

    /// `going` with the foes `view` sees fought on the way: the view is on the foe, and the speeds
    /// take the bot where `going` does. One that swims up looks where it goes, by which the QuakeC
    /// finds the rim that it climbs over (`CheckWaterJump`). While it stands to shoot at `target`,
    /// it leaves its foes alone (NAV-6.4).
    pub(crate) fn on_the_way(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        rng: &mut BotRng,
        going: UserCmd,
        target: Option<&Body>,
    ) -> UserCmd {
        self.pick_foe(view);
        if let Some(target) = target {
            return self.shoots_at(view, weapons, going, target);
        }
        let aim = self.aim_at(view, rng);
        let mut cmd = match aim {
            Some(aim) if going.up <= 0.0 => {
                let [pitch, yaw] = self.turns(view, aim);
                looking(going, [pitch, yaw, 0.0])
            }
            Some(_) | None => going,
        };
        let holds = weapons.against_foes(view.me, self.keeps);
        self.acts(view, weapons, holds, aim, &mut cmd);
        cmd
    }
}

/// The whole degrees that reach the server as the step nearest `angle`: `MSG_WriteAngle` cuts an
/// angle down to whole degrees, and those to a step (PHYS-9.6).
fn sent(angle: f32) -> f32 {
    let step = CIRCLE / ANGLE_STEPS;
    ((angle.abs() / step).round() * step).ceil().copysign(angle)
}

/// `cmd` with the view at `angles`, which takes a player the same way as before.
fn looking(cmd: UserCmd, angles: [f32; 3]) -> UserCmd {
    let (forward, right, _) = angle_vectors(cmd.angles);
    let way = forward * cmd.forward + right * cmd.side + Vec3::new(0.0, 0.0, cmd.up);
    // On the ground a view's pitch slows a player little, and the speed asked for is over what it
    // runs at.
    let [pitch, yaw, _] = angles;
    let (level, right, _) = angle_vectors([0.0, yaw, 0.0]);
    let ahead = way.dot(level);
    let (sin, _) = pitch.to_radians().sin_cos();
    UserCmd {
        angles,
        forward: ahead,
        side: way.dot(right),
        up: way.z() + ahead * sin,
        ..cmd
    }
}
