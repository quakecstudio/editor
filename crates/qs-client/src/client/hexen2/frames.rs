// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_parse.c, CL_EntityNum, CL_ParseUpdate, CL_ParseBaseline, CL_ParseServerMessage

//! Hexen II's entity updates (H2-18.3, H2-18.7): the frames the server's updates are read
//! against, `svc_reference`'s merge, `svc_clear_edicts` and the baselines.

use super::{BE_ON, CLEARED_FRAME, CLEARED_REFERENCE, H2_MAX_MODELS, Hexen2, Hexen2Entity, Looks};
use qc_vm::convert::double_to_float;
use qs_sim::protocol::THIRD_SHIFT;
use qs_sim::protocol::hexen2::{
    MAX_CLIENT_STATES, MAX_FRAMES, U_CLEAR_ENT, U_COLORMAP, U_EFFECTS, U_MOREBITS2, U_SCALE, U_SKIN,
};
use qs_units::{Axis, Vec3};

use super::super::{CLIENT_SIGNONS, Client, ParseError};
use crate::client::quake::SYNC_RANGE;
use crate::entity::{Baseline, Entity};
use crate::message::{
    BYTE_BITS, Reader, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_FRAME, U_LONGENTITY, U_MODEL, U_MOREBITS,
    U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_STEP,
};
use crate::models::Random;
use crate::view::AXES;

/// `cl.frames` and where in them the client stands (H2-18.7).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Deltas {
    /// `cl.frames`: 0 the base, 1 the frame being built, 2 the two merged.
    pub(super) frames: [Frame; 3],
    pub(super) need_build: Build,
    pub(super) current_frame: u8,
    pub(super) last_frame: u8,
    pub(super) reference_frame: u8,
    pub(super) current_sequence: u8,
    pub(super) last_sequence: u8,
    /// `cl.RemoveList` and `cl.NumToRemove`.
    pub(super) remove_list: [i32; MAX_CLIENT_STATES],
    pub(super) num_to_remove: i32,
}

impl Default for Deltas {
    fn default() -> Self {
        Self {
            frames: [Frame::default(), Frame::default(), Frame::default()],
            need_build: Build::Fresh,
            current_frame: CLEARED_FRAME,
            last_frame: CLEARED_REFERENCE,
            reference_frame: CLEARED_REFERENCE,
            current_sequence: CLEARED_FRAME,
            last_sequence: CLEARED_REFERENCE,
            remove_list: [0; MAX_CLIENT_STATES],
            num_to_remove: 0,
        }
    }
}

/// `entity_state2_t`: an entity as one of the client's frames keeps it (H2-18.7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct EntityState {
    index: i32,
    origin: Vec3,
    angles: [f32; AXES],
    modelindex: i32,
    frame: i32,
    colormap: i32,
    skin: i32,
    effects: i32,
    scale: u8,
    drawflags: u8,
    abslight: u8,
}

/// `client_frames2_t`: [`MAX_CLIENT_STATES`] entries, of which `count` are the frame's; the
/// rest keep what they last held, as `svc_reference`'s merge reads them (H2-18.7).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) states: Vec<EntityState>,
    pub(super) count: usize,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            states: vec![EntityState::default(); MAX_CLIENT_STATES],
            count: 0,
        }
    }
}

impl Frame {
    /// The index of entry `i`, read whether or not the frame has it, `None` past the array.
    pub(super) fn index_at(&self, i: usize) -> Option<i32> {
        self.states.get(i).map(|state| state.index)
    }
}

/// `cl.need_build` (H2-18.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Build {
    /// 0: the updates are read against frame 0 and kept nowhere.
    Done,
    /// 1: the updates are kept in frame 1 too.
    Building,
    /// 2: a new connection; the next reference starts the frames afresh.
    Fresh,
}

impl Hexen2 {
    /// Each entity of frame 0 with its model, which `svc_reference` marks on.
    pub(super) fn base_entities(&self) -> Vec<(i32, i32)> {
        let [base, ..] = &self.deltas.frames;
        base.states
            .iter()
            .take(base.count)
            .map(|state| (state.index, state.modelindex))
            .collect()
    }

