// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{ActionFrom, Loading};
use crate::game::HostAction;

/// A plaque drawn for `action`.
fn drawn(action: HostAction) -> Loading {
    Loading::Drawn {
        action: Box::new(action),
        plaque: None,
        since: 0.0,
    }
}

// spec VIEW-7.7: with the plaque drawn the old level waits, running no frame, and the next
// frame takes the level, the plaque then held until signon
#[test]
fn a_drawn_plaque_holds_the_old_level_until_its_level_is_taken() {
    let mut loading = drawn(HostAction::Load("s0".to_owned()));
    assert!(loading.waits());
    let action = loading.take_action().unwrap();
    assert!(matches!(action, HostAction::Load(name) if name == "s0"));
    assert!(matches!(loading, Loading::Held { .. }));
    assert!(!loading.waits());
    assert!(
        loading.take_action().is_none(),
        "a held plaque has no level"
    );
    assert!(matches!(loading, Loading::Held { .. }));
    let mut idle = Loading::Idle;
    assert!(!idle.waits());
    assert!(idle.take_action().is_none());
}

// spec VIEW-7.7: another action while the plaque is held leaves it up; the plaque's own
// level that did not load takes it down
#[test]
fn only_the_plaques_own_level_takes_it_down() {
    let mut loading = drawn(HostAction::Quit);
    drop(loading.take_action());
    loading.stayed(ActionFrom::Host);
    assert!(matches!(loading, Loading::Held { .. }));
    loading.stayed(ActionFrom::Plaque);
    assert!(matches!(loading, Loading::Idle));
}
