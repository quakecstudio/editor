// SPDX-License-Identifier: GPL-3.0-or-later

//! What a bot reads of the level each frame: a [`Body`] for every edict, with the fields that a
//! player in its place could make out (BOT-1.6).

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs};
use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};

use super::World;
use crate::clients::ClientId;
use crate::collision::{Collision, FL_MONSTER, Solid};
use crate::offsets::FieldOffset;
use crate::player::motion::{Motion, PLAYER_FEET, PLAYER_HALF_WIDTH, PLAYER_HEAD, STEP_HEIGHT};
use crate::player::{MODEL_PITCH, WATER_TO_WAIST, angle_vectors, move_angle};

/// `FL_CLIENT` (`defs.qc`).
const FL_CLIENT: i32 = 8;

/// The classnames of the brush models that a player opens or presses, which a shot may do: a door
/// once it is linked (`doors.qc`, `doors.hc`), Hexen II's door that turns, and a button.
const OPENED: [&[u8]; 3] = [b"door", b"door_rotating", b"func_button"];

/// A player's height, `VEC_HULL_MIN` to `VEC_HULL_MAX`.
const PLAYER_HEIGHT: f32 = PLAYER_FEET + PLAYER_HEAD;

/// An edict as a bot's mind reads it (BOT-1.6): its classname and the system fields a client
/// in its place could make out, each as the QuakeC holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Its number.
    pub number: usize,
    /// Its `classname`, empty when it has none.
    pub classname: Vec<u8>,
    /// `origin`.
    pub origin: Vec3,
    /// `velocity`.
    pub velocity: Vec3,
    /// `nextthink`, 0 when none is due.
    pub nextthink: f32,
    /// `absmin` and `absmax`: its box in the world.
    pub abs: Bounds,
    /// `view_ofs`: its eye above its origin.
    pub view_ofs: Vec3,
    /// `v_angle`: where a client looks.
    pub v_angle: [f32; 3],
    /// `health`.
    pub health: f32,
    /// `armorvalue`.
    pub armorvalue: f32,
    /// `items`, the bits of what it holds.
    pub items: f32,
    /// `weapon`, the bit of the weapon in hand.
    pub weapon: f32,
    /// `ammo_shells`, `ammo_nails`, `ammo_rockets` and `ammo_cells`.
    pub ammo: [f32; 4],
    /// `deadflag`: 0 while alive.
    pub deadflag: f32,
    /// `flags`.
    pub flags: f32,
    /// `solid`.
    pub solid: f32,
    /// `takedamage`: 0 for what cannot be hurt.
    pub takedamage: f32,
    /// `frags`.
    pub frags: f32,
    /// The team it plays for.
    pub team: Team,
    /// `modelindex`: 0 for nothing drawn.
    pub modelindex: f32,
    /// `waterlevel`: 0 out of water to 3 under it.
    pub waterlevel: f32,
    /// The numbers its moves are made with, as a player (BOT-4.29).
    pub motion: Motion,
    /// What its game keeps of it besides (BOT-10.2).
    pub game: GameBody,
    /// The Hexen II puzzle pieces it names, each once and none empty (AGPLAY-2.4): those a door
    /// needs before a touch opens it (`puzzle_piece_1` to `puzzle_piece_4`), or those a player
    /// holds (`puzzle_inv1` to `puzzle_inv8`). Empty in Quake.
    pub pieces: Vec<Vec<u8>>,
}

impl Body {
    /// What `SV_LinkEdict` takes off each side of the box of an edict that is not an item.
    pub const LINK_MARGIN: f32 = 1.0;

    /// The ways, forward and to the right, that a move sent with the view at `angles` takes this
    /// player. The server reads the angles in steps (PHYS-9.6, H2-17.9, QW-11.5). A swimmer moves where
    /// its view points. On land Quake and Hexen II move a player by the pitch of its model, which
    /// shortens the way forward, and QuakeWorld by the yaw alone (PHYS-9.1, PHYS-9.2, QW-10.8).
    #[must_use]
    pub fn move_vectors(&self, angles: [f32; 3]) -> (Vec3, Vec3) {
        let game = match self.game {
            GameBody::Quake => Game::Quake,
            GameBody::QuakeWorld => Game::QuakeWorld,
            GameBody::Hexen2(_) => Game::Hexen2,
        };
        let [pitch, yaw, _] = angles.map(|angle| move_angle(game, angle));
        if self.waterlevel >= WATER_TO_WAIST {
            let (forward, right, _) = angle_vectors([pitch, yaw, 0.0]);
            return (forward, right);
        }
        let pitch = match game {
            Game::Quake | Game::Hexen2 => -pitch / MODEL_PITCH,
            Game::QuakeWorld => 0.0,
        };
        let (forward, right, _) = angle_vectors([pitch, yaw, 0.0]);
        (forward.with_z(0.0), right)
    }

