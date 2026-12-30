// SPDX-License-Identifier: GPL-3.0-or-later

//! What a level is filled with: monsters that get harder the further a room is from the
//! start, a weapon now and then, and ammunition, health and armour between. The classnames
//! are the game's, its [`Roster`]: id's (`qcc/v101qc`: each monster's file and `items.qc`) or
//! Raven's for Hexen II (uHexen2's `gamecode/hc/h2`, H2-30.2 to H2-30.6); only those the
//! game defines are placed.

use crate::DBounds;
use crate::rng::Rng;
use crate::rooms::STAND;
use crate::{Classes, DOOR, KEY, TORCH, mission};
use qs_units::DVec3;

/// The monsters of the first third of a level, of its middle, and of its end, each as often
/// as its share of id1's monsters has it (`docs/level-study.md`, "Monsters on normal, by
/// class"): grunts and knights 7% each, dogs 2%; ogres 20%, scrags 10%, spawn 4%, enforcers
/// 3%; fiends 10%, death knights 9%, shamblers and vores 3% each. Zombies, 19% of id1's, are
/// left out: only a grenade or a rocket keeps one down, and an arena's door waits for its
/// monsters to die.
const EASY: &[&str] = &[
    "monster_army",
    "monster_army",
    "monster_army",
    "monster_knight",
    "monster_knight",
    "monster_knight",
    "monster_dog",
];
const MIDDLE: &[&str] = &[
    "monster_ogre",
    "monster_ogre",
    "monster_ogre",
    "monster_ogre",
    "monster_wizard",
    "monster_wizard",
    "monster_tarbaby",
    "monster_enforcer",
];
const HARD: &[&str] = &[
    "monster_demon1",
    "monster_demon1",
    "monster_demon1",
    "monster_hell_knight",
    "monster_hell_knight",
    "monster_hell_knight",
    "monster_shambler",
    "monster_shalrath",
];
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

/// The most monsters a room holds on Hard, the least one past the start holds, and how many
/// more rooms from the start add one. id1's levels have 56 monsters on Hard over 10 rooms
/// (`docs/level-study.md`, "monsters on hard" and "rooms"), so a room deep in a level holds
/// as many as its places to stand allow.
const MOST_MONSTERS: usize = 8;
const LEAST_MONSTERS: usize = 3;
const ROOMS_A_MONSTER: usize = 1;

/// The skills a monster is spawned on (EDICT-8.4, H2-13.8): the game frees one whose
/// `spawnflags` has the flag of the skill played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skills {
    /// Easy, Normal and Hard.
    Every,
    /// Normal and Hard: not Easy.
    NotEasy,
    /// Hard alone: neither Easy nor Normal.
    HardOnly,
}

/// The share of a room's monsters, in hundredths, spawned on every skill, and the share spawned
/// on Normal and on Hard. id1's Easy has 46% of its Hard's monsters, and its Normal 42 of 56,
/// 75% (`docs/level-study.md`, "easy's monsters against hard's", "monsters on normal" and
/// "monsters on hard").
const ON_EASY: usize = 46;
const ON_NORMAL: usize = 75;
/// What a share is out of.
const HUNDREDTHS: usize = 100;
/// Quake's `SPAWNFLAG_NOT_EASY` and `SPAWNFLAG_NOT_MEDIUM` (EDICT-8.4), and Hexen II's
/// (H2-13.8).
const NOT_EASY: u32 = 256;
const NOT_MEDIUM: u32 = 512;
const H2_NOT_EASY: u32 = 0x1000;
const H2_NOT_MEDIUM: u32 = 0x2000;

impl Skills {
    /// Whether it is on Normal.
    pub(crate) const fn on_normal(self) -> bool {
        match self {
            Self::Every | Self::NotEasy => true,
            Self::HardOnly => false,
        }
    }

    /// Its `spawnflags` in `roster`'s game.
    pub(crate) const fn flags(self, roster: Roster) -> u32 {
        let [not_easy, not_normal] = roster.skill_flags();
        match self {
            Self::Every => 0,
            Self::NotEasy => not_easy,
            Self::HardOnly => not_easy | not_normal,
        }
    }
}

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
    fn origin_over(self, at: DVec3) -> DVec3 {
        let [x, y, z] = at.get();
        match self.origin {
            Origin::Corner => DVec3::new(x - CORNERED_HALF, y - CORNERED_HALF, z),
            Origin::Centre => DVec3::new(x, y, z),
        }
    }
}

/// One thing placed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    /// Its classname.
    pub(crate) classname: &'static str,
    /// Its origin.
    pub(crate) origin: DVec3,
    /// The skills it is on.
    pub(crate) skills: Skills,
}

/// The monsters a level has placed so far, for the skills of the next.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Muster {
    placed: usize,
}

