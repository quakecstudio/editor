// SPDX-License-Identifier: GPL-3.0-or-later

//! One bot (BOT-3 to BOT-7): what it remembers between frames, and the move it sends in each.
//!
//! [`Mind::decide`] is a whole frame of a bot, from what it sees to its move. Choosing where to go is
//! in [`goal`], fighting is in [`crate::fight`], and what an agent asks of a mind is in [`agent`].

mod agent;
mod goal;

use qc_vm::convert::float_to_int;
use qs_nav::{Goal as Destination, Level, Navigator, Step, TravelFlags, WeaponRange};
use qs_sim::{Body, ClientId, EdictNumber, STEP_HEIGHT, Skill, UserCmd};
use qs_units::Vec3;

use crate::aim::angles_to;
use crate::fight::Fight;
use crate::hunt::Hunt;
use crate::rng::BotRng;
use crate::view::{View, apart};
use crate::weapons::Weapons;
pub use goal::Purpose;
use goal::{Attempt, Goal, LONGEST_ATTEMPT, Routes, walking_time};

/// The button of a move that fires (PHYS-9.6).
pub(crate) const ATTACK: u8 = 1;
/// How fast a bot asks to move, in units a second.
pub(crate) const RUN: f32 = 400.0;
/// How fast, in units a second, a bot that turns to look for a foe asks to swim up, so that it does
/// not sink. While it swims up, its view stays where it looks ([`Fight::fight`]).
const STAY_AFLOAT: f32 = 1.0;
/// How near a foe is, across, that a bot with a blade in hand runs straight at it, twice the
/// blade's reach of 64 (BOT-6.4).
const CHARGE_RANGE: f32 = 128.0;
/// How long, in seconds, a bot that plays stays dead at the least (BOT-3.6).
const RESPAWN_WAIT: f64 = 1.0;

/// One bot, or the player that an agent moves (BOT-3 to BOT-8).
#[derive(Clone, Debug)]
pub struct Mind {
    id: ClientId,
    skill: Skill,
    purpose: Purpose,
    fight: Fight,
    rng: BotRng,
    /// What the bot knows of the level, and its route through it. `None` before its first move there.
    navigator: Option<Navigator>,
    /// Where it is going, and when it chose that.
    goal: Goal,
    chosen_at: f64,
    /// Whether it has come to its goal, or found no way there.
    is_goal_done: bool,
    /// The foe it was chasing when it chose its goal, whether or not it knew a way to it (BOT-6.4).
    chased: Option<EdictNumber>,
    /// The item that it goes for however far, to have something to kill a foe with (BOT-4.32).
    fetched: Option<EdictNumber>,
    /// The items and foes that it has tried to get (BOT-4.26).
    attempts: Vec<Attempt>,
    /// The foes that it has met, when it is there to leave the level or to see all of it.
    hunt: Hunt,
    /// Whether it knows no way on from where it is (BOT-4.28).
    is_stuck: bool,
    /// Whether it pressed fire last frame while dead (BOT-3.3).
    pressed_fire: bool,
    /// When a bot that plays may first press fire since it died (BOT-3.6). `None` while it is alive.
    respawns_at: Option<f64>,
}

impl Mind {
    /// The bot in slot `id`, at `skill`, with random numbers from `seed` (BOT-8.1).
    #[must_use]
    pub fn new(id: ClientId, skill: Skill, seed: u64) -> Self {
        Self {
            id,
            skill,
            purpose: Purpose::Play,
            fight: Fight::new(skill),
            rng: BotRng::new(seed, id),
            navigator: None,
            goal: Goal::Explore,
            chosen_at: f64::NEG_INFINITY,
            is_goal_done: false,
            chased: None,
            fetched: None,
            attempts: Vec::new(),
            hunt: Hunt::default(),
            is_stuck: false,
            pressed_fire: false,
            respawns_at: None,
        }
    }

    /// The bot with a purpose other than [`Purpose::Play`].
    #[must_use]
    pub const fn with_purpose(mut self, purpose: Purpose) -> Self {
        self.set_purpose(purpose);
        self
    }

    /// What the bot knows of the level, `None` before its first move there.
    #[must_use]
    pub const fn navigator(&self) -> Option<&Navigator> {
        self.navigator.as_ref()
    }

    /// What the bot is in the level for.
    #[must_use]
    pub const fn purpose(&self) -> Purpose {
        self.purpose
    }

