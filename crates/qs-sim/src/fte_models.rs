// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_skelobj.c, PF_frametoname, PF_frameforname, PF_frameforaction, PF_frameduration, PF_modelframecount, PF_processmodelevents, PF_getnextmodelevent, PF_getmodeleventidx, PF_skintoname, PF_skinforname
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SVPR_GetCModel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_ModelLoaded

//! The models that FTE's server reads, and what a program can ask of their animations (FTEBI-43).

use core::ops::Range;
use std::collections::BTreeMap;
use std::rc::Rc;

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_progs::ModelFormats;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_mdl::SpriteFile;
use qs_mdl::animated::{AnimatedModel, BoneMatrix, Build, FrameState, ModelEvent};
use qs_units::{Bounds, Vec3};

use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4};
use crate::collision::Solids;
use crate::server::ServerCall;

mod skeletons;

pub(crate) use skeletons::{Shown, Skeletons};

/// `RAND_MAX` of the C library, as `frandom` divides by it.
const MOST_RANDOM: f32 = 65_536.0 * 32_768.0;
/// The bits that `rand` has.
const RANDOM_BITS: u32 = 0x7fff_ffff;
/// How many animations a map or a part of one has: the usual textures and the others.
const MAP_FRAMES: usize = 2;
/// A model that is known to be missing.
const NOTHING: &str = "null";

/// A model's place in the list of those that the program has precached, as it writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModelNumber(pub(crate) i32);

/// A model that an entity can have.
#[derive(Clone, Debug)]
pub(crate) enum ModelFile {
    /// Model 0, which has no name.
    Nothing,
    /// A map, or a part of one.
    Brush,
    /// A sprite, by how many frames it has.
    Sprite(usize),
    /// With what stops moves, when it is a model that nothing moves.
    Animated(Rc<AnimatedModel>, Option<Rc<Solids>>),
}

/// The models that have been read, and what the console is still to say of them. A move may read
/// one, and it does not change the world.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadModels {
    /// By name; `None` for one that is missing or refused.
    files: BTreeMap<String, Option<ModelFile>>,
    said: Vec<u8>,
}

impl ModelFile {
    fn new(model: AnimatedModel) -> Self {
        let solids = match &model {
            AnimatedModel::Alias(model) if model.build == Build::Fixed => {
                Some(Rc::new(Solids::of_model(model)))
            }
            AnimatedModel::Alias(_) | AnimatedModel::HalfLife(_) => None,
        };
        Self::Animated(Rc::new(model), solids)
    }

    /// `Mod_GetFrameCount`.
    fn frame_count(&self) -> usize {
        match self {
            Self::Nothing => 0,
            Self::Brush => MAP_FRAMES,
            Self::Sprite(frames) => *frames,
            Self::Animated(model, _) => model.animation_count(),
        }
    }

    /// `mins` and `maxs` of a model with animations, of which one that is not Half-Life's has
    /// `wider` more to each side (FTEBI-31.5). FTE gives a Half-Life model none, so its box has no
    /// size.
    pub(crate) fn bounds(&self, wider: f32) -> Option<Bounds> {
        self.animated().map(|model| match &**model {
            AnimatedModel::Alias(model) => model.bounds.grown(Vec3::splat(wider)),
            AnimatedModel::HalfLife(_) => Bounds::default(),
        })
    }

    /// The model when it has animations.
    pub(super) fn animated(&self) -> Option<&Rc<AnimatedModel>> {
        match self {
            Self::Nothing | Self::Brush | Self::Sprite(_) => None,
            Self::Animated(model, _) => Some(model),
        }
    }

    /// The bones of a range that the model shows, told from their parents.
    pub(super) fn relations(
        &self,
        state: &FrameState<'_>,
        range: &Range<usize>,
    ) -> Vec<(usize, BoneMatrix)> {
        self.animated().map_or_else(Vec::new, |model| {
            model.bone_relations(state, range.start, range.end)
        })
    }

    /// `Mod_GetTag` with a number that a program has, which is 1 for the first.
    pub(super) fn tag_place(&self, tag: i32, state: &FrameState<'_>) -> Option<BoneMatrix> {
        let tag = usize::try_from(tag).ok()?.checked_sub(1)?;
        self.animated()?.tag_place(tag, state)
    }
}

/// The events of an animation from the time that it last began on, in the order they happen.
struct Events<'a> {
    model: &'a AnimatedModel,
    animation: i32,
    next: i32,
    /// When the animation last began.
    began: f32,
    period: Option<f32>,
}

