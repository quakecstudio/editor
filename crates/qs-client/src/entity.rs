// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_parse.c, CL_EntityNum, CL_ParseBaseline, CL_ParseUpdate
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_parse.c, CL_ParseUpdate
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/r_alias.c, R_SetupAliasFrame, R_SetupEntityTransform
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_UpdateNetFrameLerpState, CL_LerpNetFrameState

//! An entity slot, `entity_t` (CLIENT-1.2, CLIENT-2): its baseline, the two latest
//! positions from the server, where it is drawn, and the interpolation flags of CLIENT-7.

use crate::models::{FrameInfo, ModelInfo};
use crate::scene::{Animation, PoseBlend};
use crate::view::{AXES, FULL_TURN, HALF_TURN};
use qc_vm::convert::{double_to_float, double_to_int, float_to_int};
use qs_mdl::animated::{Blend, Region};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_units::Vec3;

/// An entity's baseline, `entity_state_t` (CLIENT-1.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Baseline {
    /// Its origin.
    pub origin: Vec3,
    /// Its angles.
    pub angles: [f32; 3],
    /// Its model precache index.
    pub modelindex: usize,
    /// Its frame.
    pub frame: i32,
    /// Its colormap.
    pub colormap: i32,
    /// Its skin.
    pub skin: i32,
    /// Its effects, never set from a message.
    pub effects: i32,
    /// Its alpha and scale, FitzQuake's `baseline.alpha` and `baseline.scale` (CLIENT-9.4).
    pub alpha: EntAlpha,
    pub scale: EntScale,
}

/// The interpolation flags the FitzQuake lineage keeps (CLIENT-7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LerpFlags {
    /// `LERP_MOVESTEP`: a `MOVETYPE_STEP` entity, whose moves are interpolated.
    pub movestep: bool,
    /// `LERP_RESETANIM`: restart the animation lerp.
    pub reset_anim: bool,
    /// `LERP_RESETANIM2`: restart it once more.
    pub reset_anim2: bool,
    /// `LERP_RESETMOVE`: restart the move lerp.
    pub reset_move: bool,
    /// `LERP_FINISH` with `lerpfinish`: the time the server said the entity's next frame comes
    /// (CLIENT-9.5); `None` without the flag.
    pub finish: Option<f32>,
}

/// The animation and move lerp state of an entity (CLIENT-7.3, CLIENT-7.4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lerp {
    /// `lerpstart`: when the pose lerp started.
    pub start: f64,
    /// `lerptime`: how long the pose lerp takes.
    pub time: f32,
    /// `previouspose`.
    pub previous_pose: usize,
    /// `currentpose`.
    pub current_pose: usize,
    /// `movelerpstart`.
    pub move_start: f64,
    /// `previousorigin`.
    pub previous_origin: Vec3,
    /// `currentorigin`.
    pub current_origin: Vec3,
    /// `previousangles`.
    pub previous_angles: [f32; 3],
    /// `currentangles`.
    pub current_angles: [f32; 3],
    /// The animations of a model that has them (FTEMDL-16.1).
    /// `None` when it starts anew.
    pub animation: Option<AnimationLerp>,
}

/// An animation that an entity shows, and when it started.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Started {
    /// Its number, the entity's `frame`.
    pub frame: i32,
    /// The client's time when it started.
    pub at: f32,
}

/// The change from one animation to the next, of FTE's `lerpents_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnimationLerp {
    /// `newframe` and `newframestarttime`.
    pub new: Started,
    /// `oldframe` and `oldframestarttime`.
    pub old: Started,
    /// `framelerpdeltatime`: how long the change takes, in seconds.
    pub span: f32,
}

impl AnimationLerp {
    /// An animation with no other before it.
    pub(crate) const fn standing(started: Started) -> Self {
        Self {
            new: started,
            old: started,
            span: 0.0,
        }
    }

