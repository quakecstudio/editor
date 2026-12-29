// SPDX-License-Identifier: GPL-3.0-or-later

//! What the map view draws, built from the open map: the scene, the external maps in it and the
//! faces of the textured and lit views.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use eframe::egui_wgpu::RenderState;
use qs_bsp::BspFormat;
use qs_layout::MapShading;
use qs_map_edit::{EntityIndex, MapDocument, MapRevision};
#[cfg(test)]
use qs_units::Bounds;

use crate::map::scene::{ClassLook, Line, Scene};
use crate::map::shading::{ShadedView, TRIGGER, TexturedFrom};

use super::MapEditor;

/// The external maps the view draws (MAP-14): the project's folder they are looked for in after
/// the map's own, every file an instance may name, watched so one written or made is drawn, the
/// files read, kept until one changes, and how many times one changed on disk.
#[derive(Debug, Default)]
struct Externals {
    root: Option<PathBuf>,
    files: Vec<PathBuf>,
    read: HashMap<PathBuf, Option<Vec<u8>>>,
    changes: u64,
}

impl Externals {
    /// The bytes of the external map `name` of the map `document`, from the first of its
    /// folders that has it, read once until one changes; every place it may be is watched.
    fn read(&mut self, document: &MapDocument, name: &str) -> Option<Vec<u8>> {
        let mut found = None;
        for dir in document.external_folders(self.root.as_deref()) {
            let path = dir.join(name);
            if !self.files.contains(&path) {
                self.files.push(path.clone());
            }
            if found.is_none() {
                found.clone_from(
                    self.read
                        .entry(path)
                        .or_insert_with_key(|path| std::fs::read(path).ok()),
                );
            }
        }
        found
    }

    /// Forgets what was read and watched, one of the files having changed or the scene being
    /// built again.
    fn forget(&mut self) {
        self.files.clear();
    }
}

/// What the map view draws of the open map, built again when the map changes.
#[derive(Debug, Default)]
pub(super) struct Drawn {
    /// The map's lines, brushes, entities and links.
    pub(super) scene: Scene,
    /// The document's path and edits, and the external maps' changes, the scene was built
    /// from; none to build it again.
    from: Option<(PathBuf, MapRevision, u64)>,
    /// How many times the scene was built, which the textured mesh follows.
    builds: u64,
    /// The external maps the scene drew (MAP-14), each as read, and how many times one of them
    /// changed on disk.
    externals: Externals,
    /// The scene's lines whose entity has no brushes the textured and lit views draw as faces,
    /// such as a point entity's box or an external map's instance: the lines still drawn over
    /// the faces. Kept with the scene, so a frame does not test every brush edge (#966).
    pub(super) unfaced: Vec<(EntityIndex, Line)>,
    /// The trigger entities, which the textured view leaves out.
    triggers: BTreeSet<EntityIndex>,
    /// The scene's brushes with a face the textured view leaves out, by their place in it: a
    /// trigger's, or one with a clip, skip or hint face. Their edges stay drawn over the faces,
    /// so they can be seen and picked.
    pub(super) outlined: Vec<usize>,
    /// How the 3D view draws the map (P7-13).
    pub(super) shaded: ShadedView,
}

impl Drawn {
    /// Has the scene built again on the next frame, what it is made from having changed.
    pub(super) fn forget(&mut self) {
        self.from = None;
    }

    /// Builds the scene when the map or an external map in it changed since the last frame;
    /// whether it did. `targeting` are the keys the code fires entities by.
    fn rebuild(
        &mut self,
        document: &MapDocument,
        looks: &HashMap<String, ClassLook>,
        targeting: &[String],
    ) -> Rebuilt {
        let from = (
            document.path().to_path_buf(),
            document.edits(),
            self.externals.changes,
        );
        if self.from.as_ref() == Some(&from) {
            return Rebuilt::No;
        }
        self.externals.forget();
        let externals = &mut self.externals;
        let mut load = |name: &str| externals.read(document, name);
        self.scene = Scene::build(document, looks, targeting, &mut load);
        self.builds = self.builds.wrapping_add(1);
        let faced: BTreeSet<EntityIndex> = self.scene.brushes.iter().map(|b| b.entity).collect();
        self.unfaced = self
            .scene
            .lines
            .iter()
            .filter(|(owner, _)| !faced.contains(owner))
            .copied()
            .collect();
        // Triggers are left out of the textured view, as the game does not draw them.
        self.triggers = document
            .file()
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.classname().is_some_and(|c| c.starts_with(TRIGGER)))
            .map(|(index, _)| EntityIndex::new(index))
            .collect();
        self.outlined = self.scene.outlined(&self.triggers);
        self.from = Some(from);
        Rebuilt::Yes
    }
}