impl<'a> Events<'a> {
    fn new(model: &'a AnimatedModel, animation: i32, from: f32) -> Self {
        let period = model.event_period(animation);
        let began = period.map_or(0.0, |period| {
            // A time before 0 is in the first round.
            period * int_to_float(float_to_int(from / period).max(0))
        });
        Self {
            model,
            animation,
            next: 0,
            began,
            period,
        }
    }
}

impl Iterator for Events<'_> {
    type Item = (f32, ModelEvent);

    fn next(&mut self) -> Option<Self::Item> {
        let event = match self.model.event(self.animation, self.next) {
            Some(event) => event,
            None => {
                let began = self.began + self.period?;
                // Rounds that take no time would never come to an end.
                if began.partial_cmp(&self.began) != Some(core::cmp::Ordering::Greater) {
                    return None;
                }
                self.began = began;
                self.next = 0;
                self.model.event(self.animation, 0)?
            }
        };
        self.next = self.next.saturating_add(1);
        Some((self.began + event.time, event))
    }
}

impl ServerCall<'_, '_, '_> {
    /// `SVPR_GetCModel`: the model of a number, which is read the first time that it is asked for.
    pub(crate) fn model_file(&self, ModelNumber(number): ModelNumber) -> Option<ModelFile> {
        if number == 0 {
            return Some(ModelFile::Nothing);
        }
        let index = usize::try_from(number).ok()?;
        let engine = self.server.builtins.engine();
        let name = engine.precache_names(Precache::Model).get(index)?;
        if name.is_empty() {
            return None;
        }
        if self
            .server
            .collision
            .surfaces(int_to_float(number))
            .is_some()
        {
            return Some(ModelFile::Brush);
        }
        self.named_model_file(name)
    }

    /// The model in the file `name`, which is read the first time that it is asked for.
    pub(crate) fn named_model_file(&self, name: &str) -> Option<ModelFile> {
        let known = self.server.read_models.borrow().files.get(name).cloned();
        known.unwrap_or_else(|| {
            let (model, said) = self.read_model(name);
            let mut models = self.server.read_models.borrow_mut();
            models.said.extend(said);
            models.files.insert(name.to_owned(), model.clone());
            model
        })
    }

    /// Reads a model, and gives what FTE prints as it reads it.
    fn read_model(&self, name: &str) -> (Option<ModelFile>, Vec<u8>) {
        const MISSING: &str = "^&C0Unable to load";
        let files = &self.server.files;
        let read = files(name).map(|bytes| {
            if let Ok(SpriteFile { sprite, .. }) = SpriteFile::read(&bytes, ModelFormats::Fte) {
                return Ok((ModelFile::Sprite(sprite.frames.len()), Vec::new()));
            }
            let read = AnimatedModel::read(name, &bytes, &|name| files(name));
            read.map(|read| {
                let printed = read.messages.iter().flat_map(|message| message.line(name));
                (ModelFile::new(read.model), printed.collect())
            })
        });
        let (model, mut said) = match read {
            Some(Ok((model, said))) => (Some(model), said),
            Some(Err(error)) => (None, error.line(name)),
            None => (None, Vec::new()),
        };
        if model.is_none() && !name.starts_with('*') && name != NOTHING {
            said.extend(format!("{MISSING} {name}\n").into_bytes());
        }
        (model, said)
    }

    /// Prints what the console is still to say of the models that have been read.
    pub(crate) fn print_models(&mut self) -> Result<(), RunError> {
        let said = core::mem::take(&mut self.server.read_models.get_mut().said);
        if said.is_empty() {
            return Ok(());
        }
        self.con_printf(&said)
    }

    /// Answers `function` when it is one about a model's animations, skins or bones.
    pub(crate) fn animation_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Frametoname => self.frametoname(),
            Function::Frameforname => self.frameforname(),
            Function::Frameforaction => self.frameforaction(),
            Function::Frameduration => self.frameduration(),
            Function::Modelframecount => self.modelframecount(),
            Function::Processmodelevents => self.processmodelevents(),
            Function::Getnextmodelevent => self.getnextmodelevent(),
            Function::Getmodeleventidx => self.getmodeleventidx(),
            // FTEBI-43.4: a server keeps no names of skins.
            Function::Skintoname => self.set_return_int(0),
            Function::Skinforname => self.set_return(-1.0),
            _ => return self.skeleton_builtin(function),
        })
    }

    /// Gives the number of something: 0 for the first, -1 for none.
    /// The number of the model of entity `n`.
    pub(crate) fn number_of_model(&self, n: usize) -> ModelNumber {
        ModelNumber(float_to_int(self.float(n, "modelindex")))
    }

    fn return_place(&mut self, place: Option<usize>) -> Result<(), RunError> {
        let number = place.and_then(|place| i32::try_from(place).ok());
        self.set_return(int_to_float(number.unwrap_or(-1)))
    }

    /// The model whose number is parameter 0.
    fn model_asked(&self) -> Option<ModelFile> {
        self.model_file(ModelNumber(self.parm_int(PARM0)))
    }

    /// The same, when it has animations.
    fn animated_asked(&self) -> Option<Rc<AnimatedModel>> {
        self.model_asked()?.animated().cloned()
    }

    /// `PF_frametoname`.
    fn frametoname(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked(), self.parm_int(PARM1));
        let name = model.and_then(|model| Some(model.animation_info(animation)?.name.to_vec()));
        match name {
            Some(name) => self.return_text(Some(name)),
            None => self.set_return_int(0),
        }
    }

    /// `PF_frameforname`.
    fn frameforname(&mut self) -> Result<(), RunError> {
        let (model, name) = (self.model_asked(), self.parm_texts(PARM1)?);
        match model {
            Some(ModelFile::Animated(model, _)) => self.return_place(model.animation_named(&name)),
            // FTEBI-43.2: a sprite, a map or no model answers 0.
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) => {
                self.set_return(0.0)
            }
            None => self.set_return(-1.0),
        }
    }

    /// `PF_frameforaction`.
    fn frameforaction(&mut self) -> Result<(), RunError> {
        let (model, action) = (self.model_asked(), self.vm.parm_raw(PARM1));
        match model {
            Some(ModelFile::Animated(model, _)) => {
                let drawn = self.rand() & RANDOM_BITS;
                let chance = int_to_float(drawn.cast_signed()) * (1.0 / MOST_RANDOM);
                self.return_place(model.animation_for_action(action, chance))
            }
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) | None => {
                self.set_return(-1.0)
            }
        }
    }

    /// `PF_frameduration`.
    fn frameduration(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked(), self.parm_int(PARM1));
        let duration = model.and_then(|model| Some(model.animation_info(animation)?.duration));
        self.set_return(duration.unwrap_or(0.0))
    }

    /// `PF_modelframecount`.
    fn modelframecount(&mut self) -> Result<(), RunError> {
        let count = self.model_asked().map_or(0, |model| model.frame_count());
        self.return_place(Some(count))
    }

    /// An event's code and text in two parameters.
    fn set_event(&mut self, first: u16, event: Option<ModelEvent>) {
        let strings = &mut self.server.builtins.engine_mut().strings;
        let (code, text) = event.map_or((0, 0), |event| (event.code, strings.set_temp(event.data)));
        self.vm.set_parm(first, Slot::from_i32(code));
        self.vm
            .set_parm(first.saturating_add(1), Slot::from_i32(text));
    }

    fn set_number(&mut self, n: u16, number: f32) {
        self.vm.set_parm(n, Slot::from_f32(number));
    }

    /// `PF_processmodelevents` (FTEBI-43.6): calls a function for each event from a time on, up to
    /// another that is not part of it.
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-43.6: two times that are the same"
    )]
    fn processmodelevents(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked(), self.parm_int(PARM1));
        let (from, to) = (self.vm.parm_float(PARM2), self.vm.parm_float(PARM3));
        let function = self.vm.parm_raw(PARM4);
        if from == to {
            return Ok(());
        }
        if let Some(model) = model {
            for (time, event) in Events::new(&model, animation, from) {
                if time >= to {
                    break;
                }
                if time >= from {
                    self.set_number(PARM0, time);
                    self.set_event(PARM1, Some(event));
                    self.run(function)?;
                }
            }
        }
        self.set_number(PARM2, to);
        Ok(())
    }

    /// `PF_getnextmodelevent` (FTEBI-43.7): the first event after a time, up to another that is
    /// part of it.
    fn getnextmodelevent(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked(), self.parm_int(PARM1));
        let (from, to) = (self.vm.parm_float(PARM2), self.vm.parm_float(PARM3));
        let found = model.and_then(|model| {
            Events::new(&model, animation, from)
                .take_while(|(time, _)| *time <= to)
                .find(|(time, _)| *time > from)
        });
        let (is_found, time, event) = match found {
            Some((time, event)) => (1.0, time, Some(event)),
            None => (0.0, to, None),
        };
        self.set_number(PARM2, time);
        self.set_event(PARM4, event);
        self.set_return(is_found)
    }

    /// `PF_getmodeleventidx`.
    fn getmodeleventidx(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked(), self.parm_int(PARM1));
        let place = self.vm.parm_raw(PARM2);
        let event = model.and_then(|model| model.event(animation, place));
        self.set_number(PARM3, event.as_ref().map_or(0.0, |event| event.time));
        let is_found = if event.is_some() { 1.0 } else { 0.0 };
        self.set_event(PARM4, event);
        self.set_return(is_found)
    }
}
