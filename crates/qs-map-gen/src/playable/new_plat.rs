// SPDX-License-Identifier: GPL-3.0-or-later

//! Dissolution of Eternity's plats (`func_new_plat`, the rerelease's `rogue/newplats.qc`), each
//! kind as it moves (BOT-2.5): the places it stops at, what moves it, and the rides it gives.
//!
//! A plat that nothing has moved rests where it spawns, as solid as a wall. One that something
//! fires ([`Moved::Fired`]) is at any of its stops from then on, so a player passes where one of
//! them leaves room and lands on it at each. A `PLAT2` ([`Moved::Touched`]) comes back to where
//! it spawns, so it is solid there and away only while it carries a player: its
//! [`Moved::Touched::away`] bit is held for the moves made from a place on it at its other stop,
//! and never in a state of the search.

use qs_units::{Axis, Vec3};

use super::{
    CLIMB, Chains, Event, FEET, FINE, FOOTING, Ground, HALF, Held, Landing, MOST_STOPS, PLAT_LIP,
    PLAYER_HULL, Pace, Read, Volume,
};

/// `spawnflags` of a `func_new_plat`, its kinds in the order it tests them.
const DN_N_WAIT: u32 = 1;
const PLT_TOGGLE: u32 = 2;
const ELEVATOR: u32 = 4;
/// An elevator drawn at its top floor.
const START_AT_TOP: u32 = 8;
const PLAT2: u32 = 16;
/// How far in from a `PLAT2`'s sides its trigger is (`tmin = self.mins + '25 25 0'`), and the
/// size at most which the trigger is a unit across at its middle (`if (self.size_x <= 50)`).
const TRIGGER_INSET: f32 = 25.0;
const TRIGGER_LEAST: f32 = 50.0;

/// What moves a plat.
#[derive(Clone, Copy, Debug)]
pub(super) enum Moved {
    /// Nothing: it stays where it spawns.
    Never,
    /// Something fires it, and it goes to another of its stops.
    Fired(Held),
    /// A player in its trigger (`PLAT2`), once fired when it has a `targetname`.
    Touched {
        enabled: Option<Held>,
        /// Held while it is away from where it spawns.
        away: Held,
    },
}

/// A `func_new_plat`.
#[derive(Clone, Debug)]
pub(super) struct NewPlat {
    pub(super) model: usize,
    /// Its sides, as `setmodel` gives them.
    pub(super) volume: Volume,
    /// Its model's own sides, at origin 0. `plat2_spawn_inside_trigger` spawns its trigger there
    /// (BOT-2.21): "`trigger = spawn();`", "`tmin = self.mins + '25 25 0';`".
    pub(super) drawn: Volume,
    /// How far above where it is drawn it stops, where it spawns first.
    pub(super) stops: Vec<f32>,
    pub(super) moved: Moved,
}

impl NewPlat {
    /// The plat `r` is, as `func_new_plat` spawns it; `next_bit` gives a bit for each thing that
    /// moves it, `None` when there are none left, and then it never moves.
    pub(super) fn new(
        r: &Read<'_>,
        ground: &Ground<'_>,
        chains: &mut Chains,
        mut next_bit: impl FnMut() -> Option<Held>,
    ) -> Option<Self> {
        let model = r.model?;
        let volume = ground.volume(model)?;
        let drawn = Volume::of_model(ground.bsp, model)?;
        let given = r.float(b"height").unwrap_or(0.0);
        let height = if given == 0.0 {
            volume.bounds.maxs().z() - volume.bounds.mins().z() - PLAT_LIP
        } else {
            given.abs()
        };
        // A height given and above 0 spawns it at its top, as it is drawn; any other, below.
        let two = if given > 0.0 {
            vec![0.0, -height]
        } else {
            vec![-height, 0.0]
        };
        let flags = r.number(b"spawnflags");
        let name = r.text(b"targetname");
        let still = |stops| Self {
            model,
            volume,
            drawn,
            stops,
            moved: Moved::Never,
        };
        let mut fired = |event: Option<Event>| {
            let event = event?;
            let bit = next_bit()?;
            chains.link(
                event,
                Event::Door(bit.0.trailing_zeros().try_into().ok()?),
                Pace::Now,
            );
            Some(bit)
        };
        let plat = if flags & (DN_N_WAIT | PLT_TOGGLE) != 0 {
            // `dn_and_wait_use` moves it only from its top, so one that spawns at its bottom
            // never goes up.
            let event = name
                .map(Event::Name)
                .filter(|_| flags & DN_N_WAIT == 0 || given > 0.0);
            match fired(event) {
                Some(bit) => Self {
                    moved: Moved::Fired(bit),
                    ..still(two)
                },
                None => still(two),
            }
        } else if flags & ELEVATOR != 0 {
            let floors = r.float(b"cnt").unwrap_or(0.0);
            let way = if flags & START_AT_TOP != 0 { -1.0 } else { 1.0 };
            let mut stops = vec![0.0];
            let mut floor = 1.0;
            while floor < floors && stops.len() < MOST_STOPS {
                stops.push(way * height * floor);
                floor += 1.0;
            }
            match fired(name.map(Event::Floor)) {
                Some(bit) => Self {
                    moved: Moved::Fired(bit),
                    ..still(stops)
                },
                None => still(stops),
            }
        } else if flags & PLAT2 != 0 {
            let named = name.is_some();
            let enabled = fired(name.map(Event::Name));
            match (next_bit(), enabled) {
                (Some(away), enabled) if enabled.is_some() || !named => Self {
                    moved: Moved::Touched { enabled, away },
                    ..still(two)
                },
                (Some(_) | None, _) => still(two),
            }
        } else {
            // No kind: it spawns as it is drawn, and nothing moves it.
            still(vec![0.0])
        };
        Some(plat)
    }

