// SPDX-License-Identifier: GPL-3.0-or-later

//! An edit of the open map: made whole or not at all, sent to the game that plays the map, and undone
//! by a step that holds only what it changed (ADR-0035).

use std::path::PathBuf;

use qs_commands::{BoxError, UndoStep};
use qs_map::{MapChange, MapFile};

use super::{
    EntityIndex, HasMap, LiveChange, LiveMap as _, MapDocument, MapEditError, MapRevision,
};

/// Runs `edit` on the open map of `context` and returns its answer and the step that undoes
/// it, sending the change to the game when one runs on the map (P5-07); an edit that fails
/// leaves the map as it was.
pub(crate) fn edit_map<C: HasMap, T>(
    context: &mut C,
    edit: impl FnOnce(&mut MapDocument) -> Result<T, MapEditError>,
) -> Result<(T, MapStep), MapEditError> {
    edit_map_from(context, edit).map(|(answer, step, _)| (answer, step))
}

/// Runs `edit` as [`edit_map`] does, and answers with the map as it was too.
pub(crate) fn edit_map_from<C: HasMap, T>(
    context: &mut C,
    edit: impl FnOnce(&mut MapDocument) -> Result<T, MapEditError>,
) -> Result<(T, MapStep, MapFile), MapEditError> {
    let document = context.map_store().map_mut()?;
    let before = MapState {
        file: document.file.clone(),
        selected: document.selected,
        staged: document.staged.clone(),
    };
    let view = document.view.clone();
    let edits = document.edits;
    match edit(document).and_then(|answer| document.after_edit(&before.file).map(|()| answer)) {
        Ok(answer) => {
            document.unsaved = true;
            // An edit that takes the map back to where its review began ends the review.
            document.settle_review();
            document.touch_map();
            let step = MapStep::new(edits, &before, document);
            send_changes(context, &before.file);
            Ok((answer, step, before.file))
        }
        Err(error) => {
            document.file = before.file;
            document.selected = before.selected;
            document.staged = before.staged;
            document.view = view;
            Err(error)
        }
    }
}

/// The path of the open map of `context` when the game runs on it and is sent its edits.
fn played_map<C: HasMap>(context: &mut C) -> Option<PathBuf> {
    let path = context.map_store().map()?.path.clone();
    context.live_map()?.plays_in_step(&path).then_some(path)
}

/// Sends what changed from the entities of `before` to the open map's to the game of
/// `context`, when it runs on that map (P5-07, MAP-12).
fn send_changes<C: HasMap>(context: &mut C, before: &MapFile) {
    let Some(path) = played_map(context) else {
        return;
    };
    let Some(document) = context.map_store().map() else {
        return;
    };
    let changes = LiveChange::between(&before.entities, &document.file.entities);
    if let Some(live) = context.live_map()
        && !changes.is_empty()
    {
        live.send_changes(&path, &before.entities, &changes);
    }
}

/// What an edit may change of the open map: what is put back when it fails.
struct MapState {
    file: MapFile,
    selected: Option<EntityIndex>,
    staged: Option<MapFile>,
}

/// What an edit changed of the open map (ADR-0035): undo puts it back, and redo makes it again.
pub(crate) struct MapStep {
    /// The map's [`MapDocument::edits`] before the edit, which undo gives back.
    before: MapRevision,
    /// Its edits after, which redo gives back. A map opened since has had neither.
    after: MapRevision,
    /// What makes the map into its other state.
    file: MapChange,
    /// The selection in the other state.
    selected: Option<EntityIndex>,
    /// The review in the other state (P6-21), only when the edit began or ended one or moved where it
    /// began.
    review: Option<ReviewOf>,
}

/// Where the review of a state of a map began, as what makes that state's map into it; `None` for a
/// state with no review.
struct ReviewOf(Option<MapChange>);

impl ReviewOf {
    /// The review that began at `staged`, of a map that is now `file`.
    fn new(staged: Option<&MapFile>, file: &MapFile) -> Self {
        Self(staged.map(|staged| MapChange::between(staged, file)))
    }

    /// Where it began, of a map that is now `file`.
    fn staged(self, file: &MapFile) -> Option<MapFile> {
        self.0.map(|mut change| {
            let mut staged = file.clone();
            change.swap(&mut staged);
            staged
        })
    }
}

impl MapStep {
    /// The step of the edit that made `document` from what it was `before`, at `edits`.
    fn new(edits: MapRevision, before: &MapState, document: &MapDocument) -> Self {
        Self {
            before: edits,
            after: document.edits,
            file: MapChange::between(&before.file, &document.file),
            selected: before.selected,
            review: (before.staged != document.staged)
                .then(|| ReviewOf::new(before.staged.as_ref(), &before.file)),
        }
    }

    /// Swaps the map and selection of the open map at `from` edits with the other state,
    /// leaving it at `to`.
    fn apply<C: HasMap>(
        &mut self,
        context: &mut C,
        from: MapRevision,
        to: MapRevision,
    ) -> Result<(), BoxError> {
        let is_played = played_map(context).is_some();
        let document = context
            .map_store()
            .document
            .as_mut()
            .filter(|document| document.edits == from)
            .ok_or(MapEditError::NoMap)?;
        // The game is told of the change from the whole map.
        let sent = is_played.then(|| document.file.clone());
        let count = document.file.entities.len();
        let was_open = document.staged.is_some();
        let review = ReviewOf::new(document.staged.as_ref(), &document.file);
        self.file.swap(&mut document.file);
        core::mem::swap(&mut document.selected, &mut self.selected);
        // A rejection undone opens its review again; one that leaves nothing to decide ends it, and the
        // way back opens it.
        let other = self.review.take();
        let is_other = other.is_some();
        if let Some(other) = other {
            document.staged = other.staged(&document.file);
        }
        document.settle_review();
        if is_other || was_open != document.staged.is_some() {
            self.review = Some(review);
        }
        // What is hidden and locked is outside history; when undo or redo changes how many
        // entities there are, its places no longer name the same entities, so it is forgotten.
        if document.file.entities.len() != count {
            document.view.forget();
        }
        document.unsaved = true;
        document.edits = to;
        document.touch();
        if let Some(before) = sent {
            send_changes(context, &before);
        }
        Ok(())
    }
}

impl<C: HasMap + 'static> UndoStep<C> for MapStep {
    fn undo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, self.after, self.before)
    }

    fn redo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, self.before, self.after)
    }

    fn is_over(&self, context: &mut C) -> bool {
        let open = context.map_store().map();
        open.is_none_or(|document| self.after <= document.opened)
    }
}

#[cfg(test)]
mod tests;