impl Muster {
    /// The skills of the next monster placed, in the shares [`ON_EASY`] and [`ON_NORMAL`]
    /// give: each monster steps [`ON_EASY`] hundredths round a circle of a hundred, so every
    /// run of monsters is spread over the three as evenly as the level as a whole.
    pub(crate) fn next(&mut self) -> Skills {
        let at = self
            .placed
            .wrapping_mul(ON_EASY)
            .checked_rem(HUNDREDTHS)
            .unwrap_or(0);
        self.placed = self.placed.saturating_add(1);
        if at < ON_EASY {
            Skills::Every
        } else if at < ON_NORMAL {
            Skills::NotEasy
        } else {
            Skills::HardOnly
        }
    }
}

/// The items a room is given for each of its monsters on Normal, in tenths. With a supply in
/// each level passage, a level comes to about id1's 13 (`docs/level-study.md`, "items for each
/// monster, in tenths"). A room gives only as many as it has free places for.
const ITEMS_A_MONSTER: usize = 9;
/// How far from a monster, toward the nearest other place of its room, an item stands when its
/// room has no free place left: clear of a box as large as the largest hull's, 32 from its middle
/// (WORLD-1.2), and of the item's own, 32 across. Toward a place, not the room's middle: a room's
/// middle may be a pit, a lake or a column, and the way between two places on one floor is
/// floor.
const BESIDE: f64 = 64.0;
/// Half the width of an item's box, 32 across.
const ITEM_HALF: f64 = 16.0;
/// How far the box that looks for floor under an item reaches each way, and down.
const UNDERFOOT: f64 = 4.0;
/// How much nearer than [`BESIDE`] another monster may be, and how far apart two heights on one
/// floor, for rounding.
const CLEARANCE: f64 = 0.5;
const TENTHS: usize = 10;

/// What a room is given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Filled {
    /// Its monsters.
    pub(crate) monsters: Vec<Placed>,
    /// Its items.
    pub(crate) items: Vec<Placed>,
}

/// A room's floor as it is filled: its free places, and whether a box is clear of its rock and
/// its solids there.
pub(crate) struct Floor<'a> {
    /// Its free places.
    pub(crate) spots: &'a [DVec3],
    /// Whether a box is clear.
    pub(crate) clear: &'a dyn Fn(&DBounds) -> bool,
}

impl Floor<'_> {
    /// The space an item over `spot` takes: [`ITEM_HALF`] each way across the floor, and from
    /// the floor up as high as a spot is over it.
    fn item_space(at: DVec3) -> DBounds {
        let [x, y, z] = at.get();
        DBounds::new(
            DVec3::new(x - ITEM_HALF, y - ITEM_HALF, z - STAND),
            DVec3::new(x + ITEM_HALF, y + ITEM_HALF, z + STAND),
        )
    }

    /// A thin box just under the floor at the middle of the item over `spot`: in rock or a
    /// solid where there is floor under it, empty over a pit.
    fn underfoot(at: DVec3) -> DBounds {
        let [x, y, z] = at.get();
        DBounds::new(
            DVec3::new(x - UNDERFOOT, y - UNDERFOOT, z - STAND - UNDERFOOT),
            DVec3::new(x + UNDERFOOT, y + UNDERFOOT, z - STAND - UNDERFOOT / 2.0),
        )
    }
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
    pub(crate) fn origin_at(self, at: DVec3) -> DVec3 {
        let [x, y, z] = at.get();
        match self.origin {
            Origin::Corner => DVec3::new(x - CORNERED_HALF, y - CORNERED_HALF, z - STAND),
            Origin::Centre => DVec3::new(x, y, z),
        }
    }
}

/// The first of id's music tracks on its CD, and how many there are.
const FIRST_TRACK: usize = 2;
const TRACKS: usize = 10;
/// The songs every edition of Hexen II has (H2-30.8).
const HEXEN2_SONGS: [&str; 3] = ["casa1", "casa2", "egyp3"];

impl Roster {
    /// The world's key the game reads a level's music from, and a value of it: Quake's `sounds`,
    /// the CD track the server sends (`svc_cdtrack`); Hexen II's `MIDI`, a song (H2-30.8). Both
    /// take one number from `rng`.
    pub(crate) fn music(self, rng: &mut Rng) -> (&'static str, String) {
        match self {
            Self::Quake => (
                "sounds",
                FIRST_TRACK.saturating_add(rng.below(TRACKS)).to_string(),
            ),
            Self::Hexen2 => {
                let song = HEXEN2_SONGS
                    .get(rng.below(HEXEN2_SONGS.len()))
                    .copied()
                    .unwrap_or_default();
                ("MIDI", song.to_owned())
            }
        }
    }

