// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTE's server says of an entity's look (FTENET-10.1, FTENET-10.2), as it is drawn.

use qs_bsp::Bsp;
use qs_client::{EntAlpha, EntitySlot, Glare, Hud, Mixing, ModelIndex, Paint, Scene, SceneEntity};
use qs_units::Vec3;

use super::{play, vector};
use crate::alias::tests::{MdlSpec, SkinSpec, mdl};
use crate::gpu::{EntityPass, MapCallback, PLAYER_SKINS, SpritePass};
use crate::hexen2::SkinBlend;
use crate::look::Look;
use crate::material::{Blend, Sort};
use crate::mesh::MapMesh;
use crate::mesh::tests::{MapSpec, bsp, palette, samples};
use crate::play::{Play, PlayerColors};
use crate::sprite::tests::{SprSpec, spr};

const PLAYER: usize = 1;
const SPRITE: usize = 2;
const BONES: usize = 3;

/// A player's model whose second texel is of the shirt's row, a sprite and a model of FTE's own.
fn game() -> Play {
    let mut play = play();
    play.model_formats = qc_progs::ModelFormats::Fte;
    let player = mdl(&MdlSpec {
        skins: vec![SkinSpec::Single(
            core::iter::once(0).chain([16; 15]).collect(),
        )],
        ..MdlSpec::default()
    });
    let sprite = spr(&SprSpec::default());
    let names = ["", "progs/player.mdl", "progs/s.spr", "life.mdl"];
    play.load_models(
        &names.map(str::to_owned),
        &|name| match name {
            "progs/player.mdl" => Some(player.clone()),
            "progs/s.spr" => Some(sprite.clone()),
            name => vector(name),
        },
        &|name| name.starts_with("progs/player").then_some(0),
    )
    .unwrap();
    play
}

/// The frame of `scene`, in a level whose light is `light`.
fn drawn(play: &mut Play, scene: &Scene, light: u8) -> MapCallback {
    let lighting = samples(&[light]);
    let bsp: Bsp<'_> = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    play.frame(scene, &Hud::default(), &bsp, &mut mesh, 1.0)
}

fn entity(model: usize, paint: Paint) -> SceneEntity {
    SceneEntity {
        entity: EntitySlot::new(40),
        model: ModelIndex::new(model),
        paint,
        ..SceneEntity::default()
    }
}

fn scene(entities: Vec<SceneEntity>) -> Scene {
    Scene {
        entities,
        ..Scene::default()
    }
}

// spec FTENET-10.2: an entity that the server gives colours wears them in any model, without a
// player's slot, and each skin and colours are made once
#[test]
fn an_entity_wears_the_colours_it_is_given() {
    let mut play = game();
    let wearing = |colors: i32| {
        let paint = Paint {
            colors: Some(colors),
            ..Paint::default()
        };
        entity(PLAYER, paint)
    };
    let all = scene(vec![wearing(0x40), wearing(0x50), wearing(0x40)]);
    let first = drawn(&mut play, &all, 50);
    let worn: Vec<usize> = first.models.draws.iter().map(|draw| draw.skin).collect();
    let skins = play.skins.len().strict_add(PLAYER_SKINS);
    assert_eq!(worn, [skins, skins + 1, skins]);
    let colors = first
        .player_skins
        .iter()
        .map(|skin| (skin.key.colors, skin.image.rgba[4]));
    let [green, other] = [64, 80].map(|index| palette().rgba(index)[0]);
    let colors: Vec<_> = colors.collect();
    assert_eq!(colors, [(0x40, green), (0x50, other), (0x40, green)]);
    play.colors = PlayerColors::Off;
    let plain = drawn(&mut play, &all, 50);
    assert!(plain.player_skins.is_empty());
}