    /// Changes what the bot is in the level for.
    pub const fn set_purpose(&mut self, purpose: Purpose) {
        self.purpose = purpose;
        self.fight.reserve = purpose.ammo_reserve();
        self.is_stuck = false;
    }

    /// Whether the bot knows no way on from where it is: no way out of the level that it is to leave,
    /// or nothing more to see. The host then sends `kill` for it, as a person who is trapped would
    /// (BOT-4.28).
    #[must_use]
    pub const fn is_stuck(&self) -> bool {
        self.is_stuck
    }

    /// The bot's slot.
    #[must_use]
    pub const fn id(&self) -> ClientId {
        self.id
    }

    /// The bot's skill.
    #[must_use]
    pub const fn skill(&self) -> Skill {
        self.skill
    }

    /// Reads the text of a `centerprint` sent to the bot. When it is a menu, the bot picks a choice at
    /// random and sends it with its next free impulse (BOT-7.3).
    pub fn read_centerprint(&mut self, text: &[u8]) {
        self.fight.read_menu(text, &mut self.rng);
    }

    /// Forgets the level, as the bot is in another one.
    pub(crate) fn forget_level(&mut self) {
        self.navigator = None;
        self.attempts.clear();
        self.hunt = Hunt::default();
        self.fight.forget_stays();
        self.clear_goal();
        self.respawns_at = None;
    }

    /// The game has loaded the same level again, as id's does in single player when the player dies.
    /// The bot still knows the level, and every foe is alive again (BOT-4.30).
    pub fn restart_level(&mut self) {
        self.hunt.restart_level();
        self.fight.forget_stays();
        self.note_death();
        self.respawns_at = None;
        if let Some(navigator) = &mut self.navigator {
            navigator.note_restart();
        }
    }

    /// The bot's move in this frame (BOT-3 to BOT-7). With no `level` to walk about in, it stands
    /// where it is and fights (BOT-7.2).
    pub fn decide(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        level: Option<Level<'_>>,
    ) -> UserCmd {
        if view.me.deadflag != 0.0 {
            return self.respawn(view);
        }
        self.note_alive();
        let known = level.and_then(|level| Some((level, self.take_navigator(level)?)));
        let Some((level, mut navigator)) = known else {
            let still = view.stand_still();
            return self.fight.fight(view, weapons, &mut self.rng, still, None);
        };
        self.fight.pick_foe(view);
        self.note_foes(view);
        let to = self.destination(
            view,
            weapons,
            &mut Routes::Known(level, &mut navigator, TravelFlags::Slime),
        );
        let cmd = if let Some(foe) = self.foe_to_charge(view, weapons) {
            let [_, yaw] = angles_to(view.me.origin, foe.origin);
            let charge = UserCmd {
                angles: [0.0, yaw, 0.0],
                forward: RUN,
                ..UserCmd::default()
            };
            self.fight.fight(view, weapons, &mut self.rng, charge, None)
        } else if self.stays_to_fight(view, weapons)
            && let Some(brake) = navigator.stop(level)
        {
            self.fight.fight(view, weapons, &mut self.rng, brake, None)
        } else {
            self.walk_to(view, weapons, &mut navigator, to, level)
        };
        self.navigator = Some(navigator);
        cmd
    }

    /// Whether a bot that is to leave the level, or to see all of it, stays where it is to shoot at the
    /// foe that it sees (BOT-6.8).
    fn stays_to_fight(&mut self, view: &View<'_>, weapons: &Weapons) -> bool {
        self.purpose != Purpose::Play && self.fight.is_worth_a_stay(view, weapons)
    }

    /// Remembers the foes in view, for a bot that may have to go back and kill them (BOT-4.30).
    fn note_foes(&mut self, view: &View<'_>) {
        if self.purpose == Purpose::Play {
            return;
        }
        let has_one_died = self.hunt.note_foes(view);
        if let Goal::Foe(_) = self.goal {
            self.hunt.add_time(view.frametime);
            if has_one_died {
                self.hunt.note_kill();
            }
        }
    }

