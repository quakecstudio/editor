// SPDX-License-Identifier: GPL-3.0-or-later

use super::Engine;

// spec ENGT-3.13: each engine has a display name and an id, and an unknown id gives none
#[test]
fn names_and_ids() {
    let names: Vec<&str> = Engine::ALL.map(Engine::name).to_vec();
    assert_eq!(
        names,
        [
            "Vanilla",
            "QuakeSpasm",
            "Ironwail",
            "vkQuake",
            "FTEQW",
            "DarkPlaces",
            "KEX",
            "QuakeWorld",
            "Hexen II"
        ]
    );
    let ids: Vec<&str> = Engine::ALL.map(Engine::id).to_vec();
    assert_eq!(
        ids,
        [
            "vanilla",
            "quakespasm",
            "ironwail",
            "vkquake",
            "fteqw",
            "darkplaces",
            "kex",
            "quakeworld",
            "hexen2"
        ]
    );
    for engine in Engine::ALL {
        assert_eq!(Engine::from_id(engine.id()), Some(engine));
    }
    for unknown in ["", "Ironwail", "quake", "fte"] {
        assert_eq!(Engine::from_id(unknown), None);
    }
}
