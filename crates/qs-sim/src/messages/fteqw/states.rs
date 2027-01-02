// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ents.c, SV_Snapshot_BuildStateQ1
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_makestatic
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, Bones_To_PosQuat4

//! What FTE's server says of an entity to a client that sees it (FTENET-3).

use std::rc::Rc;

use qc_builtins::FteHost;
use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{Logic, view_angles};
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int};
use qs_mdl::animated::{BoneMatrix, BoneSpace};
use qs_units::Vec3;

use super::snapshot::{EF_BLUE, EF_DIMLIGHT, EF_MUZZLEFLASH, EF_RED};
use crate::HALF;
use crate::builtins::PARM0;
use crate::clients::{ClientId, ClientSlot, Lifecycle};
use crate::collision::{Solid, whole};
use crate::messages::quakeworld::Delivery;
use crate::physics::MoveType;
use crate::protocol::fteqw::{
    BoneState, EntityState, GROWS_FROM_ORIGIN, SVC_SPAWN_STATIC, SVC_SPAWN_STATIC_HEXEN2,
    SolidSize, low_short, signed_short,
};
use crate::server::{FL_ONGROUND, ServerCall};

/// `modelflags` are the highest byte of the effects.
const MODEL_FLAGS_AT: u32 = 24;
const IT_INVULNERABILITY: i32 = 1 << 20;
const IT_QUAD: i32 = 1 << 22;
const EF_FLAG1: i32 = 1 << 4;
const EF_FLAG2: i32 = 1 << 5;
const DPEF_LOWPRECISION: i32 = 1 << 22;
/// `NQEF_NODRAW` and `H2EF_NODRAW`: the entity is not drawn.
const NQEF_NODRAW: i32 = 1 << 4;
const H2EF_NODRAW: i32 = 1 << 7;
/// `REEF_*`: the lights of a program of the re-release.
const REEF_QUADLIGHT: i32 = 1 << 4;
const REEF_PENTLIGHT: i32 = 1 << 5;
const REEF_CANDLELIGHT: i32 = 1 << 6;
/// `FL_CLASS_DEPENDENT`: Hexen II's entity has a model for each class.
const FL_CLASS_DEPENDENT: i32 = 1 << 21;
/// How many letters before its end a model's name has the class.
const CLASS_AT: usize = 5;

/// `RENDER_*`.
const RENDER_STEP: u8 = 1;
const RENDER_GLOWTRAIL: u8 = 1 << 1;
const RENDER_VIEWMODEL: u8 = 1 << 2;
const RENDER_EXTERIORMODEL: u8 = 1 << 3;
const RENDER_COLORMAPPED: u8 = 1 << 5;
/// The first `colormap` that is two rows of the palette.
const FIRST_ROWS: u16 = 1024;

/// The bits of a player's `pmovetype` beside how it moves.
const ON_GROUND: u8 = 1 << 7;
const HOLDS_JUMP: u8 = 1 << 6;

/// What one of each is in an entity's numbers.
const VELOCITY_SCALE: f32 = 8.0;
const LIGHT_SCALE: f32 = 1024.0;
const OWN_LIGHT_SCALE: f32 = 255.0;
const TINT_SCALE: f32 = 32.0;
const SIZE_SCALE: f32 = 16.0;
const GLOW_SCALE: f32 = 0.25;
/// All there is, of an entity that says how much of it there is.
const OPAQUE: f32 = 254.0;
const TURN_SCALE: f32 = 256.0;
const TURN: f32 = 360.0;
/// The pitch of the way down, in 256ths of a turn.
const DOWN_PITCH: f32 = 192.0;
/// `ANGLE2SHORT`.
const AIM_SCALE: f64 = 65536.0 / 360.0;

/// The byte that C makes of a float.
fn byte(value: f32) -> u8 {
    let [low, ..] = float_to_int(value).to_le_bytes();
    low
}

fn short(value: f32) -> u16 {
    low_short(float_to_int(value))
}

/// The parts of a colour, where 32 is as the model is, which 0 of every part is too.
fn tint(color: Vec3, part: impl Fn(f32) -> u8) -> [u8; 3] {
    let color = if color.is_zero() {
        Vec3::splat(1.0)
    } else {
        color
    };
    color.get().map(|value| part(value * TINT_SCALE))
}

