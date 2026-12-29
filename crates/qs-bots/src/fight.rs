// SPDX-License-Identifier: GPL-3.0-or-later

//! How a bot fights (BOT-3, BOT-5, BOT-6): which foe, where it aims, when it fires, and which weapon it
//! holds. It fights as it walks: [`Fight::fight`] takes the move that the bot was going to make, and
//! turns the view and presses the buttons in it.

use std::collections::BTreeMap;

use qc_vm::convert::float_to_int;
use qs_nav::WeaponRange;
use qs_sim::{Body, GameBody, Skill, UserCmd};
use qs_units::Vec3;

use crate::aim::{Aim, FIRE_CONE, angle_between, angles_to, turned};
use crate::menu;
use crate::mind::ATTACK;
use crate::rng::BotRng;
use crate::view::{SIGHT_CONE, View, distance, eye, middle};
use crate::weapons::{AmmoReserve, Weapon, Weapons};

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
/// How long, in seconds, a bot stays to shoot at a foe that its shots do nothing to (BOT-6.8).
const MOST_IN_VAIN: f64 = 4.0;
/// The least that the view's way forward counts over the ground, squared. A swimmer that looks straight
/// down does not get on by it.
const LEAST_LEVEL: f32 = 0.01;
/// No aim error.
const NO_ERROR: [f32; 2] = [0.0, 0.0];
/// Hexen II's impulse that uses the health flask, `Inventory_Quick(self.impulse - 99)` of
/// `INV_HP_BOOST` 2 (`impulse.hc`, BOT-10.5).
const IMPULSE_FLASK: u8 = 101;

/// How near a foe is, from the middle of one to that of the other, that a blade in hand strikes: its
/// reach of 64 (BOT-6.4) and half the width of a large foe.
const MELEE_REACH: f32 = 96.0;

/// How a bot that stays to shoot at a foe gets on (BOT-6.8).
#[derive(Clone, Copy, Debug)]
struct Stay {
    /// The weapon in hand, by its bit of `weapon`.
    weapon: f32,
    /// The foe's health when the bot last looked.
    health: f32,
    /// How long the bot has stayed since that changed, in seconds.
    in_vain: f64,
}

/// What a bot remembers of its fight between frames (BOT-3, BOT-5, BOT-6).
#[derive(Clone, Debug)]
pub(crate) struct Fight {
    aim: Aim,
    /// The ammunition that it does not spend on foes.
    pub(crate) reserve: AmmoReserve,
    /// The foe it fights, and since when it has seen it.
    foe: Option<(usize, f64)>,
    /// The foes, by edict, that it has stayed to shoot at.
    stays: BTreeMap<usize, Stay>,
    /// Its aim's error, and when it was drawn.
    error: ([f32; 2], f64),
    /// When it last sent a weapon's impulse.
    impulse_at: f64,
    /// The impulse of the menu's choice it took and has not yet sent (BOT-7.3).
    choice: Option<u8>,
}

/// How long ago a bot counts as having seen a foe that it turns to from one farther off, in seconds.
/// Quake III's `BotFindEnemy` sets `enemysight_time` to `FloatTime() - 2` for it.
const ALERT_TIME: f64 = 2.0;

impl Fight {
    /// A bot of `skill` that has seen no foe yet.
    pub(crate) const fn new(skill: Skill) -> Self {
        Self {
            aim: Aim::of(skill),
            reserve: AmmoReserve::Nothing,
            foe: None,
            stays: BTreeMap::new(),
            error: (NO_ERROR, f64::NEG_INFINITY),
            impulse_at: f64::NEG_INFINITY,
            choice: None,
        }
    }

    /// Takes one choice at random of the menu in `text`, if it is one (BOT-7.3).
    pub(crate) fn read_menu(&mut self, text: &[u8], rng: &mut BotRng) {
        let choices = menu::choices(text);
        if !choices.is_empty() {
            self.choice = choices.get(rng.below(choices.len())).copied();
        }
    }

    /// Whether the bot stays where it is to shoot at the foe that it fights: it sees it, its best
    /// weapon strikes from afar, and its shots do something (BOT-6.8).
    pub(crate) fn is_worth_a_stay(&mut self, view: &View<'_>, weapons: &Weapons) -> bool {
        let can_shoot = weapons.can_shoot_foes(view.me, self.reserve);
        let foe = self.foe.filter(|(foe, _)| view.seen.contains(foe));
        let Some(foe) = foe
            .and_then(|(foe, _)| view.body(foe))
            .filter(|_| can_shoot)
        else {
            return false;
        };
        self.note_attack(view, foe);
        !self.attacks_in_vain(view, foe.number)
    }