    /// The `i`th entry of frame 0 whose index is `num`, as `CL_ParseUpdate` looks it up.
    pub(super) fn reference(&self, num: i32) -> Option<usize> {
        let [base, ..] = &self.deltas.frames;
        base.states
            .iter()
            .take(base.count)
            .position(|state| state.index == num)
    }

    /// `svc_reference` (H2-18.7): the frame and sequence read; a new sequence merges frame 1
    /// into frame 0 less the entities removed, when the reference frame is one the server can
    /// name; the entities of frame 0 are marked on and given their models.
    pub(super) fn read_reference(&mut self, r: &mut Reader<'_>) {
        self.deltas.last_frame = self.deltas.current_frame;
        self.deltas.last_sequence = self.deltas.current_sequence;
        self.deltas.current_frame = r.byte_u8();
        self.deltas.current_sequence = r.byte_u8();
        match self.deltas.need_build {
            Build::Fresh => {
                for frame in &mut self.deltas.frames {
                    frame.count = 0;
                }
                self.deltas.need_build = Build::Building;
                self.deltas.reference_frame = self.deltas.current_frame;
            }
            _ if self.deltas.last_sequence != self.deltas.current_sequence => {
                if (1..=MAX_FRAMES).contains(&self.deltas.reference_frame) {
                    self.merge();
                }
                let [_, building, merged] = &mut self.deltas.frames;
                building.count = 0;
                merged.count = 0;
                self.deltas.need_build = Build::Building;
                self.deltas.reference_frame = self.deltas.current_frame;
            }
            _ => self.deltas.need_build = Build::Done,
        }
    }

    /// `svc_reference`'s merge: for each entity up to `num_entities` not in the remove list,
    /// its entry of frame 1, else of frame 0, into frame 2, which becomes frame 0. The entries
    /// past a frame's count are compared as they are, as id's loop compares them.
    pub(super) fn merge(&mut self) {
        let entities = i32::try_from(self.entities.len()).unwrap_or(i32::MAX);
        let (mut remove, mut orig, mut new) = (0_usize, 0_usize, 0_usize);
        let mut merged: Vec<EntityState> = Vec::new();
        let [base, building, _] = &self.deltas.frames;
        for i in 0..entities {
            let removed = usize::try_from(self.deltas.num_to_remove).is_ok_and(|n| remove < n)
                && self.deltas.remove_list.get(remove) == Some(&i);
            if removed {
                remove = remove.saturating_add(1);
            } else if new < building.count && building.index_at(new) == Some(i) {
                merged.extend(building.states.get(new));
            } else if orig < base.count && base.index_at(orig) == Some(i) {
                merged.extend(base.states.get(orig));
            }
            if base.index_at(orig) == Some(i) {
                orig = orig.saturating_add(1);
            }
            if building.index_at(new) == Some(i) {
                new = new.saturating_add(1);
            }
        }
        let [base, _, out] = &mut self.deltas.frames;
        // `cl.frames[2].states[AddedIndex]`: no more than the array holds.
        merged.truncate(MAX_CLIENT_STATES);
        out.count = merged.len();
        for (slot, state) in out.states.iter_mut().zip(merged) {
            *slot = state;
        }
        *base = out.clone();
    }

    /// `svc_clear_edicts` (H2-18.7): the count, then each entity as a short, marked off and,
    /// while a frame is being built, kept in the remove list.
    pub(super) fn read_clear_edicts(&mut self, r: &mut Reader<'_>) -> Vec<i32> {
        let count = r.byte();
        let building = self.deltas.need_build != Build::Done;
        if building {
            self.deltas.num_to_remove = count;
        }
        let mut cleared = Vec::new();
        for i in 0..usize::try_from(count).unwrap_or(0) {
            let k = r.short();
            if building && let Some(slot) = self.deltas.remove_list.get_mut(i) {
                *slot = k;
            }
            cleared.push(k);
        }
        cleared
    }
}