// spec FTENET-10.1: a tint is a part of each colour of the light, and one as bright as its skin
// does not see the light
#[test]
fn an_entity_is_tinted_and_lit() {
    let shade = |paint: Paint, light: u8| {
        let frame = drawn(&mut game(), &scene(vec![entity(PLAYER, paint)]), light);
        frame.models.vertices[0].shade
    };
    let plain = shade(Paint::default(), 50);
    let tint = [0.5, 0.25, 0.0];
    let tinted = shade(
        Paint {
            tint,
            ..Paint::default()
        },
        50,
    );
    for ((tinted, plain), part) in tinted.iter().zip(plain).zip(tint) {
        assert!((tinted - plain * part).abs() < 1e-5, "{tinted} {plain}");
    }
    let full = Paint {
        glare: Glare::Full,
        tint,
        ..Paint::default()
    };
    assert_eq!(shade(full, 0), tint);
    assert_eq!(shade(full, 50), tint);
}

// spec FTENET-10.1: an entity that adds its light is drawn with the ones that are seen through, in
// each kind of model
#[test]
fn an_entity_adds_its_light() {
    let added = Paint {
        mixing: Mixing::Added,
        ..Paint::default()
    };
    let all = [PLAYER, BONES].map(|model| entity(model, added));
    let frame = drawn(&mut game(), &scene(all.to_vec()), 50);
    assert!(frame.models.draws.len() >= 2);
    for draw in &frame.models.draws {
        let SkinBlend::Pass(state) = draw.blend else {
            return assert!(matches!(draw.blend, SkinBlend::Pass(_)), "{draw:?}");
        };
        assert_eq!(state.blend, Some(Blend::ADDED));
        assert_eq!(draw.pass, EntityPass::Alpha);
    }
    let last = frame.models.draws.last().unwrap();
    assert!(last.sort >= Sort::Additive);
}

// spec FTENET-10.1: a sprite is added, or is seen through, and the farthest of those is drawn first
#[test]
fn a_sprite_is_mixed() {
    let sprite = |mixing: Mixing, x: f32| SceneEntity {
        origin: Vec3::new(x, 0.0, 0.0),
        alpha: EntAlpha::from_byte(128),
        ..entity(
            SPRITE,
            Paint {
                mixing,
                ..Paint::default()
            },
        )
    };
    let all = scene(vec![
        sprite(Mixing::Added, 100.0),
        sprite(Mixing::Through, 200.0),
        sprite(Mixing::Over, 50.0),
    ]);
    let sprites = drawn(&mut game(), &all, 50).sprites;
    let passes: Vec<_> = sprites.draws.iter().map(|draw| draw.pass).collect();
    assert_eq!(
        passes,
        [SpritePass::Opaque, SpritePass::Blended, SpritePass::Added]
    );
    let alphas: Vec<f32> = sprites
        .draws
        .iter()
        .map(|draw| sprites.vertices[usize::try_from(draw.first).unwrap()].alpha)
        .collect();
    let half = 127.0 / 254.0;
    for (alpha, wanted) in alphas.iter().zip([1.0, half, half]) {
        assert!((alpha - wanted).abs() < 1e-5, "{alphas:?}");
    }
}

// spec FTENET-10.2: what is in the player's hand is drawn with the weapon, in its own colours
#[test]
fn what_is_held_is_drawn_with_the_weapon() {
    let mut play = game();
    let paint = Paint {
        colors: Some(0x40),
        ..Paint::default()
    };
    let invisible = SceneEntity {
        alpha: EntAlpha::from_byte(1),
        ..entity(PLAYER, paint)
    };
    let scene = Scene {
        held: vec![invisible, entity(PLAYER, paint), entity(BONES, paint)],
        ..Scene::default()
    };
    let frame = drawn(&mut play, &scene, 50);
    assert!(frame.models.draws.is_empty());
    let skins = play.skins.len().strict_add(PLAYER_SKINS);
    assert_eq!(frame.weapon.draws[0].skin, skins);
    assert_eq!(frame.player_skins.len(), 1);
    assert!(frame.weapon.draws.len() >= 2);
}