    /// Notes that the bot has attacked `foe` for a frame more.
    fn note_attack(&mut self, view: &View<'_>, foe: &Body) {
        let new = Stay {
            weapon: view.me.weapon,
            health: foe.health,
            in_vain: 0.0,
        };
        let stay = self.stays.entry(foe.number).or_insert(new);
        #[expect(
            clippy::float_cmp,
            reason = "spec BOT-6.8: any change of the health counts, and of the weapon (BOT-4.33)"
        )]
        if stay.health != foe.health || stay.weapon != new.weapon {
            *stay = new;
        }
        stay.in_vain += view.frametime;
    }

    /// Whether the bot has attacked `foe` with the weapon in hand and done nothing to it (BOT-6.8,
    /// BOT-4.33).
    #[expect(clippy::float_cmp, reason = "the bits of `weapon` are whole numbers")]
    pub(crate) fn attacks_in_vain(&self, view: &View<'_>, foe: usize) -> bool {
        let stay = self.stays.get(&foe);
        stay.is_some_and(|stay| stay.weapon == view.me.weapon && stay.in_vain > MOST_IN_VAIN)
    }

    /// Forgets the foes that it has stayed to shoot at, as each is alive again or another one.
    pub(crate) fn forget_stays(&mut self) {
        self.stays.clear();
    }

    /// Drops the foe that it fights.
    pub(crate) const fn forget_foe(&mut self) {
        self.foe = None;
    }

    /// Picks the foe to fight (BOT-3.5): the nearest that the bot sees. One that turns to a nearer foe
    /// is alert already, so it need not react first.
    pub(crate) fn pick_foe(&mut self, view: &View<'_>) {
        let me = view.me.origin;
        let last = self.foe.filter(|(foe, _)| view.seen.contains(foe));
        let since = match last {
            Some(_) => view.time - ALERT_TIME,
            None => view.time,
        };
        let nearest = view
            .seen
            .iter()
            .filter_map(|&n| view.body(n))
            .map(|body| (body.number, distance(me, body.origin)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(foe, _)| foe);
        self.foe = nearest.map(|foe| match last {
            Some((last, seen_since)) if last == foe => (foe, seen_since),
            Some(_) | None => (foe, since),
        });
    }

    /// Where it aims, pitch and yaw, at the foe it fights (BOT-5.1): the middle of the foe's box
    /// from its eye, off by its error, drawn afresh every half second.
    pub(crate) fn aim_at(&mut self, view: &View<'_>, rng: &mut BotRng) -> Option<[f32; 2]> {
        let (foe, _) = self.foe?;
        let body = view.body(foe)?;
        let [pitch, yaw] = angles_to(eye(view.me), middle(body));
        if view.time - self.error.1 >= ERROR_TIME {
            self.error = (self.aim.draw_error(rng), view.time);
        }
        let [ep, ey] = self.error.0;
        Some([pitch + ep, yaw + ey])
    }

    /// The view turned from where it looks toward `want`, as far as its skill turns it in a frame
    /// (BOT-5.2).
    pub(crate) fn turn_toward(&self, view: &View<'_>, want: [f32; 2]) -> [f32; 2] {
        let [pitch, yaw, _] = view.me.v_angle;
        turned([pitch, yaw], want, self.aim.turn * view.seconds())
    }

    /// The view turned further to the left, for a bot that looks all round, in angles that the game does
    /// not cut down.
    pub(crate) fn turn_left(&self, view: &View<'_>) -> [f32; 3] {
        let [_, yaw, _] = view.me.v_angle;
        let [pitch, yaw] = self
            .turn_toward(view, [0.0, yaw + SIGHT_CONE])
            .map(to_sent_angle);
        [pitch, yaw, 0.0]
    }

    /// The foe that it fights, when the weapon in hand strikes only close by: a bot chases that one
    /// (BOT-6.4).
    pub(crate) fn melee_foe<'a>(&self, view: &View<'a>, weapons: &Weapons) -> Option<&'a Body> {
        let (foe, _) = self.foe?;
        weapons
            .in_hand(view.me)
            .filter(|weapon| weapon.reach == WeaponRange::Melee)?;
        view.body(foe)
    }

    /// Presses the buttons of `cmd`. It fires when the view is on `aim`, where the foe is (BOT-5.3). It
    /// sends one impulse at a time: a menu's choice (BOT-7.3), else the one that drinks a flask
    /// (BOT-10.5), else the one that changes to the weapon `wanted` (BOT-6.2).
    fn press_buttons(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        wanted: Option<&Weapon>,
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
                weapon.has_to_spare(view.me, self.reserve) && !weapon.discharges(view.me)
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
        } else if needs_flask(view.me) {
            Some(IMPULSE_FLASK)
        } else {
            wanted
                .filter(|weapon| !weapon.in_hand(view.me))
                .map(|weapon| weapon.impulse)
        };
        if let Some(impulse) = impulse {
            cmd.impulse = impulse;
            self.impulse_at = view.time;
        }
    }

    /// The move `walk` with the view turned to `target`, a thing that is no foe, such as a button that
    /// works when it is shot. It fires once the view is there (NAV-6.4).
    pub(crate) fn shoot_thing(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        walk: UserCmd,
        target: &Body,
    ) -> UserCmd {
        // It takes its time over what does not move, and does not miss.
        let gun = view.me.origin + Vec3::new(0.0, 0.0, GUN);
        let is_melee =
            weapons.in_hand(view.me).map(|weapon| weapon.reach) == Some(WeaponRange::Melee);
        let point = if is_melee {
            let inside = Vec3::splat(INSIDE);
            gun.max(target.abs.mins() + inside)
                .min(target.abs.maxs() - inside)
        } else {
            middle(target)
        };
        let want = angles_to(gun, point).map(to_sent_angle);
        let [pitch, yaw] = self.turn_toward(view, want);
        let mut cmd = with_view(view.me, walk, [pitch, yaw, 0.0]);
        let far = (point - gun).length();
        let wanted = weapons.against_thing(view.me, far);
        self.press_buttons(view, weapons, wanted, None, &mut cmd);
        // One that bursts it puts away first, when it has another (BOT-6.6).
        let in_hand = weapons.in_hand(view.me);
        let may_fire = in_hand.is_none_or(|weapon| {
            (weapon.blast < far || wanted == Some(weapon)) && !weapon.discharges(view.me)
        });
        if may_fire
            && angle_between(yaw, want[1]).abs() < ON_TARGET
            && angle_between(pitch, want[0]).abs() < ON_TARGET
        {
            cmd.buttons |= ATTACK;
        }
        cmd
    }

    /// The move `walk`, with the foes in `view` fought on the way. The bot looks at the foe and still
    /// moves where `walk` takes it. There are two exceptions:
    ///
    /// - A bot that swims up looks where it goes, as the QuakeC finds the rim that it climbs over by
    ///   that (`CheckWaterJump`).
    /// - A bot with a `target` to shoot at, a thing that is no foe, leaves its foes alone (NAV-6.4).
    pub(crate) fn fight(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        rng: &mut BotRng,
        walk: UserCmd,
        target: Option<&Body>,
    ) -> UserCmd {
        self.pick_foe(view);
        if let Some(target) = target {
            return self.shoot_thing(view, weapons, walk, target);
        }
        let aim = self.aim_at(view, rng);
        let mut cmd = match aim {
            Some(aim) if walk.up <= 0.0 => {
                let [pitch, yaw] = self.turn_toward(view, aim);
                with_view(view.me, walk, [pitch, yaw, 0.0])
            }
            Some(_) | None => walk,
        };
        let wanted = weapons.against_foes(view.me, self.reserve);
        self.press_buttons(view, weapons, wanted, aim, &mut cmd);
        if cmd.buttons & ATTACK != 0
            && let Some(foe) = self.melee_foe(view, weapons)
            && distance(view.me.origin, foe.origin) <= MELEE_REACH
        {
            self.note_attack(view, foe);
        }
        cmd
    }
}

