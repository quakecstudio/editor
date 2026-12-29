// SPDX-License-Identifier: GPL-3.0-or-later

//! The weapon table (BOT-6): which weapon a bot holds, by the impulses of id's
//! `W_ChangeWeapon` (`weapons.qc`), or Hexen II's for each class (BOT-10.3), and what each
//! weapon's pickup is worth to a bot without it.

use qc_progs::Game;
use qc_vm::convert::float_to_int;
use qs_nav::WeaponRange;
use qs_sim::spawn::PlayerClass;
use qs_sim::{Body, GameBody};

/// `IT_*` of `defs.qc`, the weapons' bits in `items`.
const IT_SHOTGUN: u32 = 1;
const IT_SUPER_SHOTGUN: u32 = 2;
const IT_NAILGUN: u32 = 4;
const IT_SUPER_NAILGUN: u32 = 8;
const IT_GRENADE_LAUNCHER: u32 = 16;
const IT_ROCKET_LAUNCHER: u32 = 32;
const IT_LIGHTNING: u32 = 64;
const IT_AXE: u32 = 4096;

/// How much of a weapon's ammunition, over what one shot takes, a bot keeps of its last (BOT-6.5).
const LAST_SHOTS: f32 = 5.0;

/// How far from where it strikes a rocket or a grenade of id's harms: `T_RadiusDamage (self,
/// self.owner, 120, other)` finds what is within `damage+40` (`weapons.qc`, `combat.qc`, BOT-6.6).
const BLAST: f32 = 160.0;
/// The same for the Crusader's meteor and the Assassin's grenade of Hexen II, of 100 damage
/// (`meteor.hc`, `assgren.hc`, `damage.hc`).
const H2_BLAST: f32 = 140.0;

/// The ammunition that a bot does not spend on foes, so that it can still shoot at a button that opens
/// the way (BOT-6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AmmoReserve {
    Nothing,
    LastShots,
}

impl AmmoReserve {
    const fn amount(self) -> f32 {
        match self {
            Self::Nothing => 0.0,
            Self::LastShots => LAST_SHOTS,
        }
    }
}

/// The ammunition a weapon uses, one of the four counts of a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ammo {
    /// None, as the axe.
    None,
    /// `ammo_shells`.
    Shells,
    /// `ammo_nails`.
    Nails,
    /// `ammo_rockets`.
    Rockets,
    /// `ammo_cells`.
    Cells,
    /// Hexen II's `bluemana`.
    BlueMana,
    /// Hexen II's `greenmana`.
    GreenMana,
    /// Both of Hexen II's manas, each needed: the less of the two.
    BothMana,
}

/// The most of each ammunition id's `bound_other_ammo` lets a player carry (`items.qc`).
const MOST_SHELLS: f32 = 100.0;
const MOST_NAILS: f32 = 200.0;
const MOST_ROCKETS: f32 = 100.0;
const MOST_CELLS: f32 = 100.0;

impl Ammo {
    /// How much of it `body` has; any amount for [`Ammo::None`], and none of a mana for a body
    /// that is not Hexen II's.
    #[must_use]
    pub fn of(self, body: &Body) -> f32 {
        let [shells, nails, rockets, cells] = body.ammo;
        let mana = match &body.game {
            GameBody::Hexen2(h2) => h2.as_ref(),
            GameBody::Quake | GameBody::QuakeWorld => None,
        }
        .map_or((0.0, 0.0), |h2| (h2.bluemana, h2.greenmana));
        match self {
            Self::None => f32::INFINITY,
            Self::Shells => shells,
            Self::Nails => nails,
            Self::Rockets => rockets,
            Self::Cells => cells,
            Self::BlueMana => mana.0,
            Self::GreenMana => mana.1,
            Self::BothMana => mana.0.min(mana.1),
        }
    }

