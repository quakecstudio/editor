// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_client::{Client, ConsoleFont, MissionPacks};
use qs_sim::input::Input;

use super::{ActionFrom, Loading, SeatView, Side};
use crate::game::{HostAction, PlayerCopy, PlayerSide};
use crate::load::Rand;
use crate::seats::{LocalPlayer, Loopback, Seat};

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

// spec AGPLAY-3.6: a restore gives the window the copy's local players: a player's window kept,
// one opened for a player who had none, and one closed for a player the copy has not
#[test]
fn a_restore_gives_the_window_the_copys_local_players() {
    let first = Client::new(MissionPacks::Standard);
    let view = |number| {
        let player = LocalPlayer {
            number,
            loopback: Loopback::FIRST,
        };
        SeatView::new(Seat::new(player, &first), 8, ConsoleFont::default())
    };
    let copy = PlayerCopy {
        client: first.clone(),
        input: Input::default(),
        rand: Rand::new(),
        seats: vec![view(2).copy(), view(4).copy()],
    };
    let mut seats = vec![view(3), view(2)];
    let (mut client, mut input, mut rand) = (first.clone(), Input::default(), Rand::new());
    let mut side = Side {
        client: &mut client,
        input: &mut input,
        rand: &mut rand,
        seats: &mut seats,
        demo: false,
        text_size: 8,
        font: ConsoleFont::default(),
    };
    side.put_back(copy);
    let numbers: Vec<u8> = seats
        .iter()
        .map(|view| view.seat().player().number)
        .collect();
    assert_eq!(numbers, [2, 4]);
}