    /// The foe to run straight at, with a blade in hand: the bot's goal, once that is close and level
    /// (BOT-6.4).
    fn foe_to_charge<'a>(&self, view: &View<'a>, weapons: &Weapons) -> Option<&'a Body> {
        let foe = self.fight.melee_foe(view, weapons)?;
        let (across, up) = apart(view.me.origin, foe.origin);
        let is_close = across <= CHARGE_RANGE && up.abs() <= STEP_HEIGHT;
        (is_close && self.goal == Goal::Foe(EdictNumber::new(foe.number))).then_some(foe)
    }

    /// The bot's move as it walks to `to` in `level` by the route `navigator` finds, fighting the foes
    /// it sees on the way.
    pub fn walk_to(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        navigator: &mut Navigator,
        to: Destination,
        level: Level<'_>,
    ) -> UserCmd {
        if view.me.deadflag != 0.0 {
            navigator.note_death();
            return self.respawn(view);
        }
        self.note_alive();
        let step = view.next_step(weapons, navigator, to, level);
        let has_no_way_on = self.purpose != Purpose::Play
            && to == self.purpose.default_destination()
            && step == Step::NoRoute;
        let has_hunt =
            has_no_way_on && self.hunt_foe(view, weapons, navigator, level, TravelFlags::Slime);
        self.is_stuck = has_no_way_on && !has_hunt;
        if self.is_stuck {
            // The `kill` that this asks for puts the bot at the start at once, so it never sees itself
            // dead.
            self.drop_plans();
            navigator.note_death();
            return view.stand_still();
        }
        let walk = match step {
            Step::Move(walk) => {
                self.hunt.stop_turning();
                // Before it goes to what it has seen already, it goes back for the foes that it left
                // alive (BOT-4.33).
                if self.purpose != Purpose::Play
                    && self.has_just_chosen(view)
                    && to == self.purpose.default_destination()
                    && navigator.only_goes_to_seen()
                {
                    self.hunt_foe(view, weapons, navigator, level, TravelFlags::Default);
                }
                walk
            }
            Step::Arrived | Step::NoRoute if has_hunt => view.stand_still(),
            Step::Arrived | Step::NoRoute => match self.stop_walking(view, &step) {
                Some(angles) => UserCmd {
                    angles,
                    up: STAY_AFLOAT,
                    ..UserCmd::default()
                },
                None => view.stand_still(),
            },
        };
        let thing = view.thing_to_shoot(navigator);
        self.fight.fight(view, weapons, &mut self.rng, walk, thing)
    }

    /// The bot has come to its goal, or found no way there, as `step` says. A bot that came back for a
    /// foe and does not see it turns all round first: the answer is where it looks as it turns.
    fn stop_walking(&mut self, view: &View<'_>, step: &Step) -> Option<[f32; 3]> {
        let hunted = match (self.purpose, self.goal) {
            (Purpose::Leave | Purpose::SeeAll, Goal::Foe(n)) => Some(n),
            (Purpose::Play, _)
            | (_, Goal::Item(_) | Goal::Friend(_) | Goal::Explore | Goal::Wander(_)) => None,
        };
        // It sees the foe, and fights it from where it is until the time for that is over.
        if hunted.is_some_and(|n| view.seen.contains(&n.index())) {
            return None;
        }
        if let Some(edict) = hunted
            && *step == Step::Arrived
        {
            let [_, yaw, _] = view.me.v_angle;
            if self.hunt.keep_turning(edict, yaw) {
                return Some(self.fight.turn_left(view));
            }
            self.attempts.retain(|attempt| attempt.edict != edict);
            self.hunt.lose(edict);
        }
        self.is_goal_done = true;
        if let Some(edict) = self.goal.edict_to_get() {
            self.avoid(edict, view.time);
        }
        None
    }

    /// Whether the bot has chosen its goal in this frame.
    fn has_just_chosen(&self, view: &View<'_>) -> bool {
        self.chosen_at >= view.time
    }

    /// Makes a foe that the bot left alive its goal: the one it can come to soonest, by a route that
    /// `flags` allow. A bot with nothing to shoot with fetches something first (BOT-4.32).
    /// With none, but one killed since the last time, has `navigator` try again what failed, as a door
    /// may have opened (BOT-4.30). `false` when there is neither.
    fn hunt_foe(
        &mut self,
        view: &View<'_>,
        weapons: &Weapons,
        navigator: &mut Navigator,
        level: Level<'_>,
        flags: TravelFlags,
    ) -> bool {
        let mut foes = self.hunt.living_foes();
        foes.retain(|foe| !self.fight.attacks_in_vain(view, foe.edict.index()));
        self.is_goal_done = false;
        let has_foes = !foes.is_empty();
        let at: Vec<Vec3> = foes.iter().map(|foe| foe.at).collect();
        // A foe that the bot saw only from the air has only the route to the foe itself.
        let seen_from = foes.iter().map(|foe| foe.seen_from.unwrap_or(foe.at));
        let seen_from: Vec<Vec3> = seen_from.collect();
        let to_foes = navigator.route_lengths(level, &at, flags);
        let to_sightings = navigator.route_lengths(level, &seen_from, flags);
        // From where it saw the foe, the bot can only shoot at it.
        let weapon = weapons.against_foes(view.me, self.purpose.ammo_reserve());
        let can_shoot = weapon.map_or_else(
            // A weapon that is not in the table may strike from afar. No weapon at all does not.
            || float_to_int(view.me.weapon) != 0 && weapons.in_hand(view.me).is_none(),
            |weapon| weapon.reach == WeaponRange::Ranged,
        );
        let routes = to_foes.into_iter().zip(to_sightings);
        let foes = foes.into_iter().zip(routes);
        let foes = foes
            .map(|(foe, (to_foe, to_sighting))| (foe, to_foe, to_sighting.filter(|_| can_shoot)));
        let nearest = self.hunt.pick_nearest(foes);
        // With no way on, what it fetches may also open the way to a foe that it cannot come to.
        let goes_for_foe = nearest.is_some() || (has_foes && flags == TravelFlags::Slime);
        let mut routes = Routes::Known(level, navigator, flags);
        if goes_for_foe && self.fetch_item(view, weapons, &mut routes) {
            return true;
        }
        if let Some((foe, length)) = nearest {
            self.goal = Goal::Foe(foe);
            self.chased = Some(foe);
            self.chosen_at = view.time;
            let walking = walking_time(length).min(LONGEST_ATTEMPT);
            self.try_for(foe, LONGEST_ATTEMPT + walking);
            return true;
        }
        let has_killed = self.hunt.take_kill();
        if has_killed {
            navigator.retry_failed();
        }
        has_killed
    }

    /// A dead bot's move: fire released, then pressed, in turn (BOT-3.3). A bot that plays keeps it
    /// released at first (BOT-3.6).
    fn respawn(&mut self, view: &View<'_>) -> UserCmd {
        let is_waiting = self.purpose == Purpose::Play && {
            let rng = &mut self.rng;
            let respawns_at = *self
                .respawns_at
                .get_or_insert_with(|| view.time + RESPAWN_WAIT + f64::from(rng.unit()));
            view.time < respawns_at
        };
        self.pressed_fire = !is_waiting && !self.pressed_fire;
        self.note_death();
        UserCmd {
            buttons: if self.pressed_fire { ATTACK } else { 0 },
            ..view.stand_still()
        }
    }

    /// The bot is alive, and presses fire only to shoot.
    const fn note_alive(&mut self) {
        self.pressed_fire = false;
        self.respawns_at = None;
    }

    /// The bot is dead, and begins again somewhere else.
    fn note_death(&mut self) {
        self.is_stuck = false;
        self.drop_plans();
        if let Some(navigator) = &mut self.navigator {
            navigator.note_death();
        }
    }

    /// Drops the goal and the foe that the bot has.
    fn drop_plans(&mut self) {
        self.clear_goal();
        self.fight.forget_foe();
    }

    /// Takes the navigator out, to put back when the caller is done with it. It is a new one, which
    /// knows nothing, before the bot's first move in `level`. `None` with no player in its slot.
    fn take_navigator(&mut self, level: Level<'_>) -> Option<Navigator> {
        let new = || Some(Navigator::new(level.map, &level.player()?));
        self.navigator.take().or_else(new)
    }
}

#[cfg(test)]
mod tests {
    use qs_sim::ClientId;

    use super::{Goal, Mind, Skill};

    // spec NAV-6.12, BOT-12.6: a player whose level begins again has left off what it was doing, and is
    // no longer without a way on
    #[test]
    fn a_player_begins_its_level_again_with_nothing_in_hand() {
        let mut mind = Mind::new(ClientId::FIRST, Skill::Normal, 1);
        (mind.is_stuck, mind.is_goal_done, mind.chosen_at) = (true, true, 3.0);
        mind.restart_level();
        assert!(!mind.is_stuck() && !mind.is_goal_done);
        assert_eq!(
            (mind.goal, mind.chosen_at),
            (Goal::Explore, f64::NEG_INFINITY)
        );
    }
}