/// The way that an entity falls, as a client is sent it: 0 for down.
fn gravity(way: Vec3) -> [u8; 2] {
    const DOWN: f32 = -1.0;
    #[expect(
        clippy::float_cmp_const,
        reason = "spec FTENET-3.9: `gravitydir[2] == -1`, compared exactly"
    )]
    if way.z() == DOWN {
        return [0; 2];
    }
    let [pitch, yaw, _] = view_angles(way.get());
    [
        byte(pitch / TURN * TURN_SCALE - DOWN_PITCH),
        byte(yaw / TURN * TURN_SCALE),
    ]
}

/// `Bones_To_PosQuat4`: a bone's place and its turn.
fn sent_bone(bone: &BoneMatrix) -> BoneState {
    const PLACE_SCALE: f32 = 64.0;
    const TURN_SCALE: f32 = 32767.0;
    let BoneMatrix([[xx, xy, xz, x], [yx, yy, yz, y], [zx, zy, zz, z]]) = *bone;
    let root = |sum: f32| {
        let root = sum.sqrt();
        (HALF * root, HALF / root)
    };
    let turn = if xx + yy + zz > 0.0 {
        let (half, inverse) = root(1.0 + (xx + yy + zz));
        [
            (zy - yz) * inverse,
            (xz - zx) * inverse,
            (yx - xy) * inverse,
            half,
        ]
    } else if xx > yy && xx > zz {
        let (half, inverse) = root(1.0 + xx - yy - zz);
        [
            half,
            (yx + xy) * inverse,
            (xz + zx) * inverse,
            (zy - yz) * inverse,
        ]
    } else if yy > zz {
        let (half, inverse) = root(1.0 + yy - xx - zz);
        [
            (yx + xy) * inverse,
            half,
            (zy + yz) * inverse,
            (xz - zx) * inverse,
        ]
    } else {
        let (half, inverse) = root(1.0 + zz - xx - yy);
        [
            (xz + zx) * inverse,
            (zy + yz) * inverse,
            half,
            (yx - xy) * inverse,
        ]
    };
    let [.., w] = turn;
    let length = turn.iter().map(|part| part * part).sum::<f32>();
    let scale = match length {
        0.0 => 0.0,
        length if w >= 0.0 => -TURN_SCALE / length.sqrt(),
        length => TURN_SCALE / length.sqrt(),
    };
    let [qx, qy, qz, qw] = turn.map(|part| part * scale);
    let [x, y, z] = [x, y, z].map(|part| part * PLACE_SCALE);
    [x, y, z, qx, qy, qz, qw].map(|part| signed_short(float_to_int(part)))
}

/// The message that tells a client of an entity which stays as it is (FTENET-3.8).
pub(super) const fn static_command(game: Game) -> u8 {
    match game {
        Game::Quake | Game::QuakeWorld => SVC_SPAWN_STATIC,
        Game::Hexen2 => SVC_SPAWN_STATIC_HEXEN2,
    }
}