    /// The most of it `body` carries: id's for Quake's, the body's `max_mana` for a mana
    /// (BOT-10.4).
    #[must_use]
    pub fn most(self, body: &Body) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Shells => MOST_SHELLS,
            Self::Nails => MOST_NAILS,
            Self::Rockets => MOST_ROCKETS,
            Self::Cells => MOST_CELLS,
            Self::BlueMana | Self::GreenMana | Self::BothMana => match &body.game {
                GameBody::Hexen2(h2) => h2.as_ref(),
                GameBody::Quake | GameBody::QuakeWorld => None,
            }
            .map_or(0.0, |h2| h2.max_mana),
        }
    }

    /// Whether a box of it gives what a weapon that uses `used` fires with: the same, or one of
    /// Hexen II's manas and both (BOT-10.4).
    #[must_use]
    pub(crate) fn refills(self, used: Self) -> bool {
        self == used
            || matches!(
                (self, used),
                (Self::BothMana, Self::BlueMana | Self::GreenMana)
                    | (Self::BlueMana | Self::GreenMana, Self::BothMana)
            )
    }

    /// The ammunition box that gives it, by classname: id's of `items.qc`, and Hexen II's
    /// mana of `items.hc` (BOT-10.4).
    #[must_use]
    pub(crate) fn of_box(classname: &[u8]) -> Option<Self> {
        match classname {
            b"item_shells" => Some(Self::Shells),
            b"item_spikes" => Some(Self::Nails),
            b"item_rockets" => Some(Self::Rockets),
            b"item_cells" => Some(Self::Cells),
            b"item_mana_blue" => Some(Self::BlueMana),
            b"item_mana_green" => Some(Self::GreenMana),
            b"item_mana_both" => Some(Self::BothMana),
            _ => None,
        }
    }
}

/// One weapon of the table (BOT-6.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Weapon {
    /// Its bit in `items`, and its `weapon` while held.
    pub bit: u32,
    /// The impulse that selects it.
    pub impulse: u8,
    /// The ammunition it uses.
    pub ammo: Ammo,
    /// The least of it the weapon fires with, below which its impulse is refused.
    pub least: f32,
    /// Its pickups, none for one that lies nowhere; Hexen II's fourth weapon lies in two
    /// halves.
    pub pickups: Vec<Pickup>,
    /// The Hexen II class whose weapon it is, `None` for a weapon of any player (BOT-10.3).
    pub class: Option<PlayerClass>,
    /// How much a bot without it needs its pickup (BOT-4.2).
    pub value: f32,
    /// What it does fired in water (BOT-6.3).
    pub water: Water,
    /// How far it strikes (BOT-6.9).
    pub reach: WeaponRange,
    /// How far from where its shot strikes that harms, its holder too; 0 when it does not burst
    /// (BOT-6.6).
    pub blast: f32,
}

/// A weapon's pickup: its classname, and the bit in `items` a player who took it holds, the
/// weapon's own, or for each half of Hexen II's fourth weapon the half's (`IT_WEAPON4_1`,
/// `IT_WEAPON4_2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pickup {
    /// The pickup's classname.
    pub classname: Vec<u8>,
    /// The bit of `items` it gives.
    pub bit: u32,
}

impl Pickup {
    /// Whether `body` holds what it gives: `weapon_touch` refuses it in coop then (BOT-10.4).
    #[must_use]
    pub fn held(&self, body: &Body) -> bool {
        u32::try_from(float_to_int(body.items)).is_ok_and(|items| items & self.bit != 0)
    }
}

/// What a weapon does fired with its holder waist deep in water or deeper (BOT-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Water {
    /// It fires as anywhere.
    Fires,
    /// It discharges into the water around its holder, as id's lightning gun does
    /// (`W_FireLightning`: "explode if under water").
    Discharges,
}

/// The `waterlevel` from which a weapon that discharges does (`if (self.waterlevel > 1)`).
const WAIST_DEEP: f32 = 1.0;

