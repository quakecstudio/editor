// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const NO_LERP: LerpSettings = LerpSettings {
    models: false,
    moves: true,
};

/// Each of the two animations that `entity` blends at `time`: its number, its time and its weight.
fn shown(entity: &mut Entity, time: f32, lerp: LerpSettings) -> [(i32, f32, f32); 2] {
    let [new, old, ..] = entity.setup_animation(time, lerp).blends;
    [new, old].map(|blend| (blend.animation, blend.time, blend.weight))
}

// spec FTEMDL-16.1: the change to another animation takes as long as the one before was shown, and
// each goes on from its own start
#[test]
fn animations_change_over_a_time() {
    let lerp = LerpSettings::default();
    let mut entity = Entity {
        frame: 2,
        ..Entity::new()
    };
    assert_eq!(
        shown(&mut entity, 1.0, lerp),
        [(2, 0.0, 1.0), (2, 0.0, 0.0)]
    );
    assert_eq!(
        shown(&mut entity, 1.5, lerp),
        [(2, 0.5, 1.0), (2, 0.5, 0.0)]
    );
    entity.frame = 5;
    // The one before was shown for 0.5 seconds, and a change takes at most 0.3.
    assert_eq!(
        shown(&mut entity, 1.5, lerp),
        [(5, 0.0, 0.0), (2, 0.5, 1.0)]
    );
    let [new, old] = shown(&mut entity, 1.65, lerp);
    assert!((new.2 - 0.5).abs() < 1e-5 && (old.2 - 0.5).abs() < 1e-5);
    assert!((new.1 - 0.15).abs() < 1e-5 && (old.1 - 0.65).abs() < 1e-5);
    assert_eq!(shown(&mut entity, 2.0, lerp)[0].2, 1.0);
    // The next lasts as long as the server says.
    entity.frame = 6;
    entity.lerpflags.finish = Some(2.125);
    shown(&mut entity, 2.0, lerp);
    assert_eq!(shown(&mut entity, 2.0625, lerp)[0], (6, 0.0625, 0.5));
    // A time that has passed is no change at all.
    entity.frame = 7;
    entity.lerpflags.finish = Some(1.0);
    assert_eq!(shown(&mut entity, 3.0, lerp)[0], (7, 0.0, 1.0));
}

// spec FTEMDL-16.1: a new entity shows its animation at once, and so does every one without
// `r_lerpmodels`
#[test]
fn animations_that_do_not_change() {
    let mut entity = Entity {
        frame: 2,
        ..Entity::new()
    };
    shown(&mut entity, 1.0, NO_LERP);
    entity.frame = 3;
    assert_eq!(shown(&mut entity, 1.25, NO_LERP)[0], (3, 0.0, 1.0));
    entity.frame = 4;
    entity.lerpflags.reset_anim = true;
    let lerp = LerpSettings::default();
    assert_eq!(
        shown(&mut entity, 1.5, lerp),
        [(4, 0.0, 1.0), (4, 0.0, 0.0)]
    );
    assert!(!entity.lerpflags.reset_anim);
}