    /// Whether it is a player or a monster that is alive, and that others cannot pass through.
    #[must_use]
    pub fn is_alive_in_the_way(&self) -> bool {
        Solid::from_float(self.solid) == Solid::SlideBox && self.health > 0.0
    }

    /// Whether it is a thing that stands in a player's way (BOT-1.11): `solid` 2 or 3 (`SOLID_BBOX`,
    /// `SOLID_SLIDEBOX`), or a brush model that takes damage and is no door or button, not moving,
    /// and neither a client nor a monster by its `flags`.
    #[must_use]
    pub fn is_thing(&self) -> bool {
        let stands = match Solid::from_float(self.solid) {
            Solid::BBox | Solid::SlideBox => true,
            Solid::Bsp => self.takedamage != 0.0 && !OPENED.contains(&self.classname.as_slice()),
            Solid::Not
            | Solid::Trigger
            | Solid::Corpse
            | Solid::Ladder
            | Solid::Portal
            | Solid::BspTrigger
            | Solid::Other(_) => false,
        };
        stands
            && float_to_int(self.flags) & (FL_CLIENT | FL_MONSTER) == 0
            && self.velocity.is_zero()
    }

    /// Whether a shot is what sets it off (AGPLAY-4.36): it takes damage (`takedamage` above 0),
    /// stops a shot (`solid` neither `SOLID_NOT` nor `SOLID_TRIGGER`), and is neither a client
    /// nor a monster by its `flags`. Such are id's button and door with `health`, and a trigger
    /// with `health`, which `InitTrigger`'s caller makes "`self.solid = SOLID_BBOX;`" with
    /// "`self.takedamage = DAMAGE_YES;`" (`triggers.qc`).
    #[must_use]
    pub fn opens_when_shot(&self) -> bool {
        self.takedamage > 0.0
            && Solid::from_float(self.solid).clips()
            && float_to_int(self.flags) & (FL_CLIENT | FL_MONSTER) == 0
    }

    /// Whether it stops a player that walks (AGPLAY-4.10): a thing or a brush model.
    #[must_use]
    pub fn stops_walkers(&self) -> bool {
        self.is_thing() || Solid::from_float(self.solid) == Solid::Bsp
    }

    /// Whether a player with its feet at `feet` would touch it or pass closer by it than `clear`, and
    /// could not step over it (BOT-1.11). A brush model is met as `collision` has its shape, which
    /// may leave room inside its box.
    #[must_use]
    pub fn blocks_at(&self, collision: &Collision, feet: Vec3, clear: f32) -> bool {
        if !self.meets(feet, clear) || self.top() - feet.z() <= STEP_HEIGHT {
            return false;
        }
        let model = match Solid::from_float(self.solid) {
            Solid::Bsp => collision.model(self.modelindex),
            Solid::Not
            | Solid::Trigger
            | Solid::BBox
            | Solid::SlideBox
            | Solid::Corpse
            | Solid::Ladder
            | Solid::Portal
            | Solid::BspTrigger
            | Solid::Other(_) => None,
        };
        let Some(model) = model else { return true };
        let sides = [-clear, 0.0, clear];
        sides.iter().any(|&dx| {
            sides.iter().any(|&dy| {
                [0.0, STEP_HEIGHT].iter().all(|&up| {
                    let at = feet + Vec3::new(dx, dy, up);
                    collision.holds_player(model, self.origin, at)
                })
            })
        })
    }

    /// Whether the box of a player with its feet at `feet`, `clear` wider on each side, meets its own.
    #[must_use]
    pub fn meets(&self, feet: Vec3, clear: f32) -> bool {
        let floor = feet.z();
        self.is_across(feet, PLAYER_HALF_WIDTH + clear)
            && self.top() > floor
            && self.abs.mins().z() + Self::LINK_MARGIN < floor + PLAYER_HEIGHT
    }

    /// The height of its box's top.
    #[must_use]
    pub fn top(&self) -> f32 {
        self.abs.maxs().z() - Self::LINK_MARGIN
    }

    /// Whether a box reaching `half` each way across from `at` is over or under its box, or
    /// meets it.
    #[must_use]
    pub fn is_across(&self, at: Vec3, half: f32) -> bool {
        let min = self.abs.mins().map(|side| side + Self::LINK_MARGIN - half);
        let max = self.abs.maxs().map(|side| side - Self::LINK_MARGIN + half);
        (min.x()..=max.x()).contains(&at.x()) && (min.y()..=max.y()).contains(&at.y())
    }
}