    /// `CL_UpdateNetFrameLerpState`: another animation takes the place of this one in `span`
    /// seconds, `longest` at most.
    pub(crate) const fn change_to(&mut self, started: Started, span: f32, longest: f32) {
        self.old = self.new;
        self.new = started;
        self.span = span.clamp(0.0, longest);
    }

    /// `CL_LerpNetFrameState`: how much of the new animation shows at `time`.
    fn share(&self, time: f32, lerp: LerpSettings) -> f32 {
        if lerp.models && self.span > 0.0 {
            ((time - self.new.at) / self.span).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// The animations that blend at `time`.
    pub(crate) fn region(&self, time: f32, lerp: LerpSettings) -> Region {
        let share = self.share(time, lerp);
        let shown = |started: Started, weight: f32| Blend {
            animation: started.frame,
            time: time - started.at,
            weight,
        };
        let mut region = Region::default();
        let [first, second, ..] = &mut region.blends;
        *first = shown(self.new, share);
        *second = shown(self.old, 1.0 - share);
        region
    }

    /// `Alias_GAliasBuildMesh`: the poses of an alias model that blend at `time` (FTENET-9.5).
    pub(crate) fn poses(&self, model: &ModelInfo, time: f32, lerp: LerpSettings) -> PoseBlend {
        const HALF: f32 = 0.5;
        let share = self.share(time, lerp);
        let lerps = lerp.models && !model.nolerp;
        let share = match lerps {
            true => share,
            false if share < HALF => 0.0,
            false => 1.0,
        };
        let info = |started: Started| {
            let frame = usize::try_from(started.frame).unwrap_or(0);
            model.repeated_frame(frame).unwrap_or(FrameInfo::NONE)
        };
        let shown = if share > 0.0 { self.new } else { self.old };
        if share > 0.0 && share < 1.0 && self.new.frame != self.old.frame {
            return PoseBlend {
                previous: info(self.old).first_pose,
                current: info(self.new).first_pose,
                blend: share,
            };
        }
        let group = info(shown);
        let passed = if group.interval > 0.0 {
            (time - self.new.at).max(0.0) / group.interval
        } else {
            0.0
        };
        let step = usize::try_from(float_to_int(passed)).unwrap_or(0);
        let pose = |step: usize| {
            let step = step.checked_rem(group.poses).unwrap_or(0);
            group.first_pose.saturating_add(step)
        };
        PoseBlend {
            previous: pose(step),
            current: pose(step.saturating_add(1)),
            blend: if lerps { passed.fract() } else { 0.0 },
        }
    }
}

/// One entity slot, `entity_t` (CLIENT-1.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Entity {
    /// Its baseline (CLIENT-1.3).
    pub baseline: Baseline,
    /// `msgtime`: the time of its last update (CLIENT-2.2).
    pub msgtime: f32,
    /// `msg_origins`: the latest and the previous origin from the server.
    pub msg_origins: [Vec3; 2],
    /// `msg_angles`: the latest and the previous angles.
    pub msg_angles: [[f32; 3]; 2],
    /// Where it is drawn (CLIENT-5.4).
    pub origin: Vec3,
    /// How it is turned.
    pub angles: [f32; 3],
    /// Its model precache index, 0 for none.
    pub model: usize,
    /// Its frame.
    pub frame: i32,
    /// The client slot whose colours it wears, 0 for none (CLIENT-1.6).
    pub colormap: i32,
    /// Its skin.
    pub skin: i32,
    /// Its `effects` bits (CLIENT-5.5).
    pub effects: i32,
    /// `syncbase`: where its animation starts (CLIENT-2.4).
    pub syncbase: f32,
    /// `forcelink`: drawn at its latest position without interpolation (CLIENT-2.5).
    pub forcelink: bool,
    /// The interpolation flags (CLIENT-7).
    pub lerpflags: LerpFlags,
    /// The interpolation state (CLIENT-7).
    pub lerp: Lerp,
    /// Its alpha and scale, FitzQuake's `alpha` and `scale` (CLIENT-9.3).
    pub alpha: EntAlpha,
    pub scale: EntScale,
}

impl Entity {
    /// A slot that has never been updated: a new slot gets `LERP_RESETMOVE | LERP_RESETANIM`
    /// (CLIENT-7.1).
    #[must_use]
    pub fn new() -> Self {
        Self {
            lerpflags: LerpFlags {
                reset_move: true,
                reset_anim: true,
                ..LerpFlags::default()
            },
            ..Self::default()
        }
    }