/// Whether the scene was built again for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rebuilt {
    /// It was, so an entity or brush selected before may be gone.
    Yes,
    /// Nothing it is made from changed.
    No,
}

/// A hash of `set`, which changes when the set does.
fn hash_of(set: &BTreeSet<EntityIndex>) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    set.hash(&mut hasher);
    hasher.finish()
}

impl MapEditor {
    /// Builds what the view draws again where the map changed, and drops from the selection
    /// what is gone.
    pub(super) fn rebuild(&mut self, document: &MapDocument) {
        let looks = &self.classes.looks;
        if self.drawn.rebuild(document, looks, &self.linking.targeting) == Rebuilt::Yes {
            let count = document.file().entities.len();
            self.also.retain(|entity| entity.get() < count);
            self.tools.keep_found(&self.drawn.scene);
        }
    }

    /// Makes the textured or lit faces again where the scene, `hidden` or the textures changed
    /// (P7-13).
    pub(super) fn shade(
        &mut self,
        document: &MapDocument,
        view: (MapShading, Option<&RenderState>, BspFormat),
        hidden: &BTreeSet<EntityIndex>,
    ) {
        let unseen: BTreeSet<EntityIndex> = hidden.union(&self.drawn.triggers).copied().collect();
        let from = TexturedFrom {
            scene: self.drawn.builds,
            hidden: hash_of(&unseen),
            sources: self.browsers.textures.loads(),
        };
        self.drawn.shaded.refresh(
            view,
            document,
            (&self.drawn.scene, from, &unseen),
            (self.browsers.textures.sources(), &self.classes.model_files),
        );
    }

    /// How the 3D view draws the map, for tests.
    #[cfg(test)]
    pub(crate) const fn shaded(&self) -> &ShadedView {
        &self.drawn.shaded
    }

    /// The textured mesh of the scene as drawn now, for tests.
    #[cfg(test)]
    #[expect(
        clippy::absolute_paths,
        reason = "test code: one call into the shading module"
    )]
    pub(crate) fn textured_mesh(&self) -> qs_render::MapMesh {
        let sources = self.browsers.textures.sources();
        self.drawn.scene.textured_mesh(
            &mut |name| crate::map::shading::decoded(sources, name),
            &BTreeSet::new(),
            qs_render::Look::QuakeSpasm,
        )
    }

    /// Takes the project's folder, where external maps are read when they are not beside the
    /// map (MAP-14).
    pub fn set_project_root(&mut self, root: Option<PathBuf>) {
        if self.drawn.externals.root != root {
            self.drawn.externals.root = root;
            self.externals_changed();
        }
    }

    /// The external map files the view draws, to watch for another program's writes.
    pub fn external_watched(&self) -> Vec<PathBuf> {
        self.drawn.externals.files.clone()
    }

    /// Draws the external maps again, one of them changed on disk.
    pub fn externals_changed(&mut self) {
        self.drawn.externals.changes = self.drawn.externals.changes.wrapping_add(1);
        self.drawn.externals.read.clear();
    }

    /// The scene the view draws, for tests.
    #[cfg(test)]
    pub(crate) const fn scene(&self) -> &Scene {
        &self.drawn.scene
    }

    /// The box around the map's first `entities` entities, as the standard views frame it.
    #[cfg(test)]
    pub(crate) fn bounds(&self, entities: usize) -> Option<Bounds> {
        self.drawn
            .scene
            .bounds_of((0..entities).map(EntityIndex::new), None)
    }
}