/// The team a player is on, as its game tells one from another (BOT-3.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Team {
    /// No team, as a monster, an item or a player that has not joined one.
    #[default]
    None,
    /// Quake's and Hexen II's: the `team` field, above 0.
    Number(f32),
    /// QuakeWorld's: the `team` of the player's userinfo.
    Name(Vec<u8>),
}

impl Team {
    /// Whether a player of this team and one of `other` are on the same one: never when either
    /// has none.
    #[must_use]
    pub fn is_with(&self, other: &Self) -> bool {
        match self {
            Self::None => false,
            Self::Number(_) | Self::Name(_) => self == other,
        }
    }
}

/// What a [`Body`] holds for its game alone (BOT-10.2).
#[derive(Clone, Debug, PartialEq)]
pub enum GameBody {
    /// Quake keeps nothing more.
    Quake,
    /// QuakeWorld keeps nothing more.
    QuakeWorld,
    /// A Hexen II player's fields; `None` for an edict that is no client.
    Hexen2(Option<Hexen2Body>),
}

/// The fields of a Hexen II player [`Hexen2Body`] holds, in its order, the armour pieces last.
const H2_BODY_FIELDS: [&str; 11] = [
    "playerclass",
    "bluemana",
    "greenmana",
    "max_mana",
    "max_health",
    "cnt_h_boost",
    "flags2",
    "armor_amulet",
    "armor_bracer",
    "armor_breastplate",
    "armor_helmet",
];

/// The fields that name Hexen II puzzle pieces (AGPLAY-2.4): those a door or trigger needs
/// (`puzzle_piece_1` to `puzzle_piece_4`, `check_puzzle_pieces`) and those a player holds
/// (`puzzle_inv1` to `puzzle_inv8`, `client_has_piece`). An edict has the fields of both.
const PIECE_FIELDS: [&str; 12] = [
    "puzzle_piece_1",
    "puzzle_piece_2",
    "puzzle_piece_3",
    "puzzle_piece_4",
    "puzzle_inv1",
    "puzzle_inv2",
    "puzzle_inv3",
    "puzzle_inv4",
    "puzzle_inv5",
    "puzzle_inv6",
    "puzzle_inv7",
    "puzzle_inv8",
];

/// The fields of a Hexen II player a bot's mind reads besides [`Body`]'s (BOT-10.2), each as
/// the game code holds it (`entity.hc`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hexen2Body {
    /// `playerclass`: 1 Paladin, 2 Crusader, 3 Necromancer, 4 Assassin, 5 Demoness.
    pub playerclass: f32,
    /// `bluemana`.
    pub bluemana: f32,
    /// `greenmana`.
    pub greenmana: f32,
    /// `max_mana`: the most of each mana its class and level carry.
    pub max_mana: f32,
    /// `max_health`.
    pub max_health: f32,
    /// `cnt_h_boost`: the health flasks it carries.
    pub cnt_h_boost: f32,
    /// `flags2`, whose `FL_CHAINED` 2048 refuses the flask (`UseInventoryItem`).
    pub flags2: f32,
    /// `armor_amulet`, `armor_bracer`, `armor_breastplate` and `armor_helmet`, each 0 when it
    /// lacks the piece.
    pub armour: [f32; 4],
}