    /// The world's key the game reads a level's title from: Quake's `message` (MAP-6.5);
    /// Hexen II's `netname`, as its `message` is a line of `strings.txt` by number (H2-13.5).
    pub const fn title_key(self) -> &'static str {
        match self {
            Self::Quake => "message",
            Self::Hexen2 => "netname",
        }
    }

    /// The `spawnflags` that keep an entity off Easy and off Normal: Quake's
    /// `SPAWNFLAG_NOT_EASY` 256 and `SPAWNFLAG_NOT_MEDIUM` 512 (EDICT-8.4), Hexen II's 0x1000
    /// and 0x2000 (H2-13.8).
    const fn skill_flags(self) -> [u32; 2] {
        match self {
            Self::Quake => [NOT_EASY, NOT_MEDIUM],
            Self::Hexen2 => [H2_NOT_EASY, H2_NOT_MEDIUM],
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
            1 => middle.to_vec(),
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

    /// One of `roster`'s supplies the game defines, lying over `spot`; `None` when it has none.
    pub(crate) fn supply(&self, roster: Roster, spot: DVec3, rng: &mut Rng) -> Option<Placed> {
        let supplies: Vec<Supply> = roster
            .supplies()
            .iter()
            .copied()
            .filter(|supply| self.has(supply.classname))
            .collect();
        rng.pick(&supplies).map(|supply| Placed {
            classname: supply.classname,
            origin: supply.origin_over(spot),
            skills: Skills::Every,
        })
    }

    /// Fills a room at `depth` on `floor` with `roster`'s classes: an item in
    /// each room, the next weapon of `armoury` when it is due and the room hands out weapons, and
    /// monsters in every room but the first.
    pub(crate) fn fill(
        &self,
        roster: Roster,
        depth: Depth,
        floor: &Floor<'_>,
        armoury: Option<&mut Armoury>,
        muster: &mut Muster,
        rng: &mut Rng,
    ) -> Filled {
        let mut spots = floor.spots.to_vec();
        rng.shuffle(&mut spots);
        let mut filled = Filled::default();
        if let Some(spot) = spots.pop()
            && let Some(item) = self.supply(roster, spot, rng)
        {
            filled.items.push(item);
        }
        let weapons = self.of(roster.weapons());
        if let Some(armoury) = armoury
            && armoury.due(depth)
            && let Some(&classname) = weapons.get(armoury.given)
            && let Some(origin) = spots.pop()
        {
            filled.items.push(Placed {
                classname,
                origin,
                skills: Skills::Every,
            });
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
            .saturating_add(LEAST_MONSTERS)
            .saturating_add(rng.below(2))
            .min(MOST_MONSTERS);
        for _ in 0..wanted {
            let (Some(&classname), Some(origin)) = (rng.pick(&monsters), spots.pop()) else {
                break;
            };
            filled.monsters.push(Placed {
                classname,
                origin,
                skills: muster.next(),
            });
        }
        let on_normal = (filled.monsters.iter())
            .filter(|monster| monster.skills.on_normal())
            .count();
        let items = on_normal.saturating_mul(ITEMS_A_MONSTER).div_ceil(TENTHS);
        // Never where a monster stands: an item whose drop to the floor starts inside a
        // monster's box is removed (`PlaceItem`, `droptofloor`; WORLD-7.4, WORLD-8.5). So on
        // free spots, then beside monsters, [`BESIDE`] toward the nearest other place on the
        // monster's floor.
        let wanted = items.saturating_sub(filled.items.len());
        let at = spots.len().saturating_sub(wanted);
        // Clear of every monster, not only the one it stands beside, and of the room's solids.
        let clear = |spot: &DVec3| {
            (filled.monsters.iter()).all(|monster| {
                let [x, y, _] = monster.origin.get();
                (spot.x() - x).hypot(spot.y() - y) >= BESIDE - CLEARANCE
            }) && (floor.clear)(&Floor::item_space(*spot))
                && !(floor.clear)(&Floor::underfoot(*spot))
        };
        let beside: Vec<DVec3> = (filled.monsters.iter())
            .filter_map(|monster| {
                let [x, y, z] = monster.origin.get();
                let mut toward: Vec<(f64, [f64; 2])> = (floor.spots.iter())
                    .filter(|spot| (spot.z() - z).abs() < CLEARANCE)
                    .map(|spot| [spot.x() - x, spot.y() - y])
                    .map(|[dx, dy]| (dx.hypot(dy), [dx, dy]))
                    .filter(|&(far, _)| far > BESIDE + BESIDE)
                    .collect();
                toward.sort_by(|a, b| a.0.total_cmp(&b.0));
                toward
                    .into_iter()
                    .map(|(far, [dx, dy])| {
                        DVec3::new(x + dx / far * BESIDE, y + dy / far * BESIDE, z)
                    })
                    .find(|spot| clear(spot))
            })
            .collect();
        let places: Vec<DVec3> = spots
            .split_off(at)
            .into_iter()
            .chain(beside)
            .take(wanted)
            .collect();
        for spot in places {
            if let Some(item) = self.supply(roster, spot, rng) {
                filled.items.push(item);
            }
        }
        filled
    }
}
