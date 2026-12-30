// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CS_FindModel, CSQC_GetModelForIndex, CSQC_GetModelForName, csqc_setmodel, PF_cs_SetModel, PF_cs_SetModelIndex, PF_cs_PrecacheModel_Internal, PF_cs_PrecacheModel, PF_cs_getmodelindex, PF_cs_getsoundindex, PF_cs_precachefile, PF_cs_PrecacheSound, PF_cs_ModelnameForIndex, PF_cs_SoundnameForIndex, PF_cs_spriteframe
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_CheckOrEnqueDownloadFile
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_FixName

//! The models and sounds that a client's program names, and what its entities look like (CSM-12).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_bsp::{Bsp, BspLoader};
use qs_mdl::animated::AnimatedModel;
use qs_units::{Bounds, Vec3};

use super::frame::Hosting;
use crate::fteqw::ModelIndex;
use crate::fteqw::animations::ModelFile;
use crate::fteqw::map::MapCall;
use crate::messages::Vis;
use crate::server::{Server, ServerCall};

/// `MAX_CSMODELS`: a program's own models are numbered from -1 down to one less than this.
const MOST_OWN: usize = 2048;
/// The size of a model that is not there.
const UNKNOWN_SIZE: f32 = 16.0;

/// The map that a client's program is in, `csqc_world.worldmodel`.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::fteqw) struct World {
    /// Its number, as an entity's `modelindex` has it.
    pub(in crate::fteqw) model: f32,
    pub(super) name: String,
}

impl Default for World {
    fn default() -> Self {
        Self {
            model: 1.0,
            name: String::new(),
        }
    }
}

/// How a model looks to the entity that has it.
pub(super) struct Look {
    pub(super) size: Bounds,
    pub(super) flags: u32,
}

/// The file and the part of it that a brush model's name is for: `*2:maps/a.bsp` is part 2.
fn file_and_part(name: &str) -> (&str, usize) {
    let inline = name.strip_prefix('*').and_then(|name| name.split_once(':'));
    match inline {
        Some((part, file)) => (file, part.parse().unwrap_or(0)),
        None => (name, 0),
    }
}

impl World {
    /// `Mod_FixName`: the name that a model is kept by. A part of the map's name says of which map.
    fn full_name(&self, name: &str) -> String {
        let digits = name.strip_prefix('*').unwrap_or_default();
        let is_part = digits.bytes().all(|byte| byte.is_ascii_digit())
            && digits.bytes().any(|byte| byte != b'0');
        if is_part && !self.name.is_empty() {
            format!("{name}:{}", self.name)
        } else {
            name.to_owned()
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about models or sounds; `None` when it is another's.
    pub(super) fn client_models(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsSetModel => self.setmodel_named(),
            Function::CsSetModelIndex => self.setmodelindex(),
            Function::CsPrecacheModel => self.precache_own_model(),
            Function::CsGetmodelindex => self.getmodelindex(),
            Function::CsGetsoundindex => self.getsoundindex(),
            Function::CsPrecachefile => self.has_file(),
            Function::CsPrecacheSound => self.precache_own_sound(),
            Function::CsModelnameForIndex => self.modelnameforindex(),
            Function::CsSoundnameForIndex => self.soundnameforindex(),
            Function::CsSpriteframe => self.spriteframe(),
            _ => return None,
        })
    }

    /// `PF_cs_SetModel`.
    fn setmodel_named(&mut self) -> Result<(), RunError> {
        let (n, name) = (self.entity(0)?, self.text(1)?);
        let number = self.own_number(&name)?;
        if let Some(flags) = self.set_model_number(n, number)? {
            let mut world = self.world();
            let flags = i32::try_from(flags).unwrap_or(0);
            world.set_extra(n, "modelflags", int_to_float(flags));
        }
        Ok(())
    }

    /// `PF_cs_SetModelIndex`.
    fn setmodelindex(&mut self) -> Result<(), RunError> {
        let (n, number) = (self.entity(0)?, self.int_of(1)?);
        self.set_model_number(n, number).map(|_| ())
    }

    /// `csqc_setmodel` (CSM-12.7): gives entity `n` model `number`, and what the model's flags are
    /// when there is such a model.
    fn set_model_number(&mut self, n: usize, number: i32) -> Result<Option<u32>, RunError> {
        let is_read_only = self.call().is_read_only(EdictNumber::new(n));
        let mut world = self.world();
        if is_read_only {
            world.con_printf(format!("setmodel on readonly entity {n}\n").as_bytes())?;
            return Ok(None);
        }
        world.set_float(n, "modelindex", int_to_float(number));
        let Some(name) = world.model_name(number) else {
            return Ok(None);
        };
        world.set_model_text(n, name.as_bytes());
        let look = world.look_of(number, &name)?;
        world.set_size(n, look.size);
        if n == 0 {
            world.enter_map(number, name, look.size)?;
        } else {
            world.link(n)?;
        }
        Ok(Some(look.flags))
    }

