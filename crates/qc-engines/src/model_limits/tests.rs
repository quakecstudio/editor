// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(clippy::panic, reason = "test code: a missing bound is a failed test")]

use crate::limits::Past;
use crate::{ModelBound, ModelLimit, Source};
use qc_progs::Engine;

/// An engine's bound on a model limit, as its most and what it does past it.
fn at(engine: Engine, limit: ModelLimit) -> (usize, Past) {
    match ModelBound::of(engine, limit) {
        ModelBound::At(fact) => (fact.most, fact.past),
        other => panic!("{engine:?} {limit:?}: {other:?}"),
    }
}

// spec ENGT-5.11: id's model limits are GLQuake's, the lower of its and WinQuake's, and neither
// bounds the header's frames
#[test]
fn ids_model_limits_are_glquakes() {
    assert_eq!(
        at(Engine::Vanilla, ModelLimit::Vertices),
        (1024, Past::Refused)
    );
    assert_eq!(
        at(Engine::Vanilla, ModelLimit::Triangles),
        (2048, Past::Undefined)
    );
    assert_eq!(
        at(Engine::Vanilla, ModelLimit::Poses),
        (256, Past::Undefined)
    );
    assert_eq!(at(Engine::Vanilla, ModelLimit::Skins), (32, Past::Refused));
    assert_eq!(
        at(Engine::Vanilla, ModelLimit::SkinHeight),
        (480, Past::Refused)
    );
    assert_eq!(
        ModelBound::of(Engine::Vanilla, ModelLimit::Frames),
        ModelBound::Unlimited
    );
}

// spec ENGT-5.12: an engine's bound is the least of its limits of that limit, none when its
// source sets none, and unknown for KEX
// spec ENGT-5.13: the model limits read from the pinned sources
// spec ENGT-5.10: an engine bounds whichever of frames and poses its code counts
#[test]
fn each_engines_model_bounds() {
    assert_eq!(
        at(Engine::QuakeSpasm, ModelLimit::Vertices),
        (2400, Past::Refused)
    );
    assert_eq!(
        at(Engine::QuakeSpasm, ModelLimit::Poses),
        (1024, Past::Refused)
    );
    assert_eq!(
        ModelBound::of(Engine::QuakeSpasm, ModelLimit::Frames),
        ModelBound::Unlimited
    );
    assert_eq!(
        at(Engine::QuakeSpasm, ModelLimit::SkinHeight),
        (480, Past::Warned)
    );
    // Ironwail warns past 2000 and refuses past 32767: the least is the bound.
    assert_eq!(
        at(Engine::Ironwail, ModelLimit::Vertices),
        (2000, Past::Warned)
    );
    assert_eq!(
        at(Engine::Ironwail, ModelLimit::Triangles),
        (4096, Past::Warned)
    );
    assert_eq!(
        at(Engine::VkQuake, ModelLimit::Vertices),
        (2400, Past::Warned)
    );
    assert_eq!(
        at(Engine::VkQuake, ModelLimit::Poses),
        (2048, Past::Refused)
    );
    // DarkPlaces bounds the header's frames, and no pose.
    assert_eq!(
        ModelBound::of(Engine::DarkPlaces, ModelLimit::Poses),
        ModelBound::Unlimited
    );
    for limit in ModelLimit::ALL {
        if limit != ModelLimit::Poses {
            assert_eq!(
                at(Engine::DarkPlaces, limit),
                (65535, Past::Refused),
                "{limit:?}"
            );
        }
        assert_eq!(
            ModelBound::of(Engine::Fteqw, limit),
            ModelBound::Unlimited,
            "{limit:?}"
        );
        assert_eq!(
            ModelBound::of(Engine::Kex, limit),
            ModelBound::Unknown,
            "{limit:?}"
        );
    }
}

// spec ENGT-1.6: an engine's release is its pinned source's; id's and KEX's are none
#[test]
fn each_engines_release() {
    assert_eq!(
        Source::release_of(Engine::QuakeSpasm),
        Some("0.97.0, two commits before its tag")
    );
    assert_eq!(
        Source::release_of(Engine::VkQuake),
        Some("1.37.0 and six commits after it")
    );
    assert_eq!(Source::release_of(Engine::Vanilla), None);
    assert_eq!(Source::release_of(Engine::Kex), None);
    assert_eq!(ModelLimit::SkinHeight.name(), "texels of skin height");
    assert_eq!(ModelLimit::Poses.name(), "poses");
}
