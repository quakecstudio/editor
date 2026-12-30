// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_objerror, PF_setorigin, PF_setsize, PF_setmodel_Internal, PF_setmodel, PF_h2set_puzzle_model

//! What a program's entities look like and where they are (FTEBI-31).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{FteError, Function};
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_mdl::mdl::{IdLimits, MdlRules};
use qs_mdl::{Mdl, Sprite};
use qs_units::{Bounds, Vec3};

use std::collections::BTreeMap;

use super::animations::ModelFile;
use super::map::MapCall;
use super::precaching::puzzle_model;
use crate::fteqw::ModelIndex;
use crate::server::ServerCall;

/// The size that Quake gives every model that is no part of a map.
const MODEL_SIZE: f32 = 16.0;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about how an entity looks.
    pub(super) fn model(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Objerror => self.objerror(),
            Function::Setorigin => self.setorigin(),
            Function::Setsize => self.setsize(),
            Function::Setmodel => self.setmodel(),
            Function::H2setPuzzleModel => self.set_puzzle_model(),
            _ => return None,
        })
    }

    /// `PF_objerror` (FTEBI-31.1): the entity is shown and freed, and the program's run ends.
    fn objerror(&mut self) -> Result<(), RunError> {
        let text = self.text_from(0)?;
        let n = self.read(|call| Ok(call.call().self_entity()))?;
        self.read(|call| call.call().object_error(n, &text))
    }

    fn is_read_only(&mut self, n: usize) -> bool {
        self.call().is_read_only(EdictNumber::new(n))
    }

    /// `PF_setorigin`.
    fn setorigin(&mut self) -> Result<(), RunError> {
        let (n, place) = (self.entity(0)?, self.point(1)?);
        let is_read_only = self.is_read_only(n);
        let mut world = self.world();
        if is_read_only {
            return world.con_printf(format!("setorigin on entity {n}\n").as_bytes());
        }
        world.set_vector(n, "origin", place);
        world.link(n)
    }

    /// `PF_setsize` (FTEBI-31.3).
    fn setsize(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let size = Bounds::new(self.point(1)?, self.point(2)?);
        let is_read_only = self.is_read_only(n);
        let mut world = self.world();
        if world.is_free(n) {
            let is_told = match world.game() {
                Game::Quake | Game::QuakeWorld => true,
                Game::Hexen2 => world.is_on("developer"),
            };
            if is_told {
                self.call().warn(&format!("setsize edict {n} was free\n"));
            }
            return Ok(());
        }
        if is_read_only {
            return world.con_printf(format!("setsize on readonly entity {n}\n").as_bytes());
        }
        world.set_size(n, size);
        world.link(n)
    }

    /// `PF_setmodel`.
    fn setmodel(&mut self) -> Result<(), RunError> {
        let (n, name) = (self.entity(0)?, self.text(1)?);
        self.set_model(n, &name)
    }

    /// `PF_h2set_puzzle_model`.
    fn set_puzzle_model(&mut self) -> Result<(), RunError> {
        let (n, name) = (self.entity(0)?, self.text(1)?);
        self.set_model(n, &puzzle_model(&name))
    }

    /// `PF_setmodel_Internal` (FTEBI-31.4, FTEBI-31.5).
    fn set_model(&mut self, n: usize, name: &[u8]) -> Result<(), RunError> {
        let complaint = if self.is_read_only(n) {
            Some("is read-only")
        } else if self.world().is_free(n) {
            Some("was free")
        } else {
            None
        };
        if let Some(complaint) = complaint {
            self.call()
                .warn(&format!("setmodel edict {n} {complaint}\n"));
            return Ok(());
        }
        let Some(index) = self.model_number(name)? else {
            return Ok(());
        };
        let mut world = self.world();
        world.set_model_text(n, name);
        world.set_float(n, "modelindex", int_to_float(index));
        let is_sized = match world.game() {
            Game::Quake | Game::Hexen2 => true,
            Game::QuakeWorld => world.is_on("sv_gameplayfix_setmodelsize_qw"),
        };
        let size = match world.model_box(name) {
            Some(size) => Some(size),
            // An inline model that the map does not have, and a file that Hexen II does not find,
            // change nothing.
            None if world.is_measured(name) => return Ok(()),
            None if is_sized => Some(Bounds::new(
                Vec3::splat(-MODEL_SIZE),
                Vec3::splat(MODEL_SIZE),
            )),
            None => None,
        };
        if let Some(size) = size {
            world.set_size(n, size);
        }
        world.link(n)
    }

    /// The number of a model that an entity takes, which is precached now when it was not; `None`
    /// when there is no room for it.
    fn model_number(&mut self, name: &[u8]) -> Result<Option<i32>, RunError> {
        if name.is_empty() {
            return Ok(Some(0));
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let engine = self.server.builtins.engine();
        let known = engine.precache_index(Precache::Model, &text);
        let number = match known {
            Some(number) => Some(number),
            None => {
                let mut world = self.world();
                let added = world.add_model(&text);
                if added.is_some() {
                    world.con_printf(
                        format!("WARNING: SV_ModelIndex: model {text} not precached\n").as_bytes(),
                    )?;
                    world.tell_of_precache(Precache::Model, &text)?;
                }
                added
            }
        };
        let Some(number) = number else {
            self.refuse_with(FteError::NoPrecache(text))?;
            return Ok(None);
        };
        Ok(i32::try_from(number).ok())
    }
}