    /// The number of the model `name`, which the program's own list takes when neither list has it.
    fn own_number(&mut self, name: &[u8]) -> Result<i32, RunError> {
        let name = String::from_utf8_lossy(name).into_owned();
        let mut world = self.world();
        if let Some(number) = world.find_model(&name) {
            return Ok(number);
        }
        match world.add_own_model(&name)? {
            Some(number) => Ok(number),
            None => Err(self.run_failure("CSQC ran out of model slots\n")),
        }
    }

    /// `PF_cs_PrecacheModel`.
    fn precache_own_model(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        self.own_number(&name)?;
        self.give_name()
    }

    /// `PF_cs_getmodelindex`.
    fn getmodelindex(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let only_asks = self.optional(1)?.is_some_and(|asks| asks != 0.0);
        let number = if only_asks {
            let name = String::from_utf8_lossy(&name);
            self.world().find_model(&name).unwrap_or(0)
        } else {
            self.own_number(&name)?
        };
        self.give(int_to_float(number))
    }

    /// `PF_cs_getsoundindex` (CSM-12.9).
    fn getsoundindex(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let only_asks = self.optional(1)?.is_some_and(|asks| asks != 0.0);
        let text = String::from_utf8_lossy(&name);
        let engine = self.server.builtins.engine();
        let known = engine.precache_index(Precache::Sound, &text);
        let known = known.filter(|number| *number > 0);
        if known.is_none() && !only_asks && !name.is_empty() {
            self.world().side().asked.sounds.push(name);
        }
        let number = known.and_then(|number| i32::try_from(number).ok());
        self.give(int_to_float(number.unwrap_or(0)))
    }

    /// `PF_cs_precachefile` (CSM-12.10): whether the client has the file.
    fn has_file(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let mut world = self.world();
        let is_here = match world.side().frame.hosting {
            Hosting::Alone | Hosting::Shared => true,
            Hosting::Elsewhere => {
                name.first() == Some(&b'*')
                    || name.starts_with(b"package/")
                    || world.game_file(&String::from_utf8_lossy(&name)).is_some()
            }
        };
        self.answer(is_here.into())
    }

    /// `PF_cs_PrecacheSound`.
    fn precache_own_sound(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        if !name.is_empty() {
            self.world().side().asked.sounds.push(name);
        }
        Ok(())
    }

    /// `PF_cs_ModelnameForIndex`.
    fn modelnameforindex(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        match self.world().model_name(number) {
            Some(name) => self.give_text(name.into_bytes()),
            None => self.give_int(0),
        }
    }

    /// `PF_cs_SoundnameForIndex`.
    fn soundnameforindex(&mut self) -> Result<(), RunError> {
        let number = usize::try_from(self.int_of(0)?).ok();
        let names = self.server.builtins.engine();
        let names = names.precache_names(Precache::Sound);
        let name = number.and_then(|number| names.get(number)).cloned();
        match name.filter(|name| !name.is_empty()) {
            Some(name) => self.give_text(name.into_bytes()),
            None => self.give_int(0),
        }
    }

