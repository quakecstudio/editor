// SPDX-License-Identifier: GPL-3.0-or-later

//! What a bot sees (BOT-3): the players, monsters and items around it, which of them are its foes, and
//! where they stand.

use qc_progs::Progs;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_nav::{Goal as Destination, Level, Navigator, Step, WeaponRange};
use qs_sim::collision::Collision;
use qs_sim::{Body, EdictNumber, PLAYER_FEET, UserCmd, World, WorldError};
use qs_units::Vec3;

use crate::aim::{angle_between, angles_to};
use crate::weapons::Weapons;

/// How far a bot sees, and how far to either side of where it looks (BOT-3.4).
pub(crate) const SIGHT_RANGE: f32 = 2048.0;
pub(crate) const SIGHT_CONE: f32 = 90.0;

/// `FL_CLIENT` and `FL_MONSTER` (`defs.qc`).
const FL_CLIENT: u32 = 8;
pub(crate) const FL_MONSTER: u32 = 32;

/// Which kind of game a bot plays, from the `deathmatch` and `teamplay` settings (BOT-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `deathmatch` is not 0: every other player is a foe.
    Deathmatch,
    /// `deathmatch` and `teamplay` are not 0: every player not on the bot's own team is a foe.
    Teamplay,
    /// Coop or single player: monsters are foes and players friends.
    Coop,
}

impl Mode {
    /// The kind of game `world` plays, from its `coop`, `deathmatch` and `teamplay` settings (BOT-3.1).
    #[must_use]
    pub fn of(world: &World) -> Self {
        let on = |name| world.setting(name).is_some_and(|value| value != 0.0);
        // FTE leaves `deathmatch` on for a coop level, and plays coop (FTEBI-49.2).
        if on("coop") || !on("deathmatch") {
            Self::Coop
        } else if on("teamplay") {
            Self::Teamplay
        } else {
            Self::Deathmatch
        }
    }

    /// Whether `body` is a foe of `me` in this kind of game (BOT-3.1).
    #[must_use]
    pub fn is_foe(self, me: &Body, body: &Body) -> bool {
        if body.number == me.number || !alive(body) {
            return false;
        }
        let rival = is_client(body) && body.modelindex != 0.0;
        match self {
            Self::Deathmatch => rival,
            Self::Teamplay => rival && !me.team.is_with(&body.team),
            Self::Coop => has_flag(body, FL_MONSTER) && body.takedamage != 0.0,
        }
    }

    /// The foes among `bodies` that `me` sees in this kind of game (BOT-3.4): within its sight,
    /// and the line from its eye to the middle of the foe's box meets nothing before the foe.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a line of sight stops the engine.
    pub fn foes_seen(
        self,
        world: &mut World,
        progs: &Progs<'_>,
        me: &Body,
        bodies: &[Body],
    ) -> Result<Vec<usize>, WorldError> {
        let mut seen = Vec::new();
        for body in bodies.iter().filter(|b| self.is_foe(me, b)) {
            let Some((from, to)) = in_sight(me, body) else {
                continue;
            };
            let hit = world.trace_line_past(progs, from, to, me.number)?;
            let met = hit.edict.map(|e| e.index());
            if hit.point.is_none() || met == Some(body.number) {
                seen.push(body.number);
            }
        }
        Ok(seen)
    }
}

/// What a bot sees in a frame (BOT-1.6, BOT-3.4).
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// Its own edict.
    pub me: &'a Body,
    /// Every edict in use.
    pub bodies: &'a [Body],
    /// The shapes of the brush models among them.
    pub collision: &'a Collision,
    /// The foes it sees, by edict number.
    pub seen: &'a [usize],
    /// The kind of game.
    pub mode: Mode,
    /// The server's time, in seconds.
    pub time: f64,
    /// The frame's length, in seconds.
    pub frametime: f64,
}

impl<'a> View<'a> {
    /// The frame's length as an `f32`.
    pub(crate) fn seconds(&self) -> f32 {
        double_to_float(self.frametime)
    }