impl World {
    /// Every edict in use as a bot's mind reads it, the world first (BOT-1.6).
    #[must_use]
    pub fn bodies(&self, progs: &Progs<'_>) -> Vec<Body> {
        // Each field's slot is found once, not for each edict.
        let float = |name: &str| {
            let slot = self.field_slot(name);
            move |n: usize| {
                slot.map_or(0.0, |slot| self.slot_of(n, FieldOffset::new(slot)).as_f32())
            }
        };
        let vector = |name: &str| {
            let first = self.field_slot(name);
            move |n: usize| {
                first.map_or(Vec3::ZERO.get(), |first| {
                    [0, 1, 2].map(|i| {
                        self.slot_of(n, FieldOffset::new(first.saturating_add(i)))
                            .as_f32()
                    })
                })
            }
        };
        let [
            nextthink,
            health,
            armorvalue,
            items,
            weapon,
            ammo_shells,
            ammo_nails,
            ammo_rockets,
            ammo_cells,
            deadflag,
            flags,
            solid,
            takedamage,
            frags,
            modelindex,
            waterlevel,
        ] = [
            "nextthink",
            "health",
            "armorvalue",
            "items",
            "weapon",
            "ammo_shells",
            "ammo_nails",
            "ammo_rockets",
            "ammo_cells",
            "deadflag",
            "flags",
            "solid",
            "takedamage",
            "frags",
            "modelindex",
            "waterlevel",
        ]
        .map(float);
        let [origin, velocity, absmin, absmax, view_ofs, v_angle] = [
            "origin", "velocity", "absmin", "absmax", "view_ofs", "v_angle",
        ]
        .map(vector);
        let team_number = float("team");
        // BOT-10.2: a player's Hexen II fields, each resolved once; a client's only.
        let hexen2 = match self.game() {
            Game::Hexen2 => Some(H2_BODY_FIELDS.map(|name| self.field_slot(name))),
            Game::Quake | Game::QuakeWorld => None,
        };
        let piece_slots: Vec<usize> = match self.game() {
            Game::Hexen2 => PIECE_FIELDS
                .iter()
                .filter_map(|name| self.field_slot(name))
                .collect(),
            Game::Quake | Game::QuakeWorld => Vec::new(),
        };
        let level = self.motion();
        let slots = self.server.clients.max();
        (0..self.num_edicts())
            .filter(|&n| self.in_use(n))
            .map(|n| {
                let client = slots.ids().find(|id| id.edict() == n);
                Body {
                    number: n,
                    classname: self
                        .string_value(progs, self.field(n, "classname"))
                        .unwrap_or_default(),
                    origin: Vec3::from(origin(n)),
                    velocity: Vec3::from(velocity(n)),
                    nextthink: nextthink(n),
                    abs: Bounds::new(Vec3::from(absmin(n)), Vec3::from(absmax(n))),
                    view_ofs: Vec3::from(view_ofs(n)),
                    v_angle: v_angle(n),
                    health: health(n),
                    armorvalue: armorvalue(n),
                    items: items(n),
                    weapon: weapon(n),
                    ammo: [
                        ammo_shells(n),
                        ammo_nails(n),
                        ammo_rockets(n),
                        ammo_cells(n),
                    ],
                    deadflag: deadflag(n),
                    flags: flags(n),
                    solid: solid(n),
                    takedamage: takedamage(n),
                    frags: frags(n),
                    team: self.team_of(client, team_number(n)),
                    modelindex: modelindex(n),
                    waterlevel: waterlevel(n),
                    motion: client.map_or(level, |id| self.motion_of(progs, id, level)),
                    game: match self.game() {
                        Game::Quake => GameBody::Quake,
                        Game::QuakeWorld => GameBody::QuakeWorld,
                        Game::Hexen2 => GameBody::Hexen2(
                            client.and(hexen2).map(|slots| self.hexen2_body(n, slots)),
                        ),
                    },
                    pieces: self.pieces_named(progs, n, &piece_slots),
                }
            })
            .collect()
    }

    /// The team of a player in slot `client` whose `team` field is `number` (BOT-3.1).
    fn team_of(&self, client: Option<ClientId>, number: f32) -> Team {
        match self.game() {
            Game::Quake | Game::Hexen2 if number > 0.0 => Team::Number(number),
            Game::Quake | Game::Hexen2 => Team::None,
            Game::QuakeWorld => client
                .map(|id| {
                    let info = self.server.builtins.engine().cvars.info();
                    let userinfo = info.table(InfoTable::User(id.info_slot()));
                    userinfo.value_for_key(b"team")
                })
                .filter(|name| !name.is_empty())
                .map_or(Team::None, Team::Name),
        }
    }

    /// The Hexen II fields of the player that is edict `n`, `slots` being where each of
    /// [`H2_BODY_FIELDS`] is (BOT-10.2).
    fn hexen2_body(&self, n: usize, slots: [Option<usize>; 11]) -> Hexen2Body {
        let [
            playerclass,
            bluemana,
            greenmana,
            max_mana,
            max_health,
            cnt_h_boost,
            flags2,
            armour @ ..,
        ] = slots
            .map(|slot| slot.map_or(0.0, |slot| self.slot_of(n, FieldOffset::new(slot)).as_f32()));
        Hexen2Body {
            playerclass,
            bluemana,
            greenmana,
            max_mana,
            max_health,
            cnt_h_boost,
            flags2,
            armour,
        }
    }

    /// The puzzle pieces edict `n` names in the fields at `slots`, each once and none empty
    /// (AGPLAY-2.4).
    fn pieces_named(&self, progs: &Progs<'_>, n: usize, slots: &[usize]) -> Vec<Vec<u8>> {
        let mut named: Vec<Vec<u8>> = Vec::new();
        for &slot in slots {
            let piece = self
                .string_value(progs, self.slot_of(n, FieldOffset::new(slot)))
                .unwrap_or_default();
            if !piece.is_empty() && !named.contains(&piece) {
                named.push(piece);
            }
        }
        named
    }
}
