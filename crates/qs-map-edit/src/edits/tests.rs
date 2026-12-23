// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use proptest::prelude::*;
use qs_commands::Session;
use serde_json::{Value, json};

use crate::testing::{MapContext, Opening, room};
use crate::{
    MAP_BRUSH_CREATE, MAP_BRUSH_DELETE, MAP_BRUSH_MOVE, MAP_DELETE, MAP_DUPLICATE, MAP_MOVE,
    MAP_OPEN, MAP_PLACE, MAP_REJECT, MAP_REMOVE_KEY, MAP_SELECT, MAP_SET_KEY, MAP_STAGE,
    MAP_STAGED,
};

/// The edit that `kind` numbers, of the parts of the map that `a` and `b` number.
fn edit(kind: u8, a: u8, b: u8) -> (&'static str, Value) {
    let near = f64::from(b) * 16.0;
    match kind {
        0 => (
            MAP_PLACE,
            json!({ "classname": "light", "origin": [near, 0.0, 0.0] }),
        ),
        1 => (MAP_MOVE, json!({ "entity": a, "by": [near, 0.0, 0.0] })),
        2 => (MAP_DELETE, json!({ "entity": a })),
        3 => (MAP_DUPLICATE, json!({ "entity": a })),
        4 => (
            MAP_SET_KEY,
            json!({ "entity": a, "key": "light", "value": b.to_string() }),
        ),
        5 => (MAP_REMOVE_KEY, json!({ "entity": a, "key": "light" })),
        6 => (
            MAP_BRUSH_CREATE,
            json!({ "min": [0.0, 0.0, 0.0], "max": [near + 16.0, 16.0, 16.0] }),
        ),
        7 => (
            MAP_BRUSH_MOVE,
            json!({ "entity": 0, "brushes": [b], "by": [16.0, 0.0, 0.0] }),
        ),
        8 => (MAP_BRUSH_DELETE, json!({ "entity": 0, "brush": b })),
        _ => (MAP_REJECT, json!({ "hunks": [a] })),
    }
}

/// The map's bytes, its selection and what waits in its review.
fn state(session: &mut Session<MapContext>) -> (Vec<u8>, Option<crate::EntityIndex>, Value) {
    let waits = session.execute(MAP_STAGED, json!({})).unwrap();
    let map = session.context().map().unwrap();
    (map.file().to_bytes(), map.selected(), waits)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    // No spec statement: ADR-0035, L-266: any run of map edits, undone and redone, gives the map back byte
    // for byte at each step, with its selection and its review
    #[test]
    fn edits_undone_and_redone_give_the_map_back(
        edits in proptest::collection::vec((0_u8..10, 0_u8..4, 0_u8..8), 1..12),
        is_reviewed in any::<bool>(),
    ) {
        let path = room("undone", "wall", Opening::Sealed);
        let mut session = MapContext::opened(&path);
        if is_reviewed {
            session.execute(MAP_STAGE, json!({})).unwrap();
        }
        let mut states = vec![state(&mut session)];
        for (kind, a, b) in edits {
            let (command, params) = edit(kind, a, b);
            let depth = session.undo_depth();
            // An edit of what is not there is refused, and leaves no step.
            let is_made = session.execute(command, params).is_ok() && session.undo_depth() > depth;
            if is_made {
                states.push(state(&mut session));
            } else {
                prop_assert_eq!(&state(&mut session), states.last().unwrap());
            }
        }
        for _ in 0..2 {
            for before in states.iter().rev().skip(1) {
                session.undo().unwrap();
                prop_assert_eq!(&state(&mut session), before);
            }
            prop_assert!(session.undo().is_err());
            for after in states.iter().skip(1) {
                session.redo().unwrap();
                prop_assert_eq!(&state(&mut session), after);
            }
        }
    }
}

// No spec statement: L-266: each of the edits that the runs are made of can be made
#[test]
fn every_edit_of_the_runs_can_be_made() {
    let path = room("each", "wall", Opening::Sealed);
    let mut session = MapContext::opened(&path);
    session.execute(MAP_STAGE, json!({})).unwrap();
    for kind in [0, 1, 3, 4, 5, 6, 7, 8, 9, 2] {
        let depth = session.undo_depth();
        let (command, params) = edit(kind, u8::from(kind != 9), 1);
        session.execute(command, params).unwrap();
        assert!(session.undo_depth() > depth, "{command}");
    }
}

// No spec statement: ADR-0035: the steps of a map are dropped when it is closed, those undone too, and
// those of the map opened after it are kept
#[test]
fn a_closed_maps_steps_are_dropped() {
    let path = room("closed", "wall", Opening::Sealed);
    let mut session = MapContext::opened(&path);
    let moves = |session: &mut Session<MapContext>| {
        let by = json!({ "entity": 1, "by": [16.0, 0.0, 0.0] });
        session.execute(MAP_MOVE, by).unwrap();
    };
    moves(&mut session);
    moves(&mut session);
    session.undo().unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (1, 1));
    session.execute(MAP_OPEN, json!({ "path": path })).unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, 0));
    moves(&mut session);
    session.execute(MAP_SELECT, json!({ "entity": 1 })).unwrap();
    assert_eq!(session.undo_depth(), 1, "the open map's own");
    session.undo().unwrap();
}
