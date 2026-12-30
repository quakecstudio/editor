// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, Model_CheckDownloads

//! The models that a client of FTEQW's server knows.

use qs_mdl::animated::{BoneMatrix, FrameState};
use qs_sim::fteqw_network::{Leaning, LinkedModel, LinkedModels, ModelIndex};

use crate::client::level::Level;
use crate::client::{Client, Event, ParseError};
use crate::models::{ModelInfo, ModelKind, Models};

impl LinkedModels for Level {
    fn model(&self, number: ModelIndex) -> Option<LinkedModel> {
        let info = self.models.get(number.index())?.as_ref()?;
        let leaning = match info.kind {
            ModelKind::Alias { .. } | ModelKind::Animated(_) => Leaning::AsMeshes,
            ModelKind::Brush | ModelKind::Sprite { .. } => Leaning::AsTheMap,
        };
        Some(LinkedModel {
            name: self.model_names.get(number.index())?.clone(),
            leaning,
            flags: info.flags.cast_unsigned(),
            trail: None,
            steady_effect: None,
        })
    }

    fn tag(&self, number: ModelIndex, tag: u16, shown: &FrameState<'_>) -> Option<BoneMatrix> {
        let info = self.models.get(number.index())?.as_ref()?;
        match &info.kind {
            ModelKind::Animated(model) => model.tag_place(usize::from(tag).checked_sub(1)?, shown),
            ModelKind::Alias { .. } | ModelKind::Brush | ModelKind::Sprite { .. } => None,
        }
    }
}

impl Client {
    /// A model that may be missing: FTEQW's client goes on without it, and only the map itself has
    /// to be there.
    pub(in crate::client) fn describe_model(
        &self,
        name: &str,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Option<ModelInfo> {
        let info = models.describe(name);
        if info.is_none() && !name.is_empty() {
            events.push(Event::Print(
                format!("^&C0Unable to load {name}\n").into_bytes(),
            ));
        }
        info
    }

    /// The models of a level, `names` being those from number 1 on. A game that FTEQW does not run
    /// stops for any that is missing.
    pub(in crate::client) fn describe_models(
        &self,
        names: &[String],
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<Vec<Option<ModelInfo>>, ParseError> {
        let mut known = vec![None];
        for (at, name) in names.iter().enumerate() {
            let may_be_missing = self.fteqw.is_some() && at != 0;
            let info = if may_be_missing {
                self.describe_model(name, models, events)
            } else {
                let missing = || ParseError::ModelNotFound(name.clone());
                Some(models.describe(name).ok_or_else(missing)?)
            };
            known.push(info);
        }
        Ok(known)
    }
}
