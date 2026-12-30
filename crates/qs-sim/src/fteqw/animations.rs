// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_skelobj.c, PF_frametoname, PF_frameforname, PF_frameforaction, PF_frameduration, PF_modelframecount, PF_processmodelevents, PF_getnextmodelevent, PF_getmodeleventidx, PF_skintoname, PF_skinforname
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SVPR_GetCModel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_ModelLoaded, Mod_LoadSpriteFrameShader

//! What a program can ask of a model's animations (FTEBI-43).

use core::ops::Range;
use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_mdl::Sprite;
use qs_mdl::animated::{AnimatedModel, BoneMatrix, Build, FrameState, ModelEvent};
use qs_mdl::spr::SpriteFrameEntry;

use super::map::MapCall;
use super::solids::Solids;
use super::surfaces::ModelIndex;
use crate::builtins::{PARM3, PARM4};
use crate::server::ServerCall;

/// `RAND_MAX` of the C library, as `frandom` divides by it.
const MOST_RANDOM: f32 = 65_536.0 * 32_768.0;
/// The bits that `rand` has.
const RANDOM_BITS: u32 = 0x7fff_ffff;
/// How many animations a map or a part of one has: the usual textures and the others.
const MAP_FRAMES: usize = 2;
/// A model that is known to be missing.
const NOTHING: &str = "null";

/// A model that an entity can have.
#[derive(Clone, Debug)]
pub(super) enum ModelFile {
    /// Model 0, which has no name.
    Nothing,
    /// A map, or a part of one.
    Brush,
    /// A sprite, by what each of its frames shows.
    Sprite(Rc<[SpriteTiming]>),
    /// With what stops moves, when it is a model that nothing moves.
    Animated(Rc<AnimatedModel>, Option<Rc<Solids>>),
}

/// Which of its pictures a frame of a sprite shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SpriteTiming {
    Single,
    /// One after the other, each until its time.
    Timed(Vec<f32>),
    /// `SPR_ANGLED`: by the side that it is seen from, of which it has this many.
    Angled(usize),
}

impl SpriteTiming {
    /// `SPR_ANGLED`.
    const ANGLED: i32 = 2;

    fn all(sprite: &Sprite<'_>) -> Rc<[Self]> {
        let frames = sprite.frames.iter().map(|frame| match frame {
            SpriteFrameEntry::Single(_) => Self::Single,
            SpriteFrameEntry::Group(group) if group.frame_type == Self::ANGLED => {
                Self::Angled(group.frames.len())
            }
            SpriteFrameEntry::Group(group) => {
                let ends = group.intervals.iter().scan(0.0, |end: &mut f32, lasts| {
                    *end += lasts;
                    Some(*end)
                });
                Self::Timed(ends.collect())
            }
        });
        frames.collect()
    }

    /// `Mod_LoadSpriteFrameShader`: the name of the picture that frame `frame` of the sprite
    /// `sprite` shows at `time`.
    pub(super) fn picture_name(&self, sprite: &str, frame: usize, time: f32) -> String {
        let shown = match self {
            Self::Single => return format!("{sprite}_{frame}.tga"),
            Self::Timed(ends) => {
                let round = ends.last().copied().unwrap_or(1.0);
                let time = time - int_to_float(float_to_int(time / round)) * round;
                let shown = ends.iter().position(|end| *end > time);
                shown.unwrap_or_else(|| ends.len().saturating_sub(1))
            }
            Self::Angled(sides) => {
                let count = i32::try_from(*sides).unwrap_or(1);
                let turned = float_to_int(time / int_to_float(count));
                let side = turned.checked_rem_euclid(count).unwrap_or(0);
                usize::try_from(side).unwrap_or(0)
            }
        };
        format!("{sprite}_{frame}_{shown}.tga")
    }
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
            Self::Sprite(frames) => frames.len(),
            Self::Animated(model, _) => model.animation_count(),
        }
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

