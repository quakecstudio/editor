// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::Path;

use qs_commands::params::{Field, FieldKind, Offer, SourceValues, ValueSource};
use qs_map_edit::MAP_OPEN;
use qs_map_edit::testing::{Opening, room};
use serde_json::json;

use super::WorkspaceSources;
use crate::OPEN_PROJECT;
use crate::map::compile::tests::{Context, open};

impl SourceValues for Context {
    fn values(&mut self, source: ValueSource) -> Vec<Offer> {
        self.source_values(source)
    }
}

/// A field that takes `source`'s values.
fn field(source: ValueSource) -> Field {
    Field {
        name: "x".to_owned(),
        description: None,
        kind: FieldKind::Text,
        required: true,
        default: None,
        source: Some(source),
    }
}

/// The values offered for `source`, and their notes.
fn offered(session: &mut qs_commands::Session<Context>, source: ValueSource) -> Vec<Offer> {
    session.offers(&field(source)).0
}

/// The values of `offers`.
fn values(offers: &[Offer]) -> Vec<&str> {
    offers.iter().map(|offer| offer.value.as_str()).collect()
}

/// What `offers` are shown as.
fn labels(offers: &[Offer]) -> Vec<&str> {
    offers.iter().map(Offer::label).collect()
}

// No spec statement: L-119: each source is answered from a fixture project with a map open:
// its compiled files and its maps by path from the root, no hidden folder or link walked,
// the map's entities by number with
// their classnames, the classnames and symbols its code defines, and the map's textures
#[test]
fn each_source_answers_from_the_project_and_the_open_map() {
    let map = room("sources", "floor", Opening::Sealed);
    let dir = map.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("progs.src"), "progs.dat\nsrc/a.qc\n").unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/a.qc"),
        "entity self; float counter;\n\
         /*QUAKED monster_dog (1 0 0) (-32 -32 -24) (32 32 40)\n*/\n\
         void() monster_dog = {};\nvoid() worldspawn = {};\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::copy(&map, dir.join("maps/other.map")).unwrap();
    // A folder named with a leading dot is passed over, and a link is not followed: this one
    // loops back to the root.
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::copy(&map, dir.join(".git/hidden.map")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir, dir.join("maps/loop")).unwrap();
    let mut session = open(Path::new(&map));
    // Nothing of the project before one is open, but the open map's own.
    assert!(offered(&mut session, ValueSource::ProjectFiles).is_empty());
    assert!(offered(&mut session, ValueSource::Maps).is_empty());
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    // Each file is offered as the commands take it, and shown by its path from the root.
    let files = offered(&mut session, ValueSource::ProjectFiles);
    assert_eq!(labels(&files), ["src/a.qc"]);
    for file in &files {
        assert!(Path::new(&file.value).is_absolute(), "{file:?}");
        session
            .execute(crate::OPEN_FILE, json!({ "path": file.value }))
            .unwrap();
    }
    let maps = offered(&mut session, ValueSource::Maps);
    assert_eq!(labels(&maps), ["maps/other.map", "sources.map"]);
    assert!(maps.iter().all(|map| Path::new(&map.value).is_absolute()));
    session
        .execute(MAP_OPEN, json!({ "path": maps.first().unwrap().value }))
        .unwrap();
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    let entities = offered(&mut session, ValueSource::Entities);
    assert_eq!(values(&entities), ["0", "1"]);
    assert_eq!(
        entities.get(1).and_then(|e| e.note.as_deref()),
        Some("info_player_start")
    );
    let classnames = offered(&mut session, ValueSource::Classnames);
    assert!(
        values(&classnames).contains(&"monster_dog"),
        "{classnames:?}"
    );
    let symbols = offered(&mut session, ValueSource::Symbols);
    let counter = symbols.iter().find(|s| s.value == "counter").unwrap();
    assert_eq!(counter.note.as_deref(), Some("src/a.qc"));
    assert_eq!(
        symbols.iter().filter(|s| s.value == "self").count(),
        1,
        "each once"
    );
    let textures = offered(&mut session, ValueSource::Textures);
    assert!(
        values(&textures).contains(&"wall"),
        "the WAD's: {textures:?}"
    );
    assert!(
        values(&textures).contains(&"floor"),
        "a face's: {textures:?}"
    );
}
