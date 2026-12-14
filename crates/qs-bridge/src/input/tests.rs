// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use serde_json::{Value, json};

use super::{InventoryKey, PlayerButton, PlayerInput, ViewTurn};
use crate::check_schema;

/// Every button.
const BUTTONS: [PlayerButton; 11] = [
    PlayerButton::Forward,
    PlayerButton::Back,
    PlayerButton::MoveLeft,
    PlayerButton::MoveRight,
    PlayerButton::MoveUp,
    PlayerButton::MoveDown,
    PlayerButton::Jump,
    PlayerButton::Attack,
    PlayerButton::Use,
    PlayerButton::Speed,
    PlayerButton::Crouch,
];

// spec AGPLAY-1.2: each button is named in `input` as the word after its `+` and `-` commands,
// and every one of them is a name the schema takes
#[test]
fn each_button_is_named_as_its_commands_name_it() {
    for button in BUTTONS {
        assert_eq!(serde_json::to_value(button).unwrap(), json!(button.word()));
        check_schema("input.params", &json!({ "buttons": [button.word()] })).unwrap();
    }
    assert!(check_schema("input.params", &json!({ "buttons": ["fly"] })).is_err());
}

// spec AGPLAY-1.3: `by` adds to where the view looks, `to` sets it
#[test]
fn a_turn_adds_or_sets_the_angles() {
    assert_eq!(
        ViewTurn::By([-10.0, 90.0]).applied([5.0, 30.0]),
        [-5.0, 120.0]
    );
    assert_eq!(
        ViewTurn::To([10.0, -45.0]).applied([5.0, 30.0]),
        [10.0, -45.0]
    );
}

// spec AGPLAY-1.4: Hexen II's inventory keys run invleft, invright and invuse
#[test]
fn the_inventory_keys_run_their_commands() {
    let keys = [InventoryKey::Left, InventoryKey::Right, InventoryKey::Use];
    let commands: Vec<&str> = keys.iter().map(|key| key.command()).collect();
    assert_eq!(commands, ["invleft", "invright", "invuse"]);
}

// spec AGPLAY-1.2, AGPLAY-1.3, AGPLAY-1.4: what is sent as `input` is what its schema takes,
// each part left out when it asks nothing, and reads back as it was sent
#[test]
fn player_input_is_sent_as_its_schema_says() {
    let every = PlayerInput {
        buttons: Some(vec![
            PlayerButton::Forward,
            PlayerButton::MoveLeft,
            PlayerButton::MoveDown,
            PlayerButton::Crouch,
        ]),
        turn: Some(ViewTurn::By([0.0, 90.0])),
        impulse: Some(7),
        inventory: Some(InventoryKey::Use),
    };
    let sent = serde_json::to_value(&every).unwrap();
    assert_eq!(
        sent,
        json!({
            "buttons": ["forward", "moveleft", "movedown", "crouch"],
            "turn": { "by": [0.0, 90.0] },
            "impulse": 7,
            "inventory": "use",
        })
    );
    check_schema("input.params", &sent).unwrap();
    assert_eq!(serde_json::from_value::<PlayerInput>(sent).unwrap(), every);
    let to = PlayerInput {
        turn: Some(ViewTurn::To([10.0, -45.0])),
        ..PlayerInput::default()
    };
    let sent = serde_json::to_value(&to).unwrap();
    assert_eq!(sent, json!({ "turn": { "to": [10.0, -45.0] } }));
    check_schema("input.params", &sent).unwrap();
    let nothing: Value = serde_json::to_value(PlayerInput::default()).unwrap();
    assert_eq!(nothing, json!({}));
    assert_eq!(
        serde_json::from_value::<PlayerInput>(nothing).unwrap(),
        PlayerInput::default()
    );
}
