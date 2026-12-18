// SPDX-License-Identifier: GPL-3.0-or-later

//! What a level is filled with: monsters that get harder the further a room is from the
//! start, a weapon now and then, and ammunition, health and armour between. The classnames
//! are the game's, its [`Roster`]: id's (`qcc/v101qc`: each monster's file and `items.qc`) or
//! Raven's for Hexen II (uHexen2's `gamecode/hc/h2`, H2-30.2 to H2-30.6); only those the
//! game defines are placed.

use crate::mass::Point;
use crate::rng::Rng;
use crate::rooms::STAND;
use crate::{Classes, DOOR, KEY, TORCH, mission};

/// The monsters of the first third of a level, of its middle, and of its end.
const EASY: &[&str] = &["monster_army", "monster_dog", "monster_knight"];
const MIDDLE: &[&str] = &["monster_enforcer", "monster_ogre", "monster_wizard"];
const HARD: &[&str] = &["monster_hell_knight", "monster_demon1", "monster_shambler"];
/// Hexen II's, by the health each spawn function gives (H2-30.2): the small yellow spider (30),
/// the fire imp (75) and the archer (80); the ice imp (100), the skull wizard (150) and the
/// mummy (200); the black scorpion (200), the medusa (250) and the werepanther (400).
const H2_EASY: &[&str] = &[
    "monster_spider_yellow_small",
    "monster_imp_fire",
    "monster_archer",
];
const H2_MIDDLE: &[&str] = &["monster_imp_ice", "monster_skull_wizard", "monster_mummy"];
const H2_HARD: &[&str] = &[
    "monster_scorpion_black",
    "monster_medusa",
    "monster_werepanther",
];
/// The parts a level's depth is cut in for its monsters.
const TIERS: usize = 3;

/// The weapons of a level, in the order they are found.
const WEAPONS: &[&str] = &[
    "weapon_supershotgun",
    "weapon_nailgun",
    "weapon_grenadelauncher",
    "weapon_supernailgun",
    "weapon_rocketlauncher",
];
/// Hexen II's (H2-30.3): each class's second and third weapon, `wp_weapon2` and `wp_weapon3`
/// (`wp_art.hc`); the fourth comes in two pieces and is not placed.
const H2_WEAPONS: &[&str] = &["wp_weapon2", "wp_weapon3"];
/// The weapons come this many rooms apart: the first is due one room from the start.
const ROOMS_A_WEAPON: usize = 2;

/// The weapons a level has handed out, in [`WEAPONS`]' order: the next is due in a room as
/// deep as its turn, and waits for the next room with a free place when the one it is due in,
/// such as a junction, has none.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Armoury {
    given: usize,
}

impl Armoury {
    /// Whether the next weapon is due in a room at `depth`.
    fn due(self, depth: Depth) -> bool {
        self.given.saturating_mul(ROOMS_A_WEAPON).saturating_add(1) <= depth.rooms
    }
}

/// What lies about a level. `item_health` and the ammunition are boxes from their origin to
/// `(32 32 32)` (`items.qc`); the armour is one around its origin.
const SUPPLIES: &[Supply] = &[
    Supply::cornered("item_health"),
    Supply::cornered("item_shells"),
    Supply::cornered("item_health"),
    Supply::cornered("item_spikes"),
    Supply::centred("item_armor1"),
    Supply::cornered("item_rockets"),
];
/// Hexen II's (H2-30.3): health, mana and armour, every one about its origin, `(-8 -8 -45) (8 8 20)`
/// (`items.hc`), and dropped to the floor as a point (`PlaceItem`, `HULL_POINT`).
const H2_SUPPLIES: &[Supply] = &[
    Supply::centred("item_health"),
    Supply::centred("item_mana_green"),
    Supply::centred("item_health"),
    Supply::centred("item_mana_blue"),
    Supply::centred("item_armor_amulet"),
    Supply::centred("item_mana_both"),
];
/// Half the width of an item whose origin is its corner.
pub(crate) const CORNERED_HALF: f64 = 16.0;

/// The most monsters a room holds, and how many more rooms from the start add one.
const MOST_MONSTERS: usize = 5;
const ROOMS_A_MONSTER: usize = 2;

