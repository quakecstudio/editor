// SPDX-License-Identifier: GPL-3.0-or-later

//! The project's entity classes as the map editor uses them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use qs_map_edit::ClassInfo;

use crate::map::scene::{ClassLook, Line, load_models};
use crate::suggest::Offer;

use super::MapEditor;

/// The project's entity classes and their models.
#[derive(Debug, Default)]
pub(super) struct Classes {
    /// How each class is drawn, by its name.
    pub(super) looks: HashMap<String, ClassLook>,
    /// The classnames, sorted, as the browser lists them.
    pub(super) names: Vec<String>,
    /// The classnames as `classname` offers them, each a point or a brush entity (UI-24).
    pub(super) offers: Vec<Offer>,
    /// The models' wireframes, by the model's name.
    pub(super) models: HashMap<String, Vec<Line>>,
    /// The models' files, which the textured and lit views draw (P7-08).
    pub(super) model_files: HashMap<String, Arc<[u8]>>,
}

impl MapEditor {
    /// Takes the project's entity classes, and the wireframes of their models from the
    /// project's folder or the game at `game`.
    pub fn set_classes<'a>(
        &mut self,
        classes: impl Iterator<Item = &'a ClassInfo>,
        project: Option<&Path>,
        game: Option<&Path>,
    ) {
        self.classes.looks = classes
            .map(|class| (class.name.clone(), ClassLook::from(class)))
            .collect();
        self.classes.names = self.classes.looks.keys().cloned().collect();
        self.classes.names.sort();
        self.classes.offers = self
            .classes
            .names
            .iter()
            .map(|name| Offer {
                name: name.clone(),
                detail: self
                    .classes
                    .looks
                    .get(name)
                    .map_or_default(|class| class.kind().get().to_owned()),
            })
            .collect();
        let models = load_models(&self.classes.looks, project, game);
        self.classes.models = models.lines;
        self.classes.model_files = models.files;
        self.drawn.forget();
    }
}