/// Hexen II's weapon bits in `items` (`constant.hc`).
const H2_WEAPON1: u32 = 4096;
const H2_WEAPON2: u32 = 1;
const H2_WEAPON3: u32 = 2;
const H2_WEAPON4: u32 = 4;
/// The halves of the fourth weapon, `IT_WEAPON4_1` and `IT_WEAPON4_2`, which
/// `wp_weapon4_head` and `wp_weapon4_staff` give.
const H2_WEAPON4_1: u32 = 16;
const H2_WEAPON4_2: u32 = 32;
/// Hexen II's `W_ChangeWeapon` impulses.
const IMPULSE_WEAPON1: u8 = 1;
const IMPULSE_WEAPON2: u8 = 2;
const IMPULSE_WEAPON3: u8 = 3;
const IMPULSE_WEAPON4: u8 = 4;
/// The pickups of Hexen II's weapons (`wp_art.hc`): the fourth lies in two halves.
const H2_PICKUPS_2: &[(&str, u32)] = &[("wp_weapon2", H2_WEAPON2)];
const H2_PICKUPS_3: &[(&str, u32)] = &[("wp_weapon3", H2_WEAPON3)];
const H2_PICKUPS_4: &[(&str, u32)] = &[
    ("wp_weapon4_head", H2_WEAPON4_1),
    ("wp_weapon4_staff", H2_WEAPON4_2),
];
/// What each of Hexen II's weapons is worth to a bot without it (BOT-10.4).
const H2_VALUE_2: f32 = 50.0;
const H2_VALUE_3: f32 = 70.0;
const H2_VALUE_4: f32 = 100.0;
/// Each class's least mana for its fourth, third and second weapons, `W_CheckNoAmmo` without
/// the Tome of Power (BOT-10.3), and how far its second weapon strikes: the Paladin's vorpal
/// sword is a blade, `vorpal_normal_fire` calling `vorpal_melee` (BOT-6.9).
/// Last is how far the shots of its third weapon burst (BOT-6.6).
const H2_CLASSES: [(PlayerClass, [f32; 3], WeaponRange, f32); 4] = [
    (
        PlayerClass::PALADIN,
        [2.0, 2.0, 0.0],
        WeaponRange::Melee,
        0.0,
    ),
    (
        PlayerClass::CRUSADER,
        [2.0, 8.0, 1.0],
        WeaponRange::Ranged,
        H2_BLAST,
    ),
    (
        PlayerClass::NECROMANCER,
        [8.0, 1.0, 2.0],
        WeaponRange::Ranged,
        0.0,
    ),
    (
        PlayerClass::ASSASSIN,
        [1.0, 3.0, 3.0],
        WeaponRange::Ranged,
        H2_BLAST,
    ),
];

