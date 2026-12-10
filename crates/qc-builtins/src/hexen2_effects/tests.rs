// SPDX-License-Identifier: GPL-3.0-or-later

//! The effects' text in a level's saved state (H2-15.1 to H2-15.5).

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test code: a failed unwrap is a failed test; values are read back exactly"
)]

use qs_bytes::stdio::Scan;

use super::{EFFECT_ARGUMENTS, EffectArguments, EffectParams, Effects, EffectsFileError};

/// `starteffect`'s arguments: parameter `n`'s vector is `(n, n + 0.5, -n)`.
fn arguments() -> EffectArguments {
    let mut arguments = [[0.0; 3]; EFFECT_ARGUMENTS];
    for (n, argument) in (0_u8..).zip(arguments.iter_mut()) {
        let n = f32::from(n);
        *argument = [n, n + 0.5, -n];
    }
    arguments
}

/// Effects started at time 2 in slots 0 up, one of each `kinds`.
fn started(kinds: &[u8]) -> Effects {
    let mut effects = Effects::default();
    for &kind in kinds {
        effects.start(kind, &arguments(), 2.0, 0.0).unwrap();
    }
    effects
}

/// Effects read back from `text`.
fn load(text: &str) -> Result<Effects, EffectsFileError> {
    Effects::load(&mut Scan::new(text.as_bytes()))
}

// spec H2-15.1: the count of held slots, then each slot's index, type and expiry; none held
// writes the count alone
#[test]
fn hexen2_saved_effects_header() {
    assert_eq!(Effects::default().save().unwrap(), "Effects: 0\n");
    let mut effects = started(&[18, 18, 18]);
    assert!(effects.end(1));
    assert_eq!(
        effects.save().unwrap(),
        "Effects: 2\n\
         Effect: 0 18 0.000000: 1.000000 1.500000 -1.000000\n\
         Effect: 2 18 0.000000: 1.000000 1.500000 -1.000000\n"
    );
}

// spec H2-15.1: a slot whose type has no layout stops the save
#[test]
fn hexen2_saved_effects_bad_type() {
    let mut effects = Effects::default();
    assert!(effects.start(99, &arguments(), 2.0, 0.0).is_err());
    assert_eq!(effects.save(), Err(EffectsFileError::BadType));
}

// spec H2-15.2: each kind's fields, with snow, the bone missiles and the chunk ending with no
// line end, and the gravity well's last three run together
#[test]
fn hexen2_saved_effects_layouts() {
    let text = |kind: u8| {
        let saved = started(&[kind]).save().unwrap();
        let (_, saved) = saved.split_once('\n').unwrap();
        let (_, fields) = saved.split_once(": ").unwrap();
        let (_, fields) = fields.split_once(": ").unwrap();
        fields.to_owned()
    };
    let f = |v: f32| format!("{v:.6}");
    let v = |n: f32| format!("{} {} {} ", f(n), f(n + 0.5), f(-n));
    assert_eq!(
        text(1),
        format!("{}{}{}{}5 6 {}\n", v(1.0), v(2.0), v(3.0), v(4.0), f(7.0))
    );
    assert_eq!(text(43), format!("{}{}3 {}5 ", v(1.0), v(2.0), v(4.0)));
    assert_eq!(text(2), format!("{}{}{}4 5\n", v(1.0), v(2.0), v(3.0)));
    assert_eq!(text(3), format!("{}{}\n", v(1.0), f(2.0)));
    assert_eq!(
        text(4),
        format!("{}{}{} {}\n", v(1.0), v(2.0), f(3.0), f(0.0))
    );
    assert_eq!(
        text(42),
        format!("{}{}{} {}\n", v(1.0), v(2.0), f(0.05), f(3.0))
    );
    let origin = format!("{} {} {}", f(1.0), f(1.5), f(-1.0));
    for kind in [5, 10, 18, 38, 39, 61] {
        assert_eq!(text(kind), format!("{origin}\n"), "{kind}");
    }
    assert_eq!(text(44), format!("{origin}2{}\n", f(3.0)));
    assert_eq!(
        text(40),
        format!("{}{}{}{}", v(1.0), v(2.0), v(3.0), v(2.0))
    );
    assert_eq!(text(55), format!("{}2 {}4 ", v(1.0), v(3.0)));
}

// spec H2-15.3: what SaveEffects writes reads back slot for slot, but the teleporter body's
// velocity and skin, which are not saved
#[test]
fn hexen2_saved_effects_round_trip() {
    let kinds = [1, 43, 2, 3, 4, 42, 5, 10, 18, 38, 40, 41, 55, 62, 39];
    let effects = started(&kinds);
    let read = load(&effects.save().unwrap()).unwrap();
    for (slot, effect) in effects.held() {
        let back = read.effect(slot).unwrap();
        assert_eq!(back.kind(), effect.kind());
        match effect.params().unwrap() {
            EffectParams::TeleporterBody { origin, .. } => assert_eq!(
                back.params(),
                Some(EffectParams::TeleporterBody {
                    origin,
                    velocity: [0.0; 3],
                    skin: 0.0
                })
            ),
            params => assert_eq!(back.params(), Some(params), "{}", effect.kind()),
        }
    }
    assert_eq!(read.held().count(), kinds.len());
    // Expiry is read back: the brief kinds free their slots a second on.
    let mut read = read;
    let (slot, _) = read.start(18, &arguments(), 3.0, 0.0).unwrap();
    assert_eq!(slot.index(), 4);
}