    /// `PF_cs_spriteframe` (CSM-12.11): the picture that a sprite shows at a time.
    fn spriteframe(&mut self) -> Result<(), RunError> {
        let (name, frame, time) = (self.text(0)?, self.whole(1)?, self.number_of(2)?);
        let number = self.own_number(&name)?;
        let mut world = self.world();
        let model = world.model_file(number)?;
        let name = world.model_name(number).unwrap_or_default();
        let shown = match (model, usize::try_from(frame)) {
            (Some(ModelFile::Sprite(frames)), Ok(frame)) => frames
                .get(frame)
                .map(|timing| timing.picture_name(&name, frame, time)),
            _ => None,
        };
        match shown {
            Some(shown) => self.give_text(shown.into_bytes()),
            None => self.give_int(0),
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// `CS_FindModel` (CSM-12.1): the number of the model `name`, `None` when neither list has it.
    fn find_model(&mut self, name: &str) -> Option<i32> {
        if name.is_empty() {
            return Some(0);
        }
        let side = self.side();
        let full = side.world.full_name(name);
        let own = side.models.iter().position(|own| *own == full);
        if let Some(own) = own {
            return own_model(own);
        }
        let engine = self.server.builtins.engine();
        let number = engine.precache_index(Precache::Model, name)?;
        i32::try_from(number).ok()
    }

    /// Puts the model `name` in the program's own list and loads it; `None` when the list is full.
    fn add_own_model(&mut self, name: &str) -> Result<Option<i32>, RunError> {
        let side = self.side();
        let name = side.world.full_name(name);
        let place = side.models.len();
        if place.saturating_add(1) >= MOST_OWN {
            return Ok(None);
        }
        side.models.push(name.clone());
        let Some(number) = own_model(place) else {
            return Ok(None);
        };
        let game = self.game();
        if let Some(index) = ModelIndex::of(int_to_float(number)) {
            if name.starts_with('*') {
                self.server.loaded_map(index, file_and_part(&name), &name);
            } else {
                self.server.loaded(index, &name, game);
            }
        }
        // It is read now, so that what is wrong with it is said now.
        self.model_file(number)?;
        Ok(Some(number))
    }

    /// The name of model `number`; `None` when there can be none of that number, or the server has
    /// not named it.
    pub(in crate::fteqw) fn model_name(&mut self, number: i32) -> Option<String> {
        if let Ok(number) = usize::try_from(number) {
            let engine = self.server.builtins.engine();
            let names = engine.precache_names(Precache::Model);
            return names.get(number).filter(|name| !name.is_empty()).cloned();
        }
        // One that the program has not used yet has no name, and is a model all the same.
        let place = usize::try_from(number.checked_neg()?).ok()?;
        (place < MOST_OWN).then(|| {
            let own = place.checked_sub(1);
            let own = own.and_then(|own| self.side().models.get(own));
            own.cloned().unwrap_or_default()
        })
    }

    /// How model `number`, which is `name`, looks.
    pub(super) fn look_of(&mut self, number: i32, name: &str) -> Result<Look, RunError> {
        let nothing = Bounds::at(Vec3::ZERO);
        let plain = |size| Look { size, flags: 0 };
        if let Some(bounds) = self.server.builtins.engine().known_bounds(name) {
            return Ok(plain(Bounds::new(bounds.mins.into(), bounds.maxs.into())));
        }
        if name.starts_with('*') {
            return Ok(plain(nothing));
        }
        let file = if name.is_empty() {
            None
        } else {
            self.model_file(number)?
        };
        Ok(match file {
            Some(ModelFile::Animated(model, _)) => match &*model {
                AnimatedModel::Alias(model) => Look {
                    size: model.bounds,
                    flags: model.flags,
                },
                AnimatedModel::HalfLife(_) => plain(nothing),
            },
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) | None => {
                let size = Vec3::splat(UNKNOWN_SIZE);
                plain(Bounds::new(-size, size))
            }
        })
    }

    /// The program's world becomes the map of model `number` (CSM-12.8): every entity is put into
    /// it again.
    fn enter_map(&mut self, number: i32, name: String, size: Bounds) -> Result<(), RunError> {
        let space = size.moved(self.vector(0, "origin"));
        self.set_vector(0, "absmin", space.mins());
        self.set_vector(0, "absmax", space.maxs());
        let (file, _) = file_and_part(&name);
        if let Some(bytes) = (self.server.files)(file) {
            let format = self.server.collision.format();
            if let Ok(bsp) = Bsp::read_format(&bytes, BspLoader::default(), format, &[]) {
                self.server.collision.enter_world(&bsp, size);
                self.server.messages.vis = Vis::new(&bsp, self.game());
            }
        }
        let side = self.side();
        side.world = World {
            model: int_to_float(number),
            name: name.clone(),
        };
        side.asked.world = Some(name);
        for n in 1..self.vm.machine_view().edicts().num_edicts() {
            if !self.is_free(n) {
                self.link(n)?;
            }
        }
        Ok(())
    }
}

/// The number of place `place` of a program's own list.
fn own_model(place: usize) -> Option<i32> {
    let number = i32::try_from(place).ok()?.checked_add(1)?;
    number.checked_neg()
}

impl Server {
    /// The server has given its model or sound of number `number` this name.
    pub(super) fn learn(&mut self, kind: Precache, number: usize, name: &str, game: Game) {
        let engine = self.builtins.engine_mut();
        let names = match kind {
            Precache::Model => &mut engine.model_precache,
            Precache::Sound => &mut engine.sound_precache,
        };
        if names.len() <= number {
            names.resize(number.saturating_add(1), String::new());
        }
        let Some(kept) = names.get_mut(number).filter(|kept| **kept != name) else {
            return;
        };
        name.clone_into(kept);
        match kind {
            Precache::Model => self.loaded(ModelIndex::new(number), name, game),
            Precache::Sound => {}
        }
    }
}