/// One weapon of id's table: its bit, impulse, ammunition, the least it fires with
/// (`W_ChangeWeapon`'s `am` checks), its pickup, its value as a goal, and what it does in
/// water.
type IdWeapon = (u32, u8, Ammo, f32, &'static str, f32, Water, WeaponRange);

/// `W_ChangeWeapon`'s impulses (`weapons.qc`).
const IMPULSE_AXE: u8 = 1;
const IMPULSE_SHOTGUN: u8 = 2;
const IMPULSE_SUPER_SHOTGUN: u8 = 3;
const IMPULSE_NAILGUN: u8 = 4;
const IMPULSE_SUPER_NAILGUN: u8 = 5;
const IMPULSE_GRENADE_LAUNCHER: u8 = 6;
const IMPULSE_ROCKET_LAUNCHER: u8 = 7;
const IMPULSE_LIGHTNING: u8 = 8;

/// id's weapons, best first (BOT-6.1).
const ID_WEAPONS: [IdWeapon; 8] = [
    (
        IT_ROCKET_LAUNCHER,
        IMPULSE_ROCKET_LAUNCHER,
        Ammo::Rockets,
        1.0,
        "weapon_rocketlauncher",
        100.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_LIGHTNING,
        IMPULSE_LIGHTNING,
        Ammo::Cells,
        1.0,
        "weapon_lightning",
        90.0,
        Water::Discharges,
        WeaponRange::Ranged,
    ),
    (
        IT_SUPER_NAILGUN,
        IMPULSE_SUPER_NAILGUN,
        Ammo::Nails,
        2.0,
        "weapon_supernailgun",
        70.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_GRENADE_LAUNCHER,
        IMPULSE_GRENADE_LAUNCHER,
        Ammo::Rockets,
        1.0,
        "weapon_grenadelauncher",
        60.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_SUPER_SHOTGUN,
        IMPULSE_SUPER_SHOTGUN,
        Ammo::Shells,
        2.0,
        "weapon_supershotgun",
        50.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_NAILGUN,
        IMPULSE_NAILGUN,
        Ammo::Nails,
        1.0,
        "weapon_nailgun",
        40.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_SHOTGUN,
        IMPULSE_SHOTGUN,
        Ammo::Shells,
        1.0,
        "",
        0.0,
        Water::Fires,
        WeaponRange::Ranged,
    ),
    (
        IT_AXE,
        IMPULSE_AXE,
        Ammo::None,
        0.0,
        "",
        0.0,
        Water::Fires,
        WeaponRange::Melee,
    ),
];

impl Weapon {
    /// Whether `body` holds it, has the ammunition it fires with, and is not where it would
    /// discharge (BOT-6.2, BOT-6.3).
    #[must_use]
    pub fn ready(&self, body: &Body) -> bool {
        self.held(body) && self.ammo.of(body) >= self.least && !self.discharges(body)
    }

    /// Whether it would discharge if `body` fired it where that is (BOT-6.3).
    pub(crate) fn discharges(&self, body: &Body) -> bool {
        self.water == Water::Discharges && body.waterlevel > WAIST_DEEP
    }

    /// Whether `body` may fire it at a foe and still has its `reserve` (BOT-6.5).
    pub(crate) fn has_to_spare(&self, body: &Body, reserve: AmmoReserve) -> bool {
        self.ammo.of(body) - self.least >= reserve.amount()
    }

    /// Whether `body` holds it: it has the weapon's bit, and for a class's weapon, is of that
    /// class (BOT-10.3).
    #[must_use]
    pub fn held(&self, body: &Body) -> bool {
        self.is_for(body)
            && u32::try_from(float_to_int(body.items)).is_ok_and(|items| items & self.bit != 0)
    }

    /// Whether it is a weapon `body`'s player can hold: any player's, or its class's.
    #[must_use]
    pub(crate) fn is_for(&self, body: &Body) -> bool {
        self.class.is_none_or(|class| {
            match &body.game {
                GameBody::Hexen2(h2) => h2.as_ref(),
                GameBody::Quake | GameBody::QuakeWorld => None,
            }
            .is_some_and(|h2| float_to_int(h2.playerclass) == class.number())
        })
    }

    /// Whether it is `body`'s weapon in hand.
    #[must_use]
    pub(crate) fn in_hand(&self, body: &Body) -> bool {
        self.is_for(body)
            && u32::try_from(float_to_int(body.weapon)).is_ok_and(|weapon| weapon == self.bit)
    }
}

/// The weapons a bot knows, best first (BOT-6.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Weapons(Vec<Weapon>);

impl Default for Weapons {
    fn default() -> Self {
        Self::id()
    }
}

impl Weapons {
    /// A mod's own table, best first.
    #[must_use]
    pub const fn new(weapons: Vec<Weapon>) -> Self {
        Self(weapons)
    }

    /// id's weapons (BOT-6.1), with `W_ChangeWeapon`'s impulses and least ammunition.
    #[must_use]
    pub fn id() -> Self {
        let weapon = |(bit, impulse, ammo, least, pickup, value, water, reach): IdWeapon| Weapon {
            bit,
            impulse,
            ammo,
            least,
            pickups: if pickup.is_empty() {
                Vec::new()
            } else {
                vec![Pickup {
                    classname: pickup.as_bytes().to_vec(),
                    bit,
                }]
            },
            class: None,
            value,
            water,
            reach,
            blast: match ammo {
                Ammo::Rockets => BLAST,
                _ => 0.0,
            },
        };
        Self(ID_WEAPONS.into_iter().map(weapon).collect())
    }

    /// Hexen II's weapons (BOT-10.3): each class's four, best first, with `W_ChangeWeapon`'s
    /// impulses and the mana `W_CheckNoAmmo` asks of the class without the Tome of Power.
    #[must_use]
    pub fn hexen2() -> Self {
        let mut weapons = Vec::new();
        for (class, [fourth, third, second], second_reach, third_blast) in H2_CLASSES {
            for (bit, impulse, ammo, least, pickups, value, reach) in [
                (
                    H2_WEAPON4,
                    IMPULSE_WEAPON4,
                    Ammo::BothMana,
                    fourth,
                    H2_PICKUPS_4,
                    H2_VALUE_4,
                    WeaponRange::Ranged,
                ),
                (
                    H2_WEAPON3,
                    IMPULSE_WEAPON3,
                    Ammo::GreenMana,
                    third,
                    H2_PICKUPS_3,
                    H2_VALUE_3,
                    WeaponRange::Ranged,
                ),
                (
                    H2_WEAPON2,
                    IMPULSE_WEAPON2,
                    Ammo::BlueMana,
                    second,
                    H2_PICKUPS_2,
                    H2_VALUE_2,
                    second_reach,
                ),
                // Every class's first weapon is a blade or a fist (BOT-6.9).
                (
                    H2_WEAPON1,
                    IMPULSE_WEAPON1,
                    Ammo::None,
                    0.0,
                    &[][..],
                    0.0,
                    WeaponRange::Melee,
                ),
            ] {
                weapons.push(Weapon {
                    bit,
                    impulse,
                    ammo,
                    least,
                    pickups: pickups
                        .iter()
                        .map(|&(name, bit)| Pickup {
                            classname: name.as_bytes().to_vec(),
                            bit,
                        })
                        .collect(),
                    class: Some(class),
                    value,
                    water: Water::Fires,
                    reach,
                    blast: if bit == H2_WEAPON3 { third_blast } else { 0.0 },
                });
            }
        }
        Self(weapons)
    }

    /// The table of `game`'s own weapons: Hexen II's, else id's.
    #[must_use]
    pub fn of(game: Game) -> Self {
        match game {
            Game::Hexen2 => Self::hexen2(),
            Game::Quake | Game::QuakeWorld => Self::id(),
        }
    }

    /// The weapon `body` should hold: the first it has with the ammunition it fires with
    /// (BOT-6.2).
    #[must_use]
    pub fn best(&self, body: &Body) -> Option<&Weapon> {
        self.0.iter().find(|weapon| weapon.ready(body))
    }

    /// The weapon that `body` should fight with: the best that leaves it its `reserve` (BOT-6.5).
    pub(crate) fn against_foes(&self, body: &Body, reserve: AmmoReserve) -> Option<&Weapon> {
        let mut weapons = self.0.iter();
        weapons.find(|weapon| weapon.ready(body) && weapon.has_to_spare(body, reserve))
    }

    /// Whether the weapon that `body` should fight with strikes from afar.
    pub(crate) fn can_shoot_foes(&self, body: &Body, reserve: AmmoReserve) -> bool {
        self.against_foes(body, reserve)
            .is_some_and(|weapon| weapon.reach == WeaponRange::Ranged)
    }

    /// The weapon that `body` should shoot with at a thing `far` off: the best that strikes there
    /// and does not burst so near its holder, else the best that it has (BOT-6.6).
    pub(crate) fn against_thing(&self, body: &Body, far: f32) -> Option<&Weapon> {
        let mut weapons = self.0.iter();
        weapons
            .find(|weapon| {
                weapon.ready(body) && weapon.reach == WeaponRange::Ranged && weapon.blast < far
            })
            .or_else(|| self.best(body))
    }

    /// `body`'s weapon in hand, when it is one of the table.
    #[must_use]
    pub fn in_hand(&self, body: &Body) -> Option<&Weapon> {
        self.0.iter().find(|weapon| weapon.in_hand(body))
    }

    /// The weapon of `body`'s player one of whose pickups has `classname`, with that pickup.
    #[must_use]
    pub(crate) fn by_pickup(&self, body: &Body, classname: &[u8]) -> Option<(&Weapon, &Pickup)> {
        self.0
            .iter()
            .filter(|weapon| weapon.is_for(body))
            .find_map(|weapon| {
                let pickup = weapon
                    .pickups
                    .iter()
                    .find(|pickup| pickup.classname == classname)?;
                Some((weapon, pickup))
            })
    }

    /// Whether `body` holds a weapon a box of `ammo` refills.
    #[must_use]
    pub fn uses(&self, body: &Body, ammo: Ammo) -> bool {
        self.0
            .iter()
            .any(|weapon| ammo.refills(weapon.ammo) && weapon.held(body))
    }
}
