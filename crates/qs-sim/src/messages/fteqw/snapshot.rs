// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ents.c, SV_Snapshot_BuildQ1, SV_AddCameraEntity, SV_Snapshot_SetupPVS, SV_WriteEntitiesToClient, SV_GibFilterAdd, SV_GibFilterInit, SV_GibFilter, Cull_Traceline

//! Which entities FTE's server tells a client of (FTENET-2).

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::engine_state::Precache;
use qc_builtins::info::InfoTable;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Bounds, Vec3};

use super::deltas::{ToldEntities, Viewer};
use super::program_entities::ProgramEntities;
use super::stats::ToldStats;
use crate::POINT;
use crate::clients::{ClientId, ClientSlot};
use crate::collision::{Contents, MoveFlags, Solid, world_move_past};
use crate::messages::{BIT_MASK, BYTE_SHIFT, Message, Overflow};
use crate::protocol::fteqw::EntityState;
use crate::server::ServerCall;
use crate::user_commands::atoi;

/// `PVSF_*`: how far away an entity may be for a client to be told of it.
const PVSF_MODE_MASK: i32 = 3;
const PVSF_USE_PHS: i32 = 2;
/// `PVSF_NOREMOVE`: a client keeps the entity when it is not told of it any more.
pub(super) const PVSF_NO_REMOVE: i32 = 1 << 7;
/// The most entities that hold one another.
const LONGEST_CHAIN: usize = 10;
/// `SV_PVS_CAMERAS`: the most eyes that are looked through one by one.
const CAMERAS: usize = 16;

/// `EF_*`.
const EF_BRIGHTFIELD: i32 = 1;
pub(super) const EF_MUZZLEFLASH: i32 = 1 << 1;
const EF_BRIGHTLIGHT: i32 = 1 << 2;
pub(super) const EF_DIMLIGHT: i32 = 1 << 3;
pub(super) const EF_BLUE: i32 = 1 << 6;
pub(super) const EF_RED: i32 = 1 << 7;
const EF_NODEPTHTEST: i32 = 1 << 13;
/// What a client may see the light of though it does not see the entity.
const SHINES: i32 =
    EF_DIMLIGHT | EF_BLUE | EF_RED | EF_BRIGHTLIGHT | EF_BRIGHTFIELD | EF_NODEPTHTEST;
/// `PFLAGS_FULLDYNAMIC`: the entity gives light, whether or not it has a model.
const PFLAGS_FULLDYNAMIC: i32 = 1 << 7;
/// The places that are tried in a box to see whether a client sees it: the tries, and how long one
/// that is seen counts as seen.
const PLAYER_TRIES: (usize, f64) = (8, 0.2);
const OTHER_TRIES: (usize, f64) = (2, 1.0);
/// How far over its lowest corners a box is looked at.
const OVER_FLOOR: f32 = 0.1;

/// What the server has told a client, and what it knows of how the client looks.
#[derive(Clone, Debug, Default)]
pub(crate) struct Viewing {
    pub(super) entities: ToldEntities,
    pub(super) program: ProgramEntities,
    pub(super) stats: ToldStats,
    /// `lastseen_time`: until when each entity counts as seen.
    seen: BTreeMap<usize, f64>,
    /// How many of the entities that never move it has been told of.
    pub(super) statics: usize,
}

/// `gibfilter_t`: the frames of a model that a client that wants no gibs is not told of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gib {
    model: i32,
    first: i32,
    last: i32,
}

/// `pvscamera_t`: where a client looks from.
struct Cameras {
    /// The entity that looks, unless it is a place in the map, and its eyes.
    eyes: Vec<(Option<usize>, Vec3)>,
    /// The leaves that one of them sees.
    seen: Vec<u8>,
}

/// Who tells a client of an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Teller {
    /// The engine, with what the entity's fields say.
    Engine,
    /// The entity's `SendEntity`, which writes to the client's own program.
    Program,
}

/// Whether a client is told of an entity because of what it sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    No,
    /// Whatever is between them.
    Always,
    /// When nothing hides this entity, which is the one or the one that holds it.
    Unhidden(usize),
}

