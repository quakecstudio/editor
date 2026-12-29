// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map's changes sent to the running game, so an edit shows without a compile.

use std::path::Path;

use qs_engine::{Client, ClientError, EntityTarget};
use qs_map::Entity;
use qs_map_edit::LiveChange;
use qs_map_edit::MapGame as _;
use serde_json::Value;

use super::{Played, Preview, Step};
use crate::games::GameName;
use crate::{GameFolders, LiveMap};

impl Preview {
    /// Whether the map editor's changes to the map at `path` go to the game: it plays that
    /// map, the map named by the file's stem in any case, and has not been found out of step
    /// with the editor since the map loaded (P5-07).
    #[must_use]
    pub fn plays_in_step(&self, path: &Path) -> bool {
        // L-247: a game played from its install is not on the project's map.
        let Some(live) = self
            .live
            .as_ref()
            .filter(|live| live.played == Played::Project)
        else {
            return false;
        };
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let on_map = live
            .map
            .as_deref()
            .zip(stem)
            .is_some_and(|(map, stem)| map.eq_ignore_ascii_case(stem));
        on_map && live.step != Step::Apart
    }

    /// Puts the game playing the map at `path` out of step with the editor, which read the map
    /// again from disk: its edits reach the game at the next compile (P5-17), said once.
    pub(crate) fn map_read_again(&mut self, path: &Path) {
        if !self.plays_in_step(path) {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            live.step = Step::Apart;
        }
        self.push_line(
            "The map was read again from disk: its edits reach the game at the next compile",
            "warning",
        );
    }

    /// Sends the map editor's `changes` to the game when [`Preview::plays_in_step`] the map at
    /// `path` (P5-07, MAP-12). The first time after the map loads, the editor's entities
    /// before the change, `before`, are checked against those the game loaded, by classname in
    /// order (BRIDGE-4.13): a map edited since it was compiled, or one whose compiler merged
    /// entities into the world, is out of step, and its changes reach the game at the next
    /// compile. A change the game refuses, or a brush entity placed, which needs a compile,
    /// puts the two out of step too; each case is said once in the console.
    pub(crate) fn send_map_changes(
        &mut self,
        path: &Path,
        before: &[Entity],
        changes: &[LiveChange],
    ) {
        if !self.plays_in_step(path) {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let mut note = None;
        if live.step == Step::Unchecked {
            let editor: Vec<String> = before
                .iter()
                .map(|entity| {
                    String::from_utf8_lossy(entity.classname().unwrap_or_default()).into_owned()
                })
                .collect();
            if live.classnames == editor {
                live.step = Step::Same;
            } else {
                live.step = Step::Apart;
                note = Some(
                    "The map in the editor is not the one the game loaded: its edits reach the \
                     game at the next compile"
                        .to_owned(),
                );
            }
        }
        for change in changes {
            if live.step == Step::Apart {
                break;
            }
            live.edits = live.edits.saturating_add(1);
            let sent = match change {
                LiveChange::NeedsCompile { .. } => Err(
                    "a brush entity reaches the game at the next compile; later edits wait for it"
                        .to_owned(),
                ),
                _ => change
                    .send(&mut live.client)
                    .map(drop)
                    .map_err(|error| error.to_string()),
            };
            if let Err(why) = sent {
                live.step = Step::Apart;
                note = Some(format!("The map edit did not reach the game: {why}"));
            }
        }
        if let Some(line) = note {
            self.push_line(&line, "warning");
        }
    }
}

/// Sends a change of the map's entities to a game.
pub trait SendLive {
    /// Sends the change over the bridge (BRIDGE-4.13): `entity/spawn` at its place,
    /// `entity/remove` or `entity/edit` of the entity there; nothing for
    /// [`LiveChange::NeedsCompile`], answered with `null`.
    ///
    /// # Errors
    ///
    /// The request's [`ClientError`]: the game refused it, as for a model the map has not
    /// precached (BRIDGE-4.12) or an entity in no edict.
    fn send(&self, client: &mut Client) -> Result<Value, ClientError>;
}

impl SendLive for LiveChange {
    fn send(&self, client: &mut Client) -> Result<Value, ClientError> {
        match self {
            LiveChange::Spawn {
                place,
                classname,
                pairs,
            } => client.spawn(classname, &as_strs(pairs), Some(place.get())),
            LiveChange::Remove { place } => client.remove(EntityTarget::MapEntity(place.get())),
            LiveChange::NeedsCompile { .. } => Ok(Value::Null),
            LiveChange::Edit { place, pairs } => {
                client.edit_entity(EntityTarget::MapEntity(place.get()), &as_strs(pairs))
            }
        }
    }
}

/// Key-values as the client takes them.
fn as_strs(pairs: &[(String, String)]) -> Vec<(&str, &str)> {
    pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
}

/// What the map editor asks of the game (`HasMap`): the play loop's.
impl LiveMap for Preview {
    type Game = GameName;

    fn plays_in_step(&self, map: &Path) -> bool {
        Self::plays_in_step(self, map)
    }

    fn send_changes(&mut self, map: &Path, before: &[Entity], changes: &[LiveChange]) {
        self.send_map_changes(map, before, changes);
    }

    fn read_again(&mut self, map: &Path) {
        self.map_read_again(map);
    }

    fn game_folders(&self, game: GameName) -> GameFolders {
        GameFolders {
            base: self.game_base_path(game),
            chosen: self.game_folder(self.title(game)).map(Path::to_path_buf),
            maps: game.maps(),
            roster: game.roster(),
        }
    }
}