/// `angle` in whole degrees that reach the server as the step nearest to it. `MSG_WriteAngle` cuts an
/// angle down to whole degrees, and those to a step (PHYS-9.6).
fn to_sent_angle(angle: f32) -> f32 {
    let step = CIRCLE / ANGLE_STEPS;
    ((angle.abs() / step).round() * step).ceil().copysign(angle)
}

/// `FL_CHAINED` of `flags2` (`constant.hc`), held by chains: `UseInventoryItem` refuses the
/// flask then.
const FL_CHAINED: u32 = 2048;

/// Whether a Hexen II player `me` should drink a flask (BOT-10.5): it carries one, its health is
/// below half its `max_health`, and it is not held by chains.
fn needs_flask(me: &Body) -> bool {
    match &me.game {
        GameBody::Hexen2(h2) => h2.as_ref(),
        GameBody::Quake | GameBody::QuakeWorld => None,
    }
    .is_some_and(|h2| {
        let chained = u32::try_from(float_to_int(h2.flags2)).is_ok_and(|f| f & FL_CHAINED != 0);
        h2.cnt_h_boost > 0.0 && me.health < h2.max_health / 2.0 && !chained
    })
}

/// `cmd` with the view at `angles`, and its speeds changed so that it still moves the player `me` the
/// same way (BOT-7.4).
fn with_view(me: &Body, cmd: UserCmd, angles: [f32; 3]) -> UserCmd {
    let (forward, right) = me.move_vectors(cmd.angles);
    let way = forward * cmd.forward + right * cmd.side + Vec3::new(0.0, 0.0, cmd.up);
    let (forward, right) = me.move_vectors(angles);
    let level = forward.with_z(0.0);
    let ahead = (way.dot(level) / level.dot(level).max(LEAST_LEVEL)).round();
    UserCmd {
        angles,
        forward: ahead,
        side: way.dot(right).round(),
        up: way.z() - ahead * forward.z(),
        ..cmd
    }
}