impl Reader<'_> {
    /// `CL_ParseBaseline` (H2-18.5): the model a short, then the frame, colormap, skin, scale,
    /// draw flags and absolute light as bytes, then each axis's origin and angle.
    pub(super) fn hexen2_baseline(&mut self) -> (Baseline, Looks) {
        let r = self;
        let mut baseline = Baseline {
            modelindex: usize::try_from(r.short()).unwrap_or(0),
            frame: r.byte(),
            colormap: r.byte(),
            skin: r.byte(),
            ..Baseline::default()
        };
        let looks = Looks {
            scale: r.byte_u8(),
            drawflags: r.byte_u8(),
            abslight: r.byte_u8(),
            colorshade: 0,
        };
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            let origin = r.coord();
            let angle = r.angle();
            baseline.origin[axis] = origin;
            if let Some(a) = baseline.angles.get_mut(i) {
                *a = angle;
            }
        }
        (baseline, looks)
    }
}

impl Client {
    /// `CL_ParseUpdate (bits)` (H2-18.3): the bits, the entity, its reference in frame 0 or
    /// its baseline, which a frame being built keeps a copy of; each field read or taken from
    /// the reference.
    #[expect(
        clippy::too_many_lines,
        reason = "CL_ParseUpdate reads its fields in the message's order, which reads best whole"
    )]
    pub(super) fn parse_update_hexen2(
        &mut self,
        h2: &mut Hexen2,
        r: &mut Reader<'_>,
        bits: i32,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        if self.signon == CLIENT_SIGNONS - 1 {
            self.signon = CLIENT_SIGNONS;
        }
        let mut bits = bits;
        if bits & U_MOREBITS != 0 {
            bits |= r.byte() << BYTE_BITS;
        }
        if bits & U_MOREBITS2 != 0 {
            bits |= r.byte() << THIRD_SHIFT;
        }
        let num = if bits & U_LONGENTITY != 0 {
            r.short()
        } else {
            r.byte()
        };
        let n = self.h2_entity_num(h2, num)?;
        let maxclients = self.level.maxclients;
        let mtime = self.clock.messages;
        let reference_at = h2.reference(num);
        let (Some(ent), Some(slot)) = (self.entities.get_mut(n), h2.entities.get_mut(n)) else {
            return Err(ParseError::EntityNumber(num));
        };
        slot.flags |= BE_ON;
        let mut reference = match reference_at.and_then(|i| h2.deltas.frames[0].states.get(i)) {
            Some(state) => *state,
            None => EntityState {
                index: num,
                origin: ent.baseline.origin,
                angles: ent.baseline.angles,
                modelindex: i32::try_from(ent.baseline.modelindex).unwrap_or(0),
                frame: ent.baseline.frame,
                colormap: ent.baseline.colormap,
                skin: ent.baseline.skin,
                effects: ent.baseline.effects,
                scale: slot.baseline.scale,
                drawflags: slot.baseline.drawflags,
                abslight: slot.baseline.abslight,
            },
        };
        // "new sequence, first valid frame": the update kept in frame 1, while it has room.
        let keep_at = if h2.deltas.need_build == Build::Done {
            None
        } else {
            let [_, building, _] = &mut h2.deltas.frames;
            let at = building.count;
            (at < MAX_CLIENT_STATES).then(|| {
                building.count = at.saturating_add(1);
                at
            })
        };
        if bits & U_CLEAR_ENT != 0 {
            *ent = Entity::default();
            *slot = Hexen2Entity::default();
            reference = EntityState {
                index: num,
                ..EntityState::default()
            };
            if let Some(state) = reference_at.and_then(|i| h2.deltas.frames[0].states.get_mut(i)) {
                *state = reference;
            }
        }
        let mut kept = reference;
        #[expect(
            clippy::float_cmp,
            reason = "spec H2-18.3: a slot whose msgtime is not exactly the previous message's time is forced"
        )]
        let mut forcelink = ent.msgtime != mtime[1];
        ent.msgtime = mtime[0];
        let modnum = if bits & U_MODEL != 0 {
            let modnum = r.short();
            usize::try_from(modnum)
                .ok()
                .filter(|&m| m < H2_MAX_MODELS)
                .ok_or(ParseError::BadModel(modnum))?
        } else {
            usize::try_from(reference.modelindex).unwrap_or(0)
        };
        kept.modelindex = i32::try_from(modnum).unwrap_or(0);
        let model = self.level.models.get(modnum).and_then(Option::as_ref);
        let current = self.level.models.get(ent.model).and_then(Option::as_ref);
        // `if (model != ent->model)`: two slots without a model are the same null pointer.
        if modnum != ent.model && (model.is_some() || current.is_some()) {
            ent.model = modnum;
            match model {
                Some(info) => {
                    ent.syncbase = if info.random_sync {
                        double_to_float(f64::from(rand.rand() & SYNC_RANGE) / f64::from(SYNC_RANGE))
                    } else {
                        0.0
                    };
                }
                // "hack to make null model players work"
                None => forcelink = true,
            }
        }
        ent.frame = if bits & U_FRAME != 0 {
            let frame = r.byte();
            kept.frame = frame;
            frame
        } else {
            reference.frame
        };
        let colorshade = if bits & U_COLORMAP != 0 {
            let colormap = r.byte();
            kept.colormap = colormap;
            colormap
        } else {
            reference.colormap
        };
        let player = usize::try_from(num).is_ok_and(|n| n >= 1 && n <= maxclients);
        slot.looks.colorshade = u8::try_from(colorshade).unwrap_or_default();
        ent.colormap = if colorshade == 0 && player { num } else { 0 };
        if bits & U_SKIN != 0 {
            let skin = r.byte();
            let drawflags = r.byte_u8();
            kept.skin = skin;
            kept.drawflags = drawflags;
            ent.skin = skin;
            slot.looks.drawflags = drawflags;
        } else {
            ent.skin = reference.skin;
            slot.looks.drawflags = reference.drawflags;
        }
        ent.effects = if bits & U_EFFECTS != 0 {
            let effects = r.byte();
            kept.effects = effects;
            effects
        } else {
            reference.effects
        };
        ent.msg_origins[1] = ent.msg_origins[0];
        ent.msg_angles[1] = ent.msg_angles[0];
        for (i, (axis, origin_bit, angle_bit)) in [
            (Axis::X, U_ORIGIN1, U_ANGLE1),
            (Axis::Y, U_ORIGIN2, U_ANGLE2),
            (Axis::Z, U_ORIGIN3, U_ANGLE3),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(angle) = ent.msg_angles[0].get_mut(i) else {
                continue;
            };
            ent.msg_origins[0][axis] = if bits & origin_bit != 0 {
                let o = r.coord();
                kept.origin[axis] = o;
                o
            } else {
                reference.origin[axis]
            };
            *angle = if bits & angle_bit != 0 {
                let a = r.angle();
                if let Some(k) = kept.angles.get_mut(i) {
                    *k = a;
                }
                a
            } else {
                reference.angles.get(i).copied().unwrap_or_default()
            };
        }
        if bits & U_SCALE != 0 {
            let scale = r.byte_u8();
            let abslight = r.byte_u8();
            kept.scale = scale;
            kept.abslight = abslight;
            slot.looks.scale = scale;
            slot.looks.abslight = abslight;
        } else {
            slot.looks.scale = reference.scale;
            slot.looks.abslight = reference.abslight;
        }
        // U_NOLERP, Quake's U_STEP: "don't interpolate movement".
        if bits & U_STEP != 0 {
            ent.forcelink = true;
        }
        if forcelink {
            ent.msg_origins[1] = ent.msg_origins[0];
            ent.origin = ent.msg_origins[0];
            ent.msg_angles[1] = ent.msg_angles[0];
            ent.angles = ent.msg_angles[0];
            ent.forcelink = true;
        }
        if let Some(state) = keep_at.and_then(|at| h2.deltas.frames[1].states.get_mut(at)) {
            *state = kept;
        }
        Ok(())
    }
}
