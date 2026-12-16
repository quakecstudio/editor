// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use serde_json::{Value, json};

use super::{
    FieldValue, InventoryKey, MOST_CONDITIONS, Place, PlayerButton, PlayerInput, Until, UntilError,
    ViewTurn,
};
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

// spec AGPLAY-3.1, AGPLAY-3.11: `until` lists conditions named by `on`, each read with its members, and
// each named in an advance's `end` by its `on`
#[test]
fn until_reads_each_condition() {
    let until = json!([
        { "on": "death" },
        { "on": "damage" },
        { "on": "sound" },
        { "on": "level_change" },
        { "on": "level_end" },
        { "on": "near", "point": [1, 2, 3], "distance": 64 },
        { "on": "near", "edict": 7, "distance": 0 },
        { "on": "removed", "edict": 9 },
        { "on": "field", "edict": 9, "field": "state", "value": 1 },
        { "on": "field", "edict": 9, "field": "origin", "value": [0, 0, 8] },
        { "on": "field", "edict": 9, "field": "think", "value": "door_go_up" },
    ]);
    let list = Until::list(&until).unwrap();
    assert_eq!(
        list,
        [
            Until::Death,
            Until::Damage,
            Until::Sound,
            Until::LevelChange,
            Until::LevelEnd,
            Until::Near {
                to: Place::Point {
                    point: [1.0, 2.0, 3.0]
                },
                distance: 64.0
            },
            Until::Near {
                to: Place::Edict { edict: 7 },
                distance: 0.0
            },
            Until::Removed { edict: 9 },
            Until::Field {
                edict: 9,
                field: "state".to_owned(),
                value: FieldValue::Number(1.0)
            },
            Until::Field {
                edict: 9,
                field: "origin".to_owned(),
                value: FieldValue::Vector([0.0, 0.0, 8.0])
            },
            Until::Field {
                edict: 9,
                field: "think".to_owned(),
                value: FieldValue::Text("door_go_up".to_owned())
            },
        ]
    );
    let names: Vec<&str> = list.iter().map(Until::name).collect();
    assert_eq!(
        names,
        [
            "death",
            "damage",
            "sound",
            "level_change",
            "level_end",
            "near",
            "near",
            "removed",
            "field",
            "field",
            "field"
        ]
    );
    for condition in &list {
        assert_eq!(
            serde_json::to_value(condition).unwrap().get("on"),
            Some(&json!(condition.name()))
        );
    }
}

// spec AGPLAY-3.1: an `until` that is not a list of 1 to 16 conditions, or one whose members
// are missing or wrong, is refused
#[test]
fn until_refuses_what_cannot_be_waited_on() {
    let refused = |until: Value| Until::list(&until).unwrap_err();
    assert_eq!(refused(json!([])), UntilError::Count);
    assert!(refused(json!([])).to_string().contains("1 to 16"));
    let many: Vec<Value> = (0..=MOST_CONDITIONS)
        .map(|_| json!({ "on": "death" }))
        .collect();
    assert_eq!(refused(Value::Array(many)), UntilError::Count);
    let most: Vec<Value> = (0..MOST_CONDITIONS)
        .map(|_| json!({ "on": "death" }))
        .collect();
    assert_eq!(
        Until::list(&Value::Array(most)).unwrap().len(),
        MOST_CONDITIONS
    );
    for wrong in [
        json!({ "on": "death" }),
        json!([{ "on": "sleep" }]),
        json!([{ "distance": 4 }]),
        json!([{ "on": "near", "distance": 4 }]),
        json!([{ "on": "near", "point": [1, 2], "distance": 4 }]),
        json!([{ "on": "near", "edict": 3 }]),
        json!([{ "on": "removed" }]),
        json!([{ "on": "removed", "edict": -1 }]),
        json!([{ "on": "field", "edict": 3, "value": 1 }]),
        json!([{ "on": "field", "edict": 3, "field": "x", "value": { "a": 1 } }]),
        json!([{ "on": "field", "edict": 3, "field": "x", "value": true }]),
    ] {
        assert!(
            matches!(refused(wrong.clone()), UntilError::Unreadable(_)),
            "{wrong}"
        );
    }
    for (wrong, error) in [
        (
            json!([{ "on": "near", "edict": 3, "distance": -1 }]),
            UntilError::Distance,
        ),
        (
            json!([{ "on": "near", "edict": 3, "distance": 1e39 }]),
            UntilError::Distance,
        ),
        (
            json!([{ "on": "near", "point": [0, 1e39, 0], "distance": 1 }]),
            UntilError::Point,
        ),
    ] {
        assert_eq!(refused(wrong.clone()), error, "{wrong}");
    }
    assert!(UntilError::Distance.to_string().contains("from 0 up"));
}