    /// The edict `number`, when it is in use.
    pub(crate) fn body(&self, number: usize) -> Option<&'a Body> {
        self.bodies.iter().find(|body| body.number == number)
    }

    /// Whether the item `edict` is still there and the bot needs it.
    pub(crate) fn needs_item(&self, edict: EdictNumber, weapons: &Weapons) -> bool {
        let item = self.body(edict.index());
        item.is_some_and(|item| weapons.item_need(self.me, item) > 0.0)
    }

    /// The nearest other player that is alive (BOT-3.1).
    pub(crate) fn nearest_friend(&self) -> Option<&'a Body> {
        let me = self.me;
        self.bodies
            .iter()
            .filter(|b| b.number != me.number && is_client(b) && alive(b))
            .min_by(|a, b| distance(me.origin, a.origin).total_cmp(&distance(me.origin, b.origin)))
    }

    /// A move that stands still and looks where the bot looks now.
    pub(crate) fn stand_still(&self) -> UserCmd {
        UserCmd {
            angles: self.me.v_angle,
            ..UserCmd::default()
        }
    }

    /// The next step to `to` in `level`, as `navigator` finds it. On the way the bot may have to shoot
    /// at a button, so the navigator is told whether the best of its `weapons` strikes from afar.
    pub(crate) fn next_step(
        &self,
        weapons: &Weapons,
        navigator: &mut Navigator,
        to: Destination,
        level: Level<'_>,
    ) -> Step {
        let best = weapons.best(self.me);
        navigator.set_weapon_range(best.map_or(WeaponRange::Ranged, |weapon| weapon.reach));
        navigator.step(level, to)
    }

    /// The thing that `navigator` wants shot at now, such as a button, if any (NAV-6.4).
    pub(crate) fn thing_to_shoot(&self, navigator: &Navigator) -> Option<&'a Body> {
        self.body(navigator.target()?.index())
    }
}

/// How far apart `a` and `b` are across, and up or down.
pub(crate) fn apart(a: Vec3, b: Vec3) -> (f32, f32) {
    let [x, y, z] = (b - a).get();
    (x.hypot(y), z)
}

/// The middle of `body`'s box.
pub(crate) fn middle(body: &Body) -> Vec3 {
    body.abs.mins().midpoint(body.abs.maxs())
}

/// Where `body` stands as `qs-nav` has a player's place (NAV-3.1): its feet, `absmin` and the
/// margin `SV_LinkEdict` took off it, and [`PLAYER_FEET`] above them, a Quake player's origin.
#[must_use]
pub fn standing(body: &Body) -> Vec3 {
    body.origin
        .with_z(body.abs.mins().z() + Body::LINK_MARGIN + PLAYER_FEET)
}

/// `body`'s eye.
pub(crate) fn eye(body: &Body) -> Vec3 {
    body.origin + body.view_ofs
}

/// How far apart two points are.
pub(crate) fn distance(a: Vec3, b: Vec3) -> f32 {
    let (across, up) = apart(a, b);
    across.hypot(up)
}

/// Whether `body`'s `flags` hold `flag`.
pub(crate) fn has_flag(body: &Body, flag: u32) -> bool {
    u32::try_from(float_to_int(body.flags)).is_ok_and(|flags| flags & flag != 0)
}

/// Whether `body` is a client.
#[must_use]
pub(crate) fn is_client(body: &Body) -> bool {
    has_flag(body, FL_CLIENT)
}

/// Whether `body` is alive (BOT-3.1).
#[must_use]
pub(crate) fn alive(body: &Body) -> bool {
    body.deadflag == 0.0 && body.health > 0.0
}

/// Whether `body` is where `me` could see it (BOT-3.4), before the line to it is traced: in
/// range and within the cone of where it looks; and the two ends of that line.
#[must_use]
pub(crate) fn in_sight(me: &Body, body: &Body) -> Option<(Vec3, Vec3)> {
    let from = eye(me);
    let to = middle(body);
    if distance(from, to) > SIGHT_RANGE {
        return None;
    }
    let [_, yaw] = angles_to(from, to);
    (angle_between(me.v_angle[1], yaw).abs() <= SIGHT_CONE).then_some((from, to))
}