    /// Where a player standing on it at the stop `up` from where it is drawn has its origin.
    fn on(&self, up: f32) -> f32 {
        self.volume.bounds.maxs().z() + up + FEET
    }

    /// Whether a player's middle at `at` is over it.
    fn under(&self, at: Vec3) -> bool {
        self.volume.reaches_across(at, 0.0)
    }

    /// The stops it may be at for a player holding `held`.
    fn stops(&self, held: Held) -> &[f32] {
        let (first, rest) = self.stops.split_at(self.stops.len().min(1));
        match self.moved {
            Moved::Fired(bit) if held.has(bit) => &self.stops,
            Moved::Touched { away, .. } if held.has(away) => rest,
            Moved::Never | Moved::Fired(_) | Moved::Touched { .. } => first,
        }
    }

    /// Whether the plat, wherever `held` lets it be, holds the point `at` of the player's hull:
    /// at every stop it may be at, since a player waits for the one that leaves room.
    pub(super) fn blocks(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> bool {
        self.stops(held).iter().all(|up| {
            let mut at = at;
            at[Axis::Z] -= up;
            ground.solid_in(PLAYER_HULL, self.model, at)
        })
    }

    /// Where a player falling from `at` lands on it, if it is under it: the highest stop it may
    /// be at.
    pub(super) fn catches(&self, held: Held, at: Vec3) -> Option<f32> {
        self.stops(held)
            .iter()
            .map(|&up| self.on(up))
            .filter(|&on| self.under(at) && on <= at.z() + FINE)
            .max_by(f32::total_cmp)
    }

    /// Whether a player at `at` stands on it.
    pub(super) fn bears(&self, held: Held, at: Vec3) -> bool {
        self.under(at)
            && self
                .stops(held)
                .iter()
                .any(|&up| (at.z() - self.on(up)).abs() < FINE)
    }

    /// What a player at `at` holding `held` holds while it moves from there: a `PLAT2` is away
    /// from where it spawns when the player stands on it at its other stop, or where it would be
    /// in it.
    pub(super) fn while_at(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> Held {
        match self.moved {
            Moved::Touched { away, .. }
                if self.bears(held.with(away), at) || self.blocks(ground, held, at) =>
            {
                held.with(away)
            }
            Moved::Never | Moved::Fired(_) | Moved::Touched { .. } => held,
        }
    }

    /// Where it carries a player at `at` holding `held`, with a `PLAT2` away as
    /// [`Self::while_at`] says: from the stop it is on to each of its others where the player's
    /// box fits, or, under a `PLAT2` that spawns at its top, onto it at its bottom, where it
    /// comes when the player calls it (`plat2Called`).
    pub(super) fn rides(&self, ground: &Ground<'_>, held: Held, at: Vec3) -> Vec<Landing> {
        // The plat's top is known to a unit (BSP-15.4): the player is let down onto it.
        let arrive = |held: Held, up: f32| {
            let over = at.with_z(self.on(up) + FINE);
            if ground.blocked(held, over) {
                return None;
            }
            ground.ride(&[at, ground.rest(held, over)])
        };
        let mut to = Vec::new();
        match self.moved {
            Moved::Fired(bit) if held.has(bit) && self.bears(held, at) => {
                for &up in &self.stops {
                    if (self.on(up) - at.z()).abs() > FINE {
                        to.extend(arrive(held, up));
                    }
                }
            }
            Moved::Touched { enabled, away }
                if enabled.is_none_or(|bit| held.has(bit)) && self.triggered(at) =>
            {
                let (Some(&rest), Some(&other)) = (self.stops.first(), self.stops.get(1)) else {
                    return to;
                };
                let called = other < rest && (0.0..=CLIMB).contains(&(self.on(other) - at.z()));
                if held.has(away) {
                    if self.bears(held, at) {
                        to.extend(arrive(Held(held.0 & !away.0), rest));
                    }
                } else if self.bears(held, at) || called {
                    to.extend(arrive(held.with(away), other));
                }
            }
            Moved::Never | Moved::Fired(_) | Moved::Touched { .. } => {}
        }
        to
    }

    /// Whether a player at `at` is in a `PLAT2`'s trigger across (`plat2_spawn_inside_trigger`),
    /// by enough that a walker that comes near the place is too.
    pub(super) fn triggered(&self, at: Vec3) -> bool {
        [Axis::X, Axis::Y].into_iter().all(|axis| {
            let (min, max) = (
                self.drawn.bounds.mins()[axis],
                self.drawn.bounds.maxs()[axis],
            );
            let (low, high) = if max - min <= TRIGGER_LEAST {
                let middle = f32::midpoint(min, max);
                (middle, middle + 1.0)
            } else {
                (min + TRIGGER_INSET, max - TRIGGER_INSET)
            };
            (low - HALF + FOOTING..=high + HALF - FOOTING).contains(&at[axis])
        })
    }
}