/// Where an item's origin is on its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// Its lowest corner.
    Corner,
    /// The middle of its foot.
    Centre,
}

/// Something that lies about.
#[derive(Clone, Copy, Debug)]
struct Supply {
    classname: &'static str,
    origin: Origin,
}

impl Supply {
    /// One whose origin is its corner.
    const fn cornered(classname: &'static str) -> Self {
        Self {
            classname,
            origin: Origin::Corner,
        }
    }

    /// One whose origin is the middle of its foot.
    const fn centred(classname: &'static str) -> Self {
        Self {
            classname,
            origin: Origin::Centre,
        }
    }

    /// The origin that puts its middle over `spot`.
    fn origin_over(self, [x, y, z]: Point) -> Point {
        match self.origin {
            Origin::Corner => [x - CORNERED_HALF, y - CORNERED_HALF, z],
            Origin::Centre => [x, y, z],
        }
    }
}

/// One thing placed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    /// Its classname.
    pub(crate) classname: &'static str,
    /// Its origin.
    pub(crate) origin: Point,
}

/// What a room is given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Filled {
    /// Its monsters.
    pub(crate) monsters: Vec<Placed>,
    /// Its items.
    pub(crate) items: Vec<Placed>,
}

/// Whose classes a level is filled with (H2-30.2 to H2-30.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Roster {
    /// id's Quake's.
    #[default]
    Quake,
    /// Raven's Hexen II's.
    Hexen2,
}

/// A secret room's reward: its classname, its keys, and whether its origin is its corner.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reward {
    /// Its classname.
    pub(crate) classname: &'static str,
    /// Its keys.
    pub(crate) pairs: &'static [(&'static str, &'static str)],
    /// Where its origin is on its box.
    origin: Origin,
}

impl Reward {
    /// Its origin in the room whose player stands at `stand`: a box from its corner on the
    /// floor, or one about its origin at the player's height, which drops to the floor.
    pub(crate) fn origin_at(self, [x, y, z]: Point) -> Point {
        match self.origin {
            Origin::Corner => [x - CORNERED_HALF, y - CORNERED_HALF, z - STAND],
            Origin::Centre => [x, y, z],
        }
    }
}

impl Roster {
    /// The world's key the game reads a level's title from: Quake's `message` (MAP-6.5);
    /// Hexen II's `netname`, as its `message` is a line of `strings.txt` by number (H2-13.5).
    pub const fn title_key(self) -> &'static str {
        match self {
            Self::Quake => "message",
            Self::Hexen2 => "netname",
        }
    }

    /// The monsters of the first third of a level, of its middle and of its end.
    pub(crate) const fn tiers(self) -> [&'static [&'static str]; TIERS] {
        match self {
            Self::Quake => [EASY, MIDDLE, HARD],
            Self::Hexen2 => [H2_EASY, H2_MIDDLE, H2_HARD],
        }
    }

    /// The weapons, in the order they are found.
    const fn weapons(self) -> &'static [&'static str] {
        match self {
            Self::Quake => WEAPONS,
            Self::Hexen2 => H2_WEAPONS,
        }
    }

    /// The keys a locked door may need (H2-30.5): Quake's silver and gold (`items.qc`); none in
    /// Hexen II, whose doors are locked by puzzle pieces and whose code defines no `item_key1`
    /// or `item_key2`.
    const fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Quake => &[KEY, mission::GOLD_KEY],
            Self::Hexen2 => &[],
        }
    }

    /// What lies about.
    const fn supplies(self) -> &'static [Supply] {
        match self {
            Self::Quake => SUPPLIES,
            Self::Hexen2 => H2_SUPPLIES,
        }
    }

    /// A secret room's reward (H2-30.4): Quake's megahealth, `item_health` with `H_MEGA` 2 (`items.qc`),
    /// a box from its origin; Hexen II's Tome of Power, `art_tomeofpower` (`artifact.hc`), about
    /// its origin, its `item_megahealth` having no model (`//rj setmodel(...)`).
    pub(crate) const fn reward(self) -> Reward {
        match self {
            Self::Quake => Reward {
                classname: "item_health",
                pairs: &[("spawnflags", "2")],
                origin: Origin::Corner,
            },
            Self::Hexen2 => Reward {
                classname: "art_tomeofpower",
                pairs: &[],
                origin: Origin::Centre,
            },
        }
    }
}