    /// Has what the entity shows start anew, as another thing is in its slot.
    pub(crate) const fn restart(&mut self) {
        self.lerpflags.reset_anim = true;
        self.lerp.animation = None;
    }

    /// Whether the slot shows a model.
    #[must_use]
    pub const fn has_model(&self) -> bool {
        self.model != 0
    }

    /// `R_SetupAliasFrame` (CLIENT-7.3): the poses the entity blends this frame, `lerp.models`
    /// its `r_lerpmodels`.
    pub(crate) fn setup_alias_frame(
        &mut self,
        model: &ModelInfo,
        time: f32,
        lerp: LerpSettings,
    ) -> PoseBlend {
        let lerp_models = lerp.models;
        let frame = model
            .frame(usize::try_from(self.frame).unwrap_or(usize::MAX))
            .unwrap_or(FrameInfo::NONE);
        let mut posenum = frame.first_pose;
        let numposes = frame.poses;
        if numposes > 1 {
            self.lerp.time = frame.interval;
            let step = double_to_int(f64::from(time / self.lerp.time));
            let step = usize::try_from(step).unwrap_or(0);
            posenum = posenum.saturating_add(step.checked_rem(numposes).unwrap_or(0));
        } else {
            self.lerp.time = CLIENT_LERP_SINGLE_POSE;
        }
        if self.lerpflags.reset_anim {
            self.lerp.start = 0.0;
            self.lerp.previous_pose = posenum;
            self.lerp.current_pose = posenum;
            self.lerpflags.reset_anim = false;
        } else if self.lerp.current_pose != posenum {
            if self.lerpflags.reset_anim2 {
                self.lerp.start = 0.0;
                self.lerp.previous_pose = posenum;
                self.lerp.current_pose = posenum;
                self.lerpflags.reset_anim2 = false;
            } else {
                self.lerp.start = f64::from(time);
                self.lerp.previous_pose = self.lerp.current_pose;
                self.lerp.current_pose = posenum;
            }
        }
        if lerp_models && !model.nolerp {
            // CLIENT-9.5: "if (e->lerpflags & LERP_FINISH && numposes == 1)", over the span to
            // the time the server gave.
            let span = match self.lerpflags.finish {
                Some(finish) if numposes == 1 => f64::from(finish) - self.lerp.start,
                _ => f64::from(self.lerp.time),
            };
            let elapsed = f64::from(double_to_float(f64::from(time) - self.lerp.start));
            let blend = finished_blend(elapsed, span);
            #[expect(
                clippy::float_cmp,
                reason = "spec CLIENT-7.3: a blend of exactly 1 makes the previous pose the current"
            )]
            if blend == 1.0 {
                self.lerp.previous_pose = self.lerp.current_pose;
            }
            PoseBlend {
                previous: self.lerp.previous_pose,
                current: self.lerp.current_pose,
                blend,
            }
        } else {
            PoseBlend {
                previous: posenum,
                current: posenum,
                blend: 1.0,
            }
        }
    }

    /// `CL_UpdateNetFrameLerpState` and `CL_LerpNetFrameState` (FTEMDL-16.1): the animations that
    /// the entity blends at `time`.
    pub(crate) fn setup_animation(&mut self, time: f32, lerp: LerpSettings) -> Animation {
        let started = Started {
            frame: self.frame,
            at: time,
        };
        let first = AnimationLerp::standing(started);
        let change = self.lerp.animation.get_or_insert(first);
        if change.new.frame != self.frame {
            let span = match self.lerpflags.finish {
                Some(finish) => finish - time,
                None => time - change.new.at,
            };
            change.change_to(started, span, CL_LERP_MAXINTERVAL);
        }
        Animation {
            regular: change.region(time, lerp),
            ..Animation::default()
        }
    }

    /// `R_SetupEntityTransform` (CLIENT-7.4): where the entity is drawn this frame, `lerp.moves`
    /// its `r_lerpmove`.
    pub(crate) fn setup_transform(&mut self, time: f32, lerp: LerpSettings) -> (Vec3, [f32; 3]) {
        if self.lerpflags.reset_move {
            self.lerp.move_start = 0.0;
            self.lerp.previous_origin = self.origin;
            self.lerp.current_origin = self.origin;
            self.lerp.previous_angles = self.angles;
            self.lerp.current_angles = self.angles;
            self.lerpflags.reset_move = false;
        } else if self.moved() {
            self.lerp.move_start = f64::from(time);
            self.lerp.previous_origin = self.lerp.current_origin;
            self.lerp.current_origin = self.origin;
            self.lerp.previous_angles = self.lerp.current_angles;
            self.lerp.current_angles = self.angles;
        }
        if lerp.moves && self.lerpflags.movestep {
            // CLIENT-9.5: over the span to `lerpfinish` with `LERP_FINISH`.
            let span = match self.lerpflags.finish {
                Some(finish) => f64::from(finish) - self.lerp.move_start,
                None => f64::from(CLIENT_LERP_MOVE_TIME),
            };
            let elapsed = f64::from(double_to_float(f64::from(time) - self.lerp.move_start));
            let blend = finished_blend(elapsed, span);
            let (p, c) = (self.lerp.previous_origin, self.lerp.current_origin);
            let origin = p + (c - p) * blend;
            let mut angles = [0.0; AXES];
            for i in 0..AXES {
                let (Some(a), Some(p), Some(c)) = (
                    angles.get_mut(i),
                    self.lerp.previous_angles.get(i),
                    self.lerp.current_angles.get(i),
                ) else {
                    break;
                };
                let mut d = c - p;
                if d > HALF_TURN {
                    d -= FULL_TURN;
                }
                if d < -HALF_TURN {
                    d += FULL_TURN;
                }
                *a = p + d * blend;
            }
            (origin, angles)
        } else {
            (self.origin, self.angles)
        }
    }

    /// `VectorCompare`: whether the origin or the angles differ from the current lerp targets
    /// exactly (CLIENT-7.4).
    #[expect(
        clippy::float_cmp,
        reason = "spec CLIENT-7.4: an origin or angles that differ at all start a new move lerp"
    )]
    pub(crate) fn moved(&self) -> bool {
        self.origin != self.lerp.current_origin || self.angles != self.lerp.current_angles
    }
}