impl ServerCall<'_, '_, '_> {
    /// `SVPR_GetCModel`: the model of a number, which is read the first time that it is asked for.
    pub(super) fn model_file(&mut self, asked: i32) -> Result<Option<ModelFile>, RunError> {
        // A client's program has no model 0.
        let is_client = self.server.fteqw.client.is_some();
        if asked == 0 {
            return Ok((!is_client).then_some(ModelFile::Nothing));
        }
        if asked < 0 && !is_client {
            return Ok(None);
        }
        let name = self.model_name(asked);
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        let index = ModelIndex::of(int_to_float(asked));
        let surfaces = &self.server.surfaces;
        if index.is_some_and(|index| surfaces.get(index).is_some()) {
            return Ok(Some(ModelFile::Brush));
        }
        if let Some(known) = self.server.fteqw.models.file(&name) {
            return Ok(known);
        }
        let read = self.read_model(&name)?;
        self.server.fteqw.models.keep(name, read.clone());
        Ok(read)
    }

    /// A file of the game: a map's own files are looked for first.
    pub(super) fn game_file(&self, name: &str) -> Option<Vec<u8>> {
        (self.server.files)(name).or_else(|| {
            let system = self.server.builtins.engine().fte.host.system();
            system.read(name.as_bytes())
        })
    }

    /// Reads a model, and prints what FTE does as it reads it.
    fn read_model(&mut self, name: &str) -> Result<Option<ModelFile>, RunError> {
        const MISSING: &str = "^&C0Unable to load";
        let read = self.game_file(name).map(|bytes| {
            if let Ok(sprite) = Sprite::read(&bytes) {
                return Ok((ModelFile::Sprite(SpriteTiming::all(&sprite)), Vec::new()));
            }
            let read = AnimatedModel::read(name, &bytes, &|name| self.game_file(name));
            read.map(|read| {
                let printed = read.messages.iter().map(|message| message.line(name));
                let printed = printed.collect();
                (ModelFile::new(read.model), printed)
            })
        });
        let (model, printed) = match read {
            Some(Ok((model, printed))) => (Some(model), printed),
            Some(Err(error)) => (None, vec![error.line(name)]),
            None => (None, Vec::new()),
        };
        for line in printed {
            self.con_printf(&line)?;
        }
        if model.is_none() && !name.starts_with('*') && name != NOTHING {
            self.con_printf(format!("{MISSING} {name}\n").as_bytes())?;
        }
        Ok(model)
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

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about a model's animations and skins.
    pub(super) fn animation(&mut self, function: Function) -> Option<Result<(), RunError>> {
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
            Function::Skintoname => self.give_int(0),
            Function::Skinforname => self.give(-1.0),
            _ => return None,
        })
    }

    pub(super) fn give(&mut self, number: f32) -> Result<(), RunError> {
        self.read(|call| call.call().return_float(number))
    }

    /// Gives the number of something: 0 for the first, -1 for none.
    fn give_place(&mut self, place: Option<usize>) -> Result<(), RunError> {
        let number = place.and_then(|place| i32::try_from(place).ok());
        self.give(int_to_float(number.unwrap_or(-1)))
    }

    /// The model whose number is parameter 0.
    fn model_asked(&mut self) -> Result<Option<ModelFile>, RunError> {
        let index = self.int_of(0)?;
        self.world().model_file(index)
    }

    /// The same, when it has animations.
    fn animated_asked(&mut self) -> Result<Option<Rc<AnimatedModel>>, RunError> {
        let model = self.model_asked()?;
        Ok(model.as_ref().and_then(ModelFile::animated).cloned())
    }

    /// `PF_frametoname`.
    fn frametoname(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked()?, self.int_of(1)?);
        let name = model.and_then(|model| Some(model.animation_info(animation)?.name.to_vec()));
        match name {
            Some(name) => self.give_text(name),
            None => self.give_int(0),
        }
    }

    /// `PF_frameforname`.
    fn frameforname(&mut self) -> Result<(), RunError> {
        let (model, name) = (self.model_asked()?, self.text_from(1)?);
        match model {
            Some(ModelFile::Animated(model, _)) => self.give_place(model.animation_named(&name)),
            // FTEBI-43.2: a sprite, a map or no model answers 0.
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) => self.give(0.0),
            None => self.give(-1.0),
        }
    }

    /// `PF_frameforaction`.
    fn frameforaction(&mut self) -> Result<(), RunError> {
        let (model, action) = (self.model_asked()?, self.whole(1)?);
        match model {
            Some(ModelFile::Animated(model, _)) => {
                let drawn = self.world().rand() & RANDOM_BITS;
                let chance = int_to_float(drawn.cast_signed()) * (1.0 / MOST_RANDOM);
                self.give_place(model.animation_for_action(action, chance))
            }
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) | None => {
                self.give(-1.0)
            }
        }
    }

    /// `PF_frameduration`.
    fn frameduration(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked()?, self.int_of(1)?);
        let duration = model.and_then(|model| Some(model.animation_info(animation)?.duration));
        self.give(duration.unwrap_or(0.0))
    }

    /// `PF_modelframecount`.
    fn modelframecount(&mut self) -> Result<(), RunError> {
        let count = self.model_asked()?.map_or(0, |model| model.frame_count());
        self.give_place(Some(count))
    }

    /// An event's code and text in two parameters.
    fn set_event(&mut self, first: u16, event: Option<ModelEvent>) -> Result<(), RunError> {
        self.read(|call| {
            let mut call = call.call();
            let (code, text) = match event {
                Some(event) => (event.code, call.engine().strings.set_temp(event.data)),
                None => (0, 0),
            };
            call.set_parm(first, Slot::from_i32(code))?;
            call.set_parm(first.saturating_add(1), Slot::from_i32(text))
        })
    }

    fn set_number(&mut self, n: u16, number: f32) -> Result<(), RunError> {
        self.read(|call| call.call().set_parm(n, Slot::from_f32(number)))
    }

    /// `PF_processmodelevents` (FTEBI-43.6): calls a function for each event from a time on, up to
    /// another that is not part of it.
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-43.6: two times that are the same"
    )]
    fn processmodelevents(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked()?, self.int_of(1)?);
        let (from, to) = (self.number_of(2)?, self.number_of(PARM3)?);
        let function = self.whole(PARM4)?;
        if from == to {
            return Ok(());
        }
        if let Some(model) = model {
            for (time, event) in Events::new(&model, animation, from) {
                if time >= to {
                    break;
                }
                if time >= from {
                    self.set_number(0, time)?;
                    self.set_event(1, Some(event))?;
                    self.world().run(function)?;
                }
            }
        }
        self.set_number(2, to)
    }

    /// `PF_getnextmodelevent` (FTEBI-43.7): the first event after a time, up to another that is
    /// part of it.
    fn getnextmodelevent(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked()?, self.int_of(1)?);
        let (from, to) = (self.number_of(2)?, self.number_of(PARM3)?);
        let found = model.and_then(|model| {
            Events::new(&model, animation, from)
                .take_while(|(time, _)| *time <= to)
                .find(|(time, _)| *time > from)
        });
        let (is_found, time, event) = match found {
            Some((time, event)) => (1.0, time, Some(event)),
            None => (0.0, to, None),
        };
        self.set_number(2, time)?;
        self.set_event(PARM4, event)?;
        self.give(is_found)
    }

    /// `PF_getmodeleventidx`.
    fn getmodeleventidx(&mut self) -> Result<(), RunError> {
        let (model, animation) = (self.animated_asked()?, self.int_of(1)?);
        let place = self.whole(2)?;
        let event = model.and_then(|model| model.event(animation, place));
        self.set_number(PARM3, event.as_ref().map_or(0.0, |event| event.time))?;
        let is_found = if event.is_some() { 1.0 } else { 0.0 };
        self.set_event(PARM4, event)?;
        self.give(is_found)
    }
}