/// What Hexen II adds to each side of a model's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Margin {
    None,
    Hexen2,
}

/// What the server keeps of the models that entities have been given.
#[derive(Clone, Debug, Default)]
pub(super) struct ModelsGiven {
    /// The string that `model` is for each name, so that no call makes another.
    names: BTreeMap<Vec<u8>, i32>,
    /// The boxes read from files: `None` for a file that is not there or not a model.
    boxes: BTreeMap<(String, Margin), Option<Bounds>>,
    /// The models that the program has asked about: `None` for one that cannot be read.
    files: BTreeMap<String, Option<ModelFile>>,
}

impl ModelsGiven {
    /// The model of a name: `None` when no one has asked for it yet.
    pub(super) fn file(&self, name: &str) -> Option<Option<ModelFile>> {
        self.files.get(name).cloned()
    }

    pub(super) fn keep(&mut self, name: String, model: Option<ModelFile>) {
        self.files.insert(name, model);
    }
}

impl ServerCall<'_, '_, '_> {
    pub(super) fn set_size(&mut self, n: usize, size: Bounds) {
        self.set_vector(n, "mins", size.mins());
        self.set_vector(n, "maxs", size.maxs());
        self.set_vector(n, "size", size.size());
    }

    pub(super) fn set_model_text(&mut self, n: usize, name: &[u8]) {
        let models = &mut self.server.fteqw.models;
        let value = match models.names.get(name) {
            Some(value) => *value,
            None if name.is_empty() => 0,
            None => {
                let strings = &mut self.server.builtins.engine_mut().strings;
                let value = strings.make(name.to_vec());
                models.names.insert(name.to_vec(), value);
                value
            }
        };
        self.set_entity_raw(n, "model", value);
    }

    /// Whether an entity takes no size but the model's own.
    fn is_measured(&self, name: &[u8]) -> bool {
        name.first() == Some(&b'*')
            || match self.game() {
                Game::Quake | Game::QuakeWorld => false,
                Game::Hexen2 => !name.is_empty(),
            }
    }

    /// The box of a model whose size the server knows (FTEBI-31.5): a brush model's, and the ones
    /// that Hexen II and `sv_gameplayfix_setmodelrealbox` load.
    fn model_box(&mut self, name: &[u8]) -> Option<Bounds> {
        let text = String::from_utf8_lossy(name).into_owned();
        let is_brush = name.first() == Some(&b'*') || name.ends_with(b".bsp");
        let margin = if is_brush {
            let bounds = self.server.builtins.engine().known_bounds(&text)?;
            return Some(Bounds::new(
                Vec3::from(bounds.mins),
                Vec3::from(bounds.maxs),
            ));
        } else if self.is_on("sv_gameplayfix_setmodelrealbox") {
            Margin::None
        } else if self.is_measured(name) {
            Margin::Hexen2
        } else {
            return None;
        };
        let key = (text, margin);
        if let Some(known) = self.server.fteqw.models.boxes.get(&key) {
            return *known;
        }
        let read = self.read_box(&key.0, margin);
        self.server.fteqw.models.boxes.insert(key, read);
        read
    }

    /// The box of the model in a file: every pose of an alias model, or a sprite's size.
    fn read_box(&self, name: &str, margin: Margin) -> Option<Bounds> {
        let bytes = (self.server.files)(name)?;
        if let Ok(sprite) = Sprite::read(&bytes) {
            let (mins, maxs) = sprite.bounds();
            return Some(Bounds::new(
                Vec3::from(mins.map(int_to_float)),
                Vec3::from(maxs.map(int_to_float)),
            ));
        }
        let rules = match self.game() {
            Game::Quake | Game::QuakeWorld => MdlRules::Quake,
            Game::Hexen2 => MdlRules::Hexen2,
        };
        let model = Mdl::read_for(&bytes, IdLimits::Unchecked, rules).ok()?;
        let (mins, maxs) = match margin {
            Margin::None => model.pose_bounds(),
            Margin::Hexen2 => model.hexen2_bounds(),
        };
        Some(Bounds::new(Vec3::from(mins), Vec3::from(maxs)))
    }

    /// Adds a model to the list and loads it; `None` when the list is full.
    pub(super) fn add_model(&mut self, name: &str) -> Option<usize> {
        let game = self.game();
        let engine = self.server.builtins.engine_mut();
        engine.precache(Precache::Model, name).ok()?;
        let index = engine.precache_index(Precache::Model, name)?;
        self.server.loaded(ModelIndex::new(index), name, game);
        Some(index)
    }
}
