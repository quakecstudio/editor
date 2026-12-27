// SPDX-License-Identifier: GPL-3.0-or-later

//! The bots the host drives (BOT-1, `docs/spec/bots.md`): client slots with no connection
//! whose moves the host sends, brought in and dropped by the console's `addbot` and
//! `removebot`, and what a bot's mind reads of the world each frame. The mind itself is the
//! host's (`qs-bots`); the server runs a bot as any other client, so the mod's own player
//! QuakeC plays it.

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs};
use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Signon, World, WorldError};
use crate::builtins::SimCall;
use crate::clients::{ADDBOT_NO_ROOM, ClientId, SlotKind};
use crate::collision::{Collision, FL_MONSTER, Solid};
use crate::host_commands::{ClientStage, Words, atoi};
use crate::motion::{Motion, PLAYER_FEET, PLAYER_HALF_WIDTH, PLAYER_HEAD, STEP_HEIGHT};
use crate::offsets::FieldOffset;

/// The names `addbot` gives a bot that is not named, the first not taken (BOT-1.3).
pub const BOT_NAMES: [&str; 16] = [
    "Ash", "Birch", "Cedar", "Dune", "Ember", "Flint", "Gale", "Heron", "Iron", "Jade", "Kestrel",
    "Lumen", "Moss", "Nettle", "Onyx", "Pike",
];

/// `FL_CLIENT` (`defs.qc`).
const FL_CLIENT: i32 = 8;

/// The classnames of the brush models that a player opens or presses, which a shot may do: a door
/// once it is linked (`doors.qc`, `doors.hc`), Hexen II's door that turns, and a button.
const OPENED: [&[u8]; 3] = [b"door", b"door_rotating", b"func_button"];

/// A player's height, `VEC_HULL_MIN` to `VEC_HULL_MAX`.
const PLAYER_HEIGHT: f32 = PLAYER_FEET + PLAYER_HEAD;

/// The shirt and pants colours of each slot's bot, 0 to 13 as `color` takes them (BOT-1.3).
const BOT_COLOURS: [(i32, i32); 16] = [
    (4, 4),
    (13, 13),
    (12, 12),
    (3, 3),
    (6, 6),
    (10, 10),
    (2, 2),
    (11, 11),
    (9, 9),
    (5, 5),
    (7, 7),
    (8, 8),
    (1, 1),
    (0, 0),
    (4, 13),
    (12, 3),
];

/// The longest name a client has, `name`'s 15 bytes (PHYS-13.4).
const NAME_LENGTH: usize = 15;

/// What `from_setting` adds before it rounds down, to round to the nearest.
const ROUND_HALF: f32 = 0.5;
/// The highest skill's number.
const NIGHTMARE_LEVEL: u8 = 3;

/// A skill, 0 to 3 as the `skill` setting goes (DIFF-3.2): which entities a map keeps
/// (EDICT-8.4) and how well a bot plays (BOT-1.4).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Skill {
    /// 0.
    Easy,
    /// 1, the game's own default.
    #[default]
    Normal,
    /// 2.
    Hard,
    /// 3.
    Nightmare,
}

impl Skill {
    /// Every skill, from the easiest.
    pub const ALL: [Self; 4] = [Self::Easy, Self::Normal, Self::Hard, Self::Nightmare];

    /// The skill a number names (BOT-1.4): rounded to the nearest whole number and kept to 0
    /// to 3, as the server reads the `skill` setting (DIFF-3.2).
    #[must_use]
    pub fn from_setting(value: f32) -> Self {
        let rounded = (value + ROUND_HALF).floor();
        Self::ALL
            .into_iter()
            .rev()
            .find(|skill| rounded >= f32::from(skill.level()))
            .unwrap_or(Self::Easy)
    }

    /// The value of the `skill` setting.
    #[must_use]
    pub const fn setting(self) -> &'static str {
        match self {
            Self::Easy => "0",
            Self::Normal => "1",
            Self::Hard => "2",
            Self::Nightmare => "3",
        }
    }

    /// The skill's number, 0 to 3.
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::Easy => 0,
            Self::Normal => 1,
            Self::Hard => 2,
            Self::Nightmare => NIGHTMARE_LEVEL,
        }
    }
}