/// Where a room is in its level.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Depth {
    /// How many rooms from the start it is; the start is 0.
    pub(crate) rooms: usize,
    /// The most any room of the level is.
    pub(crate) deepest: usize,
}

impl Classes {
    /// Every classname a level of `roster`'s may place, for a caller to find which the game
    /// defines.
    pub fn wanted(roster: Roster) -> impl Iterator<Item = &'static str> {
        let [easy, middle, hard] = roster.tiers();
        [easy, middle, hard, roster.weapons()]
            .into_iter()
            .flatten()
            .copied()
            .chain(roster.supplies().iter().map(|supply| supply.classname))
            .chain([roster.reward().classname])
            .chain(roster.keys().iter().copied())
            .chain([TORCH, DOOR, crate::PLAT])
            .chain([
                mission::BUTTON,
                mission::COUNTER,
                mission::SECRET_DOOR,
                mission::SECRET,
                mission::TELEPORT,
                mission::DESTINATION,
            ])
    }

    /// Those of `wanted` the game defines.
    fn of(&self, wanted: &[&'static str]) -> Vec<&'static str> {
        wanted
            .iter()
            .copied()
            .filter(|name| self.has(name))
            .collect()
    }

    /// `roster`'s monsters for a room at `depth`: the easy ones first, the hard ones last, and
    /// whatever the game defines when it has none of that part's.
    fn monsters(&self, roster: Roster, depth: Depth) -> Vec<&'static str> {
        let [easy, middle, hard] = roster.tiers();
        let part = depth
            .rooms
            .saturating_mul(TIERS)
            .checked_div(depth.deepest.saturating_add(1))
            .unwrap_or(0);
        let mut wanted = match part {
            0 => easy.to_vec(),
            1 => [easy, middle].concat(),
            _ => [middle, hard].concat(),
        };
        if self.of(&wanted).is_empty() {
            wanted = [easy, middle, hard].concat();
        }
        self.of(&wanted)
    }

    /// A monster for a room at `depth`, when the game has any: an arena's guard when its
    /// places to stand ran out before a monster was put in one.
    pub(crate) fn guard(
        &self,
        roster: Roster,
        depth: Depth,
        rng: &mut Rng,
    ) -> Option<&'static str> {
        rng.pick(&self.monsters(roster, depth)).copied()
    }

    /// Fills a room at `depth` whose free places are `spots` with `roster`'s classes: an item in
    /// each room, the next weapon of `armoury` when it is due and the room hands out weapons, and
    /// monsters in every room but the first.
    pub(crate) fn fill(
        &self,
        roster: Roster,
        depth: Depth,
        spots: &[Point],
        armoury: Option<&mut Armoury>,
        rng: &mut Rng,
    ) -> Filled {
        let mut spots = spots.to_vec();
        rng.shuffle(&mut spots);
        let mut filled = Filled::default();
        let supplies: Vec<Supply> = roster
            .supplies()
            .iter()
            .copied()
            .filter(|supply| self.has(supply.classname))
            .collect();
        if let (Some(supply), Some(spot)) = (rng.pick(&supplies), spots.pop()) {
            filled.items.push(Placed {
                classname: supply.classname,
                origin: supply.origin_over(spot),
            });
        }
        let weapons = self.of(roster.weapons());
        if let Some(armoury) = armoury
            && armoury.due(depth)
            && let Some(&classname) = weapons.get(armoury.given)
            && let Some(origin) = spots.pop()
        {
            filled.items.push(Placed { classname, origin });
            armoury.given = armoury.given.saturating_add(1);
        }
        if depth.rooms == 0 {
            return filled;
        }
        let monsters = self.monsters(roster, depth);
        let wanted = depth
            .rooms
            .checked_div(ROOMS_A_MONSTER)
            .unwrap_or(0)
            .saturating_add(1)
            .saturating_add(rng.below(2))
            .min(MOST_MONSTERS);
        for _ in 0..wanted {
            let (Some(&classname), Some(origin)) = (rng.pick(&monsters), spots.pop()) else {
                break;
            };
            filled.monsters.push(Placed { classname, origin });
        }
        filled
    }
}