impl ServerCall<'_, '_, '_> {
    /// `PF_makestatic` (FTENET-3.8): entity 0 becomes one that never moves, which only the
    /// clients keep.
    pub(super) fn makestatic(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let sent = self.sent_state(n, None);
        let bytes = self.message_of(|message| {
            message.write_byte(static_command(self.game()).into());
            message.write_whole_entity(&sent);
        });
        self.server.fte.statics.push(bytes);
        self.free_entity(EdictNumber::new(n));
        Ok(())
    }

    /// `ED_Free`: takes `entity` out of the map and frees it, when it may be (FTEBI-15.9).
    fn free_entity(&mut self, entity: EdictNumber) {
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        if !engine.can_free(machine, progs, entity) {
            return;
        }
        machine.edicts_mut().free(entity, engine.clock);
        FteHost::unlink(&mut *self.server, entity);
    }

    /// Tells each client of the entities that never move, while there is room.
    pub(super) fn tell_statics(&mut self) -> Result<(), RunError> {
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            while self.is_playing(id) && self.has_room(id) {
                let known = self.viewing(id).statics;
                let Some(next) = self.server.fte.statics.get(known).cloned() else {
                    break;
                };
                self.viewing(id).statics = known.saturating_add(1);
                self.send(id, Delivery::Reliable, &next)?;
            }
        }
        Ok(())
    }

    /// `SV_Snapshot_BuildStateQ1`: entity `n` as `viewer` is told of it, or as everyone is.
    pub(super) fn sent_state(&self, n: usize, viewer: Option<ClientId>) -> EntityState {
        let entity = |name: &str| self.edict_of(self.progs_raw(n, name));
        let is_viewers = |name: &str| {
            let named = self.progs_raw(n, name) != 0;
            named && viewer.is_some_and(|viewer| viewer.edict() == entity(name))
        };
        let mut sent = EntityState {
            entity: EdictNumber::new(n),
            model: short(self.float(n, "modelindex")),
            second_model: short(self.progs_float(n, "vw_index")),
            frame: short(self.float(n, "frame")),
            effects: self.sent_effects(n, viewer),
            origin: self.vector(n, "origin"),
            angles: self.angles(n, "angles"),
            skin: float_to_int(self.float(n, "skin")).cast_unsigned(),
            colormap: short(self.float(n, "colormap")),
            scale: match self.progs_float(n, "scale") {
                0.0 => EntityState::default().scale,
                scale => byte((scale * SIZE_SCALE).clamp(1.0, u8::MAX.into())),
            },
            fatness: byte(self.progs_float(n, "fatness")).cast_signed(),
            draw_flags: self.draw_flags(n),
            own_light: byte(self.progs_float(n, "abslight") * OWN_LIGHT_SCALE),
            tint: tint(self.progs_vector(n, "colormod"), |part| {
                byte(part.clamp(0.0, u8::MAX.into()))
            }),
            glow: tint(self.progs_vector(n, "glowmod"), byte),
            opacity: self.opacity(n, viewer),
            glow_size: byte(self.progs_float(n, "glow_size") * GLOW_SCALE),
            glow_color: byte(self.progs_float(n, "glow_color")),
            light: self.light_of(n),
            light_style: byte(self.progs_float(n, "style")),
            light_flags: byte(self.progs_float(n, "pflags")),
            tag_entity: u32::try_from(entity("tag_entity")).unwrap_or(0),
            tag: short(self.progs_float(n, "tag_index")),
            solid: self.sent_solid(n, viewer),
            gravity: gravity(self.gravity_way(n)),
            trail_effect: short(self.progs_float(n, "traileffectnum")),
            steady_effect: short(self.progs_float(n, "emiteffectnum")),
            ..EntityState::default()
        };
        let mut looks = |flag: u8, is_so: bool| {
            if is_so {
                sent.render_flags |= flag;
            }
        };
        looks(
            RENDER_VIEWMODEL,
            self.progs_raw(n, "viewmodelforclient") != 0,
        );
        looks(RENDER_EXTERIORMODEL, is_viewers("exteriormodeltoclient"));
        looks(RENDER_GLOWTRAIL, self.progs_float(n, "glow_trail") != 0.0);
        looks(
            RENDER_STEP,
            matches!(self.movetype(n), MoveType::None | MoveType::Step),
        );
        looks(RENDER_COLORMAPPED, sent.colormap >= FIRST_ROWS);
        let is_no_player = sent.colormap > u8::MAX.into() && sent.colormap < FIRST_ROWS;
        if viewer.is_some() && is_no_player {
            sent.colormap = 0;
        }
        let base_bone = self.progs_float(n, "basebone");
        if base_bone < 0.0 {
            if viewer.is_some() {
                sent.bones = self.sent_bones(n);
            }
        } else {
            sent.base_bone = byte(base_bone);
            sent.base_frame = short(self.progs_float(n, "baseframe"));
        }
        if let Some(viewer) = viewer {
            self.add_motion(n, viewer, &mut sent);
        }
        match self.game() {
            Game::Hexen2 => self.look_as_hexen2(n, viewer, &mut sent),
            Game::Quake | Game::QuakeWorld => {}
        }
        sent
    }

    /// The class of Hexen II that client `id` plays.
    fn class_of(&self, id: ClientId) -> Option<f32> {
        let slot = self.server.clients.get(id);
        match slot.map(ClientSlot::lifecycle) {
            Some(Lifecycle::Hexen2(client)) => {
                Some(client.playerclass).filter(|class| *class != 0.0)
            }
            Some(Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_)) | None => None,
        }
    }

    /// The name of the model that entity `n` has.
    pub(super) fn model_text(&self, n: usize) -> Vec<u8> {
        let index = whole(self.float(n, "modelindex"));
        let names = self
            .server
            .builtins
            .engine()
            .precache_names(Precache::Model);
        let name = index.and_then(|index| names.get(index));
        name.map_or_default(|name| name.as_bytes().to_vec())
    }

    /// What a player has that others do not (FTENET-3.2).
    fn add_motion(&self, n: usize, viewer: ClientId, sent: &mut EntityState) {
        let player = ClientId::of_edict(n);
        let player = player.filter(|id| self.server.clients.get(*id).is_some());
        let movetype = self.float(n, "movetype");
        let Some(player) = player.filter(|_| movetype != 0.0) else {
            return;
        };
        let velocity = self.vector(n, "velocity");
        sent.velocity = (velocity * VELOCITY_SCALE)
            .get()
            .map(|part| signed_short(float_to_int(part)));
        sent.aim = self
            .angles(n, "v_angle")
            .map(|angle| signed_short(double_to_int(f64::from(angle) * AIM_SCALE)));
        let Some(moved) = self.moved_by_commands(player) else {
            return;
        };
        sent.movetype = byte(movetype);
        if self.flags(n) & FL_ONGROUND != 0 {
            sent.movetype |= ON_GROUND;
        }
        if moved.holds_jump {
            sent.movetype |= HOLDS_JUMP;
        }
        if player != viewer {
            sent.movement = self
                .progs_vector(n, "movement")
                .get()
                .map(|part| signed_short(float_to_int(part)));
            sent.age = moved.age;
        }
    }

    /// `effects`, with the flash that the server has seen (FTENET-3.4).
    fn sent_effects(&self, n: usize, viewer: Option<ClientId>) -> u32 {
        let mut effects = float_to_int(self.float(n, "effects"));
        effects |= float_to_int(self.progs_float(n, "modelflags")).wrapping_shl(MODEL_FLAGS_AT);
        effects &= !DPEF_LOWPRECISION;
        if viewer.is_some() && self.server.fte.flashes.contains(&n) {
            effects |= EF_MUZZLEFLASH;
        }
        match self.server.builtins.engine().logic() {
            Logic::Original => {}
            Logic::Rerelease => {
                let old = effects;
                effects &= !(REEF_QUADLIGHT | REEF_PENTLIGHT | REEF_CANDLELIGHT);
                if old & REEF_QUADLIGHT != 0 {
                    effects |= EF_BLUE;
                }
                if old & REEF_PENTLIGHT != 0 {
                    effects |= EF_RED;
                }
            }
        }
        effects.cast_unsigned()
    }

    /// `drawflags`, which a program that is not Hexen II's may do without (FTENET-3.5).
    fn draw_flags(&self, n: usize) -> u8 {
        let own = self.progs_field(n, "drawflags");
        own.map_or_else(
            || match self.game() {
                Game::Quake | Game::QuakeWorld => GROWS_FROM_ORIGIN,
                Game::Hexen2 => 0,
            },
            |flags| byte(flags.as_f32()),
        )
    }

    /// How much there is of entity `n` for `viewer`, who may see only its ghost (FTENET-3.6).
    fn opacity(&self, n: usize, viewer: Option<ClientId>) -> u8 {
        let all = match self.progs_float(n, "alpha") {
            0.0 => u8::MAX,
            alpha => byte((alpha * OPAQUE).clamp(1.0, OPAQUE)),
        };
        let Some(viewer) = viewer else {
            return all;
        };
        let seen = self.dimension(viewer.edict(), "dimension_see");
        let ghost = float_to_int(self.progs_float(n, "dimension_ghost"));
        if seen & ghost == 0 || seen & self.dimension(n, "dimension_seen") & !ghost != 0 {
            return all;
        }
        let part = match self.progs_float(n, "dimension_ghost_alpha") {
            0.0 => HALF,
            part => part,
        };
        byte(f32::from(all) * part)
    }

    /// The light that entity `n` gives.
    fn light_of(&self, n: usize) -> [u16; 4] {
        let [red, green, blue] = self
            .progs_vector(n, "color")
            .get()
            .map(|part| short(part * LIGHT_SCALE));
        [red, green, blue, short(self.progs_float(n, "light_lev"))]
    }

    /// What entity `n` is to the moves that `viewer` predicts (FTENET-3.3).
    fn sent_solid(&self, n: usize, viewer: Option<ClientId>) -> SolidSize {
        let owner = self.edict_of(self.entity_raw(n, "owner"));
        if viewer.is_some_and(|viewer| viewer.edict() == owner) {
            return SolidSize::NOT;
        }
        let is_volume = self.float(n, "skin") < 0.0;
        match self.solid(n) {
            Solid::Bsp => SolidSize::MODEL,
            _ if is_volume && self.float(n, "modelindex") != 0.0 => SolidSize::MODEL,
            Solid::Not if is_volume => SolidSize::MODEL,
            Solid::BBox | Solid::SlideBox => SolidSize::of(self.box_of(n)),
            _ if is_volume => SolidSize::of(self.box_of(n)),
            Solid::Not
            | Solid::Trigger
            | Solid::Corpse
            | Solid::Ladder
            | Solid::Portal
            | Solid::BspTrigger
            | Solid::Other(_) => SolidSize::NOT,
        }
    }

    /// The bones of the skeleton that entity `n` wears, when each is told from its parent.
    fn sent_bones(&self, n: usize) -> Rc<[BoneState]> {
        let shown = self.frame_state(n);
        let placed = shown.state().placed;
        placed.map_or_default(|placed| match placed.space {
            BoneSpace::Relative => placed.bones.iter().map(sent_bone).collect(),
            BoneSpace::Absolute => Rc::default(),
        })
    }

    /// What Hexen II's entities have beside, and what its effects are to a client
    /// (FTENET-3.7).
    fn look_as_hexen2(&self, n: usize, viewer: Option<ClientId>, sent: &mut EntityState) {
        let class = viewer.and_then(|viewer| self.class_of(viewer));
        if let Some(class) = class
            && self.flags(n) & FL_CLASS_DEPENDENT != 0
        {
            let mut name = self.model_text(n);
            let at = name.len().checked_sub(CLASS_AT).filter(|at| *at > 0);
            if let Some(letter) = at.and_then(|at| name.get_mut(at)) {
                *letter = b'0'.saturating_add(byte(class));
            }
            let name = String::from_utf8(name).unwrap_or_default();
            let engine = self.server.builtins.engine();
            let index = engine.precache_index(Precache::Model, &name).unwrap_or(0);
            sent.model = u16::try_from(index).unwrap_or(0);
        }
        if viewer.is_none() {
            return;
        }
        let mut effects = sent.effects.cast_signed();
        if effects & H2EF_NODRAW != 0 {
            effects = 0;
            sent.model = 0;
            sent.frame = 0;
            sent.colormap = 0;
            sent.own_light = 0;
            sent.skin = 0;
            sent.draw_flags = 0;
        }
        if n <= self.server.clients.max().get() {
            if effects & NQEF_NODRAW != 0 {
                sent.model = 0;
            }
            effects &= !(EF_FLAG1 | EF_FLAG2);
        }
        if effects & EF_DIMLIGHT != 0 && effects & (EF_RED | EF_BLUE) == 0 {
            let items = float_to_int(self.float(n, "items"));
            let lights = [(IT_INVULNERABILITY, EF_RED), (IT_QUAD, EF_BLUE)];
            let lights = lights.iter().filter(|(item, _)| items & item != 0);
            let lights = lights.fold(0, |all, (_, light)| all | light);
            if lights != 0 {
                effects = effects & !EF_DIMLIGHT | lights;
            }
        }
        sent.effects = effects.cast_unsigned();
    }
}
