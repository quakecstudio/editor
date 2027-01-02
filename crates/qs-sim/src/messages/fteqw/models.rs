// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_setmodel_Internal, PF_setmodel, PF_h2set_puzzle_model

//! What a program's entities look like, and how large that makes them (FTEBI-31).

use std::collections::BTreeMap;

use qc_builtins::INLINE_MODEL_PREFIX;
use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{FteError, Function};
use qc_progs::{Game, ModelFormats};
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_mdl::mdl::{IdLimits, MdlRules};
use qs_mdl::{Mdl, SpriteFile};
use qs_units::{Bounds, Vec3};

use super::names::puzzle_model;
use crate::builtins::{PARM0, PARM1};
use crate::server::ServerCall;

/// The box that an entity gets with a model whose own is not known.
const PLAIN_BOX: Bounds = Bounds::new(Vec3::splat(-16.0), Vec3::splat(16.0));

/// `hexen2expansion`: how much wider the box of an alias model is to each side in Hexen II.
const HEXEN2_EXPANSION: f32 = 10.0;

/// What the server keeps of the models that entities have been given.
#[derive(Clone, Debug, Default)]
pub(super) struct ModelsGiven {
    /// The string that `model` is for each name, so that no call makes another.
    names: BTreeMap<Vec<u8>, i32>,
    /// The boxes read from files for `sv_gameplayfix_setmodelrealbox`: `None` for a file that is
    /// not there or is no model.
    boxes: BTreeMap<String, Option<Bounds>>,
}

/// The box that `setmodel` gives an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ModelBox {
    Known(Bounds),
    /// The model has one of its own, and the server cannot tell it: the entity stays as it was.
    Missing,
    /// The model is not one that the game measures.
    Unmeasured,
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that gives an entity a model.
    pub(super) fn model_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Setmodel => self.fte_setmodel(<[u8]>::to_vec),
            Function::H2setPuzzleModel => self.fte_setmodel(puzzle_model),
            _ => return None,
        })
    }

    /// `PF_setmodel_Internal` (FTEBI-31.4, FTEBI-31.5), with the model that `name_of` makes of
    /// parameter 1.
    fn fte_setmodel(&mut self, name_of: impl Fn(&[u8]) -> Vec<u8>) -> Result<(), RunError> {
        let ent = self.vm.parm_edict(PARM0)?;
        let name = name_of(&self.parm_text(PARM1));
        let Some(number) = self.given_model(&name)? else {
            return Ok(());
        };
        self.set_model_text(ent, &name);
        self.set_float(ent, "modelindex", int_to_float(number));
        let size = match self.model_box(&name) {
            ModelBox::Known(size) => Some(size),
            ModelBox::Missing => return Ok(()),
            ModelBox::Unmeasured => self.sizes_alias_models().then_some(PLAIN_BOX),
        };
        if let Some(size) = size {
            self.set_vector(ent, "mins", size.mins());
            self.set_vector(ent, "maxs", size.maxs());
            self.set_vector(ent, "size", size.size());
        }
        self.link(ent)
    }

    /// The number of the model that an entity takes, which is added to the list when it is not
    /// there; `None` when there is no room for it.
    fn given_model(&mut self, name: &[u8]) -> Result<Option<i32>, RunError> {
        if name.is_empty() {
            return Ok(Some(0));
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = self.server.builtins.engine();
        let number = match engine.precache_index(Precache::Model, &text) {
            Some(number) => number,
            None => {
                if self.add_model(&text).is_none() {
                    self.refuse(FteError::NoPrecache(text))?;
                    return Ok(None);
                }
                let warning = format!("WARNING: SV_ModelIndex: model {text} not precached\n");
                self.con_printf(warning.as_bytes())?;
                self.tell_of_name(Precache::Model, &text)?
            }
        };
        Ok(i32::try_from(number).ok())
    }

    fn set_model_text(&mut self, ent: usize, name: &[u8]) {
        let names = &mut self.server.fte.models.names;
        let value = match names.get(name) {
            Some(value) => *value,
            None if name.is_empty() => 0,
            None => {
                let strings = &mut self.server.builtins.engine_mut().strings;
                let value = strings.make(name.to_vec());
                names.insert(name.to_vec(), value);
                value
            }
        };
        self.set_entity_raw(ent, "model", value);
    }

    /// Whether an alias model gives an entity a size (FTEBI-31.5).
    fn sizes_alias_models(&self) -> bool {
        match self.game() {
            Game::Quake | Game::Hexen2 => true,
            Game::QuakeWorld => self.is_on("sv_gameplayfix_setmodelsize_qw"),
        }
    }

    /// The box of a model (FTEBI-31.5).
    fn model_box(&mut self, name: &[u8]) -> ModelBox {
        let text = String::from_utf8_lossy(name).into_owned();
        let is_inline = name.first() == Some(&INLINE_MODEL_PREFIX);
        let is_measured = match self.game() {
            Game::Quake | Game::QuakeWorld => false,
            Game::Hexen2 => !name.is_empty(),
        };
        let has_own_box = self.is_on("sv_gameplayfix_setmodelrealbox")
            && (self.sizes_alias_models() || name.ends_with(b".spr"));
        let is_map = is_inline || name.ends_with(b".bsp");
        let size = if is_map || is_measured && !has_own_box {
            let known = self.server.builtins.engine().known_bounds(&text);
            let known = known.map(|known| Bounds::new(known.mins.into(), known.maxs.into()));
            if is_map {
                known
            } else {
                known.or_else(|| self.named_model_file(&text)?.bounds(HEXEN2_EXPANSION))
            }
        } else if has_own_box {
            self.own_box(text)
        } else {
            None
        };
        match size {
            Some(size) => ModelBox::Known(size),
            None if is_map || is_measured => ModelBox::Missing,
            None => ModelBox::Unmeasured,
        }
    }

    /// The box that the model in the file `name` has of its own, which is read once.
    fn own_box(&mut self, name: String) -> Option<Bounds> {
        if let Some(read) = self.server.fte.models.boxes.get(&name) {
            return *read;
        }
        let read = self.read_box(&name);
        self.server.fte.models.boxes.insert(name, read);
        read
    }

    /// Every pose of an alias model, a sprite's size, or the box of a model with animations.
    fn read_box(&self, name: &str) -> Option<Bounds> {
        let bytes = (self.server.files)(name)?;
        if let Ok(SpriteFile { sprite, .. }) = SpriteFile::read(&bytes, ModelFormats::Fte) {
            let (mins, maxs) = sprite.bounds();
            let corner = |corner: [i32; 3]| Vec3::from(corner.map(int_to_float));
            return Some(Bounds::new(corner(mins), corner(maxs)));
        }
        let rules = match self.game() {
            Game::Quake | Game::QuakeWorld => MdlRules::Quake,
            Game::Hexen2 => MdlRules::Hexen2,
        };
        let Ok(model) = Mdl::read_for(&bytes, IdLimits::Unchecked, rules) else {
            return self.named_model_file(name)?.bounds(0.0);
        };
        let (mins, maxs) = model.pose_bounds();
        Some(Bounds::new(Vec3::from(mins), Vec3::from(maxs)))
    }
}