/// A bot that came or went, for the host to give its mind to or take it from (BOT-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotChange {
    /// A bot entered the game in slot `id`, at `skill`.
    Joined {
        /// Its slot.
        id: ClientId,
        /// How well it plays.
        skill: Skill,
    },
    /// The bot of slot `id` was dropped.
    Left(ClientId),
}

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
            Solid::Not | Solid::Trigger | Solid::Other(_) => false,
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
            Solid::Not | Solid::Trigger | Solid::BBox | Solid::SlideBox | Solid::Other(_) => None,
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
    /// `addbot`'s bot (BOT-1.2): the first slot not active connected as a bot the host drives,
    /// named `name` or the first of [`BOT_NAMES`] no active slot has (BOT-1.3), its colours its
    /// slot's, then brought in as a local client is: `name` and `color`, `prespawn`, `spawn`
    /// and `begin`, so the mod's `ClientConnect` and `PutClientInServer` make its player.
    /// Returns its slot, `None` when every slot is active.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn add_bot(
        &mut self,
        progs: &Progs<'_>,
        skill: Skill,
        name: Option<&[u8]>,
    ) -> Result<Option<ClientId>, WorldError> {
        let Some(id) = self.builtins.messages.clients.free() else {
            return Ok(None);
        };
        self.bring_in_bot(progs, id, skill, name).map(|()| Some(id))
    }

    /// A bot the last level had in slot `id` brought into this level in that slot, so it
    /// carries what it carried (BOT-1.7): as [`World::add_bot`], `false` when the slot is
    /// active. A QuakeWorld bot is still in its slot, which the server kept, and signs on
    /// again (QW-22.8).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn rejoin_bot(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        skill: Skill,
        name: &[u8],
    ) -> Result<bool, WorldError> {
        let slot = self.builtins.messages.clients.get(id);
        match self.game() {
            Game::QuakeWorld
                if slot.is_some_and(|slot| slot.is_active() && slot.kind == SlotKind::HostBot) =>
            {
                self.bot_reconnect_quakeworld(id);
                self.bot_changes.push(BotChange::Joined { id, skill });
                return Ok(true);
            }
            Game::QuakeWorld | Game::Quake | Game::Hexen2 => {}
        }
        if !slot.is_some_and(|slot| !slot.is_active()) {
            return Ok(false);
        }
        self.bring_in_bot(progs, id, skill, Some(name))
            .map(|()| true)
    }

    /// Slot `id`, not active, connected as a bot the host drives and brought in (BOT-1.2).
    fn bring_in_bot(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        skill: Skill,
        name: Option<&[u8]>,
    ) -> Result<(), WorldError> {
        let name = self.bot_name(name);
        let (top, bottom) = BOT_COLOURS.get(id.slot()).copied().unwrap_or_default();
        match self.game() {
            Game::QuakeWorld => {
                if self.bring_in_bot_quakeworld(progs, id, &name, (top, bottom))? {
                    self.bot_changes.push(BotChange::Joined { id, skill });
                }
                return Ok(());
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.signon_connect(progs, id, SlotKind::HostBot)?;
        let mut named = b"name \"".to_vec();
        named.extend_from_slice(&name);
        named.extend_from_slice(b"\"\n");
        let mut sent = vec![named];
        // BOT-10.1: a Hexen II bot sends its class between the two, as a client does.
        match self.game() {
            Game::Hexen2 => {
                let class = self.class_in_turn(id).number();
                sent.push(format!("playerclass {class}\n").into_bytes());
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        sent.push(format!("color {top} {bottom}\n").into_bytes());
        for text in sent {
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .client_command(id.edict(), &text, ClientStage::Connecting)
                .map_err(WorldError::Frame)?;
        }
        for stage in [Signon::Prespawn, Signon::Spawn, Signon::Begin] {
            self.signon(progs, id, stage)?;
            // PHYS-10.8: the spawn stage's frame ends with `SV_UpdateToReliableMessages`.
            if stage == Signon::Spawn {
                SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                    .update_to_reliable_messages();
            }
        }
        self.bot_changes.push(BotChange::Joined { id, skill });
        Ok(())
    }

    /// `removebot`'s bot (BOT-1.2): the active bot the host drives named `name`, ASCII case
    /// apart, or with no name the one in the highest slot, dropped as `SV_DropClient` drops a
    /// client (NET-7.9). Returns its slot, `None` when there is no such bot.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when its `ClientDisconnect` fails.
    pub fn remove_bot(
        &mut self,
        progs: &Progs<'_>,
        name: Option<&[u8]>,
    ) -> Result<Option<ClientId>, WorldError> {
        let found = self
            .builtins
            .messages
            .clients
            .iter()
            .filter(|(_, slot)| slot.is_active() && slot.kind == SlotKind::HostBot)
            .filter(|(_, slot)| name.is_none_or(|name| slot.name.eq_ignore_ascii_case(name)))
            .map(|(id, _)| id)
            .last();
        let Some(id) = found else {
            return Ok(None);
        };
        self.disconnect(progs, id)?;
        self.bot_changes.push(BotChange::Left(id));
        Ok(Some(id))
    }

    /// The bots that came and went since the last call, in order (BOT-1.5).
    pub fn take_bot_changes(&mut self) -> Vec<BotChange> {
        core::mem::take(&mut self.bot_changes)
    }

    /// Each active slot the host drives, first to last.
    #[must_use]
    pub fn host_bots(&self) -> Vec<ClientId> {
        self.builtins
            .messages
            .clients
            .iter()
            .filter(|(_, slot)| slot.is_active() && slot.kind == SlotKind::HostBot)
            .map(|(id, _)| id)
            .collect()
    }

    /// The text `centerprint` last showed the bot in slot `id`, once: `None` when it has been
    /// shown none since this was last asked (BOT-1.9).
    pub fn take_centre_print(&mut self, id: ClientId) -> Option<Vec<u8>> {
        let slot = self.builtins.messages.clients.get_mut(id)?;
        slot.centre.take()
    }

    /// Slot `id`'s name, `None` for a slot not active.
    #[must_use]
    pub fn client_name(&self, id: ClientId) -> Option<Vec<u8>> {
        self.builtins
            .messages
            .clients
            .get(id)
            .filter(|slot| slot.is_active())
            .map(|slot| slot.name.clone())
    }

    /// What joins slot `id`, `None` for a slot not active.
    #[must_use]
    pub fn slot_kind(&self, id: ClientId) -> Option<SlotKind> {
        self.builtins
            .messages
            .clients
            .get(id)
            .filter(|slot| slot.is_active())
            .map(|slot| slot.kind)
    }

    /// The shapes of the level's brush models and what is linked in it.
    #[must_use]
    pub const fn collision(&self) -> &Collision {
        &self.builtins.collision
    }

    /// Every edict in use as a bot's mind reads it, the world first (BOT-1.6).
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "one list of the fields a bot reads, each named where its slot is found and where it is read"
    )]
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
        // The fields that name Hexen II puzzle pieces, each resolved once.
        let pieces = match self.game() {
            Game::Hexen2 => PIECE_FIELDS
                .iter()
                .filter_map(|name| self.field_slot(name))
                .collect(),
            Game::Quake | Game::QuakeWorld => Vec::new(),
        };
        let pieces_of = |n: usize| {
            let mut named: Vec<Vec<u8>> = Vec::new();
            for &slot in &pieces {
                let piece = self
                    .string_value(progs, self.slot_of(n, FieldOffset::new(slot)))
                    .unwrap_or_default();
                if !piece.is_empty() && !named.contains(&piece) {
                    named.push(piece);
                }
            }
            named
        };
        let clients = self.builtins.messages.clients.max().get();
        let level = self.motion();
        let hexen2_body = |n: usize| {
            let slots = hexen2.as_ref().filter(|_| (1..=clients).contains(&n))?;
            let [
                class,
                blue,
                green,
                max_mana,
                max_health,
                flasks,
                flags2,
                a,
                b,
                c,
                d,
            ] = slots.map(|slot| {
                slot.map_or(0.0, |slot| self.slot_of(n, FieldOffset::new(slot)).as_f32())
            });
            Some(Hexen2Body {
                playerclass: class,
                bluemana: blue,
                greenmana: green,
                max_mana,
                max_health,
                cnt_h_boost: flasks,
                flags2,
                armour: [a, b, c, d],
            })
        };
        let client = |n: usize| {
            let ids = self.builtins.messages.clients.max().ids();
            ids.into_iter().find(|id| id.edict() == n)
        };
        let team = |n: usize| match self.game() {
            Game::Quake | Game::Hexen2 => {
                let number = team_number(n);
                if number > 0.0 {
                    Team::Number(number)
                } else {
                    Team::None
                }
            }
            Game::QuakeWorld => client(n)
                .map(|id| {
                    let info = self.builtins.mock.engine().cvars.info();
                    let userinfo = info.table(InfoTable::User(id.info_slot()));
                    userinfo.value_for_key(b"team")
                })
                .filter(|name| !name.is_empty())
                .map_or(Team::None, Team::Name),
        };
        (0..self.num_edicts())
            .filter(|&n| self.in_use(n))
            .map(|n| Body {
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
                team: team(n),
                modelindex: modelindex(n),
                waterlevel: waterlevel(n),
                motion: client(n).map_or(level, |id| self.motion_of(progs, id, level)),
                game: match self.game() {
                    Game::Quake => GameBody::Quake,
                    Game::QuakeWorld => GameBody::QuakeWorld,
                    Game::Hexen2 => GameBody::Hexen2(hexen2_body(n)),
                },
                pieces: pieces_of(n),
            })
            .collect()
    }

    /// The name a new bot is given (BOT-1.3): `name` with its quotes and control bytes left
    /// out, cut to 15 bytes; with none, or one that is left empty, the first of [`BOT_NAMES`]
    /// no active slot has, ASCII case apart, else `bot` and its slot's number from 1.
    fn bot_name(&self, name: Option<&[u8]>) -> Vec<u8> {
        let given: Vec<u8> = name
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|&c| c != b'"' && c >= b' ')
            .take(NAME_LENGTH)
            .collect();
        if !given.is_empty() {
            return given;
        }
        let clients = &self.builtins.messages.clients;
        let taken = |name: &str| {
            clients.iter().any(|(_, slot)| {
                slot.is_active() && slot.name.eq_ignore_ascii_case(name.as_bytes())
            })
        };
        if let Some(free) = BOT_NAMES.iter().find(|name| !taken(name)) {
            return free.as_bytes().to_vec();
        }
        let next = clients.free().map_or(0, |id| id.slot().saturating_add(1));
        format!("bot{next}").into_bytes()
    }

    /// The console's `addbot [skill] [name]` (BOT-1.2): a first argument of digits alone is the
    /// skill, `atoi` of it kept to 0 to 3, and the next the name; any other first argument is
    /// the name. With no skill the bot plays at the `skill` setting.
    pub(crate) fn addbot_command(&mut self, progs: &Progs<'_>, words: &Words) {
        let first = words.argv.get(1);
        let skill_given = first.is_some_and(|w| !w.is_empty() && w.iter().all(u8::is_ascii_digit));
        let (skill, name) = if skill_given {
            let level = first.map_or(0, |w| atoi(w));
            (
                Skill::from_setting(f32::from(i16::try_from(level).unwrap_or(i16::MAX))),
                words.argv.get(2),
            )
        } else {
            let setting = self.setting("skill").unwrap_or(0.0);
            (Skill::from_setting(setting), first)
        };
        match self.add_bot(progs, skill, name.map(Vec::as_slice)) {
            Ok(Some(_)) => {}
            Ok(None) => {
                let max = self.maxplayers().get();
                self.print_line(format!("{ADDBOT_NO_ROOM} ({max} max)\n"));
            }
            Err(error) => self.print_line(format!("{error}\n")),
        }
    }

    /// The console's `removebot [name]` (BOT-1.2).
    pub(crate) fn removebot_command(&mut self, progs: &Progs<'_>, words: &Words) {
        let name = words.argv.get(1).map(Vec::as_slice);
        match self.remove_bot(progs, name) {
            Ok(Some(_)) => {}
            Ok(None) => match name {
                Some(name) => {
                    let mut line = b"removebot: no bot named ".to_vec();
                    line.extend_from_slice(name);
                    line.push(b'\n');
                    self.print_line(line);
                }
                None => self.print_line("removebot: no bots\n"),
            },
            Err(error) => self.print_line(format!("{error}\n")),
        }
    }

    /// `Con_Printf` of a line to the host's console.
    fn print_line(&mut self, text: impl AsRef<[u8]>) {
        self.builtins.console_out.extend_from_slice(text.as_ref());
    }
}