// spec H2-15.3: loading clears every slot first, and a file may name any slot
#[test]
fn hexen2_saved_effects_clear_and_place() {
    let read = load("Effects: 1\nEffect: 255 18 0.000000: 1 2 3\n").unwrap();
    let held: Vec<_> = read.held().map(|(slot, _)| slot.index()).collect();
    assert_eq!(held, [255]);
    assert_eq!(
        read.effect(read.returned(255.0).unwrap()).unwrap().params(),
        Some(EffectParams::Burst {
            origin: [1.0, 2.0, 3.0]
        })
    );
}

// spec H2-15.5: each way a load stops, and which message it gives
#[test]
fn hexen2_saved_effects_errors() {
    for (text, error) in [
        ("", EffectsFileError::Unreadable),
        ("Effect: 1\n", EffectsFileError::Unreadable),
        ("Effects: -1\n", EffectsFileError::BadCount),
        ("Effects: 257\n", EffectsFileError::BadCount),
        ("Effects: 1\n", EffectsFileError::Unreadable),
        (
            "Effects: 1\nEffect: 256 18 0: 1 2 3\n",
            EffectsFileError::BadIndex,
        ),
        (
            "Effects: 1\nEffect: -1 18 0: 1 2 3\n",
            EffectsFileError::BadIndex,
        ),
        (
            "Effects: 1\nEffect: 0 99 0: 1 2 3\n",
            EffectsFileError::BadType,
        ),
        (
            "Effects: 1\nEffect: 0 274 0: 1 2 3\n",
            EffectsFileError::BadType,
        ),
        (
            "Effects: 1\nEffect: 0 0 0: 1 2 3\n",
            EffectsFileError::BadType,
        ),
        (
            "Effects: 1\nEffect: 0 x 0: 1 2 3\n",
            EffectsFileError::BadType,
        ),
        (
            "Effects: 1\nEffect: 0 18 x: 1 2 3\n",
            EffectsFileError::Unreadable,
        ),
        (
            "Effects: 1\nEffect: 0 18 0: 1 2\n",
            EffectsFileError::Unreadable,
        ),
        (
            "Effects: 2\nEffect: 0 18 0: 1 2 3\n",
            EffectsFileError::Unreadable,
        ),
    ] {
        assert_eq!(load(text).err(), Some(error), "{text:?}");
    }
    // A slot named again keeps the type it read when the second type does not read.
    assert_eq!(
        load("Effects: 2\nEffect: 0 18 0: 1 2 3\nEffect: 0 x").err(),
        Some(EffectsFileError::Unreadable)
    );
    // The colon after the expiry is matched only if it is there.
    assert!(load("Effects: 1\nEffect: 0 18 0 1 2 3\n").is_ok());
}

// spec H2-15.4: a smoke written without its frame reads frame 0 and passes the line ends after
// it; with one, the byte after the frame length is dropped before the frame is read
#[test]
fn hexen2_saved_effects_smoke_frames() {
    let read =
        load("Effects: 2\nEffect: 0 4 1: 1 2 3 4 5 6 0.5\r\n\nEffect: 1 4 1: 1 2 3 4 5 6 0.5 7\n")
            .unwrap();
    let frame = |index: f32| match read.effect(read.returned(index).unwrap()).unwrap().params() {
        Some(EffectParams::Smoke {
            framelength, frame, ..
        }) => Some((framelength, frame)),
        _ => None,
    };
    assert_eq!(frame(0.0), Some((0.5, 0.0)));
    assert_eq!(frame(1.0), Some((0.5, 7.0)));
    // The dropped byte is whatever follows the frame length: here a `;`.
    let read = load("Effects: 1\nEffect: 0 4 1: 1 2 3 4 5 6 0.5;78\n").unwrap();
    assert!(matches!(
        read.effect(read.returned(0.0).unwrap()).unwrap().params(),
        Some(EffectParams::Smoke { frame, .. }) if frame == 78.0
    ));
    assert_eq!(
        load("Effects: 1\nEffect: 0 4 1: 1 2 3 4 5 6 0.5").err(),
        Some(EffectsFileError::Unreadable)
    );
}

// spec H2-15.5: a gravity well's run-together fields do not read back: a colour of 0 or more
// stops the load, and a negative one reads a lifetime of 0
#[test]
fn hexen2_saved_gravity_wells() {
    let mut effects = Effects::default();
    let mut arguments = [[0.0; 3]; EFFECT_ARGUMENTS];
    arguments[1] = [1.0, 2.0, 3.0];
    arguments[2] = [5.0; 3];
    arguments[3] = [2.0; 3];
    effects.start(44, &arguments, 0.0, 0.0).unwrap();
    assert_eq!(
        load(&effects.save().unwrap()).err(),
        Some(EffectsFileError::Unreadable)
    );
    arguments[2] = [-5.0; 3];
    let mut effects = Effects::default();
    effects.start(44, &arguments, 0.0, 0.0).unwrap();
    let saved = effects.save().unwrap();
    assert!(saved.ends_with("3.000000-52.000000\n"), "{saved}");
    let read = load(&saved).unwrap();
    assert_eq!(
        read.effect(read.returned(0.0).unwrap()).unwrap().params(),
        Some(EffectParams::GravityWell {
            origin: [1.0, 2.0, 3.0],
            color: -52,
            lifetime: 0.0
        })
    );
}

// spec H2-15.5: each stop's message, as Host_Error prints it after the function's name
#[test]
fn hexen2_saved_effects_messages() {
    let messages = [
        EffectsFileError::BadType,
        EffectsFileError::Unreadable,
        EffectsFileError::BadCount,
        EffectsFileError::BadIndex,
    ]
    .map(|error| error.to_string());
    assert_eq!(
        messages,
        [
            "bad type",
            "Error while loading effects.",
            "bad numeffects",
            "bad index"
        ]
    );
}