impl ServerCall<'_, '_, '_> {
    /// The start of the messages of a frame.
    pub(crate) fn start_snapshots(&mut self) {
        self.server.fte.flashes.clear();
        self.take_send_flags();
    }

    /// `SV_WriteEntitiesToClient`: the message that tells client `id` of the entities that it may
    /// see, and of the ones that its own program is told of.
    pub(crate) fn entities_message(&mut self, id: ClientId) -> Result<Vec<u8>, RunError> {
        let cameras = (!self.is_on("sv_nopvs")).then(|| self.cameras_of(id));
        let (sent, programs) = self.snapshot(id, cameras.as_ref())?;
        let slot = self.server.clients.get(id);
        let viewer = Viewer {
            own: Some(EdictNumber::new(id.edict())),
            followed: slot
                .and_then(ClientSlot::followed)
                .map(|followed| EdictNumber::new(followed.edict())),
        };
        let keeps: BTreeSet<usize> = (1..self.vm.machine_view().edicts().num_edicts())
            .filter(|n| self.is_kept(*n))
            .collect();
        let time = double_to_float(self.clock());
        let mut told = core::mem::take(&mut self.viewing(id).entities);
        let mut message = self.part_of_message();
        told.tell(&mut message, viewer, time, sent, |entity| {
            keeps.contains(&entity.index())
        });
        let mut bytes = message.take();
        self.viewing(id).entities = told;
        bytes.extend(self.program_entities_message(id, &programs)?);
        Ok(bytes)
    }

    /// A message that is written in parts, which has no end of its own.
    pub(super) fn part_of_message(&self) -> Message {
        Message::new(usize::MAX, Overflow::Fatal).with_protocol(self.message_protocol())
    }

    /// The box of entity `n`.
    pub(super) fn box_of(&self, n: usize) -> Bounds {
        Bounds::new(self.vector(n, "mins"), self.vector(n, "maxs"))
    }

    /// Client `id` comes in again, and knows nothing.
    pub(crate) fn forget_view(&mut self, id: ClientId) {
        self.server.fte.views.remove(&id);
    }

    /// What the server has told client `id`.
    pub(super) fn viewing(&mut self, id: ClientId) -> &mut Viewing {
        self.server.fte.views.entry(id).or_default()
    }

    /// `csqcactive`: whether client `id` has a program that is told of entities.
    pub(super) fn is_listening(&self, id: ClientId) -> bool {
        let view = self.server.fte.views.get(&id);
        view.is_some_and(|view| view.program.is_listening())
    }

    /// `PVSF_NOREMOVE`.
    pub(super) fn is_kept(&self, n: usize) -> bool {
        float_to_int(self.progs_float(n, "pvsflags")) & PVSF_NO_REMOVE != 0
    }

    /// `SV_Snapshot_SetupPVS` (FTENET-2.2).
    fn cameras_of(&self, id: ClientId) -> Cameras {
        let n = id.edict();
        let over = self.vector(n, "view_ofs");
        let slot = self.server.clients.get(id);
        let own = slot.and_then(|slot| slot.fte.camera).unwrap_or(n);
        let followed = slot.and_then(ClientSlot::followed).map(ClientId::edict);
        let second = self.progs_raw(n, "view2");
        let mut cameras = Cameras {
            eyes: Vec::new(),
            seen: Vec::new(),
        };
        let mut look = |entity: Option<usize>, eye: Vec3| {
            if cameras.eyes.iter().any(|(other, _)| *other == entity) {
                return;
            }
            let seen = self.server.messages.vis.fat_pvs(eye);
            if cameras.eyes.is_empty() {
                cameras.seen = seen;
            } else {
                for (all, more) in cameras.seen.iter_mut().zip(seen) {
                    *all |= more;
                }
            }
            if cameras.eyes.len() < CAMERAS {
                cameras.eyes.push((entity, eye));
            }
        };
        for entity in [Some(own), followed].into_iter().flatten() {
            look(Some(entity), self.vector(entity, "origin") + over);
        }
        if second != 0 {
            let second = self.edict_of(second);
            look(Some(second), self.vector(second, "origin"));
        }
        if let Some(room) = self.server.fte.sky_room {
            look(None, room);
        }
        cameras
    }

    /// `SV_Snapshot_BuildQ1`: the entities that client `id` is told of, and the ones that its own
    /// program is told of.
    fn snapshot(
        &mut self,
        id: ClientId,
        cameras: Option<&Cameras>,
    ) -> Result<(Vec<EntityState>, Vec<usize>), RunError> {
        let viewer = id.edict();
        let listens = self.is_listening(id);
        let wants_no_gibs = self.wants_no_gibs(id);
        let mut sent = Vec::new();
        let mut programs = Vec::new();
        // The program may make another while it is asked about one.
        let mut n = 0_usize;
        loop {
            n = n.saturating_add(1);
            if n >= self.vm.machine_view().edicts().num_edicts() {
                break;
            }
            if self.is_free(n) || !self.is_shown_to(n, viewer)? {
                continue;
            }
            self.note_flash(n);
            let looks = cameras
                .is_some_and(|cameras| cameras.eyes.iter().any(|(entity, _)| *entity == Some(n)));
            let teller = if listens && self.progs_raw(n, "SendEntity") != 0 {
                Teller::Program
            } else {
                Teller::Engine
            };
            let sight = if looks {
                Sight::Always
            } else {
                self.sight(n, viewer, cameras, teller)
            };
            if sight == Sight::No
                || !looks && cameras.is_some() && wants_no_gibs && self.is_gib(n)
                || !self.is_drawn_for(n, viewer)
                || !looks && !self.is_in_sight_of(n, viewer)
            {
                continue;
            }
            if let (Sight::Unhidden(what), Some(cameras)) = (sight, cameras)
                && self.is_hidden(id, n, what, cameras)?
            {
                continue;
            }
            match teller {
                Teller::Program => programs.push(n),
                Teller::Engine => sent.push(self.sent_state(n, Some(id))),
            }
        }
        Ok((sent, programs))
    }

    /// `customizeentityforclient`: whether the program has entity `n` shown to player `viewer`
    /// (FTENET-2.3).
    fn is_shown_to(&mut self, n: usize, viewer: usize) -> Result<bool, RunError> {
        let function = self.progs_raw(n, "customizeentityforclient");
        if function == 0 {
            return Ok(true);
        }
        for (name, entity) in [("self", n), ("other", viewer)] {
            let value = self.value_of(entity);
            self.set_global(name, Slot::from_i32(value));
        }
        self.run(function)?;
        Ok(self.returned() != 0.0)
    }

    /// A muzzle flash is shown in one message (FTENET-2.4).
    fn note_flash(&mut self, n: usize) {
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => {
                let effects = float_to_int(self.float(n, "effects"));
                if effects & EF_MUZZLEFLASH != 0 {
                    self.set_float(n, "effects", int_to_float(effects & !EF_MUZZLEFLASH));
                    self.server.fte.flashes.insert(n);
                }
            }
        }
    }

    /// Whether entity `n` is near enough for player `viewer` (FTENET-2.5, FTENET-2.6).
    fn sight(&self, n: usize, viewer: usize, cameras: Option<&Cameras>, teller: Teller) -> Sight {
        let held_by = self.progs_raw(n, "viewmodelforclient");
        if held_by != 0 {
            return if self.edict_of(held_by) == viewer {
                Sight::Always
            } else {
                Sight::No
            };
        }
        let gives_light = float_to_int(self.progs_float(n, "pflags")) & PFLAGS_FULLDYNAMIC != 0;
        if teller == Teller::Engine
            && !self.has_model(n)
            && !gives_light
            && self.float(n, "skin") >= 0.0
        {
            return Sight::No;
        }
        let Some(cameras) = cameras else {
            return Sight::Always;
        };
        if float_to_int(self.float(n, "effects")) & EF_NODEPTHTEST != 0 {
            return Sight::Always;
        }
        match float_to_int(self.progs_float(n, "pvsflags")) & PVSF_MODE_MASK {
            PVSF_USE_PHS if self.is_heard_by(n, viewer) => Sight::Always,
            PVSF_USE_PHS => Sight::No,
            mode if mode > PVSF_USE_PHS => Sight::Always,
            _ => self.sight_of_holder(n, viewer, cameras),
        }
    }

    /// The same for an entity that has to be in a leaf that the client sees. The one that holds it
    /// stands for it.
    fn sight_of_holder(&self, n: usize, viewer: usize, cameras: &Cameras) -> Sight {
        let mut holder = n;
        for _ in 0..LONGEST_CHAIN {
            match self.progs_raw(holder, "tag_entity") {
                0 => break,
                next => holder = self.edict_of(next),
            }
        }
        if holder != n {
            if holder == viewer {
                return Sight::Always;
            }
            let held_by = self.progs_raw(holder, "viewmodelforclient");
            if held_by != 0 {
                return if self.edict_of(held_by) == viewer {
                    Sight::Always
                } else {
                    Sight::No
                };
            }
        }
        if self.server.collision.in_pvs(holder, &cameras.seen) {
            Sight::Unhidden(holder)
        } else {
            Sight::No
        }
    }

    /// `PVSF_USEPHS`: whether what entity `n` does is heard where player `viewer` is.
    fn is_heard_by(&self, n: usize, viewer: usize) -> bool {
        let vis = &self.server.messages.vis;
        let leaf_of = |entity| {
            let leaf = vis.point_in_leaf(self.vector(entity, "origin"));
            leaf.filter(|leaf| *leaf > 0)
        };
        let (Some(from), Some(to)) = (leaf_of(viewer), leaf_of(n)) else {
            return true;
        };
        vis.phs.get(from).is_none_or(|row| {
            let cluster = to.saturating_sub(1);
            let byte = cluster >> BYTE_SHIFT;
            let bit = cluster & BIT_MASK;
            row.get(byte).is_none_or(|heard| heard & (1 << bit) != 0)
        })
    }

    /// `nodrawtoclient` and `drawonlytoclient` (FTENET-2.3).
    fn is_drawn_for(&self, n: usize, viewer: usize) -> bool {
        let named = |name| match self.progs_raw(n, name) {
            0 => None,
            entity => Some(self.edict_of(entity)),
        };
        named("nodrawtoclient") != Some(viewer)
            && named("drawonlytoclient").is_none_or(|only| only == viewer)
    }

    /// Whether player `viewer` sees a dimension that entity `n` is in (FTENET-2.3).
    fn is_in_sight_of(&self, n: usize, viewer: usize) -> bool {
        let shown = self.dimension(n, "dimension_seen")
            | float_to_int(self.progs_float(n, "dimension_ghost"));
        self.dimension(viewer, "dimension_see") & shown != 0
    }

    /// `Cull_Traceline`, when the server asks for it: whether the map hides entity `what` from
    /// client `id`, which would be told of entity `n` (FTENET-2.7).
    fn is_hidden(
        &mut self,
        id: ClientId,
        n: usize,
        what: usize,
        cameras: &Cameras,
    ) -> Result<bool, RunError> {
        let culls = |name| self.is_on(name);
        let is_player = n <= self.server.clients.max().get();
        let is_asked = culls("sv_cullentities_trace") || is_player && culls("sv_cullplayers_trace");
        let shines = float_to_int(self.float(n, "effects")) & SHINES != 0;
        let is_near = float_to_int(self.progs_float(n, "pvsflags")) & PVSF_MODE_MASK == 0;
        if !is_asked || shines || !is_near || self.solid(what) == Solid::Bsp {
            return Ok(false);
        }
        if self.model_text(what).starts_with(b"*") {
            return Ok(false);
        }
        let origin = self.vector(what, "origin");
        let size = self.box_of(what);
        if self.is_on("sv_cullentities_trace") {
            let (tries, lasts) = if what <= self.server.clients.max().get() {
                PLAYER_TRIES
            } else {
                OTHER_TRIES
            };
            for (_, eye) in &cameras.eyes {
                for _ in 0..tries {
                    let part = Vec3::from(Axis::ALL.map(|_| self.random_part()));
                    let place = origin + size.mins() + size.size().mul_each(part);
                    if self.is_open(*eye, place)? {
                        let until = self.server.frames.now + lasts;
                        self.viewing(id).seen.insert(n, until);
                        return Ok(false);
                    }
                }
            }
            let now = self.server.frames.now;
            let until = self.viewing(id).seen.get(&n).copied().unwrap_or(0.0);
            return Ok(until < now);
        }
        let lifted = size.mins() + Vec3::new(0.0, 0.0, OVER_FLOOR);
        for (_, eye) in &cameras.eyes {
            if self.is_open(*eye, origin)? {
                return Ok(false);
            }
        }
        for (_, eye) in &cameras.eyes {
            for corner in 0..1_u8 << Axis::ALL.len() {
                let part = |bit: u8, low: f32, high: f32| {
                    if corner & (1 << bit) == 0 { high } else { low }
                };
                let corner = Vec3::new(
                    part(0, lifted.x(), size.maxs().x()),
                    part(1, lifted.y(), size.maxs().y()),
                    part(2, lifted.z(), size.maxs().z()),
                );
                if self.is_open(*eye, origin + corner)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// `frandom`.
    fn random_part(&mut self) -> f32 {
        const MOST: f32 = 32767.0;
        let number = u16::try_from(self.rand()).unwrap_or(u16::MAX);
        f32::from(number) / MOST
    }

    /// Whether nothing of the map is between two places.
    fn is_open(&mut self, from: Vec3, to: Vec3) -> Result<bool, RunError> {
        let line = (from, POINT, POINT, to);
        let met = world_move_past(self, line, MoveFlags::WORLD_ONLY, 0, Some(Contents::SOLID));
        let trace = met.map_err(|error| self.error(error))?.impact.trace;
        Ok(trace.fraction >= 1.0 && !trace.startsolid)
    }

    /// `client->gibfilter`.
    fn wants_no_gibs(&self, id: ClientId) -> bool {
        let text = self.info_text(InfoTable::User(id.info_slot()), b"nogib");
        atoi(&text) != 0
    }

    /// `SV_GibFilter` (FTENET-2.8).
    fn is_gib(&mut self, n: usize) -> bool {
        if self.server.fte.gibs.is_none() {
            self.server.fte.gibs = Some(self.gibs());
        }
        let model = float_to_int(self.float(n, "modelindex"));
        let frame = float_to_int(self.float(n, "frame"));
        let gibs = self.server.fte.gibs.iter().flatten();
        let mut of_model = gibs.filter(|gib| gib.model == model);
        of_model.any(|gib| (gib.first..=gib.last).contains(&frame))
    }

    /// `SV_GibFilterInit`: the models that a client that wants no gibs is not told of.
    fn gibs(&self) -> Vec<Gib> {
        const USUAL: &str = "0 -1 progs/gib1.mdl 0 -1 progs/gib2.mdl 0 -1 progs/gib3.mdl \
                             0 -1 progs/h_player.mdl";
        let file = (self.server.files)("gibfiltr.cfg");
        let text = file.unwrap_or_else(|| USUAL.as_bytes().to_vec());
        let mut words = self.words_in(&text).into_iter();
        let mut gibs = Vec::new();
        while let (Some(first), Some(last), Some(name)) = (words.next(), words.next(), words.next())
        {
            let index = String::from_utf8(name).ok().and_then(|name| {
                let engine = self.server.builtins.engine();
                engine.precache_index(Precache::Model, &name)
            });
            let Some(model) = index.and_then(|index| i32::try_from(index).ok()) else {
                continue;
            };
            let last = match atoi(&last) {
                -1 => i32::MAX,
                last => last,
            };
            gibs.push(Gib {
                model,
                first: atoi(&first).max(0),
                last,
            });
        }
        gibs
    }
}

#[cfg(test)]
mod tests;