/// A single pose's lerp time (CLIENT-7.3).
pub const CLIENT_LERP_SINGLE_POSE: f32 = 0.1;
/// A step's move lerp time (CLIENT-7.4).
pub const CLIENT_LERP_MOVE_TIME: f32 = 0.1;

/// What FTE's setting `cl_lerp_maxinterval` starts at: the longest change from one animation to
/// the next, in seconds (FTEMDL-16.1).
pub(crate) const CL_LERP_MAXINTERVAL: f32 = 0.3;

/// Whether the client interpolates animation and stepping moves (CLIENT-7): the FitzQuake
/// lineage's `r_lerpmodels` and `r_lerpmove`, on by default under ADR-0012.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LerpSettings {
    /// `r_lerpmodels`.
    pub models: bool,
    /// `r_lerpmove`.
    pub moves: bool,
}

impl Default for LerpSettings {
    fn default() -> Self {
        Self {
            models: true,
            moves: true,
        }
    }
}

/// `CLAMP (0.0f, elapsed / span, 1.0f)`, a span of 0 or less finished at 1 (CLIENT-9.5), where
/// QuakeSpasm's 0/0 gives NaN.
pub(crate) fn finished_blend(elapsed: f64, span: f64) -> f32 {
    if span <= 0.0 {
        return 1.0;
    }
    double_to_float((elapsed / span).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests;
